#![cfg(not(target_arch = "wasm32"))]

use frustum_content::{valid_id, Asset, Pack, Reference, Registry, Store};
use serde_json::json;
use std::{fs, path::Path};

fn game_library() -> Registry {
    Registry::load(Path::new(env!("CARGO_MANIFEST_DIR")).join("../../content")).unwrap()
}

fn template_fixtures() -> Registry {
    Registry::load(Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tests/fixtures/content"))
        .unwrap()
}

fn scenery_biome(template: &str) -> Asset {
    serde_json::from_value(json!({
        "kind":"biome", "id":"test-site", "version":1, "ground":"0x173000039BDFB4E7",
        "temperature":[-50,50], "moisture":[0,100], "density":0,
        "sceneryChance":100, "scenery":[{"template":template,"weight":1}]
    }))
    .unwrap()
}

fn clay(version: u32) -> Asset {
    Asset::Template {
        generator: None,
        placement: Default::default(),
        blueprint: None,
        id: "clay".into(),
        version,
        parts: vec![Reference::brick("base", "0x17300003678CB001", [0; 3], 0)],
    }
}

#[test]
fn template_parts_require_one_source_and_preserve_every_bit() {
    // These two codes would become the same number in a JavaScript double.
    let a = "0x17300003678CB000";
    let b = "0x17300003678CB001";
    let asset: Asset = serde_json::from_value(json!({
        "kind":"template", "id":"pair", "version":1, "parts":[
            {"key":"first","brickId":a,"at":[0,0,0]},
            {"key":"second","brickId":b,"at":[0,4,0]}
        ]
    }))
    .unwrap();
    let json = serde_json::to_value(&asset).unwrap();
    assert_eq!(json["parts"][0]["brickId"], a);
    assert_eq!(json["parts"][1]["brickId"], b);
    let reg = Registry::new([asset]).unwrap();
    let pack = Pack::from_bytes(&reg.compile().unwrap()).unwrap();
    assert_eq!(pack.index().len(), 1);
    let parts = pack.resolve("pair").unwrap();
    assert_eq!(parts[0].brick_id, 0x1730_0003_678C_B000);
    assert_eq!(parts[1].brick_id, 0x1730_0003_678C_B001);
    for source in [
        json!({}),
        json!({"brickId":a,"asset":"pair"}),
        json!({"brickId":a,"color":"red"}),
        json!({"brickId":0x1730_0003_678C_B001_u64}),
        json!({"asset":null}),
    ] {
        let mut part = source;
        part["key"] = json!("base");
        part["at"] = json!([0, 0, 0]);
        let bad = json!({"kind":"template","id":"bad","version":1,"parts":[part]});
        assert!(
            serde_json::from_value::<Asset>(bad.clone()).is_err(),
            "{bad}"
        );
    }
    let old = json!({"kind":"brick","id":"clay","version":1,"brickId":b});
    assert!(serde_json::from_value::<Asset>(old).is_err());
}

#[test]
fn ground_uses_a_hex_string_in_json_and_a_full_id_in_the_pack() {
    let registry = game_library();
    let mut biome = serde_json::to_value(registry.get("desert").unwrap()).unwrap();
    let pack = Pack::from_bytes(&registry.compile().unwrap()).unwrap();
    let ground = pack.sample_plot("desert", 1, [0; 2]).unwrap().ground;
    assert_eq!(biome["ground"], format!("0x{ground:016X}"));
    biome["ground"] = json!(ground);
    assert!(serde_json::from_value::<Asset>(biome).is_err());
}

#[test]
fn road_rules_are_opt_in_land_only_and_survive_compilation() {
    use frustum_content::{BiomeRoads, RoadStyle};
    let registry = game_library();
    let pack = Pack::from_bytes(&registry.compile().unwrap()).unwrap();
    assert_eq!(pack.biome("ocean").unwrap().roads, None);
    assert_eq!(
        pack.biome("grassland").unwrap().roads,
        Some(BiomeRoads {
            style: RoadStyle::Asphalt,
            routing_cost: 1,
            connect_buildings: true,
        })
    );
    let mut grass = serde_json::to_value(registry.get("grassland").unwrap()).unwrap();
    let rules = grass.as_object_mut().unwrap().remove("roads").unwrap();
    assert!(grass["world"].get("roads").is_none());
    let mut nested = grass.clone();
    nested["world"]["roads"] = rules.clone();
    assert!(serde_json::from_value::<Asset>(nested).is_err());
    let compile = |biome: serde_json::Value| {
        let replacement: Asset = serde_json::from_value(biome).unwrap();
        Registry::new(registry.iter().map(|asset| {
            if asset.id() == replacement.id() {
                replacement.clone()
            } else {
                asset.clone()
            }
        }))?
        .compile()
    };
    let disabled = Pack::from_bytes(&compile(grass.clone()).unwrap()).unwrap();
    assert_eq!(disabled.biome("grassland").unwrap().roads, None);
    assert_ne!(disabled.checksum(), pack.checksum());
    let mut ocean = serde_json::to_value(registry.get("ocean").unwrap()).unwrap();
    ocean["roads"] = rules.clone();
    assert!(compile(ocean).unwrap_err().contains("land biome"));
    grass["roads"] = rules;
    for bad in [0, 101] {
        grass["roads"]["routingCost"] = json!(bad);
        assert!(compile(grass.clone()).unwrap_err().contains("routingCost"));
    }
    grass["roads"]["style"] = json!("dirt");
    assert!(serde_json::from_value::<Asset>(grass).is_err());
}

#[test]
fn building_rules_are_opt_in_and_checked_when_compiling_biomes() {
    let registry = game_library();
    let compile = |chance| {
        let edited = registry.iter().cloned().map(|mut asset| {
            if let Asset::Biome {
                id,
                building_chance,
                ..
            } = &mut asset
            {
                if id == "forest" {
                    *building_chance = chance;
                }
            }
            asset
        });
        Registry::new(edited)?.compile()
    };
    let plain = compile(0).unwrap();
    assert!(plain.starts_with(b"FRCP\x0F"));
    assert_eq!(
        Pack::from_bytes(&plain).unwrap().building_chance("forest"),
        0
    );
    let bytes = compile(48).unwrap();
    assert!(bytes.starts_with(b"FRCP\x0F"));
    let updated = Pack::from_bytes(&bytes).unwrap();
    assert_eq!(updated.building_chance("forest"), 48);
    assert_eq!(updated.building_chance("desert"), 0);
    assert!(compile(101).unwrap_err().contains("buildingChance"));
}

#[test]
fn runtime_reproduces_the_full_draft_and_detects_corruption() {
    let registry = game_library();
    let mut reversed: Vec<_> = registry.iter().cloned().collect();
    reversed.reverse();
    let mut bytes = registry.compile().unwrap();
    assert_eq!(Registry::new(reversed).unwrap().compile().unwrap(), bytes);
    let pack = Pack::from_bytes(&bytes).unwrap();
    assert_eq!(pack.index().len(), registry.iter().len());
    for asset in registry.iter() {
        let metadata = pack.index()[asset.id()];
        assert_eq!(
            (metadata.kind, metadata.version),
            (asset.kind(), asset.version())
        );
        if asset.kind() != "biome" {
            assert_eq!(
                registry.resolve(asset.id()).unwrap(),
                pack.resolve(asset.id()).unwrap()
            );
        }
    }
    for id in [None, Some("forest"), Some("desert"), Some("alpine")] {
        assert_eq!(
            pack.preview(id, 42, [-6, -6], [12, 12]).unwrap(),
            registry.preview(id, 42, [-6, -6], [12, 12]).unwrap()
        );
    }
    assert!(Pack::from_bytes(&bytes[..4]).is_err());
    assert!(Pack::from_bytes(&bytes[..bytes.len() - 1]).is_err());
    bytes[4] += 1;
    assert!(Pack::from_bytes(&bytes).is_err());
    bytes[4] -= 1;
    *bytes.last_mut().unwrap() ^= 1;
    assert!(Pack::from_bytes(&bytes).is_err());
}

#[test]
fn identity_and_layout_checks_precede_writes() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    let mut store = Store::open(root).unwrap();
    assert!(store.publish().is_err());
    for id in [
        "",
        "UP",
        "1abc",
        "../escape",
        "con",
        "lpt9",
        "com1",
        &"a".repeat(65),
    ] {
        assert!(!valid_id(id));
        let bad = Asset::Template {
            generator: None,
            placement: Default::default(),
            blueprint: None,
            id: id.into(),
            version: 1,
            parts: vec![Reference::brick("base", "0x17300003678CB001", [0; 3], 0)],
        };
        assert!(store.create(bad).is_err());
    }
    assert!(valid_id("clay-block_1"));
    assert!(store.create(clay(0)).is_err());
    assert!(Registry::new([clay(1), clay(2)]).is_err());
    let mut extra = serde_json::to_value(clay(1)).unwrap();
    extra["colour"] = json!("red");
    assert!(serde_json::from_value::<Asset>(extra).is_err());
    let unnamed_part = json!({
        "kind":"template","id":"post","version":1,"parts":[["base","clay",[0,0,0],0]]
    });
    assert!(serde_json::from_value::<Asset>(unnamed_part).is_err());
    let forest = serde_json::to_value(game_library().get("forest").unwrap()).unwrap();
    let mut biome = forest.clone();
    biome["vegetation"] = json!([["pine", 1]]);
    assert!(serde_json::from_value::<Asset>(biome).is_err());
    store.create(clay(1)).unwrap();
    assert!(store.create(clay(2)).is_err());
    assert!(store.update(clay(1), 1).is_err());
    assert!(store.update(clay(2), 2).is_err());
    let mut wrong_kind = forest;
    wrong_kind["id"] = json!("clay");
    wrong_kind["version"] = json!(2);
    let wrong_kind = serde_json::from_value(wrong_kind).unwrap();
    assert!(store.update(wrong_kind, 1).is_err());
    let file = root.join("templates/clay.json");
    assert_eq!(
        serde_json::from_slice::<Asset>(&fs::read(&file).unwrap()).unwrap(),
        clay(1)
    );
    fs::rename(&file, root.join("templates/mismatch.json")).unwrap();
    assert!(store.reload().is_err());
    fs::create_dir(root.join("biomes")).unwrap();
    fs::rename(
        root.join("templates/mismatch.json"),
        root.join("biomes/clay.json"),
    )
    .unwrap();
    assert!(store.reload().is_err());
    assert_eq!(store.registry().get("clay"), Some(&clay(1)));
}

