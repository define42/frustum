#![cfg(not(target_arch = "wasm32"))]

use frustum_brick::{architecture::Piece, id::BrickId};
use frustum_content::{Pack, Registry};
use frustum_world::{
    camera, chunk_of, origin, Changes, DoorLayout, DoorLeaf, DoorOverride, Input, Kind, Palette,
    Paving, Plan, Player, Structure, World, PLOT_STUDS,
};
use std::path::Path;
use std::sync::OnceLock;

fn pack() -> Pack {
    static PACK: OnceLock<Vec<u8>> = OnceLock::new();
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples/world/content");
    Pack::from_bytes(PACK.get_or_init(|| Registry::load(path).unwrap().compile().unwrap())).unwrap()
}

fn house(id: &str, plot: [i32; 2]) -> Structure {
    Structure {
        template: None,
        id: id.into(),
        plot,
        elevation: 9,
        plan: Plan::default(),
    }
}

fn harbor() -> World {
    let save: Changes =
        serde_json::from_str(include_str!("../../../examples/world/harbor.json")).unwrap();
    World::restore(save, pack()).unwrap()
}

fn natural_home(world: &World) -> Structure {
    (-8..=8)
        .flat_map(|z| (-8..=8).map(move |x| [x, z]))
        .filter_map(|chunk| world.building_at(origin(chunk).unwrap().map(|n| n + 3)))
        .find(|b| {
            b.plan.kind == Kind::House
                && b.template
                    .as_deref()
                    .is_some_and(|id| world.pack().generator(id).is_some())
        })
        .expect("a generated home near the grassland start")
}

// From the hall, sidestep to the left-hand flight, climb to the back wall
// and follow the landing to the middle window. Brake before each turn.
fn climb_house(world: &World, player: &mut Player, inward: [f64; 2]) {
    let left = [inward[1], -inward[0]];
    let right = [-left[0], -left[1]];
    for (movement, steps) in [(left, 56), (inward, 110), (right, 56)] {
        walk_and_stop(world, player, movement, steps);
    }
}

fn walk_and_stop(world: &World, player: &mut Player, movement: [f64; 2], steps: usize) {
    for tick in 0..steps + 8 {
        player.step(
            world,
            Input {
                movement: if tick < steps { movement } else { [0.; 2] },
                ..Input::default()
            },
        );
        let state = player.state();
        assert!(state.grounded && player.has_clearance(world), "{state:?}");
    }
}

#[test]
fn generated_home_has_a_walkable_entrance_stairs_and_persistent_door() {
    check_home_entrance(World::new_with_version(29_836, pack(), 1).unwrap());
    check_home_entrance(World::new(201, pack()).unwrap());
}

fn check_home_entrance(mut world: World) {
    let home = natural_home(&world);
    assert_eq!(home.plan.kind, Kind::House);
    assert_eq!(home.plan.entrance_layout(), DoorLayout::Left);
    assert!(home.plan.open);
    assert_eq!(world.building_size(&home.id), Some([3, 3]));
    assert!(world.changes().buildings.is_empty());

    // Start in the plot immediately outside the entrance, facing inward.
    let movement = [[0., -1.], [1., 0.], [0., 1.], [-1., 0.]][usize::from(home.plan.direction)];
    let center = home.plot.map(|n| f64::from(n * PLOT_STUDS) + 12.);
    let approach = std::array::from_fn(|i| center[i] - 16. * movement[i]);
    let mut player = world.spawn_player(approach).unwrap();
    let [x, _, z] = player.state().position;
    assert_eq!([x, z], approach);
    let walk = Input {
        movement,
        ..Input::default()
    };
    walk_and_stop(&world, &mut player, movement, 76);
    assert_eq!(
        player.state().position[1],
        f64::from(home.elevation + 4) / 3.
    );
    climb_house(&world, &mut player, movement);
    let upstairs = player.state();
    assert_eq!(upstairs.respawns, 0);
    assert!(upstairs.grounded);
    assert_eq!(upstairs.position[1], f64::from(home.elevation + 28) / 3.);

    let mut outside = world.spawn_player(approach).unwrap();
    assert!(!world.use_door(&outside).unwrap().plan.open);
    let mut restored = World::restore(world.changes().clone(), pack()).unwrap();
    assert!(!restored.building_at(home.plot).unwrap().plan.open);
    // The open house has no saved plan. Both directions still need to
    // detect a player between the single door's endpoints.
    let [u, v] = entrance_point(home.plan.direction, 0., 8.);
    let inside = Player::spawn(
        &restored,
        [
            center[0] + u - 12.,
            f64::from(home.elevation + 4) / 3.,
            center[1] + v - 12.,
        ],
    )
    .unwrap();
    assert!(restored
        .use_door_leaf(&inside, DoorLeaf::Both, true)
        .is_err());
    assert!(!restored.building_at(home.plot).unwrap().plan.open);
    for _ in 0..80 {
        outside.step(&restored, walk);
    }
    assert_eq!(
        outside.state().position[1],
        f64::from(home.elevation + 5) / 3.
    );
    assert!(restored.use_door(&outside).unwrap().plan.open);
    assert!(restored.changes().buildings.is_empty());
    assert!(restored.use_door(&inside).is_err());
    assert!(restored.changes().buildings.is_empty());
    restored.remove_building(&home.id).unwrap();
    let mut cleared = World::restore(restored.changes().clone(), pack()).unwrap();
    assert!(cleared.building_at(home.plot).is_none());
    cleared.regenerate_chunk(chunk_of(home.plot)).unwrap();
    assert_eq!(cleared.building_at(home.plot).unwrap(), home);
}

