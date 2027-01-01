#![cfg(not(target_arch = "wasm32"))]

use frustum_content::{Pack, Registry};
use frustum_physics::Scene;
use frustum_world::{elevation, Span, TerrainColumn, WaterSimulation, World, SEA_LEVEL};
use std::{path::Path, sync::OnceLock};

fn pack() -> Pack {
    static DATA: OnceLock<Vec<u8>> = OnceLock::new();
    Pack::from_bytes(DATA.get_or_init(|| {
        Registry::load(Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples/world/content"))
            .unwrap()
            .compile()
            .unwrap()
    }))
    .unwrap()
}

fn settle(sim: &mut WaterSimulation, w: &mut World, budget: usize) {
    for _ in 0..1024 {
        if sim.is_idle() {
            assert!(!sim.step(w, budget));
            return;
        }
        sim.step(w, budget);
    }
    panic!("flow did not settle");
}

fn channel() -> World {
    let mut w = World::new(201, pack()).unwrap();
    // The source is west of the chunk seam. Banks contain the entire channel.
    for z in -1..=1 {
        for x in -2..=3 {
            w.edit_column([x, z], TerrainColumn::flat(30004)).unwrap();
        }
    }
    let mut lake = TerrainColumn::flat(30000);
    lake.water.push(Span {
        bottom: 30000,
        top: 30004,
    });
    w.edit_column([-1, 0], lake).unwrap();
    w
}

#[test]
fn spreads_one_step_per_wave_then_stops_and_drains_over_a_new_drop() {
    let mut w = channel();
    for x in [0, 8, 16] {
        assert_eq!(w.mine_cell(x, 30001, 0).unwrap(), 4);
    }
    let mut sim = WaterSimulation::new(&w);
    assert!(!sim.step(&mut w, 0));
    assert!(sim.step(&mut w, 256));
    let wet = |w: &World, x| w.terrain_at([x, 3]).unwrap().water_at(30003).is_some();
    assert!(wet(&w, 0));
    assert!(!wet(&w, 2));
    // Native section inspection and server screenshots have the same front.
    let faces = w.terrain_faces([0, 0]).unwrap().unwrap();
    assert!(faces
        .iter()
        .any(|f| f.water && f.normal == [1, 0, 0] && f.min == [2, 30000, 0]));
    let section = w.terrain_section([0, 0], 30000 / 96).unwrap();
    assert!(section
        .faces
        .iter()
        .any(|f| f.water && f.normal == [0, 1, 0] && f.min == [0, 30004, 0]));
    settle(&mut sim, &mut w, 256);
    assert!(wet(&w, 13));
    assert!(!wet(&w, 14));
    assert!(w.flow_in_region([-1, 0], 0).next().is_none());
    assert_eq!(w.flow_in_region([0, 0], 0).count(), 28);

    // Remove the bank directly below the stream, opening a shaft with
    // a connected horizontal tunnel at its bottom and a roof above it.
    for y in [29996, 29992, 29988, 29984] {
        w.mine_cell(0, y, 0).unwrap();
        sim.excavate(&w, 0, y, 0, None);
    }
    w.mine_cell(8, 29984, 0).unwrap();
    sim.excavate(&w, 8, 29984, 0, None);
    settle(&mut sim, &mut w, 256);
    assert!(
        !wet(&w, 9),
        "an unsupported stream must fall instead of bridging the shaft"
    );
    assert_eq!(
        w.terrain_at([0, 0]).unwrap().water,
        [Span {
            bottom: 29984,
            top: 30004
        }]
    );
    assert_eq!(
        w.terrain_at([9, 0]).unwrap().water,
        [Span {
            bottom: 29984,
            top: 29988
        }]
    );
    assert!(w.terrain_at([9, -1]).unwrap().water.is_empty());
    let continuous = w.flow_in_region([0, 0], 1).collect::<Vec<_>>();
    let mut restored = World::restore(w.changes().clone(), pack()).unwrap();
    let mut replay = WaterSimulation::new(&restored);
    settle(&mut replay, &mut restored, 1);
    assert_eq!(
        restored.flow_in_region([0, 0], 1).collect::<Vec<_>>(),
        continuous
    );
}

#[test]
fn a_mined_lake_bed_welds_to_the_source_in_physics_and_snapshot_intervals() {
    let mut w = World::new(201, pack()).unwrap();
    let plot = [8, -32];
    let [x, z] = [64, -256];
    let original = w.plot(plot).unwrap();
    assert!(original.shore.is_none());
    let bed = SEA_LEVEL - original.basin.unwrap().depth as u16;
    let floor = (bed - 1) / 4 * 4;
    for layer in (floor..bed).rev() {
        assert_eq!(w.mine_cell(x, u32::from(layer), z).unwrap(), 1);
    }
    assert_eq!(w.terrain_at([x, z]).unwrap().top, floor);
    let mut sim = WaterSimulation::new(&w);
    settle(&mut sim, &mut w, 128);
    let water = Span {
        bottom: floor,
        top: SEA_LEVEL,
    };
    assert_eq!(w.terrain_at([x, z]).unwrap().water, [water]);
    let y = f64::from(elevation(floor)) / 3.;
    assert_eq!(w.water_at([65., y + 0.1, -255.]), Some(water));
    assert!(w.flow_touches([64., y, -256.]));
    assert!(w.flow_touches([72., y, -256.]));
    assert!(!w.flow_touches([65., 0., -255.]));
    let mut volumes = vec![];
    w.visit([65., -255.], [65., -255.], &mut |c| {
        if c.water {
            volumes.push((c.min[1], c.max[1]))
        }
    });
    assert_eq!(volumes, [(y, 0.)]);
    assert!(w
        .flow_in_region([1, -4], 0)
        .any(|s| s == (x, floor, z, bed)));
    assert_eq!(w.plot(plot).unwrap().parts[0].at[1], elevation(floor) - 1);
}

#[test]
fn packed_shore_opening_wets_only_the_removed_plate_and_preserves_its_neighbour() {
    let w = World::new(201, pack()).unwrap();
    let mut save = w.changes().clone();
    let plate = w
        .chunk([1, -4])
        .unwrap()
        .brick_ids()
        .find(|b| b.anchor() == (102, 32743, -256))
        .unwrap();
    save.removed.push(plate);
    let mut cut = World::restore(save, pack()).unwrap();
    let mut sim = WaterSimulation::new(&cut);
    settle(&mut sim, &mut cut, 256);
    assert_eq!(
        cut.flow_in_region([1, -4], 0).collect::<Vec<_>>(),
        [(102, 32743, -256, 32744)]
    );
    assert_eq!(
        cut.terrain_at([102, -256]).unwrap().water,
        [Span {
            bottom: 32743,
            top: SEA_LEVEL
        }]
    );
    assert_eq!(
        cut.terrain_at([100, -256]).unwrap(),
        w.terrain_at([100, -256]).unwrap()
    );
}

#[test]
fn water_never_climbs_through_a_roof_or_escapes_below_bedrock() {
    let mut w = channel();
    let mut reservoir = TerrainColumn::flat(30004);
    reservoir.cavities.push(Span { bottom: 0, top: 8 });
    reservoir.water.push(Span { bottom: 0, top: 3 });
    w.edit_column([-1, 0], reservoir).unwrap();
    for y in [0, 4, 12] {
        w.mine_cell(0, y, 0).unwrap();
    }
    let mut sim = WaterSimulation::new(&w);
    settle(&mut sim, &mut w, 10);
    assert_eq!(
        w.terrain_at([1, 1]).unwrap().water,
        [Span { bottom: 0, top: 3 }]
    );
    assert!(w
        .flow_in_region([0, 0], 0)
        .all(|(_, lo, _, hi)| lo == 0 && hi == 3));
}

#[test]
fn lake_bank_foundation_can_be_picked_and_mined_beneath_spanning_plates() {
    // Configured seed, player at the lake at (29, 0, -31). The bottom
    // plate extends from plot [3,-4] into [4,-4].
    let mut w = World::configured(201, pack()).unwrap();
    let dry = w.spawn_player([4., 36.]).unwrap();
    let pos = [29., 0., -31.];
    let mut state = dry.state();
    state.position = pos;
    let player = frustum_world::Player::from_snapshot(state, dry.controller_state());
    let aim = |world: &World| {
        world
            .mining_target(
                pos,
                [29., 4.65, -31.],
                [0., -1., 0.],
                dry.respawn_position(),
            )
            .unwrap()
    };
    let original = aim(&w);
    let id = original.brick.unwrap();
    assert_eq!(id.anchor(), (26, 32745, -32));
    assert!(w
        .mine_for_player(&player, 29, 32744, -31, |_| Ok(()))
        .is_err());
    w.mine_brick_for_player(&player, id, original.point.unwrap(), |_, _, _| Ok(()))
        .unwrap();
    assert_eq!(w.terrain_at([32, -31]).unwrap().top, 32745);
    let across = w.plot([4, -4]).unwrap();
    let packed = w.shore_layers([0, -1]).unwrap().owned([3, -4]).to_vec();
    let mut sim = WaterSimulation::new(&w);
    settle(&mut sim, &mut w, 256);
    for (y, n) in [(32744, 1), (32743, 4), (32739, 4)] {
        let t = aim(&w);
        assert!(t.brick.is_none() && !t.protected);
        assert_eq!((t.x, t.y, t.z), (29, y, -31));
        assert_eq!(t.min[0], 24.);
        assert_eq!(t.max[2], -24.);
        // A failed persistence transaction must also roll back cached shore profiles.
        assert!(w
            .mine_for_player(&player, t.x, t.y, t.z, |candidate| {
                assert!(!candidate.terrain_at([29, -31]).unwrap().is_solid(y as u16));
                Err("save failed".into())
            })
            .is_err());
        assert_eq!(aim(&w).y, y);
        assert_eq!(
            w.mine_for_player(&player, t.x, t.y, t.z, |_| Ok(()))
                .unwrap(),
            n
        );
        sim.excavate(&w, t.x, t.y, t.z, None);
        settle(&mut sim, &mut w, 256);
        let water = w.terrain_at([29, -31]).unwrap();
        assert_eq!(water.top, y as u16 + 1 - n);
        assert_eq!(
            water.water,
            [Span {
                bottom: water.top,
                top: SEA_LEVEL
            }]
        );
        assert_eq!(w.plot([4, -4]).unwrap(), across);
        assert_eq!(w.shore_layers([0, -1]).unwrap().owned([3, -4]), packed);
        assert!(w.terrain_at([29, -29]).unwrap().is_solid(32745));
        assert!(!w.terrain_at([29, -29]).unwrap().is_solid(y as u16));
    }
    let fresh = World::restore(w.changes().clone(), pack()).unwrap();
    assert_eq!(w.chunk([0, -1]).unwrap(), fresh.chunk([0, -1]).unwrap());
    assert_eq!(aim(&fresh).y, 32735);
}
