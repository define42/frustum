//! Small glTF 2.0 writer for layer-ordered Frustum parts.

use super::blueprint::{FigureSpec, Part};
use frustum_brick::{Error, Shape};
use std::collections::{hash_map::Entry, HashMap};

#[derive(Default)]
struct Buffers {
    bytes: Vec<u8>,
    views: Vec<String>,
    accessors: Vec<String>,
}

impl Buffers {
    // Each array gets one tightly packed view and one float VEC3 accessor.
    fn push(&mut self, data: &[[f32; 3]], scale: f32) -> usize {
        let index = self.views.len();
        let offset = self.bytes.len();
        let mut min = [f32::INFINITY; 3];
        let mut max = [f32::NEG_INFINITY; 3];
        for v in data {
            for axis in 0..3 {
                let x = v[axis] * scale;
                min[axis] = min[axis].min(x);
                max[axis] = max[axis].max(x);
                self.bytes.extend_from_slice(&x.to_le_bytes());
            }
        }
        let length = self.bytes.len() - offset;
        let count = data.len();
        self.views.push(format!(
            r#"{{"buffer":0,"byteOffset":{offset},"byteLength":{length},"target":34962}}"#
        ));
        self.accessors.push(format!(
            r#"{{"bufferView":{index},"componentType":5126,"type":"VEC3","count":{count},"min":{min:?},"max":{max:?}}}"#
        ));
        index
    }

    fn push_colors(&mut self, colors: &[Option<u32>], torso: u32) -> usize {
        let vertices: Vec<_> = colors
            .iter()
            .flat_map(|c| [linear(c.unwrap_or(torso)).map(|v| v as f32); 3])
            .collect();
        self.push(&vertices, 1.)
    }
}

fn linear(rgb: u32) -> [f64; 3] {
    [16, 8, 0].map(|shift| {
        let c = ((rgb >> shift) & 255) as f64 / 255.0;
        if c <= 0.04045 {
            c / 12.92
        } else {
            ((c + 0.055) / 1.055).powf(2.4)
        }
    })
}

fn material((name, rgb): &(String, u32)) -> String {
    let name = serde_json::to_string(name).expect("strings are JSON serializable");
    let [r, g, b] = linear(*rgb);
    format!(
        r#"{{"name":{name},"pbrMetallicRoughness":{{"baseColorFactor":[{r},{g},{b},1],"metallicFactor":0,"roughnessFactor":0.4}}}}"#
    )
}

