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
    check_closed_with_openings(mesh, 0)
}

fn check_closed_with_openings(mesh: &Mesh, openings: usize) {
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
    assert_eq!(
        vertices.len() + mesh.triangle_count() + 2 * openings,
        edges.len() + 2
    );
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

fn stud_tips(brick: &Brick, mesh: &Mesh) -> HashSet<(i32, i32)> {
    let d = brick.dimensions;
    let tip = f64::from(brick.height_layers()) * d.pitch / 3. + d.stud_height;
    let (width, depth) = if brick.direction.is_multiple_of(2) {
        (brick.studs_x, brick.studs_z)
    } else {
        (brick.studs_z, brick.studs_x)
    };
    // Map centred mesh coordinates in millimetres back to grid cells.
    let cell = |v: f32, n: u8| (f64::from(v) / d.pitch + f64::from(n) / 2.).floor() as i32;
    mesh.positions
        .iter()
        .filter(|p| (f64::from(p[1]) - tip).abs() < 1e-4)
        .map(|&[x, _, z]| (cell(x, width), cell(z, depth)))
        .collect()
}

#[test]
fn stud_cells_match_rotated_mesh_tips() {
    for code in 0..=Shape::Door as u8 {
        let shape = Shape::try_from(code).unwrap();
        for (w, d) in [(1, 1), (4, 1), (1, 3), (3, 4)] {
            if shape == Shape::Door && (w, d) != (4, 1) {
                continue;
            }
            for direction in 0..4 {
                let brick = Brick {
                    shape,
                    direction,
                    ..Brick::new(w, d)
                };
                let mesh = brick.mesh().unwrap();
                let tips = stud_tips(&brick, &mesh);
                assert_eq!(tips.len(), mesh.stud_count);
                for x in 0..w {
                    for z in 0..d {
                        let turned = brick.rotate_cell(i32::from(x), i32::from(z));
                        assert_eq!(
                            brick.has_stud(x, z),
                            tips.contains(&turned),
                            "{shape:?} {w}×{d} turn {direction}, cell {x},{z}"
                        );
                    }
                }
                assert!(!brick.has_stud(w, 0) && !brick.has_stud(0, d));
            }
        }
    }
}

#[test]
fn hidden_studs_close_the_deck_without_changing_pockets_or_silhouette() {
    for code in 0..=Shape::ArchBrick as u8 {
        for direction in 0..4 {
            let brick = Brick {
                shape: Shape::try_from(code).unwrap(),
                height: Height::Quad,
                direction,
                ..Brick::new(4, 3)
            };
            let full = brick.mesh().unwrap();
            let d = brick.dimensions;
            let h = (d.pitch / 3.) as f32;
            let body = |mesh: &Mesh| {
                mesh.positions
                    .as_chunks::<3>()
                    .0
                    .iter()
                    .copied()
                    .filter(|tri| tri.iter().any(|p| p[1] < h))
                    .collect::<Vec<_>>()
            };
            let base = d.base_size;
            let tip = base - 2. * d.stud_height * d.angle_degrees.to_radians().tan();
            let stud_volume = d.stud_height * (base * base + base * tip + tip * tip) / 3.;
            for mask in [&[][..], &[0b1010, 0b0101], &[u32::MAX; 32]] {
                let mesh = brick.mesh_with_hidden_studs(mask).unwrap();
                let mut expected = stud_tips(&brick, &full);
                expected
                    .retain(|&(x, z)| mask.get(z as usize).is_none_or(|row| row & (1 << x) == 0));
                assert_eq!(stud_tips(&brick, &mesh), expected);
                assert_eq!(mesh.stud_count, expected.len());
                assert_eq!(mesh.pocket_count, full.pocket_count);
                assert_eq!(mesh.partial_pocket_count, full.partial_pocket_count);
                assert_eq!(mesh.slope, full.slope);
                assert_eq!(body(&mesh), body(&full));
                let removed = full.stud_count - mesh.stud_count;
                if removed == 0 {
                    assert_eq!(mesh.positions, full.positions);
                    assert_eq!(mesh.normals, full.normals);
                    assert_eq!(mesh.uvs, full.uvs);
                } else {
                    assert!(mesh.triangle_count() < full.triangle_count());
                    // A missing cap, overlap or reversed face changes the signed volume.
                    let expected_volume = volume(&full) - removed as f64 * stud_volume;
                    assert!(
                        (volume(&mesh) / expected_volume - 1.).abs() < 1e-5,
                        "{brick:?}"
                    );
                }
            }
        }
    }
}

#[test]
fn sparse_decks_merge_flat_strips_up_to_the_last_bit_of_the_last_row() {
    let mut part = Brick::new(32, 32);
    part.dimensions.include_bottom_pockets = false;
    let mut mask = [u32::MAX; 32];
    for direction in 0..4 {
        part.direction = direction;
        assert_eq!(
            part.mesh_with_hidden_studs(&mask).unwrap().triangle_count(),
            12
        );
        mask[31] = !(1 << 31);
        let sparse = part.mesh_with_hidden_studs(&mask).unwrap();
        assert_eq!(stud_tips(&part, &sparse), HashSet::from([(31, 31)]));
        assert_eq!(sparse.stud_count, 1);
        assert_eq!(sparse.triangle_count(), 28); // Four deck patches, a stud, walls and base.
        mask[31] = u32::MAX;
        // One exposed row needs the same number of strips in every orientation.
        let row = part.mesh_with_hidden_studs(&mask[..31]).unwrap();
        assert_eq!(row.triangle_count(), 28 + 31 * 12);
    }
    part.dimensions.base_size = 10.;
    assert_eq!(
        part.mesh_with_hidden_studs(&mask).unwrap_err(),
        part.mesh().unwrap_err()
    );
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

#[test]
fn handle_palette_colors_all_door_hardware_on_both_faces() {
    use frustum_brick::{id::HANDLE_COLORS, Error, Lod, DOOR_DESIGNS};
    assert_eq!(HANDLE_COLORS[0], 0xffb32e);
    for design in 0..DOOR_DESIGNS.len() {
        let mut door = Brick {
            shape: Shape::Door,
            door_design: design as u8,
            ..Brick::new(4, 1)
        };
        for lod in [Lod::Full, Lod::Medium, Lod::Low] {
            door.handle_color = 0;
            let brass = door.mesh_lod(lod).unwrap();
            // Locate the hardware on the brass reference mesh before comparing
            // colours. A palette colour can also occur on unrelated features.
            let mut rim = [0; 2];
            let mut face = [0; 2];
            let mut badge = [0; 2];
            let mut frames = [0; 2];
            let mut brace = [0; 2];
            let mut porthole = [0; 2];
            for (i, &color) in brass.colors.iter().enumerate() {
                let [x, y, z] = brass.positions[i * 3];
                let side = usize::from(z < 0.);
                match color {
                    Some(0xffc653) => face[side] += 1,
                    Some(0xffb32e) if design == 1 && !(30.0..38.0).contains(&y) => {
                        frames[side] += 1
                    }
                    Some(0xffb32e) if design == 1 && x.abs() < 6. => badge[side] += 1, // Mail slot
                    Some(0xffb32e) if design == 2 && x < 13. => frames[side] += 1,
                    Some(0xffb32e) if design == 3 && y < 8. => badge[side] += 1, // Bottom stripe
                    Some(0xffb32e) if design == 3 && y > 37.5 => porthole[side] += 1,
                    Some(0xffb32e) if design == 4 && y > 38. => frames[side] += 1,
                    Some(0xffb32e) if design == 4 && y < 30. => brace[side] += 1,
                    Some(0xffb32e) => {
                        assert!(x > 10. && (30.0..38.0).contains(&y));
                        rim[side] += 1;
                    }
                    _ => {}
                }
            }
            let has_badge = lod == Lod::Full && matches!(design, 1 | 3);
            assert_eq!(badge, if has_badge { [10; 2] } else { [0; 2] });
            // Each raised rectangle has three bands, reduced to one at distance.
            let rectangle = if lod == Lod::Full { 24 } else { 8 };
            let frame_triangles = match design {
                1 if lod == Lod::Full => 4 * rectangle,
                2 => 6 * rectangle,
                4 => {
                    let arch = match lod {
                        Lod::Full => 2 * 18 * 2,
                        Lod::Medium => 6 * 2,
                        Lod::Low => 4 * 2,
                    };
                    2 * (rectangle + arch)
                }
                _ => 0,
            };
            assert_eq!(frames, [frame_triangles; 2]);
            let has_brace = design == 4 && lod == Lod::Full;
            assert_eq!(brace, if has_brace { [32; 2] } else { [0; 2] });
            assert_eq!(porthole[0] > 0, design == 3);
            assert_eq!(porthole[0], porthole[1]);
            assert_eq!(rim, if lod == Lod::Low { [0; 2] } else { [8; 2] });
            assert_eq!(face, if lod == Lod::Low { [0; 2] } else { [2; 2] });

            for (index, &rgb) in HANDLE_COLORS.iter().enumerate().skip(1) {
                door.handle_color = index as u8;
                let mesh = door.mesh_lod(lod).unwrap();
                assert_eq!(mesh.positions, brass.positions);
                assert_eq!(mesh.colors.len(), brass.colors.len());
                for (&old, &new) in brass.colors.iter().zip(&mesh.colors) {
                    let expected = match old {
                        Some(0xffb32e | 0xffc653) => Some(rgb),
                        other => other,
                    };
                    assert_eq!(new, expected);
                }
            }
        }
        door.handle_color = 32;
        assert!(matches!(door.mesh(), Err(Error::InvalidDoor)));
    }
}

#[test]
fn door_meshes_are_closed_and_keep_every_opening_at_distance() {
    use frustum_brick::{architecture::Piece, Lod, DOOR_DESIGNS, DOOR_HEIGHT, DOOR_INSET};
    let openings = [1, 0, 6, 1, 4];
    assert_eq!(DOOR_DESIGNS.len(), openings.len());
    for (design, holes) in openings.into_iter().enumerate() {
        let mut door = Brick {
            shape: Shape::Door,
            door_design: design as u8,
            ..Brick::new(4, 1)
        };
        let printed = door.print_mesh().unwrap();
        assert_eq!(door.height_layers(), DOOR_HEIGHT);
        assert!(printed.colors.contains(&None));
        assert!(printed.colors.contains(&Some(0xffb32e)));
        assert_eq!(door.mesh().unwrap().positions, printed.positions);
        let mut stl = Vec::new();
        door.write_stl(&mut stl).unwrap();
        assert_eq!(stl.len(), 84 + 50 * printed.triangle_count());
        let mut count = usize::MAX;
        for lod in [Lod::Full, Lod::Medium, Lod::Low] {
            door.direction = 0;
            let mesh = door.mesh_lod(lod).unwrap();
            assert!(mesh.triangle_count() < count);
            count = mesh.triangle_count();
            assert_eq!(mesh.colors.len(), count);
            assert_eq!((mesh.stud_count, mesh.pocket_count), (0, 0));
            assert!(volume(&mesh) > 0.);
            check_closed_with_openings(&mesh, holes);
            for &[x, y, z] in &mesh.positions {
                let [x, y, z] = [x, y, z].map(|t| f64::from(t) / door.dimensions.pitch);
                assert!(y > 1. / 3. && y < DOOR_HEIGHT as f64 / 3.);
                assert!(z.abs() <= 0.131);
                // Sweep the leaf around its vertical axis. Neither hinge-side
                // corners nor the far edge can project into the next part.
                let dx = x + 2. - DOOR_INSET;
                let radius = dx.hypot(z);
                assert!(if dx < 0. {
                    radius < DOOR_INSET
                } else {
                    radius < 4. - DOOR_INSET
                });
            }
            for direction in 1..=3 {
                door.direction = direction;
                let turned = door.mesh_lod(lod).unwrap();
                let footprint = Piece::new([0; 3], door).footprint();
                assert_eq!(footprint, if direction % 2 == 0 { [4, 1] } else { [1, 4] });
                for (p, q) in mesh.positions.iter().zip(&turned.positions) {
                    let mut expected = *p;
                    for _ in 0..direction {
                        let [x, y, z] = expected;
                        expected = [-z, y, x];
                    }
                    assert_eq!(*q, expected);
                }
            }
        }
    }
}
