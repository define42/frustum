use super::model::blueprint::{FigureSpec, Finish, Model, Part};
use super::model::{glb, MAPLE, SAPLING};
use super::viewer;
use frustum_brick::{
    id::{BrickId, Parameters, HAIR_COLORS},
    Brick, Figure, Height, Pose, Shape, HAIR_STYLES, POSES,
};
use serde_json::{json, Value};
use std::collections::HashMap;

const FIGURES: &str = include_str!("../../examples/tree/minifigures.json");

#[test]
fn resolved_ids_keep_all_finish_codes_without_sidecars() {
    let mut parts = Vec::new();
    for shape_type in (0..=11).chain([42]) {
        for i in 0..32 {
            let mut p = Parameters::new(2, 1, 0x3399ff);
            p.shape_type = shape_type;
            p.roughness = i % 16;
            p.ior_code = i % 8;
            p.metalness = i % 2;
            p.opacity = 7 - i % 8;
            p.transmission = (i + 2) % 8;
            p.emission = (i + 3) % 8;
            p.direction = i % 4;
            if shape_type == Shape::Door as u8 {
                p.studs_x = 4;
                p.door_design = i % 5;
                p.handle_color = i;
            } else if shape_type == 42 {
                p.figure.hair_style = i % 5;
                p.figure.hair_color = i;
                if i % 2 == 1 {
                    p.figure.pose = Pose::named("sitting").unwrap();
                }
            } else if i % 2 == 1 {
                p.height = Height::Quad;
            }
            let id = BrickId::encode(p).unwrap();
            parts.push(json!({"brickId":id.to_string(),"at":[3*i,0,shape_type]}));
        }
    }
    let input = json!({
        "version":1,"name":"Finishes","palette":[{"name":"Sky","rgb":"#3399ff"}],
        "parts":parts
    });
    let model = Model::from_json(&input.to_string(), None, None).unwrap();
    let resolved = serde_json::to_value(model.resolved()).unwrap();
    assert_eq!(model.parts.len(), parts.len());
    for (i, part) in model.parts.iter().enumerate() {
        let id = parts[i]["brickId"]
            .as_str()
            .unwrap()
            .parse::<BrickId>()
            .unwrap();
        assert_eq!(part.finish.material_bits(), id.decode().material_bits());
        assert_eq!(resolved["parts"][i]["brickId"], parts[i]["brickId"]);
        assert!(resolved["parts"][i].get("material").is_none());
    }
    assert_eq!(
        model,
        Model::from_json(&resolved.to_string(), None, None).unwrap()
    );
}

#[test]
fn editable_materials_apply_to_pieces_figures_and_complete_crowns() {
    let mut input: Value = serde_json::from_str(SAPLING).unwrap();
    let parts = input["groups"][0]["parts"].as_array_mut().unwrap();
    parts[1]["material"] = json!({"iorCode":6,"roughness":2,"transmission":7});
    parts[3]["material"] = json!({"opacity":4,"emission":2});
    parts.push(json!({
        "shape":"minifigure","at":[8,1,0],"color":"Bark",
        "material":{"metalness":1},
        "figure":{"pose":{"leftArm":32},"handColor":"#0134FF"}
    }));
    let model = Model::from_json(&input.to_string(), None, None).unwrap();
    assert_eq!(
        model.parts[0].finish,
        Finish::from(Parameters::new(1, 1, 0))
    );
    assert_eq!(
        model.parts[1].finish,
        Finish {
            ior_code: 6,
            roughness: 2,
            transmission: 7,
            ..Finish::default()
        }
    );
    assert_eq!(
        model.parts[2].finish,
        Finish {
            metalness: 1,
            ..Finish::default()
        }
    );
    assert_eq!(model.parts[2].brick.figure.pose.left_arm, 32);
    assert_eq!(model.parts[2].brick.figure.hand_color, 0x0134ff);
    assert_eq!(model.parts[3].finish, Finish::default());
    let leaves = Finish {
        opacity: 4,
        emission: 2,
        ..Finish::default()
    };
    assert!(model.parts[4..].iter().all(|p| p.finish == leaves));
    let resolved = model.resolved_json().unwrap();
    assert_eq!(model, Model::from_json(&resolved, None, None).unwrap());
}

