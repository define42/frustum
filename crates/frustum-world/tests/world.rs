#![cfg(not(target_arch = "wasm32"))]

use frustum_brick::{architecture::Piece, id::BrickId, Height, Shape};
use frustum_content::{Pack, Placement, Registry};
use frustum_world::{
    chunk_of, origin, Changes, Edit, Paving, Plan, Plot, Structure, World, GENERATOR_VERSION,
    MAX_EDITS, PLOTS, PLOT_STUDS,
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
    check_chunk_queries(World::new_with_version(17_427, pack(), 1).unwrap());
    check_chunk_queries(World::new(17_427, pack()).unwrap());
}

fn check_chunk_queries(world: World) {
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
            assert_eq!(info.basin, plot.basin);
            assert_eq!(info.shore, plot.shore);
            assert_eq!(info.beach, plot.beach);
            assert_eq!(info.part_count, plot.parts.len());
            if plot.shore.is_none() {
                check_flat_stack(&world, info.coord, &plot);
            }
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

// The remainder belongs at the bottom, leaving the tallest possible brick
// exposed. Every course has the cap's footprint, rotation and material.
fn check_stack(parts: &[Placement], [x, z]: [i32; 2], bottom: i32, top: i32, cap: u64) -> usize {
    assert!(top > bottom);
    let layers = (top - bottom) as usize;
    let quads = layers % 4;
    let count = quads + layers / 4;
    let mut expected = BrickId::try_from(cap).unwrap().decode();
    let mut y = bottom;
    for (i, part) in parts[..count].iter().enumerate() {
        assert_eq!(part.at, [x, y, z]);
        expected.height = if i < quads {
            Height::Quad
        } else {
            Height::Full
        };
        assert_eq!(BrickId::try_from(part.brick_id).unwrap().decode(), expected);
        y += if i < quads { 1 } else { 4 };
    }
    assert_eq!(y, top);
    assert_eq!(parts[count - 1].brick_id, cap);
    count
}

// The sampler still reports the Quad design as its tone. A water plot
// has a separate surface color and a single Quad on the bottom.
fn check_flat_stack(world: &World, [x, z]: [i32; 2], plot: &Plot) -> u64 {
    assert!(plot.shore.is_none());
    let visible = world.visible_plot([x, z]).unwrap();
    assert_eq!(visible.plates.len(), 1);
    let (cap, dx, dz) = visible.plates[0];
    assert_eq!([dx, dz], [0, 0]);
    let id = BrickId::try_from(cap).unwrap();
    let brick = id.brick().unwrap();
    assert_eq!(brick.shape, Shape::Brick);
    assert_eq!(Piece::new([0; 3], brick).footprint(), [PLOT_STUDS; 2]);

    let (bottom, top) = if let Some(bed) = plot.basin {
        assert_ne!(visible.tone, cap);
        (-bed.depth - 1, -bed.depth)
    } else {
        let mut design = id.decode();
        design.height = Height::Quad;
        assert_eq!(BrickId::encode(design).unwrap().raw(), visible.tone);
        (-1, plot.surface.elevation)
    };
    let count = check_stack(&plot.parts, [0, 0], bottom, top, cap);
    assert_eq!(plot.parts[count - 1].key, format!("tile/{x}/{z}/ground"));
    assert_eq!(
        plot.parts.len(),
        count + visible.feature.map_or(0, |f| f.parts.len())
    );
    visible.tone
}

#[test]
fn raised_land_fits_full_bricks_above_the_remaining_quads() {
    let world = World::new_with_version(42, pack(), 1).unwrap();
    let pos = [0, 0];
    let sea = world.plot(pos).unwrap();
    assert_eq!(sea.surface.water, Some("ocean"));
    let bed = sea.basin.unwrap();
    assert_eq!(bed.depth, 29);
    assert_eq!(sea.parts[0].at, [0, -bed.depth - 1, 0]);
    assert_eq!(sea.parts.len(), 1);
    check_flat_stack(&world, pos, &sea);
    check_raised_land(world, pos);
    let regional = World::new(42, pack()).unwrap();
    let ocean = [136, 0];
    let sea = regional.plot(ocean).unwrap();
    assert_eq!(sea.surface.water, Some("ocean"));
    check_flat_stack(&regional, ocean, &sea);
    check_raised_land(regional, ocean);
}

fn check_raised_land(mut world: World, pos: [i32; 2]) {
    for top in 1..=144 {
        world.edit_terrain(pos, top).unwrap();
        let plot = world.plot(pos).unwrap();
        assert_eq!(plot.surface.elevation, top);
        assert_eq!(plot.basin, None);
        assert_eq!(plot.surface.biome, "grassland");
        assert!(plot.surface.water.is_none() && plot.feature.is_none());
        check_flat_stack(&world, pos, &plot);
    }
}

#[test]
fn flat_ground_keeps_the_tinted_biome_finish() {
    check_ground_finish(World::new_with_version(26_289, pack(), 1).unwrap());
    check_ground_finish(World::new(201, pack()).unwrap());
}

fn check_ground_finish(mut world: World) {
    let mut colors = BTreeSet::new();
    for pos in [[0, 4], [-1, -8], [i32::MIN, i32::MAX], [i32::MAX, i32::MIN]]
        .into_iter()
        .chain((-24..=24).map(|x| [x, 0]))
    {
        world.edit_terrain(pos, 20).unwrap();
        let plot = world.plot(pos).unwrap();
        let ground = world
            .pack()
            .sample_plot(plot.surface.biome, world.seed(), pos)
            .unwrap()
            .ground;
        let id = check_flat_stack(&world, pos, &plot);
        let plate = BrickId::try_from(id).unwrap().decode();
        let mut expected = BrickId::try_from(ground).unwrap().decode();
        expected.color = plate.color;
        assert_eq!(plate, expected);
        if plot.surface.biome == "grassland" {
            colors.insert(plate.color);
        }
    }
    assert!(colors.len() >= 3);
}

#[test]
fn foundations_and_paving_keep_the_original_biome_finish() {
    check_foundations(World::new_with_version(42, pack(), 1).unwrap());
    check_foundations(World::new(42, pack()).unwrap());
}

fn check_foundations(mut world: World) {
    world
        .place_building(Structure {
            id: "home".into(),
            plot: [0, 0],
            elevation: 9,
            plan: Plan::default(),
        })
        .unwrap();
    world.pave([-1, 0], [-1, 0], 9, Paving::Path).unwrap();
    for pos in [[0, 0], [-1, 0]] {
        let plot = world.plot(pos).unwrap();
        assert_eq!(plot.surface.elevation, 9);
        assert_eq!(
            check_flat_stack(&world, pos, &plot),
            world
                .pack()
                .sample_plot(plot.surface.biome, world.seed(), pos)
                .unwrap()
                .ground
        );
    }
}

#[test]
fn sparse_edits_survive_json_and_regenerate_one_chunk_at_a_time() {
    check_sparse_edits(World::new_with_version(42, pack(), 1).unwrap(), 0);
    check_sparse_edits(World::new(201, pack()).unwrap(), 55);
}

fn check_sparse_edits(mut world: World, z: i32) {
    let water = [0, z];
    let west = [-1, z];
    let original = world.chunk(chunk_of(water)).unwrap();
    let neighbor = world.chunk(chunk_of(west)).unwrap();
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
    restored.regenerate_chunk(original.coord).unwrap();
    assert_eq!(restored.chunk(original.coord).unwrap(), original);
    assert_eq!(restored.sample(west).elevation, 37);
    restored.regenerate_chunk(neighbor.coord).unwrap();
    assert_eq!(restored.chunk(neighbor.coord).unwrap(), neighbor);
    assert!(restored.changes().edits.is_empty());
}

#[test]
fn restoring_a_v1_save_preserves_the_original_scenery_and_edits() {
    // Save and terrain samples from 2085835, before generator selection.
    let json = r#"{
        "seed": 42, "generatorVersion": 1, "contentChecksum": 3302048539,
        "edits": [{"plot": [-1, 0], "elevation": 9}, {"plot": [42, -99], "template": "flowers"}]
    }"#;
    let saved: Changes = serde_json::from_str(json).unwrap();
    let mut world = World::restore(saved.clone(), pack()).unwrap();
    assert_eq!(world.changes(), &saved);
    assert_eq!(world.sample([-1, 0]).elevation, 9);
    let beach = world.plot([42, -99]).unwrap();
    assert_eq!(beach.feature.as_deref(), Some("flowers"));
    assert!(beach.beach);
    assert_eq!(
        (beach.surface.biome, beach.surface.elevation),
        ("forest", 4)
    );
    let bank = world.plot([18, -15]).unwrap();
    assert_eq!(
        (bank.surface.biome, bank.surface.elevation),
        ("grassland", 11)
    );
    assert_eq!(bank.feature.as_deref(), Some("tall-oak"));
    let shore = world.plot([53, 41]).unwrap().shore.unwrap();
    assert_eq!(shore.kind, "lake");
    assert_eq!(
        shore.heights,
        [1, 1, -4, -6, -2, -4, -6, -8, -8, -8, -10, -12, -12, -12, -14, -16]
    );
    let far = world.sample([9_999_997, -123_458]);
    assert_eq!((far.biome, far.elevation), ("desert", 10));

    world.regenerate_chunk([-1, 0]).unwrap();
    let original = World::new_with_version(42, pack(), 1).unwrap();
    assert_eq!(
        world.chunk([-1, 0]).unwrap(),
        original.chunk([-1, 0]).unwrap()
    );
    assert_eq!(world.changes().generator_version, 1);
}

