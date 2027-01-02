#![cfg(not(target_arch = "wasm32"))]

use frustum_content::{Asset, Pack, Reference, Registry};
use frustum_physics::{Collider, Scene, RADIUS};
use frustum_world::{Input, Kind, Paving, Plan, Player, Structure, World, PLOT_STUDS};
use std::path::Path;
use std::sync::OnceLock;

fn registry() -> Registry {
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../content");
    Registry::load(path).unwrap()
}

fn pack() -> Pack {
    static BYTES: OnceLock<Vec<u8>> = OnceLock::new();
    let bytes = BYTES.get_or_init(|| registry().compile().unwrap());
    Pack::from_bytes(bytes).unwrap()
}

fn world(seed: u32) -> World {
    World::new(seed, pack()).unwrap()
}

fn world_v1(seed: u32) -> World {
    World::new_with_version(seed, pack(), 1).unwrap()
}

fn at(world: &World, x: f64, z: f64) -> Vec<Collider> {
    let mut result = Vec::new();
    world.visit([x, z], [x, z], &mut |c| result.push(c));
    result
}

#[test]
fn spawn_is_deterministic_clear_and_stable_including_ocean_starts() {
    for (seed, near) in [
        (42, [0., 0.]),
        (201, [0., 0.]),
        (17_427, [4., 20.]),
        (62_346, [0., 0.]),
        (53, [-9_876_543_210.5, 15_000_000_001.]),
    ] {
        for w in [world_v1(seed), world(seed)] {
            let mut player = w.spawn_player(near).unwrap();
            let state = player.state();
            assert_eq!(state, w.spawn_player(near).unwrap().state());
            let [x, y, z] = state.position;
            let surface = w.sample([x, z].map(|v| (v / 8.).floor() as i32));
            assert!(surface.water.is_none());
            // The coarse plot sample can be above the player's actual terrace.
            let ground = w.terrain_at([x, z].map(|v| v.floor() as i64)).unwrap();
            assert_eq!(y, f64::from(frustum_world::elevation(ground.top)) / 3.);
            for _ in 0..60 {
                player.step(&w, Input::default());
            }
            assert_eq!(state, player.state());
        }
    }
}

#[test]
fn soles_follow_studs_across_flush_paving_without_changing_walk_height() {
    let mut w = world(42);
    // Both sides are studded. The middle plot has a smooth Quad over studs.
    w.edit_terrain([-1, 0], 9).unwrap();
    w.pave([0, 0], [0, 0], 8, Paving::Path).unwrap();
    w.edit_terrain([1, 0], 9).unwrap();
    let start = [-4., 3., 4.];
    let mut p = Player::spawn(&w, start).unwrap();
    assert_eq!(p.state().sole_lift, 0.22);
    let east = Input {
        movement: [1., 0.],
        ..Input::default()
    };
    for _ in 0..115 {
        p.step(&w, east);
        let state = p.state();
        let [x, y, _] = state.position;
        assert!(state.grounded);
        assert_eq!(y, 3.);
        // The circular footprint can overlap either seam. Neither the order
        // of the contacts nor the covered studs below the path should matter.
        let on_tile = (RADIUS..=8. - RADIUS).contains(&x);
        assert_eq!(state.sole_lift, if on_tile { 0. } else { 0.22 }, "x={x}");
    }
    assert!(p.state().position[0] > 10.);
    let restored = Player::resume(&w, start, [4., 3., 4.]).unwrap();
    assert_eq!(restored.state().sole_lift, 0.);
    let mut predicted = Player::from_snapshot(restored.state(), restored.controller_state());
    predicted.respawn();
    assert_eq!(predicted.state().position, start);
    assert_eq!(predicted.state().sole_lift, 0.22);
    predicted.step(
        &w,
        Input {
            jump: true,
            ..Input::default()
        },
    );
    assert!(!predicted.state().grounded);
    assert_eq!(predicted.state().sole_lift, 0.);
    for _ in 0..60 {
        predicted.step(&w, Input::default());
    }
    assert_eq!(predicted.state().position, start);
    assert_eq!(predicted.state().sole_lift, 0.22);
}

