use super::blueprint::{Model, Part};
use super::{glb, viewer, MAPLE};
use frustum_brick::{Brick, Height, Shape};
use serde_json::{json, Value};
use std::collections::HashMap;

const SAPLING: &str = include_str!("sapling.json");

fn tree(seed: u32) -> Vec<Part> {
    Model::from_json(MAPLE, Some(seed), None).unwrap().parts
}

#[test]
fn seed_reproduces_the_same_parts() {
    let parts = tree(42);
    assert_eq!(parts, tree(42));
    assert_ne!(parts, tree(43));
}

#[test]
fn resolved_parts_recreate_the_original_glb() {
    for (seed, season) in [(42, "summer"), (7, "autumn"), (0, "spring")] {
        let model = Model::from_json(MAPLE, Some(seed), Some(season.into())).unwrap();
        let data = model.resolved_json().unwrap();
        let rebuilt = Model::from_json(&data, None, None).unwrap();
        assert_eq!(model, rebuilt);
        let (glb, count) = glb::encode(&model.parts, &model.palette).unwrap();
        if seed == 42 {
            assert_eq!((model.parts.len(), count), (415, 66_332));
            assert_eq!(model, Model::from_json(MAPLE, None, None).unwrap());
        }
        let length = u32::from_le_bytes(glb[12..16].try_into().unwrap()) as usize;
        let scene: Value = serde_json::from_slice(&glb[20..20 + length]).unwrap();
        let output: Value = serde_json::from_str(&data).unwrap();
        for (i, p) in model.parts.iter().enumerate() {
            assert_eq!(
                output["parts"][i]["brickId"],
                scene["nodes"][i]["extras"]["brickId"]
            );
            assert_eq!(
                p.id(&model.palette).decode().color,
                model.palette[p.color].1
            );
        }
        assert_eq!(
            glb,
            glb::encode(&rebuilt.parts, &rebuilt.palette).unwrap().0
        );
    }
}

#[test]
fn editable_json_controls_all_shapes_and_the_grid() {
    for (code, shape) in [
        "brick",
        "slope",
        "innerCorner",
        "tile",
        "convexCorner",
        "invertedSlope",
        "convexInvertedSlope",
        "invertedInnerCorner",
        "ridgeTile",
        "roundBrick",
        "archBrick",
    ]
    .iter()
    .enumerate()
    {
        let source = json!({
            "version":1,"name":"Custom",
            "palette":[{"name":"Sky","rgb":"#3388ff"}],
            "groups":[{"name":"Roof", "parts":[
                {"shape":shape, "at":[-9,3,7], "size":[4,2], "direction":1,"height":"quad","color":"Sky"}
            ]}]
        });
        let model = Model::from_json(&source.to_string(), None, None).unwrap();
        assert_eq!(model.parts.len(), 1);
        let p = &model.parts[0];
        assert_eq!(p.pos, [-9, 3, 7]);
        assert_eq!(
            p.brick,
            Brick {
                shape: Shape::try_from(code as u8).unwrap(),
                height: Height::Quad,
                direction: 1,
                ..Brick::new(2, 4)
            }
        );
        assert_eq!(p.brick, p.id(&model.palette).brick().unwrap());
        glb::encode(&model.parts, &model.palette).unwrap();
    }
}

#[test]
fn colours_that_round_to_the_same_id_share_a_material() {
    let input = SAPLING.replace("#719A3D", "#71412E");
    let model = Model::from_json(&input, None, None).unwrap();
    assert_eq!(model.parts[0].color, model.parts[1].color);
    let resolved = model.resolved_json().unwrap();
    assert_eq!(model, Model::from_json(&resolved, None, None).unwrap());
}

#[test]
fn rejects_bad_inputs_before_export() {
    let source: Value = serde_json::from_str(SAPLING).unwrap();
    for key in ["seed", "season", "parts"] {
        let mut s = source.clone();
        s[key] = Value::Null;
        assert!(
            Model::from_json(&s.to_string(), None, None).is_err(),
            "{key}"
        );
    }
    for (path, bad) in [
        ("/version", json!(2)),
        ("/groups", json!([])),
        ("/palette/0/rgb", json!("#xyz123")),
        ("/palette/1/name", json!("Grass")),
        ("/groups/0/parts/0/size", json!([0, 5])),
        ("/groups/0/parts/0/at", json!([1.5, 2, 3])),
        ("/groups/0/parts/1/color", json!(["Bark", "Unknown"])),
        ("/groups/0/parts/1/shape", json!("mystery")),
        ("/groups/0/parts/3/radius", json!(2)),
        ("/groups/0/parts/3/radius", json!(16)),
        ("/groups/0/parts/3/colors", json!(["Tip"])),
    ] {
        let mut s = source.clone();
        *s.pointer_mut(path).unwrap() = bad;
        assert!(
            Model::from_json(&s.to_string(), None, None).is_err(),
            "{path}"
        );
    }
    for (key, bad) in [("direction", json!(4)), ("typo", json!(42))] {
        let mut s = source.clone();
        s["groups"][0]["parts"][0][key] = bad;
        assert!(
            Model::from_json(&s.to_string(), None, None).is_err(),
            "{key}"
        );
    }
    let resolved = Model::from_json(SAPLING, None, None)
        .unwrap()
        .resolved_json()
        .unwrap();
    assert!(Model::from_json(&resolved, Some(7), None).is_err());
    let mut list: Value = serde_json::from_str(&resolved).unwrap();
    list["parts"][0]["brickId"] = json!("0x0000000000000000");
    assert!(Model::from_json(&list.to_string(), None, None).is_err());
}