#[test]
fn nested_scenery_uses_its_rotated_footprint_in_packs_and_previews() {
    let registry = template_fixtures();
    let monument = Asset::Template {
        generator: None,
        placement: Default::default(),
        blueprint: None,
        id: "monument".into(),
        version: 1,
        parts: vec![
            Reference::template("west", "gate", [-8, 0, 0], 1),
            Reference::template("east", "gate", [16, 0, 0], 1),
        ],
    };
    let assets = Registry::new([
        registry.get("pier").unwrap().clone(),
        registry.get("gate").unwrap().clone(),
        monument,
        scenery_biome("monument"),
    ])
    .unwrap();
    let pack = Pack::from_bytes(&assets.compile().unwrap()).unwrap();
    let footprint = pack.footprint("monument").unwrap();
    assert_eq!(footprint.size, [4, 1]);
    let args = (Some("test-site"), 41, [-5, -5], [5, 5]);
    let preview = assets.preview(args.0, args.1, args.2, args.3).unwrap();
    assert_eq!(
        preview,
        pack.preview(args.0, args.1, args.2, args.3).unwrap()
    );
    assert_eq!(preview.len(), 25 + pack.resolve("monument").unwrap().len());
    let cells = (-5..0)
        .flat_map(|x| (-5..0).map(move |z| [x, z]))
        .filter_map(|p| pack.scenery_at("test-site", 41, p))
        .collect::<Vec<_>>();
    assert_eq!(cells.len(), 4);
    assert!(cells.iter().all(|s| s.plot == cells[0].plot));
}

