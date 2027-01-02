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
        // Each side needs one face per contiguous exposed height along
        // the adjacent slope, independent of the height of the edit.
        let mut expected = 1; // top
        for edge in 0..4 {
            let mut previous = top;
            for t in (0..8).step_by(2) {
                let at = [[-1, t], [8, t], [t, -1], [t, 8]][edge];
                let bottom = w.terrain_at(at).unwrap().top.min(top);
                expected += usize::from(bottom < top && bottom != previous);
                previous = bottom;
            }
        }
        assert_eq!(faces.len(), expected);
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
        template: None,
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

#[test]
fn section_edits_connect_across_chunks_and_sections_and_survive_restore() {
    let mut w = World::new(42, pack()).unwrap();
    let mut actions = Vec::new();
    for (cx, x) in [(-1, 56), (0, 0)] {
        w.edit_column([cx, 0], TerrainColumn::flat(STREET_LEVEL))
            .unwrap();
        for (section, lo, hi) in [(299, 87, 96), (300, 0, 9)] {
            let action = serde_json::json!({"kind":"section","chunk":[cx,0],"section":section,
                "min":[x,lo,0],"max":[x+8,hi,8],"fill":"air"});
            actions.push(serde_json::from_value::<WorldAction>(action).unwrap());
        }
    }
    for action in actions {
        action.apply(&mut w).unwrap();
    }
    let save = serde_json::to_vec(w.changes()).unwrap();
    let w = World::restore(serde_json::from_slice(&save).unwrap(), pack()).unwrap();
    for x in [-1, 0] {
        let c = w.terrain_at([x, 0]).unwrap();
        assert_eq!(c.cavities, [span(28791, 28809)]);
        assert_eq!(c.top, STREET_LEVEL);
    }
    for n in [299, 300] {
        let section = w.terrain_section([0, 0], n).unwrap();
        assert_eq!(section.kind, SectionKind::Mixed);
        assert!(section
            .faces
            .iter()
            .all(|f| f.normal != [-1, 0, 0] || f.min[0] != 0));
    }
    let floor = f64::from(elevation(28791)) / 3.;
    let mut player = Player::spawn(&w, [-4., floor, 4.]).unwrap();
    for _ in 0..35 {
        player.step(
            &w,
            Input {
                movement: [1., 0.],
                ..Input::default()
            },
        );
    }
    assert!(player.state().position[0] > 0.);
    assert_eq!(player.state().position[1], floor);
}

#[test]
fn section_edits_split_water_merge_rock_and_leave_other_layers_intact() {
    use frustum_world::{SectionEdit, TerrainFill::*};
    let mut w = World::new(42, pack()).unwrap();
    for x in 0..2 {
        w.edit_column([x, 0], tunnel()).unwrap();
    }
    let edit = |a, b, fill| SectionEdit {
        chunk: [0, 0],
        section: 312,
        min: [0, a, 0],
        max: [16, b, 8],
        fill,
    };
    // Section 312 begins at layer 29952.
    assert_eq!(w.edit_section(edit(51, 55, Solid)).unwrap(), 2);
    assert_eq!(w.edit_section(edit(51, 55, Solid)).unwrap(), 0);
    for x in [0, 15] {
        let c = w.terrain_at([x, 7]).unwrap();
        assert_eq!(c.water, [span(30000, 30003), span(30007, 30012)]);
        assert_eq!(
            c.cavities,
            [span(28800, 28818), span(30000, 30003), span(30007, 30060)]
        );
    }
    w.edit_section(edit(51, 55, Water)).unwrap();
    assert_eq!(w.terrain_at([8, 0]).unwrap(), tunnel());
    w.edit_section(edit(48, 96, Air)).unwrap();
    assert!(w.terrain_at([0, 0]).unwrap().water.is_empty());
    assert!(w.terrain_at([0, 8]).unwrap().cavities.is_empty());
}

