//! Mark sharp rims in the compact triangle stream once per design. Keep the
//! original vertices, winding and normals for the silhouette and shadow pass.
use crate::scene::Vertex;
use glam::Vec3;
use std::collections::HashMap;

type Point = [u32; 3];

fn key(p: Vec3) -> Point {
    p.to_array().map(|x| if x == 0. { 0 } else { x.to_bits() })
}

#[derive(Hash, Eq, PartialEq)]
enum Line {
    Axis(usize, Point),
    Segment(Point, Point),
}

impl Line {
    // Only axis-aligned deck strips can have T-junctions. Group them by
    // supporting line and compare the intervals, even when no vertices coincide.
    fn through(a: Vec3, b: Vec3) -> Self {
        let axis = (b - a).abs().max_position();
        let mut p = a;
        p[axis] = b[axis];
        if p == b {
            p[axis] = 0.;
            Self::Axis(axis, key(p))
        } else {
            let (a, b) = (key(a), key(b));
            Self::Segment(a.min(b), a.max(b))
        }
    }
}

#[derive(Clone, Copy)]
struct Edge {
    a: Vec3,
    b: Vec3,
    normal: Vec3,
}

impl Edge {
    fn overlaps(self, other: Self) -> bool {
        // Neighbours wind in opposite directions along their shared line.
        let axis = (self.b - self.a).abs().max_position();
        let sign = (self.b[axis] - self.a[axis]).signum();
        sign * (other.a[axis] - other.b[axis]) > 0.
            && sign * (other.a[axis] - self.a[axis]) > 0.
            && sign * (self.b[axis] - other.b[axis]) > 0.
    }
}

#[derive(Clone, Copy)]
struct Rim {
    edge: Edge,
    inward: Vec3,
    concave: bool,
}

impl Rim {
    // Four signed 16-bit distances fit in less space than the redundant
    // white vertex colour. 64 studs covers a diagonal across the largest
    // (32 x 32) brick. Recessed edges occupy the range below -1 stud.
    fn distances(self, points: [Vec3; 3]) -> Option<[i16; 3]> {
        let d = points.map(|p| (p - self.edge.a).dot(self.inward));
        if d.iter().any(|&v| v < -0.0001) {
            return None;
        }
        Some(d.map(|v| {
            let v = v.max(0.);
            let signed = if self.concave { -1. - v } else { v };
            (signed * (i16::MAX as f32 / 64.)).round() as i16
        }))
    }
}

// Each triangle owns three directed edges, in the same order as its vertices.
fn sharp_rims(vertices: &[Vertex]) -> Vec<Option<Rim>> {
    let mut lines = HashMap::<_, Vec<usize>>::new();
    let mut edges = Vec::with_capacity(vertices.len());
    for tri in vertices.as_chunks::<3>().0 {
        let normal = Vec3::from(tri[0].normal);
        let points = tri.map(|v| Vec3::from(v.position));
        for [a, b] in [
            [points[0], points[1]],
            [points[1], points[2]],
            [points[2], points[0]],
        ] {
            lines
                .entry(Line::through(a, b))
                .or_default()
                .push(edges.len());
            edges.push(Edge { a, b, normal });
        }
    }

    let mut rims = vec![None; edges.len()];
    for group in lines.values() {
        for &i in group {
            let e = edges[i];
            let mut opposite = group
                .iter()
                .map(|&j| edges[j])
                .filter(|&other| e.overlaps(other));
            let Some(neighbour) = opposite.next() else {
                continue;
            };
            // Exclude face diagonals, shallow steps around curves and any
            // strip that is partly flush with its neighbour.
            let flush = |other: Edge| e.normal.dot(other.normal) > 0.975;
            if flush(neighbour) || opposite.any(flush) {
                continue;
            }
            let inward = e.normal.cross(e.b - e.a).normalize_or_zero();
            let concave = inward.dot(neighbour.normal) > 0.;
            rims[i] = Some(Rim {
                edge: e,
                inward,
                concave,
            });
        }
    }
    rims
}

