//! Cached camera visibility and independent shadow draw lists. These lists
//! contain buffer offsets, never GPU handles. A local upload, detail change
//! or window shift discards the key.
use super::{
    chunk_offset,
    occlusion::{Occlusion, REACH},
    planes, selected, terrain, Bounds, Instance, Landscape, Scene,
};
use crate::page;
use glam::{IVec2, Mat4, Vec2, Vec3, Vec3Swizzles, Vec4};
use std::ops::Range;

// Keep in sync with the end of the horizontal fade in water_surface.
const DISTANT_WATER: f32 = 116.;

// Five walking chunks, eight plots per chunk, relative to the center chunk.
const PLOT: f32 = 8.;
const SIDE: usize = 5 * 8;
const ORIGIN: f32 = 2. * 8.;

// The low three selector bytes drive detail selection. Keep the physical
// bank height flag separate from membership in the shared terrain mesh.
const CLIPPED_BANK: u32 = 1 << 31;
const SHARED_SUPPORT: u32 = 1 << 30;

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
        shared: bool,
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
            let flags = if clipped_bank { CLIPPED_BANK } else { 0 }
                | if shared { SHARED_SUPPORT } else { 0 };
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

    fn clips_support(&self, near: Bounds, offset: Vec3, levels: &[u8]) -> bool {
        let local = near.translated(-offset);
        self.extent.is_some_and(|extent| extent.intersects(local))
            && self.boxes.iter().any(|&(selector, b)| {
                selector & SHARED_SUPPORT != 0 && b.intersects(local) && selected(selector, levels)
            })
    }

    fn collect(
        &self,
        walls: &mut Occlusion,
        eye: Vec3,
        offset: Vec3,
        levels: &[u8],
        skip_supports: bool,
    ) {
        let Some(extent) = self.extent else { return };
        let local = eye - offset;
        if local.distance_squared(local.clamp(extent.min, extent.max)) > REACH * REACH
            || !walls.overlaps(extent.translated(offset))
        {
            return;
        }
        for &(selector, mut b) in &self.boxes {
            if (!skip_supports || selector & SHARED_SUPPORT == 0) && selected(selector, levels) {
                // A sparse wall can extend thousands of studs to bedrock.
                // Rank and project a nearby slice so its remote midpoint
                // cannot displace the wall from the closest face tests.
                if selector & SHARED_SUPPORT != 0 && b.max.y - b.min.y > REACH {
                    let y = local.y.clamp(b.min.y, b.max.y);
                    b.min.y = b.min.y.max(y - 2. * PLOT);
                    b.max.y = b.max.y.min(y + 2. * PLOT);
                }
                walls.add(b.translated(offset));
            }
        }
    }
}

/// Solid geometry in draw order. Ranges index instances in a single upload.
/// Chunk spans avoid looking up a GPU buffer for every individual draw.
#[derive(Default)]
pub(crate) struct SolidDraws {
    pub terrain: Vec<(usize, Range<u32>)>,
    pub chunks: Vec<(IVec2, Range<usize>)>,
    pub batches: Vec<(usize, Range<u32>)>,
}

