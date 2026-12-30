//! Cached 4 × 4 chunk pages for the walking brick layer. Only the GPU
//! instances and these per-chunk draw ranges survive the initial upload.
use crate::scene::{planes, Bounds, Instance};
use glam::{IVec2, Mat4, Vec2, Vec3, Vec4};
use std::{collections::BTreeMap, ops::Range};

pub const REACH: f32 = 1016.;
const STUDS: f32 = 64.;
const SIDE: usize = 4;
const RADIUS: i32 = (REACH / STUDS).ceil() as i32;
const WIDTH: usize = (2 * RADIUS + 1) as usize;

// Keep offsets precise at both ends of the signed world. The shader wraps the
// difference into ±8192 studs, well outside the visible brick radius.
pub fn origin(chunk: IVec2) -> Vec3 {
    let [x, z] = chunk.to_array().map(|n| n.rem_euclid(256) as f32 * STUDS);
    Vec3::new(x, 0., z)
}

/// One frame's ownership of the coarse landscape. Index relative to the
/// actual eye chunk, since the chase camera can cross a chunk before the player.
pub struct View {
    pub planes: [Vec4; 6],
    eye: Vec2,
    corner: IVec2,
    covered: [[bool; WIDTH]; WIDTH],
}

impl View {
    pub fn new(matrix: Mat4, eye: Vec3) -> Self {
        let eye = Vec2::new(eye.x, eye.z);
        Self {
            planes: planes(matrix),
            eye,
            corner: (eye / STUDS).floor().as_ivec2() - IVec2::splat(RADIUS),
            covered: [[false; WIDTH]; WIDTH],
        }
    }

    fn cell(&self, chunk: IVec2) -> Option<(usize, usize)> {
        let cell = chunk - self.corner;
        let (x, z) = (cell.x as usize, cell.y as usize);
        (x < WIDTH && z < WIDTH).then_some((x, z))
    }

    fn claim(&mut self, chunk: IVec2) -> bool {
        if chunk.abs().max_element() <= 2 {
            return false; // The detailed 5 × 5 scene owns this chunk.
        }
        let Some((x, z)) = self.cell(chunk) else {
            return false;
        };
        let min = chunk.as_vec2() * STUDS;
        let closest = self.eye.clamp(min, min + STUDS);
        if closest.distance_squared(self.eye) > REACH * REACH {
            return false;
        }
        self.covered[z][x] = true;
        true
    }

    pub fn covered(&self, chunk: IVec2) -> bool {
        chunk.abs().max_element() <= 2 || self.cell(chunk).is_some_and(|(x, z)| self.covered[z][x])
    }
}

/// Merge consecutive visible chunks that share the same design and buffer.
pub fn merged(
    ranges: impl Iterator<Item = (usize, Range<u32>)>,
) -> impl Iterator<Item = (usize, Range<u32>)> {
    let mut ranges = ranges.peekable();
    std::iter::from_fn(move || {
        let (mesh, mut range) = ranges.next()?;
        while let Some((_, next)) = ranges.next_if(|(id, r)| *id == mesh && r.start == range.end) {
            range.end = next.end;
        }
        Some((mesh, range))
    })
}

pub struct Page {
    bounds: [Bounds; SIDE * SIDE],
    batches: Vec<(usize, usize, Range<u32>)>,
}