#[test]
fn section_limits_and_batch_failure_are_atomic() {
    use frustum_world::{SectionEdit, TerrainFill::*};
    let mut w = World::new(42, pack()).unwrap();
    w.edit_column([0, 0], TerrainColumn::flat(96)).unwrap();
    let mut full = TerrainColumn::flat(96);
    full.cavities = (0..32).map(|i| span(i * 2, i * 2 + 1)).collect();
    w.edit_column([1, 0], full).unwrap();
    let edit = SectionEdit {
        chunk: [0, 0],
        section: 0,
        min: [0, 80, 0],
        max: [16, 81, 8],
        fill: Air,
    };
    let saved = w.changes().clone();
    for bad in [
        edit,
        SectionEdit {
            section: 683,
            ..edit
        },
        SectionEdit {
            section: 682,
            ..edit
        },
        SectionEdit {
            max: [8, 97, 8],
            ..edit
        },
        SectionEdit {
            max: [72, 81, 8],
            ..edit
        },
        SectionEdit {
            min: [1, 80, 0],
            ..edit
        },
        SectionEdit {
            max: [8, 80, 8],
            ..edit
        },
        SectionEdit {
            chunk: [i32::MAX, 0],
            ..edit
        },
    ] {
        assert!(w.edit_section(bad).is_err(), "{bad:?}");
        assert_eq!(w.changes(), &saved);
    }
    w.edit_section(SectionEdit {
        min: [0, 0, 0],
        max: [8, 96, 8],
        ..edit
    })
    .unwrap();
    assert_eq!(w.terrain_at([0, 0]).unwrap().top, BEDROCK);
    assert!(w.plot([0, 0]).unwrap().parts.is_empty());
    w.edit_section(SectionEdit {
        section: 682,
        min: [0, 62, 0],
        max: [8, 63, 8],
        fill: Solid,
        ..edit
    })
    .unwrap();
    let c = w.terrain_at([0, 0]).unwrap();
    assert_eq!(c.top, SKY_LIMIT);
    assert_eq!(c.cavities, [span(0, SKY_LIMIT - 1)]);
}

#[test]
fn underground_edits_keep_surface_features_and_reject_displacement() {
    use frustum_world::{SectionEdit, TerrainFill::*};
    let mut w = World::new_with_version(42, pack(), 1).unwrap();
    let tree = [18, -15];
    let original = w.plot(tree).unwrap();
    assert_eq!(original.feature.as_deref(), Some("tall-oak"));
    let edit = SectionEdit {
        chunk: [2, -2],
        section: 1,
        min: [16, 0, 8],
        max: [24, 10, 16],
        fill: Air,
    };
    w.edit_section(edit).unwrap();
    let after = w.plot(tree).unwrap();
    assert_eq!(after.feature, original.feature);
    assert_eq!(&after.parts[1..], &original.parts[1..]);
    let saved = w.changes().clone();
    assert!(w
        .edit_section(SectionEdit {
            section: 682,
            fill: Solid,
            ..edit
        })
        .is_err());
    assert_eq!(&saved, w.changes());
    w.regenerate_chunk([2, -2]).unwrap();
    assert_eq!(w.plot(tree).unwrap(), original);
}

#[test]
fn repeated_section_edits_match_individual_quad_cells() {
    use frustum_world::{SectionEdit, TerrainFill::*};
    let mut world = World::new(42, pack()).unwrap();
    world.edit_column([0, 0], TerrainColumn::flat(120)).unwrap();
    let mut cells = [Air; 192];
    cells[..120].fill(Solid);
    let mut seed = 41_u32;
    let mut draw = |bound| {
        seed = seed.wrapping_mul(1664525).wrapping_add(1013904223);
        (seed >> 8) as usize % bound
    };
    for _ in 0..256 {
        let section = draw(2);
        let start = draw(96);
        let end = start + 1 + draw(96 - start);
        let fill = [Air, Solid, Water][draw(3)];
        let range = &mut cells[section * 96 + start..section * 96 + end];
        let changed = range.iter().any(|&v| v != fill);
        let count = world
            .edit_section(SectionEdit {
                chunk: [0, 0],
                section: section as u16,
                min: [0, start as u16, 0],
                max: [8, end as u16, 8],
                fill,
            })
            .unwrap();
        assert_eq!(count, usize::from(changed));
        range.fill(fill);
        let column = world.terrain_at([0, 0]).unwrap();
        column.validate().unwrap();
        for (y, &cell) in cells.iter().enumerate() {
            assert_eq!(column.is_solid(y as u16), cell == Solid);
            assert_eq!(column.water_at(y as u16).is_some(), cell == Water);
        }
    }
}