#[test]
fn stacked_ground_and_water_reflect_edits_and_regeneration() {
    let mut w = world_v1(42);
    let sea = Collider::water([0., -29. / 3., 0.], [8., 0., 8.]);
    let bed = Collider::solid(
        [
            0.,
            f64::from(frustum_world::elevation(frustum_world::BEDROCK)) / 3.,
            0.,
        ],
        [8., -29. / 3., 8.],
    );
    assert_eq!(at(&w, 4., 4.), [bed, sea]);
    assert!(Player::spawn(&w, [4., 0., 4.]).is_err());
    w.edit_terrain([0, 0], 144).unwrap();
    assert_eq!(
        at(&w, 4., 4.),
        [Collider::solid(
            [
                0.,
                f64::from(frustum_world::elevation(frustum_world::BEDROCK)) / 3.,
                0.
            ],
            [8., 48., 8.]
        )]
    );
    assert_eq!(
        w.spawn_player([4., 4.]).unwrap().state().position,
        [4., 48., 4.]
    );
    w.regenerate_chunk([0, 0]).unwrap();
    assert_eq!(at(&w, 4., 4.), [bed, sea]);
}

#[test]
fn interiors_support_spawns_without_operating_a_door_through_the_back_wall() {
    let mut w = world(42);
    for (id, plot) in [("north", [0, 0]), ("south", [0, 3])] {
        w.place_building(Structure {
            template: None,
            id: id.into(),
            plot,
            elevation: 3,
            plan: Plan::default(),
        })
        .unwrap();
    }
    // The requested spot is now the kitchen sink. Spawn in the aisle
    // between the counter and the breakfast table, still inside the house.
    let kitchen = w.spawn_player([12., 27.5]).unwrap();
    let [x, y, z] = kitchen.state().position;
    assert_eq!([x, y], [12., 7. / 3.]);
    assert!((30.0..=31.0).contains(&z) && kitchen.has_clearance(&w));
    // Both houses touch. Beside the sink the north door is within 6.5
    // studs of the player but the rear wall must prevent interaction.
    let p = Player::spawn(&w, [9., 7. / 3., 27.5]).unwrap();
    assert_eq!(p.state().position, [9., 7. / 3., 27.5]);
    assert!(w.nearby_door(p.state().position).is_none());
    assert!(w.use_door(&p).is_err());
    // The single door swings through the middle of the hall. Stand
    // clear of its entire arc to close it from the inside.
    let near = Player::spawn(&w, [12., 7. / 3., 43.]).unwrap();
    assert!(w.use_door(&near).unwrap_err().contains("swing"));
    let inside = Player::spawn(&w, [12., 7. / 3., 41.5]).unwrap();
    assert_eq!(w.use_door(&inside).unwrap().id, "south");
    assert!(w.building_at([0, 0]).unwrap().plan.open);

    // A start requested in the open doorway must remain safe after closing.
    let start = w.spawn_player([12., 22.25]).unwrap();
    w.set_door("north", false).unwrap();
    assert!(start.has_clearance(&w));
}

#[test]
fn rotated_buildings_offer_indoor_starts_clear_of_moving_panels() {
    let mut w = world(42);
    for kind in [Kind::House, Kind::Shop, Kind::Tower] {
        for direction in 0..4 {
            w.place_building(Structure {
                template: None,
                id: "home".into(),
                plot: [-3, -3],
                elevation: 3,
                plan: Plan {
                    kind,
                    direction,
                    ..Plan::default()
                },
            })
            .unwrap();
            let [width, depth] = w
                .building_size("home")
                .unwrap()
                .map(|n| f64::from(n * PLOT_STUDS));
            let p = w
                .spawn_player([width / 2. - 24., depth / 2. - 24.])
                .unwrap();
            let [x, y, z] = p.state().position;
            assert!((0.0..width).contains(&(x + 24.)) && (0.0..depth).contains(&(z + 24.)));
            assert_eq!(y, 7. / 3.);
            w.set_door("home", false).unwrap();
            assert!(p.has_clearance(&w));
        }
    }
}

#[test]
fn walking_across_negative_chunk_boundary_steps_up_six_quads_then_stops() {
    let mut w = world(42);
    for (x, height) in [(-9, 6), (-8, 12), (-7, 19)] {
        w.edit_terrain([x, -1], height).unwrap();
    }
    let mut player = w.spawn_player([-68., -4.]).unwrap();
    for _ in 0..120 {
        player.step(
            &w,
            Input {
                movement: [1., 0.],
                ..Input::default()
            },
        );
    }
    assert_eq!(player.state().position, [-56. - RADIUS, 4., -4.]);
    assert!(player.state().grounded);
}

