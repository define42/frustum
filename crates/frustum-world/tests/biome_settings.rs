#![cfg(not(target_arch = "wasm32"))]

use frustum_content::{Asset, Pack, Registry};
use frustum_world::{Palette, World};
use serde_json::{json, Value};
use std::path::Path;

fn compile(assets: &[Value]) -> Result<Pack, String> {
    let source = serde_json::from_value::<Vec<Asset>>(json!(assets)).map_err(|e| e.to_string())?;
    Pack::from_bytes(&Registry::new(source)?.compile()?)
}

fn custom() -> Vec<Value> {
    vec![
        json!({"kind":"biome","id":"jungle","version":1,"ground":"0x1730000159D3B4E7",
              "temperature":[-50,50],"moisture":[0,100],"density":0,"buildingChance":100,
              "buildings":[{"template":"cottage","weight":1}],
              "world":{"mapColor":[12,45,67],"roughness":0,"elevationOffset":6}}),
        json!({"kind":"biome","id":"lagoon","version":1,"ground":"0x17300000C8F3B4E7",
              "temperature":[-50,50],"moisture":[0,100],"density":0,
              "world":{"water":{"beachBiome":"jungle","reclaimedLand":"jungle",
                      "terrain":{"oceans":false,"lakes":false,"riverWidth":0}}}}),
        json!({"kind":"template","id":"cottage","version":1,
               "generator":{"type":"house","palette":"coastal","doorDesigns":[3]}}),
    ]
}

#[test]
fn seeded_caves_connect_to_the_surface_and_dry_basins_stay_dry() {
    use frustum_content::FormationKind::{Cave, DryBasin};
    use frustum_world::{absolute_y, chunk_of, Input, Player, TerrainColumn};

    let mut assets = custom();
    assets[0]["world"]["formations"] = json!([
        {"type":"cave","id":"passage","spacing":48,"length":10,"width":1,"depth":40,"height":24},
        {"type":"dry-basin","id":"sink","spacing":36,"radius":8,"depth":12}
    ]);
    let mut world = World::new(201, compile(&assets).unwrap()).unwrap();
    let other_seed = World::new(202, compile(&assets).unwrap()).unwrap();
    let plots = || (-48..=48).flat_map(|z| (-48..=48).map(move |x| [x, z]));
    let entrance = plots()
        .find(|&p| {
            world.sample(p).cave_entrance == Some(p)
                && other_seed.sample(p).cave_entrance != Some(p)
        })
        .expect("seeded cave entrance");
    let direction = [[1, 0], [-1, 0], [0, 1], [0, -1]]
        .into_iter()
        .find(|&[dx, dz]| {
            let next = world.sample([entrance[0] + dx, entrance[1] + dz]);
            next.cave_entrance == Some(entrance) && next.elevation < 26
        })
        .unwrap();
    let along = |step: i32| std::array::from_fn(|i| entrance[i] + step * direction[i]);
    let studs = |p: [i32; 2]| p.map(|x| i64::from(x) * 8 + 4);
    let below = along(9);
    let floor = -14;
    let air = world.terrain_at(studs(below)).unwrap();
    assert_eq!(
        air.clearance(absolute_y(floor).unwrap()),
        Some((absolute_y(floor).unwrap(), absolute_y(floor + 24),))
    );
    assert!(air.water.is_empty());
    assert_eq!(world.sample(below).formation, Some(Cave));
    let seam = (10..=18)
        .find(|&n| chunk_of(along(n)) != chunk_of(along(n - 1)))
        .unwrap();
    let across = world
        .terrain_section(chunk_of(along(seam)), absolute_y(floor).unwrap() / 96)
        .unwrap();
    assert!(across.faces.iter().any(|f| f.normal[1] == 1));
    assert!(world.terrain_faces(along(seam)).unwrap().is_some());

    let [x, z] = studs(along(-1)).map(|n| n as f64);
    let mut player = world.spawn_player([x, z]).unwrap();
    assert_eq!(player.state().position, [x, 26. / 3., z]);
    let [tx, tz] = studs(along(seam)).map(|n| n as f64);
    let axis = usize::from(direction[0] == 0);
    let position = |p: &Player| p.state().position[2 * axis];
    let sign = f64::from(direction[axis]);
    let target = [tx, tz][axis];
    for _ in 0..1200 {
        player.step(
            &world,
            Input {
                movement: direction.map(f64::from),
                ..Default::default()
            },
        );
        if (position(&player) - target) * sign >= 0. {
            break;
        }
    }
    assert!(
        (position(&player) - target).abs() < 0.2,
        "{:?}",
        player.state()
    );
    assert_eq!(player.state().position[1], f64::from(floor) / 3.);
    assert!(world.water_at(player.state().position).is_none());
    let start = [x, z][axis];
    for _ in 0..1200 {
        player.step(
            &world,
            Input {
                movement: direction.map(|v| f64::from(-v)),
                ..Default::default()
            },
        );
        if (position(&player) - start) * sign <= 0. {
            break;
        }
    }
    assert!(
        (position(&player) - start).abs() < 0.2,
        "{:?}",
        player.state()
    );
    assert_eq!(player.state().position[1], 26. / 3.);
    assert_eq!(player.state().respawns, 0);

    let basin = plots()
        .find(|&p| {
            let s = world.sample(p);
            s.formation == Some(DryBasin) && s.elevation == -12
        })
        .expect("dry basin below sea level");
    let [bx, bz] = studs(basin).map(|n| n as f64);
    let position = [bx, -4., bz];
    assert!(Player::spawn(&world, position).is_ok());
    assert!(world.water_at(position).is_none());
    assert_eq!(
        world.terrain_at(studs(basin)).unwrap(),
        TerrainColumn::flat(absolute_y(-12).unwrap())
    );
    assert!(world.terrain_faces(basin).unwrap().is_some());
    assert!(world.changes().edits.is_empty());

    let restored = World::restore(world.changes().clone(), compile(&assets).unwrap()).unwrap();
    for p in [entrance, below, basin] {
        assert_eq!(restored.plot(p).unwrap(), world.plot(p).unwrap());
    }
    world
        .edit_column(below, TerrainColumn::flat(absolute_y(26).unwrap()))
        .unwrap();
    assert_ne!(world.terrain_at(studs(below)).unwrap(), air);
    world.regenerate_chunk(chunk_of(below)).unwrap();
    assert_eq!(world.terrain_at(studs(below)).unwrap(), air);
}

