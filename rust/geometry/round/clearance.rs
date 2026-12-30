//! Make room for studs at the rim without adding any gripping surfaces.

use super::super::{corners, point, Builder, Point, Quad};
use super::{radius_limit, Profile};

#[derive(Clone, Copy)]
struct Vertex {
    p: Point,
    // Original rim facet containing the incoming edge, if any.
    edge: Option<usize>,
}

// Clip the convex rim against a square or a trapezoid. A segment that
// enters a clipping plane gets a new incoming edge on that plane.
fn clip(rim: &[Point], patch: Quad, pitch: f64) -> Vec<Vertex> {
    let mut polygon: Vec<_> = rim
        .iter()
        .enumerate()
        .map(|(i, &p)| Vertex {
            p,
            edge: Some((i + rim.len() - 1) % rim.len()),
        })
        .collect();
    let mut output = Vec::with_capacity(rim.len() + 4);
    for i in 0..4 {
        let Some(mut a) = polygon.last().copied() else {
            break;
        };
        let (start, end) = (patch[i], patch[(i + 1) % 4]);
        let (dx, dz) = (end.x - start.x, end.z - start.z);
        let side = |p: Point, o: Point| dx * (p.z - o.z) - dz * (p.x - o.x);
        let origin = if dx < 0.0 || (dx == 0.0 && dz < 0.0) {
            end
        } else {
            start
        };
        let mut da = side(a.p, start);
        output.clear();
        for &b in &polygon {
            let db = side(b.p, start);
            if (da >= 0.0) != (db >= 0.0) {
                // Neighbouring patches can trim the same facet in different
                // orders. Always intersect the original facet and orient the
                // cut line consistently, including at a rounding midpoint.
                let (p, q) = if let Some(edge) = b.edge {
                    (rim[edge], rim[(edge + 1) % rim.len()])
                } else {
                    (a.p, b.p)
                };
                let dp = side(p, origin);
                let t = dp / (dp - side(q, origin));
                let x = p.x + (q.x - p.x) * t;
                let z = p.z + (q.z - p.z) * t;
                output.push(Vertex {
                    p: point(x, 0.0, z),
                    edge: if da >= 0.0 { b.edge } else { None },
                });
            }
            if db >= 0.0 {
                output.push(b);
            }
            a = b;
            da = db;
        }
        std::mem::swap(&mut polygon, &mut output);
    }

    // Adjacent patches must agree at the final vertex precision.
    let snap = |value: f64| {
        if value.abs() < pitch * 1e-10 {
            0.0
        } else {
            f64::from(value as f32)
        }
    };
    for v in &mut polygon {
        v.p.x = snap(v.p.x);
        v.p.z = snap(v.p.z);
    }
    let same = |a: Vertex, b: Vertex| a.p.x == b.p.x && a.p.z == b.p.z;
    polygon.dedup_by(|a, b| same(*a, *b));
    if polygon.len() > 1 && same(polygon[0], polygon[polygon.len() - 1]) {
        polygon.remove(0);
    }
    polygon
}

impl Builder {
    pub(super) fn round_clearance(&mut self, profile: &Profile, top: &[Point]) {
        let rim = &profile.rim;
        let pitch = self.d.pitch;
        let width = self.d.base_size.max(self.d.pocket_base_size);
        let r = (width + self.d.clearance.min((pitch - width) / 2.0)) / 2.0;
        let limit = radius_limit().powi(2);
        for iz in 0..self.z.count {
            let row = profile.rows.iter().find(|row| row.z == iz);
            let cz = self.z.center(iz);
            for ix in 0..self.x.count {
                let cx = self.x.center(ix);
                let distance = |offset: f64| {
                    let u = (cx.abs() + offset).max(0.0) / self.x.half;
                    let v = (cz.abs() + offset).max(0.0) / self.z.half;
                    u * u + v * v
                };
                if distance(-pitch / 2.0) >= 1.0 {
                    continue;
                }
                let interior = distance(pitch / 2.0) < limit;
                let complete = row.is_some_and(|row| row.columns.contains(&ix));
                let hole = if complete {
                    self.feature(ix, iz, true)
                } else {
                    corners(cx - r, cx + r, cz - r, cz + r, 0.0)
                };
                // Align grid lines with the row seams stored on the f32 rim.
                let cell = corners(
                    f64::from((cx - pitch / 2.0) as f32),
                    f64::from((cx + pitch / 2.0) as f32),
                    f64::from((cz - pitch / 2.0) as f32),
                    f64::from((cz + pitch / 2.0) as f32),
                    0.0,
                );
                // Four trapezoids keep each shared grid edge uninterrupted.
                for i in 0..4 {
                    let j = (i + 1) % 4;
                    let patch = [cell[i], cell[j], hole[j], hole[i]];
                    if interior {
                        self.patch(true, patch);
                    } else {
                        self.clipped_face(&clip(rim, patch, pitch), top, false);
                    }
                }
                if !complete {
                    self.clipped_face(&clip(rim, hole, pitch), top, true);
                }
            }
        }
        // The lower edge of each outer wall has already been split and
        // joined to its far top corner. Complete it with a single triangle.
        for (i, &p) in rim.iter().enumerate() {
            let a = point(p.x, self.d.stud_height, p.z);
            self.wall_triangle(a, top[i], top[(i + 1) % rim.len()]);
        }
    }

    fn clipped_face(&mut self, polygon: &[Vertex], top: &[Point], ceiling: bool) {
        if polygon.len() < 3 {
            return;
        }
        let depth = self.d.stud_height;
        let up = |p: Point| point(p.x, depth, p.z);
        let face = |v: Vertex| if ceiling { up(v.p) } else { v.p };
        if ceiling {
            self.mesh.partial_pocket_count += 1;
        }
        for i in 1..polygon.len() - 1 {
            self.surface(
                true,
                face(polygon[0]),
                face(polygon[i]),
                face(polygon[i + 1]),
            );
        }
        for i in 0..polygon.len() {
            let a = polygon[i].p;
            let Vertex { p: b, edge } = polygon[(i + 1) % polygon.len()];
            if let Some(i) = edge {
                if !ceiling {
                    self.quad([a, up(a), up(b), b]);
                }
                self.wall_triangle(up(a), top[(i + 1) % top.len()], up(b));
            } else if ceiling {
                self.quad([a, b, up(b), up(a)]);
            }
        }
    }
}