#[test]
fn generated_designs_match_their_plans_and_survive_regeneration() {
    use frustum_brick::{Shape, DOOR_DESIGNS};
    let world = World::new(201, pack()).unwrap();
    let mut seen = [false; DOOR_DESIGNS.len()];
    for chunk in (-16..=16).flat_map(|z| (-16..=16).map(move |x| [x, z])) {
        let Some(home) = world.building_at(origin(chunk).unwrap().map(|n| n + 3)) else {
            continue;
        };
        let Some(generator) = home
            .template
            .as_deref()
            .and_then(|id| world.pack().generator(id))
        else {
            continue;
        };
        assert_eq!(generator.kind, home.plan.kind);
        assert_eq!(generator.palette, home.plan.palette);
        let index = home.plan.door_design;
        let leaves: Vec<_> = world
            .chunk(chunk)
            .unwrap()
            .parts
            .into_iter()
            .filter_map(|part| {
                let p = BrickId::try_from(part.brick_id).unwrap().decode();
                (p.shape_type == Shape::Door as u8).then_some((
                    p.door_design,
                    p.studs_x,
                    p.direction,
                ))
            })
            .collect();
        let mut expected = vec![(index, 4, home.plan.direction)];
        if home.plan.entrance_layout() == DoorLayout::Double {
            expected.push((index, 4, (home.plan.direction + 2) % 4));
        }
        let mut leaves = leaves;
        expected.sort_unstable();
        leaves.sort_unstable();
        assert_eq!(leaves, expected);
        seen[usize::from(index)] = true;
        if seen.iter().all(|v| *v) {
            break;
        }
    }
    assert!(seen.iter().all(|v| *v));
}

#[test]
fn opening_a_saved_v1_door_restores_the_original_generated_house() {
    // Save an override with the active pack, then reopen the door. This
    // should remove the override and reveal the original generated house.
    let mut original = World::new_with_version(29836, pack(), 1).unwrap();
    original.set_door("home--1x0", false).unwrap();
    let saved = original.changes();
    let mut world = World::restore(saved.clone(), pack()).unwrap();
    let mut home = saved.buildings[0].clone();
    assert_eq!(world.building_at(home.plot).unwrap(), home);
    world.set_door(&home.id, true).unwrap();
    assert!(world.changes().buildings.is_empty());
    assert_eq!(world.changes().generator_version, 1);
    home.plan.open = true;
    assert_eq!(world.building_at(home.plot).unwrap(), home);
}

// Rotate a position around the centre of a 24×24 house at the origin.
// The north and west approaches are in neighbouring chunks.
fn entrance_point(direction: u8, across: f64, toward_street: f64) -> [f64; 2] {
    let (mut x, mut z) = (across, toward_street);
    for _ in 0..direction {
        (x, z) = (-z, x);
    }
    [12. + x, 12. + z]
}

#[test]
fn generated_door_clearance_matches_saved_houses_in_every_rotation() {
    for (seed, version) in [(29_836, 1), (201, 2)] {
        let world = World::new_with_version(seed, pack(), version).unwrap();
        let mut seen = [false; 4];
        for chunk in (-16..=16).flat_map(|z| (-16..=16).map(move |x| [x, z])) {
            let Some(home) = world.building_at(origin(chunk).unwrap().map(|n| n + 3)) else {
                continue;
            };
            if home.plan.kind != Kind::House || world.building_size(&home.id) != Some([3, 3]) {
                continue;
            }
            let direction = home.plan.direction;
            if seen[usize::from(direction)] {
                continue;
            }
            seen[usize::from(direction)] = true;
            let [u, v] = home.plot.map(|p| f64::from(p * PLOT_STUDS));
            let y = f64::from(home.elevation) / 3.;
            let at = |across, distance| {
                let [x, z] = entrance_point(direction, across, distance);
                [u + x, y, v + z]
            };
            let mut saved = world.clone();
            saved.set_door(&home.id, false).unwrap();
            // The four-stud door pivots 1.85 studs left of centre. A
            // dormant checkpoint can sit between the three resting poses.
            let arc = at(0., 13.75);
            let street = at(-1.85, 14.);
            let room = at(-1.85, 8.);
            let closed = at(0., 10.5);
            for w in [&world, &saved] {
                assert!(!w.door_blocks_respawn(arc));
                for pose in [street, room, closed] {
                    assert!(w.door_blocks_respawn(pose));
                }
                // There is no second leaf swinging out on the right.
                assert!(!w.door_blocks_respawn(at(1.85, 14.)));
            }
            // A new player should be able to close and pull immediately,
            // even when the first interaction creates the saved plan.
            let near = [arc[0], arc[2]];
            let player = world.spawn_player(near).unwrap();
            assert_ne!(player.state().position, arc);
            assert_eq!(player.state(), saved.spawn_player(near).unwrap().state());
            let mut live = world.clone();
            assert!(!live.use_door(&player).unwrap().plan.open);
            assert!(
                live.use_door_leaf(&player, DoorLeaf::Both, true)
                    .unwrap()
                    .plan
                    .outward
            );
            live.remove_building(&home.id).unwrap();
            assert!(!live.door_blocks_respawn(street));
            if seen.iter().all(|v| *v) {
                break;
            }
        }
        assert!(seen.iter().all(|v| *v));
    }
}

fn closed_house(plan: Plan) -> (World, Player, Player) {
    let mut world = World::new(201, pack()).unwrap();
    let at = |distance| entrance_point(plan.direction, 0., distance);
    let [x, z] = at(16.);
    // Clear the inward sweep of either a centred door or a pair.
    let [u, v] = at(5.5);
    let approach = [x, z].map(|n| (n / f64::from(PLOT_STUDS)).floor() as i32);
    world.edit_terrain(approach, 9).unwrap();
    world
        .place_building(Structure {
            plan: Plan {
                open: false,
                ..plan
            },
            ..house("test", [0, 0])
        })
        .unwrap();
    let outside = Player::spawn(&world, [x, 3., z]).unwrap();
    let inside = Player::spawn(&world, [u, 13. / 3., v]).unwrap();
    (world, outside, inside)
}

