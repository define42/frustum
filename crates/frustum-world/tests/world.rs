#![cfg(not(target_arch = "wasm32"))]

use frustum_brick::{
    architecture::Piece,
    id::{BrickId, Parameters},
    Height, Shape,
};
use frustum_content::{Asset, Pack, Reference, Registry};
use frustum_world::{
    chunk_of, origin, Changes, Chunk, Edit, Paving, Plan, Plot, Structure, World, WorldBrickId,
    GENERATOR_VERSION, MAX_EDITS, PLOTS, PLOT_STUDS, STUDS,
};
use std::collections::{BTreeMap, BTreeSet};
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

#[test]
fn world_scale_is_validated_saved_and_used_by_the_building_survey() {
    use frustum_world::WorldScales;
    use serde_json::{from_value, json, to_value};
    for bad in [0., -1., 0.49, 2.01, 0.555] {
        assert!(from_value::<WorldScales>(json!({"waterScale":bad})).is_err());
    }
    assert!(from_value::<WorldScales>(json!({"biomesScale":1})).is_err());
    let native = World::new(201, pack()).unwrap();
    let mut save = to_value(native.changes()).unwrap();
    assert!(save.get("biomeScale").is_none());
    save["biomesScale"] = json!(1);
    assert!(from_value::<Changes>(save).is_err());
    let scales = from_value(json!({"biomeScale":0.5,"waterScale":0.75})).unwrap();
    assert!(World::with_scales(201, pack(), 1, scales).is_err());
    let mut world = World::with_scales(201, pack(), 2, scales).unwrap();
    assert_eq!(world.building_destinations().len(), 1);
    assert_ne!(
        world.building_destinations(),
        native.building_destinations()
    );
    world.edit_terrain([0, 0], 24).unwrap();
    let save = to_value(world.changes()).unwrap();
    assert_eq!(save["formationScale"], 1.0);
    let restored = World::restore(from_value(save).unwrap(), pack()).unwrap();
    assert_eq!(restored.changes(), world.changes());
    assert_eq!(
        restored.building_destinations(),
        world.building_destinations()
    );
    assert_eq!(restored.sample([0, 0]).elevation, 24);
    for p in [[-8, 7], [8, -9], [i32::MIN, i32::MAX], [i32::MAX, i32::MIN]] {
        assert_eq!(restored.sample(p), world.sample(p));
    }
}

#[test]
fn seeded_and_explicit_features_share_merged_parts_without_changing_the_pack() {
    // The pair straddles the template's origin but fits inside one centered plot.
    let pair = |id: &str| Asset::Template {
        blueprint: Default::default(),
        placement: Default::default(),
        generator: None,
        id: id.into(),
        version: 1,
        parts: [("west", -1), ("east", 0)]
            .map(|(key, x)| Reference::brick(key, "0x17300001E40DA000", [x, 0, 0], 0))
            .to_vec(),
    };
    let mut assets: Vec<_> = registry().iter().cloned().collect();
    *assets.iter_mut().find(|a| a.id() == "tall-oak").unwrap() = pair("tall-oak");
    assets.push(pair("explicit-pair"));
    let bytes = Registry::new(assets).unwrap().compile().unwrap();
    let load = || Pack::from_bytes(&bytes).unwrap();
    let world = World::new_with_version(42, load(), 1).unwrap();
    let mut edited = world.clone();
    let natural = world.visible_plot([18, -15]).unwrap().feature.unwrap();
    assert_eq!(natural.id, "tall-oak");
    assert_eq!(natural.parts.len(), 1);
    let brick = BrickId::try_from(natural.parts[0].brick_id)
        .unwrap()
        .brick()
        .unwrap();
    assert_eq!(Piece::new([0; 3], brick).footprint(), [2, 1]);

    for (x, id) in [(-2, "tall-oak"), (-1, "explicit-pair")] {
        let plot = [x, 0];
        edited.edit_terrain(plot, 12).unwrap();
        edited.place_structure(plot, id).unwrap();
        let feature = edited.visible_plot(plot).unwrap().feature.unwrap();
        assert_eq!(feature.parts, natural.parts);
        if id == natural.id {
            assert!(std::ptr::eq(natural.parts, feature.parts));
        }
        let placed = edited.plot(plot).unwrap();
        assert_eq!(placed.parts.last().unwrap().at, [3, 12, 3]);
        assert_eq!(edited.pack().resolve(id).unwrap().len(), 2);
    }
    let restored = World::restore(edited.changes().clone(), load()).unwrap();
    assert_eq!(
        restored.chunk([-1, 0]).unwrap(),
        edited.chunk([-1, 0]).unwrap()
    );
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
    assert!(world.shore_layers([0, i32::MAX / PLOTS + 1]).is_err());

    for point in [[-1, -9], [0, 0], [i32::MIN, i32::MAX], [i32::MAX, i32::MIN]] {
        let coord = chunk_of(point);
        let chunk = world.chunk(coord).unwrap();
        let [x, z] = origin(coord).unwrap();
        assert_eq!(chunk.coord, coord);
        assert_eq!(chunk.plots.len(), (PLOTS * PLOTS) as usize);
        let mut keys = BTreeSet::new();
        let mut parts = chunk.parts.iter();
        let mut ids = chunk.brick_ids();
        let mut anchors = BTreeSet::new();
        for (i, info) in chunk.plots.iter().enumerate() {
            let (dx, dz) = (i as i32 % PLOTS, i as i32 / PLOTS);
            assert_eq!(info.coord, [x + dx, z + dz]);
            assert_eq!(chunk_of(info.coord), coord);
            let plot = world.plot(info.coord).unwrap();
            assert_eq!(world.sample(info.coord).into_owned(), plot.surface);
            assert_eq!(info.surface, plot.surface);
            assert_eq!(info.feature, plot.feature);
            assert_eq!(info.basin, plot.basin);
            assert_eq!(info.shore, plot.shore);
            assert_eq!(info.beach, plot.beach);
            assert_eq!(info.part_count, plot.parts.len());
            if plot.shore.is_none() {
                check_flat_cap(&world, info.coord, &plot);
            }
            for mut part in plot.parts {
                let id = WorldBrickId::from_plot(info.coord, &part).unwrap();
                assert_eq!(ids.next(), Some(id));
                assert_eq!(id.x, i64::from(info.coord[0]) * 8 + i64::from(part.at[0]));
                assert_eq!(id.z, i64::from(info.coord[1]) * 8 + i64::from(part.at[2]));
                assert!(anchors.insert(id.anchor()));
                part.at[0] += dx * PLOT_STUDS;
                part.at[2] += dz * PLOT_STUDS;
                assert_eq!(parts.next(), Some(&part));
                assert!(keys.insert(part.key));
            }
        }
        assert!(parts.next().is_none());
    }
}

