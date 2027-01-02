#![cfg(not(target_arch = "wasm32"))]

use frustum_brick::{
    id::{BrickId, Parameters},
    Shape,
};
use frustum_content::{Asset, Pack, Reference, Registry};
use frustum_world::{DoorLayout, DoorLeaf, Input, Plan, Player, Structure, World};
use std::path::Path;

const APPROACH: [i32; 2] = [1, 3];

fn house(door_layout: DoorLayout, elevation: i32, template: &str) -> World {
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../content");
    let mut assets: Vec<_> = Registry::load(path).unwrap().iter().cloned().collect();
    for (name, shape, w, d, direction) in [
        ("narrow-step", Shape::Brick, 2, 6, 0),
        ("arch-step", Shape::ArchBrick, 8, 8, 0),
        ("smooth-step", Shape::Tile, 8, 8, 0),
        ("west-studs", Shape::Slope, 8, 8, 1),
        ("east-studs", Shape::Slope, 8, 8, 3),
        ("short-ramp", Shape::Slope, 8, 6, 0),
        ("corner-ramp", Shape::ConvexCorner, 8, 6, 0),
        ("ramp-away", Shape::Slope, 8, 7, 0),
        ("ramp-toward", Shape::Slope, 8, 7, 2),
    ] {
        let mut p = Parameters::new(w, d, 0x888888);
        p.shape_type = shape as u8;
        let brick_id = BrickId::encode(p).unwrap().to_string();
        assets.push(Asset::Template {
            blueprint: Default::default(),
            placement: Default::default(),
            generator: None,
            id: name.into(),
            version: 1,
            parts: vec![Reference::brick("step", brick_id, [0; 3], direction)],
        });
    }
    let bytes = Registry::new(assets).unwrap().compile().unwrap();
    let mut w = World::new(201, Pack::from_bytes(&bytes).unwrap()).unwrap();
    w.place_building(Structure {
        template: None,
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

#[test]
fn a_single_leaf_clears_the_low_corners_of_the_bundled_granite() {
    // At elevation 10 the tallest point within reach is below layer 13.18,
    // even though the corners' full-height bounding boxes reach layer 15.
    for layout in [DoorLayout::Left, DoorLayout::Right] {
        let mut raised = house(layout, 12, "granite");
        assert!(raised
            .set_door_leaf("home", DoorLeaf::Both, true, Some(true))
            .unwrap_err()
            .contains("blocked"));
        let mut clear = house(layout, 10, "granite");
        clear
            .set_door_leaf("home", DoorLeaf::Both, true, Some(true))
            .unwrap();
    }

    // One layer higher, the crag rises past the sill but stays outside
    // the left hinge's arc. The slab beneath that leaf is still low enough.
    let mut w = house(DoorLayout::Left, 11, "granite");
    w.set_door_leaf("home", DoorLeaf::Both, true, Some(true))
        .unwrap();
}

#[test]
fn turning_or_raising_a_ramp_can_obstruct_an_open_door() {
    // Both ramp orientations reach layer 15. Only the low end of the
    // south-rising ramp fits beneath the leaf's 2.35-stud overhang.
    let mut w = house(DoorLayout::Double, 11, "ramp-away");
    w.set_door_leaf("home", DoorLeaf::Both, true, Some(true))
        .unwrap();
    let before = w.changes().clone();
    assert!(w
        .place_structure(APPROACH, "ramp-toward")
        .unwrap_err()
        .contains("blocked"));
    assert_eq!(w.changes(), &before);

    let mut raised = house(DoorLayout::Double, 12, "ramp-away");
    assert!(raised
        .set_door_leaf("home", DoorLeaf::Both, true, Some(true))
        .unwrap_err()
        .contains("blocked"));
}

#[test]
fn players_can_walk_both_ways_under_a_lintel_beside_a_ramp() {
    fn walk(w: &World, p: &mut Player, dz: f64, ticks: usize) -> f64 {
        for _ in 0..ticks {
            p.step(
                w,
                Input {
                    movement: [0., dz],
                    ..Input::default()
                },
            );
            assert!(p.state().grounded && p.has_clearance(w), "{:?}", p.state());
        }
        p.state().position[2]
    }

    // At layer 12, standing on the rear deck puts the player's head above
    // the lintel. The actual low end of the ramp leaves room to walk through.
    for layout in [DoorLayout::Left, DoorLayout::Right, DoorLayout::Double] {
        for ramp in ["short-ramp", "corner-ramp"] {
            let mut w = house(layout, 12, ramp);
            w.edit_terrain([1, 4], 12).unwrap();
            let mut p = w.spawn_player([12., 33.75]).unwrap();
            walk(&w, &mut p, -1., 43);
            let building = w.use_door_leaf(&p, DoorLeaf::Both, true).unwrap();
            assert!(building.plan.open && building.plan.outward);
            assert!(walk(&w, &mut p, -1., 48) < 22., "enter {layout:?} {ramp}");
            assert!(walk(&w, &mut p, 1., 96) > 31., "exit {layout:?} {ramp}");
        }
    }
}

#[test]
fn slope_pick_tracks_rotation_and_reveals_the_ground_after_removal() {
    for name in ["ramp-away", "ramp-toward", "east-studs", "west-studs"] {
        let mut w = house(DoorLayout::Left, 11, name);
        w.edit_terrain([1, 4], 11).unwrap();
        let p = Player::spawn(&w, [12., 11. / 3., 34.]).unwrap();
        let pos = p.state().position;
        let eye = [12., pos[1] + frustum_world::camera::EYE_HEIGHT, 34.];
        let t = w.mining_target(pos, eye, [0., -4., -6.], pos).unwrap();
        let id = t.brick.unwrap();
        let part = w.plot(APPROACH).unwrap().parts.pop().unwrap();
        assert_eq!(
            Some(id),
            frustum_world::WorldBrickId::from_plot(APPROACH, &part)
        );
        let point = t.point.unwrap();
        assert!(point[1] > t.min[1] && point[1] < t.max[1]);
        w.mine_brick_for_player(&p, id, point, |_, _, _| Ok(()))
            .unwrap();
        assert!(w
            .mining_target(pos, eye, [0., -4., -6.], pos)
            .unwrap()
            .brick
            .is_none());
    }
}