#[test]
fn restore_checks_placement_on_the_saved_generators_terrain() {
    // Plot [0, 0] is open water in generator 1 and dry in generator 2.
    let mut regional = World::new(42, pack()).unwrap();
    regional.place_structure([0, 0], "pine").unwrap();
    let mut saved = regional.changes().clone();
    assert_eq!(saved.generator_version, 2);
    let restored = World::restore(saved.clone(), pack()).unwrap();
    assert_eq!(
        restored.plot([0, 0]).unwrap(),
        regional.plot([0, 0]).unwrap()
    );
    saved.generator_version = 1;
    assert!(World::restore(saved, pack()).is_err());
}

#[test]
fn restore_rejects_mismatched_metadata_or_invalid_edits() {
    let world = World::new(42, pack()).unwrap();
    let save = world.changes();
    assert_eq!(save.generator_version, GENERATOR_VERSION);
    assert_eq!(save.content_checksum, world.pack().checksum());
    for version in [0, GENERATOR_VERSION + 1] {
        assert!(World::new_with_version(42, pack(), version).is_err());
        let mut bad = save.clone();
        bad.generator_version = version;
        assert!(World::restore(bad, pack()).is_err());
    }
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
        vec![Edit {
            plot: [136, 0], // unraised ocean in generator 2
            ..edit(None, Some("pine"))
        }],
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

    for (version, alpine, river) in [(1, [-7, -6], [0, 2]), (2, [142, 0], [12, -54])] {
        let original = World::new_with_version(17_427, pack(), version).unwrap();
        let edited =
            World::new_with_version(17_427, Pack::from_bytes(&updated).unwrap(), version).unwrap();
        let at = if version == 1 {
            [0, 0]
        } else {
            // Search a regular grid for grassland in the edited humidity band.
            (-32..32)
                .flat_map(|x| (-32..32).map(move |z| [x * 16, z * 16]))
                .find(|&p| {
                    original.sample(p).biome == "grassland" && edited.sample(p).biome == "forest"
                })
                .unwrap()
        };
        let a = original.sample(at);
        let b = edited.sample(at);
        assert_eq!((a.biome, b.biome), ("grassland", "forest"));
        assert_eq!(a.elevation, b.elevation);
        assert_eq!(original.sample(alpine).biome, "alpine");
        assert_eq!(original.sample(alpine), edited.sample(alpine));
        assert_eq!(original.sample(river).water, Some("river"));
        assert_eq!(original.sample(river), edited.sample(river));
    }
}

