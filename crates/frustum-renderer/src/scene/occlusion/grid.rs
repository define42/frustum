//! Conservative camera depth. Each nonzero sample bounds the first opaque
//! hit on every ray through its tile. A gap at any scale keeps a draw visible.
use super::{Bounds, Coverage, MARGIN};
use glam::{Mat4, Vec2, Vec3, Vec4Swizzles};
use std::ops::Range;

const WIDTH: usize = 256;
const HEIGHT: usize = WIDTH * 9 / 16;
const BLOCK: usize = 4;
const _: () = assert!(WIDTH.is_multiple_of(BLOCK) && HEIGHT.is_multiple_of(BLOCK));
const SCALE: Vec2 = Vec2::new(WIDTH as f32 * 0.5, HEIGHT as f32 * 0.5);

// Store reciprocal camera depth. Zero is uncovered. Leave several hardware
// depth steps between a blocker and its target even at the far end of Walk.
const BIAS: f32 = 0.000004;

#[derive(Clone, Copy)]
struct Depth {
    closest: f32,
    farthest: f32,
}

fn blocks(tiles: &Range<usize>) -> Range<usize> {
    tiles.start / BLOCK..tiles.end.div_ceil(BLOCK)
}

#[derive(Default)]
pub(super) struct Grid {
    clip: Mat4,
    rows: Vec<[f32; WIDTH]>,
    spans: Vec<(f32, f32)>,
    blocks: Vec<[Depth; WIDTH / BLOCK]>,
    closest: f32,
}

impl Grid {
    pub(super) fn clear(&mut self, clip: Mat4) {
        self.clip = clip;
        self.blocks.clear();
        self.closest = 0.;
        self.rows.clear();
        // Reuse scratch space and initialise only the rows touched by each box.
        self.spans.resize(HEIGHT + 1, (0., 0.));
    }