#[test]
fn mining_aligns_uneven_surfaces_to_bedrock() {
    let mut w = World::new(201, pack()).unwrap();
    for (x, top) in [32765u16, 32766, 32767, 32768].into_iter().enumerate() {
        let p = [x as i32, 0];
        let u = x as i64 * 8;
        w.edit_terrain(p, elevation(top)).unwrap();
        assert_eq!(w.mine_cell(u, 32768, 0).unwrap(), 0);
        let step = if top == 32768 { 4 } else { 1 };
        for y in (32764..top).rev().step_by(step) {
            assert_eq!(w.mine_cell(u + 7, u32::from(y), 7).unwrap(), step as u16);
            assert_eq!(w.terrain_at([u, 0]).unwrap().top, y + 1 - step as u16);
        }
        assert_eq!(w.mine_cell(u, 32764, 0).unwrap(), 0);
        assert_eq!(w.sample(p).elevation, elevation(32764));
        assert_eq!(w.mine_cell(u, 32763, 0).unwrap(), 4);
        assert_eq!(w.terrain_at([u, 0]).unwrap().top, 32760);
        for y in (32764..top).step_by(step) {
            assert!(w.restore_cell(u, u32::from(y), 0).unwrap());
        }
        assert_eq!(w.terrain_at([u, 0]).unwrap().cavities, [span(32760, 32764)]);
        assert!(w.restore_cell(u, 32760, 0).unwrap());
        assert_eq!(w.terrain_at([u, 0]).unwrap(), TerrainColumn::flat(top));
    }
    assert!(w.changes().mined.is_empty());
}

#[test]
fn mining_crosses_chunk_and_section_seams_without_plot_edits() {
    let mut w = World::new(201, pack()).unwrap();
    for x in [-1, 0] {
        for y in [95, 96] {
            assert_eq!(w.mine_cell(x, y, -1).unwrap(), 4);
        }
        assert_eq!(w.terrain_at([x, -1]).unwrap().cavities, [span(92, 100)]);
    }
    assert!(w.changes().edits.is_empty());
    assert_eq!(w.changes().mined.len(), 4);
    assert!(w.is_mined(-8, 99, -8).unwrap());
    assert!(!w.is_mined(-9, 99, -8).unwrap());
    assert!(!w.is_mined(-8, 100, -8).unwrap());
    for (chunk, edge) in [([-1, -1], 64), ([0, -1], 0)] {
        for section in [0, 1] {
            let s = w.terrain_section(chunk, section).unwrap();
            assert!(s.modified);
            assert!(!s.faces.iter().any(|f| f.min[0] == edge && f.max[0] == edge));
        }
        assert!(!w.terrain_section(chunk, 2).unwrap().modified);
    }
    let bytes = serde_json::to_vec(w.changes()).unwrap();
    let mut restored = World::restore(serde_json::from_slice(&bytes).unwrap(), pack()).unwrap();
    assert_eq!(restored.changes(), w.changes());
    restored.regenerate_chunk([-1, -1]).unwrap();
    assert!(!restored.is_mined(-1, 95, -1).unwrap());
    assert!(restored.is_mined(0, 95, -1).unwrap());
}

