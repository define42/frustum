use super::{vertices, Vertex};
use frustum_brick::{Brick, Shape};

#[test]
fn static_figure_paint_is_linear_and_separate_from_rim_distances() {
    let mut triangle = [0.; 19];
    triangle[0] = 1.5;
    triangle[4] = 1.;
    triangle[18] = 0xff8000 as f32;
    let mut shirt = triangle;
    shirt[18] = -1.;
    let mesh = super::painted_vertices(&[triangle, shirt].concat());
    assert_eq!(mesh.len(), 6);
    assert_eq!(mesh[0].position, [1.5, 0., 0.]);
    assert_eq!(mesh[0].normal, [0., 1., 0.]);
    for v in &mesh[..3] {
        let [red, green, blue, marker] = v.edges;
        assert_eq!((red, blue), (i16::MAX, 0));
        assert!((f32::from(green) / 32767. - 0.21586).abs() < 0.00002);
        assert!((-511..0).contains(&marker));
    }
    assert!(mesh[3..].iter().all(|v| v.edges == [i16::MAX; 4]));
}

// Mirror frustum-world's read_mesh: compact triangles in stud units.
fn design(shape: Shape, direction: u8) -> Vec<Vertex> {
    let mut brick = Brick {
        shape,
        direction,
        ..Brick::new(2, 4)
    };
    brick.dimensions.include_bottom_pockets = false;
    let mesh = brick.mesh().unwrap();
    let (cx, cz) = if direction.is_multiple_of(2) {
        (1., 2.)
    } else {
        (2., 1.)
    };
    let data: Vec<_> = mesh
        .positions
        .into_iter()
        .zip(mesh.normals)
        .flat_map(|([x, y, z], [nx, ny, nz])| [x / 10. + cx, y / 10., z / 10. + cz, nx, ny, nz])
        .collect();
    let result = vertices(&data);
    assert_eq!(result.len() * 6, data.len());
    for (v, input) in result.iter().zip(data.as_chunks::<6>().0) {
        assert_eq!(v.position, input[..3]);
        assert_eq!(v.normal, input[3..]);
    }
    result
}

fn edges(mesh: &[Vertex]) -> impl Iterator<Item = (Vertex, Vertex)> + '_ {
    mesh.as_chunks::<3>()
        .0
        .iter()
        .flat_map(|&[a, b, c]| [(a, b), (b, c), (c, a)])
}

fn rim(a: Vertex, b: Vertex) -> bool {
    (0..4).any(|i| a.edges[i] == 0 && b.edges[i] == 0)
}

#[test]
fn walls_and_square_stud_caps_have_four_rims_and_no_diagonal() {
    let mesh = design(Shape::Brick, 0);
    let mut caps = 0;
    let mut bases = 0;
    for (a, b) in edges(&mesh) {
        let y = a.normal[1];
        if y == 0. || (y == 1. && a.position[1] > 1.4) {
            assert_eq!(a.edges.iter().filter(|&&d| d == 0).count(), 2);
            let aligned = (0..3).filter(|&i| a.position[i] == b.position[i]).count() == 2;
            assert_eq!(rim(a, b), aligned);
            caps += usize::from(y == 1. && aligned);
        } else if (0.1..0.9).contains(&y) && a.position[1] == b.position[1] {
            // Each tapered side has a convex lip and a recessed foot.
            if a.position[1] > 1.4 {
                assert!(rim(a, b));
            } else {
                assert!((0..4).any(|i| a.edges[i] < 0 && a.edges[i] == b.edges[i]));
                bases += 1;
            }
        }
    }
    assert_eq!((caps, bases), (32, 32));
    for v in mesh.iter().filter(|v| (0.1..0.9).contains(&v.normal[1])) {
        // Both triangles of a tapered side need the same four rims.
        assert!(!v.edges.contains(&i16::MAX));
        assert_eq!(v.edges.iter().filter(|&&d| d < 0).count(), 1);
    }
}

#[test]
fn compact_deck_marks_the_perimeter_across_t_junctions() {
    let mesh = design(Shape::Brick, 0);
    let mut length = 0.;
    for (a, b) in edges(&mesh) {
        if a.normal[1] != 1. || a.position[1] > 1.4 {
            continue;
        }
        let outside = [(0, 2.), (2, 4.)].into_iter().any(|(axis, size)| {
            let x = a.position[axis];
            x == b.position[axis] && (x < 0.02 || x > size - 0.02)
        });
        assert_eq!(rim(a, b), outside);
        if outside {
            length += (a.position[0] - b.position[0]).abs() + (a.position[2] - b.position[2]).abs();
        }
    }
    assert!((length - 2. * (1.98 + 3.98)).abs() < 1e-4);
}