#[test]
fn rotated_cottage_roof_and_walls_exclude_spawn_on_occupied_ground() {
    let mut w = world(42);
    for x in [-9, -8] {
        w.edit_terrain([x, -1], 8).unwrap();
    }
    w.place_structure([-9, -1], "cottage").unwrap();
    // The local 6 × 3 left roof is turned a quarter turn on a negative plot.
    assert!(at(&w, -70., -2.).contains(&Collider::solid([-71., 5., -7.], [-68., 19. / 3., -1.],)));
    assert!(Player::spawn(&w, [-68., 8. / 3., -4.]).is_err());
    let [x, y, z] = w.spawn_player([-67., -4.]).unwrap().state().position;
    assert!(x > -64. && x < -56.);
    assert_eq!([y, z], [8. / 3., -4.]);
}

#[test]
fn seated_figures_reach_past_both_plot_edges_after_rotation() {
    let mut assets: Vec<_> = registry().iter().cloned().collect();
    assets.push(Asset::Template {
        blueprint: Default::default(),
        placement: Default::default(),
        generator: None,
        id: "pair".into(),
        version: 1,
        parts: [("west", 0, 1), ("east", 7, 3)]
            .into_iter()
            .map(|(key, x, direction)| {
                Reference::brick(key, "0x173000AB62498404", [x, 0, 0], direction)
            })
            .collect(),
    });
    let bytes = Registry::new(assets).unwrap().compile().unwrap();
    let mut w = World::new(42, Pack::from_bytes(&bytes).unwrap()).unwrap();
    for x in -1..=1 {
        w.edit_terrain([x, 0], 3).unwrap();
    }
    w.place_structure([0, 0], "pair").unwrap();
    for x in [-1.125, 9.125] {
        let hits = at(&w, x, 4.);
        assert_eq!(hits.len(), 2);
        assert!(hits.iter().any(|c| c.min[1] == 1. && c.max[1] >= 6.043));
        assert!(Player::spawn(&w, [x, 1., 4.]).is_err());
    }
}

#[test]
fn signed_grid_edges_block_sprints_and_reject_invalid_spawns() {
    let mut w = world(42);
    let edge = -f64::from(i32::MIN) * f64::from(PLOT_STUDS);
    for (plot, sign) in [(i32::MIN, -1.), (i32::MAX, 1.)] {
        w.edit_terrain([plot, plot], 3).unwrap();
        let mut player = w.spawn_player([sign * (edge - 0.1); 2]).unwrap();
        for _ in 0..60 {
            player.step(
                &w,
                Input {
                    movement: [sign; 2],
                    sprint: true,
                    jump: false,
                },
            );
        }
        let limit = sign * (edge - RADIUS);
        assert_eq!(player.state().position, [limit, 1., limit]);
        assert_eq!(player.state().respawns, 0);
    }
    for value in [f64::NAN, f64::INFINITY, -edge - 1., edge] {
        assert!(w.spawn_player([value, 0.]).is_err());
    }
    let mut hits = Vec::new();
    w.visit([-edge; 2], [edge; 2], &mut |c| hits.push(c));
    assert_eq!(hits.len(), 1);
    assert!(!hits[0].water && hits[0].max[1] > 48.);
}

#[test]
fn wading_at_a_plot_edge_uses_the_shallow_side_for_jumping() {
    let w = world_v1(42);
    // At X = -240 the foot center belongs to plot -30. Its western
    // neighbour is deep enough to swim and is visited first.
    let mut p = Player::spawn(&w, [-240., 1. / 3., -332.]).unwrap();
    for (dz, ticks) in [(-1., 68), (0., 42)] {
        for _ in 0..ticks {
            p.step(
                &w,
                Input {
                    movement: [0., dz],
                    ..Input::default()
                },
            );
        }
    }
    let [x, y, z] = p.state().position;
    assert_eq!([x, y, (z / 8.).floor()], [-240., -2. / 3., -43.]);
    assert!(p.state().grounded);
    p.step(
        &w,
        Input {
            jump: true,
            ..Input::default()
        },
    );
    assert!(p.state().velocity[1] > 0.);
}