#[test]
fn mining_preserves_water_and_has_no_authored_cavity_limit() {
    let mut w = World::new(42, pack()).unwrap();
    w.edit_column([0, 0], tunnel()).unwrap();
    assert_eq!(w.mine_cell(0, 30000, 0).unwrap(), 0);
    assert_eq!(w.mine_cell(0, 28818, 0).unwrap(), 2);
    for i in 0..50 {
        assert_eq!(w.mine_cell(0, i * 8, 0).unwrap(), 4);
    }
    let profile = w.terrain_at([0, 0]).unwrap();
    assert_eq!(profile.cavities.len(), 52);
    assert_eq!(profile.cavities[50], span(28800, 28820));
    assert_eq!(profile.water, tunnel().water);
    assert!(w.edit_terrain([0, 0], 0).is_err());
    assert_eq!(
        World::restore(w.changes().clone(), pack())
            .unwrap()
            .terrain_at([0, 0])
            .unwrap(),
        profile
    );
    assert!(w
        .terrain_section([0, 0], 0)
        .unwrap()
        .faces
        .iter()
        .any(|f| f.min == [0, 0, 0] && f.normal == [0, 1, 0]));
    for i in 0..50 {
        w.restore_cell(0, i * 8, 0).unwrap();
    }
    w.restore_cell(0, 28818, 0).unwrap();
    assert_eq!(w.terrain_at([0, 0]).unwrap(), tunnel());
    assert!(w.changes().mined.is_empty());
}

#[test]
fn mining_rejects_bad_addresses_and_corrupt_masks() {
    let mut w = World::new(201, pack()).unwrap();
    assert!(w.mine_cell(i64::MAX, 0, 0).is_err());
    assert!(w.mine_cell(0, 65535, 0).is_err());
    assert!(w.restore_cell(0, u32::MAX, 0).is_err());
    w.edit_column([0, 0], TerrainColumn::flat(SKY_LIMIT))
        .unwrap();
    assert_eq!(w.mine_cell(0, 65534, 0).unwrap(), 1);
    assert_eq!(w.terrain_at([0, 0]).unwrap().top, 65534);
    let mut duplicate = w.changes().clone();
    duplicate.mined.push(duplicate.mined[0].clone());
    assert!(World::restore(duplicate, pack()).is_err());
    let mut save = serde_json::to_value(w.changes()).unwrap();
    for mask in ["0".repeat(432), "f".repeat(432), "xyz".into()] {
        save["mined"][0]["mask"] = mask.into();
        assert!(serde_json::from_value(save.clone())
            .ok()
            .and_then(|c| World::restore(c, pack()).ok())
            .is_none());
    }
}

#[test]
fn players_can_walk_through_mined_cells_across_chunks() {
    let mut w = World::new(201, pack()).unwrap();
    let floor = f64::from(elevation(28792)) / 3.;
    for x in [-1, 0] {
        for y in (28792..28812).step_by(4) {
            w.mine_cell(x, y, 0).unwrap();
        }
    }
    let mut player = Player::spawn(&w, [-4., floor, 4.]).unwrap();
    for _ in 0..35 {
        player.step(
            &w,
            Input {
                movement: [1., 0.],
                ..Default::default()
            },
        );
    }
    assert!(player.state().position[0] > 0.);
    assert_eq!(player.state().position[1], floor);
    assert!(!w.meshed_brick_page([0, 0]).unwrap().is_empty());
}

