#![cfg(not(target_arch = "wasm32"))]

// Run child processes in their own test binary. On Unix a child can briefly
// inherit an open file lock from a concurrent Store test until exec.
use frustum_content::{schema, Registry};
use serde_json::Value;
use std::{fs, path::Path, process::Command};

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
    let root = Path::new(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../examples/content"
    ));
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
