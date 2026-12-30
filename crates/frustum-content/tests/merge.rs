use frustum_brick::{
    id::{BrickId, Parameters},
    Height, Shape,
};
use frustum_content::{merge_bricks, Placement};

fn part(x: i32, z: i32, p: Parameters) -> Placement {
    Placement {
        swing: 0,
        key: format!("{x}_{z}"),
        at: [x, 0, z],
        brick_id: BrickId::encode(p).unwrap().raw(),
    }
}

fn brick(w: u8, d: u8) -> Parameters {
    Parameters::new(w, d, 0)
}

#[test]
fn staggered_courses_join_without_cutting_bricks() {
    // No pair alone can be joined along a full edge.
    let mut parts = vec![
        part(1, 1, brick(1, 1)),
        part(1, 2, brick(2, 1)),
        part(0, 1, brick(1, 2)),
        part(2, 0, brick(1, 2)),
        part(0, 0, brick(2, 1)),
    ];
    merge_bricks(&mut parts, [0, 0], |_| false);
    assert_eq!(parts, [part(0, 0, brick(3, 3))]);
}

#[test]
fn largest_first_preserves_openings_and_is_stable() {
    let source = vec![
        part(0, 0, brick(1, 1)),
        part(1, 0, brick(1, 1)),
        part(0, 1, brick(1, 2)),
    ];
    for mut parts in [source.clone(), source.into_iter().rev().collect()] {
        for _ in 0..2 {
            merge_bricks(&mut parts, [0, 0], |_| false);
            assert_eq!(parts.len(), 2);
            assert!(parts.contains(&part(0, 0, brick(1, 3))));
            assert!(parts.contains(&part(1, 0, brick(1, 1))));
        }
    }
}

#[test]
fn rotated_tiles_keep_the_anchor_direction_and_finish() {
    let tile = Parameters {
        shape_type: Shape::Tile as u8,
        roughness: 3,
        height: Height::Quad,
        ..brick(2, 1)
    };
    let anchor = Parameters {
        direction: 1,
        ..tile
    };
    let mut parts = vec![part(6, 7, tile), part(5, 6, anchor), part(6, 6, tile)];
    merge_bricks(&mut parts, [0, 0], |_| false);
    assert_eq!(
        parts,
        [part(
            5,
            6,
            Parameters {
                studs_z: 3,
                ..anchor
            }
        )]
    );
}

#[test]
fn finishes_shapes_heights_and_protected_parts_stay_separate() {
    let p = brick(1, 1);
    for other in [
        Parameters { roughness: 1, ..p },
        Parameters {
            color: 0xffffff,
            ..p
        },
        Parameters {
            height: Height::Quad,
            ..p
        },
        Parameters {
            shape_type: Shape::Tile as u8,
            ..p
        },
        Parameters {
            shape_type: Shape::Slope as u8,
            ..p
        },
    ] {
        let mut parts = vec![part(0, 0, p), part(1, 0, other)];
        let before = parts.clone();
        merge_bricks(&mut parts, [0, 0], |_| false);
        assert_eq!(parts, before);
    }
    let mut parts = vec![part(0, 0, p), part(1, 0, p), part(2, 0, p)];
    merge_bricks(&mut parts, [0, 0], |p| p.at[0] == 1);
    assert_eq!(parts.len(), 3);
}

#[test]
fn plot_boundaries_and_partial_stud_coverage_limit_joins() {
    let mut parts: Vec<_> = (-8..8).map(|x| part(x, 0, brick(1, 8))).collect();
    merge_bricks(&mut parts, [0, 0], |_| false);
    assert_eq!(parts, [part(-8, 0, brick(8, 8)), part(0, 0, brick(8, 8))]);

    let mut awning = part(
        1,
        0,
        Parameters {
            shape_type: Shape::Slope as u8,
            ..brick(2, 1)
        },
    );
    awning.at[1] = 4;
    let mut deck = vec![
        part(0, 0, brick(1, 1)),
        part(1, 0, brick(1, 1)),
        part(2, 0, brick(1, 1)),
        awning.clone(),
    ];
    merge_bricks(&mut deck, [0, 0], |_| false);
    assert_eq!(
        deck,
        [part(0, 0, brick(1, 1)), part(1, 0, brick(2, 1)), awning]
    );
}

#[test]
fn transparent_caps_do_not_hide_part_of_a_merged_sill() {
    for (shape, transmission, opacity) in [
        (Shape::Brick, 7, 7),
        (Shape::Tile, 1, 7),
        (Shape::Slope, 4, 7),
        (Shape::RidgeTile, 0, 6),
        (Shape::Brick, 0, 0),
    ] {
        let mut cap = part(
            0,
            0,
            Parameters {
                shape_type: shape as u8,
                transmission,
                opacity,
                ..brick(1, 1)
            },
        );
        cap.at[1] = 4;
        let mut parts = vec![
            part(0, 0, brick(1, 1)),
            part(1, 0, brick(1, 1)),
            cap.clone(),
        ];
        merge_bricks(&mut parts, [0, 0], |_| false);
        assert_eq!(parts, [part(0, 0, brick(2, 1)), cap]);
    }
}

#[test]
fn quad_bricks_keep_their_coverage_under_solid_caps_only() {
    let base = Parameters {
        height: Height::Quad,
        ..brick(1, 1)
    };
    for (shape, height, solid) in [
        (Shape::Brick, Height::Quad, true),
        (Shape::Tile, Height::Quad, true),
        (Shape::RidgeTile, Height::Full, true),
        (Shape::Slope, Height::Quad, false),
        (Shape::InvertedSlope, Height::Full, false),
        (Shape::ArchBrick, Height::Full, false),
    ] {
        let mut cap = part(
            0,
            0,
            Parameters {
                shape_type: shape as u8,
                height,
                ..brick(1, 1)
            },
        );
        cap.at[1] = 1;
        let mut parts = vec![part(0, 0, base), part(1, 0, base), cap.clone()];
        merge_bricks(&mut parts, [0, 0], |_| false);
        assert_eq!(parts.len(), if solid { 3 } else { 2 }, "{shape:?}");
        assert_eq!(parts.last(), Some(&cap));
    }
}
