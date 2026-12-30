#![cfg(not(target_arch = "wasm32"))]

use frustum_brick::{id::BrickId, Height, Shape};
use frustum_content::{Pack, Registry};
use frustum_world::{
    chunk_of, origin, Changes, Edit, World, GENERATOR_VERSION, MAX_EDITS, PLOTS, PLOT_STUDS,
};
use std::collections::BTreeSet;
use std::path::Path;
use std::sync::OnceLock;

fn registry() -> Registry {
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples/world/content");
    Registry::load(path).unwrap()
}

fn pack() -> Pack {
    static BYTES: OnceLock<Vec<u8>> = OnceLock::new();
    let bytes = BYTES.get_or_init(|| registry().compile().unwrap());
    Pack::from_bytes(bytes).unwrap()
}

#[test]
fn signed_chunk_coordinates_and_local_parts_agree_with_plot_queries() {
    let world = World::new(17_427, pack()).unwrap();
    assert_eq!(chunk_of([-1, -9]), [-1, -2]);
    assert_eq!(origin([-1, -2]).unwrap(), [-8, -16]);
    assert!(origin([i32::MIN / PLOTS - 1, 0]).is_err());
    assert!(world.chunk([0, i32::MAX / PLOTS + 1]).is_err());

    for point in [[-1, -9], [0, 0], [i32::MIN, i32::MAX], [i32::MAX, i32::MIN]] {
        let coord = chunk_of(point);
        let chunk = world.chunk(coord).unwrap();
        let [x, z] = origin(coord).unwrap();
        assert_eq!(chunk.coord, coord);
        assert_eq!(chunk.plots.len(), (PLOTS * PLOTS) as usize);
        let mut keys = BTreeSet::new();
        let mut parts = chunk.parts.iter();
        for (i, info) in chunk.plots.iter().enumerate() {
            let (dx, dz) = (i as i32 % PLOTS, i as i32 / PLOTS);
            assert_eq!(info.coord, [x + dx, z + dz]);
            assert_eq!(chunk_of(info.coord), coord);
            let plot = world.plot(info.coord).unwrap();
            assert_eq!(world.sample(info.coord), plot.surface);
            assert_eq!(info.surface, plot.surface);
            assert_eq!(info.feature, plot.feature);
            assert_eq!(info.part_count, plot.parts.len());
            for mut part in plot.parts {
                part.at[0] += dx * PLOT_STUDS;
                part.at[2] += dz * PLOT_STUDS;
                assert_eq!(parts.next(), Some(&part));
                assert!(keys.insert(part.key));
            }
        }
        assert!(parts.next().is_none());
    }
}

#[test]
fn stacks_start_at_minus_one_and_end_with_the_biome_plate() {
    let mut world = World::new(42, pack()).unwrap();
    let pos = [0, 0];
    let sea = world.plot(pos).unwrap();
    assert_eq!(sea.surface.water, Some("ocean"));
    assert_eq!(sea.parts.len(), 1);
    assert_eq!(sea.parts[0].at, [0, -1, 0]);
    assert_eq!(
        sea.parts[0].brick_id,
        world.pack().resolve("water").unwrap()[0].brick_id
    );
    for top in 1..=144 {
        world.edit_terrain(pos, top).unwrap();
        let plot = world.plot(pos).unwrap();
        assert_eq!(plot.surface.elevation, top);
        assert_eq!(plot.surface.biome, "grassland");
        assert!(plot.surface.water.is_none() && plot.feature.is_none());
        let cap = plot.parts.last().unwrap();
        assert_eq!(
            cap.brick_id,
            world.pack().resolve("meadow").unwrap()[0].brick_id
        );
        assert_eq!(cap.at, [0, top - 1, 0]);
        let mut y = -1;
        for p in &plot.parts {
            assert_eq!(p.at, [0, y, 0]);
            let brick = BrickId::try_from(p.brick_id).unwrap().brick().unwrap();
            assert_eq!(
                (brick.shape, brick.studs_x, brick.studs_z),
                (Shape::Brick, 8, 8)
            );
            y += if brick.height == Height::Full { 4 } else { 1 };
        }
        assert_eq!(y, top);
    }
}