impl Page {
    pub fn build(
        chunk: IVec2,
        records: &[f32],
        designs: &[u32],
        meshes: &[Bounds],
    ) -> Result<(Self, Vec<Instance>), &'static str> {
        let (rows, extra) = records.as_chunks::<11>();
        if !extra.is_empty() || chunk.x % SIDE as i32 != 0 || chunk.y % SIDE as i32 != 0 {
            return Err("Invalid brick page");
        }
        let base = origin(chunk);
        let mut bounds = [Bounds::EMPTY; SIDE * SIDE];
        let mut groups = BTreeMap::<_, Vec<Instance>>::new();
        for row in rows {
            let id = row[0] as usize;
            if id as f32 != row[0] || id > designs.len() {
                return Err("Invalid page design");
            }
            let mesh = if id == 0 { 0 } else { designs[id - 1] as usize };
            let mut instance = *bytemuck::from_bytes::<Instance>(bytemuck::cast_slice(&row[1..]));
            let [x, _, z] = instance.offset;
            let extent = 0.0..SIDE as f32 * STUDS;
            if !extent.contains(&x) || !extent.contains(&z) {
                return Err("Brick outside page");
            }
            // Ownership follows the placement origin, but cull the full mesh
            // even where a rotated roof extends into the neighbouring chunk.
            let cell = (x / STUDS) as usize + SIDE * (z / STUDS) as usize;
            bounds[cell].extend(*meshes.get(mesh).ok_or("Unknown page mesh")?, instance);
            instance.offset[0] += base.x;
            instance.offset[2] += base.z;
            groups.entry((mesh, cell)).or_default().push(instance);
        }
        let mut batches = Vec::with_capacity(groups.len());
        let mut instances = Vec::with_capacity(rows.len());
        for ((mesh, cell), group) in groups {
            let start = instances.len() as u32;
            instances.extend(group);
            batches.push((mesh, cell, start..instances.len() as u32));
        }
        Ok((Self { bounds, batches }, instances))
    }

    pub fn visible(
        &self,
        offset: IVec2,
        view: &mut View,
    ) -> impl Iterator<Item = (usize, Range<u32>)> + '_ {
        let shift = Vec3::new(offset.x as f32, 0., offset.y as f32) * STUDS;
        let mut visible = [false; SIDE * SIDE];
        for (i, bounds) in self.bounds.iter().enumerate() {
            let chunk = offset + IVec2::new((i % SIDE) as i32, (i / SIDE) as i32);
            // Even off-screen bricks replace their simplified terrain. A
            // taller approximation must not poke into the view above them.
            if bounds.min.x.is_finite() && view.claim(chunk) {
                visible[i] = Bounds {
                    min: bounds.min + shift,
                    max: bounds.max + shift,
                }
                .visible(&view.planes);
            }
        }
        merged(
            self.batches
                .iter()
                .filter(move |(_, cell, _)| visible[*cell])
                .map(|(mesh, _, range)| (*mesh, range.clone())),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::scene::{cube, perspective, Landscape, LANDSCAPE_STRIDE};

    fn view(eye: Vec3) -> View {
        View::new(perspective(eye, eye - Vec3::Z, 1., 1.5, 0.), eye)
    }

    #[test]
    fn exact_radius_uses_nearest_chunk_edge_and_the_chase_eye() {
        let mut v = view(Vec3::new(72., 12., 32.));
        assert!(v.claim(IVec2::new(17, 0))); // 17×64 − 72 is exactly 1016
        assert!(!v.claim(IVec2::new(17, 1)));
        assert!(!v.claim(IVec2::new(18, 0)));
        assert!(!v.claim(IVec2::new(-2, 2)));
        assert!(v.covered(IVec2::new(-2, 2)));
        assert!(!v.covered(IVec2::new(17, 1)));
        let mut v = view(Vec3::new(-8., 12., 32.));
        assert!(v.claim(IVec2::new(-17, 0)));
        assert!(!v.claim(IVec2::new(-17, -1)));
    }

    #[test]
    fn signed_page_rebases_keep_designs_and_fill_only_loaded_chunks() {
        let bounds = Bounds::from_vertices(&cube());
        let anchor = IVec2::new(268435452, -268435456);
        let rows = [
            [1., 0., 0., 0., 1., 1., 1., 0., 0., 1., 0.],
            [0., 0., 0., 64., 8., 1., 8., 1., 0., 0., 1.],
            [0., 0., 0., 0., 8., 1., 8., 1., 0., 0., 1.],
            [0., 0., 0., 128., 8., 1., 8., 1., 0., 0., 1.],
        ];
        let (page, instances) =
            Page::build(anchor, rows.as_flattened(), &[2], &[bounds; 3]).unwrap();
        let delta = Vec3::from(instances[1].offset) - origin(anchor + IVec2::new(0, 4));
        let wrapped = delta - 16384. * (delta / 16384.).round();
        assert_eq!(wrapped, Vec3::new(0., 0., -192.));
        let mut v = view(Vec3::ZERO);
        assert!(page
            .visible(IVec2::new(0, -4), &mut v)
            .eq([(0, 0..2), (2, 3..4)]));
        // A missing chunk still draws its skyline, while the brick page
        // suppresses the matching chunk even when the skyline reanchors.
        let mut triangles = [[0; 3 * LANDSCAPE_STRIDE]; 2];
        triangles[0][7] = (-8i8) as u8;
        triangles[1][7] = (-6i8) as u8;
        let sky = Landscape::build(triangles.as_flattened());
        assert!(sky.visible(&v, IVec2::new(0, 2)).eq(std::iter::once(0..3)));
        let mut next = view(Vec3::ZERO);
        assert!(page
            .visible(IVec2::new(0, -5), &mut next)
            .eq([(0, 0..3), (2, 3..4)]));
        let mut behind = view(Vec3::ZERO);
        assert_eq!(page.visible(IVec2::new(0, 4), &mut behind).count(), 0);
    }

    #[test]
    fn vertices_cross_wrap_and_page_boundaries_in_both_directions() {
        let a = origin(IVec2::new(-4, 256));
        let b = origin(IVec2::new(1, 255));
        let wrap = |v: Vec3| v - 16384. * (v / 16384.).round();
        assert_eq!(wrap(a - b), Vec3::new(-320., 0., 64.));
        assert_eq!(wrap(b - a), Vec3::new(320., 0., -64.));
    }
}
