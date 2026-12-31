//! Camera-only visibility. These lists contain buffer offsets, never GPU
//! handles. A local upload, detail change or window shift discards the key.
use super::{
    occlusion::{Occlusion, REACH},
    planes, selected, Bounds, Instance, Scene,
};
use glam::{IVec2, Mat4, Vec2, Vec3, Vec3Swizzles, Vec4};

// Keep in sync with the end of the horizontal fade in water_surface.
const DISTANT_WATER: f32 = 116.;

// Five walking chunks, eight plots per chunk, relative to the center chunk.
const PLOT: f32 = 8.;
const SIDE: usize = 5 * 8;
const ORIGIN: f32 = 2. * 8.;

// The low three selector bytes drive detail selection. Use the high bit
// in Walls to remember supports that reached sea level before clipping.
const CLIPPED_BANK: u32 = 1 << 31;

// Minimum guaranteed solid coverage from sea level up, per whole plot.
// Only local uploads, detail changes and rebasing invalidate this grid.
#[derive(Default)]
struct Ground {
    tops: Vec<f32>,
    peak: f32,
}

impl Ground {
    fn collect(&mut self, walls: &Walls, offset: Vec3, levels: &[u8]) {
        for &(selector, b) in &walls.boxes {
            if (b.min.y > 0. && selector & CLIPPED_BANK == 0)
                || b.max.y <= 0.
                || !selected(selector, levels)
            {
                continue;
            }
            // Round inward. A partial brick, door gap or detailed shore
            // cannot complete a cell. Picking-only columns never enter Walls.
            let lo = (((b.min.xz() + offset.xz()) / PLOT).ceil() + ORIGIN).max(Vec2::ZERO);
            let hi = (((b.max.xz() + offset.xz()) / PLOT).floor() + ORIGIN)
                .min(Vec2::splat(SIDE as f32));
            if !lo.cmplt(hi).all() {
                continue;
            }
            self.peak = self.peak.max(b.max.y);
            for z in lo.y as usize..hi.y as usize {
                for x in lo.x as usize..hi.x as usize {
                    let top = &mut self.tops[z * SIDE + x];
                    *top = top.max(b.max.y);
                }
            }
        }
    }

    fn hides(&self, eye: Vec3, near_floor: f32, water: Bounds) -> bool {
        if water.min.y < 0. || water.max.y >= self.peak.min(near_floor) {
            return false;
        }
        // At any common fraction of the way from the eye to the batch,
        // all rays to its surfaces lie in the interpolated box. Cull only
        // if one such box fits entirely inside solid ground. Include the
        // top of every waterfall and expand the footprint for rounding.
        const MARGIN: f32 = 0.03;
        let mut t = 0.4;
        for _ in 0..5 {
            let low = eye.lerp(water.min, t);
            let high = eye.lerp(water.max, t);
            let lo = ((low.xz() - MARGIN) / PLOT).floor() + ORIGIN;
            let hi = ((high.xz() + MARGIN) / PLOT).floor() + ORIGIN;
            if low.y <= MARGIN || lo.min_element() < 0. || hi.max_element() >= SIDE as f32 {
                return false;
            }
            let mut top = f32::INFINITY;
            for z in lo.y as usize..=hi.y as usize {
                for x in lo.x as usize..=hi.x as usize {
                    let h = self.tops[z * SIDE + x];
                    top = top.min(if h < near_floor { h } else { 0. });
                }
            }
            if top > high.y + MARGIN {
                return true;
            }
            // Try just below this bank's lowest top. Limit the step so
            // gaps and dips do not skip over a second bank farther on.
            t += ((high.y - top + 2. * MARGIN) / (eye.y - water.max.y)).min(0.125);
            if t >= 1. {
                break;
            }
        }
        false
    }
}

#[derive(Default)]
pub(super) struct Walls {
    boxes: Vec<(u32, Bounds)>,
    extent: Option<Bounds>,
}