#[test]
fn sparse_edits_survive_json_and_regenerate_one_chunk_at_a_time() {
    let mut world = World::new(42, pack()).unwrap();
    let water = [0, 0];
    let west = [-1, 0];
    let original = world.chunk([0, 0]).unwrap();
    let neighbor = world.chunk([-1, 0]).unwrap();
    assert!(world.place_structure(water, "cottage").is_err());
    assert!(world.changes().edits.is_empty());
    world.edit_terrain(water, 11).unwrap();
    world.place_structure(water, "cottage").unwrap();
    let built = world.plot(water).unwrap();
    assert_eq!(built.feature.as_deref(), Some("cottage"));
    let base = built
        .parts
        .iter()
        .find(|p| p.key.ends_with("/foundation"))
        .unwrap();
    assert_eq!(base.at, [1, 11, 2]); // 6×6 roof footprint extends one stud past the foundation.
    world.edit_terrain(west, 37).unwrap();
    assert_eq!(world.changes().edits.len(), 2);
    assert_eq!(world.changes().edits[0].plot, west);
    let json = serde_json::to_string(world.changes()).unwrap();
    let mut saved: Changes = serde_json::from_str(&json).unwrap();
    saved.edits.reverse();
    let mut restored = World::restore(saved, pack()).unwrap();
    assert_eq!(restored.changes(), world.changes());
    assert_eq!(restored.plot(water).unwrap(), built);
    restored.edit_terrain(water, 9).unwrap();
    assert!(restored.plot(water).unwrap().feature.is_none());
    restored.regenerate_chunk([0, 0]).unwrap();
    assert_eq!(restored.chunk([0, 0]).unwrap(), original);
    assert_eq!(restored.sample(west).elevation, 37);
    restored.regenerate_chunk([-1, 0]).unwrap();
    assert_eq!(restored.chunk([-1, 0]).unwrap(), neighbor);
    assert!(restored.changes().edits.is_empty());
}

#[test]
fn restore_rejects_mismatched_metadata_or_invalid_edits() {
    let world = World::new(42, pack()).unwrap();
    let save = world.changes();
    assert_eq!(save.generator_version, GENERATOR_VERSION);
    assert_eq!(save.content_checksum, world.pack().checksum());
    let mut bad = save.clone();
    bad.generator_version += 1;
    assert!(World::restore(bad, pack()).is_err());
    let mut bad = save.clone();
    bad.content_checksum ^= 1;
    assert!(World::restore(bad, pack()).is_err());

    let edit = |elevation, template: Option<&str>| Edit {
        plot: [0, 0],
        elevation,
        template: template.map(str::to_owned),
        paving: None,
    };
    for edits in [
        vec![edit(None, None)],
        vec![edit(None, Some("pine"))], // unraised ocean
        vec![edit(Some(0), None)],
        vec![edit(Some(145), None)],
        vec![edit(Some(1), Some("meadow"))], // brick instead of template
        vec![edit(Some(1), Some("unknown"))],
        vec![edit(Some(1), None), edit(Some(2), None)],
        (0..=MAX_EDITS)
            .map(|i| Edit {
                plot: [i as i32, 0],
                ..edit(Some(1), None)
            })
            .collect(),
    ] {
        let bad = Changes {
            edits,
            ..save.clone()
        };
        assert!(World::restore(bad, pack()).is_err());
    }
}

#[test]
fn authored_climate_changes_land_biomes_without_moving_the_terrain() {
    // Change the JSON in memory, leaving the example files intact.
    let assets = registry();
    let mut definitions: Vec<_> = assets.iter().cloned().collect();
    let meadow = definitions
        .iter_mut()
        .find(|a| a.id() == "grassland")
        .unwrap();
    let mut json = serde_json::to_value(&*meadow).unwrap();
    json["moisture"] = serde_json::json!([23, 36]);
    *meadow = serde_json::from_value(json).unwrap();
    let updated = Registry::new(definitions).unwrap().compile().unwrap();

    let original = World::new(17_427, pack()).unwrap();
    let edited = World::new(17_427, Pack::from_bytes(&updated).unwrap()).unwrap();
    let a = original.sample([0, 0]);
    let b = edited.sample([0, 0]);
    assert_eq!((a.biome, b.biome), ("grassland", "forest"));
    assert_eq!(a.elevation, b.elevation);
    assert_eq!(original.sample([-7, -6]), edited.sample([-7, -6]));
    let river = [0, 2];
    assert_eq!(original.sample(river).water, Some("river"));
    assert_eq!(original.sample(river), edited.sample(river));
}
