use frustum_brick::{Brick, Dimensions, Height, Mesh, Shape};
use std::collections::{HashMap, HashSet};

// Check winding against every stored normal and compute signed volume in mm³.
fn volume(mesh: &Mesh) -> f64 {
    let len = mesh.positions.len();
    assert_eq!(len, 3 * mesh.triangle_count());
    assert_eq!(mesh.normals.len(), len);
    assert_eq!(mesh.uvs.len(), len);
    assert!(mesh.uvs.iter().flatten().all(|v| v.is_finite()));
    let mut total = 0.0;
    for (points, normals) in mesh.positions.chunks(3).zip(mesh.normals.chunks(3)) {
        let [a, b, c] = [0, 1, 2].map(|i| points[i].map(f64::from));
        let cross = [0, 1, 2].map(|i| {
            let j = (i + 1) % 3;
            let k = (i + 2) % 3;
            (b[j] - a[j]) * (c[k] - a[k]) - (c[j] - a[j]) * (b[k] - a[k])
        });
        let length = cross.iter().map(|n| n * n).sum::<f64>().sqrt();
        assert!(length > 0.0, "degenerate triangle");
        for i in 0..3 {
            total += a[i] * cross[i] / 6.0;
            for n in normals {
                assert!((f64::from(n[i]) - cross[i] / length).abs() < 1e-4);
            }
        }
    }
    assert!(total > 0.0, "inward-facing shell");
    total
}

fn check_closed(mesh: &Mesh) {
    // Weld identical coordinates, treating signed zeros as the same point.
    let mut vertices = HashSet::new();
    let mut edges = HashMap::new();
    for triangle in mesh.positions.chunks(3) {
        let ids = [0, 1, 2].map(|i| triangle[i].map(|v| if v == 0.0 { 0 } else { v.to_bits() }));
        vertices.extend(ids);
        for i in 0..3 {
            let (a, b) = (ids[i], ids[(i + 1) % 3]);
            let counts = edges.entry((a.min(b), a.max(b))).or_insert([0, 0]);
            counts[usize::from(a < b)] += 1;
        }
    }
    assert!(edges.values().all(|counts| *counts == [1, 1]));
    assert_eq!(vertices.len() + mesh.triangle_count(), edges.len() + 2);
}

fn check_modes(brick: &Brick, studs: usize, pockets: usize, compact: usize, print: usize) {
    let preview = brick.mesh().unwrap();
    let solid = brick.print_mesh().unwrap();
    assert_eq!(preview.slope, solid.slope);
    assert_eq!(preview.partial_pocket_count, solid.partial_pocket_count);
    if brick.shape != Shape::RoundBrick || !brick.dimensions.include_bottom_pockets {
        assert_eq!(solid.partial_pocket_count, 0);
    }
    let d = &brick.dimensions;
    let half = |n: u8| ((f64::from(n) * d.pitch - d.clearance) / 2.0) as f32;
    let (x, z) = (half(brick.studs_x), half(brick.studs_z));
    let body = match brick.height {
        Height::Full => 4.0 * d.pitch / 3.0,
        Height::Quad => d.pitch / 3.0,
    };
    let top = body + if studs > 0 { d.stud_height } else { 0.0 };
    for (mesh, triangles) in [(&preview, compact), (&solid, print)] {
        assert_eq!(mesh.triangle_count(), triangles);
        assert_eq!((mesh.stud_count, mesh.pocket_count), (studs, pockets));
        for (axis, bounds) in [(-x, x), (0.0, top as f32), (-z, z)]
            .into_iter()
            .enumerate()
        {
            let values = mesh.positions.iter().map(|p| p[axis]);
            let min = values.clone().reduce(f32::min).unwrap();
            let max = values.reduce(f32::max).unwrap();
            assert_eq!((min, max), bounds);
        }
    }
    assert!((volume(&preview) / volume(&solid) - 1.0).abs() < 1e-5);
    check_closed(&solid);
}