#[test]
fn biome_json_rejects_unwalkable_cave_clearance_and_wet_dry_basins() {
    let mut assets = custom();
    for form in [
        json!({"type":"cave","spacing":48,"length":10,"width":1,"depth":40,"height":12}),
        json!({"type":"cave","spacing":12,"length":24,"width":4,"depth":60,"height":24}),
        json!({"type":"dry-basin","spacing":36,"radius":8}),
    ] {
        assets[0]["world"]["formations"] = json!([form]);
        assert!(compile(&assets).is_err());
    }
    assets[0]["world"]["formations"] = json!([]);
    assets[1]["world"]["formations"] =
        json!([{"type":"dry-basin","spacing":36,"radius":8,"depth":12}]);
    assert!(compile(&assets).is_err());
}

#[test]
fn karst_pack_places_caves_and_dry_basins_in_different_biomes() {
    use frustum_content::FormationKind::{Cave, DryBasin};

    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tests/fixtures/world/karst");
    let bytes = Registry::load(path).unwrap().compile().unwrap();
    let world = World::configured(201, Pack::from_bytes(&bytes).unwrap()).unwrap();
    let mut cave = None;
    let mut basin = None;
    for z in -96..=96 {
        for x in -96..=96 {
            let plot = [x, z];
            let s = world.sample(plot);
            match s.formation {
                Some(Cave) => {
                    assert_eq!((s.biome, s.water), ("karst", None));
                    if s.cave_entrance == Some(plot) {
                        cave = Some(plot);
                    }
                }
                Some(DryBasin) => {
                    assert_eq!((s.biome, s.water), ("salt-pan", None));
                    if s.elevation < 0 {
                        basin = Some(plot);
                    }
                }
                _ => {}
            }
        }
    }
    assert!(
        cave.is_some(),
        "seed 201 must have a walk-in cave in the example area"
    );
    assert!(
        basin.is_some(),
        "seed 201 must have a dry basin below sea level in the example area"
    );
}

#[test]
fn no_builtin_names_needed_for_land_water_houses_or_saves() {
    let assets = custom();
    let pack = compile(&assets).unwrap();
    assert_eq!(pack.map_color("jungle"), Some([12, 45, 67]));
    assert_eq!(pack.water_biome().unwrap().0, "lagoon");
    let world = World::new(201, pack).unwrap();
    for p in [[0, 0], [32, -111], [i32::MIN, i32::MAX]] {
        let s = world.sample(p);
        assert_eq!((s.biome, s.elevation, s.water), ("jungle", 26, None));
    }
    assert!(world.building_destinations().is_empty());
    let house = world.building_at([11, 3]).unwrap();
    assert_eq!(house.plan.palette, Palette::Coastal);
    assert_eq!(house.plan.door_design, 3);
    let restored = World::restore(world.changes().clone(), compile(&assets).unwrap()).unwrap();
    assert_eq!(
        restored.chunk([1, 0]).unwrap(),
        world.chunk([1, 0]).unwrap()
    );
}

#[test]
fn peak_boost_changes_high_ground_only_and_obeys_the_world_limit() {
    let mut assets = custom();
    assets[0]["buildingChance"] = json!(0);
    for (base, boost, expected) in [
        (26, 96, 26),
        (80, 96, 80),
        (112, 72, 148),
        (144, 0, 144),
        (144, 96, 240),
        (144, 32643, frustum_world::MAX_ELEVATION),
    ] {
        assets[0]["world"]["elevationOffset"] = json!(base - 20);
        assets[0]["world"]["peakBoost"] = json!(boost);
        let world = World::new(201, compile(&assets).unwrap()).unwrap();
        assert_eq!(world.sample([0, 0]).elevation, expected);
        assert_eq!(
            world.chunk([0, 0]).unwrap().plots[0].surface.elevation,
            expected
        );
    }
    assets[0]["world"]["peakBoost"] = json!(32644);
    assert!(compile(&assets).is_err());
}

#[test]
fn water_depth_reclamation_and_underwater_clearance_follow_the_pack() {
    let mut assets = custom();
    assets.push(json!({"kind":"template","id":"seaweed","version":1,
        "parts":[{"key":"leaf","at":[1,0,2],"brickId":"0x1730000056D48000"}]}));
    assets[1]["world"]["water"]["terrain"] = json!({"depthLimits":[8,10,12]});
    assets[1]["world"]["water"]["underwater"] = json!([
        {"template":"seaweed","depth":[6,8],"habitat":"ocean","patch":[-1024,1024],"chance":100}
    ]);
    let mut world = World::new_with_version(42, compile(&assets).unwrap(), 1).unwrap();
    let plot = world.plot([0, 0]).unwrap();
    assert_eq!(plot.surface.biome, "lagoon");
    assert_eq!(plot.surface.water, Some("ocean"));
    assert_eq!(plot.basin.unwrap().depth, 8);
    assert_eq!(plot.feature.as_deref(), Some("reef.seaweed"));
    assert_eq!(plot.parts[1].at, [1, -8, 2]);
    world.edit_terrain([0, 0], 10).unwrap();
    assert_eq!(world.sample([0, 0]).biome, "jungle");
    assets[1]["world"]["water"]["underwater"][0]["depth"] = json!([5, 8]);
    assert!(compile(&assets).unwrap_err().contains("two layers"));
}

#[test]
fn beach_width_height_and_material_can_change_without_moving_land() {
    let mut assets = custom();
    let mut sand = assets[0].clone();
    sand["id"] = json!("sand");
    sand["ground"] = json!("0x173000026C95B4E7");
    sand["world"]["priority"] = json!(-1);
    assets.push(sand);
    assets[0]["buildingChance"] = json!(0);
    let at = [42, -99];
    let load = |beach: &str, widths: [u16; 3], height: u8| {
        let mut source = assets.clone();
        let water = &mut source[1]["world"]["water"];
        water["beachBiome"] = json!(beach);
        water["terrain"] = json!({"beachWidths":widths, "beachHeight":height});
        World::new_with_version(42, compile(&source).unwrap(), 1).unwrap()
    };
    let normal = load("jungle", [72, 0, 18], 4);
    let recolored = load("sand", [72, 0, 18], 4);
    let first = normal.visible_plot(at).unwrap();
    let second = recolored.visible_plot(at).unwrap();
    assert!(first.beach && second.beach);
    assert_eq!(first.surface.biome, "jungle");
    assert_eq!(first.surface, second.surface);
    assert_ne!(first.tone, second.tone);
    for disabled in [load("sand", [0; 3], 4), load("sand", [72, 0, 18], 0)] {
        let plot = disabled.visible_plot(at).unwrap();
        assert_eq!(plot.surface, first.surface);
        assert!(!plot.beach);
    }
}