    pub(super) fn add(&mut self, eye: Vec3, b: Bounds) {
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

        let mut corners = [Vec2::ZERO; 8];
        let mut lo = HEIGHT as f32;
        let mut hi = 0f32;
        for (corner, p) in corners.iter_mut().zip(points) {
            if p.z <= 0. || p.w <= 0. || !p.is_finite() {
                return;
            }
            *corner = (p.xy() / p.w + 1.) * SCALE;
            lo = lo.min(corner.y);
            hi = hi.max(corner.y);
        }
        let first = lo.ceil().max(0.) as usize;
        let last = hi.floor().min(HEIGHT as f32) as usize;
        if first >= last {
            return;
        }

        // The first hit lies on a front face. For each such face, the
        // maximum w is the box maximum minus the contribution of the
        // opposite side. Use the farthest of these front-face limits.
        let negative = eye.cmplt(min);
        let positive = eye.cmpgt(min + size);
        let delta = Vec3::new(x.w, y.w, z.w);
        let far = p.w + delta.max(Vec3::ZERO).element_sum();
        let inset = Vec3::select(
            negative,
            delta,
            Vec3::select(positive, -delta, Vec3::INFINITY),
        );
        let depth = (far - inset.min_element().max(0.) + MARGIN).recip();
        if !depth.is_finite() || depth <= 0. {
            return;
        }

        // Each corner index encodes its three sides. A silhouette edge
        // has exactly one front face among the two adjoining faces.
        // Intersect these four or six edges with horizontal grid lines.
        let spans = &mut self.spans;
        spans[first..=last].fill((WIDTH as f32, 0.));
        let negative = negative.bitmask() as usize;
        let positive = positive.bitmask() as usize;
        for i in 0..8 {
            let front = (negative & !i) | (positive & i);
            for axis in [1, 2, 4] {
                if i & axis != 0 || !(front & !axis).is_power_of_two() {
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
                let slope = (b.x - a.x) / (b.y - a.y);
                for (j, span) in spans[start..=end].iter_mut().enumerate() {
                    let u = a.x + ((start + j) as f32 - a.y) * slope;
                    // Explicit comparisons avoid costly NaN handling for
                    // min/max in the Wasm raster and reduction loops.
                    span.0 = if u < span.0 { u } else { span.0 };
                    span.1 = if u > span.1 { u } else { span.1 };
                }
            }
        }
        // The projection is convex. Require complete containment of
        // both horizontal edges of the tile by the same solid.
        for y in first..last {
            let left = spans[y].0.max(spans[y + 1].0).ceil() as usize;
            let right = spans[y].1.min(spans[y + 1].1).min(WIDTH as f32).floor() as usize;
            if left < right {
                if self.rows.is_empty() {
                    self.rows.resize(HEIGHT, [0.; WIDTH]);
                }
                self.closest = self.closest.max(depth);
                for z in &mut self.rows[y][left..right] {
                    *z = if depth > *z { depth } else { *z };
                }
            }
        }
    }

    // One level of conservative Hi-Z. Any uncovered child forces the
    // farthest depth to zero. The closest depth rules out empty regions.
    pub(super) fn reduce(&mut self) {
        self.blocks.clear();
        for rows in self.rows.as_chunks::<BLOCK>().0 {
            let mut blocks = [Depth {
                closest: 0.,
                farthest: f32::INFINITY,
            }; WIDTH / BLOCK];
            for row in rows {
                for (block, values) in blocks.iter_mut().zip(row.as_chunks::<BLOCK>().0) {
                    for &z in values {
                        block.closest = if z > block.closest { z } else { block.closest };
                        block.farthest = if z < block.farthest {
                            z
                        } else {
                            block.farthest
                        };
                    }
                }
            }
            self.blocks.push(blocks);
        }
    }

    // Local draws and distant leaf groups cannot be subdivided further.
    pub(super) fn hides(&self, b: Bounds) -> bool {
        self.classify(b, false) == Coverage::Full
    }

    pub(super) fn coverage(&self, b: Bounds) -> Coverage {
        self.classify(b, true)
    }

    fn classify(&self, b: Bounds, check_partial: bool) -> Coverage {
        if self.closest == 0. || !b.min.cmple(b.max).all() {
            return Coverage::Clear;
        }
        // Expand the target. An object crossing the near plane cannot
        // be bounded by projecting its corners alone.
        let center = self.clip * ((b.min + b.max) * 0.5).extend(1.);
        let half = (b.max - b.min) * 0.5 + Vec3::splat(MARGIN);
        let x = self.clip.x_axis * half.x;
        let y = self.clip.y_axis * half.y;
        let z = self.clip.z_axis * half.z;
        let extent = x.abs() + y.abs() + z.abs();
        let near = center.w - extent.w;
        let far = center.w + extent.w;
        if center.z <= extent.z || near <= 0. || !far.is_finite() {
            return Coverage::Clear;
        }
        let threshold = near.recip() + BIAS;
        // A blocker behind the front of a batch may still hide children
        // near its back. Only refine when some blocker could do so.
        let possible = if check_partial {
            far.recip() + BIAS
        } else {
            threshold
        };
        if self.closest <= possible {
            return Coverage::Clear;
        }
        // An uncovered centre keeps a leaf draw, avoiding eight projections.
        if !check_partial {
            let at = (center.xy() * center.w.recip() + 1.) * SCALE;
            if self.rows[(at.y as usize).min(HEIGHT - 1)][(at.x as usize).min(WIDTH - 1)]
                <= threshold
            {
                return Coverage::Clear;
            }
        }
        // A box wholly beyond the near plane projects to a convex polygon.
        // Its extrema occur at the corners, even for an off-axis camera.
        let mut lo = Vec2::ONE;
        let mut hi = -Vec2::ONE;
        for p in [
            center - x - z,
            center - x + z,
            center + x - z,
            center + x + z,
        ] {
            let a = (p - y).xy() * (p.w - y.w).recip();
            let b = (p + y).xy() * (p.w + y.w).recip();
            lo = lo.min(a.min(b));
            hi = hi.max(a.max(b));
        }
        let lo = (lo + 1.) * SCALE;
        let hi = (hi + 1.) * SCALE;
        let left = lo.x.floor() as usize;
        let right = (hi.x.ceil() as usize).min(WIDTH);
        let first = lo.y.floor() as usize;
        let last = (hi.y.ceil() as usize).min(HEIGHT);
        if left >= right || first >= last {
            return Coverage::Clear;
        }
        let x = left..right;
        let y = first..last;
        if self.covered(&x, &y, threshold) {
            Coverage::Full
        } else if check_partial && self.overlaps(x, y, possible) {
            Coverage::Partial
        } else {
            Coverage::Clear
        }
    }

    // A coarse overlap only causes a finer test, never a rejection.
    fn overlaps(&self, x: Range<usize>, y: Range<usize>, depth: f32) -> bool {
        if self.blocks.is_empty() {
            return self.rows[y]
                .iter()
                .any(|r| r[x.clone()].iter().any(|&z| z > depth));
        }
        let cols = blocks(&x);
        self.blocks[blocks(&y)]
            .iter()
            .any(|r| r[cols.clone()].iter().any(|d| d.closest > depth))
    }

    fn covered(&self, x: &Range<usize>, y: &Range<usize>, depth: f32) -> bool {
        if self.rows[y.start][x.start] <= depth || self.rows[y.end - 1][x.end - 1] <= depth {
            return false;
        }
        let full = |xs: Range<usize>, ys: Range<usize>| {
            self.rows[ys]
                .iter()
                .all(|r| r[xs.clone()].iter().all(|&z| z > depth))
        };
        if self.blocks.is_empty() || (x.len() <= BLOCK && y.len() <= BLOCK) {
            return full(x.clone(), y.clone());
        }
        for j in blocks(y) {
            for i in blocks(x) {
                let block = self.blocks[j][i];
                if block.farthest > depth {
                    continue;
                }
                // A hole anywhere inside the target keeps the draw. Only
                // mixed blocks along its edges need individual tile checks.
                let xs = (i * BLOCK).max(x.start)..((i + 1) * BLOCK).min(x.end);
                let ys = (j * BLOCK).max(y.start)..((j + 1) * BLOCK).min(y.end);
                if block.closest <= depth
                    || (xs.len() == BLOCK && ys.len() == BLOCK)
                    || !full(xs, ys)
                {
                    return false;
                }
            }
        }
        true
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
            grid.add(eye, b);
            assert!(grid.closest > 0.);
            for (y, row) in grid.rows.iter().enumerate() {
                for (x, &depth) in row.iter().enumerate() {
                    if depth == 0. {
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
                        assert!((clip * (eye + enter * ray).extend(1.)).w < depth.recip());
                    }
                }
            }
        }
    }