#[test]
fn placing_a_template_on_a_beach_preserves_the_sand_after_reload() {
    let mut world = World::new_with_version(42, pack(), 1).unwrap();
    let shore = [42, -99];
    let sand = world.plot(shore).unwrap();
    assert!(sand.beach && sand.feature.is_none());
    assert_eq!(sand.surface.biome, "forest");
    world.place_structure(shore, "flowers").unwrap();
    let planted = world.plot(shore).unwrap();
    assert!(planted.beach);
    assert_eq!(planted.feature.as_deref(), Some("flowers"));
    assert!(planted.parts.starts_with(&sand.parts));
    let restored = World::restore(world.changes().clone(), pack()).unwrap();
    assert_eq!(restored.plot(shore).unwrap(), planted);
}

#[test]
fn a_spring_needs_clear_space_only_at_the_bank_lip() {
    let world = World::new_with_version(42, pack(), 1).unwrap();
    let bank = world.plot([79, -47]).unwrap();
    assert_eq!(bank.feature.as_deref(), Some("hazel-bush"));
    let river = world.plot([80, -47]).unwrap();
    assert_eq!(river.surface.water, Some("river"));
    assert_eq!(river.basin.unwrap().spring, None);
    // A tree farther back from the lip leaves room for the spring.
    assert!(world.plot([18, -15]).unwrap().feature.is_some());
    let clear = world.plot([19, -15]).unwrap();
    assert_eq!(clear.basin.unwrap().spring, Some([-1, 11, 0]));
}

