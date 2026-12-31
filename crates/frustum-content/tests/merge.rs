use frustum_brick::{
    id::{BrickId, Parameters},
    Height, Shape,
};
use frustum_content::{
    join_cells, merge_bricks, merge_chunk_bricks, repack_chunk_bricks, Placement,
};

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

#[test]
fn rotated_caps_only_hide_their_solid_contact_cells() {
    // The first brick has a flat cap. Only a landing facing that cap
    // covers the middle brick too, allowing the first two to join.
    for (shape, height) in [
        (Shape::InvertedSlope, Height::Full),
        (Shape::Slope, Height::Quad),
    ] {
        for direction in 0..4 {
            let at = |i, p| {
                if direction % 2 == 0 {
                    part(7, i, p)
                } else {
                    part(i, 7, p)
                }
            };
            let single = brick(1, 1);
            let slope = Parameters {
                shape_type: shape as u8,
                height,
                direction,
                ..brick(1, 2)
            };
            let mut cap = at(5, single);
            let mut roof = at(6, slope);
            cap.at[1] = 4;
            roof.at[1] = 4;
            let mut parts = vec![at(5, single), at(6, single), at(7, single), cap, roof];
            let mut expected = parts.clone();
            if matches!(direction, 1 | 2) {
                let pair = if direction == 1 {
                    brick(2, 1)
                } else {
                    brick(1, 2)
                };
                expected[0] = at(5, pair);
                expected.remove(1);
            }
            merge_bricks(&mut parts, [0, 0], |_| false);
            assert_eq!(parts, expected, "{shape:?} facing {direction}");
        }
    }
}

#[test]
fn staggered_chunk_join_crosses_two_plot_edges_at_negative_coordinates() {
    // All four plots contribute. The rotated northwest anchor is last.
    let anchor = Parameters {
        direction: 3,
        height: Height::Quad,
        ..brick(1, 2)
    };
    let flat = |w, d| Parameters {
        studs_x: w,
        studs_z: d,
        direction: 0,
        ..anchor
    };
    let mut source = vec![
        part(-8, -8, flat(1, 1)),
        part(-8, -7, flat(3, 1)),
        part(-9, -8, flat(1, 2)),
        part(-7, -9, flat(2, 2)),
        part(-9, -9, anchor),
    ];
    source[4].key = "rotated".into();
    let mut expected = source[4].clone();
    expected.brick_id = BrickId::encode(Parameters {
        studs_x: 3,
        studs_z: 4,
        ..anchor
    })
    .unwrap()
    .raw();
    for mut parts in [source.clone(), source.into_iter().rev().collect()] {
        merge_chunk_bricks(&mut parts, [0, 0], |_| false);
        assert_eq!(parts, [expected.clone()]);
    }
}

#[test]
fn chunk_joins_obey_shifted_edges_protection_and_whole_parts() {
    let origin = [-8, 24];
    let mut parts = vec![
        part(-10, 87, brick(1, 1)),
        part(-9, 87, brick(1, 1)),
        part(-8, 87, brick(1, 1)),
        part(-9, 88, brick(1, 1)),
        part(55, 87, brick(1, 1)),
        part(56, 87, brick(1, 1)),
        part(55, 88, brick(1, 1)),
        part(55, 86, brick(1, 1)),
        // Already spanning a chunk edge. Never split or enlarge it.
        part(54, 25, brick(4, 1)),
        part(53, 25, brick(1, 1)),
        // A 2×3 join would cut through the longer input.
        part(1, 31, brick(3, 1)),
        part(1, 32, brick(2, 2)),
    ];
    let mut expected = parts[2..].to_vec();
    expected.insert(0, part(-10, 87, brick(2, 1)));
    for _ in 0..2 {
        merge_chunk_bricks(&mut parts, origin, |part| part.at == [55, 0, 86]);
        assert_eq!(parts, expected);
    }
}

#[test]
fn chunk_joins_keep_finish_and_layer_but_allow_partial_stud_coverage() {
    let mut cap = part(8, 0, brick(1, 1));
    cap.at[1] = 4;
    let other = part(
        9,
        0,
        Parameters {
            emission: 4,
            ..brick(1, 1)
        },
    );
    let mut parts = vec![
        part(7, 0, brick(1, 1)),
        part(8, 0, brick(1, 1)),
        other.clone(),
        cap.clone(),
    ];
    merge_chunk_bricks(&mut parts, [0, 0], |_| false);
    assert_eq!(parts, [part(7, 0, brick(2, 1)), other, cap]);
}