#[test]
fn invalid_world_settings_fail_before_publication() {
    for (index, path, value) in [
        (0, "/world/regionSize", json!(0)),
        (0, "/world/roughness", json!(401)),
        (0, "/world/transitionWidth", json!(61)),
        (2, "/generator/doorDesigns", json!([])),
        (2, "/generator/doorDesigns", json!([5])),
        (0, "/world/mapColor", json!([0, 0, 256])),
        (1, "/world/water/beachBiome", json!("missing")),
        (1, "/world/water/reclaimedLand", json!("lagoon")),
        (1, "/world/water/terrain/riverSpacing", json!(0)),
        (1, "/world/water/terrain/depthLimits", json!([55, 5, 5])),
        (1, "/world/water/terrain/typo", json!(false)),
    ] {
        let mut assets = custom();
        let (prefix, key) = path.rsplit_once('/').unwrap();
        assets[index].pointer_mut(prefix).unwrap()[key] = value;
        assert!(compile(&assets).is_err(), "{path}");
    }
    let mut assets = custom();
    let mut duplicate = assets[1].clone();
    duplicate["id"] = json!("bay");
    assets.push(duplicate);
    assert!(compile(&assets).unwrap_err().contains("Only one"));
    assert!(World::new(
        201,
        compile(&[assets[0].clone(), assets[2].clone()]).unwrap()
    )
    .is_err());
}

fn regional(size: u8, width: u8) -> World {
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../content");
    let source = Registry::load(path).unwrap();
    let edited = source.iter().cloned().map(|mut asset| {
        if let Asset::Biome {
            id,
            world,
            building_chance,
            buildings,
            ..
        } = &mut asset
        {
            *building_chance = 0;
            buildings.clear();
            if id == "forest" {
                world.region_size = size;
            }
            world.transition_width = width;
        }
        asset
    });
    let bytes = Registry::new(edited).unwrap().compile().unwrap();
    World::new(201, Pack::from_bytes(&bytes).unwrap()).unwrap()
}

#[test]
fn expanding_one_region_increases_its_footprint_and_disabling_transitions_keeps_ground_pure() {
    let small = regional(50, 0);
    let large = regional(150, 0);
    let mut gained = 0;
    for z in -24..24 {
        for x in -24..24 {
            let at = [x * 11, z * 11];
            let before = small.sample(at);
            let after = large.sample(at);
            // Regional hydrology is independent of biome size. A larger
            // forest can also contain new inland lake sites.
            for s in [before, after] {
                if s.lake_level.is_some() {
                    assert_eq!((s.biome, s.water), ("forest", Some("lake")));
                    assert_eq!(s.formation, Some(frustum_content::FormationKind::Lake));
                }
            }
            assert_eq!(
                before.water.filter(|_| before.lake_level.is_none()),
                after.water.filter(|_| after.lake_level.is_none())
            );
            if before.biome == "forest" {
                assert_eq!(after.biome, "forest");
            } else if after.biome == "forest" {
                gained += 1;
            }
        }
    }
    assert!(gained > 0);
    let blended = regional(100, 22);
    let sharp = regional(100, 0);
    assert!((-48..48).any(|x| {
        let a = blended.visible_plot([x, 0]).unwrap();
        let b = sharp.visible_plot([x, 0]).unwrap();
        assert_eq!(a.surface, b.surface);
        a.tone != b.tone
    }));
}

fn salt_flats() -> Vec<Value> {
    [
        include_str!("../../../tests/fixtures/world/salt-flats/biomes/salt-flats.json"),
        include_str!("../../../tests/fixtures/world/salt-flats/biomes/lagoon.json"),
        include_str!("../../../tests/fixtures/world/salt-flats/templates/ice-sheet.json"),
        include_str!("../../../tests/fixtures/world/salt-flats/templates/brine-crust.json"),
    ]
    .map(|s| serde_json::from_str(s).unwrap())
    .into()
}

#[test]
fn json_salt_flats_support_harmless_ice_and_non_emissive_damaging_brine() {
    use frustum_content::FormationKind::{Basin, Channel};
    use frustum_physics::{Input, Player};
    let assets = salt_flats();
    let w = World::new(73, compile(&assets).unwrap()).unwrap();
    let map = serde_json::to_value(w.map_colors()).unwrap();
    assert_eq!(map["surfaces"]["brine"]["particles"][0]["density"], 0.65);
    assert_eq!(map["surfaces"]["brine"]["mapColor"], json!([32, 124, 136]));
    for (name, shape, template) in [
        ("ice", Basin, "ice-sheet"),
        ("brine", Channel, "brine-crust"),
    ] {
        let p = (-24..24)
            .flat_map(|x| (-24..24).map(move |z| [x, z]))
            .find(|&p| w.sample(p).surface_id == Some(name))
            .unwrap();
        let tile = w.visible_plot(p).unwrap();
        assert_eq!(tile.surface.formation, Some(shape));
        assert_eq!(tile.feature.unwrap().id, template);
        let [x, z] = p.map(|a| f64::from(a * 8 + 4));
        let y = f64::from(tile.surface.elevation + 1) / 3.;
        assert_eq!(Player::spawn(&w, [x, y, z]).is_ok(), name == "ice");
        if name == "ice" {
            assert_eq!(w.spawn_player([x, z]).unwrap().state().position, [x, y, z]);
        }
    }
    let mut w = w;
    for x in [0, 1] {
        w.edit_terrain([x, 0], 24).unwrap();
    }
    w.place_structure([1, 0], "brine-crust").unwrap();
    let mut p = w.spawn_player([4., 4.]).unwrap();
    for _ in 0..45 {
        p.step(
            &w,
            Input {
                movement: [1., 0.],
                ..Default::default()
            },
        );
    }
    let start = p.state();
    assert_eq!(start.damage_per_second, 7);
    let mut mirror = Player::from_snapshot(start, p.controller_state());
    for _ in 0..60 {
        p.step(&w, Input::default());
        mirror.step(&w, Input::default());
        assert_eq!(mirror.state(), p.state());
    }
    assert_eq!(p.state().health, start.health - 7);
    assert_eq!(w.sample([1, 0]).formation, None);
    for p in [[i32::MIN, i32::MAX], [i32::MAX, i32::MIN]] {
        assert_eq!(w.sample(p), w.visible_plot(p).unwrap().surface);
    }
}