impl SolidDraws {
    pub fn update<'a>(
        &mut self,
        clip: Mat4,
        center: IVec2,
        chunks: impl Iterator<Item = (IVec2, &'a Scene)>,
        terrain: &terrain::Window,
        walls: Option<&Occlusion>,
    ) {
        let planes = planes(clip);
        let visible = |b: Bounds| b.visible(&planes) && !walls.is_some_and(|w| w.hides_solid(b));
        let offset = |key: IVec2| chunk_offset(key - center);
        self.terrain.clear();
        self.terrain
            .extend(terrain.visible(|key, b| visible(b.translated(offset(key)))));
        self.chunks.clear();
        self.batches.clear();
        for (key, scene) in chunks {
            let shift = offset(key);
            // Shadow casters use their own light frustum and coarse geometry.
            let batches = if walls.is_some() {
                &scene.batches[..]
            } else {
                scene.casters()
            };
            let first = self.batches.len();
            // Cull before joining. Even a single rejected instance must leave a gap.
            self.batches
                .extend(page::merged(batches.iter().filter_map(|b| {
                    if !visible(b.bounds.translated(shift)) {
                        return None;
                    }
                    let start = (b.start / size_of::<Instance>() as u64) as u32;
                    Some((b.mesh, start..start + b.count))
                })));
            if self.batches.len() != first {
                self.chunks.push((key, first..self.batches.len()));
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
    // Page uploads can change landscape ownership without changing local walls.
    distant_valid: bool,
    pub distant_glass: bool,
    pub landscape: Vec<Range<u32>>,
    pub water: Vec<WaterDraw>,
    pub glass: Vec<GlassDraw>,
    pub animated: bool,
    pub at_waterline: bool,
    pub underside_only: bool,
}

impl Visibility {
    pub fn invalidate(&mut self) {
        self.camera = None;
        self.ground.tops.clear();
        self.ground.peak = 0.;
    }

    pub fn invalidate_distant(&mut self) {
        self.distant_valid = false;
    }

    /// Keep ownership, visible page ranges and uncovered landscape together.
    /// They depend on the camera and geometry, independent of lighting or waves.
    pub fn update_distant<'a>(
        &mut self,
        pages: impl Iterator<Item = (IVec2, &'a mut page::Page)>,
        landscape: Option<(&Landscape, IVec2)>,
    ) {
        if self.distant_valid {
            return;
        }
        let (clip, eye) = self
            .camera
            .expect("local visibility precedes distant visibility");
        self.distant_glass = false;
        self.landscape.clear();
        if eye[3] > 0. {
            let mut view = page::View::new(clip, Vec3::from_slice(&eye));
            view.walls = Some(&self.walls);
            for (offset, page) in pages {
                page.cull(offset, &mut view);
                self.distant_glass |= page.has_visible_glass();
            }
            if let Some((landscape, offset)) = landscape {
                self.landscape.extend(landscape.visible(&view, offset));
            }
        }
        self.distant_valid = true;
    }

    fn collect_glass(
        &mut self,
        chunk: IVec2,
        offset: Vec3,
        scene: &Scene,
        planes: &[Vec4; 6],
        axis: Vec4,
        per_pane: bool,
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
            if per_pane {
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
                    depth: axis.dot(((b.min + b.max) * 0.5).extend(1.)),
                });
            }
        }
    }