#[test]
fn all_shapes_have_matching_compact_and_print_volumes() {
    for (shape, studs, pockets, compact, print) in [
        (Shape::Brick, 8, 8, 220, 268),
        (Shape::Slope, 2, 8, 148, 176),
        (Shape::InnerCorner, 5, 8, 188, 226),
        (Shape::Tile, 0, 8, 116, 140),
        (Shape::ConvexCorner, 1, 8, 138, 162),
        (Shape::InvertedSlope, 8, 2, 148, 176),
        (Shape::ConvexInvertedSlope, 8, 1, 138, 162),
        (Shape::InvertedInnerCorner, 8, 5, 188, 226),
        (Shape::RidgeTile, 0, 8, 120, 144),
        (Shape::RoundBrick, 4, 4, 618, 618),
        (Shape::ArchBrick, 8, 0, 248, 272),
    ] {
        for height in [Height::Full, Height::Quad] {
            let brick = Brick {
                shape,
                height,
                ..Brick::new(2, 4)
            };
            check_modes(&brick, studs, pockets, compact, print);
        }
    }
}

#[test]
fn arch_brick_has_a_continuous_roof_between_two_feet() {
    let mut part = Brick {
        shape: Shape::ArchBrick,
        ..Brick::new(4, 1)
    };
    for (height, rise) in [(Height::Full, 10.0), (Height::Quad, 2.5)] {
        part.height = height;
        part.dimensions.include_bottom_pockets = true;
        check_modes(&part, 4, 2, 228, 240);
        let mesh = part.mesh().unwrap();
        assert!(mesh.slope.is_none());
        for z in [-4.9, 4.9] {
            assert!(mesh.positions.contains(&[0.0, rise, z]));
            for x in [-10.0, 10.0] {
                assert!(mesh.positions.contains(&[x, 0.0, z]));
            }
        }
        part.dimensions.include_bottom_pockets = false;
        check_modes(&part, 4, 0, 196, 208);
    }
    let arch = |n| Brick {
        shape: Shape::ArchBrick,
        ..Brick::new(n, n)
    };
    check_modes(&arch(1), 1, 0, 160, 160);
    check_modes(&arch(3), 9, 6, 344, 384);
    check_modes(&arch(32), 1024, 64, 13336, 17552);
}

#[test]
fn arch_clearance_uses_the_printed_segments() {
    let mut arch = Brick {
        shape: Shape::ArchBrick,
        ..Brick::new(20, 1)
    };
    assert!(!arch.arch_clears_stud(0));
    assert!(arch.arch_clears_stud(1));
    // At width 21 the stud tip fits the ideal ellipse but touches the mesh.
    arch.studs_x = 21;
    assert!(!arch.arch_clears_stud(1));
    assert!(!arch.arch_clears_stud(19));
    assert!(arch.arch_clears_stud(2));
    arch.studs_x = 5;
    arch.height = Height::Quad;
    for x in 0..5 {
        assert_eq!(arch.arch_clears_stud(x), x == 2);
    }
    // On a narrow opening the tip can clear even when the base is too wide.
    arch.studs_x = 1;
    arch.height = Height::Full;
    arch.dimensions.base_size = 6.0;
    assert!(!arch.arch_clears_stud(0));
    arch.dimensions.base_size = 4.8;
    assert!(arch.arch_clears_stud(0));
}

#[test]
fn round_brick_keeps_complete_square_profiles_inside_the_rim() {
    let mut part = Brick {
        shape: Shape::RoundBrick,
        ..Brick::new(3, 3)
    };
    for x in 0..3 {
        for z in 0..3 {
            assert_eq!(part.round_connector(x, z), x == 1 || z == 1);
        }
    }
    assert!(!part.round_connector(3, 1));
    check_modes(&part, 5, 5, 628, 628);
    let mesh = part.mesh().unwrap();
    assert!(mesh.slope.is_none());
    assert_eq!(mesh.partial_pocket_count, 4);
    assert_eq!(mesh.positions, part.print_mesh().unwrap().positions);
    part.dimensions.include_bottom_pockets = false;
    check_modes(&part, 5, 0, 366, 366);

    // On a single cell, widening just the pocket can exclude both features.
    let mut single = Brick {
        shape: Shape::RoundBrick,
        ..Brick::new(1, 1)
    };
    check_modes(&single, 1, 1, 284, 284);
    single.dimensions.pocket_base_size = 7.0;
    assert!(!single.round_connector(0, 0));
    check_modes(&single, 0, 0, 406, 406);
    assert_eq!(single.mesh().unwrap().partial_pocket_count, 1);
    single.dimensions.include_bottom_pockets = false;
    assert!(single.round_connector(0, 0));
    check_modes(&single, 1, 0, 270, 270);
}

