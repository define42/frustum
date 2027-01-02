use super::*;
use crate::{Kind, Plan, Structure};
use frustum_brick::{id::Parameters, Height::*, Shape::*};
use frustum_content::{Pack, Placement, Registry};

fn piece(shape: frustum_brick::Shape, w: u8, d: u8, direction: u8) -> Parameters {
    Parameters {
        shape_type: shape as u8,
        direction,
        ..Parameters::new(w, d, 0)
    }
}

fn at(p: Parameters, at: [i32; 3]) -> Placement {
    Placement {
        brick_id: BrickId::encode(p).unwrap().raw(),
        at,
        key: String::new(),
        swing: 0,
    }
}

fn masks(parts: &[Placement]) -> StudCoverage {
    coverage(&Feature {
        id: "test",
        parts,
        offset: [0; 2],
    })
}

#[test]
fn custom_parts_outside_a_plot_cannot_mask_the_next_row() {
    let base = piece(Brick, 1, 1, 0);
    let mut unknown = at(base, [0, 4, 1]);
    unknown.brick_id = 0;
    let result = masks(&[
        at(base, [0, 0, 1]),
        at(piece(Brick, 1, 2, 1), [7, 4, 0]),
        at(base, [i32::MAX, 4, -1]),
        unknown,
    ]);
    assert_eq!(result.ground, 1 << 8);
    assert_eq!(result.parts, [0; 4]);
}

#[test]
fn quad_roofs_hide_studs_under_the_flat_landing_only() {
    let mut roof = piece(Slope, 2, 3, 0);
    roof.height = Quad;
    let result = masks(&[at(piece(Brick, 2, 3, 0), [0; 3]), at(roof, [0, 4, 0])]);
    assert_eq!(result.parts, [0x030000, 0]);
}

#[test]
fn inverted_seats_match_only_the_flat_cells_of_rotated_roofs() {
    // One byte per row, low byte at the front. A single-cell axis has no
    // rear or side strip of its own.
    let slope = (Slope, InvertedSlope);
    let corner = (ConvexCorner, ConvexInvertedSlope);
    let inner = (InnerCorner, InvertedInnerCorner);
    for ((roof, underside), w, d, seats) in [
        (slope, 3, 2, [0x0700, 0x010101, 0x07, 0x020202]),
        (corner, 3, 2, [0x0400, 0x010000, 1, 2]),
        (inner, 3, 2, [0x0704, 0x030101, 0x0107, 0x020203]),
        (slope, 3, 1, [0; 4]),
        (corner, 1, 3, [0; 4]),
        (inner, 1, 3, [0x010000, 1, 1, 4]),
        (inner, 3, 1, [4, 0x010000, 1, 1]),
    ] {
        for (dir, expected) in seats.into_iter().enumerate() {
            let upper = piece(underside, w, d, dir as u8);
            assert_eq!(masks(&[at(upper, [0; 3])]).ground, expected, "{upper:?}");
            let lower = piece(roof, w, d, dir as u8);
            let stack = masks(&[at(lower, [0; 3]), at(upper, [0, 4, 0])]);
            assert_eq!(stack.parts, [if expected == 0 { 0 } else { u64::MAX }, 0]);
        }
    }
}

#[test]
fn split_caps_hide_only_touching_opaque_cells_at_the_right_layer() {
    for shape in [InvertedSlope, ConvexInvertedSlope, InvertedInnerCorner] {
        for dir in 0..4 {
            // End at plot cell (7,7), with the last column capped separately.
            let (w, d, partial, last_exposed) = if dir % 2 == 0 {
                (3, 2, 0x0303, 0x0307)
            } else {
                (2, 3, 0x010101, 0x010303)
            };
            let (x, z) = (8 - i32::from(w), 8 - i32::from(d));
            for (height, top) in [(Full, 4), (Quad, 1)] {
                let mut base = piece(shape, 3, 2, dir);
                base.height = height;
                let hidden = |end, gap| {
                    masks(&[
                        at(end, [7, top + gap, z]),
                        at(base, [x, 0, z]),
                        at(piece(Brick, w - 1, d, 0), [x, top, z]),
                    ])
                    .parts[1]
                };
                let mut strip = piece(Tile, d, 1, 3);
                strip.height = Quad;
                assert_eq!(hidden(strip, 0), u64::MAX);
                assert_eq!(hidden(strip, 1), partial);
                let mut short = strip;
                short.studs_x -= 1;
                assert_eq!(hidden(short, 0), last_exposed);
                for (opacity, transmission) in [(0, 0), (6, 0), (7, 1), (7, 7)] {
                    strip.opacity = opacity;
                    strip.transmission = transmission;
                    assert_eq!(hidden(strip, 0), partial);
                }
                let mut slope = piece(Slope, d, 1, 3);
                assert_eq!(hidden(slope, 0), u64::MAX);
                slope.height = Quad;
                assert_eq!(hidden(slope, 0), partial);
            }
        }
    }
}