#[test]
fn doors_swing_away_from_either_side_unless_reversed_in_every_rotation() {
    use frustum_physics::Scene;
    for direction in 0..4 {
        let (mut world, outside, inside) = closed_house(Plan {
            direction,
            door_layout: DoorLayout::Double,
            ..Plan::default()
        });
        for (player, indoors) in [(&outside, false), (&inside, true)] {
            for reverse in [false, true] {
                let outward = indoors != reverse;
                let opened = world
                    .use_door_leaf(player, DoorLeaf::Both, reverse)
                    .unwrap();
                assert!(opened.door_open(DoorLeaf::Both));
                assert_eq!(opened.plan.outward, outward);
                assert!(opened.plan.right_door.is_none());
                // At chest height, probe each tip. An outward leaf reaches
                // more than two studs beyond the plot that owns its hinge.
                for across in [-3.85, 3.85] {
                    for (distance, expected) in [(7., !outward), (14.2, outward)] {
                        let point = entrance_point(direction, across, distance);
                        let mut hit = false;
                        world.visit(point, point, &mut |c| {
                            hit |= c.min[1] < 6. && c.max[1] > 6.;
                        });
                        assert_eq!(hit, expected, "direction {direction} at {point:?}");
                    }
                }
                assert!(!world.use_door(player).unwrap().door_open(DoorLeaf::Both));
            }
        }
    }
}

#[test]
fn separate_leaf_changes_and_opposite_swings_survive_a_save() {
    let right = DoorOverride {
        open: false,
        design: 4,
        handle_color: 25,
        tile: false,
        ..DoorOverride::default()
    };
    let (mut world, outside, inside) = closed_house(Plan {
        door_design: 2,
        handle_color: 3,
        door_layout: DoorLayout::Double,
        right_door: Some(right),
        ..Plan::default()
    });
    let first = world
        .use_door_leaf(&outside, DoorLeaf::Left, false)
        .unwrap();
    assert!(first.door_open(DoorLeaf::Left));
    assert!(!first.door_open(DoorLeaf::Both));
    assert_eq!(first.plan.handle_color, 3);
    assert_eq!(first.plan.right_door, Some(right));

    let both = world
        .use_door_leaf(&inside, DoorLeaf::Right, false)
        .unwrap();
    assert!(both.door_open(DoorLeaf::Both));
    assert_eq!(both.plan.primary_door(), first.plan.primary_door());
    assert_eq!(
        both.plan.right_door,
        Some(DoorOverride {
            open: true,
            outward: true,
            ..right
        })
    );
    let saved = serde_json::to_vec(world.changes()).unwrap();
    let mut restored = World::restore(serde_json::from_slice(&saved).unwrap(), pack()).unwrap();
    assert_eq!(restored.building_at([0, 0]), Some(both.clone()));
    assert_eq!(
        restored.chunk([0, 0]).unwrap(),
        world.chunk([0, 0]).unwrap()
    );
    let last = restored
        .use_door_leaf(&outside, DoorLeaf::Left, false)
        .unwrap();
    assert!(!last.door_open(DoorLeaf::Left));
    assert!(last.door_open(DoorLeaf::Right));
    assert_eq!(last.plan.right_door, both.plan.right_door);
    // A whole-door action opens only the remaining leaf, without turning
    // the already-open right one back towards the interior.
    assert_eq!(restored.use_door(&outside).unwrap(), both);
}

#[test]
fn pulling_a_leaf_into_the_player_does_not_change_the_door() {
    let (mut world, _, inside) = closed_house(Plan {
        door_layout: DoorLayout::Double,
        ..Plan::default()
    });
    // At this point the open left panel would clip the player's shoulder.
    let outside = Player::spawn(&world, [9.05, 3., 25.5]).unwrap();
    let before = world.changes().clone();
    assert!(world.use_door_leaf(&outside, DoorLeaf::Left, true).is_err());
    assert_eq!(world.changes(), &before);
    let first = world
        .use_door_leaf(&outside, DoorLeaf::Left, false)
        .unwrap();
    assert!(first.door_open(DoorLeaf::Left));
    assert!(!first.door_open(DoorLeaf::Right));
    // Opening the remaining leaf from inside must leave the first one clear
    // of the other player standing in the approach.
    let both = world.use_door(&inside).unwrap();
    assert_eq!(both.plan.primary_door(), first.plan.primary_door());
    assert!(both.door_open(DoorLeaf::Both));
    assert!(both.plan.right_door.unwrap().outward);
    assert!(outside.has_clearance(&world));
}

#[test]
fn moving_leaves_check_the_whole_player_in_both_directions() {
    for direction in 0..4 {
        for (outward, height, distance) in [(true, 3., 13.75), (false, 13. / 3., 8.)] {
            let (mut w, outside, inside) = closed_house(Plan {
                direction,
                door_layout: DoorLayout::Double,
                ..Plan::default()
            });
            let clear = if outward { outside } else { inside };
            let [x, z] = entrance_point(direction, -2., distance);
            let position = [x, height, z];
            // Both end poses fit, but the left leaf passes through this player.
            let player = Player::spawn(&w, position).unwrap();
            assert!(!w.door_blocks_respawn(position));
            for open in [true, false] {
                let before = w.changes().clone();
                assert!(w
                    .use_door_leaf(&player, DoorLeaf::Left, true)
                    .unwrap_err()
                    .contains("swing"));
                assert_eq!(w.changes(), &before);
                // The stationary leaf does not prevent using the other one.
                w.use_door_leaf(&player, DoorLeaf::Right, true).unwrap();
                // A former position in the arc cannot lock the door.
                let moved = Player::resume(&w, position, clear.state().position).unwrap();
                let result = w.use_door_leaf(&moved, DoorLeaf::Left, true).unwrap();
                assert_eq!(result.door_open(DoorLeaf::Left), open);
                assert!(player.has_clearance(&w));
            }
        }
    }
}

