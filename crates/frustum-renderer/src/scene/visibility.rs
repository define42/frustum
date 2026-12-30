//! Camera-only visibility. These lists contain buffer offsets, never GPU
//! handles. A local upload, detail change or window shift discards the key.
use super::{
    occlusion::{Occlusion, REACH},
    planes, selected, Bounds, Instance, Scene,
};
use glam::{IVec2, Mat4, Vec3, Vec3Swizzles};

// Keep in sync with the end of the horizontal fade in water_surface.
const DISTANT_WATER: f32 = 116.;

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
            self.boxes.push((selector & 0x00ff_ffff, b));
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

#[derive(Default)]
pub(crate) struct Visibility {
    camera: Option<(Mat4, [f32; 4])>,
    pub walls: Occlusion,
    pub water: Vec<WaterDraw>,
    pub animated: bool,
    pub underside_only: bool,
}

impl Visibility {
    pub fn invalidate(&mut self) {
        self.camera = None;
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
        if walking {
            for (_, offset, scene, levels) in chunks.clone() {
                scene.walls.collect(&mut self.walls, eye, offset, levels);
            }
        }

        self.water.clear();
        self.animated = false;
        self.underside_only = walking && eye.y < 0.;
        let planes = planes(clip);
        for (chunk, offset, scene, _) in chunks {
            // The near clip plane can cut away the sheet just before the eye
            // submerges. Keep the seabed light moving (see copy_surface).
            self.animated |= walking && eye.y < 0.2 && !scene.water.is_empty();
            for batch in &scene.water {
                let b = batch.bounds.translated(offset);
                if !b.visible(&planes) || self.walls.hides(b) {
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
