//! Round Brick decks and walls share a rim, subdivided where cutouts reach the edge.

mod clearance;

use super::{point, Axis, Brick, Builder, Point, Shape};
use std::{f64::consts::PI, ops::Range};

const SIDES: usize = super::Lod::Full.circle_sides();
const MARGIN: f64 = 1e-5;

fn radius_limit() -> f64 {
    (PI / SIDES as f64).cos() - MARGIN
}

impl Brick {
    /// Does this Round Brick carry a stud and, if enabled, a pocket here?
    /// Indices count local cells from zero before applying the direction.
    pub fn round_connector(&self, x: u8, z: u8) -> bool {
        if self.shape != Shape::RoundBrick || x >= self.studs_x || z >= self.studs_z {
            return false;
        }
        let d = self.dimensions;
        let half = if d.include_bottom_pockets {
            d.base_size.max(d.pocket_base_size)
        } else {
            d.base_size
        } / 2.0;
        // Test the farthest corner against the inscribed polygon's apothem
        // in unit-circle space. Keep a little room for rounding to f32.
        let extent = |n, i| {
            let axis = Axis::new(n, d);
            (axis.center(i).abs() + half) / axis.half
        };
        let u = extent(self.studs_x, x as usize);
        let v = extent(self.studs_z, z as usize);
        let limit = radius_limit();
        u * u + v * v < limit * limit
    }
}

struct Row {
    z: usize,
    columns: Range<usize>,
    start: usize,
    mid: usize,
    end: usize,
}

pub(super) struct Profile {
    rows: Vec<Row>,
    rim: Vec<Point>,
}

impl Profile {
    pub(super) fn new(brick: &Brick, x: Axis, z: Axis) -> Self {
        // The ellipse is symmetric, so the first fitting cell also determines
        // the far end of each uninterrupted row of connectors.
        let mut rows = Vec::new();
        let mut cuts = Vec::new();
        for iz in 0..brick.studs_z {
            if let Some(ix) = (0..brick.studs_x).find(|&ix| brick.round_connector(ix, iz)) {
                let (ix, iz) = (ix as usize, iz as usize);
                if !rows.is_empty() {
                    cuts.push(z.center(iz) - z.pitch / 2.0);
                }
                cuts.push(z.center(iz));
                rows.push((iz, ix..x.count - ix));
            }
        }

        // Split the right half of the rim at the centre of each active row
        // and at each seam. Replace nearly coincident regular samples.
        let mut levels = vec![-z.half, z.half];
        let quarter = (SIDES / 4) as i32;
        for k in (1 - quarter)..quarter {
            let t = z.half * (k as f64 * PI / (SIDES / 2) as f64).sin();
            if cuts.iter().all(|cut| (cut - t).abs() > MARGIN * z.half) {
                levels.push(t);
            }
        }
        levels.extend_from_slice(&cuts);
        levels.sort_by(f64::total_cmp);
        let last = levels.len() - 1;
        // Include both poles so each row has three cuts, sharing a seam
        // with each neighbouring row.
        let mut indices = vec![0];
        indices.extend(cuts.iter().map(|cut| levels.partition_point(|v| v < cut)));
        indices.push(last);
        let rows = rows
            .into_iter()
            .zip(indices.windows(3).step_by(2))
            .map(|((z, columns), cuts)| Row {
                z,
                columns,
                start: cuts[0],
                mid: cuts[1],
                end: cuts[2],
            })
            .collect();
        let mut rim = Vec::with_capacity(2 * last);
        for t in levels {
            let v = t / z.half;
            let width = x.half * (1.0 - v * v).max(0.0).sqrt();
            // Base the normals of even the shortest walls on the final vertices.
            rim.push(point(f64::from(width as f32), 0.0, f64::from(t as f32)));
        }
        for i in (1..last).rev() {
            let p = rim[i];
            rim.push(point(-p.x, 0.0, p.z));
        }
        Self { rows, rim }
    }

    pub(super) fn connector_count(&self) -> usize {
        self.rows.iter().map(|r| r.columns.len()).sum()
    }

    pub(super) fn rim_len(&self) -> usize {
        self.rim.len()
    }
}

impl Builder {
    // Without connectors a convex rim needs only a fan from one edge on
    // each cap. Sample multiples of a quarter turn to keep all four extrema.
    pub(super) fn simple_round_body(&mut self, sides: usize) {
        let (rx, rz, h) = (self.x.half, self.z.half, self.height);
        let rib = |i| {
            let (sin, cos) = (2.0 * PI * i as f64 / sides as f64).sin_cos();
            let (x, z) = (rx * cos, rz * sin);
            [point(x, 0., z), point(x, h, z)]
        };
        let first = rib(0);
        let mut prev = first;
        for i in 1..=sides {
            let next = rib(i % sides);
            self.quad([prev[0], prev[1], next[1], next[0]]);
            if i > 1 && i < sides {
                self.surface(true, first[0], prev[0], next[0]);
                self.surface(false, first[1], prev[1], next[1]);
            }
            prev = next;
        }
    }

    pub(super) fn round_body(&mut self, profile: &Profile) {
        let bottom = &profile.rim;
        let top: Vec<_> = bottom
            .iter()
            .map(|p| point(p.x, self.height, p.z))
            .collect();
        self.round_deck(false, &top, &profile.rows);
        if self.d.include_bottom_pockets && self.mesh.pocket_count < self.x.count * self.z.count {
            self.round_clearance(profile, &top);
            return;
        }
        self.round_deck(true, bottom, &profile.rows);
        for i in 0..bottom.len() {
            let j = (i + 1) % bottom.len();
            self.quad([bottom[i], top[i], top[j], bottom[j]]);
        }
    }

    fn round_deck(&mut self, down: bool, rim: &[Point], rows: &[Row]) {
        if rows.is_empty() || (down && !self.d.include_bottom_pockets) {
            let center = point(0.0, rim[0].y, 0.0);
            for i in 0..rim.len() {
                self.surface(down, rim[i], rim[(i + 1) % rim.len()], center);
            }
            return;
        }
        let left = |i: usize| rim[(rim.len() - i) % rim.len()];
        for row in rows {
            let mut near = Vec::with_capacity(2 * row.columns.len());
            let mut far = Vec::with_capacity(2 * row.columns.len());
            for ix in row.columns.clone() {
                let [a, b, c, d] = self.feature(ix, row.z, down);
                near.extend([a, b]);
                far.extend([d, c]);
            }
            let last = near.len() - 1;
            for i in (1..last).step_by(2) {
                self.patch(down, [near[i], near[i + 1], far[i + 1], far[i]]);
            }
            let (start, mid, end) = (row.start, row.mid, row.end);
            let (a, b, c, d) = (near[0], near[last], far[last], far[0]);
            far.reverse();
            // Each seam is one edge. At the two poles it becomes a point.
            for (i, p, q, inner) in [
                (start, left(start), rim[start], near),
                (end, rim[end], left(end), far),
            ] {
                if i == 0 || i == rim.len() / 2 {
                    for pair in inner.windows(2) {
                        self.surface(down, p, pair[1], pair[0]);
                    }
                } else {
                    self.border(down, p, q, &inner);
                }
            }
            for i in start..end {
                self.surface(down, rim[i], rim[i + 1], if i < mid { b } else { c });
                self.surface(down, left(i + 1), left(i), if i < mid { a } else { d });
            }
            self.surface(down, rim[mid], c, b);
            self.surface(down, left(mid), a, d);
        }
    }
}