#[test]
fn sweep_includes_the_players_radius_but_respects_height_and_the_curved_tip() {
    let (closed, _, _) = closed_house(Plan::default());
    let mut inward = closed.clone();
    inward.set_door("test", true).unwrap();
    let mut outward = closed.clone();
    outward
        .set_door_leaf("test", DoorLeaf::Both, true, Some(true))
        .unwrap();
    // Both centres are beyond the 3.85-stud tip. Only the nearer cylinder
    // overlaps the curve. Both are inside the sweep's bounding rectangle.
    let shoulder = [14., 13. / 3., 20.];
    let check = |from: &World, to: &World, p| from.check_door_swings(to, std::iter::once(p));
    // Explicitly choosing the default hinge in the same edit must not
    // bypass the sweep check. The panel still moves around the same pin.
    let mut explicit = inward.clone();
    let mut house = explicit.building_at([0, 0]).unwrap();
    house.plan.door_layout = DoorLayout::Left;
    explicit.place_building(house).unwrap();
    for open in [&inward, &explicit] {
        assert!(check(&closed, open, shoulder).is_err());
        assert!(check(open, &closed, shoulder).is_err());
    }
    assert!(check(&closed, &inward, [14., 13. / 3., 19.]).is_ok());
    assert!(check(&closed, &inward, [14., 11., 20.]).is_ok());
    assert!(check(&closed, &outward, shoulder).is_ok());
    // Live edits can reverse a leaf in a single transaction.
    for p in [shoulder, [12., 3., 25.75]] {
        assert!(check(&inward, &outward, p).is_err());
        assert!(check(&outward, &inward, p).is_err());
        assert!(check(&outward, &outward, p).is_ok());
    }
}

#[test]
fn outward_swings_clear_smooth_tiles_but_stop_at_exposed_studs() {
    for door_tiles in [true, false] {
        let (mut w, _, _) = closed_house(Plan {
            door_layout: DoorLayout::Double,
            door_tiles,
            ..Plan::default()
        });
        let approach = [1, 3];
        // The panel starts above layer 14. Terrain and paving can have
        // identical walking heights but different clearance above the deck.
        w.edit_terrain(approach, 14).unwrap();
        let p = w.spawn_player([12., 28.]).unwrap();
        assert_eq!(p.state().position, [12., 14. / 3., 28.]);
        let before = w.changes().clone();
        assert!(w
            .use_door_leaf(&p, DoorLeaf::Left, true)
            .unwrap_err()
            .contains("blocked"));
        assert_eq!(w.changes(), &before);
        w.pave(approach, approach, 13, Paving::Path).unwrap();
        let paved = w.spawn_player([12., 28.]).unwrap();
        assert_eq!(paved.state().position, p.state().position);
        w.use_door_leaf(&paved, DoorLeaf::Left, true).unwrap();
        let open = w.changes().clone();
        assert!(w.edit_terrain(approach, 14).is_err());
        assert_eq!(w.changes(), &open);
        w.edit_terrain(approach, 13).unwrap();
        let mut old = w.changes().clone();
        old.edits[0].elevation = Some(14);
        let restored = World::restore(old, pack()).unwrap();
        let fixed = restored.building_at([0, 0]).unwrap();
        assert!(!fixed.plan.open && fixed.plan.outward);
        assert_eq!(fixed.plan.door_tiles, door_tiles);
    }
}

#[test]
fn single_doors_only_accept_whole_entrance_actions() {
    for door_layout in [DoorLayout::default(), DoorLayout::Left, DoorLayout::Right] {
        let (mut world, outside, inside) = closed_house(Plan {
            door_layout,
            ..Plan::default()
        });
        let before = world.changes().clone();
        for leaf in [DoorLeaf::Left, DoorLeaf::Right] {
            assert!(world.use_door_leaf(&outside, leaf, false).is_err());
            assert_eq!(world.changes(), &before);
        }
        let open = world.use_door(&inside).unwrap();
        assert!(open.plan.open && open.plan.outward);
        assert!(open.plan.right_door.is_none());
        assert_eq!(open.plan.door_layout, door_layout);
        assert!(!world.use_door(&outside).unwrap().plan.open);
        let reverse = world.use_door_leaf(&outside, DoorLeaf::Both, true).unwrap();
        assert_eq!(reverse, open);
    }
}

#[test]
fn outward_swings_respect_other_buildings_in_either_placement_order() {
    // At z=64 the leaf and the wall belong to different chunks.
    let mut w = World::new(201, pack()).unwrap();
    let mut front = house("front", [0, 5]);
    front.plan.door_layout = DoorLayout::Double;
    front.plan.open = false;
    let back = house("back", [0, 8]);
    w.place_building(front.clone()).unwrap();
    w.place_building(back.clone()).unwrap();
    let inside = Player::spawn(&w, [12., 13. / 3., 59.]).unwrap();
    let before = w.changes().clone();
    assert!(w.use_door(&inside).unwrap_err().contains("blocked"));
    assert_eq!(w.changes(), &before);
    assert!(w.use_door_leaf(&inside, DoorLeaf::Both, true).is_ok());
    w.remove_building("back").unwrap();
    w.edit_terrain([1, 8], 9).unwrap();
    w.set_door_leaf("front", DoorLeaf::Left, true, Some(true))
        .unwrap();
    let before = w.changes().clone();
    for edit in [
        w.edit_terrain([1, 8], 35),
        w.pave([0, 8], [2, 8], 15, Paving::Path),
        // The middle of the arc reaches this roof even though the final
        // open panel itself fits beside the cottage.
        w.place_structure([1, 8], "cottage"),
    ] {
        assert!(edit.unwrap_err().contains("blocked"));
        assert_eq!(w.changes(), &before);
    }

    // With no plot edit on the approach, the neighbouring building must
    // also respect the existing door even though its lots are disjoint.
    let mut bare = World::new(201, pack()).unwrap();
    front.elevation = 144;
    front.plan.outward = true;
    front.plan.open = true;
    bare.place_building(front).unwrap();
    let mut neighbour = back;
    neighbour.elevation = 144;
    let before = bare.changes().clone();
    assert!(bare
        .place_building(neighbour)
        .unwrap_err()
        .contains("blocked"));
    assert_eq!(bare.changes(), &before);
}

