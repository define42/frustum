#![cfg(not(target_arch = "wasm32"))]

use frustum_content::{valid_id, Asset, Pack, Reference, Registry, Store};
use serde_json::json;
use std::{fs, path::Path};

fn sample() -> &'static Path {
    Path::new(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../examples/content"
    ))
}

fn clay(version: u32) -> Asset {
    Asset::Template {
        generator: None,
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
    let registry = Registry::load(sample()).unwrap();
    let mut biome = serde_json::to_value(registry.get("desert").unwrap()).unwrap();
    assert_eq!(biome["ground"], "0x173000039BDFB4E7");
    let pack = Pack::from_bytes(&registry.compile().unwrap()).unwrap();
    assert_eq!(
        pack.sample_plot("desert", 1, [0; 2]).unwrap().ground,
        0x1730_0003_9BDF_B4E7
    );
    biome["ground"] = json!(0x1730_0003_9BDF_B4E7_u64);
    assert!(serde_json::from_value::<Asset>(biome).is_err());
}

#[test]
fn building_rules_are_opt_in_and_checked_when_compiling_biomes() {
    let registry = Registry::load(sample()).unwrap();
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
    assert!(plain.starts_with(b"FRCP\x0D"));
    assert_eq!(
        Pack::from_bytes(&plain).unwrap().building_chance("forest"),
        0
    );
    let bytes = compile(48).unwrap();
    assert!(bytes.starts_with(b"FRCP\x0D"));
    let updated = Pack::from_bytes(&bytes).unwrap();
    assert_eq!(updated.building_chance("forest"), 48);
    assert_eq!(updated.building_chance("desert"), 0);
    assert!(compile(101).unwrap_err().contains("buildingChance"));
}

#[test]
fn runtime_reproduces_the_full_draft_and_detects_corruption() {
    let registry = Registry::load(sample()).unwrap();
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
    let mut biome =
        serde_json::to_value(Registry::load(sample()).unwrap().get("forest").unwrap()).unwrap();
    biome["vegetation"] = json!([["pine", 1]]);
    assert!(serde_json::from_value::<Asset>(biome).is_err());
    store.create(clay(1)).unwrap();
    assert!(store.create(clay(2)).is_err());
    assert!(store.update(clay(1), 1).is_err());
    assert!(store.update(clay(2), 2).is_err());
    let mut wrong_kind =
        serde_json::to_value(Registry::load(sample()).unwrap().get("forest").unwrap()).unwrap();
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
    let registry = Registry::load(sample()).unwrap();
    let mut desert = serde_json::to_value(registry.get("desert").unwrap()).unwrap();
    desert["sceneryChance"] = json!(100);
    desert["vegetation"] = json!([]);
    desert["scenery"] = json!([{"template":"monument","weight":1}]);
    desert["buildings"] = json!([]);
    let monument = Asset::Template {
        generator: None,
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
        serde_json::from_value(desert).unwrap(),
    ])
    .unwrap();
    let pack = Pack::from_bytes(&assets.compile().unwrap()).unwrap();
    let footprint = pack.footprint("monument").unwrap();
    assert_eq!(footprint.size, [4, 1]);
    let args = (Some("desert"), 41, [-5, -5], [5, 5]);
    let preview = assets.preview(args.0, args.1, args.2, args.3).unwrap();
    assert_eq!(
        preview,
        pack.preview(args.0, args.1, args.2, args.3).unwrap()
    );
    assert_eq!(preview.len(), 25 + pack.resolve("monument").unwrap().len());
    let cells = (-5..0)
        .flat_map(|x| (-5..0).map(move |z| [x, z]))
        .filter_map(|p| pack.scenery_at("desert", 41, p))
        .collect::<Vec<_>>();
    assert_eq!(cells.len(), 4);
    assert!(cells.iter().all(|s| s.plot == cells[0].plot));
}

#[test]
fn invalidating_a_dependent_biome_aborts_the_whole_update() {
    let dir = tempfile::tempdir().unwrap();
    let mut store = Store::open(dir.path()).unwrap();
    let assets = Registry::load(sample()).unwrap();
    for id in ["pier", "gate", "desert"] {
        store.create(assets.get(id).unwrap().clone()).unwrap();
    }
    let file = dir.path().join("templates/pier.json");
    let before = fs::read(&file).unwrap();
    // A wider pier is valid by itself, but the nested gate now exceeds 32 studs.
    let invalid = Asset::Template {
        generator: None,
        id: "pier".into(),
        version: 2,
        parts: vec![Reference::brick("wide", "0x17300003678CB01F", [0; 3], 0)],
    };
    assert!(store.validate(&invalid).unwrap_err().contains("desert"));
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
    let registry = Registry::load(sample()).unwrap();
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
