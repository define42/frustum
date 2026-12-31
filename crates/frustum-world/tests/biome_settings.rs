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
              "temperature":[-50,50],"moisture":[0,100],"density":0,"houseChance":100,
              "world":{"mapColor":[12,45,67],"roughness":0,"elevationOffset":6,
                       "houseStyles":["coastal"],"doorDesigns":[3]}}),
        json!({"kind":"biome","id":"lagoon","version":1,"ground":"0x17300000C8F3B4E7",
              "temperature":[-50,50],"moisture":[0,100],"density":0,
              "world":{"water":{"beachBiome":"jungle","reclaimedLand":"jungle",
                      "terrain":{"oceans":false,"lakes":false,"riverWidth":0}}}}),
    ]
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
    assert!(world.minas_tirith_approach().is_none());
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
    assets[0]["houseChance"] = json!(0);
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
        (0, "/world/roughness", json!(301)),
        (0, "/world/transitionWidth", json!(61)),
        (0, "/world/houseStyles", json!([])),
        (0, "/world/doorDesigns", json!([5])),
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
    assert!(World::new(201, compile(&assets[..1]).unwrap()).is_err());
}

fn regional(size: u8, width: u8) -> World {
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples/world/content");
    let source = Registry::load(path).unwrap();
    let edited = source.iter().cloned().map(|mut asset| {
        if let Asset::Biome {
            id,
            world,
            house_chance,
            ..
        } = &mut asset
        {
            *house_chance = 0;
            world.landmark = false;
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
            assert_eq!(before.water, after.water);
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