pub(super) fn encode(parts: &[Part], palette: &[(String, u32)]) -> Result<(Vec<u8>, usize), Error> {
    let mut buffers = Buffers::default();
    let mut materials = palette.iter().map(material).collect::<Vec<_>>();
    let mut geometry = HashMap::new();
    let mut painted = HashMap::new();
    let mut meshes = Vec::new();
    let mut nodes = Vec::with_capacity(parts.len());
    let mut triangles = 0;

    for part in parts {
        // Direction, articulation and secondary colours are baked into the mesh.
        // Different torso colours can still share positions and normals.
        let b = part.brick;
        let key = (
            b.shape as u8,
            b.studs_x,
            b.studs_z,
            b.height as u8,
            b.direction,
            b.figure,
        );
        let (position, normal, count, colors) = match geometry.entry(key) {
            Entry::Occupied(entry) => entry.into_mut(),
            Entry::Vacant(entry) => {
                let mesh = b.mesh()?;
                let position = buffers.push(&mesh.positions, 0.001);
                let normal = buffers.push(&mesh.normals, 1.);
                entry.insert((position, normal, mesh.triangle_count(), mesh.colors))
            }
        };
        triangles += *count;
        let mesh = painted.entry((*position, part.color)).or_insert_with(|| {
            let (color, attribute) = if colors.is_empty() {
                (part.color, String::new())
            } else {
                // glTF multiplies vertex colours by the base material in linear space.
                if materials.len() == palette.len() {
                    materials.push(material(&("Minifigure".into(), 0xffffff)));
                }
                let index = buffers.push_colors(colors, palette[part.color].1);
                (palette.len(), format!(r#","COLOR_0":{index}"#))
            };
            meshes.push(format!(
                r#"{{"primitives":[{{"attributes":{{"POSITION":{position},"NORMAL":{normal}{attribute}}},"material":{color}}}]}}"#
            ));
            meshes.len() - 1
        });
        let id = part.id(palette);

        // The layout specifies a corner in cells and Quad layers. glTF uses metres.
        let [x, layer, z] = part.pos.map(f64::from);
        let (w, d) = if b.direction % 2 == 0 {
            (b.studs_x, b.studs_z)
        } else {
            (b.studs_z, b.studs_x)
        };
        let translation = [
            (x + f64::from(w) / 2.0) / 100.0,
            layer / 300.0,
            (z + f64::from(d) / 2.0) / 100.0,
        ];
        let instance = part
            .instance_id
            .map(|n| format!(r#","instanceId":{n}"#))
            .unwrap_or_default();
        let figure = if b.shape == Shape::Minifigure {
            let value =
                serde_json::to_string(&FigureSpec::from(b.figure)).expect("figure is serializable");
            format!(r#","figure":{value}"#)
        } else {
            String::new()
        };
        nodes.push(format!(
            r#"{{"mesh":{mesh},"translation":{translation:?},"extras":{{"brickId":"{id}"{instance}{figure}}}}}"#
        ));
    }

    let roots = (0..nodes.len()).collect::<Vec<_>>();
    let json = format!(
        r#"{{"asset":{{"version":"2.0"}},"scene":0,"scenes":[{{"nodes":{roots:?}}}],
        "nodes":[{}],"meshes":[{}],"materials":[{}],
        "buffers":[{{"byteLength":{}}}],"bufferViews":[{}],"accessors":[{}]}}"#,
        nodes.join(","),
        meshes.join(","),
        materials.join(","),
        buffers.bytes.len(),
        buffers.views.join(","),
        buffers.accessors.join(",")
    );
    Ok((pack(json.into_bytes(), &buffers.bytes), triangles))
}

fn pack(mut json: Vec<u8>, binary: &[u8]) -> Vec<u8> {
    // GLB has a 12-byte header and an 8-byte header for each aligned chunk.
    while json.len() % 4 != 0 {
        json.push(b' ');
    }
    let size = 28 + json.len() + binary.len();
    let mut glb = Vec::with_capacity(size);
    glb.extend_from_slice(b"glTF");
    glb.extend_from_slice(&2u32.to_le_bytes());
    glb.extend_from_slice(&(size as u32).to_le_bytes());
    for (tag, data) in [(b"JSON", json.as_slice()), (b"BIN\0", binary)] {
        glb.extend_from_slice(&(data.len() as u32).to_le_bytes());
        glb.extend_from_slice(tag);
        glb.extend_from_slice(data);
    }
    glb
}

#[test]
fn three_instances_share_geometry_across_two_materials() {
    let brick = frustum_brick::Brick::new(2, 4);
    let parts = [0, 1, 0].map(|color| Part {
        brick,
        color,
        instance_id: None,
        pos: [0; 3],
    });
    let (glb, count) = encode(
        &parts,
        &[("Red".into(), 0xff0000), ("Blue".into(), 0x0000ff)],
    )
    .unwrap();
    let mesh = brick.mesh().unwrap();
    assert_eq!(count, 3 * mesh.triangle_count());

    let word = |i| u32::from_le_bytes(glb[i..i + 4].try_into().unwrap()) as usize;
    assert_eq!(&glb[..4], b"glTF");
    assert_eq!(word(8), glb.len());
    let bin = 20 + word(12);
    let json = std::str::from_utf8(&glb[20..bin]).unwrap();
    assert_eq!(json.matches("\"brickId\"").count(), 3);
    assert_eq!(json.matches("\"primitives\"").count(), 2);
    // One position and one normal (two float VEC3s) per vertex, stored once.
    assert_eq!(word(bin), mesh.positions.len() * 24);
}