#[test]
fn generic_particle_rules_round_trip_and_reject_invalid_emitters() {
    let mut assets = custom();
    let snow = json!({"shape":"flake","color":"#FFFFFF","size":0.12,"density":0.4,
        "velocity":[0.2,-1.5,0],"wind":0.6,"lifetime":8,"opacity":0.8,"emissive":false});
    assets[0]["world"]["particles"] = json!([snow]);
    assets[1]["world"]["particles"] = json!([{"shape":"ring","color":"#cceeff",
        "source":"water","size":0.2,"lifetime":2.5,"offset":-2,"time":"night"}]);
    let world = World::new(73, compile(&assets).unwrap()).unwrap();
    let rules = serde_json::to_value(world.map_colors()).unwrap();
    let flake = &rules["particles"]["jungle"][0];
    assert_eq!(flake["velocity"][1], -1.5);
    assert_eq!(flake["size"], 0.12);
    assert_eq!(flake["count"], 6);
    assert_eq!(rules["particles"]["lagoon"][0]["time"], "night");
    for (field, invalid) in [
        ("shape", json!("blizzard")),
        ("source", json!("surface")),
        ("source", json!("water")),
        ("source", json!("brick")),
        ("source", json!("vegetation")),
        ("template", json!("missing")),
        ("brickId", json!("0x1730000159D3B4E7")),
        ("lifetime", json!(0)),
        ("velocity", json!([1, 2])),
        ("velocity", json!([0, 65, 0])),
        ("color", json!("#12345g")),
        ("opacity", json!(-0.1)),
        ("wind", json!(9)),
        ("time", json!("noon")),
        ("count", json!(17)),
        ("size", json!(0)),
        ("spread", json!(-1)),
        ("growth", json!(9)),
        ("density", json!(0.66666)),
        ("typo", json!(true)),
    ] {
        let mut bad = assets.clone();
        bad[0]["world"]["particles"][0][field] = invalid;
        assert!(compile(&bad).is_err(), "{field}");
    }
    let rule = &mut assets[0]["world"]["particles"][0];
    rule["source"] = json!("brick");
    rule["brickId"] = json!("0xFFFF");
    assert!(compile(&assets).is_err());
    assets[0]["world"]["particles"] = json!(vec![snow; 5]);
    assert!(compile(&assets).is_err());
}

#[test]
fn surface_validation_rejects_bad_links_dimensions_contacts_and_particles() {
    for (path, value) in [
        ("/world/formations/0/source", json!("crater")),
        ("/world/formations/0/surface", json!("missing")),
        ("/world/formations/0/width", json!(0)),
        ("/world/formations/1/spacing", json!(12)),
        ("/world/surfaces/ice/templates/0", json!("brine-crust")),
        ("/world/surfaces/brine/damagePerSecond", json!(6001)),
        ("/world/surfaces/brine/particles/0/density", json!(1.1)),
        ("/world/surfaces/brine/particles/0/shape", json!("unknown")),
    ] {
        let mut assets = salt_flats();
        *assets[0].pointer_mut(path).unwrap() = value;
        assert!(compile(&assets).is_err(), "{path}");
    }
    let mut assets = salt_flats();
    assets[0]["world"]["surfaces"]["ice"]["damagePerSecond"] = json!(1);
    assert!(compile(&assets).unwrap_err().contains("allowSpawn"));
    let mut assets = salt_flats();
    assets[0]["world"]["formations"][1] = json!({"type":"basin","source":"channel","radius":2});
    assert!(compile(&assets).unwrap_err().contains("cyclic"));
    for i in [0, 1] {
        let mut assets = salt_flats();
        assets[0]["world"]["formations"][i]["depth"] = json!(2);
        assert!(compile(&assets).unwrap_err().contains("depth"));
    }
}

#[test]
fn formation_scale_changes_the_footprint_and_keeps_vertical_dimensions() {
    let mut assets = custom();
    assets[0]["buildingChance"] = json!(0);
    assets[0]["world"]["formations"] = json!([
        {"type":"mesa","spacing":48,"radius":12,"height":10}
    ]);
    // Sample one entire cell of the grid at each scale, including the
    // jittered centre even if the mesa straddles the cell boundary.
    let mut sizes = vec![];
    for (scale, side) in [(0.5, 24), (1., 48), (2., 96)] {
        let scales = serde_json::from_value(json!({"formationScale":scale})).unwrap();
        let world = World::with_scales(73, compile(&assets).unwrap(), 2, scales).unwrap();
        let mut area = 0;
        let mut peak = 0;
        for x in 0..side {
            for z in 0..side {
                let s = world.sample([x, z]);
                area += i32::from(s.formation.is_some());
                peak = peak.max(s.elevation);
            }
        }
        assert_eq!(peak, 36);
        sizes.push(area);
    }
    assert!(sizes[0] > 0 && sizes[1] > 3 * sizes[0] && sizes[2] > 3 * sizes[1]);
}