#[test]
fn blocked_tower_leaf_does_not_change_its_neighbour() {
    let mut w = World::new(201, pack()).unwrap();
    let mut tower = house("watch", [0, 0]);
    tower.plan.kind = Kind::Tower;
    tower.plan.open = false;
    tower.plan.handle_color = 6;
    w.edit_terrain([0, 2], 30).unwrap();
    w.edit_terrain([1, 2], 9).unwrap();
    w.place_building(tower).unwrap();
    let old = w.changes().clone();
    assert!(w
        .set_door_leaf("watch", DoorLeaf::Both, true, Some(true))
        .is_err());
    assert_eq!(w.changes(), &old);
    w.set_door_leaf("watch", DoorLeaf::Right, true, Some(true))
        .unwrap();
    let open = w.building_at([0, 0]).unwrap();
    assert!(open.door_open(DoorLeaf::Right));
    assert!(!open.door_open(DoorLeaf::Left));

    // Pre-fix saves could have a leaf inside raised terrain.
    let mut legacy = old;
    legacy.buildings[0].plan.open = true;
    legacy.buildings[0].plan.outward = true;
    let restored = World::restore(legacy, pack()).unwrap();
    let fixed = restored.building_at([0, 0]).unwrap();
    assert!(!fixed.door_open(DoorLeaf::Left));
    assert_eq!(fixed.plan.right_door, open.plan.right_door);
    assert_eq!(fixed.plan.handle_color, 6);
    assert!(fixed.plan.outward);
    assert_eq!(
        World::restore(restored.changes().clone(), pack())
            .unwrap()
            .changes(),
        restored.changes()
    );
}

#[test]
fn old_facing_entrances_are_repaired_in_one_load_in_either_order() {
    let w = World::new(201, pack()).unwrap();
    let mut a = house("a", [0, 0]);
    a.plan.door_layout = DoorLayout::Left;
    a.plan.outward = true;
    let mut b = house("b", [0, 3]);
    b.plan.door_layout = DoorLayout::Double;
    b.plan.outward = true;
    b.plan.direction = 2;
    // The pair is initially obstructed by the single entrance's side walls.
    // Once the pair closes, its panels block the opposite leaf too.
    let mut old = w.changes().clone();
    old.buildings = vec![a, b];
    let repaired = World::restore(old.clone(), pack())
        .unwrap()
        .changes()
        .clone();
    assert!(repaired
        .buildings
        .iter()
        .all(|b| !b.plan.open && b.plan.right_door.is_none()));
    old.buildings.reverse();
    for save in [old, repaired.clone()] {
        assert_eq!(World::restore(save, pack()).unwrap().changes(), &repaired);
    }
}

#[test]
fn a_tower_spawn_beyond_interaction_distance_clears_the_inward_swing() {
    let mut w = World::new(201, pack()).unwrap();
    let mut tower = house("tower", [0, 0]);
    tower.plan.kind = Kind::Tower;
    tower.plan.open = false;
    w.place_building(tower).unwrap();
    assert!(w.nearby_door([3.5, 13. / 3., 9.9]).is_none());
    let p = w.spawn_player([3.5, 9.9]).unwrap();
    w.set_door("tower", true).unwrap();
    assert!(p.has_clearance(&w));
}

#[test]
fn street_spawns_clear_single_doors_in_both_hinge_layouts() {
    for direction in 0..4 {
        for (door_layout, x) in [(DoorLayout::Left, -2.), (DoorLayout::Right, 2.)] {
            let (mut w, _, _) = closed_house(Plan {
                direction,
                door_layout,
                ..Plan::default()
            });
            let requested = entrance_point(direction, x, 14.);
            assert!(w.door_blocks_respawn([requested[0], 3., requested[1]]));
            let p = w.spawn_player(requested).unwrap();
            let [u, _, v] = p.state().position;
            assert_ne!(requested, [u, v]);
            assert_eq!(w.spawn_player([u, v]).unwrap().state(), p.state());
            assert!(
                w.use_door_leaf(&p, DoorLeaf::Both, true)
                    .unwrap()
                    .plan
                    .outward
            );
            assert!(p.has_clearance(&w));
        }
    }

    // The corner of the open panel reaches just past the circular tip.
    let (w, _, _) = closed_house(Plan {
        door_layout: DoorLayout::Left,
        ..Plan::default()
    });
    assert!(w.door_blocks_respawn([10.28, 3., 27.349]));
    let spawn = w.spawn_player([10.28, 27.349]).unwrap();
    assert!(!w.door_blocks_respawn(spawn.state().position));

    for (id, near) in [("orchard-house", [58., 18.]), ("ferry-house", [22., -62.])] {
        let mut w = harbor();
        let p = w.spawn_player(near).unwrap();
        assert_eq!(w.nearby_door(p.state().position).unwrap().id, id);
        assert!(!w.use_door(&p).unwrap().plan.open);
        assert!(
            w.use_door_leaf(&p, DoorLeaf::Both, true)
                .unwrap()
                .plan
                .outward
        );
    }
}

#[test]
fn editing_one_plot_suppresses_the_whole_generated_home_until_regeneration() {
    check_home_regeneration(World::new_with_version(29_836, pack(), 1).unwrap());
    check_home_regeneration(World::new(201, pack()).unwrap());
}

fn check_home_regeneration(mut world: World) {
    let home = natural_home(&world);
    let chunk = chunk_of(home.plot);
    let original = world.chunk(chunk).unwrap();
    assert_eq!(
        original
            .plots
            .iter()
            .filter(|p| p.feature == Some(format!("building.{}", home.id)))
            .count(),
        9
    );
    let opposite = home.plot.map(|n| n + 2);
    assert_eq!(world.building_at(opposite).unwrap(), home);
    world.edit_terrain(home.plot, home.elevation).unwrap();
    assert!(world.building_at(opposite).is_none());
    let edited = world.chunk(chunk).unwrap();
    let feature = format!("building.{}", home.id);
    assert!(edited
        .plots
        .iter()
        .all(|plot| plot.feature.as_ref() != Some(&feature)));
    world.regenerate_chunk(chunk).unwrap();
    assert_eq!(world.chunk(chunk).unwrap(), original);
}

