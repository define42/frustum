//! Small glTF 2.0 writer for the tree's fixed palette and standard parts.

use super::{Palette, Part};
use frustum_brick::id::{BrickId, Parameters};
use frustum_brick::Error;
use std::collections::HashMap;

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
}

fn material(&(name, rgb): &(&str, u32)) -> String {
    let [r, g, b] = [16, 8, 0].map(|shift| {
        let c = ((rgb >> shift) & 255) as f64 / 255.0;
        if c <= 0.04045 {
            c / 12.92
        } else {
            ((c + 0.055) / 1.055).powf(2.4)
        }
    });
    format!(
        r#"{{"name":"{name}","pbrMetallicRoughness":{{"baseColorFactor":[{r},{g},{b},1],"metallicFactor":0,"roughnessFactor":0.4}}}}"#
    )
}

pub(super) fn encode(parts: &[Part], palette: &Palette) -> Result<(Vec<u8>, usize), Error> {
    let mut buffers = Buffers::default();
    let mut geometry = HashMap::new();
    let mut painted = HashMap::new();
    let mut meshes = Vec::new();
    let mut nodes = Vec::with_capacity(parts.len());
    let mut triangles = 0;

    for part in parts {
        // Direction is baked into the geometry. A colour change only needs a new primitive.
        let b = part.brick;
        let key = (
            b.shape as u8,
            b.studs_x,
            b.studs_z,
            b.height as u8,
            b.direction,
        );
        let (position, normal, count) = if let Some(&cached) = geometry.get(&key) {
            cached
        } else {
            let mesh = b.mesh()?;
            let position = buffers.push(&mesh.positions, 0.001);
            let normal = buffers.push(&mesh.normals, 1.0);
            let entry = (position, normal, mesh.triangle_count());
            geometry.insert(key, entry);
            entry
        };
        triangles += count;
        let color = part.color;
        let mesh = painted.entry((position, color)).or_insert_with(|| {
            meshes.push(format!(
                r#"{{"primitives":[{{"attributes":{{"POSITION":{position},"NORMAL":{normal}}},"material":{color}}}]}}"#
            ));
            meshes.len() - 1
        });

        let id = BrickId::encode(Parameters {
            shape_type: b.shape as u8,
            height: b.height,
            direction: b.direction,
            roughness: 11,
            ..Parameters::new(b.studs_x, b.studs_z, palette[color].1)
        })
        .expect("validated standard brick and 24-bit palette colour");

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
        nodes.push(format!(
            r#"{{"mesh":{mesh},"translation":{translation:?},"extras":{{"brickId":"{id}"}}}}"#
        ));
    }

    let roots = (0..nodes.len()).collect::<Vec<_>>();
    let json = format!(
        r#"{{"asset":{{"version":"2.0"}},"scene":0,"scenes":[{{"nodes":{roots:?}}}],
        "nodes":[{}],"meshes":[{}],"materials":[{}],
        "buffers":[{{"byteLength":{}}}],"bufferViews":[{}],"accessors":[{}]}}"#,
        nodes.join(","),
        meshes.join(","),
        palette.iter().map(material).collect::<Vec<_>>().join(","),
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
        pos: [0; 3],
    });
    let (glb, count) = encode(&parts, &super::palette("summer").unwrap()).unwrap();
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
