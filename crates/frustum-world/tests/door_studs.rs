#![cfg(not(target_arch = "wasm32"))]

use frustum_brick::{
    id::{BrickId, Parameters},
    Shape,
};
use frustum_content::{Asset, Pack, Reference, Registry};
use frustum_world::{DoorLayout, DoorLeaf, Plan, Structure, World};
use std::path::Path;

const APPROACH: [i32; 2] = [1, 3];

fn house(door_layout: DoorLayout, elevation: i32, template: &str) -> World {
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples/world/content");
    let mut assets: Vec<_> = Registry::load(path).unwrap().iter().cloned().collect();
    for (name, shape, w, d, direction) in [
        ("narrow-step", Shape::Brick, 2, 6, 0),
        ("arch-step", Shape::ArchBrick, 8, 8, 0),
        ("smooth-step", Shape::Tile, 8, 8, 0),
        ("west-studs", Shape::Slope, 8, 8, 1),
        ("east-studs", Shape::Slope, 8, 8, 3),
    ] {
        let mut p = Parameters::new(w, d, 0x888888);
        p.shape_type = shape as u8;
        let asset = format!("{name}-brick");
        assets.push(Asset::Brick {
            id: asset.clone(),
            version: 1,
            brick_id: BrickId::encode(p).unwrap().to_string(),
        });
        assets.push(Asset::Template {
            id: name.into(),
            version: 1,
            parts: vec![Reference {
                key: "step".into(),
                asset,
                at: [0; 3],
                direction,
            }],
        });
    }
    let bytes = Registry::new(assets).unwrap().compile().unwrap();
    let mut w = World::new(201, Pack::from_bytes(&bytes).unwrap()).unwrap();
    w.place_building(Structure {
        id: "home".into(),
        plot: [0, 0],
        elevation: 9,
        plan: Plan {
            open: false,
            door_layout,
            ..Plan::default()
        },
    })
    .unwrap();
    // The foundation and threshold put the panel bottom at layer 14.
    w.edit_terrain(APPROACH, elevation).unwrap();
    w.place_structure(APPROACH, template).unwrap();
    w
}

#[test]
fn the_edge_of_a_stud_on_the_bundled_butte_catches_a_single_leaf() {
    let mut w = house(DoorLayout::Left, 5, "butte");
    // The rotated bluff's stud centre (10.5, 26.5) is beyond the open
    // panel, but its near corner reaches the panel at (10.23, 26.23).
    let before = w.changes().clone();
    assert!(w
        .set_door_leaf("home", DoorLeaf::Both, true, Some(true))
        .unwrap_err()
        .contains("blocked"));
    assert_eq!(w.changes(), &before);
    w.set_door_leaf("home", DoorLeaf::Both, true, Some(false))
        .unwrap();
}

#[test]
fn a_level_step_can_clear_the_arc_between_its_edge_and_first_stud() {
    let mut w = house(DoorLayout::Double, 10, "narrow-step");
    // The left hinge is at (8.15, 22.5). The step corner at (11, 25) is
    // inside its 3.85-stud arc, but the nearest stud starts at (11.16, 25.16).
    w.set_door_leaf("home", DoorLeaf::Both, true, Some(true))
        .unwrap();
}

#[test]
fn an_open_pair_allows_a_smooth_deck_but_not_an_arch_at_the_same_height() {
    let mut w = house(DoorLayout::Double, 10, "smooth-step");
    w.set_door_leaf("home", DoorLeaf::Both, true, Some(true))
        .unwrap();
    let before = w.changes().clone();
    assert!(w
        .place_structure(APPROACH, "arch-step")
        .unwrap_err()
        .contains("blocked"));
    assert_eq!(w.changes(), &before);
}

#[test]
fn a_rotated_stud_row_blocks_only_the_leaf_on_its_side() {
    for (name, blocked, clear) in [
        ("west-studs", DoorLeaf::Left, DoorLeaf::Right),
        ("east-studs", DoorLeaf::Right, DoorLeaf::Left),
    ] {
        let mut w = house(DoorLayout::Double, 10, name);
        w.set_door_leaf("home", clear, true, Some(true)).unwrap();
        let before = w.changes().clone();
        assert!(w.set_door_leaf("home", blocked, true, Some(true)).is_err());
        assert_eq!(w.changes(), &before);
    }
}