#[test]
fn names_are_data_in_the_viewer_and_glb() {
    let input = SAPLING.replace("Grass", r#"Green \"A\""#);
    let model = Model::from_json(&input, None, None).unwrap();
    let (glb, _) = glb::encode(&model.parts, &model.palette).unwrap();
    let length = u32::from_le_bytes(glb[12..16].try_into().unwrap()) as usize;
    let scene: Value = serde_json::from_slice(&glb[20..20 + length]).unwrap();
    assert_eq!(scene["materials"][0]["name"], r#"Green "A""#);
    let html = viewer(&glb, r#"<script>"Oak" & TREE_DATA</script>"#, 42);
    assert!(html.contains("&lt;script&gt;&quot;Oak&quot; &amp; TREE_DATA&lt;/script&gt;"));
}

// For the standard taper and slopes the closest point on a stud is its
// +X,+Z tip corner in the upper part's local frame.
fn clears_stud(upper: Brick, x: i32, z: i32, lower: Brick) -> bool {
    if upper.shape == Shape::RoundBrick {
        return upper.dimensions.include_bottom_pockets;
    }
    if upper.shape == Shape::ArchBrick {
        return upper.arch_clears_stud(x as u8);
    }
    let Some(slope) = upper.mesh().unwrap().slope.filter(|s| s.inverted) else {
        return false;
    };
    let d = lower.dimensions;
    let tip = d.base_size / 2.0 - d.stud_height * d.angle_degrees.to_radians().tan();
    let edge =
        |i: i32, count: u8| (i as f64 + 0.5 - count as f64 / 2.0) * upper.dimensions.pitch + tip;
    let dz = slope.z.grade * (slope.z.ridge - edge(z, upper.studs_z));
    let clearance = slope.x.map_or(dz, |s| {
        let dx = s.grade * (s.ridge - edge(x, upper.studs_x));
        if slope.convex {
            dz.max(dx)
        } else {
            dz.min(dx)
        }
    });
    clearance >= d.stud_height
}

#[test]
fn trees_form_one_connected_assembly_without_collisions() {
    for seed in [0, 1, 2, 7, 42, 83, 1234, 65535, 20260601, u32::MAX] {
        let parts = tree(seed);
        assert!(!parts.is_empty(), "empty tree for seed {seed}");
        let mut occupied = HashMap::new();
        let mut studs = HashMap::new();
        let mut bases = Vec::new();
        for (i, part) in parts.iter().enumerate() {
            let b = part.brick;
            let [x0, layer, z0] = part.pos;
            let (w, l) = (b.studs_x as i32, b.studs_z as i32);
            let height = match b.height {
                Height::Full => 4,
                Height::Quad => 1,
            };
            for x in 0..w {
                for z in 0..l {
                    let (dx, dz) = match b.direction {
                        0 => (x, z),
                        1 => (l - 1 - z, x),
                        2 => (w - 1 - x, l - 1 - z),
                        3 => (z, w - 1 - x),
                        _ => panic!("invalid direction for seed {seed}, part {i}"),
                    };
                    let cell = |y| [x0 + dx, y, z0 + dz];
                    for y in layer..layer + height {
                        if let Some(j) = occupied.insert(cell(y), i) {
                            panic!("seed {seed}: parts {j} and {i} overlap at {:?}", cell(y));
                        }
                    }
                    let rear = l > 1 && z == l - 1;
                    let side = w > 1 && x == w - 1;
                    let (stud, seat) = match b.shape {
                        Shape::Brick => (true, true),
                        Shape::ArchBrick => (true, w >= 3 && (x == 0 || x == w - 1)),
                        Shape::RoundBrick => {
                            let fits = b.round_connector(x as u8, z as u8);
                            (fits, fits)
                        }
                        Shape::Tile | Shape::RidgeTile => (false, true),
                        Shape::Slope => (rear, true),
                        Shape::InnerCorner => (rear || side, true),
                        Shape::ConvexCorner => (rear && side, true),
                        Shape::InvertedSlope => (true, rear),
                        Shape::ConvexInvertedSlope => (true, rear && side),
                        Shape::InvertedInnerCorner => (true, rear || side),
                    };
                    if stud {
                        studs.insert(cell(layer + height), i);
                    }
                    bases.push((
                        i,
                        cell(layer),
                        x,
                        z,
                        seat && b.dimensions.include_bottom_pockets,
                    ));
                }
            }
        }

        // A bridge can connect two lower branches, so traverse both ways.
        let mut neighbors = vec![vec![]; parts.len()];
        for (i, cell, x, z, pocket) in bases {
            let Some(&j) = studs.get(&cell) else { continue };
            if pocket {
                neighbors[i].push(j);
                neighbors[j].push(i);
            } else {
                assert!(
                    clears_stud(parts[i].brick, x, z, parts[j].brick),
                    "seed {seed}: stud on part {j} intersects part {i} at {cell:?}"
                );
            }
        }
        let mut seen = vec![false; parts.len()];
        let mut stack = vec![0];
        while let Some(i) = stack.pop() {
            if !seen[i] {
                seen[i] = true;
                stack.extend(&neighbors[i]);
            }
        }
        if let Some(i) = seen.iter().position(|&connected| !connected) {
            panic!(
                "seed {seed}: part {i} disconnected from part 0: {:?}",
                parts[i]
            );
        }
    }
}