#[test]
fn round_brick_partial_pockets_clear_studs_without_connecting() {
    let mut part = Brick {
        shape: Shape::RoundBrick,
        ..Brick::new(2, 2)
    };
    for height in [Height::Full, Height::Quad] {
        part.height = height;
        part.dimensions.include_bottom_pockets = true;
        let mesh = part.print_mesh().unwrap();
        assert_eq!((mesh.stud_count, mesh.pocket_count), (0, 0));
        assert_eq!(mesh.partial_pocket_count, 4);
        assert!(!part.round_connector(0, 0));
        let depth = part.dimensions.stud_height as f32;
        // Each recess opens through the curved wall and reaches the stud tips.
        for sx in [-1.0, 1.0] {
            for sz in [-1.0, 1.0] {
                assert!(mesh.positions.iter().any(|&[x, y, z]| {
                    y == depth && sx * x > 0.0 && sz * z > 0.0 && x.hypot(z) > 9.8
                }));
            }
        }
        part.dimensions.include_bottom_pockets = false;
        check_modes(&part, 0, 0, 256, 256);
        let solid = part.print_mesh().unwrap();
        assert!(volume(&mesh) < volume(&solid));
        assert!(solid.positions.iter().all(|p| p[1] != depth));
    }
}

#[test]
fn round_brick_cutouts_weld_at_rim_facets_and_row_seams() {
    // At 7 × 25 a shared cut rounds to an f32 midpoint. At a decimal
    // pitch the cell edges must also coincide with the stored rim vertices.
    let standard = Dimensions::default();
    let decimal = Dimensions {
        pitch: 9.8,
        clearance: 0.35,
        base_size: 6.6,
        pocket_base_size: 6.52,
        ..standard
    };
    for (x, z, dimensions) in [(7, 25, standard), (3, 21, decimal)] {
        let part = Brick {
            shape: Shape::RoundBrick,
            dimensions,
            ..Brick::new(x, z)
        };
        let mesh = part.print_mesh().unwrap();
        check_closed(&mesh);
        for (face, normals) in mesh.positions.chunks(3).zip(mesh.normals.chunks(3)) {
            if face.iter().all(|p| p[1] == 0.0) {
                assert!(normals[0][1] < 0.0);
            }
        }
    }
}

#[test]
fn round_brick_handles_empty_grids_and_ellipses() {
    for (x, z, count, partial, triangles) in [
        (1, 2, 0, 2, 422),
        (2, 1, 0, 2, 422),
        (2, 2, 0, 4, 456),
        (1, 32, 22, 10, 2164),
        (32, 1, 22, 10, 1820),
        (32, 32, 764, 76, 28774),
    ] {
        let part = Brick {
            shape: Shape::RoundBrick,
            ..Brick::new(x, z)
        };
        check_modes(&part, count, count, triangles, triangles);
        assert_eq!(part.mesh().unwrap().partial_pocket_count, partial);
    }
}

#[test]
fn narrow_corners_and_grid_limits() {
    for (x, z) in [(1, 5), (5, 1)] {
        let mut part = Brick::new(x, z);
        part.shape = Shape::InnerCorner;
        check_modes(&part, 1, 5, 95, 112);
        part.shape = Shape::InvertedInnerCorner;
        check_modes(&part, 5, 1, 95, 112);
        part.shape = Shape::ConvexCorner;
        check_modes(&part, 0, 5, 78, 94);
        part.shape = Shape::ConvexInvertedSlope;
        check_modes(&part, 5, 0, 78, 94);
    }
    check_modes(&Brick::new(1, 1), 1, 1, 44, 44);
    check_modes(&Brick::new(32, 32), 1024, 1024, 24844, 32780);
    let corner = |n| Brick {
        shape: Shape::InvertedInnerCorner,
        ..Brick::new(n, n)
    };
    check_modes(&corner(1), 1, 0, 28, 28);
    check_modes(&corner(32), 1024, 63, 13196, 17410);
    let ridge = |n| Brick {
        shape: Shape::RidgeTile,
        ..Brick::new(n, n)
    };
    check_modes(&ridge(1), 0, 1, 32, 32);
    check_modes(&ridge(32), 0, 1024, 12432, 16400);
}