/// Doors and static figures have their own surface normals. Reuse the rim slots
/// for a fixed linear RGB tint, marked by a distance of -0.5 studs in the
/// unused gap between convex and concave rims. A negative paint code keeps
/// the instance paint on door panels, shirts and sleeves.
pub fn painted_vertices(data: &[f32]) -> Vec<Vertex> {
    let mut vertices = Vec::with_capacity(data.len() / 19 * 3);
    for triangle in data.as_chunks::<19>().0 {
        let color = triangle[18];
        let edges = if color < 0. {
            [i16::MAX; 4]
        } else {
            let [r, g, b] =
                crate::fabric::rgb(color as u32).map(|c| (c * i16::MAX as f32).round() as i16);
            [r, g, b, -256]
        };
        for &[x, y, z, nx, ny, nz] in triangle[..18].as_chunks::<6>().0 {
            vertices.push(Vertex {
                position: [x, y, z],
                normal: [nx, ny, nz],
                edges,
            });
        }
    }
    vertices
}

pub fn vertices(data: &[f32]) -> Vec<Vertex> {
    let mut vertices: Vec<_> = data
        .as_chunks::<6>()
        .0
        .iter()
        .map(|&[x, y, z, nx, ny, nz]| Vertex {
            position: [x, y, z],
            normal: [nx, ny, nz],
            edges: [i16::MAX; 4],
        })
        .collect();
    let rims = sharp_rims(&vertices);
    // Traverse in mesh order for deterministic corner selection on curved parts.
    let mut corners = HashMap::<Point, Vec<usize>>::new();
    for (i, rim) in rims.iter().enumerate() {
        if let Some(Rim { edge, .. }) = rim {
            for p in [edge.a, edge.b] {
                corners.entry(key(p)).or_default().push(i);
            }
        }
    }
    for (index, tri) in vertices.as_chunks_mut::<3>().0.iter_mut().enumerate() {
        let points = tri.map(|v| Vec3::from(v.position));
        let n = Vec3::from(tri[0].normal);
        let mut used = 0;
        // A quad's diagonal cuts through two rounded corners. Continue both
        // exterior edge distances across it, without marking the diagonal.
        let adjacent = points
            .iter()
            .flat_map(|&p| corners.get(&key(p)).into_iter().flatten().copied());
        for i in (index * 3..index * 3 + 3).chain(adjacent) {
            let Some(rim) = rims[i] else { continue };
            if n.dot(rim.edge.normal) < 0.99999 {
                continue;
            }
            // Carry a recessed foot across its own tapered side, but do
            // not extend it across the flat deck past the ends of the stud.
            if rim.concave && i / 3 != index {
                let along = rim.edge.b - rim.edge.a;
                let end = along.length_squared();
                if points.iter().any(|&p| {
                    let t = along.dot(p - rim.edge.a);
                    t < -0.0001 || t > end + 0.0001
                }) {
                    continue;
                }
            }
            let Some(d) = rim.distances(points) else {
                continue;
            };
            if (0..used).any(|j| tri.map(|v| v.edges[j]) == d) {
                continue;
            }
            for (v, distance) in tri.iter_mut().zip(d) {
                v.edges[used] = distance;
            }
            used += 1;
            if used == 4 {
                break;
            }
        }
    }
    vertices
}

// Compute bevels with the body attached, then keep just the deck and studs.
// Flat terrain designs have no pockets. Only the body touches local Y zero.
pub fn terrain_deck(mesh: &[Vertex]) -> Vec<Vertex> {
    let mut deck: Vec<_> = mesh
        .chunks_exact(3)
        .filter(|tri| tri.iter().all(|v| v.position[1] > 0.))
        .flatten()
        .copied()
        .collect();
    let height = deck
        .iter()
        .map(|v| v.position[1])
        .fold(f32::INFINITY, f32::min);
    for v in &mut deck {
        v.position[1] -= height;
        // Close the clearance to the sparse walls at the 8-stud boundary.
        for axis in [0, 2] {
            let p = &mut v.position[axis];
            if *p < 0.02 || *p > 7.98 {
                *p = p.round();
            }
        }
    }
    deck
}

#[cfg(test)]
mod tests;