#[test]
fn editable_materials_require_named_integer_codes_within_range() {
    let mut source: Value = serde_json::from_str(SAPLING).unwrap();
    for index in [0, 3] {
        for bad in [
            Value::Null,
            json!([]),
            json!({"ior":1.5}),
            json!({"iorCode":8}),
            json!({"metalness":2}),
            json!({"opacity":8}),
            json!({"roughness":16}),
            json!({"transmission":8}),
            json!({"emission":8}),
            json!({"emission":-1}),
            json!({"roughness":0.4}),
            json!({"opacity":null}),
        ] {
            source["groups"][0]["parts"][index]["material"] = bad.clone();
            assert!(
                Model::from_json(&source.to_string(), None, None).is_err(),
                "accepted {bad}"
            );
        }
        source["groups"][0]["parts"][index]["material"] = json!({});
    }
    assert_eq!(
        Model::from_json(&source.to_string(), None, None),
        Model::from_json(SAPLING, None, None)
    );
}

#[test]
fn figure_updates_merge_angles_and_preserve_secondary_colours() {
    let patch = |v| serde_json::from_value::<FigureSpec>(v).unwrap();
    let waving = patch(json!({
        "pose":"waving","armColor":"#235072","legColor":"#345678",
        "hairStyle":"swept","hairColor":"#663D29"
    }))
    .apply(Figure::default())
    .unwrap();
    let posed = patch(json!({"pose":{"head":-25,"leftLeg":35},"handColor":"#000000"}))
        .apply(waving)
        .unwrap();
    assert_eq!(
        posed.pose,
        Pose {
            head: -25,
            left_leg: 35,
            ..waving.pose
        }
    );
    assert_eq!(posed.arm_color, Some(0x235072));
    assert_eq!(posed.leg_color, 0x345678);
    assert_eq!(posed.hand_color, 0);
    let custom = serde_json::to_value(FigureSpec::from(posed)).unwrap();
    assert_eq!(custom["hairStyle"], "swept");
    assert_eq!(custom["hairColor"], "#663D2A");
    assert_eq!(custom["pose"]["head"], -25);
    assert_eq!(patch(custom).apply(Figure::default()).unwrap(), posed);
    let reset = patch(json!({"armColor":"torso","pose":"standing"}))
        .apply(posed)
        .unwrap();
    assert_eq!(reset.arm_color, None);
    assert_eq!(reset.pose, Pose::default());
    assert_eq!(reset.hand_color, 0);
}

#[test]
fn doors_infer_their_footprint_and_export_distinct_designs() {
    let mut source: Value = serde_json::from_str(SAPLING).unwrap();
    source["groups"][0]["parts"] = json!([
        {"shape":"door","at":[0,0,0],"direction":1,"color":"Bark"},
        {"shape":"door","at":[4,0,0],"direction":1,"doorDesign":4,"color":"Bark"},
        {"shape":"door","at":[8,0,0],"direction":1,"doorDesign":4,"handleColor":31,"color":"Bark"},
        {"shape":"door","at":[12,0,0],"direction":1,"doorDesign":4,"handleColor":31,
         "color":"Bark","material":{"emission":7,"iorCode":6,"metalness":1}}
    ]);
    let read = |v: &Value| Model::from_json(&v.to_string(), None, None);
    let doors = read(&source).unwrap();
    assert_eq!(doors.parts[1].brick.handle_color, 0);
    assert_eq!(doors.parts[2].brick.handle_color, 31);
    assert_eq!(doors.parts[3].finish.emission, 7);
    let restored = Model::from_json(&doors.resolved_json().unwrap(), None, None).unwrap();
    assert_eq!(doors, restored);
    let (glb, _) = glb::encode(&doors.parts, &doors.palette).unwrap();
    let len = u32::from_le_bytes(glb[12..16].try_into().unwrap()) as usize;
    let scene: Value = serde_json::from_slice(&glb[20..20 + len]).unwrap();
    let meshes = scene["meshes"].as_array().unwrap();
    assert_eq!(meshes.len(), 4);
    for mesh in &meshes[..3] {
        assert!(mesh["primitives"][0]["attributes"]["COLOR_0"].is_number());
    }
    let emissive = meshes[3]["primitives"].as_array().unwrap();
    assert!(emissive.len() > 1);
    for primitive in emissive {
        assert_eq!(
            primitive["attributes"]["POSITION"],
            meshes[2]["primitives"][0]["attributes"]["POSITION"]
        );
        let material = &scene["materials"][primitive["material"].as_u64().unwrap() as usize];
        assert!(material["emissiveFactor"].is_array());
        assert_eq!(material["pbrMetallicRoughness"]["metallicFactor"], 1);
    }
    for (field, invalid) in [
        ("doorDesign", json!(5)),
        ("handleColor", json!(32)),
        ("handleColor", Value::Null),
        ("size", json!([4, 1])),
        ("height", json!("quad")),
        ("doorDesign", Value::Null),
    ] {
        let mut bad = source.clone();
        bad["groups"][0]["parts"][0][field] = invalid;
        assert!(read(&bad).is_err());
    }
    let mut plain: Value = serde_json::from_str(SAPLING).unwrap();
    plain["groups"][0]["parts"][0]["handleColor"] = json!(0);
    assert!(read(&plain).is_err());
}

