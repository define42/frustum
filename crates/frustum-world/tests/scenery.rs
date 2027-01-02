#![cfg(not(target_arch = "wasm32"))]

use frustum_brick::{architecture::Piece, id::BrickId};
use frustum_content::{Asset, Pack, Reference, Registry};
use frustum_world::{chunk_of, Input, Paving, Plan, Structure, World, STUDS};
use std::path::Path;

fn library() -> Registry {
    Registry::load(Path::new(env!("CARGO_MANIFEST_DIR")).join("../../content")).unwrap()
}

fn pack() -> Pack {
    Pack::from_bytes(&library().compile().unwrap()).unwrap()
}

const ARCH: &str = "glacier-arch";
const ANCHOR: [i32; 2] = [-10, 23];

#[test]
fn seeded_arch_spans_four_chunks_and_the_opening_is_walkable() {
    let mut world = World::new(80, pack()).unwrap();
    let site = world.scenery_at([-8, 24]).unwrap();
    assert_eq!(site.plot, ANCHOR);
    assert_eq!(site.footprint.size, [3, 2]);
    for p in site.plots() {
        let v = world.visible_plot(p).unwrap();
        assert_eq!(v.surface.elevation, 76);
        assert_eq!(v.feature.unwrap().id, ARCH);
        assert_eq!(world.scenery_at(p).unwrap().plot, ANCHOR);
    }
    assert!(world.changes().edits.is_empty());
    let chunks = [[-1, 3], [-2, 2], [-1, 2], [-2, 3]];
    let mut anchors = std::collections::BTreeSet::new();
    let mut covered = 0;
    for c in chunks {
        let chunk = world.chunk(c).unwrap();
        assert_eq!(chunk.brick_ids().count(), chunk.parts.len());
        for id in chunk.brick_ids() {
            assert!(anchors.insert(id.anchor()), "{id:?}");
        }
        covered += chunk
            .plots
            .iter()
            .filter(|p| p.feature.as_deref() == Some(ARCH) && site.plots().any(|q| q == p.coord))
            .count();
        for part in chunk
            .parts
            .iter()
            .filter(|p| p.key.contains("/glacier-arch/"))
        {
            let b = BrickId::try_from(part.brick_id).unwrap().brick().unwrap();
            let [w, d] = Piece::new(part.at, b).footprint();
            assert!(part.at[0] >= 0 && part.at[0] + w <= STUDS);
            assert!(part.at[2] >= 0 && part.at[2] + d <= STUDS);
        }
    }
    assert_eq!(covered, 6);
    let mut player = world.spawn_player([-68., 204.]).unwrap();
    let walk = Input {
        movement: [0., -1.],
        ..Default::default()
    };
    for _ in 0..172 {
        player.step(&world, walk);
    }
    assert!(player.state().position[2] < 184.);
    assert_eq!(player.state().respawns, 0);
    assert!(world.meshed_brick_page([-2, 2]).is_ok());
    let original = world.chunk([-2, 2]).unwrap();
    world.edit_terrain([-8, 24], 60).unwrap();
    assert!(world.scenery_at(ANCHOR).is_none());
    assert_ne!(world.chunk([-2, 2]).unwrap(), original);
    world.regenerate_chunk([-1, 3]).unwrap();
    assert_eq!(world.chunk([-2, 2]).unwrap(), original);
}

#[test]
fn manual_site_round_trips_as_one_edit_and_reserves_all_plots() {
    let mut w = World::new(80, pack()).unwrap();
    w.place_structure(ANCHOR, ARCH).unwrap();
    assert_eq!(w.changes().edits.len(), 1);
    let saved = w.changes().clone();
    assert!(w.pave([-8, 24], [-8, 24], 42, Paving::Road).is_err());
    assert!(w.edit_terrain([-9, 24], 64).is_err());
    assert!(w.place_structure([-8, 24], "granite").is_err());
    assert!(w
        .place_building(Structure {
            template: None,
            id: "overlap".into(),
            plot: [-8, 24],
            elevation: 40,
            plan: Plan::default()
        })
        .is_err());
    assert!(w.place_structure([i32::MAX, 0], ARCH).is_err());
    assert!(w.place_structure([12, 1], ARCH).is_err());
    assert_eq!(&saved, w.changes());
    let mut loaded = World::restore(saved, pack()).unwrap();
    assert_eq!(loaded.placed_size(ANCHOR), [3, 2]);
    for p in w.scenery_at(ANCHOR).unwrap().plots() {
        assert_eq!(loaded.plot(p).unwrap(), w.plot(p).unwrap());
    }
    loaded.regenerate_chunk(chunk_of([-8, 24])).unwrap();
    assert!(loaded.changes().edits.is_empty());
    assert_eq!(loaded.placed_size(ANCHOR), [1, 1]);
    w.place_structure(ANCHOR, "granite").unwrap();
    w.edit_terrain([-8, 24], 64).unwrap();
    assert!(w.place_structure(ANCHOR, ARCH).is_err());
}

