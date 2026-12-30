//! A studded deck over an elliptical tunnel running along local Z.

use super::{corners, point, Axis, Brick, Builder, Height, Shape};
use std::f64::consts::PI;

const SEGMENTS: usize = super::Lod::Full.circle_sides() / 2;

struct Opening {
    radius: f64,
    rise: f64,
}

impl Opening {
    fn new(x: Axis, height: f64) -> Self {
        let radius = if x.count >= 3 {
            x.edge(x.count - 1)
        } else {
            x.half / 2.0
        };
        Self {
            radius,
            rise: height * 0.75,
        }
    }

    // Exact endpoints and crown keep the two feet aligned to the grid.
    fn sample(&self, i: usize) -> (f64, f64) {
        if i == 0 {
            return (-self.radius, 0.0);
        }
        if i == SEGMENTS {
            return (self.radius, 0.0);
        }
        if i == SEGMENTS / 2 {
            return (0.0, self.rise);
        }
        let angle = i as f64 * PI / SEGMENTS as f64;
        (-self.radius * angle.cos(), self.rise * angle.sin())
    }
}

impl Brick {
    /// Whether a stud in local column `x` fits entirely under the tunnel.
    /// This excludes the feet, where studs need matching pockets.
    pub fn arch_clears_stud(&self, x: u8) -> bool {
        if self.shape != Shape::ArchBrick || x >= self.studs_x {
            return false;
        }
        let d = self.dimensions;
        let axis = Axis::new(self.studs_x, d);
        let height = match self.height {
            Height::Full => 4.0 * d.pitch / 3.0,
            Height::Quad => d.pitch / 3.0,
        };
        let opening = Opening::new(axis, height);
        let base = axis.center(x as usize).abs() + d.base_size / 2.0;
        if base > opening.radius {
            return false;
        }
        // The polygonal opening is convex, so checking the outer corners
        // at the base and tip suffices even where the side crosses a seam.
        let tip = base - d.stud_height * d.angle_degrees.to_radians().tan();
        let mut a = opening.sample(SEGMENTS / 2);
        for i in SEGMENTS / 2 + 1..=SEGMENTS {
            let b = opening.sample(i);
            if tip <= b.0 {
                let t = (tip - a.0) / (b.0 - a.0);
                return d.stud_height <= a.1 + t * (b.1 - a.1);
            }
            a = b;
        }
        false
    }
}

impl Builder {
    pub(super) fn arch_body(&mut self, segments: usize) {
        let span = self.x.count;
        let (x, z, h) = (self.x.half, self.z.half, self.height);
        let opening = Opening::new(self.x, h);
        self.flat_deck(false, 0, 0);
        if span >= 3 {
            self.deck_region(true, 0, 1, 0);
            self.flat_deck(true, span - 1, 0);
        } else {
            self.quad(corners(-x, -opening.radius, -z, z, 0.0));
            self.quad(corners(opening.radius, x, -z, z, 0.0));
        }

        let bottom = corners(-x, x, -z, z, 0.0);
        let top = corners(-x, x, -z, z, h);
        let ribs: Vec<_> = (0..=segments)
            .map(|i| {
                let (u, v) = opening.sample(i * (SEGMENTS / segments));
                [point(u, v, -z), point(u, v, z)]
            })
            .collect();

        for i in [1, 3] {
            let j = (i + 1) % 4;
            self.quad([bottom[i], top[i], top[j], bottom[j]]);
        }
        for pair in ribs.windows(2) {
            self.quad([pair[0][0], pair[1][0], pair[1][1], pair[0][1]]);
        }
        for (face, left, right) in [(0, 0, 1), (1, 3, 2)] {
            let (a, b) = (top[left], top[right]);
            let mut wall = |u, v, w| {
                if face == 0 {
                    self.wall_triangle(u, v, w);
                } else {
                    self.wall_triangle(u, w, v);
                }
            };
            // Fan each half of the arch to its outer top corner.
            wall(bottom[left], a, ribs[0][face]);
            for i in 0..segments {
                let corner = if i < segments / 2 { a } else { b };
                wall(corner, ribs[i + 1][face], ribs[i][face]);
            }
            wall(a, b, ribs[segments / 2][face]);
            wall(b, bottom[right], ribs[segments][face]);
        }
    }
}