#[test]
fn walk_into_the_reef_dive_surface_and_get_back_to_dry_land() {
    let w = world_v1(42);
    let mut p = w.spawn_player([28., -60.]).unwrap();
    let mut go = |dz, dive, ticks| {
        for _ in 0..ticks {
            p.step(
                &w,
                Input {
                    movement: [0., dz],
                    sprint: dive,
                    jump: false,
                },
            );
            assert!(p.has_clearance(&w));
            assert_eq!(p.state().respawns, 0);
        }
        p.state()
    };
    let shallow = go(1., false, 75);
    assert!(shallow.grounded && shallow.position[1] < 0., "{shallow:?}");
    let swimming = go(1., false, 300);
    assert!(
        !swimming.grounded && swimming.position[1] < -3.8,
        "{swimming:?}"
    );
    let submerged = go(0., true, 100);
    assert!(submerged.position[1] < -4.65, "{submerged:?}");
    let afloat = go(0., false, 220);
    assert!((afloat.position[1] + 4.).abs() < 0.01, "{afloat:?}");
    let dry = go(-1., false, 400);
    assert!(dry.grounded && dry.position[1] > 0., "{dry:?}");
    assert_eq!(w.current([28., -36.]), [0., 0.]);
    let [x, z] = w.current([164., -116.]);
    assert!(x.hypot(z) > 1.);
}

#[test]
fn shoreline_solids_water_and_flow_follow_each_two_stud_cell() {
    check_shorelines(world_v1(42), [[4, -8], [21, -10], [53, 41]]);
    check_shorelines(world(201), [[-24, -30], [0, 55], [0, -6]]);
}

fn check_shorelines(w: World, plots: [[i32; 2]; 3]) {
    for (plot, kind) in plots.into_iter().zip(["ocean", "river", "lake"]) {
        let shore = w.visible_plot(plot).unwrap().shore.unwrap();
        assert_eq!(shore.kind, kind);
        assert!(shore.heights.iter().any(|&h| h > 0));
        assert!(shore.heights.iter().any(|&h| h < 0));
        let [u, v] = plot.map(|p| f64::from(p) * 8.);
        for (i, &h) in shore.heights.iter().enumerate() {
            let x = u + (i % 4) as f64 * 2.;
            let z = v + (i / 4) as f64 * 2.;
            // Even at an exact seam, the minimum corner belongs to this cell.
            assert_eq!(shore.height_at([x, z]), h);
            let current = w.current([x, z]);
            assert_eq!(current != [0.; 2], h < 0 && shore.kind == "river");
            let bed = f64::from(h) / 3.;
            let hits = at(&w, x + 1., z + 1.);
            assert_eq!(hits.len(), 1 + usize::from(h < 0));
            assert_eq!(
                hits[0],
                Collider::solid(
                    [
                        x,
                        f64::from(frustum_world::elevation(frustum_world::BEDROCK)) / 3.,
                        z
                    ],
                    [x + 2., bed, z + 2.],
                )
            );
            if h < 0 {
                assert_eq!(hits[1], Collider::water([x, bed, z], [x + 2., 0., z + 2.]));
            }
        }
    }
}

fn aim(w: &World, p: &Player, dir: [f64; 3]) -> frustum_world::MiningTarget {
    let feet = p.state().position;
    w.mining_target(
        feet,
        [
            feet[0],
            feet[1] + frustum_world::camera::EYE_HEIGHT,
            feet[2],
        ],
        dir,
        p.respawn_position(),
    )
    .expect("visible target")
}

#[test]
fn one_tree_brick_disappears_from_collision_exports_and_saves() {
    let mut w = world(201);
    for plot in [[0, 0], [-1, 0], [-2, 0]] {
        w.edit_terrain(plot, 12).unwrap();
    }
    for plot in [[-1, 0], [-2, 0]] {
        w.place_structure(plot, "tall-pine").unwrap();
    }
    let p = Player::spawn(&w, [4., 4., 4.]).unwrap();
    let t = aim(&w, &p, [-8., -3., 0.]);
    let id = t.brick.unwrap();
    let point = t.point.unwrap();
    let before = w.chunk([-1, 0]).unwrap();
    assert!(before.brick_ids().any(|b| b == id));
    let neighbor = w.plot([-2, 0]).unwrap().parts.len();
    let count = at(&w, -3.5, 4.).len();
    let mut forged = id;
    forged.brick_id ^= 1;
    for (wrong, hit) in [(forged, point), (id, [100., 0., 4.]), (id, [4., 4., 8.])] {
        assert!(w
            .mine_brick_for_player(&p, wrong, hit, |_, _, _| panic!())
            .is_err());
    }
    assert!(w
        .mine_brick_for_player(&p, id, point, |_, _, _| Err("disk full".into()))
        .is_err());
    assert!(!w.is_removed(id));
    w.mine_brick_for_player(&p, id, point, |_, _, _| Ok(()))
        .unwrap();
    assert!(w
        .mine_brick_for_player(&p, id, point, |_, _, _| panic!())
        .is_err());
    assert_eq!(at(&w, -3.5, 4.).len(), count - 1);
    let save = serde_json::to_string(w.changes()).unwrap();
    let mut restored = World::restore(serde_json::from_str(&save).unwrap(), pack()).unwrap();
    assert_eq!(restored.plot([-2, 0]).unwrap().parts.len(), neighbor);
    assert_eq!(
        restored
            .chunk([-1, 0])
            .unwrap()
            .brick_ids()
            .collect::<Vec<_>>(),
        before.brick_ids().filter(|b| *b != id).collect::<Vec<_>>()
    );
    restored.regenerate_chunk([-1, 0]).unwrap();
    assert!(restored.changes().removed.is_empty());
}

