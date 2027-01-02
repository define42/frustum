//! Small glTF 2.0 writer for layer-ordered Frustum parts.

use super::blueprint::{FigureSpec, Finish, Part};
use frustum_brick::id::{IOR_VALUES, ROUGHNESS_VALUES};
use frustum_brick::{Error, Shape};
use serde_json::json;
use std::collections::{hash_map::Entry, BTreeMap, BTreeSet, HashMap};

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

    fn push_colors(&mut self, colors: &[Option<u32>], primary: u32) -> usize {
        let vertices: Vec<_> = colors
            .iter()
            .flat_map(|c| [linear(c.unwrap_or(primary)).map(|v| v as f32); 3])
            .collect();
        self.push(&vertices, 1.)
    }

    // COLOR_0 only modulates base colour in glTF. For luminous multi-colour parts,
    // assign each paint its own emissive material. All finishes and base colours
    // share the same face indices, positions and normals.
    fn paint_groups(&mut self, colors: &[Option<u32>]) -> Vec<(Option<u32>, usize)> {
        let mut groups = BTreeMap::<_, Vec<u32>>::new();
        for (face, &color) in colors.iter().enumerate() {
            let start = face as u32 * 3;
            groups.entry(color).or_default().extend(start..start + 3);
        }
        groups
            .into_iter()
            .map(|(color, indices)| {
                let index = self.views.len();
                let offset = self.bytes.len();
                let count = indices.len();
                for i in indices {
                    self.bytes.extend_from_slice(&i.to_le_bytes());
                }
                self.views.push(
                    json!({
                        "buffer":0, "byteOffset":offset, "byteLength":4*count, "target":34963
                    })
                    .to_string(),
                );
                self.accessors.push(
                    json!({
                        "bufferView":index, "componentType":5125, "type":"SCALAR", "count":count
                    })
                    .to_string(),
                );
                (color, index)
            })
            .collect()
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

#[derive(Default)]
struct Materials {
    indices: HashMap<(u32, Finish), usize>,
    values: Vec<String>,
    used: BTreeSet<&'static str>,
}

impl Materials {
    fn get(&mut self, name: &str, rgb: u32, finish: Finish) -> usize {
        let entry = match self.indices.entry((rgb, finish)) {
            Entry::Occupied(entry) => return *entry.get(),
            Entry::Vacant(entry) => entry,
        };
        let name = serde_json::to_string(name).expect("strings are JSON serializable");
        let [r, g, b] = linear(rgb);
        let alpha = f64::from(finish.opacity) / 7.;
        let roughness = ROUGHNESS_VALUES[usize::from(finish.roughness)];
        let metal = finish.metalness;
        // The v1 table is in hundredths. Avoid promoting e.g. 1.65f32 to
        // the longer binary approximation in a serde_json::Value.
        let ior = f64::from((IOR_VALUES[usize::from(finish.ior_code)] * 100.).round()) / 100.;
        let mut extra = String::new();
        let mut extensions = BTreeMap::new();
        if alpha < 1. {
            extra.push_str(r#","alphaMode":"BLEND""#);
        }
        if ior != 1.5 {
            extensions.insert("KHR_materials_ior", json!({"ior":ior}));
        }
        if finish.transmission != 0 {
            extensions.insert(
                "KHR_materials_transmission",
                json!({"transmissionFactor":f64::from(finish.transmission)/7.}),
            );
        }
        if finish.emission != 0 {
            let strength = f64::from(finish.emission) * 2. / 7.;
            let emission = [r, g, b].map(|v| v * strength.min(1.));
            extra.push_str(&format!(r#","emissiveFactor":{emission:?}"#));
            if strength > 1. {
                extensions.insert(
                    "KHR_materials_emissive_strength",
                    json!({"emissiveStrength":strength}),
                );
            }
        }
        if !extensions.is_empty() {
            self.used.extend(extensions.keys().copied());
            extra.push_str(&format!(r#","extensions":{}"#, json!(extensions)));
        }
        let index = self.values.len();
        self.values.push(format!(
            r#"{{"name":{name},"pbrMetallicRoughness":{{"baseColorFactor":[{r},{g},{b},{alpha}],"metallicFactor":{metal},"roughnessFactor":{roughness}}}{extra}}}"#
        ));
        entry.insert(index);
        index
    }
}

pub(crate) fn encode(parts: &[Part], palette: &[(String, u32)]) -> Result<(Vec<u8>, usize), Error> {
    let mut buffers = Buffers::default();
    let mut materials = Materials::default();
    let mut geometry = HashMap::new();
    let mut vertex_colors = HashMap::new();
    let mut groups = HashMap::new();
    let mut painted = HashMap::new();
    let mut meshes = Vec::new();
    let mut nodes = Vec::with_capacity(parts.len());
    let mut triangles = 0;

    for part in parts {
        // Direction, articulation and secondary colours are baked into the mesh.
        // Different primary colours can still share positions and normals.
        let b = part.brick;
        let key = (
            b.shape as u8,
            b.studs_x,
            b.studs_z,
            b.height as u8,
            b.direction,
            b.door_design,
            b.handle_color,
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
        let finish = part.finish;
        let mesh = painted
            .entry((*position, part.color, finish.material_bits()))
            .or_insert_with(|| {
                let (name, rgb) = &palette[part.color];
                let detail = if b.shape == Shape::Door {
                    "Door"
                } else {
                    "Minifigure"
                };
                let mut attributes = json!({"POSITION": *position, "NORMAL": *normal});
                let mut primitives = Vec::new();
                if !colors.is_empty() && finish.emission != 0 {
                    let faces = groups
                        .entry(*position)
                        .or_insert_with(|| buffers.paint_groups(colors));
                    for &(color, indices) in faces.iter() {
                        let material = match color {
                            Some(value) => materials.get(detail, value, finish),
                            None => materials.get(name, *rgb, finish),
                        };
                        primitives.push(json!({
                            "attributes": attributes, "indices": indices, "material": material
                        }));
                    }
                } else {
                    let material = if colors.is_empty() {
                        materials.get(name, *rgb, finish)
                    } else {
                        let index = vertex_colors
                            .entry((*position, part.color))
                            .or_insert_with(|| buffers.push_colors(colors, *rgb));
                        attributes["COLOR_0"] = json!(*index);
                        materials.get(detail, 0xffffff, finish)
                    };
                    primitives.push(json!({"attributes": attributes, "material": material}));
                }
                meshes.push(json!({"primitives": primitives}).to_string());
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
    let extensions = if materials.used.is_empty() {
        String::new()
    } else {
        format!(r#""extensionsUsed":{},"#, json!(materials.used))
    };
    let json = format!(
        r#"{{"asset":{{"version":"2.0"}},{extensions}"scene":0,"scenes":[{{"nodes":{roots:?}}}],
        "nodes":[{}],"meshes":[{}],"materials":[{}],
        "buffers":[{{"byteLength":{}}}],"bufferViews":[{}],"accessors":[{}]}}"#,
        nodes.join(","),
        meshes.join(","),
        materials.values.join(","),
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
        finish: Finish::default(),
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

#[cfg(test)]
fn unpack(glb: &[u8]) -> (serde_json::Value, &[u8]) {
    let end = 20 + u32::from_le_bytes(glb[12..16].try_into().unwrap()) as usize;
    (
        serde_json::from_slice(&glb[20..end]).unwrap(),
        &glb[end + 8..],
    )
}

#[test]
fn finishes_share_geometry_but_keep_their_ids_and_pbr_properties() {
    let palette = [("Red".into(), 0xff0000)];
    let parts = [
        Finish::default(),
        Finish {
            roughness: 2,
            ior_code: 6,
            metalness: 1,
            transmission: 3,
            opacity: 4,
            emission: 7,
        },
        Finish {
            opacity: 0,
            emission: 1,
            ..Finish::default()
        },
    ]
    .map(|finish| Part {
        brick: frustum_brick::Brick::new(1, 1),
        color: 0,
        finish,
        instance_id: None,
        pos: [0; 3],
    });
    let (glb, _) = encode(&parts, &palette).unwrap();
    let (scene, _) = unpack(&glb);
    assert_eq!(scene["accessors"].as_array().unwrap().len(), 2);
    assert_eq!(scene["materials"].as_array().unwrap().len(), 3);
    for (i, part) in parts.iter().enumerate() {
        assert_eq!(
            scene["nodes"][i]["extras"]["brickId"],
            part.id(&palette).to_string()
        );
        assert_eq!(scene["meshes"][i]["primitives"][0]["material"], i);
    }
    let plain = &scene["materials"][0];
    assert!(plain.get("extensions").is_none() && plain.get("alphaMode").is_none());
    let material = &scene["materials"][1];
    let pbr = &material["pbrMetallicRoughness"];
    assert_eq!(pbr["roughnessFactor"], 0.02);
    assert_eq!(pbr["metallicFactor"], 1);
    assert_eq!(pbr["baseColorFactor"], json!([1, 0, 0, 4. / 7.]));
    assert_eq!(material["alphaMode"], "BLEND");
    let ex = &material["extensions"];
    assert_eq!(ex["KHR_materials_ior"]["ior"], 1.65);
    assert_eq!(
        ex["KHR_materials_transmission"]["transmissionFactor"],
        3. / 7.
    );
    assert_eq!(
        ex["KHR_materials_emissive_strength"]["emissiveStrength"],
        2.
    );
    assert_eq!(
        scene["extensionsUsed"],
        json!([
            "KHR_materials_emissive_strength",
            "KHR_materials_ior",
            "KHR_materials_transmission"
        ])
    );
    let dim = &scene["materials"][2];
    assert_eq!(dim["pbrMetallicRoughness"]["baseColorFactor"][3], 0);
    assert_eq!(dim["emissiveFactor"], json!([2. / 7., 0., 0.]));
}

#[test]
fn glowing_figures_share_indices_and_emit_each_faces_own_paint() {
    let palette = [("Red".into(), 0xff0000), ("Blue".into(), 0x0000ff)];
    let mut brick = frustum_brick::Brick::new(2, 1);
    brick.shape = Shape::Minifigure;
    brick.figure.hair_style = 4;
    brick.figure.hair_color = 31;
    let parts = [0, 1].map(|color| Part {
        brick,
        color,
        finish: Finish {
            emission: 7,
            ..Finish::default()
        },
        instance_id: Some(color as u64 + 1),
        pos: [0; 3],
    });
    let (glb, _) = encode(&parts, &palette).unwrap();
    let (scene, bin) = unpack(&glb);
    let colors = brick.mesh().unwrap().colors;
    let meshes = scene["meshes"].as_array().unwrap();
    for (i, mesh) in meshes.iter().enumerate() {
        let mut seen = vec![false; colors.len()];
        for (j, p) in mesh["primitives"].as_array().unwrap().iter().enumerate() {
            assert_eq!(p["indices"], meshes[0]["primitives"][j]["indices"]);
            assert_eq!(p["attributes"], meshes[0]["primitives"][0]["attributes"]);
            let material = &scene["materials"][p["material"].as_u64().unwrap() as usize];
            let accessor = &scene["accessors"][p["indices"].as_u64().unwrap() as usize];
            let view = &scene["bufferViews"][accessor["bufferView"].as_u64().unwrap() as usize];
            let offset = view["byteOffset"].as_u64().unwrap() as usize;
            let length = view["byteLength"].as_u64().unwrap() as usize;
            for triangle in bin[offset..offset + length].as_chunks::<12>().0 {
                let first = u32::from_le_bytes(triangle[..4].try_into().unwrap()) as usize;
                let face = first / 3;
                assert!(!seen[face]);
                seen[face] = true;
                for (channel, expected) in linear(colors[face].unwrap_or(palette[i].1))
                    .into_iter()
                    .enumerate()
                {
                    let glow = material["emissiveFactor"][channel].as_f64().unwrap();
                    let base = material["pbrMetallicRoughness"]["baseColorFactor"][channel]
                        .as_f64()
                        .unwrap();
                    assert!((glow - expected).abs() < 1e-12 && (base - expected).abs() < 1e-12);
                }
            }
        }
        assert!(seen.into_iter().all(|drawn| drawn));
    }
}