    #[test]
    fn mixed_depth_blocks_keep_a_one_tile_slit_and_refine_boundary_tiles() {
        let eye = Vec3::ZERO;
        let mut grid = Grid::default();
        grid.clear(perspective(
            eye,
            -Vec3::Z,
            std::f32::consts::FRAC_PI_2,
            1.,
            0.,
        ));
        // At depth SCALE.x a stud projects to one tile. Place the slit
        // inside a block, with walls at different depths on either side.
        let slit = (WIDTH / BLOCK / 2 * BLOCK + 2) as f32 - SCALE.x;
        let wall = |left: f32, right: f32, scale: f32| Bounds {
            min: Vec3::new(left * scale, -4. * SCALE.x, -SCALE.x * scale - 0.2),
            max: Vec3::new(right * scale, 4. * SCALE.x, -SCALE.x * scale),
        };
        grid.add(eye, wall(-SCALE.x, slit + 0.25, 0.5));
        grid.add(eye, wall(slit + 0.75, SCALE.x, 0.75));
        grid.reduce();

        let across = wall(slit - 8., slit + 8., 1.);
        assert_eq!(grid.coverage(across), Coverage::Partial);
        assert!(!grid.hides(across));
        // The last block overlaps the slit but the target itself does not.
        let beside = wall(slit - 8., slit - 0.25, 1.);
        assert_eq!(grid.coverage(beside), Coverage::Full);
        assert!(grid.hides(beside));

        grid.add(eye, wall(slit - 1., slit + 2., 0.625));
        grid.reduce();
        assert_eq!(grid.coverage(across), Coverage::Full);
        assert!(grid.hides(across));
    }

    #[test]
    fn thick_distant_wall_uses_the_front_face_and_the_targets_nearest_depth() {
        let eye = Vec3::ZERO;
        let clip = perspective(eye, -Vec3::Z, 1.2, 1.7, 0.);
        let mut grid = Grid::default();
        let slab = |near: f32, far: f32, half: f32| Bounds {
            min: Vec3::new(-half, -half, -far),
            max: Vec3::new(half, half, -near),
        };
        grid.clear(clip);
        grid.add(eye, slab(80., 112., 32.));
        grid.reduce();
        assert_eq!(grid.coverage(slab(74., 79., 4.)), Coverage::Clear);
        assert_eq!(grid.coverage(slab(79., 116., 4.)), Coverage::Partial);
        assert!(!grid.hides(slab(79., 116., 4.)));
        assert!(grid.hides(slab(84., 86., 4.)));
        grid.clear(clip);
        assert_eq!(grid.coverage(slab(84., 86., 4.)), Coverage::Clear);
    }

    #[test]
    fn hierarchical_queries_match_scanning_every_tile() {
        let mut grid = Grid::default();
        grid.rows.resize(HEIGHT, [0.; WIDTH]);
        for (y, row) in grid.rows.iter_mut().enumerate() {
            for (x, z) in row.iter_mut().enumerate() {
                *z = match (x + 3 * y) % 31 {
                    0 => 0., // A one-tile gap through otherwise solid blocks.
                    1..=12 => 1. / 60.,
                    _ => 1. / 20.,
                };
            }
        }
        grid.reduce();
        for j in 0..2 * BLOCK {
            for i in 0..2 * BLOCK {
                for size in [1, BLOCK - 1, BLOCK, BLOCK + 1, 3 * BLOCK] {
                    let x = WIDTH - i - size..WIDTH - i;
                    let y = j..j + size;
                    for depth in [1. / 80., 1. / 60., 1. / 30.] {
                        let full = grid.rows[y.clone()]
                            .iter()
                            .all(|r| r[x.clone()].iter().all(|&z| z > depth));
                        assert_eq!(grid.covered(&x, &y, depth), full);
                    }
                }
            }
        }
    }
}
