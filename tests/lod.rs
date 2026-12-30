use frustum_brick::{Brick, Height, Lod, Mesh, Shape};

fn check_shell(part: &Brick, mesh: &Mesh) {
    assert_eq!(
        mesh.stud_count + mesh.pocket_count + mesh.partial_pocket_count,
        0
    );
    assert_eq!(mesh.positions.len(), mesh.normals.len());
    assert_eq!(mesh.positions.len(), mesh.uvs.len());
    assert!(mesh.uvs.iter().flatten().all(|v| v.is_finite()));
    assert!(mesh.colors.is_empty());
    let d = part.dimensions;
    let half = |n: u8| (f64::from(n) * d.pitch - d.clearance) as f32 / 2.0;
    let (x, z) = (half(part.studs_x), half(part.studs_z));
    let courses = if part.height == Height::Full {
        4.0
    } else {
        1.0
    };
    let h = (d.pitch * courses / 3.0) as f32;
    for (i, bounds) in [(-x, x), (0., h), (-z, z)].into_iter().enumerate() {
        let values = mesh.positions.iter().map(|p| p[i]);
        let min = values.clone().reduce(f32::min).unwrap();
        let max = values.reduce(f32::max).unwrap();
        assert_eq!((min, max), bounds, "{part:?}");
    }
    // Dropping pockets must not lower the toe of a Quad slope.
    if let Some(slope) = mesh.slope {
        let toe = if slope.inverted {
            h - slope.toe as f32
        } else {
            slope.toe as f32
        };
        assert!(mesh
            .positions
            .iter()
            .any(|&[u, y, v]| u == -x && v == -z && (y - toe).abs() < 1e-5));
    }

    for (face, normals) in mesh.positions.chunks(3).zip(mesh.normals.chunks(3)) {
        let [a, b, c] = [face[0], face[1], face[2]];
        let cross = [0, 1, 2].map(|i| {
            let j = (i + 1) % 3;
            let k = (i + 2) % 3;
            (b[j] - a[j]) * (c[k] - a[k]) - (c[j] - a[j]) * (b[k] - a[k])
        });
        for normal in normals {
            let dot = (0..3).map(|i| normal[i] * cross[i]).sum::<f32>();
            assert!(
                dot > 0.0,
                "degenerate triangle or reversed winding {face:?}"
            );
        }
    }
}

#[test]
fn display_levels_keep_the_body_and_omit_connectors() {
    for shape in (0..=10).map(|code| Shape::try_from(code).unwrap()) {
        for height in [Height::Full, Height::Quad] {
            for (x, z) in [(1, 1), (1, 32), (32, 1), (4, 3)] {
                let part = Brick {
                    shape,
                    height,
                    ..Brick::new(x, z)
                };
                let original = part.mesh().unwrap();
                let full = part.mesh_lod(Lod::Full).unwrap();
                assert_eq!(full.positions, original.positions);
                assert_eq!(full.normals, original.normals);
                assert_eq!(full.uvs, original.uvs);
                let mut count = full.triangle_count();
                for lod in [Lod::Medium, Lod::Low] {
                    let mesh = part.mesh_lod(lod).unwrap();
                    check_shell(&part, &mesh);
                    assert!(mesh.triangle_count() <= count);
                    count = mesh.triangle_count();
                    assert_eq!(mesh.slope, original.slope);
                }
            }
        }
    }
}

#[test]
fn display_levels_respect_custom_dimensions_without_pockets() {
    let mut part = Brick::new(4, 3);
    part.dimensions.pitch = 12.;
    part.dimensions.clearance = 0.4;
    part.dimensions.include_bottom_pockets = false;
    for shape in [Shape::InnerCorner, Shape::ArchBrick, Shape::RoundBrick] {
        part.shape = shape;
        for lod in [Lod::Medium, Lod::Low] {
            check_shell(&part, &part.mesh_lod(lod).unwrap());
        }
    }
}

#[test]
fn distant_curves_reduce_facets_but_keep_the_opening_and_ellipse() {
    let mut part = Brick::new(4, 1);
    for (lod, sides, arch_triangles) in [(Lod::Medium, 16, 48), (Lod::Low, 8, 32)] {
        part.shape = Shape::RoundBrick;
        let round = part.mesh_lod(lod).unwrap();
        // Two triangles per side, and a fan of n - 2 on each cap.
        assert_eq!(round.triangle_count(), 4 * sides - 4);
        for &[x, _, z] in &round.positions {
            assert!(((x / 19.9).hypot(z / 4.9) - 1.).abs() < 1e-6);
        }

        part.shape = Shape::ArchBrick;
        let arch = part.mesh_lod(lod).unwrap();
        assert_eq!(arch.triangle_count(), arch_triangles);
        for z in [-4.9, 4.9] {
            for p in [[-10., 0., z], [0., 10., z], [10., 0., z]] {
                assert!(arch.positions.contains(&p));
            }
        }
    }
}

#[test]
fn simplified_parts_rotate_with_their_normals() {
    let mut part = Brick::new(5, 2);
    part.shape = Shape::InvertedInnerCorner;
    for lod in [Lod::Medium, Lod::Low] {
        let mut previous = part.mesh_lod(lod).unwrap();
        for direction in [1, 2, 3, 0] {
            part.direction = direction;
            let next = part.mesh_lod(lod).unwrap();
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
}

#[test]
fn omitted_connectors_still_validate() {
    let mut stud = Brick::default();
    stud.dimensions.base_size = 10.;
    let mut pocket = Brick::default();
    pocket.dimensions.pocket_base_size = 10.;
    for part in [Brick::new(0, 4), stud, pocket] {
        let error = part.mesh().unwrap_err();
        for lod in [Lod::Full, Lod::Medium, Lod::Low] {
            assert_eq!(part.mesh_lod(lod).unwrap_err(), error);
        }
    }
}