#[test]
fn prefer_the_end_of_a_ten_stud_stair_course_and_cap_both_axes_at_eight() {
    let mut parts = vec![
        part(54, 56, brick(1, 8)),
        part(55, 56, brick(1, 8)),
        part(56, 56, brick(7, 8)),
        part(63, 56, brick(1, 8)),
        part(0, 0, brick(8, 1)),
        part(0, 1, brick(8, 7)),
        part(0, 8, brick(8, 1)),
        part(0, 9, brick(8, 1)),
    ];
    merge_chunk_bricks(&mut parts, [0, 0], |_| false);
    assert_eq!(
        parts,
        [
            part(54, 56, brick(2, 8)),
            part(56, 56, brick(8, 8)),
            part(0, 0, brick(8, 8)),
            part(0, 8, brick(8, 2)),
        ]
    );
}

#[test]
fn recut_a_rotated_run_but_keep_ties_and_protected_or_translucent_parts() {
    // At a signed chunk edge two 8×4 tiles can replace 4+8+4.
    let strip = |x, w| {
        part(
            x,
            -4,
            Parameters {
                direction: 1,
                height: Height::Quad,
                shape_type: Shape::Tile as u8,
                ..brick(4, w)
            },
        )
    };
    let original = vec![strip(-16, 4), strip(-12, 8), strip(-4, 4)];
    let pack = |p: &mut Vec<Placement>| repack_chunk_bricks(p, [0; 2], |_| false);
    let mut parts = original.clone();
    pack(&mut parts);
    assert_eq!(parts.len(), 2);
    assert_eq!(parts[0], strip(-16, 8));
    assert_eq!(parts[1].at, [-8, 0, -4]);
    assert_eq!(parts[1].brick_id, parts[0].brick_id);
    let mut reversed = original.clone();
    reversed.reverse();
    pack(&mut reversed);
    reversed.reverse();
    assert_eq!(reversed, parts);
    pack(&mut parts);
    assert_eq!(parts, reversed);

    let mut fixed = original.clone();
    repack_chunk_bricks(&mut fixed, [0; 2], |p| p.at[0] == -12);
    assert_eq!(fixed, original);
    repack_chunk_bricks(&mut fixed, [-8, 0], |_| false);
    assert_eq!(fixed, original);
    for p in &mut fixed {
        let mut id = BrickId::try_from(p.brick_id).unwrap().decode();
        id.opacity = 5;
        p.brick_id = BrickId::encode(id).unwrap().raw();
    }
    let glass = fixed.clone();
    pack(&mut fixed);
    assert_eq!(fixed, glass);

    let mut tie = vec![strip(-12, 6), strip(-6, 6)];
    let existing = tie.clone();
    pack(&mut tie);
    assert_eq!(tie, existing);
}

#[test]
fn changing_the_cut_must_leave_each_new_piece_seated() {
    // The two staggered rows each sit on the middle four studs. Either
    // 8+4 or 4+8 would leave the short end floating.
    let mut rows = vec![
        part(0, 0, brick(5, 1)),
        part(5, 0, brick(7, 1)),
        part(0, 1, brick(7, 1)),
        part(7, 1, brick(5, 1)),
    ];
    let mut base = part(4, 0, brick(4, 2));
    base.at[1] = -4;
    rows.push(base);
    let mut packed = rows.clone();
    repack_chunk_bricks(&mut packed, [0; 2], |_| false);
    assert_eq!(packed, rows);
    rows.pop();
    repack_chunk_bricks(&mut rows, [0; 2], |_| false);
    assert_eq!(rows.len(), 2);
}

#[test]
fn whole_cell_fallback_keeps_the_ends_of_a_strip_and_joins_elsewhere() {
    let source = [[2, 0, 1, 4], [0, 1, 2, 2], [30, 28, 1, 4], [31, 28, 1, 4]];
    let mut out = Vec::new();
    assert!(join_cells(source, |x, z, w, d| {
        out.push([x, z, w, d]);
        true
    }));
    assert_eq!(out, [[30, 28, 2, 4], [2, 0, 1, 4], [0, 1, 2, 2]]);
    for invalid in [[0, 1, 1, 1], [1, 1, 5, 1], [31, 31, 2, 1]] {
        assert!(!join_cells([source[1], invalid], |_, _, _, _| panic!()));
    }
}

#[test]
fn moving_seams_in_two_runs_keeps_a_neighboring_strip_whole() {
    // Cutting the two ten-stud runs in bands can also cut across the
    // separate 3×8 strip. Its two fragments must rejoin in the same pass.
    let mut parts = Vec::new();
    for x in [0, 11] {
        parts.push(part(x, 0, brick(1, 2)));
        parts.push(part(x + 1, 0, brick(8, 2)));
        parts.push(part(x + 9, 0, brick(1, 2)));
    }
    let strip = part(22, 1, brick(3, 8));
    parts.push(strip.clone());
    repack_chunk_bricks(&mut parts, [0; 2], |_| false);
    assert_eq!(parts.len(), 5);
    assert!(parts.contains(&strip));
    let once = parts.clone();
    repack_chunk_bricks(&mut parts, [0; 2], |_| false);
    assert_eq!(parts, once);
}