#[test]
fn rotated_slope_and_round_wall_skip_internal_facets() {
    let slope = design(Shape::Slope, 1);
    let inclined = edges(&slope).filter(|(v, _)| (0.5..1.).contains(&v.normal[1]));
    assert_eq!(inclined.filter(|&(a, b)| rim(a, b)).count(), 4);
    let round = design(Shape::RoundBrick, 0);
    let mut sides = edges(&round).filter(|(v, _)| v.normal[1] == 0.).peekable();
    assert!(sides.peek().is_some());
    for (a, b) in sides {
        assert_eq!(rim(a, b), a.position[1] == b.position[1]);
    }
}

#[test]
fn keep_ridges_and_valleys_on_both_inclined_faces() {
    for shape in [
        Shape::ConvexCorner,
        Shape::ConvexInvertedSlope,
        Shape::InnerCorner,
        Shape::InvertedInnerCorner,
    ] {
        let convex = matches!(shape, Shape::ConvexCorner | Shape::ConvexInvertedSlope);
        let mesh = design(shape, 3);
        // The ridge or valley runs from the rotated low corner to the high deck.
        let mut joins = 0;
        for (a, b) in edges(&mesh) {
            if [a, b]
                .iter()
                .any(|v| v.position[0] < 0.02 && v.position[2] > 1.98)
                && (0..3).all(|i| a.position[i] != b.position[i])
            {
                assert_eq!(rim(a, b), convex, "{shape:?}");
                assert_eq!(
                    (0..4).any(|i| a.edges[i] < 0 && a.edges[i] == b.edges[i]),
                    !convex
                );
                joins += 1;
            }
        }
        assert_eq!(joins, 2, "{shape:?}");
    }
}

#[test]
fn tile_arch_and_roof_edges_survive_rotation() {
    for shape in [
        Shape::Tile,
        Shape::ArchBrick,
        Shape::RidgeTile,
        Shape::InvertedSlope,
    ] {
        let mesh = design(shape, 1);
        let mut walls = 0;
        for (a, b) in edges(&mesh) {
            // The broad vertical sides span the local Z dimension of 4 studs.
            if a.normal[2].abs() == 1.
                && (a.position[0] - b.position[0]).abs() > 3.9
                && a.position[1] == b.position[1]
            {
                assert!(rim(a, b), "{shape:?}");
                walls += 1;
            }
        }
        assert!(walls >= 2, "{shape:?}");
    }
}

#[test]
fn hardware_keeps_its_paint_without_changing_the_instance_colour() {
    let mut data = [0.; 38];
    data[18] = -1.;
    data[19] = 3.34;
    data[37] = 0xff0000 as f32;
    let v = super::painted_vertices(&data);
    assert_eq!(v[0].edges, [i16::MAX; 4]);
    assert_eq!(v[3].position[0], 3.34);
    assert_eq!(v[5].edges, [i16::MAX, 0, 0, -256]);
}

#[test]
fn terrain_deck_keeps_studs_and_bevels_without_extending_into_a_cave() {
    for height in [frustum_brick::Height::Full, frustum_brick::Height::Quad] {
        let mut brick = Brick::new(8, 8);
        brick.height = height;
        brick.dimensions.include_bottom_pockets = false;
        let mesh = brick.mesh().unwrap();
        let data: Vec<_> = mesh
            .positions
            .into_iter()
            .zip(mesh.normals)
            .flat_map(|([x, y, z], [nx, ny, nz])| [x / 10. + 4., y / 10., z / 10. + 4., nx, ny, nz])
            .collect();
        let body = vertices(&data);
        let deck = super::terrain_deck(&body);
        assert!(deck.len() < body.len());
        assert!(deck
            .iter()
            .all(|v| v.position[1] >= 0. && v.normal[1] >= 0.));
        assert!(deck
            .iter()
            .any(|v| v.position == [0., 0., 0.] && v.edges != [i16::MAX; 4]));
        assert!(deck.iter().any(|v| v.position == [8., 0., 8.]));
        assert!(deck.iter().any(|v| v.position[1] > 0.2));
    }
}