#[test]
fn invalidating_a_dependent_biome_aborts_the_whole_update() {
    let dir = tempfile::tempdir().unwrap();
    let mut store = Store::open(dir.path()).unwrap();
    let assets = template_fixtures();
    for id in ["pier", "gate"] {
        store.create(assets.get(id).unwrap().clone()).unwrap();
    }
    store.create(scenery_biome("gate")).unwrap();
    let file = dir.path().join("templates/pier.json");
    let before = fs::read(&file).unwrap();
    // A wider pier is valid by itself, but the nested gate now exceeds 32 studs.
    let invalid = Asset::Template {
        generator: None,
        placement: Default::default(),
        blueprint: None,
        id: "pier".into(),
        version: 2,
        parts: vec![Reference::brick("wide", "0x17300003678CB01F", [0; 3], 0)],
    };
    assert!(store.validate(&invalid).unwrap_err().contains("test-site"));
    assert!(store.update(invalid, 1).is_err());
    assert_eq!(fs::read(file).unwrap(), before);
    assert_eq!(store.registry().get("pier"), assets.get("pier"));
}

#[test]
fn stale_writers_and_bad_drafts_cannot_replace_the_live_release() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    let mut store = Store::open(root).unwrap();
    store.create(clay(1)).unwrap();
    assert_eq!(store.publish().unwrap(), 1);
    let mut stale = Store::open(root).unwrap();
    store.update(clay(2), 1).unwrap();
    assert!(stale.update(clay(3), 1).is_err());
    assert!(stale.publish().is_err());
    assert_eq!(
        Pack::open_published(root).unwrap().1.index()["clay"].version,
        1
    );
    assert_eq!(store.publish().unwrap(), 2);
    assert!(stale.rollback(1).is_err());
    stale.reload().unwrap();
    assert_eq!(stale.registry().get("clay"), Some(&clay(2)));
    store.rollback(1).unwrap();
    assert_eq!(Pack::open_published(root).unwrap().0, 1);
    assert_eq!(store.registry().get("clay"), Some(&clay(2)));
    assert_eq!(store.publish().unwrap(), 3);
    fs::write(root.join(".frustum/2.frcp"), b"corrupt").unwrap();
    assert!(store.rollback(2).is_err());
    assert!(store.rollback(99).is_err());
    fs::write(root.join("templates/clay.json"), "{").unwrap();
    assert!(store.reload().is_err());
    assert!(store.publish().is_err());
    assert_eq!(store.registry().get("clay"), Some(&clay(2)));
    let (release, live) = Pack::open_published(root).unwrap();
    assert_eq!((release, live.index()["clay"].version), (3, 2));
    assert_eq!(
        Pack::open_release(root, 1).unwrap().index()["clay"].version,
        1
    );
}

