//! A main-road bend shares one centreline across the corner, both approaches
//! and the vacant land between them. Reflect into a common quadrant, with
//! travel from the X arm to the Z arm. The second half mirrors the first.
use super::{Point, CELL_PLOTS, CELL_STUDS};
use std::f64::consts::{FRAC_1_SQRT_2, FRAC_PI_4, SQRT_2};

const RADIUS: i32 = CELL_STUDS + CELL_STUDS / 2;
const ARC: f64 = RADIUS as f64 * FRAC_PI_4;

#[derive(Clone, Copy, Debug)]
pub(super) struct Curve {
    pub arms: Point,
    // Signed displacement of the current routing cell from the old corner.
    pub cell: Point,
    // One approach cell for a quarter circle, two for a diagonal link.
    pub reach: i32,
    pub switchback: bool,
    pub level: i32,
    pub tips: Point,
}

impl Curve {
    pub fn cells(self) -> impl Iterator<Item = Point> {
        // The diagonal cuts across the middle of the 3×3 square. Its
        // inside sidewalk stops short of the far corner cell.
        (0..=self.reach).flat_map(move |z| {
            (0..=self.reach)
                .filter(move |&x| x != 2 || z != 2)
                .map(move |x| [x * self.arms[0], z * self.arms[1]])
        })
    }

    pub fn corner(self, cell: Point) -> Point {
        std::array::from_fn(|i| cell[i] - self.cell[i] * CELL_PLOTS)
    }

    fn span(self) -> i32 {
        self.reach * CELL_STUDS + CELL_STUDS / 2
    }

    pub fn length(self) -> f64 {
        2. * ARC + f64::from(self.span() - RADIUS) * SQRT_2
    }

    pub fn first_turn_fraction(self) -> f64 {
        if self.reach == 1 {
            0.5
        } else {
            ARC / (2. * self.length())
        }
    }

    // Local stud coordinates from the NW edge of this cell. Positive
    // offsets run on the outside lane, negative offsets on the inside.
    pub fn point(self, along: f64, offset: f64) -> [f64; 2] {
        let back = self.length() - along;
        let t = along.min(back);
        let r = f64::from(RADIUS) + offset;
        let (u, v) = if t < ARC {
            let (s, c) = (t / f64::from(RADIUS)).sin_cos();
            (r * s, r * c)
        } else {
            let d = t - ARC;
            ((r + d) * FRAC_1_SQRT_2, (r - d) * FRAC_1_SQRT_2)
        };
        let mut p = [f64::from(self.span()) - u, f64::from(RADIUS) - v];
        if along > back {
            p.swap(0, 1);
        }
        std::array::from_fn(|i| {
            f64::from(CELL_STUDS / 2 - self.cell[i] * CELL_STUDS) + f64::from(self.arms[i]) * p[i]
        })
    }

    fn quadrant(self, p: Point) -> Point {
        std::array::from_fn(|i| (self.cell[i] * CELL_STUDS + p[i] - CELL_STUDS / 2) * self.arms[i])
    }

    // Sample stud centres. Measure the stripe pattern along the centreline
    // so the two edges of each dash stay aligned, even on a diagonal.
    pub fn stripe(self, p: Point) -> (f64, bool) {
        let q = self.quadrant(p);
        let [a, b] = std::array::from_fn(|i| f64::from(q[i]) + 0.5 * f64::from(self.arms[i]));
        let u = f64::from(self.span()) - a.max(b);
        let v = f64::from(RADIUS) - a.min(b);
        let radius = if u <= v {
            (u * u + v * v).sqrt()
        } else {
            (u + v) * FRAC_1_SQRT_2
        };
        let distance = (radius - f64::from(RADIUS)).abs();
        let dash = distance < 1. && {
            let along = if u <= v {
                f64::from(RADIUS) * u.atan2(v)
            } else {
                ARC + (u - v) * FRAC_1_SQRT_2
            };
            let period = self.length() / (self.length() / 8.).round();
            (0.25..0.75).contains(&(along / period).fract())
        };
        (distance, dash)
    }

    // Keep the middle level and taper each approach independently to its
    // original edge grade. The inner sidewalk crosses the bisector at
    // (span + R)/2 - (R - 16)/sqrt(2). Start the ramps on the next tread,
    // so a paved tread never climbs in both directions at once.
    fn flat_end(self) -> i32 {
        let inside = RADIUS - CELL_STUDS / 2;
        let inset = (inside.pow(2) / 2).isqrt();
        (self.span() + RADIUS) / 2 - inset + 1
    }

    pub fn rise_limit(self, step: i32) -> i32 {
        (self.span() - 1 - self.flat_end()) / 2 * step
    }

    pub fn height(self, x: i32, z: i32) -> i32 {
        let p = self.quadrant([2 * x + 1, 2 * z + 1]);
        let run = self.span() - 1 - self.flat_end();
        let mut h = self.level;
        for (u, tip) in p.into_iter().zip(self.tips) {
            let k = (u - self.flat_end()).max(0);
            h += (k * (tip - self.level) + run / 2).div_euclid(run);
        }
        h.max(1)
    }
}
