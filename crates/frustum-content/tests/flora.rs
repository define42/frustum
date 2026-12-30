#![cfg(not(target_arch = "wasm32"))]

use frustum_brick::{architecture::Piece, id::BrickId, Height, Shape};
use frustum_content::Registry;
use std::{collections::BTreeSet, path::Path};

#[test]
fn each_trunk_layer_is_one_centered_full_brick() {
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples/world/content");
    let registry = Registry::load(path).unwrap();
    let trunk_id = |name| {
        let id = registry.resolve(name).unwrap()[0].brick_id;
        let brick = BrickId::try_from(id).unwrap().brick().unwrap();
        assert_eq!((brick.shape, brick.height), (Shape::Brick, Height::Full));
        assert_eq!([brick.studs_x, brick.studs_z], [2, 2]);
        id
    };
    let timber = trunk_id("timber");
    let bark = trunk_id("bark");
    for (name, height) in [
        ("tall-oak", 24),
        ("tall-maple", 20),
        ("tall-pine", 24),
        ("tall-fir", 20),
        ("tall-snow-fir", 20),
    ] {
        let mut trunk: Vec<_> = registry
            .resolve(name)
            .unwrap()
            .iter()
            .filter(|p| p.at[1] < height)
            .map(|p| (p.at, p.brick_id))
            .collect();
        trunk.sort_unstable();
        let expected: Vec<_> = (0..height)
            .step_by(4)
            .map(|y| ([-1, y, -1], if y % 12 == 0 { timber } else { bark }))
            .collect();
        assert_eq!(trunk, expected, "{name}");
    }
}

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