#[test]
fn reefs_rest_on_the_bed_and_springs_respect_edited_banks() {
    let mut world = World::new_with_version(42, pack(), 1).unwrap();
    for (pos, name) in [
        ([-1, -2], "reef.coral"),
        ([-5, -1], "reef.kelp"),
        ([-2, 1], "reef.rocks"),
    ] {
        let plot = world.plot(pos).unwrap();
        assert_eq!(plot.feature.as_deref(), Some(name));
        let floor = -plot.basin.unwrap().depth;
        assert_eq!(plot.parts[0].at[1], floor - 1);
        assert!(plot.parts.len() > 1);
        for part in &plot.parts[1..] {
            let b = BrickId::try_from(part.brick_id).unwrap().decode();
            let top = part.at[1] + if b.height == Height::Full { 4 } else { 1 };
            assert!(part.at[1] >= floor && top <= -2);
        }
    }
    let shore = [3, -8];
    assert!(world.plot(shore).unwrap().beach);
    world.edit_terrain(shore, 1).unwrap();
    assert!(!world.plot(shore).unwrap().beach);
    let falls = [19, -15];
    let natural = world.plot(falls).unwrap();
    assert_eq!(natural.basin.unwrap().spring, Some([-1, 11, 0]));
    world.edit_terrain([18, -15], 30).unwrap();
    assert_eq!(world.plot(falls).unwrap().basin.unwrap().spring, None);
    world.regenerate_chunk(chunk_of([18, -15])).unwrap();
    assert_eq!(world.plot(falls).unwrap(), natural);
}

#[test]
fn shoreline_stacks_are_connected_and_match_the_visible_cap_heights() {
    let legacy = World::new_with_version(42, pack(), 1).unwrap();
    for p in [[-1, -2], [19, -15], [18, -15]] {
        assert!(legacy.plot(p).unwrap().shore.is_none());
    }
    check_shorelines(legacy, [[4, -8], [21, -10], [53, 41]]);
    check_shorelines(
        World::new(201, pack()).unwrap(),
        [[-24, -30], [0, 55], [0, -6]],
    );
}

