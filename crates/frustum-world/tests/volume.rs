#![cfg(not(target_arch = "wasm32"))]

use frustum_content::{Pack, Registry};
use frustum_world::{
    absolute_y, elevation, Input, Player, SectionKind, Span, TerrainColumn, World, WorldAction,
    BEDROCK, SEA_LEVEL, SECTION_HEIGHT, SKY_LIMIT, STREET_LEVEL,
};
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

fn span(bottom: u16, top: u16) -> Span {
    Span { bottom, top }
}

fn tunnel() -> TerrainColumn {
    TerrainColumn {
        top: STREET_LEVEL,
        cavities: vec![span(28800, 28818), span(30000, 30060)],
        water: vec![span(30000, 30012)],
    }
}

#[test]
fn absolute_heights_and_open_spaces_are_unambiguous() {
    assert_eq!(
        (BEDROCK, SEA_LEVEL, STREET_LEVEL, SKY_LIMIT),
        (0, 32748, 32768, 65535)
    );
    for y in 0..=u16::MAX {
        assert_eq!(absolute_y(elevation(y)), Some(y));
    }
    for y in [i32::MIN, -32749, 32788, i32::MAX] {
        assert_eq!(absolute_y(y), None);
    }
    let c = tunnel();
    c.validate().unwrap();
    assert_eq!(
        c.solids().collect::<Vec<_>>(),
        [span(0, 28800), span(28818, 30000), span(30060, 32768)]
    );
    assert_eq!(c.clearance(28799), None);
    assert_eq!(c.clearance(28800), Some((28800, Some(28818))));
    assert_eq!(c.clearance(28818), None);
    assert_eq!(c.clearance(32768), Some((32768, None)));
    assert_eq!(c.water_at(30000), Some(span(30000, 30012)));
    assert_eq!(c.water_at(30012), None);
}

#[test]
fn tunnel_survives_cross_chunk_walking_jumping_and_save_restore() {
    let mut world = World::new(42, pack()).unwrap();
    let natural = world.terrain_at([-1, 4]).unwrap();
    for x in [-1, 0] {
        let json = serde_json::json!({"kind":"column","plot":[x,0],"column":tunnel()});
        serde_json::from_value::<WorldAction>(json)
            .unwrap()
            .apply(&mut world)
            .unwrap();
    }
    let save = serde_json::to_vec(world.changes()).unwrap();
    let mut w = World::restore(serde_json::from_slice(&save).unwrap(), pack()).unwrap();
    assert_eq!(w.terrain_at([-1, 4]).unwrap(), tunnel());
    let floor = f64::from(elevation(28800)) / 3.;
    let mut p = Player::spawn(&w, [-4., floor, 4.]).unwrap();
    assert!(w.water_at(p.state().position).is_none());
    let mut high = floor;
    for tick in 0..90 {
        p.step(
            &w,
            Input {
                movement: if tick < 35 { [1., 0.] } else { [0., 0.] },
                jump: tick == 5,
                ..Input::default()
            },
        );
        high = high.max(p.state().position[1]);
    }
    assert!(
        high > floor && high + frustum_physics::HEIGHT <= floor + 6.0001,
        "{high}"
    );
    assert!(p.state().position[0] > 0., "{:?}", p.state());
    assert_eq!(p.state().position[1], floor);
    assert!(p.state().grounded);
    let pool = [-4., f64::from(elevation(30003)) / 3., 4.];
    assert_eq!(w.water_at(pool), Some(span(30000, 30012)));
    assert!(Player::spawn(&w, [-4., f64::from(elevation(30000)) / 3., 4.]).is_err());
    w.regenerate_chunk([-1, 0]).unwrap();
    assert_eq!(w.terrain_at([-1, 4]).unwrap(), natural);
    assert_eq!(w.terrain_at([0, 4]).unwrap(), tunnel());
}

#[test]
fn section_boundaries_and_shared_tunnel_walls_do_not_generate_hidden_faces() {
    let mut w = World::new(42, pack()).unwrap();
    let deep = w.terrain_section([0, 0], 1).unwrap();
    assert_eq!(deep.kind, SectionKind::Solid);
    assert!(deep.faces.is_empty());
    let sky = w.terrain_section([0, 0], 682).unwrap();
    assert_eq!(sky.bounds, span(65472, 65535));
    assert_eq!(sky.kind, SectionKind::Empty);
    assert!(sky.faces.is_empty());
    assert!(w.terrain_section([0, 0], 683).is_err());
    w.edit_column([-1, 0], tunnel()).unwrap();
    let n = 28800 / SECTION_HEIGHT;
    let wall = w.terrain_section([0, 0], n).unwrap();
    assert_eq!(wall.kind, SectionKind::Solid);
    assert_eq!(wall.faces.len(), 1);
    assert_eq!(wall.faces[0].min, [0, 28800, 0]);
    assert_eq!(wall.faces[0].max, [0, 28818, 8]);
    assert_eq!(wall.faces[0].normal, [-1, 0, 0]);
    assert!(wall.faces[0].ignore_sea_tint);
    w.edit_column([0, 0], tunnel()).unwrap();
    let left = w.terrain_section([-1, 0], n).unwrap();
    let right = w.terrain_section([0, 0], n).unwrap();
    assert!(right.modified && left.modified);
    assert_eq!(left.kind, SectionKind::Mixed);
    for (s, x) in [(left, 64), (right, 0)] {
        assert!(!s.faces.iter().any(|f| f.min[0] == x && f.max[0] == x));
        assert_eq!(s.faces.iter().filter(|f| f.normal == [0, -1, 0]).count(), 1);
        assert!(s.faces.iter().all(|f| f.normal != [0, 1, 0]));
    }
    let below = w.terrain_section([0, 0], n - 1).unwrap();
    assert_eq!(below.faces.len(), 1);
    assert_eq!(below.faces[0].normal, [0, 1, 0]);
    assert_eq!(below.faces[0].max, [8, 28800, 8]);
    assert!(below.faces[0].ignore_sea_tint);
}