#[test]
fn ridge_tile_has_a_centred_peak_and_matching_eaves() {
    let drop = 19.9 * 25_f64.to_radians().tan();
    for (height, h, toe) in [
        (Height::Full, 40.0 / 3.0, 40.0 / 3.0 - drop),
        (Height::Quad, 10.0 / 3.0, 2.6),
    ] {
        let mut part = Brick {
            shape: Shape::RidgeTile,
            height,
            ..Brick::new(3, 3)
        };
        check_modes(&part, 0, 9, 136, 160);
        let mesh = part.mesh().unwrap();
        let slope = mesh.slope.unwrap();
        assert!(slope.x.is_none() && !slope.inverted && !slope.convex);
        assert_eq!((slope.z.ridge, slope.z.run), (0.0, 14.9));
        assert!((slope.toe - toe).abs() < 1e-10);
        assert!((slope.z.grade - (h - toe) / 14.9).abs() < 1e-10);
        for x in [-14.9, 14.9] {
            assert!(mesh.positions.contains(&[x, h as f32, 0.0]));
            for z in [-14.9, 14.9] {
                assert!(mesh.positions.contains(&[x, toe as f32, z]));
            }
        }
        part.dimensions.include_bottom_pockets = false;
        check_modes(&part, 0, 0, 16, 16);
        let plain = part.mesh().unwrap().slope.unwrap();
        assert!((plain.toe - (h - drop * h / (40.0 / 3.0))).abs() < 1e-10);
    }
}

#[test]
fn inverted_inner_corner_lifts_only_the_front_left_corner() {
    let mut part = Brick {
        shape: Shape::InvertedInnerCorner,
        ..Brick::new(2, 2)
    };
    for (height, h) in [(Height::Full, 40.0 / 3.0), (Height::Quad, 10.0 / 3.0)] {
        part.height = height;
        part.dimensions.include_bottom_pockets = true;
        check_modes(&part, 4, 3, 116, 130);
        let mesh = part.mesh().unwrap();
        let slope = mesh.slope.unwrap();
        assert!(slope.inverted && !slope.convex);
        assert_eq!(slope.x, Some(slope.z));
        let rise = 19.9 * 25_f64.to_radians().tan() * h / (40.0 / 3.0);
        assert!((slope.toe - (h - rise)).abs() < 1e-10);
        assert!(mesh.positions.contains(&[-9.9, rise as f32, -9.9]));
        // Check a corner of each square opening on the level underside.
        for x in [-5.0, 5.0] {
            for z in [-5.0, 5.0] {
                let corner = [x - 3.375, 0.0, z - 3.375];
                assert_eq!(mesh.positions.contains(&corner), x > 0.0 || z > 0.0);
            }
        }
        part.dimensions.include_bottom_pockets = false;
        check_modes(&part, 4, 0, 74, 82);
        assert_eq!(part.mesh().unwrap().slope, Some(slope));
    }
}

#[test]
fn clockwise_turns_rotate_positions_and_normals() {
    let mut part = Brick {
        shape: Shape::Slope,
        ..Brick::new(4, 3)
    };
    let mut previous = part.mesh().unwrap();
    let toe = 40.0 / 3.0 - 19.9 * 25_f64.to_radians().tan();
    assert!(previous.positions.contains(&[-19.9, toe as f32, -14.9]));
    for direction in [1, 2, 3, 0] {
        part.direction = direction;
        let next = part.mesh().unwrap();
        for (before, after) in [
            (&previous.positions, &next.positions),
            (&previous.normals, &next.normals),
        ] {
            assert_eq!(before.len(), after.len());
            for (&[x, y, z], &turned) in before.iter().zip(after) {
                assert_eq!(turned, [-z, y, x]);
            }
        }
        previous = next;
    }
}

#[test]
fn custom_quad_preserves_pitch_clearance_and_stud_height_without_pockets() {
    let part = Brick {
        height: Height::Quad,
        dimensions: Dimensions {
            pitch: 12.0,
            clearance: 0.4,
            stud_height: 3.0,
            angle_degrees: 0.0,
            base_size: 8.0,
            include_bottom_pockets: false,
            ..Dimensions::default()
        },
        ..Brick::new(3, 2)
    };
    check_modes(&part, 6, 0, 92, 108);
    let mesh = part.mesh().unwrap();
    for corner in [[-17.8, 0.0, -11.8], [17.8, 4.0, 11.8], [16.0, 7.0, 10.0]] {
        assert!(mesh.positions.contains(&corner));
    }
}