#[cfg(unix)]
#[test]
fn refuses_symlinks_in_the_library() {
    use std::os::unix::fs::symlink;
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    let external = tempfile::tempdir().unwrap();
    symlink(external.path(), root.join("bricks")).unwrap();
    assert!(Registry::load(root).is_err());
    fs::remove_file(root.join("bricks")).unwrap();
    let file = external.path().join("clay.json");
    fs::write(&file, serde_json::to_vec(&clay(1)).unwrap()).unwrap();
    symlink(external.path(), root.join("templates")).unwrap();
    assert!(Store::open(root).is_err());
    fs::remove_file(root.join("templates")).unwrap();
    fs::create_dir(root.join("templates")).unwrap();
    symlink(file, root.join("templates/clay.json")).unwrap();
    assert!(Registry::load(root).is_err());
}

#[test]
fn a_generator_is_an_exclusive_template_source_and_survives_compilation() {
    let base = json!({"kind":"template", "id":"store", "version":1,
        "generator":{"type":"shop","palette":"orchard","doorDesigns":[2,4,4]}});
    let compile = |value| {
        let asset: Asset = serde_json::from_value(value).map_err(|e| e.to_string())?;
        Registry::new([asset])
    };
    let registry = compile(base.clone()).unwrap();
    let pack = Pack::from_bytes(&registry.compile().unwrap()).unwrap();
    assert_eq!(
        pack.resolve("store").unwrap(),
        registry.resolve("store").unwrap()
    );
    assert_eq!(pack.footprint("store").unwrap().size, [3, 2]);
    let g = pack.generator("store").unwrap();
    assert_eq!(g.plan(0).door_design, 2);
    assert_eq!(g.plan(1).door_design, 4);
    assert_eq!(g.plan(2).door_design, 4);
    for invalid in [
        json!(null),
        json!({"type":"castle"}),
        json!({"type":"shop","typo":1}),
        json!({"type":"shop","palette":"unknown"}),
        json!({"type":"shop","doorDesigns":[]}),
        json!({"type":"house","doorDesigns":[5]}),
    ] {
        let mut bad = base.clone();
        bad["generator"] = invalid;
        assert!(compile(bad).is_err());
    }
    for parts in [
        json!([]),
        json!([{"key":"part","brickId":"0x17300003678CB000","at":[0,0,0]}]),
    ] {
        let mut bad = base.clone();
        bad["parts"] = parts;
        assert!(compile(bad).is_err());
    }
    assert!(compile(json!({"kind":"template","id":"missing","version":1})).is_err());
}

