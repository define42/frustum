#![cfg(not(target_arch = "wasm32"))]

use frustum_content::{schema, valid_id, Asset, Pack, Registry, Store};
use serde_json::{json, Value};
use std::{fs, path::Path, process::Command};

fn sample() -> &'static Path {
    Path::new(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../examples/content"
    ))
}

fn brick(version: u32) -> Asset {
    Asset::Brick {
        id: "clay".into(),
        version,
        brick_id: "0x17300003678CB001".into(),
    }
}

#[test]
fn schema_and_cli_match_the_starter_library() {
    let checked_in: Value = serde_json::from_str(include_str!("../asset.schema.json")).unwrap();
    assert_eq!(serde_json::to_value(schema()).unwrap(), checked_in);
    let cli = env!("CARGO_BIN_EXE_frustum-content");
    let schema = Command::new(cli).arg("schema").output().unwrap();
    assert!(schema.status.success());
    assert_eq!(
        serde_json::from_slice::<Value>(&schema.stdout).unwrap(),
        checked_in
    );
    let root = sample();
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("test.frcp");
    let check = Command::new(cli).arg("check").arg(root).output().unwrap();
    assert!(check.status.success());
    let compile = || {
        Command::new(cli)
            .arg("compile")
            .arg(root)
            .arg(&file)
            .output()
            .unwrap()
    };
    assert!(compile().status.success());
    assert_eq!(
        fs::read(&file).unwrap(),
        Registry::load(root).unwrap().compile().unwrap()
    );
    fs::write(&file, "existing file").unwrap();
    assert!(!compile().status.success());
    assert_eq!(fs::read_to_string(file).unwrap(), "existing file");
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
        let bad = Asset::Brick {
            id: id.into(),
            version: 1,
            brick_id: "0x17300003678CB001".into(),
        };
        assert!(store.create(bad).is_err());
    }
    assert!(valid_id("clay-block_1"));
    assert!(store.create(brick(0)).is_err());
    assert!(Registry::new([brick(1), brick(2)]).is_err());
    let mut extra = serde_json::to_value(brick(1)).unwrap();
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
    store.create(brick(1)).unwrap();
    assert!(store.create(brick(2)).is_err());
    assert!(store.update(brick(1), 1).is_err());
    assert!(store.update(brick(2), 2).is_err());
    let wrong_kind = Asset::Template {
        id: "clay".into(),
        version: 2,
        parts: Vec::new(),
    };
    assert!(store.update(wrong_kind, 1).is_err());
    let file = root.join("bricks/clay.json");
    assert_eq!(
        serde_json::from_slice::<Asset>(&fs::read(&file).unwrap()).unwrap(),
        brick(1)
    );
    fs::rename(&file, root.join("bricks/mismatch.json")).unwrap();
    assert!(store.reload().is_err());
    fs::create_dir(root.join("templates")).unwrap();
    fs::rename(
        root.join("bricks/mismatch.json"),
        root.join("templates/clay.json"),
    )
    .unwrap();
    assert!(store.reload().is_err());
    assert_eq!(store.registry().get("clay"), Some(&brick(1)));
}

#[test]
fn invalidating_a_dependent_biome_aborts_the_whole_update() {
    let dir = tempfile::tempdir().unwrap();
    let mut store = Store::open(dir.path()).unwrap();
    let assets = Registry::load(sample()).unwrap();
    for id in [
        "sand",
        "limestone",
        "arch",
        "coping",
        "pier",
        "gate",
        "desert",
    ] {
        store.create(assets.get(id).unwrap().clone()).unwrap();
    }
    let file = dir.path().join("bricks/sand.json");
    let before = fs::read(&file).unwrap();
    let invalid = Asset::Brick {
        id: "sand".into(),
        version: 2,
        brick_id: "0x17300003678CB001".into(),
    };
    assert!(store.validate(&invalid).unwrap_err().contains("desert"));
    assert!(store.update(invalid, 1).is_err());
    assert_eq!(fs::read(file).unwrap(), before);
    assert_eq!(store.registry().get("sand"), assets.get("sand"));
}

#[test]
fn stale_writers_and_bad_drafts_cannot_replace_the_live_release() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    let mut store = Store::open(root).unwrap();
    store.create(brick(1)).unwrap();
    assert_eq!(store.publish().unwrap(), 1);
    let mut stale = Store::open(root).unwrap();
    store.update(brick(2), 1).unwrap();
    assert!(stale.update(brick(3), 1).is_err());
    assert!(stale.publish().is_err());
    assert_eq!(
        Pack::open_published(root).unwrap().1.index()["clay"].version,
        1
    );
    assert_eq!(store.publish().unwrap(), 2);
    assert!(stale.rollback(1).is_err());
    stale.reload().unwrap();
    assert_eq!(stale.registry().get("clay"), Some(&brick(2)));
    store.rollback(1).unwrap();
    assert_eq!(Pack::open_published(root).unwrap().0, 1);
    assert_eq!(store.registry().get("clay"), Some(&brick(2)));
    assert_eq!(store.publish().unwrap(), 3);
    fs::write(root.join(".frustum/2.frcp"), b"corrupt").unwrap();
    assert!(store.rollback(2).is_err());
    assert!(store.rollback(99).is_err());
    fs::write(root.join("bricks/clay.json"), "{").unwrap();
    assert!(store.reload().is_err());
    assert!(store.publish().is_err());
    assert_eq!(store.registry().get("clay"), Some(&brick(2)));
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
    let file = external.path().join("clay.json");
    fs::write(&file, serde_json::to_vec(&brick(1)).unwrap()).unwrap();
    symlink(external.path(), root.join("bricks")).unwrap();
    assert!(Store::open(root).is_err());
    fs::remove_file(root.join("bricks")).unwrap();
    fs::create_dir(root.join("bricks")).unwrap();
    symlink(file, root.join("bricks/clay.json")).unwrap();
    assert!(Registry::load(root).is_err());
}