impl Walls {
    pub(super) fn push(
        &mut self,
        selector: u32,
        mesh: usize,
        mut model: Bounds,
        instance: Instance,
        clipped_bank: bool,
    ) {
        if mesh != 0 {
            // Detailed masonry retains its real horizontal clearance. Only
            // the rectangular body is solid, never the space between studs.
            let quads = selector >> 24;
            if !matches!(quads, 1 | 4) {
                return;
            }
            // Match the f32 conversion from millimetres in design_mesh.
            model.max.y = model.max.y.min(quads as f32 * 10. / 3. / 10.);
        }
        let mut b = Bounds::EMPTY;
        b.extend(model, instance);
        if b.min.cmplt(b.max).all() {
            // Only the water grid uses the physical fill of a dry bank.
            // Keep the actual, shortened box for every face test.
            let flags = if clipped_bank { CLIPPED_BANK } else { 0 };
            self.boxes.push((selector & 0x00ff_ffff | flags, b));
        }
    }

    pub(super) fn finish(&mut self) {
        // Join only touching, identical full faces at the same detail level.
        // Partial overlaps (e.g. a lintel above a doorway) cannot fill a gap.
        for axis in [1, 0, 2] {
            let u = (axis + 1) % 3;
            let v = (axis + 2) % 3;
            let row = |(selector, b): &(u32, Bounds)| {
                (
                    *selector,
                    b.min[u].to_bits(),
                    b.max[u].to_bits(),
                    b.min[v].to_bits(),
                    b.max[v].to_bits(),
                )
            };
            self.boxes.sort_unstable_by(|a, b| {
                row(a)
                    .cmp(&row(b))
                    .then_with(|| a.1.min[axis].total_cmp(&b.1.min[axis]))
            });
            self.boxes.dedup_by(|next, prev| {
                if row(next) != row(prev) || prev.1.max[axis] != next.1.min[axis] {
                    return false;
                }
                prev.1.max[axis] = next.1.max[axis];
                true
            });
        }
        let mut extent = Bounds::EMPTY;
        self.boxes.retain(|(_, b)| {
            // Small fittings and narrow posts rarely hide an entire batch.
            let span = b.max - b.min;
            if span.max_element() < 2. || span.cmpge(Vec3::ONE).bitmask().count_ones() < 2 {
                return false;
            }
            extent.min = extent.min.min(b.min);
            extent.max = extent.max.max(b.max);
            true
        });
        self.extent = (!self.boxes.is_empty()).then_some(extent);
        if self.boxes.capacity() > 2 * self.boxes.len() {
            self.boxes.shrink_to_fit();
        }
    }

    fn collect(&self, walls: &mut Occlusion, eye: Vec3, offset: Vec3, levels: &[u8]) {
        let Some(extent) = self.extent else { return };
        let local = eye - offset;
        if local.distance_squared(local.clamp(extent.min, extent.max)) > REACH * REACH {
            return;
        }
        for &(selector, b) in &self.boxes {
            if selected(selector, levels) {
                walls.add(b.translated(offset));
            }
        }
    }
}

#[derive(Debug)]
pub(crate) struct WaterDraw {
    pub chunk: IVec2,
    pub start: u64,
    pub count: u32,
}

#[derive(Debug)]
pub(crate) struct GlassDraw {
    pub chunk: IVec2,
    pub mesh: usize,
    pub start: u64,
    pub count: u32,
    depth: f32,
}

#[derive(Default)]
pub(crate) struct Visibility {
    camera: Option<(Mat4, [f32; 4])>,
    ground: Ground,
    pub walls: Occlusion,
    pub water: Vec<WaterDraw>,
    pub glass: Vec<GlassDraw>,
    pub animated: bool,
    pub underside_only: bool,
}

impl Visibility {
    pub fn invalidate(&mut self) {
        self.camera = None;
        self.ground.tops.clear();
        self.ground.peak = 0.;
    }

