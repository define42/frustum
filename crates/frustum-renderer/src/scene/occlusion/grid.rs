//! Conservative screen coverage for camera draws. A bit certifies that
//! every ray through a tile hits an opaque solid before the indicated depth.
use super::{Bounds, Coverage, MARGIN};
use glam::{Mat4, Vec2, Vec3, Vec4Swizzles};

const WIDTH: usize = u64::BITS as usize;
const HEIGHT: usize = 36;
const SCALE: Vec2 = Vec2::new(WIDTH as f32 * 0.5, HEIGHT as f32 * 0.5);
// Round occluder depth up, target depth down. This lets a query check a
// full scanline at once, even for chunks spanning much of the screen.
const DEPTHS: [f32; 4] = [8., 16., 32., 64.];

pub(super) struct Grid {
    clip: Mat4,
    rows: [[u64; HEIGHT]; DEPTHS.len()],
    occupied: bool,
}

impl Default for Grid {
    fn default() -> Self {
        Self {
            clip: Mat4::ZERO,
            rows: [[0; HEIGHT]; DEPTHS.len()],
            occupied: false,
        }
    }
}

fn mask(left: usize, right: usize) -> u64 {
    debug_assert!(left < right && right <= WIDTH);
    (u64::MAX << left) & (u64::MAX >> (WIDTH - right))
}

impl Grid {
    pub(super) fn clear(&mut self, clip: Mat4) {
        self.clip = clip;
        self.rows.fill([0; HEIGHT]);
        self.occupied = false;
    }

    pub(super) fn add(&mut self, b: Bounds) {
        // Shrink the blocker, including the thin clearance around detailed
        // bricks. Never extrapolate a silhouette across the near plane.
        let near = self.clip.row(2);
        let closest = Vec3::select(near.truncate().cmpge(Vec3::ZERO), b.min, b.max);
        if near.dot(closest.extend(1.)) <= MARGIN {
            return;
        }
        let min = b.min + MARGIN;
        let size = b.max - min - MARGIN;
        if size.min_element() <= 0. {
            return;
        }
        let p = self.clip * min.extend(1.);
        let x = self.clip.x_axis * size.x;
        let y = self.clip.y_axis * size.y;
        let z = self.clip.z_axis * size.z;
        let points = [
            p,
            p + x,
            p + y,
            p + x + y,
            p + z,
            p + x + z,
            p + y + z,
            p + x + y + z,
        ];
        let mut far = 0f32;
        let mut corners = [Vec2::ZERO; 8];
        let mut lo = HEIGHT as f32;
        let mut hi = 0f32;
        for (corner, p) in corners.iter_mut().zip(points) {
            if p.z <= 0. || p.w <= 0. || !p.is_finite() {
                return;
            }
            far = far.max(p.w);
            *corner = (p.xy() / p.w + 1.) * SCALE;
            lo = lo.min(corner.y);
            hi = hi.max(corner.y);
        }
        let first = lo.ceil().max(0.) as usize;
        let last = hi.floor().min(HEIGHT as f32) as usize;
        if first >= last {
            return;
        }
        let Some(band) = DEPTHS.iter().position(|&d| far + MARGIN < d) else {
            return;
        };

        // Intersect the twelve projected box edges with horizontal grid
        // lines. The projection is convex, so any tile contained on both
        // its top and bottom edges is covered throughout by this one box.
        let mut spans = [(WIDTH as f32, 0f32); HEIGHT + 1];
        for i in 0..8 {
            for axis in [1, 2, 4] {
                if i & axis != 0 {
                    continue;
                }
                let (mut a, mut b) = (corners[i], corners[i | axis]);
                if a.y > b.y {
                    std::mem::swap(&mut a, &mut b);
                }
                let start = (a.y.ceil() as usize).max(first);
                let end = (b.y.floor() as usize).min(last);
                if start > end || a.y == b.y || b.y < 0. {
                    continue;
                }
                for (j, span) in spans[start..=end].iter_mut().enumerate() {
                    let t = ((start + j) as f32 - a.y) / (b.y - a.y);
                    let u = a.x + t * (b.x - a.x);
                    span.0 = span.0.min(u);
                    span.1 = span.1.max(u);
                }
            }
        }
        for y in first..last {
            let left = spans[y].0.max(spans[y + 1].0).ceil() as usize;
            let right = spans[y].1.min(spans[y + 1].1).min(WIDTH as f32).floor() as usize;
            if left < right {
                let bits = mask(left, right);
                for rows in &mut self.rows[band..] {
                    rows[y] |= bits;
                }
                self.occupied = true;
            }
        }
    }

