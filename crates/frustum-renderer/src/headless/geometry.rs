use crate::fabric::rgb;
use bytemuck::{Pod, Zeroable};
use glam::Vec3;
use std::time::Instant;

#[derive(Clone, Copy)]
pub struct View {
    /// World XZ coordinates of the local origin in studs.
    pub origin: [f64; 2],
    pub eye: [f32; 3],
    pub target: [f32; 3],
    /// Vertical field of view in radians, or None for orthographic projection.
    pub vertical_fov: Option<f32>,
    pub pixels_per_stud: f32,
    pub width: u32,
    pub height: u32,
}

#[derive(Clone, Copy)]
pub struct Triangle {
    pub points: [[f32; 3]; 3],
    pub normal: [f32; 3],
    pub rgb: u32,
    /// 0 for detailed meshes, 1 for columns, 2 for boxes, 3 for studded plates.
    /// Live terrain walls use 8 plus the number of Quad layers in the stack.
    pub kind: u32,
    /// Plastic finish or packed material. Translucent triangles come last.
    pub finish: f32,
}

#[repr(C)]
#[derive(Clone, Copy, Debug, Pod, Zeroable)]
pub(super) struct PaintedVertex {
    pub position: [f32; 3],
    pub normal: [f32; 3],
    pub edges: [i16; 4],
    pub paint: [f32; 3],
    pub material: f32,
}

const _: () = assert!(size_of::<PaintedVertex>() == 48);

// Transparent faces blend over the existing picture without writing depth.
// Order their centres along the camera axis, farthest first. Keep each
// triangle intact and leave the opaque portion of the buffer untouched.
pub(super) fn sort_transparent(vertices: &mut [PaintedVertex], back: Vec3) -> usize {
    let opaque = vertices.partition_point(|v| !crate::is_transparent(v.material));
    let depth = |[a, b, c]: &[PaintedVertex; 3]| {
        back.dot(Vec3::from(a.position) + Vec3::from(b.position) + Vec3::from(c.position))
    };
    vertices[opaque..]
        .as_chunks_mut::<3>()
        .0
        .sort_unstable_by(|a, b| depth(a).total_cmp(&depth(b)));
    opaque
}

/// Each half of a box face spans its full bounds. Interpolating distances to
/// these four rims, as in world.wgsl's box_rims, leaves the diagonal unshaded.
fn box_rims(points: [Vec3; 3], normal: Vec3) -> [[i16; 4]; 3] {
    let [a, b, c] = points;
    let min = a.min(b).min(c);
    let max = a.max(b).max(c);
    let u = if normal.x.abs() > 0.5 { 2 } else { 0 };
    let v = if normal.y.abs() > 0.5 { 2 } else { 1 };
    points.map(|p| {
        [p[u] - min[u], max[u] - p[u], p[v] - min[v], max[v] - p[v]]
            .map(|distance| (distance * (i16::MAX as f32 / 64.)).round() as i16)
    })
}