    fn collect_glass(
        &mut self,
        chunk: IVec2,
        offset: Vec3,
        scene: &Scene,
        planes: &[Vec4; 6],
        sort_axis: Option<Vec4>,
    ) {
        // A whole building or several houses can share one batch.
        // Refine the bounds before submitting a visible batch.
        let stride = size_of::<Instance>() as u64;
        for batch in &scene.glass {
            let b = batch.bounds.translated(offset);
            if !b.visible(planes) || self.walls.hides(b) {
                continue;
            }
            let index = (batch.start / stride) as usize - scene.glass_start;
            let mut visible = (0..batch.count).filter_map(|i| {
                let pane = scene.glass_bounds[index + i as usize].translated(offset);
                if !pane.visible(planes) || self.walls.hides(pane) {
                    return None;
                }
                Some((i, pane))
            });
            if let Some(axis) = sort_axis {
                for (i, pane) in visible {
                    self.glass.push(GlassDraw {
                        chunk,
                        mesh: batch.mesh,
                        start: batch.start + u64::from(i) * stride,
                        count: 1,
                        depth: axis.dot(((pane.min + pane.max) * 0.5).extend(1.)),
                    });
                }
            } else if let Some((first, _)) = visible.next() {
                // Trim both ends. Leave interior gaps to the depth test
                // so skipping a single pane never costs a new draw call.
                let last = visible.next_back().map_or(first, |(i, _)| i);
                self.glass.push(GlassDraw {
                    chunk,
                    mesh: batch.mesh,
                    start: batch.start + u64::from(first) * stride,
                    count: last - first + 1,
                    depth: 0.,
                });
            }
        }
    }