#[test]
fn shaped_beam_needs_a_site_that_keeps_it_whole() {
    let template = Asset::Template {
        blueprint: Default::default(),
        placement: Default::default(),
        generator: None,
        id: "incline".into(),
        version: 1,
        parts: vec![Reference::brick("ramp", "0x17300007678CB1E2", [0; 3], 1)],
    };
    let lib = library();
    let bytes = Registry::new(lib.iter().cloned().chain([template]))
        .unwrap()
        .compile()
        .unwrap();
    let mut w = World::new(80, Pack::from_bytes(&bytes).unwrap()).unwrap();
    let error = w.place_structure([-9, 23], "incline").unwrap_err();
    assert!(error.contains("chunk edge"), "{error}");
    assert!(w.changes().edits.is_empty());
    w.place_structure(ANCHOR, "incline").unwrap();
    assert_eq!(w.placed_size(ANCHOR), [2, 1]);
    let chunk = w.chunk(chunk_of(ANCHOR)).unwrap();
    let slope = chunk
        .bricks()
        .find(|(p, _)| p.key.ends_with("/incline/ramp"))
        .unwrap()
        .1;
    let design = BrickId::try_from(slope.brick_id).unwrap().decode();
    assert_eq!(design.shape_type, frustum_brick::Shape::Slope as u8);
    assert_eq!(design.direction, 1);
    assert_eq!(
        slope.brick_id,
        w.pack().resolve("incline").unwrap()[0].brick_id
    );
}

#[test]
fn signed_rotated_beam_keeps_its_finish_masks_and_incoming_collision() {
    let lib = library();
    let template = Asset::Template {
        blueprint: Default::default(),
        placement: Default::default(),
        generator: None,
        id: "beam".into(),
        version: 1,
        parts: vec![Reference::brick(
            "cap",
            "0x17300003678CB1E2",
            [-21, 0, 9],
            1,
        )],
    };
    let bytes = Registry::new(lib.iter().cloned().chain([template]))
        .unwrap()
        .compile()
        .unwrap();
    let mut w = World::new(80, Pack::from_bytes(&bytes).unwrap()).unwrap();
    let anchor = [-10, 23];
    w.place_structure(anchor, "beam").unwrap();
    assert_eq!(w.placed_size(anchor), [2, 1]);
    let owner = w.visible_plot(anchor).unwrap().feature.unwrap();
    let next = w.visible_plot([-9, 23]).unwrap().feature.unwrap();
    assert_eq!(owner.parts.len(), 1);
    assert!(next.parts.is_empty());
    assert_eq!(w.stud_coverage_at([-9, 23], &next).ground.count_ones(), 24);
    let top = f64::from(w.sample(anchor).elevation) / 3.;
    assert!(frustum_world::Player::spawn(&w, [-68., top, 188.]).is_err());
    w.regenerate_chunk([-2, 2]).unwrap();
    w.place_structure([-9, 23], "beam").unwrap();
    for x in [-9, -8] {
        let f = w.visible_plot([x, 23]).unwrap().feature.unwrap();
        assert_eq!(f.parts.len(), 1);
        let id = BrickId::try_from(f.parts[0].brick_id).unwrap().decode();
        assert_eq!([id.studs_x, id.studs_z, id.direction], [3, 8, 1]);
        assert_eq!(
            id.material_bits(),
            BrickId::try_from(0x17300003678CB1E2)
                .unwrap()
                .decode()
                .material_bits()
        );
    }
}

#[test]
fn rejects_duplicate_anchors_after_expansion_or_a_chunk_cut() {
    let template = |id: &str, parts| Asset::Template {
        blueprint: Default::default(),
        placement: Default::default(),
        generator: None,
        id: id.into(),
        version: 1,
        parts,
    };
    let small = "0x17300001E40DA000";
    let beam = BrickId::encode(frustum_brick::id::Parameters::new(16, 1, 0xabcdef))
        .unwrap()
        .to_string();
    let extra = [
        template("single", vec![Reference::brick("cap", small, [0; 3], 0)]),
        template(
            "overlap",
            vec![
                Reference::template("nested", "single", [0; 3], 0),
                Reference::brick("other", small, [0; 3], 1),
            ],
        ),
        template(
            "cut",
            vec![
                Reference::brick("span", beam, [0; 3], 0),
                Reference::brick("other", small, [8, 0, 0], 0),
            ],
        ),
    ];
    let bytes = Registry::new(library().iter().cloned().chain(extra))
        .unwrap()
        .compile()
        .unwrap();
    let mut w = World::new(80, Pack::from_bytes(&bytes).unwrap()).unwrap();
    let original = w.changes().clone();
    for id in ["overlap", "cut"] {
        let err = w.place_structure([-9, 23], id).unwrap_err();
        assert!(err.contains("duplicate brick anchor"), "{err}");
        assert_eq!(w.changes(), &original);
    }
    // The same beam has distinct anchors when no chunk joint splits it.
    w.place_structure(ANCHOR, "cut").unwrap();
    assert!(w.chunk(chunk_of(ANCHOR)).is_ok());
    let restored = World::restore(w.changes().clone(), Pack::from_bytes(&bytes).unwrap()).unwrap();
    assert_eq!(restored.placed_size(ANCHOR), [2, 1]);
}