#[test]
fn crater_depth_moves_only_the_floor_and_inner_wall() {
    use frustum_content::FormationKind::Crater;
    let mut assets = salt_flats();
    let make = |depth: Option<u16>, covered: bool| {
        let mut crater = json!({"type":"crater","spacing":48,"radius":16,"rimHeight":10});
        if let Some(depth) = depth {
            crater["depth"] = json!(depth);
        }
        if covered {
            crater["surface"] = json!("ice");
        }
        crater
    };
    let mut build = |depth, covered| {
        assets[0]["world"]["formations"] = json!([make(depth, covered)]);
        World::new(98, compile(&assets)?)
    };

    // Plateau 26 + rim 10. A bare floor can go down to bedrock.
    let default = build(None, false).unwrap();
    let deep = build(Some(32784), false).unwrap();
    let ice = build(Some(32783), true).unwrap();
    let mut floors = 0;
    let mut crest = 0;
    for plot in (-24..24).flat_map(|x| (-24..24).map(move |z| [x, z])) {
        let a = default.sample(plot);
        let b = deep.sample(plot);
        let c = ice.sample(plot);
        assert_eq!((b.formation, c.formation), (a.formation, a.formation));
        if a.formation == Some(Crater) {
            assert_eq!((a.elevation, a.surface_id), (31, None));
            assert_eq!(
                (b.elevation, b.surface_id),
                (frustum_world::MIN_ELEVATION, None)
            );
            assert_eq!(
                (c.elevation, c.surface_id),
                (frustum_world::MIN_ELEVATION, Some("ice"))
            );
            floors += 1;
        }
        crest = crest.max(b.elevation);
        if a.elevation == 36 || a.elevation <= 30 {
            assert_eq!(a.elevation, b.elevation);
            assert_eq!(a.elevation, c.elevation);
        }
    }
    assert!(floors > 0);
    assert_eq!(crest, 36);
    for (depth, covered) in [(0, false), (32785, false), (32784, true)] {
        assert!(build(Some(depth), covered).err().unwrap().contains("depth"));
    }
    // A tile at the end of a bare channel also needs a supporting layer.
    assets[0]["world"]["formations"] = json!([
        make(Some(32784), false),
        {"type":"channel","source":"crater","width":2},
        {"type":"basin","source":"channel","radius":2,"surface":"ice"}
    ]);
    assert!(compile(&assets).unwrap_err().contains("depth"));
    assets[0]["world"]["formations"][0]["depth"] = json!(32783);
    compile(&assets).unwrap();
}

#[test]
fn profiles_sculpt_an_arbitrary_flat_biome_and_accept_surface_decks() {
    use std::collections::BTreeSet;

    for (profile, expected) in [
        (
            json!({"type":"canyon","length":20,"width":9,"depth":14}),
            12,
        ),
        (
            json!({"type":"cliff","length":20,"width":7,"height":16}),
            42,
        ),
        (json!({"type":"mesa","radius":8,"height":13}), 39),
        (json!({"type":"dune","length":20,"width":10,"height":7}), 33),
        (
            json!({"type":"ridge","length":24,"width":8,"height":17}),
            43,
        ),
        (
            json!({"type":"ravine","length":20,"width":5,"depth":13}),
            13,
        ),
        (
            json!({"type":"terrace","radius":9,"height":12,"steps":4}),
            38,
        ),
    ] {
        let mut assets = custom();
        assets[0]["buildingChance"] = json!(0);
        let mut f = profile.clone();
        f["spacing"] = json!(36);
        f["id"] = json!("local");
        f["surface"] = json!("snow");
        assets[0]["world"]["formations"] = json!([f]);
        assets[0]["world"]["surfaces"] = json!({
            "snow":{"mapColor":[251,251,251],"templates":["ice-sheet"],"allowSpawn":true}
        });
        assets.push(
            serde_json::from_str(include_str!(
                "../../../tests/fixtures/world/salt-flats/templates/ice-sheet.json"
            ))
            .unwrap(),
        );
        let w = World::new(73, compile(&assets).unwrap()).unwrap();
        let mut heights = BTreeSet::new();
        let mut found = None;
        for x in -36..36 {
            for z in -36..36 {
                let p = [x, z];
                let s = w.sample(p);
                if let Some(kind) = s.formation {
                    assert_eq!(profile["type"], kind.name());
                    assert_eq!(s.formation_id, Some("local"));
                    assert_eq!(s.surface_id, Some("snow"));
                    heights.insert(s.elevation);
                    found = Some(p);
                } else {
                    assert_eq!(
                        (s.elevation, s.surface_id, s.formation_id),
                        (26, None, None)
                    );
                }
            }
        }
        assert!(heights.contains(&expected), "{profile}: {heights:?}");
        if profile["type"] == "terrace" {
            assert_eq!(heights, BTreeSet::from([29, 32, 35, 38]));
        }
        let p = found.unwrap();
        assert_eq!(w.visible_plot(p).unwrap().feature.unwrap().id, "ice-sheet");
        let mut edited = w.clone();
        edited.edit_terrain(p, 31).unwrap();
        assert_eq!(edited.sample(p).formation_id, None);
        edited.regenerate_chunk(frustum_world::chunk_of(p)).unwrap();
        assert_eq!(edited.sample(p), w.sample(p));
        for corner in [[i32::MIN, i32::MAX], [i32::MAX, i32::MIN]] {
            assert!((1..=frustum_world::MAX_ELEVATION).contains(&w.sample(corner).elevation));
        }
    }
}

#[test]
fn names_resolve_separate_drainage_systems_even_with_forward_references() {
    let mut assets = custom();
    assets[0]["buildingChance"] = json!(0);
    assets[0]["world"]["formations"] = json!([
        {"type":"channel","id":"brook","source":"lake","length":9,"width":1},
        {"type":"basin","id":"pool","source":"outflow","radius":3},
        {"type":"crater","id":"summit","radius":8,"rimHeight":22,"spacing":44},
        {"type":"basin","id":"lake","radius":3,"spacing":44},
        {"type":"channel","id":"outflow","source":"summit","length":13,"width":3},
        {"type":"basin","id":"pond","source":"brook","radius":2}
    ]);
    let pack = compile(&assets).unwrap();
    let groups = pack.formation_groups("jungle");
    assert_eq!(groups.len(), 2);
    assert_eq!(
        (groups[0].root, groups[0].channel, groups[0].outlet),
        (2, Some(4), Some(1))
    );
    assert_eq!(
        (groups[1].root, groups[1].channel, groups[1].outlet),
        (3, Some(0), Some(5))
    );
    for (scale, side) in [(0.5, 28), (1., 44), (2., 88)] {
        let scales = serde_json::from_value(json!({"formationScale":scale})).unwrap();
        let w = World::with_scales(9, compile(&assets).unwrap(), 2, scales).unwrap();
        let mut names = std::collections::BTreeSet::new();
        for x in -side..side {
            for z in -side..side {
                names.extend(w.sample([x, z]).formation_id);
            }
        }
        assert_eq!(names.len(), 6, "{scale}×: {names:?}");
    }
}