// The sampler still reports the Quad design as its tone. A water plot
// has a separate surface color and a single Quad on the bottom.
fn check_flat_cap(world: &World, [x, z]: [i32; 2], plot: &Plot) -> u64 {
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
    let count = 1;
    let height = if visible.column.is_none() && (top - bottom) % 4 == 0 {
        4
    } else {
        1
    };
    assert_eq!(plot.parts[0].at, [0, top - height, 0]);
    assert_eq!(plot.parts[0].brick_id, cap);
    assert_eq!(
        id.decode().height,
        if height == 4 {
            Height::Full
        } else {
            Height::Quad
        }
    );
    assert_eq!(plot.parts[count - 1].key, format!("tile/{x}/{z}/ground"));
    assert_eq!(
        plot.parts.len(),
        count + visible.feature.map_or(0, |f| f.parts.len())
    );
    visible.tone
}

#[test]
fn land_keeps_only_the_exposed_cap_across_the_height_range() {
    let world = World::new_with_version(42, pack(), 1).unwrap();
    let pos = [0, 0];
    let sea = world.plot(pos).unwrap();
    assert_eq!(sea.surface.water, Some("ocean"));
    let bed = sea.basin.unwrap();
    assert_eq!(bed.depth, 29);
    assert_eq!(sea.parts[0].at, [0, -bed.depth - 1, 0]);
    assert_eq!(sea.parts.len(), 1);
    check_flat_cap(&world, pos, &sea);
    check_raised_land(world, pos);
    let regional = World::new(42, pack()).unwrap();
    let ocean = [136, 0];
    let sea = regional.plot(ocean).unwrap();
    assert_eq!(sea.surface.water, Some("ocean"));
    check_flat_cap(&regional, ocean, &sea);
    check_raised_land(regional, ocean);
}