#[test]
fn minifigures_infer_the_turned_footprint_and_reject_invalid_settings() {
    let mut source: Value = serde_json::from_str(FIGURES).unwrap();
    source["groups"][1]["parts"][0] =
        json!({"shape":"minifigure","direction":3,"at":[1,2,3],"color":"Teal"});
    let read = |v: &Value| Model::from_json(&v.to_string(), None, None);
    let model = read(&source).unwrap();
    let part = model.parts.iter().find(|p| p.pos == [1, 2, 3]).unwrap();
    assert_eq!(
        part.brick,
        Brick {
            shape: Shape::Minifigure,
            direction: 3,
            ..Brick::new(2, 1)
        }
    );
    source["groups"][1]["parts"][0]["size"] = json!([1, 2]);
    assert_eq!(read(&source).unwrap(), model);
    for (field, invalid) in [
        ("size", json!([2, 1])),
        ("height", json!("quad")),
        ("figure", Value::Null),
        ("figure", json!([])),
        ("figure", json!({"pose":[32]})),
        ("figure", json!({"hairStyle":"unknown"})),
        ("figure", json!({"hairColor":"red"})),
        ("figure", json!({"hairColor":null})),
        ("figure", json!({"headColor":"#abc"})),
        ("figure", json!({"torsoColor":"#000000"})),
        ("figure", json!({"armColor":null})),
        ("figure", json!({"pose":"flying"})),
        ("figure", json!({"pose":{"leftLeg":91}})),
        ("figure", json!({"pose":{"head":-91}})),
        ("figure", json!({"pose":{"leftArm":181}})),
        ("figure", json!({"pose":{"rightArm":42.2}})),
        ("figure", json!({"pose":{"wrist":30}})),
        ("figure", json!({"pose":{"head":null}})),
    ] {
        let mut bad = source.clone();
        bad["groups"][1]["parts"][0][field] = invalid.clone();
        assert!(read(&bad).is_err(), "accepted {field}: {invalid}");
    }
    source["groups"][0]["parts"][0]["figure"] = json!({});
    assert!(read(&source).is_err());
    let mut resolved = serde_json::to_value(model.resolved()).unwrap();
    resolved["parts"][0]["figure"] = json!({});
    assert!(read(&resolved).is_err());
}

#[test]
fn five_poses_survive_export_with_one_id_per_placement() {
    let model = Model::from_json(FIGURES, None, None).unwrap();
    let figures: Vec<_> = model
        .parts
        .iter()
        .filter(|p| p.brick.shape == Shape::Minifigure)
        .collect();
    assert_eq!(figures.len(), POSES.len());
    let styles = ["none", "swept", "short", "bob", "bun"];
    for ((part, name), style) in figures.iter().zip(POSES).zip(styles) {
        let id = part.id(&model.palette);
        assert_eq!(id.decode().shape_type, 42);
        assert_eq!(id.decode().color, model.palette[part.color].1);
        assert_eq!(part.brick.figure.pose, Pose::named(name).unwrap());
        let figure = part.brick.figure;
        assert_eq!(HAIR_STYLES[figure.hair_style as usize], style);
        if style != "none" {
            let hair = HAIR_COLORS[figure.hair_color as usize];
            assert!(part.brick.mesh().unwrap().colors.contains(&Some(hair)));
        }
    }
    let data = model.resolved_json().unwrap();
    let rebuilt = Model::from_json(&data, None, None).unwrap();
    assert_eq!(model, rebuilt);
    let glb = glb::encode(&model.parts, &model.palette).unwrap().0;
    assert_eq!(
        glb,
        glb::encode(&rebuilt.parts, &rebuilt.palette).unwrap().0
    );
    let length = u32::from_le_bytes(glb[12..16].try_into().unwrap()) as usize;
    let scene: Value = serde_json::from_slice(&glb[20..20 + length]).unwrap();
    let data: Value = serde_json::from_str(&data).unwrap();
    for (i, p) in model.parts.iter().enumerate() {
        let node = &scene["nodes"][i];
        let primitive = &scene["meshes"][node["mesh"].as_u64().unwrap() as usize]["primitives"][0];
        let attrs = &primitive["attributes"];
        if p.brick.shape != Shape::Minifigure {
            assert!(attrs.get("COLOR_0").is_none());
            assert!(node["extras"].get("figure").is_none());
            continue;
        }
        assert_eq!(node["extras"]["figure"], data["parts"][i]["figure"]);
        let colors = &scene["accessors"][attrs["COLOR_0"].as_u64().unwrap() as usize];
        let positions = &scene["accessors"][attrs["POSITION"].as_u64().unwrap() as usize];
        assert_eq!(colors["count"], positions["count"]);
        assert_ne!(colors["min"], colors["max"]);
        let material = &scene["materials"][primitive["material"].as_u64().unwrap() as usize];
        assert_eq!(
            material["pbrMetallicRoughness"]["baseColorFactor"],
            json!([1, 1, 1, 1])
        );
    }
}