#[test]
fn reject_ambiguous_names_links_unsupported_fields_and_oversized_profiles() {
    let hill = json!({"type":"mesa","radius":5,"height":8,"spacing":24});
    let mut assets = custom();
    for list in [
        json!([hill,hill]),
        json!([hill,{"id":"mesa","type":"ridge","width":5,"length":10,"height":6,"spacing":30}]),
        json!([{"id":"Bad Name","type":"dune","spacing":24,"length":8,"width":2,"height":4}]),
        json!([{"type":"ravine","spacing":20,"length":35,"width":3,"depth":12}]),
        json!([{"type":"canyon","spacing":34,"length":12,"width":4,"height":7}]),
        json!([{"type":"terrace","radius":6,"steps":7,"height":6,"spacing":24}]),
        json!([{"type":"cliff","length":9,"width":3,"steps":3,"height":10,"spacing":24}]),
        json!([{"type":"arch","spacing":18,"template":"missing"}]),
        json!([{"type":"channel","source":"missing","width":3}]),
        json!([hill,{"type":"channel","source":"mesa","width":3}]),
        json!([{"type":"basin","radius":4,"spacing":40},
               {"type":"channel","source":"basin","width":3},
               {"type":"channel","id":"other","source":"basin","width":1}]),
        json!((0..33).map(|i|json!({"id":format!("hill-{i}"),"type":"mesa","radius":5,"height":8,"spacing":24})).collect::<Vec<_>>())
    ] {
        assets[0]["world"]["formations"] = list;
        assert!(compile(&assets).is_err(),"{}",assets[0]["world"]["formations"]);
    }
}