fn check_shorelines(mut world: World, plots: [[i32; 2]; 3]) {
    let mut depths = BTreeSet::new();
    for (p, kind) in plots.into_iter().zip(["ocean", "river", "lake"]) {
        let visible = world.visible_plot(p).unwrap();
        let shore = visible.shore.unwrap();
        assert_eq!(shore.kind, kind);
        assert!(shore.heights.iter().any(|&y| y > 0));
        assert!(shore.heights.iter().any(|&y| y < 0));
        assert!(visible.plates.len() < 16, "unmerged shore at {p:?}");
        let plot = world.plot(p).unwrap();
        assert_eq!(plot.shore, Some(shore));
        let chunk = world.chunk(chunk_of(p)).unwrap();
        let info = chunk.plots.iter().find(|t| t.coord == p).unwrap();
        assert_eq!(info.shore, plot.shore);
        assert_eq!(info.part_count, plot.parts.len());
        let support = &plot.parts[0];
        let base = BrickId::try_from(support.brick_id).unwrap().decode();
        assert_eq!(
            (base.studs_x, base.studs_z, base.height),
            (8, 8, Height::Quad)
        );
        assert_eq!(support.at, [0, shore.base() - 1, 0]);
        assert!(support.at[1] >= frustum_world::BEDROCK);
        let mut tops = [None; 16];
        let mut count = 1; // One support shared by all stacks.
        for (id, x, z) in visible.plates {
            let cap = BrickId::try_from(id).unwrap();
            let [w, d] = Piece::new([0; 3], cap.brick().unwrap()).footprint();
            assert!([x, z, w, d].iter().all(|n| n % 2 == 0));
            assert!(x >= 0 && z >= 0 && x + w <= PLOT_STUDS && z + d <= PLOT_STUDS);
            let i = (x / 2 + 4 * (z / 2)) as usize;
            let top = shore.heights[i];
            count += check_stack(&plot.parts[count..], [x, z], shore.base(), top, id);
            assert_eq!(
                plot.parts[count - 1].key,
                format!("tile/{}/{}/shore/{i}", p[0], p[1])
            );
            for v in z / 2..(z + d) / 2 {
                for u in x / 2..(x + w) / 2 {
                    assert!(tops[(u + 4 * v) as usize].replace(top).is_none());
                }
            }
            if top < 0 {
                depths.insert(cap.decode().color);
            }
        }
        assert_eq!(tops, shore.heights.map(Some));
        assert_eq!(count, plot.parts.len());
        let keys: BTreeSet<_> = plot.parts.iter().map(|p| &p.key).collect();
        assert_eq!(keys.len(), count);
        world.edit_terrain(p, 8).unwrap();
        let restored = World::restore(world.changes().clone(), pack()).unwrap();
        check_flat_stack(&restored, p, &restored.plot(p).unwrap());
        world.regenerate_chunk(chunk_of(p)).unwrap();
        assert_eq!(world.plot(p).unwrap(), plot);
    }
    assert!(depths.len() > 4);
}

#[test]
fn placing_a_template_preserves_the_ground_at_a_biome_boundary() {
    let mut world = World::new(201, pack()).unwrap();
    let plot = [0, -1];
    let tone = check_flat_stack(&world, plot, &world.plot(plot).unwrap());
    let plates = world.visible_plot(plot).unwrap().plates;
    // An explicit height edit at the same elevation keeps the local tint
    // but removes the contribution of the neighbouring forest.
    let mut unblended = world.clone();
    unblended
        .edit_terrain(plot, world.sample(plot).elevation)
        .unwrap();
    assert_ne!(tone, unblended.visible_plot(plot).unwrap().tone);

    world.place_structure(plot, "flowers").unwrap();
    let after = world.visible_plot(plot).unwrap();
    assert_eq!(after.feature.unwrap().id, "flowers");
    assert_eq!(after.tone, tone);
    assert_eq!(after.plates, plates);
    check_flat_stack(&world, plot, &world.plot(plot).unwrap());
}
