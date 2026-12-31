//! Shared sides of the walking terrain. Use the actual selected supports:
//! a separate cap shortens a column, and a shore can change its footprint.
use super::{selected, Bounds, Instance, Vertex};
use crate::page;
use glam::{IVec2, Vec3};
use std::ops::Range;

const SIDES: [IVec2; 4] = [IVec2::X, IVec2::NEG_X, IVec2::Y, IVec2::NEG_Y];

/// The orthographic shadow map sees the same sides of every positive-scale
/// box. Reuse the terrain masks so the GPU never fetches the opposite faces.
/// The default keeps all faces for the camera and inspection overlays.
#[derive(Clone, Copy, Default)]
pub(crate) struct BoxFaces {
    hidden: usize,
    skip_bottom: bool,
}

impl BoxFaces {
    pub fn for_light([x, y, z, _]: [f32; 4]) -> Self {
        // Keep both sides at grazing angles, including the noon crossing.
        const EPS: f32 = 0.002;
        let mut hidden = 0;
        for (i, face) in SIDES.iter().enumerate() {
            if x * face.x as f32 + z * (face.y as f32) < -EPS {
                hidden |= 1 << i;
            }
        }
        Self {
            hidden,
            skip_bottom: y > EPS,
        }
    }

    pub fn vertices(&self, ranges: &[Range<u32>; 16], shared: usize) -> Range<u32> {
        let mut range = ranges[shared | self.hidden].clone();
        // cube() emits -Y last and the shared-side masks preserve both lids.
        if self.skip_bottom {
            range.end -= 6;
        }
        range
    }
}

/// A single vertex buffer holds the sixteen subsets of the ordinary cube.
/// Preserve the original winding, rim data and triangle boundaries.
pub fn meshes() -> (Vec<Vertex>, [Range<u32>; 16]) {
    let cube = super::cube();
    let mut vertices = Vec::new();
    let ranges = std::array::from_fn(|mask| {
        let start = vertices.len() as u32;
        for face in cube.as_chunks::<6>().0 {
            let [x, _, z] = face[0].normal;
            let skip = SIDES
                .iter()
                .enumerate()
                .any(|(i, side)| mask & (1 << i) != 0 && side.as_vec2().to_array() == [x, z]);
            if !skip {
                vertices.extend_from_slice(face);
            }
        }
        start..vertices.len() as u32
    });
    (vertices, ranges)
}

#[derive(Default)]
pub struct Supports(Vec<(u32, Instance)>);

impl Supports {
    pub(super) fn insert(&mut self, selector: u32, instance: Instance) -> bool {
        let [plot, _, _, _] = selector.to_le_bytes();
        let [x, _, z] = instance.offset;
        // Only one full, aligned, opaque support can own a cell at each
        // detail level. Keep partial shore rectangles and special finishes
        // on the general path, even if they happen to touch this support.
        if plot >= 64
            || x != f32::from(plot % 8) * 8.
            || z != f32::from(plot / 8) * 8.
            || instance.scale[0] != 8.
            || instance.scale[2] != 8.
            || instance.material <= -128.
        {
            return false;
        }
        self.0.push((selector, instance));
        true
    }

    pub fn changed(&self, old: &[u8], new: &[u8]) -> bool {
        self.0
            .iter()
            .any(|&(s, _)| selected(s, old) != selected(s, new))
    }

    pub fn active<'a>(&'a self, levels: &'a [u8]) -> impl Iterator<Item = Instance> + 'a {
        self.0
            .iter()
            .filter_map(move |&(s, instance)| selected(s, levels).then_some(instance))
    }
}

struct Run {
    mask: usize,
    key: IVec2,
    bounds: Bounds,
    range: Range<u32>,
}

/// Keep one contiguous range per mask and chunk. Visible neighbours
/// sharing a design can use one draw even across chunk boundaries.
#[derive(Default)]
pub struct Window {
    runs: Vec<Run>,
    pub instances: Vec<Instance>,
    buckets: [Vec<(IVec2, Instance)>; 16],
}