#[test]
fn natural_seabed_keeps_sea_tint() {
    let world = World::new_with_version(42, pack(), 1).unwrap();
    let plot = world.visible_plot([0, 0]).unwrap();
    let bed = absolute_y(-plot.basin.unwrap().depth).unwrap();
    let section = world
        .terrain_section([0, 0], (bed - 1) / SECTION_HEIGHT)
        .unwrap();
    let floor = section
        .faces
        .iter()
        .find(|f| f.min == [0, bed, 0] && f.normal == [0, 1, 0] && !f.water)
        .expect("an exposed sea bed");
    assert!(!floor.ignore_sea_tint);
}

#[test]
fn extreme_elevations_have_constant_cost_and_invalid_edits_are_atomic() {
    let mut w = World::new(42, pack()).unwrap();
    let edge = i64::from(i32::MIN) * 8;
    assert!(w.terrain_at([edge, 0]).is_ok());
    assert!(w.terrain_at([edge - 1, 0]).is_err());
    for top in [BEDROCK, 1, SEA_LEVEL, STREET_LEVEL, SKY_LIMIT] {
        w.edit_column([0, 0], TerrainColumn::flat(top)).unwrap();
        let tile = w.plot([0, 0]).unwrap();
        assert_eq!(tile.parts.len(), usize::from(top > BEDROCK));
        assert_eq!(tile.surface.elevation, elevation(top));
        let faces = w.terrain_faces([0, 0]).unwrap().unwrap();
        assert!(faces.len() <= 5);
        assert!(faces
            .iter()
            .any(|f| f.normal == [0, 1, 0] && f.min[1] == top));
    }
    let saved = w.changes().clone();
    for gaps in [
        vec![span(42, 42)],
        vec![span(1, 10), span(9, 11)],
        vec![span(1, 10), span(10, 11)],
        vec![span(0, STREET_LEVEL)],
        vec![span(11, 12), span(3, 4)],
        vec![span(100, 101); 33],
    ] {
        assert!(w
            .edit_column(
                [0, 0],
                TerrainColumn {
                    cavities: gaps,
                    ..TerrainColumn::flat(STREET_LEVEL)
                }
            )
            .is_err());
    }
    let mut c = tunnel();
    c.water[0].bottom -= 1;
    assert!(w.edit_column([0, 0], c.clone()).is_err());
    assert_eq!(w.changes(), &saved);
    let mut bad = saved;
    bad.edits[0].column = Some(c);
    assert!(World::restore(bad, pack()).is_err());
}

#[test]
fn ordinary_edits_and_construction_respect_the_whole_vertical_envelope() {
    use frustum_world::{Structure, MAX_ELEVATION, MIN_ELEVATION};
    let mut world = World::new(201, pack()).unwrap();
    let house = |elevation| Structure {
        id: "test".into(),
        plot: [0, 0],
        elevation,
        plan: Default::default(),
    };
    for base in [MIN_ELEVATION, MAX_ELEVATION - 128] {
        world.place_building(house(base)).unwrap();
        assert_eq!(world.sample([0, 0]).elevation, base);
        assert!(world.terrain_faces([0, 0]).unwrap().is_some());
    }
    assert!(world.place_building(house(MAX_ELEVATION - 1)).is_err());
    world.edit_terrain([7, 0], MAX_ELEVATION).unwrap();
    assert!(world.place_structure([7, 0], "rocks").is_err());
    world.edit_terrain([8, 0], MIN_ELEVATION).unwrap();
    world.place_structure([8, 0], "rocks").unwrap();
    let restored = World::restore(world.changes().clone(), pack()).unwrap();
    assert_eq!(restored.sample([8, 0]).elevation, MIN_ELEVATION);
    assert_eq!(restored.sample([7, 0]).elevation, MAX_ELEVATION);
    let faces = restored.terrain_faces([7, 0]).unwrap().unwrap();
    assert!(faces
        .iter()
        .any(|f| f.normal == [1, 0, 0] && f.min[1] == BEDROCK && f.max[1] == SKY_LIMIT));
    assert!(restored.terrain_faces([9, 0]).unwrap().is_some());
    assert!(!restored.meshed_brick_page([0, 0]).unwrap().is_empty());
}

#[test]
fn stepping_up_near_the_sky_requires_standing_clearance() {
    let mut world = World::new(201, pack()).unwrap();
    let sky = elevation(SKY_LIMIT);
    world.edit_terrain([0, 0], sky - 18).unwrap();
    world.edit_terrain([1, 0], sky - 13).unwrap();
    for jump in [false, true] {
        let mut player = world.spawn_player([4., 4.]).unwrap();
        for _ in 0..60 {
            player.step(
                &world,
                Input {
                    movement: [1., 0.],
                    jump,
                    ..Default::default()
                },
            );
            let [x, y, _] = player.state().position;
            assert!(x < 8.);
            assert!(y + frustum_physics::HEIGHT <= f64::from(sky) / 3.);
        }
    }
    world.edit_terrain([0, 0], sky - 23).unwrap();
    world.edit_terrain([1, 0], sky - 18).unwrap();
    let mut player = world.spawn_player([4., 4.]).unwrap();
    for _ in 0..60 {
        player.step(
            &world,
            Input {
                movement: [1., 0.],
                ..Default::default()
            },
        );
    }
    assert!(player.state().position[0] > 8.);
    assert_eq!(player.state().position[1], f64::from(sky - 18) / 3.);
}