    pub fn update<'a>(
        &mut self,
        clip: Mat4,
        eye: [f32; 4],
        chunks: impl Iterator<Item = (IVec2, Vec3, &'a Scene, &'a [u8])> + Clone,
    ) -> bool {
        if self.camera == Some((clip, eye)) {
            return false;
        }
        self.distant_valid = false;
        self.camera = Some((clip, eye));
        let walking = eye[3] > 0.;
        let eye = Vec3::from_slice(&eye);
        self.walls.clear(eye, clip);
        // The shared terrain mesh omits interior faces. If the near plane
        // clips its outer surface, a neighbouring support is no longer a
        // closed blocker. Check all chunks before adding any support, since
        // the missing face may be across a chunk boundary.
        let near = self.walls.near_bounds().filter(|_| walking);
        let skip_supports = near.is_some_and(|bounds| {
            chunks
                .clone()
                .any(|(_, offset, scene, levels)| scene.walls.clips_support(bounds, offset, levels))
        });
        let near_floor = near
            .map(|b| b.min.y)
            .filter(|&y| !skip_supports && y > 0. && eye.y >= 0.2);
        if walking {
            let rebuild = near_floor.is_some()
                && self.ground.tops.is_empty()
                && chunks.clone().any(|(_, _, s, _)| !s.water.is_empty());
            if rebuild {
                self.ground.tops.resize(SIDE * SIDE, 0.);
            }
            for (_, offset, scene, levels) in chunks.clone() {
                scene
                    .walls
                    .collect(&mut self.walls, eye, offset, levels, skip_supports);
                if rebuild {
                    self.ground.collect(&scene.walls, offset, levels);
                }
            }
            self.walls.finish();
        }

        // Matching box panes can stay in batches. Distance haze and
        // lighting still make the blend order between batches matter.
        let mut panes = chunks.clone().filter(|(_, _, s, _)| !s.glass.is_empty());
        let per_pane = panes.next().is_some_and(|(_, _, scene, _)| {
            scene.glass_tint.is_none()
                || panes.any(|(_, _, other, _)| other.glass_tint != scene.glass_tint)
        });
        let axis = clip.row(2);
        self.glass.clear();
        self.water.clear();
        self.animated = false;
        self.at_waterline = false;
        self.underside_only = walking && eye.y < 0.;
        let planes = planes(clip);
        for (chunk, offset, scene, _) in chunks {
            self.collect_glass(chunk, offset, scene, &planes, axis, per_pane);
            for batch in &scene.water {
                let b = batch.bounds.translated(offset);
                // A sheet at the eye can be clipped away while the bed is
                // still visible. The viewer resolves the exact cell and
                // volume inside these batch bounds, even on a mixed shore.
                if walking && eye.y < 0.2 && b.min.y <= 0. && b.max.y >= 0. {
                    self.at_waterline |=
                        eye.xz().cmpge(b.min.xz()).all() && eye.xz().cmplt(b.max.xz()).all();
                }
                if !b.visible(&planes)
                    || self.walls.hides_solid(b)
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
        // Equal depths must not inherit hash map iteration order. Each
        // upload has stable instance offsets even if mesh IDs change.
        self.glass.sort_unstable_by(|a, b| {
            b.depth
                .total_cmp(&a.depth)
                .then_with(|| a.chunk.to_array().cmp(&b.chunk.to_array()))
                .then_with(|| a.start.cmp(&b.start))
        });
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::scene::{cube, perspective, Batch, Prepared};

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
    fn solid_draws_keep_gaps_mesh_boundaries_and_separate_chunk_buffers() {
        let b = Bounds {
            min: Vec3::new(3., 4., -20.),
            max: Vec3::new(5., 6., -19.),
        };
        let s = Scene {
            batches: vec![
                Batch::new(0, b, 0..2),
                Batch::new(0, b, 2..4),
                Batch::new(0, b.translated(Vec3::X * 200.), 4..6),
                Batch::new(0, b, 6..8),
                Batch::new(1, b, 8..9),
            ],
            casters: Some(vec![Batch::new(2, b, 9..10)]),
            ..Scene::default()
        };
        let center = IVec2::new(-1024, 33);
        let next = center - IVec2::Y;
        let chunks = [(center, &s), (next, &s)];
        let mut draws = SolidDraws::default();
        let terrain = terrain::Window::default();
        let (clip, _) = camera(0.);
        draws.update(
            clip,
            center,
            chunks.into_iter(),
            &terrain,
            Some(&Occlusion::default()),
        );
        assert!(draws.terrain.is_empty());
        assert_eq!(draws.chunks, [(center, 0..3), (next, 3..6)]);
        for (_, span) in &draws.chunks {
            assert_eq!(
                draws.batches[span.clone()],
                [(0, 0..4), (0, 6..8), (1, 8..9)]
            );
        }
        draws.update(clip, center, chunks.into_iter(), &terrain, None);
        assert_eq!(draws.chunks, [(center, 0..1), (next, 1..2)]);
        assert_eq!(draws.batches, [(2, 9..10), (2, 9..10)]);
    }

    #[test]
    fn combined_walls_cull_local_solids_but_preserve_gaps_and_shadow_casters() {
        let clip = perspective(Vec3::ZERO, Vec3::Z, 1.2, 1.5, 0.);
        let center = IVec2::new(-7, 12);
        let key = center + IVec2::Y;
        let target = Bounds {
            min: Vec3::new(-26., -8., 100.),
            max: Vec3::new(26., 8., 122.),
        };
        // The middle range is covered by both walls together. The nearer
        // ranges project behind the same walls but extend in front of one.
        let near = Bounds {
            min: Vec3::new(-1., -0.4, 9.),
            max: Vec3::new(2., 0.4, 40.),
        };
        let local = |b: Bounds| b.translated(-chunk_offset(key - center));
        let scene = Scene {
            batches: vec![
                Batch::new(0, local(near), 0..1),
                Batch::new(0, local(target), 1..4),
                Batch::new(0, local(near), 4..5),
            ],
            ..Scene::default()
        };
        let mut draws = SolidDraws::default();
        let chunks = [(key, &scene)];
        let terrain = terrain::Window::default();
        let mut walls = Occlusion::default();
        // A gap smaller than one grid tile must reopen the middle range.
        for (edge, hidden) in [(0.8, true), (0.11, false)] {
            walls.clear(Vec3::ZERO, clip);
            walls.add(Bounds {
                min: Vec3::new(-4., -3., 5.),
                max: Vec3::new(edge, 3., 6.),
            });
            walls.add(Bounds {
                min: Vec3::new(0.3, -5., 10.),
                max: Vec3::new(6., 5., 12.),
            });
            assert!(!walls.hides(target));
            draws.update(clip, center, chunks.into_iter(), &terrain, Some(&walls));
            if hidden {
                assert_eq!(draws.batches, [(0, 0..1), (0, 4..5)]);
            } else {
                assert_eq!(draws.batches, [(0, 0..5)]);
            }
            draws.update(clip, center, chunks.into_iter(), &terrain, None);
            assert_eq!(draws.batches, [(0, 0..5)]);
        }
    }

    #[test]
    fn page_changes_refresh_landscape_ownership_without_rebuilding_local_visibility() {
        let key = IVec2::new(0, -4);
        let land = Landscape(vec![(key, 0., Vec3::new(64., 85., 64.), 0..6)]);
        let glass = crate::packed_material(4 << 14);
        let row = [0., 4., 4., 4., 1., 1., 1., 1., 1., 1., glass];
        let (mut page, _) =
            page::Page::build(key, &row, &[], &[Bounds::from_vertices(&cube())], &[]).unwrap();
        let mut v = Visibility::default();
        let (clip, eye) = camera(0.);
        let landscape = Some((&land, IVec2::ZERO));
        assert!(v.update(clip, eye, std::iter::empty()));
        v.update_distant(std::iter::once((key, &mut page)), landscape);
        assert!(v.distant_glass && v.landscape.is_empty());
        assert!(page.bricks(true).eq([(0, 0..1)]));
        assert!(!v.update(clip, eye, std::iter::empty()));
        v.update_distant(
            std::iter::from_fn(|| panic!("reculling a cached camera")),
            landscape,
        );
        assert!(v.distant_glass && v.landscape.is_empty());
        v.invalidate_distant();
        assert!(!v.update(clip, eye, std::iter::empty()));
        v.update_distant(std::iter::empty(), landscape);
        assert!(!v.distant_glass);
        assert!(v.landscape.iter().cloned().eq(std::iter::once(0..6)));
        v.invalidate_distant();
        v.update_distant(std::iter::empty(), Some((&land, -key)));
        assert!(v.landscape.is_empty());
        let (clip, eye) = camera(1.);
        assert!(v.update(clip, eye, std::iter::empty()));
        v.update_distant(std::iter::empty(), landscape);
        assert!(v.landscape.iter().cloned().eq(std::iter::once(0..6)));
        v.invalidate();
        assert!(v.update(clip, eye, std::iter::empty()));
    }

    #[test]
    fn clipping_an_active_support_opens_the_seam_across_chunks_but_keeps_walls() {
        use crate::scene::occlusion::Coverage;
        let meshes = [Bounds::from_vertices(&cube())];
        let bank = |z| [0., 0., -8., z, 8., 16., 8., 0., 1., 0., 1.];
        let wall = [0., 7., 0., 0., 2., 8., 1., 1., 0., 0., 0.];
        let front = Prepared::with_selectors(
            [bank(0.), wall].as_flattened(),
            &meshes,
            true,
            &[(21 << 24) | (1 << 8), 0],
        )
        .finish(&meshes, &[]);
        let back = Prepared::with_selectors(&bank(56.), &meshes, true, &[(21 << 24) | 56])
            .finish(&meshes, &[]);
        let target = Bounds {
            min: Vec3::new(3., 3., -100.),
            max: Vec3::new(5., 5., -99.),
        };
        let mut v = Visibility::default();
        for level in [1, 0] {
            let levels = [level];
            let mut chunks = [
                (-IVec2::Y, -Vec3::Z * 64., &back, &[][..]),
                (IVec2::ZERO, Vec3::ZERO, &front, &levels[..]),
            ];
            for _ in 0..2 {
                v.invalidate();
                for z in [8.02, 8.4, 8.02] {
                    let eye = Vec3::new(4., 4., z);
                    let clip = perspective(eye, eye - Vec3::Z, 1.2, 1.5, 0.);
                    v.update(clip, eye.extend(1.).into(), chunks.into_iter());
                    let clipped = level == 1 && z == 8.02;
                    assert_eq!(v.walls.hides(target), !clipped);
                    assert_eq!(
                        v.walls.distant(target),
                        if clipped {
                            Coverage::Clear
                        } else {
                            Coverage::Full
                        }
                    );
                    assert!(v.walls.hides(target.translated(Vec3::X * 56.)));
                }
                chunks.reverse();
            }
        }
    }

    #[test]
    fn matching_glass_batches_sort_by_depth_then_by_chunk_in_either_load_order() {
        let glass = crate::packed_material(4 << 14);
        let s = scene(&[28., 30.].map(|x| [0., x, 3., -120., 2., 4., 1., 1., 1., 1., glass]));
        let mut chunks = [
            (IVec2::ZERO, Vec3::ZERO, &s, &[][..]),
            (-IVec2::X, -Vec3::X * 64., &s, &[][..]),
            (-IVec2::Y, -Vec3::Z * 64., &s, &[][..]),
        ];
        let eye = Vec3::Y * 4.;
        let clip = perspective(eye, eye - Vec3::Z, 1.2, 1.5, 0.);
        for _ in 0..2 {
            let mut v = Visibility::default();
            v.update(clip, eye.extend(1.).into(), chunks.into_iter());
            assert!(v.glass.iter().map(|d| (d.chunk, d.count)).eq([
                (-IVec2::Y, 2),
                (-IVec2::X, 2),
                (IVec2::ZERO, 2)
            ]));
            chunks.reverse();
        }
    }

    #[test]
    fn equal_depth_glass_uses_upload_order_even_if_mesh_handles_change() {
        let meshes = [Bounds::from_vertices(&cube()); 3];
        let glass = crate::packed_material(4 << 14);
        let (clip, eye) = camera(0.);
        for [a, b] in [[1, 2], [2, 1]] {
            let rows = [a, b].map(|id| [id as f32, 3., 3., -12., 2., 4., 1., 1., 1., 1., glass]);
            let s = Scene::build(rows.as_flattened(), &meshes, true);
            let mut v = Visibility::default();
            v.update(
                clip,
                eye,
                std::iter::once((IVec2::ZERO, Vec3::ZERO, &s, &[][..])),
            );
            assert!(v.glass.iter().map(|d| d.mesh).eq([a, b]));
        }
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
    fn clipped_surface_keeps_bed_light_only_at_the_camera() {
        let water = scene(&[sheet(0., 0.)]);
        let mut v = Visibility::default();
        for (x, y, at_waterline) in [
            (4., -1., true),
            (4., 0.01, true),
            (4., 0.21, false),
            (8., -1., false),
            (-4., -1., false),
        ] {
            let eye = Vec3::new(x, y, 4.);
            let clip = perspective(eye, eye - Vec3::Y - 0.001 * Vec3::Z, 1., 1.5, 0.);
            v.update(
                clip,
                eye.extend(1.).into(),
                std::iter::once((IVec2::ZERO, Vec3::ZERO, &water, &[][..])),
            );
            assert_eq!(v.at_waterline, at_waterline, "{eye:?}");
            if y < 0. {
                assert!(v.water.is_empty() && !v.animated);
            }
        }
    }

    #[test]
    fn opaque_terrain_spans_hide_water_without_drawing_or_filling_the_cave() {
        let eye = Vec3::new(0., -2., 0.);
        let clip = perspective(eye, eye - Vec3::Z, 1.2, 1.5, 0.);
        let water = sheet(-4., -32.);
        let rock = |y, height, code| [0., -8., y, -10., 16., height, 8., 1., 1., 1., code];
        let visible = |rows: &[[f32; 11]]| {
            let s = scene(rows);
            assert!(s.batches.is_empty());
            let mut v = Visibility::default();
            v.update(
                clip,
                eye.extend(1.).into(),
                std::iter::once((IVec2::ZERO, Vec3::ZERO, &s, &[][..])),
            );
            v.animated
        };
        assert!(!visible(&[rock(-12., 20., 9.), water]));
        assert!(!visible(&[rock(-10916., 10924., 9.), water]));
        assert!(visible(&[rock(-12., 20., 8.), water]));
        assert!(visible(&[rock(-12., 8., 9.), rock(2., 6., 9.), water]));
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