impl Window {
    pub fn rebuild<'a>(
        &mut self,
        center: IVec2,
        chunks: impl Iterator<Item = (IVec2, &'a Supports, &'a [u8])>,
    ) {
        self.runs.clear();
        self.instances.clear();
        // Five walking chunks of eight plots, with a sentinel on each
        // edge. Subtract the origin before scaling signed coordinates.
        const WIDTH: usize = 5 * 8 + 2;
        let slot = |key: IVec2, instance: Instance| {
            let delta = key - center;
            if delta.abs().max_element() > 2 {
                return None;
            }
            let [x, _, z] = instance.offset;
            let col = 1 + (delta.x + 2) as usize * 8 + x as usize / 8;
            let row = 1 + (delta.y + 2) as usize * 8 + z as usize / 8;
            Some(row * WIDTH + col)
        };
        let mut spans = [(f32::INFINITY, f32::NEG_INFINITY); WIDTH * WIDTH];
        // Walk successive rows in opposite directions so adjoining visible
        // chunks can share a draw, independent of upload and hash order.
        // Sort the window's chunk references only when rebuilding the buffer.
        let mut chunks: Vec<_> = chunks.filter(|(_, s, _)| !s.0.is_empty()).collect();
        chunks.sort_unstable_by_key(|(key, _, _)| {
            (key.y, if key.y & 1 == 0 { key.x } else { !key.x })
        });
        for &(key, supports, levels) in &chunks {
            for instance in supports.active(levels) {
                if let Some(i) = slot(key, instance) {
                    let y = instance.offset[1];
                    spans[i] = (y, y + instance.scale[1]);
                }
            }
        }
        // Preserve the spatial order within each mask bucket.
        for (key, supports, levels) in chunks {
            for instance in supports.active(levels) {
                let mut mask = 0;
                if let Some(i) = slot(key, instance) {
                    let bottom = instance.offset[1];
                    let top = bottom + instance.scale[1];
                    for (bit, side) in SIDES.iter().enumerate() {
                        let j = i as i32 + side.x + side.y * WIDTH as i32;
                        let (lo, hi) = spans[j as usize];
                        if lo <= bottom && hi >= top {
                            mask |= 1 << bit;
                        }
                    }
                }
                self.buckets[mask].push((key, instance));
            }
        }
        for (mask, bucket) in self.buckets.iter_mut().enumerate() {
            for group in bucket.chunk_by(|a, b| a.0 == b.0) {
                let origin = page::origin(group[0].0);
                let start = self.instances.len() as u32;
                let mut bounds = Bounds::EMPTY;
                for &(_, mut instance) in group {
                    let p = Vec3::from(instance.offset);
                    bounds.min = bounds.min.min(p);
                    bounds.max = bounds.max.max(p + Vec3::from(instance.scale));
                    instance.offset = (p + origin).into();
                    self.instances.push(instance);
                }
                self.runs.push(Run {
                    mask,
                    key: group[0].0,
                    bounds,
                    range: start..self.instances.len() as u32,
                });
            }
            bucket.clear();
        }
    }

    pub fn visible<'a>(
        &'a self,
        visible: impl Fn(IVec2, Bounds) -> bool + 'a,
    ) -> impl Iterator<Item = (usize, Range<u32>)> + 'a {
        page::merged(
            self.runs
                .iter()
                .filter(move |run| visible(run.key, run.bounds))
                .map(|run| (run.mask, run.range.clone())),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn column(plot: u8, base: f32, top: f32) -> Instance {
        Instance {
            offset: [f32::from(plot % 8) * 8., base, f32::from(plot / 8) * 8.],
            scale: [8., top - base, 8.],
            paint: [1.; 3],
            material: 1.,
        }
    }

    #[test]
    fn shadow_boxes_omit_only_back_faces_in_every_terrain_mask() {
        let (vertices, ranges) = meshes();
        for tick in [1, 1200, 2399, 2400, 2401, 3200, 4799, 7200] {
            let light = crate::lighting::Lighting::new(tick, true, false);
            let sun = Vec3::from_slice(&light.sun);
            let faces = BoxFaces::for_light(light.sun);
            for (mask, full) in ranges.iter().enumerate() {
                let expected: Vec<_> = vertices[full.start as usize..full.end as usize]
                    .iter()
                    .filter(|v| Vec3::from(v.normal).dot(sun) >= -0.002)
                    .copied()
                    .collect();
                let range = faces.vertices(&ranges, mask);
                let actual = &vertices[range.start as usize..range.end as usize];
                assert_eq!(
                    bytemuck::cast_slice::<_, u8>(actual),
                    bytemuck::cast_slice::<_, u8>(&expected),
                    "tick {tick}, mask {mask}"
                );
            }
        }
    }

    #[test]
    fn every_side_mask_preserves_the_lids_and_only_exposed_normals() {
        let (vertices, ranges) = meshes();
        for (mask, range) in ranges.into_iter().enumerate() {
            assert_eq!(range.start % 6, 0);
            let faces = &vertices[range.start as usize..range.end as usize];
            assert_eq!(faces.len(), 6 * (6 - mask.count_ones() as usize));
            for axis in [Vec3::Y, Vec3::NEG_Y] {
                assert_eq!(
                    faces.iter().filter(|v| v.normal == axis.to_array()).count(),
                    6
                );
            }
            for (i, &side) in SIDES.iter().enumerate() {
                let n = [side.x as f32, 0., side.y as f32];
                let expected = if mask & (1 << i) == 0 { 6 } else { 0 };
                assert_eq!(faces.iter().filter(|v| v.normal == n).count(), expected);
            }
        }
    }

    #[test]
    fn only_a_full_height_neighbour_can_hide_a_side() {
        let mut s = Supports::default();
        for (plot, base, top) in [
            (9, -4., -1.),  // centre
            (8, -4., -1.),  // west, same height
            (10, -5., 0.),  // east, fully covers the centre
            (1, -3., 0.),   // north, starts too high
            (17, -4., -2.), // south, shorter than the centre
        ] {
            assert!(s.insert(plot.into(), column(plot, base, top)));
        }
        let mut w = Window::default();
        w.rebuild(IVec2::ZERO, std::iter::once((IVec2::ZERO, &s, &[][..])));
        let masks = w.visible(|_, _| true).collect::<Vec<_>>();
        assert_eq!(masks, [(0, 0..2), (1, 2..3), (3, 3..4), (8, 4..5)]);
        assert_eq!(w.instances[3].offset, [8., -4., 8.]);
        assert_eq!(w.instances[4].offset, [8., -4., 16.]);
    }

    #[test]
    fn visible_neighbours_merge_across_rows_in_either_upload_order() {
        let mut supports = Supports::default();
        assert!(supports.insert(9, column(9, 0., 4.)));
        let keys = [IVec2::ZERO, IVec2::NEG_Y, IVec2::NEG_X, IVec2::NEG_ONE];
        let mut window = Window::default();
        for order in [keys, [keys[3], keys[2], keys[1], keys[0]]] {
            window.rebuild(
                IVec2::ZERO,
                order.into_iter().map(|k| (k, &supports, &[][..])),
            );
            assert_eq!(
                window.visible(|key, _| key.x == -1).collect::<Vec<_>>(),
                [(0, 1..3)]
            );
            assert_eq!(
                window.visible(|key, _| key.x == 0).collect::<Vec<_>>(),
                [(0, 0..1), (0, 3..4)]
            );
        }
    }

    #[test]
    fn signed_chunk_seams_use_only_active_variants_and_reopen_on_eviction() {
        let mut left = Supports::default();
        let mut right = Supports::default();
        assert!(left.insert(7, column(7, 0., 4.)));
        assert!(right.insert(2 << 16, column(0, 0., 4.)));
        assert!(right.insert(2 << 8, column(0, 0., 3.)));
        assert!(!right.changed(&[0], &[1]));
        assert!(right.changed(&[0], &[2]));
        let mut w = Window::default();
        for cx in [0, -(1 << 28) + 1, (1 << 28) - 1] {
            let e = IVec2::new(cx, 0);
            let west = (e - IVec2::X, &left, &[][..]);
            for (level, expected) in [(0, [1, 2]), (2, [0, 2])] {
                w.rebuild(e, [west, (e, &right, &[level][..])].into_iter());
                assert_eq!(
                    w.visible(|_, _| true).map(|p| p.0).collect::<Vec<_>>(),
                    expected
                );
                assert_eq!(w.instances[0].offset[0], page::origin(west.0).x + 56.);
                assert_eq!(w.visible(|key, _| key == e).count(), 1);
            }
            w.rebuild(e, std::iter::once(west));
            assert_eq!(w.visible(|_, _| true).collect::<Vec<_>>(), [(0, 0..1)]);
        }
        w.rebuild(IVec2::ZERO, std::iter::empty());
        assert!(w.instances.is_empty() && w.runs.is_empty());
    }

    #[test]
    fn partial_rectangles_and_special_finishes_stay_in_the_regular_batches() {
        let mut s = Supports::default();
        let mut piece = column(0, 0., 4.);
        assert!(!s.insert(1, piece));
        piece.scale[2] = 4.;
        assert!(!s.insert(0, piece));
        piece.scale[2] = 8.;
        piece.material = crate::packed_material(7 << 14);
        assert!(!s.insert(0, piece));
    }
}
