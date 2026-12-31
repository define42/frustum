//! Cached 4 × 4 chunk pages for the walking brick layer. Only the GPU
//! instances and bounds for the existing draw ranges survive the initial upload.
use crate::scene::{
    occlusion::{Coverage, Occlusion},
    planes, Bounds, GlassOrder, Instance, Vertex,
};
use bytemuck::{bytes_of, cast_slice, pod_read_unaligned, Pod, Zeroable};
use glam::{IVec2, Mat4, Vec2, Vec3, Vec4};
use std::{collections::BTreeMap, ops::Range};

#[path = "../../frustum-world/src/grid.rs"]
mod grid;

const STUDS: f32 = grid::STUDS as f32;
pub const REACH: f32 = grid::LOCAL_REACH as f32;
const SIDE: usize = grid::PAGE_CHUNKS as usize;
// Include the chunk ending exactly at the negative edge of the radius.
const RADIUS: i32 = grid::LOCAL_REACH / grid::STUDS + 1;
const WIDTH: usize = (2 * RADIUS + 1) as usize;
const OWNER_STRIDE: f32 = (1 << 18) as f32;

// Ordinary swung doors use -(cell + 1). On a finished door, the same
// one-based owner sits above the biased 17-bit finish. Strip it before
// classifying the instance, since the GPU reuses bit 18 for page glass.
fn mounting_cell(material: &mut f32) -> Result<Option<usize>, &'static str> {
    let owner = if *material <= -OWNER_STRIDE {
        let n = (-*material / OWNER_STRIDE).floor();
        *material += n * OWNER_STRIDE;
        let bits = -*material - 128.;
        if !(0. ..(1 << 17) as f32).contains(&bits) || bits.fract() != 0. {
            return Err("Invalid brick finish");
        }
        n
    } else if *material > -128. && *material < 0. {
        let n = -*material;
        *material = 0.;
        n
    } else {
        return Ok(None);
    };
    if !(1. ..=(SIDE * SIDE) as f32).contains(&owner) || owner.fract() != 0. {
        return Err("Invalid brick owner");
    }
    Ok(Some(owner as usize - 1))
}

// Keep offsets precise at both ends of the signed world. The shader wraps the
// difference into ±8192 studs, well outside the visible brick radius.
pub fn origin(chunk: IVec2) -> Vec3 {
    let [x, z] = chunk.to_array().map(|n| n.rem_euclid(256) as f32 * STUDS);
    Vec3::new(x, 0., z)
}

/// One quad per opposite face pair of a perspective-view opaque box. Keep the
/// positive face and store the opposite corners in the unused rim fields.
/// The first slot marks a pair in the gap between convex and concave rims.
/// Painted meshes use the same gap only in the fourth slot.
pub fn camera_cube() -> Vec<Vertex> {
    let mut vertices = Vec::with_capacity(18);
    for pair in crate::scene::cube().as_chunks::<12>().0 {
        let (positive, negative) = pair.split_at(6);
        for (&front, back) in positive.iter().zip(negative) {
            let [x, y, z] = back.position.map(|p| p as i16 * i16::MAX);
            vertices.push(Vertex {
                edges: [-256, x, y, z],
                ..front
            });
        }
    }
    vertices
}

/// One frame's ownership of the coarse landscape. Index relative to the
/// actual eye chunk, since the chase camera can cross a chunk before the player.
pub struct View<'a> {
    planes: [Vec4; 6],
    pub walls: Option<&'a Occlusion>,
    eye: Vec2,
    corner: IVec2,
    covered: [[bool; WIDTH]; WIDTH],
}

impl View<'_> {
    pub fn new(matrix: Mat4, eye: Vec3) -> Self {
        let eye = Vec2::new(eye.x, eye.z);
        Self {
            planes: planes(matrix),
            walls: None,
            eye,
            corner: (eye / STUDS).floor().as_ivec2() - IVec2::splat(RADIUS),
            covered: [[false; WIDTH]; WIDTH],
        }
    }

    fn coverage(&self, bounds: Bounds) -> Coverage {
        self.walls
            .map_or(Coverage::Clear, |walls| walls.distant(bounds))
    }

    pub fn visible(&self, bounds: Bounds) -> bool {
        bounds.visible(&self.planes) && self.coverage(bounds) != Coverage::Full
    }

    // Only called after passing the positive corner test in Bounds::visible.
    fn crosses_plane(&self, bounds: Bounds) -> bool {
        self.planes.iter().any(|plane| {
            let n = plane.truncate();
            let corner = Vec3::select(n.cmpge(Vec3::ZERO), bounds.min, bounds.max);
            n.dot(corner) + plane.w < 0.
        })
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

// The worker and GPU share this layout. A face occupies 16 bytes regardless
// of its area. The six vertices are expanded in the vertex shader.
#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct Face {
    corner: [i16; 3],
    flags: u16,
    span: [u16; 2],
    paint: [u8; 4],
}