#[test]
fn one_house_is_whole_across_four_chunks_and_survives_reload() {
    let mut w = World::new(42, pack()).unwrap();
    let plan = house("home", [-1, -1]);
    let original = w.chunk([-1, -1]).unwrap();
    w.place_building(plan.clone()).unwrap();
    let buildings = frustum_architecture::generate_at(&plan.plan, plan.plot).unwrap();
    let restored = World::restore(w.changes().clone(), pack()).unwrap();
    let mut keys = std::collections::BTreeMap::new();
    for x in -1..=0 {
        for z in -1..=0 {
            let chunk = w.chunk([x, z]).unwrap();
            assert_eq!(restored.chunk([x, z]).unwrap(), chunk);
            let mut found = false;
            for part in chunk.parts {
                let Some((_, key)) = part.key.split_once("/building.home/") else {
                    continue;
                };
                let [u, y, v] = part.at;
                let [width, depth] = Piece::new(
                    [0; 3],
                    BrickId::try_from(part.brick_id).unwrap().brick().unwrap(),
                )
                .footprint();
                assert!(u >= 0 && v >= 0 && u + width <= 64 && v + depth <= 64);
                assert!(keys
                    .insert(
                        key.to_owned(),
                        ([u + x * 64 + 8, y - 9, v + z * 64 + 8], part.brick_id)
                    )
                    .is_none());
                found = true;
            }
            assert!(found);
        }
    }
    assert_eq!(keys.len(), buildings.parts.len());
    for part in buildings.parts {
        assert_eq!(keys[&part.key], (part.at, part.brick_id));
    }
    w.regenerate_chunk([0, 0]).unwrap();
    assert!(w.changes().buildings.is_empty());
    assert_eq!(w.chunk([-1, -1]).unwrap(), original);
}

#[test]
fn reservations_reject_partial_writes_and_release_the_old_site() {
    let mut w = World::new(42, pack()).unwrap();
    w.place_building(house("home", [-1, -1])).unwrap();
    w.pave([0, 2], [0, 6], 9, Paving::Road).unwrap();
    let before = w.changes().clone();
    assert!(w.pave([-5, 0], [5, 0], 9, Paving::Path).is_err());
    assert!(w
        .pave([i32::MIN, 0], [i32::MAX, 0], 9, Paving::Road)
        .is_err());
    assert!(w.pave([0, 1], [1, 2], 9, Paving::Road).is_err());
    assert!(w.place_building(house("other", [1, 1])).is_err());
    assert!(w.place_building(house("home", [0, 3])).is_err());
    assert!(w.place_building(house("home", [i32::MAX - 1, 0])).is_err());
    assert!(w.place_structure([1, 1], "oak").is_err());
    assert!(w.edit_terrain([0, 0], 7).is_err());
    assert_eq!(&before, w.changes());
    let mut duplicate = before;
    duplicate.buildings.push(house("home", [10, 10]));
    assert!(World::restore(duplicate, pack()).is_err());
    w.place_building(house("home", [i32::MAX - 2, i32::MIN]))
        .unwrap();
    assert!(w.building_at([1, 1]).is_none());
    assert_eq!(w.building_at([i32::MAX, i32::MIN]).unwrap().id, "home");
    w.remove_building("home").unwrap();
    assert!(w.building_at([i32::MAX, i32::MIN]).is_none());
}

#[test]
fn from_street_through_the_door_and_up_to_a_view_of_the_harbor() {
    let mut w = harbor();
    let mut p = w.spawn_player([4., 36.]).unwrap();
    assert_eq!(p.state().position, [4., 10. / 3., 36.]);
    let north = Input {
        movement: [0., -1.],
        ..Default::default()
    };
    assert!(w.use_door(&p).is_err());
    w.set_door("harbor-house", false).unwrap();
    for _ in 0..200 {
        p.step(&w, north);
    }
    let [_, _, z] = p.state().position;
    // Closed leaf at z = 14.5 plus its half-thickness and player radius.
    assert!((z - 15.64).abs() < 1e-6, "{:?}", p.state());
    assert!(w.use_door(&p).unwrap().plan.open);
    walk_and_stop(&w, &mut p, north.movement, 6);
    assert!(p.state().position[2] < 15.);
    assert!(w.use_door(&p).is_err());
    assert!(w.building_at([0, 0]).unwrap().plan.open);
    walk_and_stop(&w, &mut p, north.movement, 39);
    assert_eq!(p.state().position[1], 13. / 3.);
    climb_house(&w, &mut p, north.movement);
    let state = p.state();
    assert!((state.position[0] - 4.).abs() < 1e-8, "{state:?}");
    assert_eq!(state.position[1..], [37. / 3., -5.]);
    assert_eq!(state.respawns, 0);
    let view = camera::first_person(state.position, 0., 0.);
    assert!(!view.show_avatar);
    assert!(view.target[2] < view.eye[2]);
    // At eye height the solid north wall must be clear glass.
    let plot = w.visible_plot([0, -1]).unwrap();
    let layer = (view.eye[1] * 3.).floor() as i32 - plot.surface.elevation;
    let mut panes = 0;
    for part in plot.feature.unwrap().parts {
        let id = BrickId::try_from(part.brick_id).unwrap();
        let brick = id.brick().unwrap();
        let [x, y, z] = part.at;
        let [width, _] = Piece::new([0; 3], brick).footprint();
        let height = if brick.height == frustum_brick::Height::Full {
            4
        } else {
            1
        };
        if (x..x + width).contains(&4) && (y..y + height).contains(&layer) && z < 3 {
            assert_eq!(id.decode().transmission, 7);
            panes += 1;
        }
    }
    assert_eq!(panes, 1);
}