#[test]
fn mine_door_then_wall_without_a_ghost_entrance() {
    let mut w = world(42);
    w.place_building(Structure {
        template: None,
        id: "home".into(),
        plot: [0, 0],
        elevation: 3,
        plan: Plan::default(),
    })
    .unwrap();
    w.set_door("home", false).unwrap();
    let p = Player::spawn(&w, [12., 7. / 3., 17.5]).unwrap();
    let t = aim(&w, &p, [0., 0., 1.]);
    let id = t.brick.unwrap();
    assert!(w.nearby_door(p.state().position).is_some());
    w.mine_brick_for_player(&p, id, t.point.unwrap(), |_, _, _| Ok(()))
        .unwrap();
    assert!(w.nearby_door(p.state().position).is_none());
    assert!(w.use_door(&p).is_err());
    let wall = aim(&w, &p, [4., 0., 5.]);
    w.mine_brick_for_player(&p, wall.brick.unwrap(), wall.point.unwrap(), |_, _, _| {
        Ok(())
    })
    .unwrap();
    assert_eq!(w.changes().removed.len(), 2);
}

#[test]
fn excavating_packed_shore_preserves_adjacent_courses() {
    let mut w = world(201);
    let p = Player::spawn(&w, [71., 1. / 3., -41.]).unwrap();
    let t = aim(&w, &p, [0., -1., 0.]);
    let id = t.brick.unwrap();
    assert_eq!(id.anchor(), (70, 32748, -42));
    assert_eq!(t.max[0] - t.min[0], 8.);
    let feet = p.state().position;
    let above = at(&w, 76.5, -41.)
        .into_iter()
        .map(|c| c.max[1])
        .reduce(f64::max)
        .unwrap();
    w.mine_brick_for_player(&p, id, t.point.unwrap(), |_, _, _| Ok(()))
        .unwrap();
    assert!(Player::spawn(&w, feet).is_err());
    // The plate spans two plots, including a buried section at its far end.
    for x in 70..78 {
        assert!(!w.terrain_at([x, -41]).unwrap().is_solid(id.y as u16));
    }
    assert_eq!(
        at(&w, 76.5, -41.)
            .into_iter()
            .map(|c| c.max[1])
            .reduce(f64::max),
        Some(above)
    );
    assert!(!w.chunk([1, -1]).unwrap().brick_ids().any(|b| b == id));
}