#[test]
fn removed_house_fields_are_rejected() {
    let registry = game_library();
    let base = serde_json::to_value(registry.get("desert").unwrap()).unwrap();
    for (field, value) in [
        ("houseStyles", json!(["classic"])),
        ("doorDesigns", json!([0])),
    ] {
        let mut old = base.clone();
        old["world"][field] = value;
        assert!(serde_json::from_value::<Asset>(old).is_err());
    }
    let mut old = base;
    old["houseChance"] = json!(50);
    assert!(serde_json::from_value::<Asset>(old).is_err());
}

#[test]
fn large_templates_use_the_same_building_pool_and_separate_instance_limits() {
    let registry = |entries: serde_json::Value, entrance: i32| {
        let span: Asset = serde_json::from_value(json!({
            "kind":"template", "id":"market", "version":1,
            "parts":[
                {"key":"west","brickId":"0x17300003678CB001","at":[-34,0,0]},
                {"key":"east","brickId":"0x17300003678CB001","at":[44,0,0]}
            ],
            "placement":{"entranceX":entrance, "maxElevationDifference":42,
                         "flattenTerrain":false, "blendRadius":5}
        }))
        .unwrap();
        let town = serde_json::from_value(json!({
            "kind":"biome", "id":"town", "version":1, "ground":"0x173000039BDFB4E7",
            "temperature":[-50,50], "moisture":[0,100], "density":0,
            "buildingChance":70, "buildings":entries
        }))
        .unwrap();
        Registry::new([span, clay(1), town])
    };
    let entries = json!([{"template":"market","maxInstances":2},{"template":"clay"}]);
    let draft = registry(entries.clone(), -21).unwrap();
    let pack = Pack::from_bytes(&draft.compile().unwrap()).unwrap();
    assert_eq!(pack.footprint("market").unwrap().size, [10, 1]);
    let rules = pack.placement("market");
    assert_eq!(rules.entrance_x, Some(-21));
    assert_eq!(rules.max_elevation_difference, 42);
    assert!(!rules.flatten_terrain);
    assert_eq!(rules.blend_radius, 5);
    assert_eq!(pack.placement("clay"), Default::default());
    assert!(pack.repeating_building_templates().eq(["clay"]));
    assert!(pack.limited_buildings().eq([("town", "market", 2)]));
    assert!(pack.building_templates().eq(["clay", "market"]));
    for n in 0..10 {
        assert_eq!(pack.building("town", n), Some("clay"));
    }
    let repeat = registry(json!([{"template":"market","weight":2}]), -21).unwrap();
    assert_eq!(
        Pack::from_bytes(&repeat.compile().unwrap())
            .unwrap()
            .building("town", 0),
        Some("market")
    );
    assert!(Registry::new([
        draft.get("market").unwrap().clone(),
        scenery_biome("market")
    ])
    .unwrap_err()
    .contains("32×32"));
    assert!(registry(entries, 46).unwrap_err().contains("entranceX"));
    for choices in [
        json!([{"template":"market","maxInstances":0}]),
        json!([{"template":"market","maxInstances":65}]),
        json!([{"template":"market","maxInstances":2,"weight":4}]),
        json!([{"template":"market","maxInstances":2},{"template":"market"}]),
        json!([{"template":"market"},{"template":"market","maxInstances":2}]),
        json!([{"template":"market","maxInstances":1},{"template":"market","maxInstances":2}]),
    ] {
        assert!(registry(choices, 10).is_err());
    }
}

#[test]
fn placement_and_instance_rules_are_scoped_to_their_sources() {
    let mut definition = serde_json::to_value(clay(1)).unwrap();
    definition["placement"] = json!({"blendRadius":17});
    let asset: Asset = serde_json::from_value(definition.clone()).unwrap();
    assert!(Registry::new([asset]).unwrap_err().contains("blendRadius"));
    definition["placement"] = json!({"maxInstances":1});
    assert!(serde_json::from_value::<Asset>(definition).is_err());
    let mut site = serde_json::to_value(scenery_biome("clay")).unwrap();
    site["scenery"][0]["maxInstances"] = json!(1);
    assert!(serde_json::from_value::<Asset>(site).is_err());
}