#[test]
fn mining_keeps_features_and_shores_intact() {
    let mut w = World::new_with_version(42, pack(), 1).unwrap();
    let tree = [18, -15];
    let original = w.plot(tree).unwrap();
    assert_eq!(w.mine_cell(144, 100, -120).unwrap(), 4);
    assert!(
        w.mine_cell(
            144,
            u32::from(absolute_y(original.surface.elevation).unwrap() - 1),
            -120
        )
        .unwrap()
            > 0
    );
    assert!(w.sample(tree).elevation < original.surface.elevation);
    assert_eq!(
        w.visible_plot(tree).unwrap().feature_y,
        original.surface.elevation
    );
    let after = w.plot(tree).unwrap();
    assert_eq!(after.feature, original.feature);
    assert_eq!(&after.parts[1..], &original.parts[1..]);
    let shore = w.plot([53, 41]).unwrap();
    assert!(shore.shore.is_some());
    assert_eq!(w.mine_cell(53 * 8, 100, 41 * 8).unwrap(), 4);
    let after = w.plot([53, 41]).unwrap();
    assert_eq!(shore.parts, after.parts);
    assert_eq!(shore.shore, after.shore);
    for dx in 0..8 {
        for dz in 0..8 {
            assert!(!w
                .terrain_at([53 * 8 + dx, 41 * 8 + dz])
                .unwrap()
                .is_solid(100));
        }
    }
    assert!(w.restore_cell(53 * 8, 100, 41 * 8).unwrap());
    assert_eq!(shore, w.plot([53, 41]).unwrap());
}