#[test]
fn player_can_mine_beside_a_trunk_without_moving_or_restoring_tree_bricks() {
    let mut w = world(201);
    for plot in [[0, 0], [-1, 0]] {
        w.edit_terrain(plot, 12).unwrap();
    }
    w.place_structure([-1, 0], "tall-pine").unwrap();
    let p = Player::spawn(&w, [4., 4., 4.]).unwrap();
    let trunk = aim(&w, &p, [-8., -3., 0.]);
    let ground = aim(&w, &p, [-5., -4.65, 0.]);
    assert!(ground.brick.is_none() && !ground.protected);
    let before = at(&w, -3.5, 4.);
    let cut = |w: &mut World| {
        w.mine_for_player(&p, ground.x, ground.y, ground.z, |_| Ok(()))
            .unwrap()
    };
    assert_eq!(cut(&mut w), 4);
    let after = at(&w, -3.5, 4.);
    assert!(after[0].max[1] < before[0].max[1]);
    assert_eq!(&after[1..], &before[1..]);
    let again = aim(&w, &p, [-8., -3., 0.]);
    assert_eq!(again.brick, trunk.brick);
    assert_eq!(again.min, trunk.min);
    let id = trunk.brick.unwrap();
    w.mine_brick_for_player(&p, id, trunk.point.unwrap(), |_, _, _| Ok(()))
        .unwrap();
    w.mine_cell(-1, ground.y - 4, 4).unwrap();
    let mut restored = World::restore(w.changes().clone(), pack()).unwrap();
    assert!(restored.is_removed(id));
    assert!(!restored
        .chunk([-1, 0])
        .unwrap()
        .brick_ids()
        .any(|b| b == id));
    assert_eq!(restored.plot([-1, 0]).unwrap(), w.plot([-1, 0]).unwrap());
    assert!(restored.restore_cell(-1, ground.y, 4).unwrap());
    assert!(!restored
        .chunk([-1, 0])
        .unwrap()
        .brick_ids()
        .any(|b| b == id));
}

#[test]
fn excavation_preserves_house_floor_door_and_paved_starts() {
    let mut w = world(42);
    w.place_building(Structure {
        template: None,
        id: "house".into(),
        plot: [0, 0],
        elevation: 3,
        plan: Plan::default(),
    })
    .unwrap();
    w.pave([0, -1], [0, -1], 3, Paving::Road).unwrap();
    let house = [1, 2];
    let parts = w.plot(house).unwrap().parts;
    let inside = Player::spawn(&w, [12., 7. / 3., 17.5]).unwrap();
    let road = w.spawn_player([4., -4.]).unwrap().state().position;
    for (x, z) in [(12, 17), (4, -4)] {
        for y in (32748..=32750).rev() {
            assert_eq!(w.mine_cell(x, y, z).unwrap(), 1);
        }
        assert_eq!(w.mine_cell(x, 32747, z).unwrap(), 4);
    }
    let mut w = World::restore(w.changes().clone(), pack()).unwrap();
    assert_eq!(&w.plot(house).unwrap().parts[1..], &parts[1..]);
    assert_eq!(w.spawn_player([4., -4.]).unwrap().state().position, road);
    assert!(Player::spawn(&w, inside.state().position).is_ok());
    assert_eq!(w.use_door(&inside).unwrap().id, "house");
}

#[test]
fn removing_a_spanning_shore_plate_exposes_the_opposite_chunk_wall() {
    let w = world(201);
    let id = w
        .chunk([1, -4])
        .unwrap()
        .brick_ids()
        .find(|id| id.anchor() == (126, 32744, -238))
        .unwrap();
    // A buried 2×8 course borders two plots of the next chunk.
    let mut save = w.changes().clone();
    save.removed.push(id);
    let cut = World::restore(save, pack()).unwrap();
    // The last two rows of the cut uncover only the first two rows of
    // the 2×6 plate underneath, owned by the next plot.
    let support = |world: &World| {
        world
            .shore_layers([1, -4])
            .unwrap()
            .owned([15, -29])
            .iter()
            .copied()
            .find(|b| b.at == [6, -5, 0])
            .unwrap()
    };
    assert!(!support(&w).exposed);
    let exposed = support(&cut);
    assert!(exposed.exposed);
    assert_eq!(exposed.hidden_studs, 0x0303_0303_0000);
    for z in -239i64..-229 {
        let open = (-238..-230).contains(&z);
        let profile = cut.terrain_at([127, z]).unwrap();
        assert_eq!(profile.is_solid(32744), !open);
        assert!(profile.is_solid(32745));
        let plot = [16, z.div_euclid(8) as i32];
        let local = z.rem_euclid(8) as u16;
        let faces = cut.terrain_faces(plot).unwrap().unwrap();
        assert_eq!(
            faces.iter().any(|f| f.normal == [-1, 0, 0]
                && f.min[0] == 0
                && (f.min[2]..f.max[2]).contains(&local)
                && (f.min[1]..f.max[1]).contains(&32744)),
            open
        );
    }
    let faces = cut.terrain_faces([16, -30]).unwrap().unwrap();
    assert!(faces
        .iter()
        .any(|f| f.min == [0, 32744, 2] && f.max == [0, 32745, 8]));
    assert!(cut.terrain_section([1, -4], 341).unwrap().modified);
    assert!(!cut.terrain_section([1, -4], 340).unwrap().modified);
}
