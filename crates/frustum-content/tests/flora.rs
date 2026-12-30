#![cfg(not(target_arch = "wasm32"))]

use frustum_brick::{architecture::Piece, id::BrickId, Height};
use frustum_content::Registry;
use std::{collections::BTreeSet, path::Path};

#[test]
fn woodland_templates_leave_walking_room_below_the_canopy() {
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples/world/content");
    let registry = Registry::load(path).unwrap();
    for name in [
        "tall-oak",
        "tall-maple",
        "tall-pine",
        "tall-fir",
        "tall-snow-fir",
        "hazel-bush",
        "meadow-grass",
        "fieldstones",
    ] {
        let mut occupied = BTreeSet::new();
        let tree = name.starts_with("tall-");
        let mut top = 0;
        for part in registry.resolve(name).unwrap() {
            let brick = BrickId::try_from(part.brick_id).unwrap().brick().unwrap();
            let [w, d] = Piece::new(part.at, brick).footprint();
            let [x, y, z] = part.at;
            let end = y + if brick.height == Height::Full { 4 } else { 1 };
            top = top.max(end);
            // A standing minifigure needs just under six studs (18 Quads).
            if tree && y < 18 {
                assert!(x >= -1 && x + w <= 1 && z >= -1 && z + d <= 1, "{name}");
            }
            for u in x..x + w {
                for v in z..z + d {
                    for h in y..end {
                        assert!(
                            occupied.insert([u, h, v]),
                            "{name} overlaps at {}",
                            part.key
                        );
                    }
                }
            }
        }
        if tree {
            assert!((54..=90).contains(&top), "{name} height {top} Quads");
        }
    }
}