pub const FACE_STRIDE: usize = size_of::<Face>();

impl Face {
    fn bounds(&self, cell: usize) -> Result<Bounds, &'static str> {
        let direction = usize::from(self.flags & 7);
        if cell >= SIDE * SIDE || direction >= 6 || self.span.contains(&0) || self.paint[3] > 4 {
            return Err("Invalid brick face");
        }
        let axis = direction / 2;
        let mut min = Vec3::from_array(self.corner.map(f32::from));
        let mut max = min;
        max[(axis + 1) % 3] += f32::from(self.span[0]);
        max[(axis + 2) % 3] += f32::from(self.span[1]);
        let x = (cell % SIDE) as f32 * STUDS;
        let z = (cell / SIDE) as f32 * STUDS;
        if min.x < x || min.z < z || max.x > x + STUDS || max.z > z + STUDS {
            return Err("Brick face outside chunk");
        }
        min.y /= 3.;
        max.y /= 3.;
        Ok(Bounds { min, max })
    }
}

struct Batch {
    mesh: usize,
    cell: usize,
    bounds: Bounds,
    range: Range<u32>,
}

pub struct Page {
    bounds: [Bounds; SIDE * SIDE],
    multiple_ranges: [bool; SIDE * SIDE],
    batches: Vec<Batch>,
    glass_start: usize,
    face_bounds: [Bounds; SIDE * SIDE],
    face_ranges: [Range<u32>; SIDE * SIDE],
    pub face_offset: u64,
    face_draws: Vec<Range<u32>>,
    draws: Vec<(usize, Range<u32>)>,
    glass_draws: usize,
}