fn check_raised_land(mut world: World, pos: [i32; 2]) {
    for top in (1..=240).chain([
        frustum_world::MIN_ELEVATION,
        -1,
        0,
        241,
        32767,
        frustum_world::MAX_ELEVATION,
    ]) {
        world.edit_terrain(pos, top).unwrap();
        let plot = world.plot(pos).unwrap();
        assert_eq!(plot.surface.elevation, top);
        assert_eq!(plot.basin, None);
        assert_eq!(plot.surface.biome, "grassland");
        assert!(plot.surface.water.is_none() && plot.feature.is_none());
        if top == frustum_world::MIN_ELEVATION {
            assert!(plot.parts.is_empty());
        } else {
            check_flat_cap(&world, pos, &plot);
        }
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
            .sample_plot(&plot.surface.biome, world.seed(), pos)
            .unwrap()
            .ground;
        let id = check_flat_cap(&world, pos, &plot);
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
            template: None,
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
            check_flat_cap(&world, pos, &plot),
            world
                .pack()
                .sample_plot(&plot.surface.biome, world.seed(), pos)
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
    let mut original = World::new_with_version(42, pack(), 1).unwrap();
    original.edit_terrain([-1, 0], 9).unwrap();
    original.place_structure([42, -99], "flowers").unwrap();
    let saved: Changes =
        serde_json::from_slice(&serde_json::to_vec(original.changes()).unwrap()).unwrap();
    let mut world = World::restore(saved.clone(), pack()).unwrap();
    assert_eq!(world.changes(), &saved);
    assert_eq!(world.sample([-1, 0]).elevation, 9);
    let beach = world.plot([42, -99]).unwrap();
    assert_eq!(beach.feature.as_deref(), Some("flowers"));
    assert!(beach.beach);
    assert_eq!(
        (beach.surface.biome.as_str(), beach.surface.elevation),
        ("forest", 4)
    );
    let bank = world.plot([18, -15]).unwrap();
    assert_eq!(
        (bank.surface.biome.as_str(), bank.surface.elevation),
        ("grassland", 1)
    );
    assert_eq!(bank.feature.as_deref(), Some("tall-oak"));
    let shore = world.plot([53, 41]).unwrap().shore.unwrap();
    assert_eq!(shore.kind, "lake");
    assert_eq!(
        shore.heights,
        [1, 1, -4, -6, -2, -4, -6, -8, -8, -8, -10, -12, -12, -12, -14, -16]
    );
    let far = world.sample([9_999_997, -123_458]);
    // Unedited terrain uses the active pack's climate rules, even for v1.
    assert_eq!((far.biome, far.elevation), ("volcanic", 10));

    world.regenerate_chunk([-1, 0]).unwrap();
    let original = World::new_with_version(42, pack(), 1).unwrap();
    assert_eq!(
        world.chunk([-1, 0]).unwrap(),
        original.chunk([-1, 0]).unwrap()
    );
    assert_eq!(world.changes().generator_version, 1);
}

#[test]
fn changed_pack_requires_an_explicit_migration() {
    let mut world = World::new(201, pack()).unwrap();
    world.edit_terrain([0, 0], 12).unwrap();
    world.place_structure([0, 0], "tall-oak").unwrap();
    let mut assets: Vec<_> = registry().iter().cloned().collect();
    let Asset::Template { version, .. } = assets.iter_mut().find(|a| a.id() == "tall-oak").unwrap()
    else {
        unreachable!()
    };
    *version += 1;
    let custom = Registry::new(assets).unwrap().compile().unwrap();
    let saved = world.changes().clone();
    assert_eq!(
        World::restore(saved.clone(), pack()).unwrap().changes(),
        &saved
    );
    assert!(World::restore(saved, Pack::from_bytes(&custom).unwrap()).is_err());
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
        column: None,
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
        vec![edit(Some(frustum_world::MIN_ELEVATION - 1), None)],
        vec![edit(Some(frustum_world::MAX_ELEVATION + 1), None)],
        vec![edit(Some(1), Some("grassland"))], // biome instead of template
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
    // Isolate climate selection from the biomes' different relief settings.
    for asset in &mut definitions {
        if let Asset::Biome { id, world, .. } = asset {
            if id == "grassland" {
                world.roughness = 100;
            }
        }
    }
    let baseline = Registry::new(definitions.clone())
        .unwrap()
        .compile()
        .unwrap();
    let meadow = definitions
        .iter_mut()
        .find(|a| a.id() == "grassland")
        .unwrap();
    let mut json = serde_json::to_value(&*meadow).unwrap();
    json["moisture"] = serde_json::json!([23, 36]);
    *meadow = serde_json::from_value(json).unwrap();
    let updated = Registry::new(definitions).unwrap().compile().unwrap();

    for (version, alpine, river) in [(1, [-7, -6], [0, 2]), (2, [142, 0], [12, -54])] {
        let original =
            World::new_with_version(17_427, Pack::from_bytes(&baseline).unwrap(), version).unwrap();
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
    assert!(world.plot([-45, 30]).unwrap().feature.is_some());
    let clear = world.plot([-44, 30]).unwrap();
    assert_eq!(clear.basin.unwrap().spring, Some([-1, 12, 0]));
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
    let falls = [-44, 30];
    let natural = world.plot(falls).unwrap();
    assert_eq!(natural.basin.unwrap().spring, Some([-1, 12, 0]));
    world.edit_terrain([-45, 30], 30).unwrap();
    assert_eq!(world.plot(falls).unwrap().basin.unwrap().spring, None);
    world.regenerate_chunk(chunk_of([-45, 30])).unwrap();
    assert_eq!(world.plot(falls).unwrap(), natural);
}

#[test]
fn shoreline_stacks_are_connected_and_match_the_visible_cap_heights() {
    let legacy = World::new_with_version(42, pack(), 1).unwrap();
    for p in [[-1, -2], [-44, 30], [-45, 30]] {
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
        for (id, x, z) in visible.plates {
            if shore.heights[(x / 2 + 4 * (z / 2)) as usize] < 0 {
                depths.insert(BrickId::try_from(id).unwrap().decode().color);
            }
        }
        let original = check_shore_chunk(&world, chunk_of(p));
        world.edit_terrain(p, 8).unwrap();
        let restored = World::restore(world.changes().clone(), pack()).unwrap();
        check_flat_cap(&restored, p, &restored.plot(p).unwrap());
        world.regenerate_chunk(chunk_of(p)).unwrap();
        assert_eq!(world.chunk(chunk_of(p)).unwrap(), original);
    }
    assert!(depths.len() > 4);
}

fn covered_cells(id: u64, x: i32, z: i32, limit: i32) -> impl Iterator<Item = [i32; 2]> {
    let brick = BrickId::try_from(id).unwrap().brick().unwrap();
    assert_eq!(brick.shape, Shape::Brick);
    let [w, d] = Piece::new([0; 3], brick).footprint();
    assert!([x, z, w, d].iter().all(|n| n % 2 == 0));
    assert!(w <= PLOT_STUDS && d <= PLOT_STUDS);
    assert!(x >= 0 && z >= 0 && x + w <= limit && z + d <= limit);
    (z..z + d)
        .step_by(2)
        .flat_map(move |v| (x..x + w).step_by(2).map(move |u| [u, v]))
}

// Expand both representations into 2×2 cells. Rotation, finish, color and
// course height must survive changes to the horizontal footprint.
fn cell_design(id: u64) -> Parameters {
    let mut design = BrickId::try_from(id).unwrap().decode();
    design.studs_x = 2;
    design.studs_z = 2;
    design
}

#[test]
fn generated_chunks_leave_no_matching_pairs_that_fit_one_brick() {
    // Ocean, river and lake shores, plus woodland and the house at home--2x0.
    for (version, seed, chunks) in [
        (1, 42, [[0, -1], [2, -2], [6, 5], [-2, 5], [6, 0]]),
        (2, 201, [[-3, -4], [0, -7], [0, -1], [1, -1], [-2, 0]]),
    ] {
        let world = World::new_with_version(seed, pack(), version).unwrap();
        for coord in chunks {
            let chunk = world.chunk(coord).unwrap();
            let mut anchors = BTreeMap::new();
            for part in &chunk.parts {
                let brick = BrickId::try_from(part.brick_id).unwrap().brick().unwrap();
                // Door leaves need independent thresholds and panes keep their own surfaces.
                if !matches!(brick.shape, Shape::Brick | Shape::Tile)
                    || part.key.contains("/threshold-")
                {
                    continue;
                }
                let size = Piece::new([0; 3], brick).footprint();
                let mut design = cell_design(part.brick_id);
                design.direction = 0;
                if size != [PLOT_STUDS; 2] && design.transmission == 0 && design.opacity == 7 {
                    anchors.insert(part.at, (design, size, &part.key));
                }
            }
            // A rectangular pair shares a full east or south edge, in either export order.
            for (&[x, y, z], &(design, [w, d], key)) in &anchors {
                for at in [[x + w, y, z], [x, y, z + d]] {
                    let Some(&(other, [u, v], neighbor)) = anchors.get(&at) else {
                        continue;
                    };
                    let fits = if at[0] == x {
                        w == u && d + v <= PLOT_STUDS
                    } else {
                        d == v && w + u <= PLOT_STUDS
                    };
                    assert!(
                        !fits || design != other,
                        "v{version} seed {seed} chunk {coord:?}: {key} {w}×{d} at [{x},{y},{z}] \
                         and {neighbor} {u}×{v} at {at:?} can merge"
                    );
                }
            }
        }
    }
}

fn reference_courses(world: &World, chunk: &Chunk) -> BTreeMap<[i32; 3], (Parameters, bool)> {
    let mut expected = BTreeMap::new();
    for info in &chunk.plots {
        let Some(shore) = info.shore else { continue };
        let visible = world.visible_plot(info.coord).unwrap();
        assert_eq!(visible.shore, Some(shore));
        let [ox, oz] = info.coord.map(|p| p.rem_euclid(PLOTS) * PLOT_STUDS);
        let mut tops = [None; 16];
        for (id, x, z) in visible.plates {
            let top = shore.heights[(x / 2 + 4 * (z / 2)) as usize];
            let cap = cell_design(id);
            for [u, v] in covered_cells(id, x, z, PLOT_STUDS) {
                assert!(tops[(u / 2 + 4 * (v / 2)) as usize].replace(top).is_none());
                let mut y = shore.base();
                while y < top {
                    let step = if top - y >= 4 { 4 } else { 1 };
                    let exposed = y + step == top;
                    let mut course = cap;
                    course.height = if step == 4 {
                        Height::Full
                    } else {
                        Height::Quad
                    };
                    if exposed {
                        assert_eq!(course, cap);
                    }
                    assert!(expected
                        .insert([ox + u, y, oz + v], (course, exposed))
                        .is_none());
                    y += step;
                }
            }
        }
        assert_eq!(tops, shore.heights.map(Some));
    }
    expected
}

fn check_shore_chunk(world: &World, coord: [i32; 2]) -> Chunk {
    let chunk = world.chunk(coord).unwrap();
    let anchors: BTreeSet<_> = chunk.brick_ids().map(WorldBrickId::anchor).collect();
    assert_eq!(anchors.len(), chunk.parts.len());
    let layers = world.shore_layers(coord).unwrap();
    let mut expected = reference_courses(world, &chunk);
    let mut parts = chunk.parts.as_slice();
    let mut keys = BTreeSet::new();
    assert!(parts.iter().all(|p| keys.insert(&p.key)));
    for info in &chunk.plots {
        let (export, rest) = parts.split_at(info.part_count);
        parts = rest;
        let owned = layers.owned(info.coord);
        let Some(shore) = info.shore else {
            assert!(owned.is_empty());
            continue;
        };
        let plot = world.plot(info.coord).unwrap();
        assert_eq!(plot.shore, Some(shore));
        let vegetation = world
            .visible_plot(info.coord)
            .unwrap()
            .feature
            .map_or(0, |f| f.parts.len());
        assert_eq!(plot.parts.len(), owned.len() + 1 + vegetation);
        assert_eq!(info.part_count, plot.parts.len());
        let [ox, oz] = info.coord.map(|p| p.rem_euclid(PLOTS) * PLOT_STUDS);
        for (local, global) in plot.parts.iter().zip(export) {
            let [x, y, z] = local.at;
            assert_eq!(global.at, [ox + x, y, oz + z]);
            assert_eq!(global.brick_id, local.brick_id);
            assert_eq!(global.key, local.key);
        }

        let support = &plot.parts[0];
        let [px, pz] = info.coord;
        assert_eq!(support.key, format!("tile/{px}/{pz}/ground"));
        assert_eq!(support.at, [0, shore.base() - 1, 0]);
        assert!(support.at[1] >= frustum_world::COAST_BASE);
        assert_eq!(support.brick_id, shore.support());
        let base = BrickId::try_from(support.brick_id).unwrap().decode();
        assert_eq!(
            (base.studs_x, base.studs_z, base.height),
            (8, 8, Height::Quad)
        );

        for (part, brick) in plot.parts[1..].iter().zip(owned) {
            assert_eq!((part.at, part.brick_id), (brick.at, brick.brick_id));
            let [x, y, z] = brick.at;
            assert!((0..PLOT_STUDS).contains(&x) && (0..PLOT_STUDS).contains(&z));
            let design = cell_design(brick.brick_id);
            let mut exposed = false;
            for [u, v] in covered_cells(brick.brick_id, ox + x, oz + z, STUDS) {
                let (want, visible) = expected
                    .remove(&[u, y, v])
                    .unwrap_or_else(|| panic!("unexpected or overlapping brick at {u},{y},{v}"));
                assert_eq!(design, want);
                exposed |= visible;
            }
            assert_eq!(brick.exposed, exposed);
        }
    }
    assert!(parts.is_empty());
    assert!(expected.is_empty(), "missing courses in chunk {coord:?}");
    chunk
}

#[test]
fn fallback_keeps_whole_shore_joins_in_other_parts_of_the_layer() {
    let world = World::new_with_version(42, pack(), 1).unwrap();
    // In each of these layers, free packing costs one extra brick. The
    // last pair consists of two exposed 2×8 Quads on either side of X=-104.
    for (x, z, w, d, exposed) in [
        (376i32, -140i32, 4, 6, false),
        (398, 12, 4, 4, false),
        (-106, 336, 4, 8, true),
    ] {
        let owner = [x, z].map(|n| n.div_euclid(PLOT_STUDS));
        let chunk = chunk_of(owner);
        check_shore_chunk(&world, chunk);
        let layers = world.shore_layers(chunk).unwrap();
        let at = [x.rem_euclid(PLOT_STUDS), -4, z.rem_euclid(PLOT_STUDS)];
        let part = layers.owned(owner).iter().find(|p| p.at == at).unwrap();
        let id = BrickId::try_from(part.brick_id).unwrap().decode();
        assert_eq!((id.studs_x, id.studs_z, id.height), (w, d, Height::Quad));
        assert_eq!(part.exposed, exposed);
    }
}

#[test]
fn sand_courses_span_plots_and_split_when_the_neighbor_is_edited() {
    let mut world = World::new(201, pack()).unwrap();
    let coord = [1, -1];
    let original = check_shore_chunk(&world, coord);
    let layers = world.shore_layers(coord).unwrap();
    assert!(layers.owned([0, -6]).is_empty()); // Same local index, different chunk.

    // At Z = -42 the sand steps up from one to three exposed Quad layers.
    for (x, y, width) in [(70, 0, 8), (72, 1, 6), (76, 2, 2)] {
        let owner = [x / PLOT_STUDS, -6];
        let at = [x % PLOT_STUDS, y, 6];
        let mut sand = Parameters::new(width, 2, 0xf3da9f);
        sand.height = Height::Quad;
        let id = BrickId::encode(sand).unwrap().raw();
        assert!(
            layers
                .owned(owner)
                .iter()
                .any(|b| b.at == at && b.brick_id == id && b.exposed),
            "missing {width}×2 plate at [{x}, {y}, -42]"
        );
    }

    // Cutting the shared plate changes the owner's physical pieces but
    // leaves that plot's surface and local sampler unchanged.
    let owner = [8, -6];
    let before = world.plot(owner).unwrap();
    let plates = world.visible_plot(owner).unwrap().plates;
    world.edit_terrain([9, -6], 4).unwrap();
    let edited = World::restore(world.changes().clone(), pack()).unwrap();
    let split = check_shore_chunk(&edited, coord);
    assert_eq!(split, world.chunk(coord).unwrap());
    let after = edited.plot(owner).unwrap();
    assert_ne!(before.parts, after.parts);
    assert_eq!(before.shore, after.shore);
    assert_eq!(plates, edited.visible_plot(owner).unwrap().plates);
    world.regenerate_chunk(coord).unwrap();
    assert_eq!(world.chunk(coord).unwrap(), original);
}

#[test]
fn shore_courses_preserve_quarter_turned_ground() {
    let mut assets: Vec<_> = registry().iter().cloned().collect();
    let Asset::Biome { ground, .. } = assets.iter_mut().find(|a| a.id() == "desert").unwrap()
    else {
        unreachable!()
    };
    let mut sand = ground.parse::<BrickId>().unwrap().decode();
    sand.direction = 1;
    sand.roughness = 3;
    *ground = BrickId::encode(sand).unwrap().to_string();
    let bytes = Registry::new(assets).unwrap().compile().unwrap();
    let world = World::new_with_version(42, Pack::from_bytes(&bytes).unwrap(), 1).unwrap();
    check_shore_chunk(&world, [0, -1]);
    let layers = world.shore_layers([0, -1]).unwrap();
    assert!(layers.owned([4, -8]).iter().any(|part| {
        let design = BrickId::try_from(part.brick_id).unwrap().decode();
        design.direction == 1 && design.roughness == 3 && design.studs_x != design.studs_z
    }));
}

#[test]
fn placing_a_template_preserves_the_ground_at_a_biome_boundary() {
    let mut world = World::new(201, pack()).unwrap();
    let plot = [0, -1];
    let tone = check_flat_cap(&world, plot, &world.plot(plot).unwrap());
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
    check_flat_cap(&world, plot, &world.plot(plot).unwrap());
}

#[test]
fn world_ids_use_absolute_layers_and_exact_hex_designs() {
    let mut world = World::new_with_version(42, pack(), 1).unwrap();
    let tree = [18, -15];
    let plot = world.plot(tree).unwrap();
    assert_eq!(plot.feature.as_deref(), Some("tall-oak"));
    let chunk = world.chunk(chunk_of(tree)).unwrap();
    let ids: BTreeSet<_> = chunk.brick_ids().collect();
    assert_eq!(ids.len(), chunk.parts.len());
    for part in plot.parts {
        let id = WorldBrickId::from_plot(tree, &part).unwrap();
        assert!(ids.contains(&id));
        assert_eq!(id.brick_id, part.brick_id);
        let json = serde_json::to_value(id).unwrap();
        assert_eq!(json["brickId"], format!("0x{:016X}", part.brick_id));
        assert_eq!(serde_json::from_value::<WorldBrickId>(json).unwrap(), id);
    }
    for top in [0, 1, frustum_world::SEA_LEVEL, u16::MAX] {
        world
            .edit_terrain(tree, frustum_world::elevation(top))
            .unwrap();
        let plot = world.plot(tree).unwrap();
        if top == 0 {
            assert!(plot.parts.is_empty());
            continue;
        }
        let cap = &plot.parts[0];
        let id = WorldBrickId::from_plot(tree, cap).unwrap();
        assert_eq!(
            id.y,
            u32::from(frustum_world::absolute_y(cap.at[1]).unwrap())
        );
    }
}

#[test]
fn bedrock_preserves_id_alignment_and_allows_placements_at_zero() {
    let mut world = World::new(80, pack()).unwrap();
    world
        .edit_terrain([0, 0], frustum_world::MIN_ELEVATION)
        .unwrap();
    world
        .edit_terrain([1, 0], frustum_world::MIN_ELEVATION)
        .unwrap();
    world.place_structure([1, 0], "rocks").unwrap();
    let chunk = world.chunk([0, 0]).unwrap();
    assert_eq!(chunk.plots[0].part_count, 0);
    assert_eq!(chunk.brick_ids().len(), chunk.parts.len());
    let rocks = world.plot([1, 0]).unwrap();
    assert_eq!(chunk.plots[1].part_count, rocks.parts.len());
    assert!(rocks
        .parts
        .iter()
        .any(|p| WorldBrickId::from_plot([1, 0], p).unwrap().y == 0));
    for (part, id) in chunk.bricks() {
        assert_eq!(Some(id), WorldBrickId::from_chunk(chunk.coord, part));
        assert_eq!(id.brick_id, part.brick_id);
        assert!(frustum_world::absolute_y(part.at[1]).is_some());
    }
    let restored = World::restore(world.changes().clone(), pack()).unwrap();
    assert_eq!(restored.chunk([0, 0]).unwrap(), chunk);
}

#[test]
fn grassland_slopes_keep_plants_grounded_without_flattening_the_plot() {
    use frustum_physics::Scene;
    let world = World::new(42, pack()).unwrap();
    // Gentle relief fits a single step and does not need any extra courses.
    let flat = world.visible_plot([16, 1]).unwrap();
    assert_eq!(flat.plates.len(), 1);
    assert!(flat.shore.is_none());

    for (coord, name) in [
        ([20, 9], "flowers"),
        ([20, 7], "tall-pine"),
        ([20, 10], "tall-oak"),
    ] {
        let tile = world.visible_plot(coord).unwrap();
        let slope = tile.shore.unwrap();
        assert_eq!(slope.kind, "terrain");
        assert!(tile.plates.len() > 1);
        let feature = tile.feature.unwrap();
        assert_eq!(feature.id, name);
        let plot = world.plot(coord).unwrap();
        let prefix = format!("tile/{}/{}/{name}/", coord[0], coord[1]);
        let parts: Vec<_> = plot
            .parts
            .iter()
            .filter(|p| p.key.starts_with(&prefix))
            .collect();
        assert_eq!(parts.len(), feature.parts.len());
        let [ox, oz] = coord.map(|p| p * PLOT_STUDS);
        let mut contacts = Vec::new();
        world.visit(
            [ox as f64, oz as f64],
            [(ox + 8) as f64, (oz + 8) as f64],
            &mut |c| contacts.push(c),
        );
        for p in parts {
            let [x, y, z] = p.at;
            let brick = BrickId::try_from(p.brick_id).unwrap().brick().unwrap();
            let [w, d] = Piece::new(p.at, brick).footprint();
            for u in x..x + w {
                for v in z..z + d {
                    let top = slope.height_at([u as f64, v as f64]);
                    assert!(top <= y);
                    if y == tile.feature_y {
                        assert_eq!(top, y);
                    }
                }
            }
            if y == tile.feature_y {
                let min = [f64::from(ox + x), f64::from(y) / 3., f64::from(oz + z)];
                assert!(contacts.iter().any(|c| c.min == min && c.max[1] > min[1]));
            }
        }
    }
}

#[test]
fn grassland_cliffs_spread_over_plot_and_chunk_boundaries() {
    // Four independently packed chunks around plot [30, 32].
    let world = World::configured(201, pack()).unwrap();
    let mut field = [[0; 64]; 64];
    let mut raw = [[0; 16]; 16];
    for chunk in [[4, 4], [3, 3], [4, 3], [3, 4]] {
        for plot in world.chunk(chunk).unwrap().plots {
            let [x, z] = plot.coord.map(|v| (v - 24) as usize);
            assert_eq!(plot.surface.biome, "grassland");
            raw[z][x] = plot.surface.elevation;
            let heights = if let Some(s) = plot.shore {
                let v = world.visible_plot(plot.coord).unwrap();
                assert_eq!(s.support(), v.tone, "dry support at {:?}", plot.coord);
                s.heights
            } else {
                [plot.surface.elevation; 16]
            };
            for (i, h) in heights.into_iter().enumerate() {
                field[z * 4 + i / 4][x * 4 + i % 4] = h;
            }
        }
    }
    fn max_step<const N: usize>(field: &[[i32; N]; N]) -> i32 {
        let mut max = 0;
        for z in 0..N {
            for x in 0..N {
                if x > 0 {
                    max = max.max((field[z][x] - field[z][x - 1]).abs());
                }
                if z > 0 {
                    max = max.max((field[z][x] - field[z - 1][x]).abs());
                }
            }
        }
        max
    }
    assert!(max_step(&raw) > 12);
    assert_eq!(max_step(&field), 3);
}

#[test]
fn roads_keep_their_grade_across_biomes_and_districts_in_either_load_order() {
    let world = World::configured(201, pack()).unwrap();
    let mut paved = BTreeMap::new();
    let mut chunks = Vec::new();
    for z in 0..=1 {
        for x in -3..=1 {
            let chunk = world.chunk([x, z]).unwrap();
            for info in &chunk.plots {
                let p = info.coord;
                if world.paving_at(p).is_none() {
                    continue;
                }
                assert!(info.surface.water.is_none());
                assert!(world.building_at(p).is_none());
                let plot = world.visible_plot(p).unwrap();
                let feature = plot.feature().unwrap();
                assert_eq!(info.feature.as_deref(), Some(feature.id));
                for part in feature
                    .parts
                    .iter()
                    .filter(|part| part.key.starts_with("road-"))
                {
                    let tile = BrickId::try_from(part.brick_id).unwrap().decode();
                    let [x, y, z] = part.at;
                    assert!(
                        tile.shape_type == Shape::Tile as u8
                            || tile.shape_type == Shape::Brick as u8
                    );
                    assert_eq!(tile.height, Height::Quad);
                    for v in z..z + i32::from(tile.studs_z) {
                        for u in x..x + i32::from(tile.studs_x) {
                            let stud = [8 * p[0] + u, 8 * p[1] + v];
                            let h = y + plot.feature_y;
                            assert!(paved.insert(stud, (h, plot.surface.biome)).is_none());
                        }
                    }
                }
            }
            chunks.push(chunk);
        }
    }
    let (mut grades, mut crossings, mut seam) = (0, 0, 0);
    for (&[x, z], &(h, biome)) in &paved {
        for next in [[x + 1, z], [x, z + 1]] {
            let Some(&(other, neighbor)) = paved.get(&next) else {
                continue;
            };
            assert!(h.abs_diff(other) <= 1, "step at {x},{z}");
            grades += usize::from(h != other);
            crossings += usize::from(biome != neighbor);
            // The district boundary runs between plot columns 1 and 2.
            if x == 15 && next[0] == 16 {
                assert_eq!(other, h);
                seam += 1;
            }
        }
    }
    assert!(grades > 0 && crossings > 0);
    assert_eq!(seam, 32);
    let restored = World::restore(world.changes().clone(), pack()).unwrap();
    for c in chunks.into_iter().rev() {
        assert_eq!(restored.chunk(c.coord).unwrap(), c);
    }
}

#[test]
fn streetlights_alternate_across_world_zero_and_the_district_boundary() {
    let world = World::configured(201, pack()).unwrap();
    let mut posts = Vec::new();
    // The district boundary is at plot X = 2, halfway between two posts.
    for x in -10..6 {
        for z in 70..74 {
            let plot = world.visible_plot([x, z]).unwrap();
            for part in plot.feature().unwrap().parts {
                if part.key.starts_with("streetlight-") && part.at[1] == 1 {
                    posts.push([x * PLOT_STUDS + part.at[0], z * PLOT_STUDS + part.at[2]]);
                }
            }
        }
    }
    assert_eq!(posts, [[-64, 560], [-32, 591], [0, 560], [32, 591]]);
}

#[test]
fn roads_keep_both_sidewalks_at_a_district_crossing_beside_a_local_street() {
    let world = World::configured(42, pack()).unwrap();
    // The local streets on either side must not shave a stud off either curb.
    for x in [20, 27] {
        assert_eq!(world.paving_at([x, -45]), Some(Paving::Road));
    }
    for (z, edge) in [(-47, 7), (-46, 0)] {
        let mut row = Vec::new();
        for x in 22..26 {
            let plot = world.visible_plot([x, z]).unwrap();
            let mut strip = [None; 8];
            for part in plot
                .feature()
                .unwrap()
                .parts
                .iter()
                .filter(|part| part.key.starts_with("road-"))
            {
                let [u, _, v] = part.at;
                let tile = BrickId::try_from(part.brick_id).unwrap().decode();
                if (v..v + i32::from(tile.studs_z)).contains(&edge) {
                    for i in u..u + i32::from(tile.studs_x) {
                        assert!(strip[i as usize].replace(tile.color).is_none());
                    }
                }
            }
            row.extend(strip.map(Option::unwrap));
        }
        let (walk, lane) = (row[0], row[4]);
        assert_ne!(walk, lane);
        assert_eq!(
            row,
            [[walk; 4].as_slice(), &[lane; 24], &[walk; 4]].concat()
        );
    }
}

#[test]
fn roads_support_walking_from_the_front_path_up_a_sloped_street() {
    use frustum_world::Input;
    let world = World::configured(201, pack()).unwrap();
    assert!(world.building_at([76, 35]).is_some());
    // Both plots between the front door and the next free cell need paving.
    for z in [36, 37] {
        assert_eq!(world.paving_at([76, z]), Some(Paving::Path));
    }
    let mut player = world.spawn_player([612., 292.]).unwrap();
    let start = player.state().position;
    assert_eq!(start, [612., 5., 292.]);
    // Follow the path south, turn west and walk up the bend to the east.
    for (movement, steps) in [
        ([0., 1.], 198),
        ([-1., 0.], 255),
        ([0., -1.], 452),
        ([1., 0.], 283),
    ] {
        for _ in 0..steps {
            player.step(
                &world,
                Input {
                    movement,
                    ..Input::default()
                },
            );
        }
    }
    let end = player.state();
    assert!(end.grounded && end.respawns == 0);
    let [x, y, z] = end.position;
    assert!(
        (x - 616.).abs() < 1. && (z - 256.).abs() < 1. && y > start[1],
        "{end:?}"
    );
    assert_eq!(world.paving_at([76, 32]), Some(Paving::Road));
}

#[test]
fn roads_keep_the_water_below_a_bridge_and_the_hill_above_a_tunnel() {
    use frustum_world::{absolute_y, Input};
    let world = World::configured(201, pack()).unwrap();
    let bridge = world.visible_plot([87, 61]).unwrap();
    assert_eq!(bridge.feature().unwrap().id, "paving.bridge");
    assert!(bridge.basin.is_some() && bridge.feature_y >= 18);
    assert!(world.water_at([698., -0.5, 490.]).is_some());
    assert!(world.water_at([698., 1., 490.]).is_none());
    let on_deck = world.spawn_player([698., 490.]).unwrap().state();
    assert_eq!(
        on_deck.position,
        [698., f64::from(bridge.feature_y + 1) / 3., 490.]
    );

    let tunnel = world.visible_plot([218, 183]).unwrap();
    assert_eq!(tunnel.feature().unwrap().id, "paving.tunnel");
    let profile = world.terrain_at([1750, 1466]).unwrap();
    let base = absolute_y(tunnel.feature_y).unwrap();
    assert_eq!(profile.clearance(base + 1), Some((base, Some(base + 38))));
    assert!(profile.is_solid(base + 38) && profile.top >= base + 43);

    // Cross both portals and both banks without jumping.
    for (start, movement, ticks, axis, beyond) in [
        ([698., 450.], [0., 1.], 600, 2, 528.),
        ([1698., 1466.], [1., 0.], 1080, 0, 1840.),
    ] {
        let mut player = world.spawn_player(start).unwrap();
        for _ in 0..ticks {
            player.step(
                &world,
                Input {
                    movement,
                    ..Input::default()
                },
            );
        }
        let end = player.state();
        assert!(
            end.grounded && end.respawns == 0 && end.position[axis] > beyond,
            "{end:?}"
        );
    }
}

#[test]
fn roundabouts_span_eight_plots_and_keep_one_lamp_per_approach() {
    let world = World::configured(201, pack()).unwrap();
    // Both a four-way junction and a T whose island straddles a chunk boundary.
    for ([x, z], arms) in [([80, 120], 4), ([-408, 412], 3)] {
        let level = world.visible_plot([x + 3, z + 3]).unwrap().feature_y;
        let (mut lamps, mut signs) = (0, 0);
        // Include all four shortened approaches when counting fixtures.
        for dz in -2..10 {
            for dx in -2..10 {
                let coord = [x + dx, z + dz];
                let plot = world.visible_plot(coord).unwrap();
                let inside = (0..8).contains(&dx) && (0..8).contains(&dz);
                let corner = matches!(dx, 0 | 7) && matches!(dz, 0 | 7);
                let feature = plot.feature();
                let ring = feature
                    .as_ref()
                    .is_some_and(|f| f.id == "paving.roundabout");
                assert_eq!(ring, inside && !corner, "{coord:?}");
                if ring {
                    assert_eq!(plot.feature_y, level);
                }
                if corner {
                    assert_eq!(world.paving_at(coord), None);
                }
                if let Some(f) = feature {
                    for part in f.parts {
                        if part.key.starts_with("streetlight-") && part.at[1] == 1 {
                            assert!(ring);
                            lamps += 1;
                        }
                        if part.key.starts_with("sign-") && part.at[1] == 21 {
                            assert!(ring);
                            signs += 1;
                        }
                    }
                }
            }
        }
        assert_eq!((lamps, signs), (arms, arms));
    }
}

#[test]
fn roads_place_structures_and_furniture_without_overlapping_paving() {
    let world = World::configured(201, pack()).unwrap();
    let restored = World::restore(world.changes().clone(), pack()).unwrap();
    let mut tunnel_clearance = [BTreeSet::new(), BTreeSet::new()];
    for (x, z, width, depth, kind) in [
        (86, 58, 4, 8, "paving.bridge"),
        (214, 182, 16, 4, "paving.tunnel"),
        (80, 120, 8, 8, "paving.roundabout"),
        (34, -18, 12, 4, "paving.switchback"),
    ] {
        let mut found = false;
        for coord in (z..z + depth).flat_map(|v| (x..x + width).map(move |u| [u, v])) {
            let plot = world.visible_plot(coord).unwrap();
            let Some(feature) = plot.feature().filter(|f| f.id == kind) else {
                continue;
            };
            found = true;
            assert_eq!(world.paving_at(coord), Some(Paving::Road));
            assert_eq!(world.plot(coord).unwrap(), restored.plot(coord).unwrap());
            let mut used = BTreeSet::new();
            for part in feature.parts {
                let brick = BrickId::try_from(part.brick_id).unwrap().decode();
                let [u, y, v] = part.at;
                let height = if brick.height == Height::Quad { 1 } else { 4 };
                for i in u..u + i32::from(brick.studs_x) {
                    for j in v..v + i32::from(brick.studs_z) {
                        assert!((0..8).contains(&i) && (0..8).contains(&j));
                        // The east-west bore has two 12-stud lanes between
                        // 4-stud sidewalks. Measure from the paving top.
                        let across = (coord[1] - z) * PLOT_STUDS + j;
                        if kind == "paving.tunnel" && y > 0 && (4..28).contains(&across) {
                            let lane = (across / 16) as usize;
                            tunnel_clearance[lane].insert((brick.emission > 0, y - 1));
                        }
                        for k in y..y + height {
                            assert!(used.insert([i, k, j]), "overlap at {coord:?} on {part:?}");
                        }
                    }
                }
            }
        }
        assert!(found, "missing {kind}");
    }
    for lane in tunnel_clearance {
        // Eight full bricks fit under the lights, with an extra Quad elsewhere.
        assert_eq!(lane, BTreeSet::from([(true, 32), (false, 33)]));
    }
}

#[test]
fn roads_can_be_disabled_overridden_and_mined_without_rerouting() {
    let mut world = World::configured(201, pack()).unwrap();
    let p = [0, 10];
    let neighbor = world.plot([1, 10]).unwrap();
    let mut settings = world.changes().clone();
    settings.scales.roads.enabled = false;
    assert_eq!(World::restore(settings, pack()).unwrap().paving_at(p), None);

    let original = world.plot(p).unwrap();
    let part = original.parts.last().unwrap();
    assert_eq!(
        BrickId::try_from(part.brick_id)
            .unwrap()
            .decode()
            .shape_type,
        Shape::Tile as u8
    );
    let mut save = world.changes().clone();
    save.removed.push(WorldBrickId::from_plot(p, part).unwrap());
    let restored = World::restore(save, pack()).unwrap();
    let mined = restored.plot(p).unwrap();
    assert!(!mined.parts.contains(part));
    assert_eq!(mined.parts.len() + 1, original.parts.len());
    assert_eq!(restored.plot([1, 10]).unwrap(), neighbor);

    world.edit_terrain(p, 24).unwrap();
    assert_eq!(world.paving_at(p), None);
    assert_eq!(world.plot([1, 10]).unwrap(), neighbor);
    world.regenerate_chunk([0, 1]).unwrap();
    assert_eq!(world.plot(p).unwrap(), original);
}

#[test]
fn roads_fill_the_grassland_embankment_beside_a_high_street() {
    let world = World::configured(201, pack()).unwrap();
    let road = world.visible_plot([2, 10]).unwrap();
    let land = world.visible_plot([2, 9]).unwrap();
    assert_eq!(world.paving_at([2, 10]), Some(Paving::Road));
    assert!(road.surface.elevation > land.surface.elevation + 3);
    assert_eq!(land.surface.biome, "grassland");
    for i in 0..4 {
        let road_height = road.shore.map_or(road.surface.elevation, |s| s.heights[i]);
        let land_height = land
            .shore
            .map_or(land.surface.elevation, |s| s.heights[i + 12]);
        assert!(road_height.abs_diff(land_height) <= 3);
    }
}