#[test]
fn resolved_ids_restore_hair_and_sitting_and_reject_contradictory_settings() {
    let model = Model::from_json(FIGURES, None, None).unwrap();
    let mut resolved = serde_json::to_value(model.resolved()).unwrap();
    let read = |data: &Value| Model::from_json(&data.to_string(), None, None);
    for p in resolved["parts"].as_array_mut().unwrap() {
        p.as_object_mut().unwrap().remove("figure");
    }
    let bare = read(&resolved).unwrap();
    for (original, restored) in model.parts.iter().zip(&bare.parts) {
        let a = original.brick.figure;
        let b = restored.brick.figure;
        assert_eq!((a.hair_style, a.hair_color), (b.hair_style, b.hair_color));
        assert_eq!(
            b.pose,
            if a.pose == Pose::named("sitting").unwrap() {
                a.pose
            } else {
                Pose::default()
            }
        );
    }
    let seated = model
        .parts
        .iter()
        .position(|p| p.brick.figure.pose == Pose::named("sitting").unwrap())
        .unwrap();
    resolved["parts"][seated]["figure"] = json!({"pose":{"head":20}});
    let pose = read(&resolved).unwrap().parts[seated].brick.figure.pose;
    assert_eq!((pose.head, pose.left_leg, pose.right_leg), (20, 90, 90));
    for mismatch in [
        json!({"hairStyle":"none"}),
        json!({"hairColor":"#FFFFFF"}),
        json!({"pose":"walking"}),
        json!({"pose":{"leftLeg":89}}),
    ] {
        resolved["parts"][seated]["figure"] = mismatch;
        assert!(read(&resolved).unwrap_err().contains("brickId"));
    }
}

#[test]
fn same_design_can_have_different_poses_and_colours() {
    let model = Model::from_json(FIGURES, None, None).unwrap();
    let standing = model
        .parts
        .iter()
        .find(|p| p.brick.shape == Shape::Minifigure)
        .unwrap()
        .clone();
    let mut turned = standing.clone();
    turned.brick.figure.pose.head = 45;
    let mut painted = turned.clone();
    painted.brick.figure.hand_color = 0x0363FF;
    let parts = [standing, turned.clone(), painted, turned];
    assert!(parts
        .iter()
        .all(|p| p.id(&model.palette) == parts[0].id(&model.palette)));
    let glb = glb::encode(&parts, &model.palette).unwrap().0;
    let length = u32::from_le_bytes(glb[12..16].try_into().unwrap()) as usize;
    let scene: Value = serde_json::from_slice(&glb[20..20 + length]).unwrap();
    let nodes = scene["nodes"].as_array().unwrap();
    assert_ne!(nodes[0]["mesh"], nodes[1]["mesh"]);
    assert_ne!(nodes[1]["mesh"], nodes[2]["mesh"]);
    assert_eq!(nodes[1]["mesh"], nodes[3]["mesh"]);
    assert_eq!(nodes[1]["extras"]["figure"]["pose"]["head"], 45);
    assert_eq!(nodes[2]["extras"]["figure"]["handColor"], "#0363FF");
}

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
fn editable_json_controls_brick_shapes_and_the_grid() {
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
                        Shape::Door => panic!("unexpected door in the maple"),
                        Shape::Minifigure => panic!("unexpected minifigure in the maple"),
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