#[test]
fn stairs_follow_each_rotated_flight_continuously_in_both_directions() {
    use frustum_physics::Player;
    let mut w = World::new(201, pack()).unwrap();
    for kind in [Kind::House, Kind::Shop, Kind::Tower] {
        for direction in 0..4 {
            let mut building = house("test", [-1, -1]);
            building.plan.kind = kind;
            building.plan.direction = direction;
            w.place_building(building).unwrap();
            let width = if kind == Kind::Tower { 16. } else { 24. };
            let depth = if kind == Kind::House { 24. } else { 16. };
            for upper in [false, true] {
                if upper && kind != Kind::Tower {
                    continue;
                }
                let (mut x, mut z, mut dz, layer) = if upper {
                    (4., 3., 1., 28)
                } else if kind == Kind::House {
                    (4., 18., -1., 4)
                } else {
                    (width / 2., depth - 4., -1., 4)
                };
                let (mut dx, mut d, mut a) = (0., depth, width);
                for _ in 0..direction {
                    (x, z) = (d - z, x);
                    (dx, dz) = (-dz, dx);
                    (d, a) = (a, d);
                }
                let base = f64::from(9 + layer) / 3.;
                let start = [x - 8., base, z - 8.];
                let mut p = Player::spawn(&w, start).unwrap();
                for sign in [1., -1.] {
                    let input = Input {
                        movement: [sign * dx, sign * dz],
                        sprint: true,
                        jump: false,
                    };
                    let end = if sign > 0. { base + 8. } else { base };
                    let mut rises = 0;
                    for _ in 0..80 {
                        let y = p.state().position[1];
                        p.step(&w, input);
                        let state = p.state();
                        let rise = sign * (state.position[1] - y);
                        assert!(state.grounded && p.has_clearance(&w), "{state:?}");
                        // House floors use smooth tiles at both ends of the
                        // flight. The stair treads themselves remain studded.
                        let on_slope = state.position[1] > base && state.position[1] < base + 8.;
                        if kind != Kind::House || on_slope {
                            assert_eq!(state.sole_lift, 0.22, "{kind:?} {direction} {state:?}");
                        }
                        assert!(
                            (-1e-8..0.38).contains(&rise),
                            "{kind:?} {direction} {state:?}"
                        );
                        rises += usize::from(rise > 0.);
                        if (state.position[1] - end).abs() < 1e-8 {
                            break;
                        }
                    }
                    assert!(rises >= 20);
                    assert!((p.state().position[1] - end).abs() < 1e-8);
                    // Stop on the landing before turning around.
                    for _ in 0..12 {
                        p.step(&w, Input::default());
                    }
                }
            }
        }
    }
}

#[test]
fn furnished_house_has_clear_routes_on_both_floors() {
    let ground = 13. / 3.;
    let upper = 37. / 3.;
    for palette in [Palette::Classic, Palette::Coastal, Palette::Orchard] {
        let mut world = World::new(201, pack()).unwrap();
        let mut home = house("home", [0, 0]);
        home.plan.palette = palette;
        world.place_building(home).unwrap();
        let mut player = Player::spawn(&world, [12., ground, 19.]).unwrap();
        // Walk around the end of the coffee table to the sofa and back.
        walk_and_stop(&world, &mut player, [0., -1.], 13);
        walk_and_stop(&world, &mut player, [1., 0.], 35);
        assert!((player.state().position[0] - 17.).abs() < 0.1);
        assert_eq!(player.state().position[1], ground);
        walk_and_stop(&world, &mut player, [-1., 0.], 35);
        // Take the aisle from the sink past the cooker to the fridge.
        walk_and_stop(&world, &mut player, [0., -1.], 78);
        assert!((player.state().position[2] - 6.).abs() < 0.2);
        walk_and_stop(&world, &mut player, [1., 0.], 56);
        assert!((player.state().position[0] - 20.).abs() < 0.1);
        assert_eq!(player.state().position[1], ground);
        walk_and_stop(&world, &mut player, [-1., 0.], 56);
        walk_and_stop(&world, &mut player, [0., 1.], 78);
        climb_house(&world, &mut player, [0., -1.]);
        assert_eq!(player.state().position[1], upper);
        // From the window, walk between the vanity and the toilet. The
        // east wall lines up the two-stud player with the shower screen.
        walk_and_stop(&world, &mut player, [-1., 0.], 7);
        walk_and_stop(&world, &mut player, [0., 1.], 24);
        walk_and_stop(&world, &mut player, [1., 0.], 75);
        assert_eq!(player.state().position[0], 21.);
        assert!((player.state().position[2] - 6.5).abs() < 0.2);
        walk_and_stop(&world, &mut player, [0., -1.], 17);
        assert_eq!(player.state().position[1], 38. / 3.); // One Quad up onto the shower tray.
        assert!(
            (player.state().position[2] - 4.).abs() < 0.1,
            "{:?}",
            player.state()
        );
        walk_and_stop(&world, &mut player, [0., 1.], 17);
        walk_and_stop(&world, &mut player, [-1., 0.], 71);
        // Follow the tiled walkway to the bed. The studded band should
        // change the visual boot offset twice without changing floor height.
        assert_eq!(player.state().sole_lift, 0.);
        let mut crossed_studs = false;
        for _ in 0..56 {
            player.step(
                &world,
                Input {
                    movement: [0., 1.],
                    ..Input::default()
                },
            );
            let state = player.state();
            assert!(state.grounded && (state.position[1] - upper).abs() < 1e-8);
            crossed_studs |= state.sole_lift == 0.22;
        }
        assert!(crossed_studs);
        assert!((player.state().position[2] - 14.).abs() < 0.2);
        assert_eq!(player.state().sole_lift, 0.);
        assert_eq!(player.state().respawns, 0);
    }
}