    pub fn update<'a>(
        &mut self,
        clip: Mat4,
        eye: [f32; 4],
        chunks: impl Iterator<Item = (IVec2, Vec3, &'a Scene, &'a [u8])> + Clone,
    ) {
        if self.camera == Some((clip, eye)) {
            return;
        }
        self.camera = Some((clip, eye));
        let walking = eye[3] > 0.;
        let eye = Vec3::from_slice(&eye);
        self.walls.clear(eye, clip);
        let near_floor = self
            .walls
            .near_floor()
            .filter(|&y| walking && y > 0. && eye.y >= 0.2);
        if walking {
            let rebuild = near_floor.is_some()
                && self.ground.tops.is_empty()
                && chunks.clone().any(|(_, _, s, _)| !s.water.is_empty());
            if rebuild {
                self.ground.tops.resize(SIDE * SIDE, 0.);
            }
            for (_, offset, scene, levels) in chunks.clone() {
                scene.walls.collect(&mut self.walls, eye, offset, levels);
                if rebuild {
                    self.ground.collect(&scene.walls, offset, levels);
                }
            }
        }

        // Only a common box tint can be instanced in arbitrary order.
        let mut panes = chunks.clone().filter(|(_, _, s, _)| !s.glass.is_empty());
        let sort_glass = panes.next().is_some_and(|(_, _, scene, _)| {
            scene.glass_tint.is_none()
                || panes.any(|(_, _, other, _)| other.glass_tint != scene.glass_tint)
        });
        let sort_axis = sort_glass.then(|| clip.row(2));
        self.glass.clear();
        self.water.clear();
        self.animated = false;
        self.underside_only = walking && eye.y < 0.;
        let planes = planes(clip);
        for (chunk, offset, scene, _) in chunks {
            self.collect_glass(chunk, offset, scene, &planes, sort_axis);
            // The near clip plane can cut away the sheet just before the eye
            // submerges. Keep the seabed light moving (see copy_surface).
            self.animated |= walking && eye.y < 0.2 && !scene.water.is_empty();
            for batch in &scene.water {
                let b = batch.bounds.translated(offset);
                if !b.visible(&planes)
                    || self.walls.hides(b)
                    || near_floor.is_some_and(|floor| self.ground.hides(eye, floor, b))
                {
                    continue;
                }
                // Only ordinary sea-level sheets become static. A raised
                // pool or waterfall can share a batch with a distant lake.
                let sea_level = b.min.y == 0. && b.max.y == 0.;
                self.underside_only &= sea_level;
                let closest = eye.xz().clamp(b.min.xz(), b.max.xz());
                self.animated |= !walking
                    || !sea_level
                    || eye.xz().distance_squared(closest) < DISTANT_WATER * DISTANT_WATER;
                // Preserve both culling gaps and the original blend order.
                if let Some(prev) = self.water.last_mut() {
                    let end = prev.start + u64::from(prev.count) * size_of::<Instance>() as u64;
                    if prev.chunk == chunk && end == batch.start {
                        prev.count += batch.count;
                        continue;
                    }
                }
                self.water.push(WaterDraw {
                    chunk,
                    start: batch.start,
                    count: batch.count,
                });
            }
        }
        if sort_glass {
            self.glass
                .sort_unstable_by(|a, b| b.depth.total_cmp(&a.depth));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::scene::{cube, perspective, Prepared};

    fn sheet(x: f32, z: f32) -> [f32; 11] {
        [0., x, -6., z, 8., 6., 8., 0., 0., 1., 4.]
    }

    fn scene(rows: &[[f32; 11]]) -> Scene {
        Scene::build(rows.as_flattened(), &[Bounds::from_vertices(&cube())], true)
    }

    fn camera(z: f32) -> (Mat4, [f32; 4]) {
        let eye = Vec3::new(4., 6., z);
        let clip = perspective(eye, eye + Vec3::new(0., -6., -28.), 1.2, 1.5, 0.);
        (clip, eye.extend(1.).into())
    }

    #[test]
    fn a_trunk_hides_whole_panes_but_keeps_partial_windows_in_one_draw() {
        let glass = crate::packed_material((7 << 14) | (7 << 11));
        let trunk = [0., 3., 0., -8., 2., 14., 2., 0.3, 0.1, 0., 0.];
        let pane = |x, z| [0., x, 3., z, 2., 5., 1., 0., 0., 1., glass];
        // The middle pair includes a window that straddles the trunk edge.
        let s = scene(&[
            trunk,
            pane(3., -52.),
            pane(12., -52.),
            pane(24., -52.),
            pane(3., -56.),
        ]);
        assert_eq!(s.glass.len(), 1);
        let batch = &s.glass[0];
        let stride = size_of::<Instance>() as u64;
        let mut v = Visibility::default();
        for (x, skip, count) in [(4., 1, 2), (24., 0, 4), (4., 1, 2)] {
            let eye = Vec3::new(x, 6., 0.);
            let clip = perspective(eye, eye - Vec3::Z, 1.2, 1.5, 0.);
            v.update(
                clip,
                eye.extend(1.).into(),
                std::iter::once((IVec2::ZERO, Vec3::ZERO, &s, &[][..])),
            );
            assert_eq!(v.glass.len(), 1);
            assert_eq!(v.glass[0].mesh, batch.mesh);
            assert_eq!(v.glass[0].start, batch.start + skip * stride);
            assert_eq!(v.glass[0].count, count);
            assert!(!v.animated);
        }
    }

    #[test]
    fn mixed_glass_sorts_across_chunks_and_discards_stale_draws() {
        let pane = |red| {
            scene(&[[
                0.,
                3.,
                3.,
                -12.,
                2.,
                5.,
                1.,
                red,
                0.,
                1.,
                crate::packed_material(4 << 14),
            ]])
        };
        let a = pane(0.);
        let b = pane(1.);
        let chunks = [
            (IVec2::ZERO, Vec3::ZERO, &a, &[][..]),
            (-IVec2::Y, -Vec3::Z * 64., &b, &[][..]),
        ];
        let (clip, eye) = camera(0.);
        let mut v = Visibility::default();
        v.update(clip, eye, chunks.into_iter());
        assert_eq!(
            v.glass.iter().map(|d| d.chunk).collect::<Vec<_>>(),
            [-IVec2::Y, IVec2::ZERO]
        );
        v.update(
            clip,
            eye,
            chunks.into_iter().inspect(|_| panic!("unexpected recull")),
        );
        v.invalidate();
        v.update(clip, eye, std::iter::empty());
        assert!(v.glass.is_empty());
    }

    #[test]
    fn a_bank_across_two_chunks_stops_waves_until_the_view_clears() {
        // The bank straddles x=0. Neither half covers the whole sheet.
        // The active columns have different heights and lie beyond REACH.
        let left = scene(&[[0., 56., -8., 0., 8., 16., 16., 0., 1., 0., 1.]]);
        let right = scene(&[[0., 0., -8., 0., 8., 17., 16., 0., 1., 0., 1.]]);
        let mut pool = sheet(-4., 24.);
        pool[10] = 6.;
        let fall = [0., -2., 0., 26., 4., 3., 0.2, 0., 0., 1., 7.];
        let river = scene(&[pool, fall]);
        let chunks = [
            (IVec2::splat(-1), Vec3::new(-64., 0., -64.), &left, &[][..]),
            (-IVec2::Y, -Vec3::Z * 64., &right, &[][..]),
            (-IVec2::Y * 2, -Vec3::Z * 128., &river, &[][..]),
        ];
        let mut v = Visibility::default();
        for (height, visible) in [(13.65, false), (50., true), (13.65, false)] {
            let eye = Vec3::new(0., height, 0.);
            let clip = perspective(eye, -100. * Vec3::Z, 1.2, 1.5, 0.);
            v.update(clip, eye.extend(1.).into(), chunks.into_iter());
            assert_eq!(v.animated, visible);
            assert_eq!(!v.water.is_empty(), visible);
        }
        let eye = Vec3::new(0., 13.65, 0.);
        let clip = perspective(eye, -100. * Vec3::Z, 1.2, 1.5, 0.);
        v.invalidate();
        v.update(clip, eye.extend(1.).into(), chunks.into_iter().skip(1));
        assert!(v.animated && !v.water.is_empty());
    }

    #[test]
    fn clipping_buried_sides_preserves_the_bank_but_not_a_floating_slab() {
        let meshes = [Bounds::from_vertices(&cube())];
        let eye = Vec3::new(0., 12., 0.);
        let clip = perspective(eye, -100. * Vec3::Z, 1.2, 1.5, 0.);
        for (base, visible) in [(-8., false), (5., true)] {
            let bank = [0., -8., base, -80., 16., 8. - base, 32., 0., 1., 0., 1.];
            let rows = [bank, sheet(-4., -104.)];
            let s = Prepared::with_selectors(rows.as_flattened(), &meshes, true, &[6 << 24, 0])
                .finish(&meshes, &[]);
            assert_eq!(s.walls.boxes[0].1.min.y, 6.);
            let mut v = Visibility::default();
            v.update(
                clip,
                eye.extend(1.).into(),
                std::iter::once((IVec2::ZERO, Vec3::ZERO, &s, &[][..])),
            );
            assert_eq!(v.animated, visible);
        }
    }

    #[test]
    fn banks_require_complete_active_ground_and_cover_the_entire_fall() {
        let left = [0., -8., -8., -80., 8., 16., 32., 0., 1., 0., 1.];
        let mut right = left;
        right[1] = 0.;
        let eye = Vec3::new(0., 12., 0.);
        let clip = perspective(eye, -100. * Vec3::Z, 1.2, 1.5, 0.);
        let mut v = Visibility::default();
        let mut visible = |right: [f32; 11], level: u8, height: f32| {
            let fall = [0., -2., 0., -102., 4., height, 0.2, 0., 0., 1., 7.];
            let rows = [left, right, fall];
            let meshes = [Bounds::from_vertices(&cube())];
            let s = Prepared::with_selectors(rows.as_flattened(), &meshes, true, &[0, 256, 0])
                .finish(&meshes, &[]);
            v.invalidate();
            v.update(
                clip,
                eye.extend(1.).into(),
                std::iter::once((IVec2::ZERO, Vec3::ZERO, &s, &[level][..])),
            );
            v.animated
        };
        assert!(!visible(right, 1, 3.));
        assert!(visible(right, 0, 3.));
        assert!(visible(right, 1, 9.));
        for (field, value) in [
            (1, 0.01), // gap between the two supports
            (2, 0.5),  // no solid base
            (5, 20.),  // camera height
            (10, 8.),  // picking only
            (10, crate::packed_material(7 << 11 | 7 << 14)),
        ] {
            let mut changed = right;
            changed[field] = value;
            assert!(visible(changed, 1, 3.), "field {field}");
        }
    }

    #[test]
    fn only_join_adjacent_visible_ranges_in_the_same_buffer() {
        let a = scene(&[
            sheet(0., -48.),
            sheet(0., -32.),
            sheet(0., 16.),
            sheet(16., -48.),
        ]);
        let b = scene(&[sheet(0., 0.)]);
        let mut v = Visibility::default();
        let (clip, eye) = camera(0.);
        let chunks = [
            (IVec2::ZERO, Vec3::ZERO, &a, &[][..]),
            (-IVec2::Y, -Vec3::Z * 64., &b, &[][..]),
        ];
        v.update(clip, eye, chunks.into_iter());
        let draws = v
            .water
            .iter()
            .map(|d| (d.chunk, d.start, d.count))
            .collect::<Vec<_>>();
        let stride = size_of::<Instance>() as u64;
        assert_eq!(
            draws,
            [
                (IVec2::ZERO, 0, 2),
                (IVec2::ZERO, 3 * stride, 1),
                (-IVec2::Y, 0, 1)
            ]
        );
        // No camera or local geometry change. A new light or wave phase
        // does not require looking at even the first chunk again.
        v.update(
            clip,
            eye,
            chunks.into_iter().inspect(|_| panic!("unexpected recull")),
        );
        assert!(v.animated);
        v.invalidate();
        v.update(clip, eye, std::iter::empty());
        assert!(!v.animated && v.water.is_empty());
    }

    #[test]
    fn distance_uses_nearest_horizontal_edge_and_preserves_raised_water() {
        let mut v = Visibility::default();
        let lake = scene(&[sheet(0., -124.)]);
        for (z, expected) in [(0., false), (-0.1, true), (0.1, false)] {
            let (clip, eye) = camera(z);
            v.update(
                clip,
                eye,
                std::iter::once((IVec2::ZERO, Vec3::ZERO, &lake, &[][..])),
            );
            assert_eq!(v.water.len(), 1);
            assert_eq!(v.animated, expected);
        }
        let mut spring = sheet(0., -124.);
        spring[2] += 2.;
        let elevated = scene(&[spring]);
        let (clip, eye) = camera(0.);
        v.update(
            clip,
            eye,
            std::iter::once((IVec2::ZERO, Vec3::ZERO, &elevated, &[][..])),
        );
        assert!(v.animated);
    }

    #[test]
    fn underside_pipeline_requires_a_submerged_camera_and_only_sea_level_sheets() {
        let mut v = Visibility::default();
        let mut underside = |y, rows: &[[f32; 11]]| {
            let eye = Vec3::new(4., y, 0.);
            let clip = perspective(eye, eye - Vec3::Z, 1.2, 1.5, 0.);
            let s = scene(rows);
            v.invalidate();
            v.update(
                clip,
                eye.extend(1.).into(),
                std::iter::once((IVec2::ZERO, Vec3::ZERO, &s, &[][..])),
            );
            assert!(!v.water.is_empty());
            v.underside_only
        };
        let lake = sheet(0., -32.);
        assert!(underside(-1., &[lake]));
        assert!(!underside(0., &[lake]));
        assert!(!underside(1., &[lake]));
        let mut other = sheet(8., -32.);
        other[2] += 2.;
        assert!(!underside(-1., &[lake, other]));
        other[10] = 7.;
        assert!(!underside(-1., &[lake, other]));
    }

    #[test]
    fn only_active_opaque_boxes_with_unbroken_faces_hide_water() {
        let left = [0., -28., -4., -3., 32., 20., 1., 1., 0., 0., 0.];
        let mut right = left;
        right[1] = 4.;
        let meshes = [Bounds::from_vertices(&cube()); 2];
        let (clip, eye) = camera(0.);
        let mut v = Visibility::default();
        let mut visible = |right: [f32; 11], level: u8| {
            let rows = [left, right, sheet(0., -32.)];
            let mut s =
                Prepared::with_selectors(rows.as_flattened(), &meshes, true, &[256, 256, 0])
                    .finish(&meshes, &[]);
            s.select(&[level]);
            v.invalidate();
            v.update(
                clip,
                eye,
                std::iter::once((IVec2::ZERO, Vec3::ZERO, &s, &[level][..])),
            );
            v.animated
        };
        assert!(!visible(right, 1));
        assert!(visible(right, 0)); // inactive at this detail
        for (field, value) in [
            (1, 4.01),
            (0, 1.),
            (10, crate::packed_material(7 << 11 | 7 << 14)),
            (10, 8.),
        ] {
            let mut changed = right;
            changed[field] = value;
            assert!(visible(changed, 1), "field {field}");
        }
    }
}