impl Page {
    pub fn build(
        chunk: IVec2,
        records: &[f32],
        designs: &[u32],
        meshes: &[Bounds],
        packed: &[u8],
    ) -> Result<(Self, Vec<u8>), &'static str> {
        let (rows, extra) = records.as_chunks::<11>();
        let (faces, tail) = packed.as_chunks::<FACE_STRIDE>();
        if !extra.is_empty()
            || !tail.is_empty()
            || chunk.x % SIDE as i32 != 0
            || chunk.y % SIDE as i32 != 0
        {
            return Err("Invalid brick page");
        }
        let base = origin(chunk);
        let mut bounds = [Bounds::EMPTY; SIDE * SIDE];
        let mut multiple_ranges = [false; SIDE * SIDE];
        let mut groups = BTreeMap::new();
        let mut order = GlassOrder::default();
        for row in rows {
            let id = row[0] as usize;
            if id as f32 != row[0] || id > designs.len() {
                return Err("Invalid page design");
            }
            let mesh = if id == 0 { 0 } else { designs[id - 1] as usize };
            let mut instance = *bytemuck::from_bytes::<Instance>(bytemuck::cast_slice(&row[1..]));
            let [x, _, z] = instance.offset;
            // A door can swing across a chunk or page edge. Keep its mount
            // as owner and use the actual posed mesh for culling.
            let mount = if id == 0 {
                None
            } else {
                mounting_cell(&mut instance.material)?
            };
            let cell = if let Some(cell) = mount {
                let near = -4.0..STUDS + 4.;
                if !near.contains(&(x - (cell % SIDE) as f32 * STUDS))
                    || !near.contains(&(z - (cell / SIDE) as f32 * STUDS))
                {
                    return Err("Brick outside mounting chunk");
                }
                cell
            } else {
                let extent = 0.0..SIDE as f32 * STUDS;
                if !extent.contains(&x) || !extent.contains(&z) {
                    return Err("Brick outside page");
                }
                (x / STUDS) as usize + SIDE * (z / STUDS) as usize
            };
            let glass = crate::is_transparent(instance.material);
            let (batch, group) = groups
                .entry((glass, order.key(mesh, glass), cell))
                .or_insert_with(|| (Bounds::EMPTY, Vec::new()));
            batch.extend(*meshes.get(mesh).ok_or("Unknown page mesh")?, instance);
            instance.offset[0] += base.x;
            instance.offset[2] += base.z;
            if glass {
                // The glass shader also draws local bricks. Bit 18 selects
                // wrapped page coordinates even in a camera-relative scene.
                instance.material -= OWNER_STRIDE;
            }
            group.push(instance);
        }
        let mut batches = Vec::with_capacity(groups.len());
        // Both streams share a single GPU upload. Bind the appropriate byte
        // range for each pipeline with a zero first-instance index for WebGL.
        let face_offset = rows.len() * size_of::<Instance>();
        let mut data = Vec::with_capacity(face_offset + packed.len());
        let mut start = 0;
        let mut glass_start = groups.len();
        for ((glass, (_, mesh), cell), (batch, group)) in groups {
            if glass {
                glass_start = glass_start.min(batches.len());
            }
            let end = start + group.len() as u32;
            data.extend_from_slice(cast_slice(&group));
            multiple_ranges[cell] = bounds[cell].min.x.is_finite();
            bounds[cell].include(batch);
            batches.push(Batch {
                mesh,
                cell,
                bounds: batch,
                range: start..end,
            });
            start = end;
        }
        let mut face_bounds = [Bounds::EMPTY; SIDE * SIDE];
        let mut face_ranges = std::array::from_fn(|_| 0..0);
        for (i, row) in faces.iter().enumerate() {
            let mut face: Face = pod_read_unaligned(row);
            let cell = usize::from(face.flags >> 3);
            let b = face.bounds(cell)?;
            face_bounds[cell].include(b);
            let range = &mut face_ranges[cell];
            if range.end == 0 {
                range.start = i as u32;
            } else if range.end != i as u32 {
                return Err("Brick faces must be grouped by chunk");
            }
            range.end = i as u32 + 1;
            face.corner[0] += base.x as i16;
            face.corner[2] += base.z as i16;
            data.extend_from_slice(bytes_of(&face));
        }
        for (i, face) in face_bounds.iter().enumerate() {
            if face.min.x.is_finite() {
                multiple_ranges[i] = bounds[i].min.x.is_finite();
                bounds[i].include(*face);
            }
        }
        Ok((
            Self {
                bounds,
                multiple_ranges,
                batches,
                glass_start,
                face_bounds,
                face_ranges,
                face_offset: face_offset as u64,
                face_draws: Vec::new(),
                draws: Vec::new(),
                glass_draws: 0,
            },
            data,
        ))
    }

    /// Keep ownership at chunk granularity. Refine only existing draw ranges
    /// where a frustum plane or a wall could separate their visibility.
    pub fn cull(&mut self, offset: IVec2, view: &mut View) {
        let shift = Vec3::new(offset.x as f32, 0., offset.y as f32) * STUDS;
        let mut visible = [false; SIDE * SIDE];
        let mut refine = [false; SIDE * SIDE];
        self.face_draws.clear();
        self.draws.clear();
        self.glass_draws = 0;
        for (i, bounds) in self.bounds.iter().enumerate() {
            let chunk = offset + IVec2::new((i % SIDE) as i32, (i / SIDE) as i32);
            // Even off-screen bricks replace their simplified terrain. A
            // taller approximation must not poke into the view above them.
            if !bounds.min.x.is_finite() || !view.claim(chunk) {
                continue;
            }
            let parent = bounds.translated(shift);
            if !parent.visible(&view.planes) {
                continue;
            }
            let coverage = view.coverage(parent);
            if coverage == Coverage::Full {
                continue;
            }
            visible[i] = true;
            refine[i] = self.multiple_ranges[i]
                && (coverage == Coverage::Partial || view.crosses_plane(parent));
            let faces = &self.face_ranges[i];
            if !faces.is_empty()
                && (!refine[i] || view.visible(self.face_bounds[i].translated(shift)))
            {
                if let Some(last) = self
                    .face_draws
                    .last_mut()
                    .filter(|last| last.end == faces.start)
                {
                    last.end = faces.end;
                } else {
                    self.face_draws.push(faces.clone());
                }
            }
        }
        if !visible.contains(&true) {
            return;
        }
        // Keep the accepted, merged draws for cached water frames and overlays.
        // Never join across the opaque/glass boundary, even for the same mesh.
        let select = |batch: &Batch| {
            let i = batch.cell;
            (visible[i] && (!refine[i] || view.visible(batch.bounds.translated(shift))))
                .then(|| (batch.mesh, batch.range.clone()))
        };
        let (solid, glass) = self.batches.split_at(self.glass_start);
        self.draws.extend(merged(solid.iter().filter_map(select)));
        self.glass_draws = self.draws.len();
        self.draws.extend(merged(glass.iter().filter_map(select)));
    }

    pub fn has_visible_glass(&self) -> bool {
        self.glass_draws < self.draws.len()
    }

    pub fn bricks(&self, glass: bool) -> impl Iterator<Item = (usize, Range<u32>)> + '_ {
        let range = if glass {
            self.glass_draws..self.draws.len()
        } else {
            0..self.glass_draws
        };
        self.draws[range].iter().cloned()
    }

    pub fn faces(&self) -> impl Iterator<Item = Range<u32>> + '_ {
        self.face_draws.iter().cloned()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::scene::{cube, perspective, Landscape, LANDSCAPE_STRIDE};

    fn view(eye: Vec3) -> View<'static> {
        View::new(perspective(eye, eye - Vec3::Z, 1., 1.5, 0.), eye)
    }

    #[test]
    fn camera_cube_preserves_both_windings_and_normals_on_all_axes() {
        let full = cube();
        let compact = camera_cube();
        assert_eq!(compact.len(), 18);
        for (face, pair) in compact
            .as_chunks::<6>()
            .0
            .iter()
            .zip(full.as_chunks::<12>().0)
        {
            for (i, v) in face.iter().enumerate() {
                assert_eq!(v.position, pair[i].position);
                assert_eq!(v.normal, pair[i].normal);
                let [tag, x, y, z] = v.edges;
                let snorm = |n| f32::from(n) / f32::from(i16::MAX);
                assert!(snorm(tag) < 0. && snorm(tag) > -1. / 64.);
                assert_eq!([x, y, z].map(snorm), pair[i + 6].position);
                assert_eq!(v.normal.map(|n| -n), pair[i + 6].normal);
            }
        }
    }

    #[test]
    fn exact_radius_uses_nearest_chunk_edge_and_the_chase_eye() {
        let mut v = view(Vec3::new(64., 12., 32.));
        for x in [-6, 7] {
            assert!(v.claim(IVec2::new(x, 0)));
            assert!(v.covered(IVec2::new(x, 0)));
            assert!(!v.claim(IVec2::new(x, 1)));
            assert!(!v.covered(IVec2::new(x, 1)));
        }
        assert!(!v.claim(IVec2::new(-2, 2)));
        assert!(v.covered(IVec2::new(-2, 2)));
        assert!(!view(Vec3::new(63., 12., 32.)).claim(IVec2::new(7, 0)));
        assert!(!view(Vec3::new(65., 12., 32.)).claim(IVec2::new(-6, 0)));
    }

    #[test]
    fn glass_uses_the_same_visible_cells_in_a_separate_draw() {
        let bounds = Bounds::from_vertices(&cube());
        let glass = crate::packed_material((4 << 14) | (1 << 11));
        let metal = crate::packed_material((7 << 14) | (1 << 7));
        let rows = [glass, metal].map(|m| [0., 0., 0., 0., 1., 1., 1., 1., 1., 1., m]);
        let (mut page, data) =
            Page::build(IVec2::new(0, -4), rows.as_flattened(), &[], &[bounds], &[]).unwrap();
        let last: Instance = pod_read_unaligned(&data[size_of::<Instance>()..]);
        assert_eq!(last.material, glass - (1 << 18) as f32);
        page.cull(IVec2::new(0, -4), &mut view(Vec3::ZERO));
        assert!(page.has_visible_glass());
        assert!(page.bricks(false).eq([(0, 0..1)]));
        assert!(page.bricks(true).eq([(0, 1..2)]));
        page.cull(IVec2::ZERO, &mut view(Vec3::ZERO));
        assert!(!page.has_visible_glass());
        assert!(page.bricks(true).next().is_none());
    }

    #[test]
    fn glass_designs_keep_their_order_when_mesh_handles_change() {
        let anchor = IVec2::new(0, -4);
        let meshes = [Bounds::from_vertices(&cube()); 3];
        let glass = crate::packed_material(4 << 14);
        let rows = [1., 2., 1.].map(|id| [id, 2., 0., 0., 1., 1., 1., 1., 1., 1., glass]);
        for designs in [[1, 2], [2, 1], [1, 1]] {
            let (mut page, _) =
                Page::build(anchor, rows.as_flattened(), &designs, &meshes, &[]).unwrap();
            page.cull(anchor, &mut view(Vec3::ZERO));
            let [a, b] = designs.map(|id| id as usize);
            if a == b {
                assert!(page.bricks(true).eq([(a, 0..3)]));
            } else {
                assert!(page.bricks(true).eq([(a, 0..2), (b, 2..3)]));
            }
        }
    }

    #[test]
    fn edge_chunks_refine_faces_meshes_and_glass_without_changing_ownership() {
        let anchor = IVec2::new(0, -4);
        let bounds = Bounds::from_vertices(&cube());
        let glass = crate::packed_material((4 << 14) | (1 << 11));
        let rows = [
            [0., 4., 0., 4., 1., 1., 1., 1., 1., 1., 0.],
            [0., 4., 0., 68., 1., 1., 1., 1., 1., 1., 0.],
            [1., 36., 0., 4., 1., 1., 1., 1., 1., 1., 0.],
            [0., 56., 0., 4., 1., 1., 1., 1., 1., 1., glass],
        ];
        let floor = Face {
            corner: [20, 0, 4],
            flags: 3,
            span: [4, 4],
            paint: [1, 2, 3, 0],
        };
        let (mut page, _) = Page::build(
            anchor,
            rows.as_flattened(),
            &[1],
            &[bounds; 2],
            bytes_of(&floor),
        )
        .unwrap();
        let clip = |left, right| {
            View::new(
                Mat4::orthographic_rh(left, right, -5., 5., 0.08, 1000.),
                Vec3::ZERO,
            )
        };
        page.cull(anchor, &mut clip(0., 10.));
        assert!(page.bricks(false).eq([(0, 0..2)]));
        assert!(page.faces().next().is_none() && page.bricks(true).next().is_none());
        page.cull(anchor, &mut clip(18., 26.));
        assert!(page.faces().eq(std::iter::once(0..1)));
        assert!(page.bricks(false).next().is_none() && page.bricks(true).next().is_none());
        page.cull(anchor, &mut clip(49., 62.));
        assert!(page.bricks(true).eq([(0, 3..4)]));
        assert!(page.faces().next().is_none() && page.bricks(false).next().is_none());
        let mut gap = clip(10., 14.);
        page.cull(anchor, &mut gap);
        assert!(gap.covered(anchor));
        assert!(page.faces().next().is_none());
        assert!(page.bricks(false).next().is_none() && page.bricks(true).next().is_none());
        page.cull(anchor, &mut clip(-2., 65.));
        assert!(page.bricks(false).eq([(0, 0..2), (1, 2..3)]));
        assert!(page.faces().eq(std::iter::once(0..1)));
        assert!(page.bricks(true).eq([(0, 3..4)]));
    }

    #[test]
    fn partial_wall_coverage_skips_a_face_but_keeps_glass_in_the_same_chunk() {
        let anchor = IVec2::new(0, -4);
        let glass = crate::packed_material(4 << 14);
        let pane = [0., 63., 0., 40., 1., 24., 1., 1., 1., 1., glass];
        let face = Face {
            corner: [12, 0, 40],
            flags: 5,
            span: [38, 72],
            paint: [1, 2, 3, 0],
        };
        let (mut page, _) = Page::build(
            anchor,
            &pane,
            &[],
            &[Bounds::from_vertices(&cube())],
            bytes_of(&face),
        )
        .unwrap();
        let eye = Vec3::new(32., 12., 32.);
        let clip = perspective(eye, eye - Vec3::Z, 1., 1.5, 0.);
        let mut walls = Occlusion::default();
        for count in [1, 2, 0] {
            walls.clear(eye, clip);
            for (x, z, end) in [(24., 19., 32.5), (31., 11., 34.)].into_iter().take(count) {
                walls.add(Bounds {
                    min: Vec3::new(x, 0., z),
                    max: Vec3::new(end, 24., z + 1.),
                });
            }
            let mut view = View::new(clip, eye);
            view.walls = Some(&walls);
            page.cull(anchor, &mut view);
            assert!(view.covered(anchor));
            assert!(page.bricks(true).eq([(0, 0..1)]));
            assert_eq!(page.faces().count(), usize::from(count != 2));
        }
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
        let (mut page, data) =
            Page::build(anchor, rows.as_flattened(), &[2], &[bounds; 3], &[]).unwrap();
        let second: Instance =
            pod_read_unaligned(&data[size_of::<Instance>()..2 * size_of::<Instance>()]);
        let delta = Vec3::from(second.offset) - origin(anchor + IVec2::new(0, 4));
        let wrapped = delta - 16384. * (delta / 16384.).round();
        assert_eq!(wrapped, Vec3::new(0., 0., -192.));
        let mut v = view(Vec3::ZERO);
        page.cull(IVec2::new(0, -4), &mut v);
        assert!(page.bricks(false).eq([(0, 0..2), (2, 3..4)]));
        // A missing chunk still draws its skyline, while the brick page
        // suppresses the matching chunk even when the skyline reanchors.
        let mut triangles = [[0; 3 * LANDSCAPE_STRIDE]; 2];
        triangles[0][7] = (-8i8) as u8;
        triangles[1][7] = (-6i8) as u8;
        let sky = Landscape::build(triangles.as_flattened());
        assert!(sky.visible(&v, IVec2::new(0, 2)).eq(std::iter::once(0..3)));
        let mut next = view(Vec3::ZERO);
        page.cull(IVec2::new(0, -5), &mut next);
        assert!(page.bricks(false).eq([(0, 0..3), (2, 3..4)]));
        let mut behind = view(Vec3::ZERO);
        page.cull(IVec2::new(0, 4), &mut behind);
        assert_eq!(page.bricks(false).count(), 0);
    }

    #[test]
    fn swung_leaves_keep_their_mount_across_chunk_and_page_edges() {
        let bounds = Bounds::from_vertices(&cube());
        let build = |x, owner| {
            Page::build(
                IVec2::ZERO,
                &[1., x, 1., 2., 1., 1., 1., 0., 1., 0., owner],
                &[1],
                &[bounds; 2],
                &[],
            )
        };
        for (x, cell) in [(-0.35, 0), (63.65, 1), (257.35, 3)] {
            let (page, data) = build(x, -(cell as f32 + 1.)).unwrap();
            assert_eq!(page.bounds[cell].min.x, x);
            let instance: Instance = pod_read_unaligned(&data);
            assert_eq!(instance.offset[0], x);
            assert_eq!(instance.material, 0.);
        }
        assert!(build(-0.35, 0.).is_err());
        assert!(build(64., -17.).is_err());
        assert!(build(64., -1.5).is_err());
        assert!(build(123., -1.).is_err());
    }

    #[test]
    fn finished_designs_keep_their_paint_and_glass_pass_with_or_without_a_mount() {
        let bounds = Bounds::from_vertices(&cube());
        let build = |material| {
            Page::build(
                IVec2::ZERO,
                &[1., 63.65, 1., 2., 1., 1., 1., 0., 1., 0., material],
                &[1],
                &[bounds; 2],
                &[],
            )
        };
        for bits in [
            0,
            (7 << 14) | (1 << 7),
            (4 << 14) | (1 << 11),
            (1 << 17) - 1,
        ] {
            let finish = crate::packed_material(bits);
            let glass = crate::is_transparent(finish);
            for (material, cell) in [(finish, 0), (finish - 2. * OWNER_STRIDE, 1)] {
                let (page, data) = build(material).unwrap();
                assert_eq!(page.bounds[cell].min.x, 63.65);
                assert_eq!(page.glass_start < page.batches.len(), glass);
                let instance: Instance = pod_read_unaligned(&data);
                assert_eq!(
                    instance.material,
                    finish - if glass { OWNER_STRIDE } else { 0. }
                );
            }
        }
        assert!(build(-OWNER_STRIDE).is_err());
        assert!(build(-OWNER_STRIDE - 128.5).is_err());
        assert!(build(-17. * OWNER_STRIDE - 128.).is_err());
    }

    #[test]
    fn merged_faces_and_meshes_share_bounds_and_a_single_upload() {
        let anchor = IVec2::new(-4, -4);
        let row = [0., 0., 5., 6., 1., 1., 1., 1., 0., 0., 0.];
        let panel = Face {
            corner: [12, -1, 64],
            flags: 5, // +Z boundary still belongs to the first chunk
            span: [52, 13],
            paint: [20, 70, 120, 4],
        };
        let (mut page, data) = Page::build(
            anchor,
            &row,
            &[],
            &[Bounds::from_vertices(&cube())],
            bytes_of(&panel),
        )
        .unwrap();
        assert_eq!(page.bounds[0].min, Vec3::new(0., -1. / 3., 6.));
        assert_eq!(page.bounds[0].max, Vec3::new(64., 6., 64.));
        assert_eq!(page.face_offset, size_of::<Instance>() as u64);
        assert_eq!(data.len(), size_of::<Instance>() + 16);
        let stored: Face = pod_read_unaligned(&data[page.face_offset as usize..]);
        assert_eq!(stored.corner, [16128 + 12, -1, 16128 + 64]);
        assert_eq!(stored.span, panel.span);
        assert_eq!(stored.flags, panel.flags);
        assert_eq!(stored.paint, panel.paint);
        page.cull(IVec2::new(0, -4), &mut view(Vec3::ZERO));
        assert!(page.faces().eq(std::iter::once(0..1)));
        assert!(page.bricks(false).eq([(0, 0..1)]));
        page.cull(IVec2::ZERO, &mut view(Vec3::ZERO));
        assert!(page.faces().next().is_none() && page.bricks(false).next().is_none());
    }

    #[test]
    fn face_only_pages_merge_visible_cells_and_relinquish_distant_chunks() {
        let floor = [0, 1, 2].map(|z| Face {
            corner: [0, 6, z * 64],
            flags: (z as u16 * 4) * 8 + 3, // +Y, spans in Z then X
            span: [64, 8],
            paint: [40, 100, 140, 1],
        });
        let (mut page, data) = Page::build(IVec2::ZERO, &[], &[], &[], cast_slice(&floor)).unwrap();
        assert_eq!(page.face_offset, 0);
        assert_eq!(data.len(), 3 * FACE_STRIDE);
        assert_eq!(page.bounds[4].max, Vec3::new(8., 2., 128.));
        let mut v = view(Vec3::ZERO);
        page.cull(IVec2::new(0, -4), &mut v);
        assert!(page.faces().eq(std::iter::once(0..2)));
        assert!(page.bricks(false).next().is_none());
        assert!(v.covered(IVec2::new(0, -4)));
        assert!(!v.covered(IVec2::new(1, -4)));
        let mut far = view(Vec3::ZERO);
        page.cull(IVec2::new(0, -8), &mut far);
        assert!(page.faces().eq(std::iter::once(1..3)));
        assert!(!far.covered(IVec2::new(0, -8)));
        assert!(far.covered(IVec2::new(0, -7)));
    }

    #[test]
    fn reject_invalid_faces_before_indexing_cells_or_uploading_bytes() {
        let check = |bytes: &[u8]| Page::build(IVec2::ZERO, &[], &[], &[], bytes);
        let side = Face {
            corner: [64, -1, 4],
            flags: 1,
            span: [12, 60],
            paint: [64, 91, 28, 0],
        };
        let other = Face { flags: 8, ..side };
        assert_eq!(side.bounds(0).unwrap().max, Vec3::new(64., 11. / 3., 64.));
        for face in [
            Face { flags: 6, ..side },
            Face { flags: 128, ..side },
            Face {
                span: [0, 1],
                ..side
            },
            Face {
                span: [12, 61],
                ..side
            },
            Face {
                paint: [0, 0, 0, 5],
                ..side
            },
        ] {
            assert!(check(bytes_of(&face)).is_err());
        }
        assert!(check(&[0; 15]).is_err());
        assert!(check(cast_slice(&[side, other, side])).is_err());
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