#[test]
fn an_arch_is_one_walkable_site_even_if_the_biome_has_no_vegetation() {
    let mut assets = custom();
    assets[0]["buildingChance"] = json!(0);
    assets[0]["world"]["formations"] = json!([
        {"type":"arch","id":"gateway","template":"sandstone-arch","spacing":14},
        {"type":"arch","id":"crossing","template":"sandstone-arch","spacing":15}
    ]);
    assets.push(
        serde_json::from_str(include_str!(
            "../../../content/templates/sandstone-arch.json"
        ))
        .unwrap(),
    );
    let mut world = World::new(73, compile(&assets).unwrap()).unwrap();
    let scales = serde_json::from_str(r#"{"formationScale":0.5}"#).unwrap();
    let dense = World::with_scales(73, compile(&assets).unwrap(), 2, scales).unwrap();
    let anchors = |w: &World| {
        (-24..24)
            .flat_map(|x| (-24..24).map(move |z| [x, z]))
            .filter(|&p| {
                w.scenery_at(p).is_some_and(|site| {
                    assert_eq!(site.footprint.size, [4, 2]);
                    site.plot == p
                })
            })
            .count()
    };
    assert!(anchors(&dense) > anchors(&world));
    let mut names = std::collections::BTreeSet::new();
    let mut crossing = None;
    for x in -32..32 {
        for z in -32..32 {
            let p = [x, z];
            let Some(site) = world.scenery_at(p) else {
                continue;
            };
            let name = site.formation_id.unwrap();
            names.insert(name);
            assert_eq!(site.footprint.size, [4, 2]);
            for q in site.plots() {
                let other = world.scenery_at(q).unwrap();
                assert_eq!(
                    (other.plot, other.formation_id),
                    (site.plot, site.formation_id)
                );
                let s = world.sample(q);
                assert_eq!(s.formation, Some(frustum_content::FormationKind::Arch));
                assert_eq!(s.formation_id, Some(name));
                assert_eq!(s.elevation, 26);
                if frustum_world::chunk_of(site.plot) != frustum_world::chunk_of(q) {
                    crossing = Some((site.plot, q));
                }
            }
        }
    }
    assert_eq!(
        names,
        std::collections::BTreeSet::from(["gateway", "crossing"])
    );
    let (anchor, opposite) = crossing.unwrap();
    let [x, z] = anchor.map(|a| f64::from(a * 8));
    let mut player = world.spawn_player([x + 16., z + 14.]).unwrap();
    for _ in 0..98 {
        player.step(
            &world,
            frustum_world::Input {
                movement: [0., -1.],
                sprint: true,
                ..Default::default()
            },
        );
    }
    assert!(player.state().position[2] < z);
    assert_eq!(player.state().respawns, 0);
    world.edit_terrain(opposite, 30).unwrap();
    assert_eq!(world.sample(anchor).formation_id, None);
    assert_eq!(world.sample(opposite).formation, None);
    world
        .regenerate_chunk(frustum_world::chunk_of(opposite))
        .unwrap();
    assert_eq!(world.scenery_at(opposite).unwrap().plot, anchor);
}

#[test]
fn json_plateaus_reach_both_absolute_boundaries_without_filling_the_column() {
    use frustum_world::{elevation, BEDROCK, SECTION_HEIGHT, SKY_LIMIT};
    let mut assets = custom();
    for (offset, y) in [(i16::MIN, BEDROCK), (i16::MAX, SKY_LIMIT)] {
        assets[0]["world"]["elevationOffset"] = json!(offset);
        let world = World::new(201, compile(&assets).unwrap()).unwrap();
        let chunk = world.chunk([0, 0]).unwrap();
        for p in chunk.plots {
            assert_eq!(p.surface.elevation, elevation(y));
            assert_eq!(p.column.unwrap().top, y);
            if y == SKY_LIMIT {
                assert!(p.feature.is_none());
            }
        }
        let faces = world.terrain_faces([0, 0]).unwrap().unwrap();
        assert_eq!(faces.len(), 1);
        assert_eq!(faces[0].min[1], y);
        let section = world.terrain_section([0, 0], y / SECTION_HEIGHT).unwrap();
        assert_eq!(section.faces.len(), 64);
        assert!(!world.meshed_brick_page([0, 0]).unwrap().is_empty());
    }
}

#[test]
fn full_range_landforms_use_wide_dimensions_and_stay_inside_the_world() {
    use frustum_world::{MAX_ELEVATION, MIN_ELEVATION};
    let mut assets = custom();
    assets[0]["buildingChance"] = json!(0);
    for (form, expected) in [
        (
            json!({"type":"dry-basin","spacing":36,"radius":8,"depth":32748}),
            MIN_ELEVATION,
        ),
        (
            json!({"type":"canyon","spacing":48,"length":20,"width":9,"depth":32774}),
            MIN_ELEVATION,
        ),
        (
            json!({"type":"mesa","spacing":36,"radius":8,"height":32761}),
            MAX_ELEVATION,
        ),
    ] {
        assets[0]["world"]["formations"] = json!([form]);
        let world = World::new(201, compile(&assets).unwrap()).unwrap();
        let plot = (-48..48)
            .flat_map(|x| (-48..48).map(move |z| [x, z]))
            .find(|&p| world.sample(p).elevation == expected)
            .unwrap();
        assert_eq!(world.sample(plot).water, None);
        assert!(world.terrain_faces(plot).unwrap().is_some());
    }
    assets[0]["world"]["formations"] =
        json!([{"type":"dry-basin","spacing":36,"radius":8,"depth":32749}]);
    assert!(compile(&assets).is_err());
    assets[0]["world"]["formations"] =
        json!([{"type":"cave","spacing":240,"length":10,"width":1,"depth":400,"height":32}]);
    let world = World::new(201, compile(&assets).unwrap()).unwrap();
    let void = (-240..240)
        .flat_map(|x| (-240..240).map(move |z| [x, z]))
        .find_map(|p| {
            world.sample(p).cave_entrance.and_then(|_| {
                world
                    .terrain_at(p.map(|n| i64::from(n) * 8))
                    .unwrap()
                    .cavities
                    .first()
                    .copied()
            })
        })
        .unwrap();
    assert_eq!(frustum_world::elevation(void.bottom), 26 - 400);
    assert_eq!(void.top - void.bottom, 32);
}

fn lake_assets(flooded: u8, pool: u16) -> Vec<Value> {
    let mut assets = custom();
    assets[0]["world"]["formations"] = json!([{
        "type":"lake", "spacing":52, "radius":5, "minElevation":-72, "maxElevation":-30,
        "maxDepth":18, "cave":{"height":24,"minRockThickness":6,"floodedPercent":flooded,
        "undergroundLakeDepth":pool}
    }]);
    assets
}

#[test]
fn lake_validation_protects_the_seal_and_vertical_limits() {
    for (field, value) in [
        ("minElevation", json!(-32748)),
        ("maxElevation", json!(-73)),
        ("maxElevation", json!(32787)),
        ("maxDepth", json!(0)),
        ("spacing", json!(16)),
        ("radius", json!(2)),
    ] {
        let mut a = lake_assets(50, 15);
        a[0]["world"]["formations"][0][field] = value;
        assert!(compile(&a).is_err(), "{field}");
    }
    for (field, value) in [
        ("minRockThickness", 0),
        ("height", 21),
        ("floodedPercent", 101),
        ("undergroundLakeDepth", 65535),
    ] {
        let mut a = lake_assets(50, 15);
        a[0]["world"]["formations"][0]["cave"][field] = json!(value);
        assert!(compile(&a).is_err(), "{field}");
    }
    let mut a = lake_assets(50, 15);
    let form = &mut a[0]["world"]["formations"][0];
    form.as_object_mut().unwrap().remove("cave");
    form["minElevation"] = json!(45);
    form["maxElevation"] = json!(45);
    let world = World::new(201, compile(&a).unwrap()).unwrap();
    let s = (-32..=32)
        .flat_map(|x| (-32..=32).map(move |z| [x, z]))
        .map(|p| world.sample(p))
        .find(|s| s.lake_level.is_some())
        .unwrap();
    assert_eq!(s.lake_level, Some(45));
    assert_eq!(s.cave_entrance, None);
}

#[test]
fn walk_and_dive_beneath_seeded_lakes() {
    use frustum_world::{absolute_y, Input, Player, Span};
    let studs = |p: [i32; 2]| p.map(|x| i64::from(x) * 8 + 4);
    for (flooded, pool) in [(0, 0), (0, 15), (100, 0)] {
        let assets = lake_assets(flooded, pool);
        let world = World::new(201, compile(&assets).unwrap()).unwrap();
        let center = (-32..=32)
            .flat_map(|z| (-32..=32).map(move |x| [x, z]))
            .find(|&p| {
                let s = world.sample(p);
                s.lake_level == Some(s.elevation + 18)
            })
            .unwrap();
        let s = world.sample(center);
        let level = s.lake_level.unwrap();
        assert!((-72..=-30).contains(&level));
        let floor = level - 48;
        let y = |v| absolute_y(v).unwrap();
        let entry = s.cave_entrance.unwrap();
        let dir: [i32; 2] = std::array::from_fn(|i| (center[i] - entry[i]).signum());
        let at = |n: i32| std::array::from_fn(|i| center[i] + dir[i] * n);
        let column = |n| world.terrain_at(studs(at(n))).unwrap();
        for n in -7..=7 {
            let c = column(n);
            c.validate().unwrap();
            assert_eq!(
                world.sample(at(n)).lake_level,
                (n.abs() < 5).then_some(level)
            );
            if let Some(gap) = c.cavities.first() {
                assert!(c.top - gap.top >= 6);
            }
        }
        let c = column(0);
        assert_eq!(c.top - c.cavities[0].top, 6);
        assert_eq!(c.water.last().unwrap().top, y(level));
        assert_eq!(
            c.cavities[0],
            Span {
                bottom: y(floor),
                top: y(floor + 24)
            }
        );
        assert_eq!(c.water_at(y(floor)).is_some(), flooded == 100);
        assert!(world.visible_plot(center).unwrap().basin.is_none());
        let restored = World::restore(world.changes().clone(), compile(&assets).unwrap()).unwrap();
        assert_eq!(restored.terrain_at(studs(center)).unwrap(), c);
        let axis = usize::from(dir[0] == 0);
        let sign = f64::from(dir[axis]);
        let start = if flooded == 100 { -5 } else { -18 };
        let mut player = world
            .spawn_player(studs(at(start)).map(|n| n as f64))
            .unwrap();
        let travel = |p: &mut Player, n, forward: f64, dive| {
            let target = studs(at(n))[axis] as f64;
            for _ in 0..1800 {
                p.step(
                    &world,
                    Input {
                        movement: dir.map(|v| f64::from(v) * forward),
                        sprint: dive,
                        ..Default::default()
                    },
                );
                if (p.state().position[2 * axis] - target) * sign * forward >= 0. {
                    break;
                }
            }
            assert!(
                (p.state().position[2 * axis] - target).abs() < 0.3,
                "{flooded} {n} {:?}",
                p.state()
            );
        };
        if flooded == 100 {
            assert_eq!(entry, at(-2));
            assert_eq!(
                column(-2).water,
                vec![Span {
                    bottom: y(floor),
                    top: y(level)
                }]
            );
            travel(&mut player, -2, 1., false);
            for _ in 0..300 {
                player.step(
                    &world,
                    Input {
                        sprint: true,
                        ..Default::default()
                    },
                );
            }
        } else {
            assert_eq!(entry, at(start));
        }
        travel(&mut player, 0, 1., flooded == 100);
        assert!((player.state().position[1] - f64::from(floor) / 3.).abs() < 0.001);
        assert_eq!(
            world.water_at(player.state().position).is_some(),
            flooded == 100
        );
        if flooded == 100 {
            travel(&mut player, -2, -1., true);
            for _ in 0..300 {
                player.step(&world, Input::default());
            }
            assert!(player.state().position[1] > f64::from(level - 15) / 3.);
        } else if pool > 0 {
            assert_eq!(
                column(1).water[0],
                Span {
                    bottom: y(floor - 15),
                    top: y(floor)
                }
            );
            travel(&mut player, 2, 1., false);
            assert_eq!(
                world.water_at(player.state().position).unwrap().top,
                y(floor)
            );
        }
        travel(&mut player, start, -1., false);
        assert!(world.water_at(player.state().position).is_none());
    }
}

#[test]
fn smoothing_is_opt_in_and_respects_the_physical_plate_grid() {
    use frustum_brick::id::BrickId;
    use frustum_world::{absolute_y, chunk_of};

    let make = |roughness, settings: Value| {
        let mut assets = custom();
        assets[0]["buildingChance"] = json!(0);
        assets[0]["world"]["roughness"] = json!(roughness);
        assets[0]["world"]["terrainSmoothing"] = settings;
        World::new(201, compile(&assets)?)
    };
    for bad in [
        json!({"maxStepHeight":0}),
        json!({"minPlateSize":3}),
        json!({"mergeFlatPlate":false}),
    ] {
        assert!(make(300, bad).is_err());
    }
    let flat = make(0, json!({"enabled":true})).unwrap();
    let disabled = make(300, json!({})).unwrap();
    let merged = make(300, json!({"enabled":true})).unwrap();
    let grid = make(300, json!({"enabled":true,"mergeFlatPlates":false})).unwrap();
    let wide = make(
        300,
        json!({"enabled":true,"minPlateSize":4,"maxStepHeight":1,"mergeFlatPlates":false}),
    )
    .unwrap();
    let p = (-32..0)
        .flat_map(|x| (-8..8).map(move |z| [x, z]))
        .find(|&p| {
            let v = merged.visible_plot(p).unwrap();
            v.shore.is_some_and(|s| s.kind == "terrain")
                && v.plates.len() < 16
                && wide.visible_plot(p).unwrap().shore.is_some()
        })
        .unwrap();
    for world in [&flat, &disabled] {
        let v = world.visible_plot(p).unwrap();
        assert!(v.shore.is_none());
        assert_eq!(v.plates.len(), 1);
    }
    let v = merged.visible_plot(p).unwrap();
    assert_eq!(
        v.shore.unwrap().heights,
        grid.visible_plot(p).unwrap().shore.unwrap().heights
    );
    assert!(v.plates.len() > 1);
    for (world, size, limit) in [(&grid, 2, 3), (&wide, 4, 1)] {
        let v = world.visible_plot(p).unwrap();
        let h = v.shore.unwrap().heights;
        let layers = world.shore_layers(chunk_of(p)).unwrap();
        let count = (8 / size as usize).pow(2);
        assert_eq!(v.plates.len(), count);
        assert_eq!(layers.owned(p).iter().filter(|b| b.exposed).count(), count);
        for b in layers.owned(p) {
            let design = BrickId::try_from(b.brick_id).unwrap().decode();
            assert_eq!([design.studs_x, design.studs_z], [size; 2]);
        }
        for i in 0..16 {
            if i % 4 != 0 {
                assert!((h[i] - h[i - 1]).abs() <= limit);
            }
            if i >= 4 {
                assert!((h[i] - h[i - 4]).abs() <= limit);
            }
            let at = [
                i64::from(p[0]) * 8 + 2 * (i % 4) as i64,
                i64::from(p[1]) * 8 + 2 * (i / 4) as i64,
            ];
            let column = world.terrain_at(at).unwrap();
            assert_eq!(column.top, absolute_y(h[i]).unwrap());
            assert!(column.water.is_empty());
        }
    }
}

#[test]
fn a_player_can_walk_up_a_smoothed_chunk_boundary() {
    use frustum_world::Input;
    let mut assets = custom();
    assets[0]["buildingChance"] = json!(0);
    assets[0]["world"]["roughness"] = json!(300);
    assets[0]["world"]["terrainSmoothing"] = json!({"enabled":true});
    let world = World::new(201, compile(&assets).unwrap()).unwrap();
    // Flat plots here would exceed the six-Quad auto-step.
    let [x, z] = [32, -42];
    let left = world.visible_plot([x - 1, z]).unwrap();
    let right = world.visible_plot([x, z]).unwrap();
    assert!(right.surface.elevation - left.surface.elevation > 6);
    let a = left.shore.unwrap().heights;
    let b = right.shore.unwrap().heights;
    assert!((0..4).all(|i| (b[i * 4] - a[i * 4 + 3]).abs() <= 3));
    let seam = f64::from(x * 8);
    let mut player = world
        .spawn_player([seam - 4., f64::from(z * 8 + 4)])
        .unwrap();
    let start = player.state().position;
    for _ in 0..180 {
        player.step(
            &world,
            Input {
                movement: [1., 0.],
                ..Default::default()
            },
        );
        if player.state().position[0] >= seam + 4. {
            break;
        }
    }
    let end = player.state().position;
    assert!(
        start[0] < seam && end[0] >= seam + 4. && end[1] > start[1],
        "{start:?} -> {end:?}"
    );
}