pub(super) fn vertices(
    scene: impl ExactSizeIterator<Item = Triangle>,
    deadline: Instant,
) -> Result<Vec<PaintedVertex>, String> {
    let check_time = || {
        if Instant::now() >= deadline {
            Err("Live render timed out")
        } else {
            Ok(())
        }
    };
    check_time()?;
    let count = scene.len().checked_mul(3).ok_or("Too many live vertices")?;
    let mut output = Vec::new();
    output
        .try_reserve_exact(count)
        .map_err(|_| "Cannot allocate live vertices")?;
    for (index, triangle) in scene.enumerate() {
        if index % 512 == 0 {
            check_time()?;
        }
        let mut points = triangle.points.map(Vec3::from);
        let [a, b, c] = points;
        let normal = Vec3::from(triangle.normal);
        if (b - a).cross(c - a).dot(normal) < 0. {
            points.swap(1, 2);
        }
        let rims = match triangle.kind {
            1..=3 | 8.. => box_rims(points, normal),
            _ => [[i16::MAX; 4]; 3],
        };
        let material = match triangle.kind {
            // A special finish uses the full field, including on stack walls.
            _ if triangle.finish <= -128. => triangle.finish,
            1 | 3 => triangle.kind as f32,
            8.. => crate::stack_material((triangle.kind - 8) as f32, triangle.finish),
            _ => triangle.finish,
        };
        let paint = rgb(triangle.rgb);
        for (point, edges) in points.into_iter().zip(rims) {
            output.push(PaintedVertex {
                position: point.into(),
                normal: triangle.normal,
                edges,
                paint,
                material,
            });
        }
    }
    check_time()?;
    Ok(output)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    const FACE: Triangle = Triangle {
        points: [[1., 2., 3.], [3., 2., 3.], [3., 2., 7.]],
        normal: [0., 1., 0.],
        rgb: 0xff8000,
        kind: 0,
        finish: 0.,
    };

    #[test]
    fn corrects_reversed_winding_and_keeps_mesh_paint() {
        let mut reversed = FACE;
        reversed.points.swap(1, 2);
        let vertices = vertices(
            [FACE, reversed].into_iter(),
            Instant::now() + Duration::from_secs(1),
        )
        .unwrap();
        assert_eq!(vertices.len(), 6);
        for (vertex, position) in vertices.iter().zip(reversed.points.into_iter().cycle()) {
            assert_eq!(vertex.position, position);
            assert_eq!(vertex.normal, FACE.normal);
            assert_eq!(vertex.paint, rgb(FACE.rgb));
            assert_eq!(vertex.material, 0.);
            assert_eq!(vertex.edges, [i16::MAX; 4]);
        }
    }

    #[test]
    fn both_halves_share_four_outer_rims() {
        for (kind, material) in [(1, 1.), (2, 0.), (3, 3.), (21, 8. + 128. * 13.)] {
            let first = Triangle { kind, ..FACE };
            let [a, _, c] = FACE.points;
            let second = Triangle {
                points: [a, [1., 2., 7.], c],
                ..first
            };
            let vertices = vertices(
                [first, second].into_iter(),
                Instant::now() + Duration::from_secs(1),
            )
            .unwrap();
            assert!(vertices.iter().all(|v| v.material == material));
            assert_eq!(vertices[0].edges, [0, 1024, 0, 2048]);
            assert_eq!(vertices[1].edges, [1024, 0, 2048, 0]);
            assert_eq!(vertices[2].edges, [1024, 0, 0, 2048]);
            assert_eq!(vertices[3].edges, vertices[0].edges);
            assert_eq!(vertices[4].edges, [0, 1024, 2048, 0]);
            assert_eq!(vertices[5].edges, vertices[1].edges);
        }
    }

    #[test]
    fn packed_finishes_reach_meshes_and_boxes_without_changing_the_pass() {
        let opaque = crate::packed_material((7 << 14) | (1 << 7));
        let glass = crate::packed_material((7 << 14) | (3 << 11));
        let mut data = vertices(
            [
                Triangle {
                    kind: 2,
                    finish: -1.25,
                    ..FACE
                },
                Triangle {
                    kind: 21,
                    finish: -1.25,
                    ..FACE
                },
                Triangle {
                    kind: 21,
                    finish: opaque,
                    ..FACE
                },
                Triangle {
                    finish: glass,
                    ..FACE
                },
                Triangle {
                    kind: 2,
                    finish: glass,
                    points: FACE.points.map(|[x, y, z]| [x, y - 5., z]),
                    ..FACE
                },
            ]
            .into_iter(),
            Instant::now() + Duration::from_secs(1),
        )
        .unwrap();
        assert_eq!(data[0].material, -1.25);
        assert_eq!(data[3].material, crate::stack_material(13., -1.25));
        assert_eq!(data[6].material, opaque);
        assert_eq!(sort_transparent(&mut data, Vec3::Y), 9);
        assert!(data[9..12].iter().all(|v| v.position[1] == -3.));
        assert!(data[12..].iter().all(|v| v.position[1] == 2.));
        assert_eq!(sort_transparent(&mut data, -Vec3::Y), 9);
        assert!(data[..12].iter().all(|v| v.position[1] == 2.));
        assert!(data[9..].iter().all(|v| v.material == glass));
    }

    #[test]
    fn expired_deadline_does_not_consume_scene() {
        let scene = std::iter::once(FACE).inspect(|_| panic!("already expired"));
        assert!(vertices(scene, Instant::now())
            .unwrap_err()
            .contains("timed out"));
    }
}