fn compressed_blueprint(data: serde_json::Value) -> Vec<u8> {
    let mut gzip = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::fast());
    serde_json::to_writer(&mut gzip, &data).unwrap();
    gzip.finish().unwrap()
}

#[test]
fn blueprint_is_a_normal_template_in_drafts_seeds_and_published_packs() {
    let dir = tempfile::tempdir().unwrap();
    let source = dir.path().join("source");
    let templates = source.join("templates");
    fs::create_dir_all(&templates).unwrap();
    let model = |x| {
        compressed_blueprint(json!({
            "version":1,"name":"Plinth","parts":[
                {"instanceId":2,"brickId":"0x17300003678CB001","at":[x,-5,8]},
                {"brickId":"0x17300003678CB001","at":[x,-1,8]}
            ]
        }))
    };
    let definition = json!({"kind":"template","id":"plinth","version":1,"blueprint":true});
    fs::write(templates.join("plinth.json"), definition.to_string()).unwrap();
    assert!(Registry::load(&source).is_err());
    fs::write(templates.join("plinth.json.gz"), model(11)).unwrap();
    fs::write(templates.join("unused.json.gz"), "unrelated").unwrap();
    let root = dir.path().join("draft");
    let mut store = Store::open_or_seed(&root, &source).unwrap();
    let path = root.join("templates/plinth.json.gz");
    assert_eq!(fs::read(&path).unwrap(), model(11));
    assert!(!root.join("templates/unused.json.gz").exists());
    let draft = store.registry();
    assert_eq!(
        serde_json::to_value(draft.get("plinth").unwrap()).unwrap(),
        definition
    );
    let rebuilt = Registry::new(draft.iter().cloned()).unwrap();
    let parts = rebuilt.resolve("plinth").unwrap();
    assert_eq!(parts.len(), 2);
    assert_eq!(parts[0].at, [11, 4, 8]);
    assert_eq!(parts[1].at, [11, 0, 8]);
    let release = store.publish().unwrap();
    fs::write(&path, model(15)).unwrap();
    assert!(store.publish().unwrap_err().contains("changed on disk"));
    store.reload().unwrap();
    let updated = store.publish().unwrap();
    fs::remove_file(&path).unwrap();
    let old = store.release(release).unwrap();
    let new = store.release(updated).unwrap();
    assert_ne!(old.checksum(), new.checksum());
    assert_eq!(old.resolve("plinth").unwrap(), parts);
    assert_eq!(new.resolve("plinth").unwrap()[1].at, [15, 0, 8]);
}

#[test]
fn malformed_or_ambiguous_blueprints_are_rejected() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    let path = root.join("templates");
    fs::create_dir_all(&path).unwrap();
    let mut tpl = json!({"kind":"template","id":"hall","version":1,"blueprint":true});
    fs::write(path.join("hall.json"), tpl.to_string()).unwrap();
    let part = json!({"instanceId":3,"brickId":"0x17300003678CB001","at":[0,-1,0]});
    let file = path.join("hall.json.gz");
    for invalid in [
        json!({"version":2,"parts":[part]}),
        json!({"version":1,"parts":[]}),
        json!({"version":1,"parts":[part,part]}),
        json!({"version":1,"parts":[{"brickId":"bad","at":[0,0,0]}]}),
        json!({"version":1,"parts":[{"brickId":"0x17300003678CB001","at":[0,-2147483648,0]}]}),
    ] {
        fs::write(&file, compressed_blueprint(invalid)).unwrap();
        assert!(Registry::load(root).is_err());
    }
    let data = compressed_blueprint(json!({"version":1,"parts":[part]}));
    fs::write(&file, &data[..data.len() - 1]).unwrap();
    assert!(Registry::load(root).is_err());
    fs::write(&file, &data).unwrap();
    tpl["generator"] = json!({"type":"shop"});
    fs::write(path.join("hall.json"), tpl.to_string()).unwrap();
    assert!(Registry::load(root).is_err());
    tpl["blueprint"] = json!(false);
    assert!(serde_json::from_value::<Asset>(tpl).is_err());
}