    // Local draw ranges cannot be subdivided. Stop at the first uncovered
    // tile instead of looking for partial coverage in the remaining rows.
    pub(super) fn hides(&self, b: Bounds) -> bool {
        self.classify(b, false) == Coverage::Full
    }

    pub(super) fn coverage(&self, b: Bounds) -> Coverage {
        self.classify(b, true)
    }

    fn classify(&self, b: Bounds, check_partial: bool) -> Coverage {
        if !self.occupied || !b.min.cmple(b.max).all() {
            return Coverage::Clear;
        }
        // Bound each clip component over the whole expanded target. Use
        // the nearer depth for the test but both depths for off-axis edges.
        let center = self.clip * ((b.min + b.max) * 0.5).extend(1.);
        let half = (b.max - b.min) * 0.5 + Vec3::splat(MARGIN);
        let extent = self.clip.x_axis.abs() * half.x
            + self.clip.y_axis.abs() * half.y
            + self.clip.z_axis.abs() * half.z;
        let near = center.w - extent.w;
        let Some(band) = DEPTHS.iter().rposition(|&d| near > d) else {
            return Coverage::Clear;
        };
        let far = center.w + extent.w;
        let a = center.xy() - extent.xy();
        let b = center.xy() + extent.xy();
        let lo = ((a / near).min(a / far) + 1.) * SCALE;
        let hi = ((b / near).max(b / far) + 1.) * SCALE;
        let left = lo.x.floor() as usize;
        let right = (hi.x.ceil() as usize).min(WIDTH);
        let first = lo.y.floor() as usize;
        let last = (hi.y.ceil() as usize).min(HEIGHT);
        if left >= right || first >= last {
            return Coverage::Clear;
        }
        let rows = &self.rows[band][first..last];
        let bits = mask(left, right);
        if rows.iter().all(|row| row & bits == bits) {
            Coverage::Full
        } else if check_partial && rows.iter().any(|row| row & bits != 0) {
            Coverage::Partial
        } else {
            Coverage::Clear
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::scene::perspective;

    // Check an independent ray/box intersection at every marked tile's
    // corners, including shifted, tilted and translated cameras.
    #[test]
    fn every_marked_tile_is_inside_the_blocker_at_the_stored_depth() {
        let eye = Vec3::new(-29., 11., 42.);
        let mut grid = Grid::default();
        for direction in [Vec3::Z, Vec3::new(-0.7, 0.3, 1.), Vec3::new(1., -1., -0.3)] {
            let clip = perspective(eye, eye + direction, 1.2, 1.7, -0.21);
            let inverse = clip.inverse();
            let center = eye + 12. * direction;
            let size = Vec3::new(6., 4., 5.);
            let b = Bounds {
                min: center - size,
                max: center + size,
            };
            grid.clear(clip);
            grid.add(b);
            assert!(grid.occupied);
            for (limit, band) in DEPTHS.into_iter().zip(grid.rows) {
                for (y, row) in band.into_iter().enumerate() {
                    for x in 0..WIDTH {
                        if row & (1 << x) == 0 {
                            continue;
                        }
                        for corner in [Vec2::ZERO, Vec2::X, Vec2::Y, Vec2::ONE] {
                            let uv = (Vec2::new(x as f32, y as f32) + corner) / SCALE - 1.;
                            let ray = inverse.project_point3(uv.extend(0.95)) - eye;
                            let a = (b.min - eye) / ray;
                            let z = (b.max - eye) / ray;
                            let enter = a.min(z).max_element();
                            let exit = a.max(z).min_element();
                            assert!(enter > 0. && enter < exit);
                            assert!((clip * (eye + enter * ray).extend(1.)).w < limit);
                        }
                    }
                }
            }
        }
    }
}