#[test]
fn current_stair_checkpoint_restores_position_and_dry_spawn() {
    use frustum_physics::Player;
    let mut world = World::new(201, pack()).unwrap();
    world.place_building(house("home", [0, 0])).unwrap();
    let start = [4., 13. / 3., 19.];
    let mut player = Player::spawn(&world, start).unwrap();
    for _ in 0..36 {
        player.step(
            &world,
            Input {
                movement: [0., -1.],
                ..Input::default()
            },
        );
    }
    let position = player.state().position;
    let [x, y, z] = position;
    assert!(y > start[1] && y < start[1] + 8.);
    let mut restored = Player::resume(&world, start, position).unwrap();
    assert_eq!(restored.state().position, position);
    assert!(Player::resume(&world, start, [x, y + 0.1, z]).is_err());
    restored.respawn();
    assert_eq!(restored.state().position, start);
}

#[test]
fn smooth_house_stairs_keep_the_last_half_step_for_the_chase_camera() {
    use frustum_physics::Player;
    let mut world = World::new(201, pack()).unwrap();
    world.place_building(house("home", [0, 0])).unwrap();
    // The front of the player's footprint is halfway up the eleven-stud run.
    let feet = [4., 13. / 3. + 4., 11.5];
    let player = Player::spawn(&world, feet).unwrap();
    assert!(player.has_clearance(&world));
    // Looking downhill, the horizontal chase arm clears the Full tread at Z=6
    // but stops just before the two Quad plates at Z=5.
    let frame = camera::chase(&world, feet, std::f64::consts::PI, 0., 14.);
    assert!(frame.show_avatar);
    assert!((6.0..7.0).contains(&frame.eye[2]), "{frame:?}");
}

#[test]
fn grassland_house_has_one_four_by_four_stair_support_across_the_plot_seam() {
    use frustum_physics::{Collider, Scene};
    let world = World::new(201, pack()).unwrap();
    // The rotated staircase crosses the plot boundary at X = -88.
    let house = world.building_at([-12, 4]).unwrap();
    assert_eq!(
        (house.plot, house.plan.direction, house.elevation),
        ([-13, 2], 1, 12)
    );
    let plot = [-12, 2];
    let feature = world.visible_plot(plot).unwrap().feature.unwrap();
    let masks = world.stud_coverage_at(plot, &feature);
    let i = feature
        .parts
        .iter()
        .position(|p| p.at == [7, 16, 2])
        .unwrap();
    let part = &feature.parts[i];
    let brick = BrickId::try_from(part.brick_id).unwrap().brick().unwrap();
    assert_eq!(Piece::new(part.at, brick).footprint(), [4, 4]);
    // Only the leading row of studs is visible. The far column is covered
    // by a brick reaching across the same boundary.
    assert_eq!(masks.parts[i], 0x0e0e0e0e);
    assert_eq!(world.stud_coverage(&feature).parts, masks.parts);

    let support = Collider::solid([-89., 28. / 3., 18.], [-85., 32. / 3., 22.]);
    for (x0, x1) in [(-88.5, -88.5), (-88., -88.), (-85.5, -85.5), (-94., -83.)] {
        let mut hits = 0;
        world.visit([x0, 20.], [x1, 20.], &mut |c| {
            hits += usize::from(c == support);
        });
        assert_eq!(hits, 1, "X = {x0} to {x1}");
    }
    let scene = world.chunk([-2, 0]).unwrap();
    let parts: Vec<_> = scene
        .parts
        .iter()
        .filter(|p| {
            p.key.contains("/building.home--2x0/")
                && p.at[1] == 28
                && p.at[2] == 18
                && (39..43).contains(&p.at[0])
        })
        .collect();
    assert_eq!(parts.len(), 1);
    assert_eq!(parts[0].brick_id, part.brick_id);
}

#[test]
fn a_spanning_tower_step_is_solid_in_all_four_plots_but_counted_once() {
    use frustum_physics::{Collider, Scene};
    let mut world = World::new(201, pack()).unwrap();
    let mut tower = house("test", [-2, -2]);
    tower.plan.kind = Kind::Tower;
    world.place_building(tower).unwrap();
    let step = Collider::solid([-10., 13. / 3., -11.], [-6., 17. / 3., -6.]);
    for x in [-9.5, -8., -6.5] {
        for z in [-10.5, -8., -6.5] {
            let mut hits = Vec::new();
            world.visit([x, z], [x, z], &mut |c| {
                if c.min[1] == step.min[1] {
                    hits.push(c);
                }
            });
            assert_eq!(hits, [step], "{x}, {z}");
        }
    }
    let mut n = 0;
    world.visit([-12., -12.], [-4., -4.], &mut |c| {
        n += usize::from(c == step)
    });
    assert_eq!(n, 1);
}

#[test]
fn door_ids_are_above_thresholds_and_stable_through_swings() {
    for direction in 0..4 {
        for door_tiles in [true, false] {
            let (mut world, _, _) = closed_house(Plan {
                direction,
                door_tiles,
                ..Plan::default()
            });
            let chunk = world.chunk([0, 0]).unwrap();
            let ids: Vec<_> = chunk.brick_ids().collect();
            let anchors: std::collections::BTreeSet<_> = ids.iter().map(|id| id.anchor()).collect();
            assert_eq!(anchors.len(), chunk.parts.len());
            let find = |name| {
                chunk
                    .bricks()
                    .find_map(|(p, id)| (p.key.ends_with(name)).then_some(id))
            };
            let door = find("/door-left").unwrap();
            assert_eq!(door.y, u32::from(frustum_world::SEA_LEVEL) + 9 + 5);
            assert_eq!(
                BrickId::try_from(door.brick_id).unwrap().decode().direction,
                direction
            );
            assert_eq!(
                find("/threshold-left").map(|id| id.anchor()),
                door_tiles.then_some((door.x, door.y - 1, door.z))
            );
            world.set_door("test", true).unwrap();
            assert!(world
                .chunk([0, 0])
                .unwrap()
                .brick_ids()
                .any(|id| id == door));
        }
    }
}