fn world() -> World {
    let path =
        std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples/world/content");
    let bytes = Registry::load(path).unwrap().compile().unwrap();
    World::new_with_version(201, Pack::from_bytes(&bytes).unwrap(), 2).unwrap()
}

#[test]
fn seeded_trees_keep_their_exposed_branch_studs() {
    let world = world();
    for (plot, tree) in [
        ([-6, -1], "tall-pine"),
        ([-13, -1], "tall-oak"),
        ([-6, -6], "tall-maple"),
    ] {
        let feature = world.visible_plot(plot).unwrap().feature.unwrap();
        assert_eq!(feature.id, tree);
        let covered = world.stud_coverage(&feature);
        assert_eq!(stud_rows(covered.ground), [0, 0, 0, 0x18, 0x18, 0, 0, 0]);
        let mask =
            |key: &str| covered.parts[feature.parts.iter().position(|p| p.key == key).unwrap()];
        if tree == "tall-maple" {
            // The inverted fork of limb 2 and the upright stem of limb 1
            // both cover the twigs at Y=20. They can share one 1×2 brick.
            let stem = feature.parts.iter().find(|p| p.key == "stem-2-0").unwrap();
            let brick = BrickId::try_from(stem.brick_id).unwrap().brick().unwrap();
            assert_eq!(stem.at, [-1, 20, -1]);
            assert_eq!(Piece::new(stem.at, brick).footprint(), [1, 2]);
            assert_eq!(mask("stem-2-0"), u64::MAX);
            assert!(!feature.parts.iter().any(|p| p.key == "stem-1-0"));
        }
        if tree == "tall-pine" {
            // Four trunk studs plus twelve single-stud hoods are buried.
            // The four sweeps retain two exposed studs apiece.
            assert_eq!(mask("trunk-20"), u64::MAX);
            for side in 0..4 {
                for tier in 0..3 {
                    assert_eq!(mask(&format!("tier-{tier}-{side}/hood")), u64::MAX);
                }
                assert_eq!(mask(&format!("tier-0-{side}/sweep")), 0);
            }
        } else {
            // One of the two studs is covered on each fork and lower tip.
            let limbs = |part| std::array::from_fn(|i| mask(&format!("limb-{i}/{part}")));
            assert_eq!(limbs("fork"), [0x0100, 1, 1, 2]);
            assert_eq!(limbs("lower-tip"), [2, 0x0200, 0x0100, 1]);
        }
    }
}

#[test]
fn repeated_templates_share_coverage_but_replacing_a_building_recomputes_it() {
    let mut world = world();
    let snapshot = world.clone();
    let pine = snapshot.visible_plot([-6, -1]).unwrap().feature.unwrap();
    let other = world.visible_plot([-4, -3]).unwrap().feature.unwrap();
    assert!(std::ptr::eq(
        snapshot.stud_coverage(&pine).as_ref(),
        world.stud_coverage(&other).as_ref(),
    ));
    // A different pack can reuse the name. Only the rotated arch's feet
    // touch the ground, leaving the two central rows open.
    let replacement = Feature {
        id: pine.id,
        offset: [1, 1],
        parts: &[at(piece(ArchBrick, 4, 2, 1), [0; 3])],
    };
    let arch = world.stud_coverage(&replacement);
    assert_eq!(stud_rows(arch.ground), [0, 6, 0, 0, 6, 0, 0, 0]);
    assert_eq!(arch.parts, [0]);

    let mut build = |kind| {
        world
            .place_building(Structure {
                template: None,
                id: "site".into(),
                plot: [0, 0],
                elevation: 12,
                plan: Plan {
                    kind,
                    ..Default::default()
                },
            })
            .unwrap();
        let feature = world.visible_plot([0, 0]).unwrap().feature.unwrap();
        let covered = world.stud_coverage(&feature);
        assert_eq!(covered.parts.len(), feature.parts.len());
        assert_eq!(covered.ground, u64::MAX);
        covered.into_owned().parts
    };
    assert_ne!(build(Kind::House), build(Kind::Tower));
}