#[test]
fn generated_grassland_uses_the_same_grid_at_different_elevations() {
    // Unit relief produces consecutive Quad heights, including partial courses.
    let registry =
        Registry::load(Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples/world/content"))
            .unwrap();
    let mut assets: Vec<_> = registry.iter().cloned().collect();
    for asset in &mut assets {
        if let frustum_content::Asset::Biome { id, world, .. } = asset {
            if id == "grassland" {
                world.roughness = 100;
            }
        }
    }
    let bytes = Registry::new(assets).unwrap().compile().unwrap();
    let pack = || Pack::from_bytes(&bytes).unwrap();
    let mut w = World::configured(201, pack()).unwrap();
    for (z, top) in [(0, 32768u16), (16, 32767), (24, 32766)] {
        assert_eq!(w.terrain_at([0, z]).unwrap().top, top);
        let mut current = top;
        while current > 32764 {
            let removed = w.mine_cell(0, u32::from(current - 1), z).unwrap();
            assert_eq!(removed, if current % 4 == 0 { 4 } else { 1 });
            current -= removed;
            w = World::restore(w.changes().clone(), pack()).unwrap();
            assert_eq!(w.terrain_at([0, z]).unwrap().top, current);
        }
        assert_eq!(w.terrain_at([0, z]).unwrap().top, 32764);
    }
    assert!(w.changes().edits.is_empty());
}

#[test]
fn player_mining_needs_an_exposed_face_even_underground() {
    let mut w = World::new(201, pack()).unwrap();
    w.edit_column([-1, 0], tunnel()).unwrap();
    w.edit_column([0, 0], TerrainColumn::flat(STREET_LEVEL))
        .unwrap();
    let floor = f64::from(elevation(28800)) / 3.;
    let player = Player::spawn(&w, [-4., floor, 4.]).unwrap();
    assert!(w.mine_for_player(&player, 0, 28813, 4, |_| Ok(())).is_ok());
    assert!(w
        .mine_for_player(&player, 8, 28813, 4, |_| panic!("out of reach"))
        .is_err());
    // From inside the chamber a low target behind the wall is hidden by
    // a different solid cell at the entrance.
    let before = w.changes().clone();
    assert!(w
        .mine_for_player(&player, 5, 28800, 4, |_| panic!("obstructed"))
        .unwrap_err()
        .contains("obstructed"));
    assert_eq!(&before, w.changes());
    assert_eq!(
        w.mine_for_player(&player, 0, 28809, 4, |_| Ok(())).unwrap(),
        4
    );
    assert_eq!(w.terrain_at([0, 4]).unwrap().cavities, [span(28808, 28816)]);
}

#[test]
fn crosshair_finds_partial_surfaces_and_tracks_the_next_cut() {
    let mut w = World::new(201, pack()).unwrap();
    w.edit_terrain([0, 0], 19).unwrap();
    w.edit_terrain([-1, 0], 19).unwrap();
    let player = w.spawn_player([4., 4.]).unwrap();
    let feet = player.state().position;
    let eye = [4., feet[1] + frustum_world::camera::EYE_HEIGHT, 4.];
    let spawn = w.mining_target(feet, eye, [0., -1., 0.], feet).unwrap();
    assert!(spawn.protected);
    let point = w.mining_target(feet, eye, [-7., -4.65, 0.], feet).unwrap();
    assert_eq!((point.x, point.y, point.z), (-4, 32766, 4));
    assert_eq!(point.min, [-8., 18. / 3., 0.]);
    assert_eq!(point.max, [0., 19. / 3., 8.]);
    assert!(!point.protected);
    assert_eq!(
        w.mine_for_player(&player, point.x, point.y, point.z, |_| Ok(()))
            .unwrap(),
        1
    );
    for y in [32765, 32764] {
        let next = w.mining_target(feet, eye, [-7., -4.65, 0.], feet).unwrap();
        assert_eq!(next.y, y);
        assert!((next.max[1] - next.min[1] - 1. / 3.).abs() < 1e-8);
        assert_eq!(
            w.mine_for_player(&player, next.x, next.y, next.z, |_| Ok(()))
                .unwrap(),
            1
        );
    }
    let next = w.mining_target(feet, eye, [-7., -4.65, 0.], feet).unwrap();
    assert_eq!(next.y, 32763);
    assert_eq!(next.max, [0., 16. / 3., 8.]);
    for ray in [[0., 0., 0.], [0., 1., 0.], [f64::NAN, 0., 0.]] {
        assert!(w.mining_target(feet, eye, ray, feet).is_none());
    }
}

#[test]
fn chase_camera_cannot_target_through_a_wall_or_out_of_reach() {
    let mut w = World::new(201, pack()).unwrap();
    for x in 0..4 {
        w.edit_terrain([x, 0], 20).unwrap();
    }
    let feet = [7., 20. / 3., 4.];
    let eye = [16.5, 20., 4.];
    let down = [0., -1., 0.];
    assert!(w.mining_target(feet, eye, down, feet).is_some());
    assert!(w.mining_target(feet, [24.5, 20., 4.], down, feet).is_none());
    w.edit_terrain([1, 0], 45).unwrap();
    assert!(w.mining_target(feet, eye, down, feet).is_none());
}

#[test]
fn side_hit_removes_only_the_middle_plate_and_round_trips() {
    let mut w = World::new(201, pack()).unwrap();
    w.edit_terrain([0, 0], 4).unwrap();
    w.edit_terrain([-1, 0], 19).unwrap();
    let player = w.spawn_player([4., 4.]).unwrap();
    let feet = player.state().position;
    let eye = [4., feet[1] + frustum_world::camera::EYE_HEIGHT, 4.];
    let hit = w
        .mining_target(feet, eye, [-4., 17.5 / 3. - eye[1], 0.], feet)
        .unwrap();
    assert_eq!(hit.y, 32765);
    assert_eq!(hit.min, [-8., 17. / 3., 0.]);
    assert_eq!(hit.max, [0., 6., 8.]);
    assert_eq!(
        w.mine_for_player(&player, hit.x, hit.y, hit.z, |_| Ok(()))
            .unwrap(),
        1
    );
    let bytes = serde_json::to_vec(w.changes()).unwrap();
    let mut w = World::restore(serde_json::from_slice(&bytes).unwrap(), pack()).unwrap();
    assert_eq!(
        w.terrain_at([-1, 4]).unwrap().cavities,
        [span(32765, 32766)]
    );
    for y in 32764..32767 {
        assert_eq!(w.is_mined(-1, y, 4).unwrap(), y == 32765);
    }
    assert!(w.restore_cell(-1, 32765, 4).unwrap());
    assert!(w.changes().mined.is_empty());
}
