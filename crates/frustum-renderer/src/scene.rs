pub(crate) mod occlusion;
pub(crate) mod shadow;
mod shore;
pub(crate) mod terrain;
pub(crate) mod visibility;

use crate::page;
use bytemuck::{Pod, Zeroable};
use glam::{IVec2, Mat4, Vec3, Vec4};
use std::{collections::BTreeMap, ops::Range, rc::Rc};

pub(crate) fn chunk_offset(delta: IVec2) -> Vec3 {
    Vec3::new(delta.x as f32, 0., delta.y as f32) * 64.
}

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
pub(crate) struct Vertex {
    pub position: [f32; 3],
    pub normal: [f32; 3],
    pub edges: [i16; 4],
}

// Terrain columns and simplified distant bricks share this mesh.
pub fn cube() -> Vec<Vertex> {
    let mut vertices = Vec::with_capacity(36);
    for (a, b) in [(Vec3::X, Vec3::Y), (Vec3::Y, Vec3::Z), (Vec3::Z, Vec3::X)] {
        for (u, v) in [(a, b), (b, a)] {
            let normal = u.cross(v);
            let origin = normal.max(Vec3::ZERO);
            for p in [Vec3::ZERO, u, u + v, u + v, v, Vec3::ZERO] {
                vertices.push(Vertex {
                    position: (origin + p).into(),
                    normal: normal.into(),
                    // Reserved marker for an instance-scaled box in the shader.
                    edges: [i16::MIN; 4],
                });
            }
        }
    }
    vertices
}

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
pub struct Instance {
    pub offset: [f32; 3],
    pub scale: [f32; 3],
    pub paint: [f32; 3],
    /// 0 for default plastic, -1 - roughness for standard IOR.
    /// Other dielectrics use -3 - roughness_percent - normal_reflectance.
    /// Terrain uses 1 for a whole column, 2 under separate plates and
    /// 3 for a box plate with shader studs at medium distance. 4–6 select
    /// ocean, lake and river surfaces. 7 is a vertical sheet of falling water.
    /// Input materials 8 and 9 are bounds only. 9 also marks an opaque
    /// terrain interval. Special finishes use [crate::packed_material].
    /// Opaque supports use [crate::stack_material].
    pub material: f32,
}

#[cfg(test)]
impl Instance {
    pub const IDENTITY: Self = Self {
        offset: [0.; 3],
        scale: [1.; 3],
        paint: [1.; 3],
        material: 0.,
    };
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Bounds {
    pub min: Vec3,
    pub max: Vec3,
}

impl Bounds {
    pub(crate) const EMPTY: Self = Self {
        min: Vec3::INFINITY,
        max: Vec3::NEG_INFINITY,
    };

    pub fn from_vertices(vertices: &[Vertex]) -> Self {
        let mut bounds = Self::EMPTY;
        for v in vertices {
            let p = Vec3::from(v.position);
            bounds.min = bounds.min.min(p);
            bounds.max = bounds.max.max(p);
        }
        bounds
    }

    pub fn translated(self, offset: Vec3) -> Self {
        Self {
            min: self.min + offset,
            max: self.max + offset,
        }
    }

    fn intersects(self, other: Self) -> bool {
        self.min.cmple(other.max).all() && other.min.cmple(self.max).all()
    }

    pub(crate) fn include(&mut self, other: Self) {
        self.min = self.min.min(other.min);
        self.max = self.max.max(other.max);
    }

    pub(crate) fn extend(&mut self, mesh: Self, instance: Instance) {
        let offset = Vec3::from(instance.offset);
        let scale = Vec3::from(instance.scale);
        self.min = self.min.min(mesh.min * scale + offset);
        self.max = self.max.max(mesh.max * scale + offset);
    }

    // Test the most positive corner of the box against each clip plane.
    pub fn visible(self, planes: &[Vec4; 6]) -> bool {
        planes.iter().all(|plane| {
            let n = plane.truncate();
            let corner = Vec3::select(n.cmpge(Vec3::ZERO), self.max, self.min);
            n.dot(corner) + plane.w >= 0.
        })
    }

    fn hit(self, eye: Vec3, ray: Vec3) -> Option<f32> {
        let mut near = 0f32;
        let mut far = f32::INFINITY;
        for i in 0..3 {
            if ray[i].abs() < 1e-7 {
                if eye[i] < self.min[i] || eye[i] > self.max[i] {
                    return None;
                }
            } else {
                let a = (self.min[i] - eye[i]) / ray[i];
                let b = (self.max[i] - eye[i]) / ray[i];
                near = near.max(a.min(b));
                far = far.min(a.max(b));
            }
        }
        (near <= far).then_some(near)
    }
}

pub fn planes(matrix: Mat4) -> [Vec4; 6] {
    let [x, y, z, w] = matrix.transpose().to_cols_array_2d().map(Vec4::from);
    // WebGPU's clip volume has Z in [0,w], unlike X and Y in [-w,w].
    [w + x, w - x, w + y, w - y, z, w - z]
}

pub const LANDSCAPE_STRIDE: usize = 16;

/// One contiguous vertex range per chunk in the packed landscape buffer.
pub struct Landscape(Vec<(IVec2, f32, Vec3, Range<u32>)>);

impl Landscape {
    pub fn build(bytes: &[u8]) -> Self {
        let faces = bytes.as_chunks::<{ 3 * LANDSCAPE_STRIDE }>().0;
        let mut chunks = Vec::new();
        let mut start = 0;
        // The two signed bytes after XYZ identify the owning chunk even
        // for vertices on a shared edge. All three vertices have the same owner.
        for group in faces.chunk_by(|a, b| a[6..8] == b[6..8]) {
            let chunk = IVec2::new(i32::from(group[0][6] as i8), i32::from(group[0][7] as i8));
            // Two-chunk skyline cells share the tag of their northwest chunk.
            let span = if group[0][11] == 2 { 128. } else { 64. };
            // A building can rise well above a mountain. Cache each cell's
            // true top once so the frustum and occlusion tests see its towers.
            let (low, high) = group
                .as_flattened()
                .as_chunks::<LANDSCAPE_STRIDE>()
                .0
                .iter()
                .map(|v| (f32::from(i16::from_le_bytes([v[2], v[3]])) + 20.) / 3.)
                .fold((0_f32, 0_f32), |(lo, hi), y| (lo.min(y), hi.max(y)));
            let size = Vec3::new(span, high - low, span);
            let end = start + group.len() as u32 * 3;
            chunks.push((chunk, low, size, start..end));
            start = end;
        }
        Self(chunks)
    }

    pub fn visible<'a>(
        &'a self,
        view: &'a page::View,
        offset: IVec2,
    ) -> impl Iterator<Item = Range<u32>> + 'a {
        let ranges = self.0.iter().filter_map(move |(anchor, low, size, range)| {
            let chunk = *anchor + offset;
            if view.covered(chunk) {
                return None;
            }
            let min = Vec3::new(chunk.x as f32 * 64., *low, chunk.y as f32 * 64.);
            let bounds = Bounds {
                min,
                max: min + *size,
            };
            view.visible(bounds).then(|| (0, range.clone()))
        });
        page::merged(ranges).map(|(_, range)| range)
    }
}

#[derive(Clone)]
pub struct Batch {
    pub mesh: usize,
    pub start: u64,
    pub count: u32,
    pub bounds: Bounds,
}

impl Batch {
    fn new(mesh: usize, bounds: Bounds, range: Range<u32>) -> Self {
        Self {
            mesh,
            start: u64::from(range.start) * size_of::<Instance>() as u64,
            count: range.end - range.start,
            bounds,
        }
    }
}

/// One mesh and spatial cell. Each selector run keeps its own bounds
/// because the CPU copy of the instances is discarded after upload.
struct Variants {
    glass: bool,
    mesh: usize,
    runs: Vec<(u32, Range<u32>, Bounds)>,
}

fn selected(selector: u32, levels: &[u8]) -> bool {
    let [plot, required, excluded, _] = selector.to_le_bytes();
    let level = levels.get(plot as usize).copied().unwrap_or_default();
    level & required == required && level & excluded == 0
}

#[derive(Default)]
pub struct Scene {
    pub batches: Vec<Batch>,
    pub special_opaque: bool,
    // Custom scene uploads can reverse face winding with negative scales.
    pub mirrored_boxes: bool,
    // Compact design shadows use geometric normals in mesh space.
    pub scaled_designs: bool,
    casters: Option<Vec<Batch>>,
    pub water: Vec<Batch>,
    // Only the water suffix depends on other chunks. Keep its exact bytes
    // (packed depths can contain NaNs) after moving instances to the GPU.
    #[cfg(target_arch = "wasm32")]
    pub uploaded_water: Vec<u8>,
    pub glass: Vec<Batch>,
    // Glass occupies a contiguous part of the upload. Retain the bounds to
    // cull individual panes and sort mixed tints after the GPU upload.
    pub glass_start: usize,
    pub glass_bounds: Vec<Bounds>,
    pub glass_tint: Option<Vec4>,
    pub instances: Vec<Instance>,
    pub columns: Vec<Bounds>,
    walls: Rc<visibility::Walls>,
    pub supports: Rc<terrain::Supports>,
    static_count: usize,
    static_glass: usize,
    variants: Vec<Variants>,
}

// Water sorts last so has_water can inspect just the final group.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum Surface {
    Solid,
    Glass,
    Water,
}

// GPU mesh handles depend on which chunk worker finishes first. Group
// transparent designs by first appearance in this upload, keeping boxes
// first and preserving the existing mesh order for opaque geometry.
#[derive(Default)]
pub(crate) struct GlassOrder(BTreeMap<usize, usize>);

impl GlassOrder {
    pub(crate) fn key(&mut self, mesh: usize, glass: bool) -> (usize, usize) {
        let rank = if glass && mesh != 0 {
            let next = self.0.len() + 1;
            *self.0.entry(mesh).or_insert(next)
        } else {
            0
        };
        (rank, mesh)
    }
}

type Groups = BTreeMap<(Surface, (usize, usize), i32, i32), Vec<(u32, Instance)>>;

/// The original water sheets survive changes to neighbouring banks. Foam
/// and packed corner depths are calculated only after the window is known.
pub struct Prepared {
    groups: Groups,
    // The solid faces stay the same when a neighbouring shore changes.
    walls: Rc<visibility::Walls>,
    pub supports: Rc<terrain::Supports>,
    pub columns: Vec<Bounds>,
}

impl Prepared {
    /// Each packed record contains the design index and one Instance. Group by
    /// mesh and spatial cell so walking past a wall doesn't draw every stud.
    /// A negative index selects the unit cube under a separate terrain cap.
    /// Its magnitude gives the physical stack height, excluding the skirt
    /// down to bedrock but including the cap.
    pub fn new(records: &[f32], meshes: &[Bounds], walking: bool) -> Self {
        Self::with_selectors(records, meshes, walking, &[])
    }

    /// Selectors pack plot, required flags, excluded flags and the optional
    /// brick body height or terrain draw depth in Quads. An empty slice
    /// describes a static scene.
    pub fn with_selectors(
        records: &[f32],
        meshes: &[Bounds],
        walking: bool,
        selectors: &[u32],
    ) -> Self {
        let mut groups = Groups::new();
        let mut order = GlassOrder::default();
        let mut columns = Vec::new();
        let mut walls = visibility::Walls::default();
        let mut supports = terrain::Supports::default();
        for (i, row) in records.as_chunks::<11>().0.iter().enumerate() {
            let selector = selectors.get(i).copied().unwrap_or_default();
            let [_, required, excluded, depth] = selector.to_le_bytes();
            let layers = (-row[0]).max(0.);
            let mesh = row[0].max(0.) as usize;
            let mut instance = *bytemuck::from_bytes::<Instance>(bytemuck::cast_slice(&row[1..]));
            let [x, _, z] = instance.offset;
            let water = mesh == 0 && (4.0..=7.0).contains(&instance.material);
            let surface = if water {
                Surface::Water
            } else if crate::is_transparent(instance.material) {
                Surface::Glass
            } else {
                Surface::Solid
            };
            let cell = if walking && (mesh != 0 || water) {
                16.
            } else {
                64.
            };
            let key = (
                surface,
                order.key(mesh, surface == Surface::Glass),
                (x / cell).floor() as i32,
                (z / cell).floor() as i32,
            );
            let pool =
                water && instance.material != 7. && instance.offset[1] + instance.scale[1] == 0.;
            // Physical bricks can span multiple heights and plots. Keep
            // their sampled columns for picking, bank depth and occlusion.
            let solid_span = row[0] == 0. && instance.material == 9.;
            let sample = solid_span || (row[0] == 0. && instance.material == 8.);
            let mut clipped_bank = false;
            if sample || layers > 0. || instance.material == 1. || instance.material == 2. || pool {
                // Every variant covers the same physical surface. Keep only
                // the one present at level zero for picking and shoreline depth.
                if required == 0 {
                    let mut bounds = Bounds::EMPTY;
                    bounds.extend(meshes[0], instance);
                    columns.push(bounds);
                }
                if sample {
                    if walking && solid_span {
                        // The surface mesh omits internal faces just like
                        // shared supports. Use the same near-clip guard.
                        walls.push(selector, mesh, meshes[mesh], instance, false, true);
                    }
                    continue;
                }
            }
            // Only supports carry a draw depth on mesh 0. Include the
            // detailed shore skirt, which has no picking column of its own.
            let clipped = walking && mesh == 0 && surface == Surface::Solid && depth > 0;
            if clipped || layers > 0. || instance.material == 2. {
                let cap = if layers > 0. && layers % 4. == 0. {
                    4.
                } else if layers > 0. || instance.material == 2. {
                    1.
                } else {
                    0.
                };
                if layers > 0. {
                    instance.material = crate::stack_material(layers - cap, instance.material);
                }
                if clipped {
                    // Recover the integer grid before removing the cap. A
                    // subtraction rounded down must not open a hairline seam.
                    let top = ((instance.offset[1] + instance.scale[1]) * 3.).round();
                    let base = ((top - f32::from(depth)) / 3.).max(instance.offset[1]);
                    let end = (top - cap) / 3.;
                    let height = end - base;
                    // Preserve sea-level coverage for water culling when
                    // the visible support starts above the physical bank.
                    clipped_bank = instance.offset[1] <= 0. && base > 0.;
                    instance.offset[1] = base;
                    instance.scale[1] = if base + height < end {
                        height.next_up()
                    } else {
                        height
                    };
                } else {
                    instance.scale[1] -= cap / 3.;
                }
                if instance.scale[1] <= 0. {
                    continue;
                }
            }
            if walking && surface == Surface::Solid {
                let shared = clipped && supports.insert(selector, instance);
                walls.push(selector, mesh, meshes[mesh], instance, clipped_bank, shared);
                if shared {
                    continue;
                }
            }
            let selector = if required | excluded == 0 {
                0
            } else {
                selector & 0x00ff_ffff
            };
            groups.entry(key).or_default().push((selector, instance));
        }
        if !selectors.is_empty() {
            // Sort by flag combination first, then plot. Adjacent plots
            // sharing a detail level can use one draw even for the cube mesh.
            for group in groups.values_mut() {
                group.sort_by_key(|&(selector, _)| selector);
            }
        }
        walls.finish();
        Self {
            groups,
            walls: Rc::new(walls),
            supports: Rc::new(supports),
            columns,
        }
    }

    pub fn has_water(&self) -> bool {
        self.groups
            .last_key_value()
            .is_some_and(|(key, _)| key.0 == Surface::Water)
    }

    /// The halo contains neighbouring columns in local coordinates, including
    /// the four diagonals. Only the chunk's own columns can be drawn or picked.
    /// Call Scene::select to activate the desired variants before drawing.
    pub fn finish(&self, meshes: &[Bounds], halo: &[Bounds]) -> Scene {
        let shore = if self.has_water() {
            shore::Shore::from_columns(self.columns.iter().chain(halo))
        } else {
            shore::Shore::default()
        };
        let mut scene = Scene {
            columns: self.columns.clone(),
            walls: Rc::clone(&self.walls),
            supports: Rc::clone(&self.supports),
            instances: Vec::with_capacity(self.groups.values().map(Vec::len).sum()),
            ..Scene::default()
        };
        for (&(surface, (_, mesh), _, _), instances) in &self.groups {
            let water = surface == Surface::Water;
            let mut bounds = Bounds::EMPTY;
            let mut start = scene.instances.len() as u32;
            let mut selector = instances[0].0;
            let mut runs = Vec::new();
            for &(next, instance) in instances {
                // Water is merged as a single sheet group below. For other
                // surfaces, finish each run while its bounds are available.
                if !water && next != selector {
                    let end = scene.instances.len() as u32;
                    runs.push((selector, start..end, bounds));
                    start = end;
                    selector = next;
                    bounds = Bounds::EMPTY;
                }
                if surface == Surface::Solid {
                    scene.special_opaque |= instance.material <= -128.;
                    if mesh == 0 {
                        scene.mirrored_boxes |= instance.scale.iter().any(|&s| s < 0.);
                    } else {
                        scene.scaled_designs |= instance.scale != [1.; 3];
                    }
                }
                if surface == Surface::Glass {
                    let tint = Vec3::from(instance.paint).extend(instance.material);
                    // Only the shared pane box guarantees uniform instance paint.
                    // Door trim and figure details can differ even when their
                    // instances have identical colours and finishes.
                    if scene.glass_bounds.is_empty() {
                        scene.glass_start = start as usize;
                        scene.glass_tint = (mesh == 0).then_some(tint);
                    } else if mesh != 0 || scene.glass_tint != Some(tint) {
                        scene.glass_tint = None;
                    }
                    let mut pane = Bounds::EMPTY;
                    pane.extend(meshes[mesh], instance);
                    scene.glass_bounds.push(pane);
                }
                let mut visible = instance;
                if water && instance.material != 7. {
                    // Pick the volume, but cull and draw just its top plane.
                    visible.offset[1] += visible.scale[1];
                    visible.scale[1] = 0.;
                }
                bounds.extend(meshes[mesh], visible);
                if water && instance.material != 7. && visible.offset[1] == 0. {
                    shore.emit(instance, &mut scene.instances);
                } else {
                    scene.instances.push(instance);
                }
            }
            let mut range = start..scene.instances.len() as u32;
            if water {
                let count = shore::merge(&mut scene.instances[start as usize..]);
                range.end = start + count as u32;
                scene.instances.truncate(range.end as usize);
                scene.water.push(Batch::new(mesh, bounds, range));
            } else if selector != 0 {
                // Selectors are sorted, so a final zero means a static group.
                runs.push((selector, range, bounds));
                scene.variants.push(Variants {
                    glass: surface == Surface::Glass,
                    mesh,
                    runs,
                });
            } else if surface == Surface::Glass {
                scene.glass.push(Batch::new(mesh, bounds, range));
            } else {
                scene.batches.push(Batch::new(mesh, bounds, range));
            }
        }
        scene.static_count = scene.batches.len();
        scene.static_glass = scene.glass.len();
        if !scene.variants.is_empty() {
            // With all detail flags off, each plot contributes its solid
            // silhouette and full-height terrain columns. Keep these ranges
            // in the same instance buffer even as the camera selects studs.
            scene.select(&[]);
            scene.casters = Some(scene.batches.clone());
        }
        scene
    }
}

impl Scene {
    pub fn build(records: &[f32], meshes: &[Bounds], walking: bool) -> Self {
        Prepared::new(records, meshes, walking).finish(meshes, &[])
    }

    pub fn casters(&self) -> &[Batch] {
        // Static scenes (including Explorer) already have a fixed draw list.
        self.casters.as_deref().unwrap_or(&self.batches)
    }

    /// Change both draw lists even after the instances have moved to
    /// the GPU. Static groups, water sheets and physical columns stay intact.
    pub fn select(&mut self, levels: &[u8]) {
        self.batches.truncate(self.static_count);
        self.glass.truncate(self.static_glass);
        for group in &self.variants {
            let batches = if group.glass {
                &mut self.glass
            } else {
                &mut self.batches
            };
            // Runs partition the group's upload. Only an inactive run
            // breaks a draw, and its bounds cannot enlarge either neighbour.
            let mut pending: Option<Batch> = None;
            for (selector, range, bounds) in &group.runs {
                if !selected(*selector, levels) {
                    if let Some(batch) = pending.take() {
                        batches.push(batch);
                    }
                } else if let Some(batch) = &mut pending {
                    batch.count += range.len() as u32;
                    batch.bounds.include(*bounds);
                } else {
                    pending = Some(Batch::new(group.mesh, *bounds, range.clone()));
                }
            }
            if let Some(batch) = pending {
                batches.push(batch);
            }
        }
    }

    #[cfg(test)]
    pub fn pick(&self, view_proj: Mat4, x: f32, y: f32) -> Option<[i32; 2]> {
        pick_chunks(std::iter::once((self, Vec3::ZERO)), view_proj, x, y)
    }
}

/// Return the closest plot relative to the camera's central chunk. Translate
/// the ray once per chunk instead of moving every local column.
pub fn pick_chunks<'a>(
    chunks: impl Iterator<Item = (&'a Scene, Vec3)>,
    view_proj: Mat4,
    x: f32,
    y: f32,
) -> Option<[i32; 2]> {
    let inverse = view_proj.inverse();
    let origin = inverse.project_point3(Vec3::new(x, y, 0.));
    let ray = (inverse.project_point3(Vec3::new(x, y, 1.)) - origin).normalize();
    chunks
        .flat_map(|(scene, offset)| {
            let eye = origin - offset;
            scene
                .columns
                .iter()
                .filter_map(move |column| column.hit(eye, ray).map(|d| (column.min + offset, d)))
        })
        .min_by(|a, b| a.1.total_cmp(&b.1))
        .map(|(p, _)| [(p.x as i32).div_euclid(8), (p.z as i32).div_euclid(8)])
}

#[cfg(test)]
pub fn explorer(focus: Vec3, yaw: f32, pitch: f32, w: f32, h: f32) -> (Mat4, Vec3) {
    explorer_for_bounds(focus, yaw, pitch, w, h, std::iter::empty())
}

/// Fit depth independently of map zoom. Project each draw's bounding box
/// onto the camera axes, ignoring batches outside the orthographic window.
/// Picking proxies can extend to bedrock and are deliberately excluded.
pub(crate) fn explorer_for_bounds(
    focus: Vec3,
    yaw: f32,
    pitch: f32,
    w: f32,
    h: f32,
    bounds: impl Iterator<Item = Bounds>,
) -> (Mat4, Vec3) {
    let direction = Vec3::new(
        yaw.sin() * pitch.cos(),
        pitch.sin(),
        yaw.cos() * pitch.cos(),
    );
    let mut view = Mat4::look_to_rh(focus, -direction, Vec3::Y);
    let extent = glam::Mat3::from_mat4(view).abs();
    let (mut front, mut back) = (0_f32, 0_f32);
    for b in bounds {
        let center = view.transform_point3((b.min + b.max) * 0.5);
        let radius = extent * ((b.max - b.min) * 0.5);
        if center.x.abs() > w * 0.5 + radius.x || center.y.abs() > h * 0.5 + radius.y {
            continue;
        }
        front = front.max(center.z + radius.z);
        back = back.min(center.z - radius.z);
    }
    // Leave room for moving avatars and water. Keep the usual eye distance
    // for lighting and translate along view Z so panning stays stable.
    const MARGIN: f32 = 32.;
    let distance = 655_f32.max(front + MARGIN + 1.);
    let eye = focus + distance * direction;
    view.w_axis.z -= distance;
    let projection = Mat4::orthographic_rh(
        -w / 2.,
        w / 2.,
        -h / 2.,
        h / 2.,
        distance - front - MARGIN,
        distance - back + MARGIN,
    );
    (projection * view, eye)
}

pub fn perspective(eye: Vec3, target: Vec3, fov: f32, aspect: f32, shift: f32) -> Mat4 {
    let mut projection = Mat4::perspective_rh(fov, aspect, 0.08, crate::HORIZON + 128.);
    projection.z_axis.y = shift;
    projection * Mat4::look_at_rh(eye, target, Vec3::Y)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn map_fits_bedrock_and_sky_without_changing_zoom() {
        let center = Vec3::new(4., 0., 4.);
        let bounds = |x, y| Bounds {
            min: Vec3::new(x, y, 0.),
            max: Vec3::new(x + 8., y + 1., 8.),
        };
        let terrain = [bounds(-8., -10916.), bounds(8., 10928.)];
        for focus in [center, center + Vec3::Y * 10929., center - Vec3::Y * 10916.] {
            let camera = |b: &[Bounds]| {
                explorer_for_bounds(
                    focus,
                    0.,
                    89.99_f32.to_radians(),
                    64.,
                    64.,
                    b.iter().copied(),
                )
            };
            let (vp, eye) = camera(&terrain);
            assert!(eye.y > 10929.);
            for b in terrain {
                for p in [b.min, b.max] {
                    let projected = vp.project_point3(p);
                    assert!((0. ..=1.).contains(&projected.z));
                    assert!((projected.x - (p.x - focus.x) / 32.).abs() < 1e-4);
                }
            }
            assert_eq!(
                camera(&[terrain[0], terrain[1], bounds(500., 50000.)]),
                (vp, eye)
            );
        }
    }

    #[test]
    fn groups_instances_and_picks_signed_columns() {
        let mesh = Bounds::from_vertices(&cube());
        let scene = Scene::build(
            &[
                0., -8., 0., 0., 8., 4., 8., 1., 1., 1., 1., 0., 0., 0., 0., 8., 6., 8., 1., 1.,
                1., 1., 0., 8., 0., 0., 8., 3., 8., 1., 1., 1., 1.,
            ],
            &[mesh],
            false,
        );
        assert_eq!(scene.batches.len(), 2);
        let batch = &scene.batches[1];
        assert_eq!((batch.mesh, batch.start, batch.count), (0, 40, 2));
        assert_eq!(batch.bounds.max, Vec3::new(16., 6., 8.));
        let (vp, _) = explorer(Vec3::new(-4., 4., 4.), 0., 1.4, 32., 32.);
        assert_eq!(scene.pick(vp, 0., 0.), Some([-1, 0]));
        assert_eq!(scene.pick(vp, 0.5, 0.), Some([0, 0]));
        assert_eq!(scene.pick(vp, -0.5, 0.), None);
    }

    #[test]
    fn mirrored_opaque_boxes_require_full_shadow_geometry() {
        let meshes = [Bounds::from_vertices(&cube()); 2];
        let mirrored = |mesh, width, material| {
            let row = [mesh, 0., 0., 0., width, 1., 1., 1., 1., 1., material];
            Scene::build(&row, &meshes, false).mirrored_boxes
        };
        assert!(mirrored(0., -1., 0.));
        assert!(!mirrored(0., 1., 0.));
        assert!(!mirrored(1., -1., 0.));
        assert!(!mirrored(0., -1., crate::packed_material(4 << 14)));
    }

    #[test]
    fn glass_is_separate_from_opaque_geometry_water_and_shadow_casters() {
        let mesh = Bounds::from_vertices(&cube());
        let glass = crate::packed_material((7 << 14) | (7 << 11));
        let records =
            [glass, 0., glass].map(|material| [0., 0., 1., 0., 5., 1., 1., 1., 1., 1., material]);
        for walking in [false, true] {
            let prepared = Prepared::new(records.as_flattened(), &[mesh], walking);
            assert!(!prepared.has_water());
            let mut scene = prepared.finish(&[mesh], &[]);
            scene.select(&[u8::MAX; 64]);
            assert!(!scene.special_opaque);
            assert!(scene.water.is_empty());
            assert_eq!(scene.batches.len(), 1);
            assert_eq!(scene.casters()[0].count, 1);
            assert_eq!(scene.glass.len(), 1);
            assert_eq!(scene.glass[0].count, 2);
            assert_eq!(scene.glass[0].start, size_of::<Instance>() as u64);
            assert_eq!(scene.glass_tint, Some(Vec3::ONE.extend(glass)));
        }
    }

    #[test]
    fn transparent_designs_need_sorting_even_with_identical_instance_paint() {
        let meshes = [Bounds::from_vertices(&cube()); 3];
        let finish = crate::packed_material(4 << 14);
        let pane = |mesh, z| [mesh, 0., 0., z, 1., 1., 1., 1., 1., 1., finish];
        // Different trim colours live in the meshes, not in these records.
        // A single painted leaf can overlap a pane in a neighbouring chunk.
        for records in [
            vec![pane(1., 0.)],
            vec![pane(1., 0.), pane(2., -1.)],
            vec![pane(0., 0.), pane(1., -1.)],
        ] {
            for walking in [false, true] {
                let scene = Scene::build(records.as_flattened(), &meshes, walking);
                assert!(scene.glass_tint.is_none());
                assert_eq!(scene.glass_bounds.len(), records.len());
            }
        }
    }

    #[test]
    fn metal_and_emission_use_the_opaque_finish_shader_and_cast_shadows() {
        let meshes = [Bounds::from_vertices(&cube())];
        for flag in [1 << 7, 4 << 8] {
            let material = crate::packed_material((7 << 14) | flag);
            let records = [0., 0., 0., 0., 1., 1., 1., 1., 1., 1., material];
            let scene = Scene::build(&records, &meshes, true);
            assert!(scene.special_opaque);
            assert_eq!(scene.casters()[0].count, 1);
            assert!(scene.glass.is_empty());
        }
    }

    #[test]
    fn translucent_meshes_switch_detail_without_duplicate_draws_or_shadows() {
        let meshes = [Bounds::from_vertices(&cube()); 3];
        let tint = crate::packed_material((7 << 14) | (3 << 11));
        let pane = crate::packed_material(4 << 14);
        let records = [(0., pane), (1., tint), (2., tint)]
            .map(|(mesh, material)| [mesh, 0., 1., 0., 1., 1., 1., 1., 1., 1., material]);
        let mut scene =
            Prepared::with_selectors(records.as_flattened(), &meshes, true, &[0, 1 << 8, 1 << 16])
                .finish(&meshes, &[]);
        assert!(scene.glass_tint.is_none());
        assert_eq!(
            scene.glass_bounds,
            [Bounds {
                min: Vec3::Y,
                max: Vec3::ONE + Vec3::Y
            }; 3]
        );
        for flag in [0, 1, 0, 1] {
            scene.select(&[flag]);
            assert!(scene.batches.is_empty() && scene.casters().is_empty());
            assert_eq!(scene.glass.len(), 2);
            assert_eq!(scene.glass[1].mesh, if flag == 1 { 1 } else { 2 });
        }
    }

    #[test]
    fn changing_detail_merges_visible_runs_after_the_instances_are_uploaded() {
        let meshes = [Bounds::from_vertices(&cube())];
        let records =
            [1., 2., 3., 4., 5., 6., 7., 64.].map(|x| [0., x, 0., 0., 1., 1., 1., 1., 1., 1., 0.]);
        let near = 1 << 8;
        let far = 1 << 16;
        // Interleave variants per plot. The final two cubes are static,
        // one in the same cell and one in a separate culling batch.
        let selectors = [
            far | 1,
            near | 1,
            far | 2,
            near | 2,
            far | 63,
            near | 63,
            0,
            0,
        ];
        let mut scene = Prepared::with_selectors(records.as_flattened(), &meshes, true, &selectors)
            .finish(&meshes, &[]);
        let upload = std::mem::take(&mut scene.instances);
        assert_eq!(upload.len(), 8);
        let positions = |batches: &[Batch]| {
            let mut shown = Vec::new();
            for batch in batches {
                let i = batch.start as usize / size_of::<Instance>();
                let mut expected = Bounds::EMPTY;
                for cube in &upload[i..i + batch.count as usize] {
                    shown.push(cube.offset[0] as u8);
                    expected.extend(meshes[batch.mesh], *cube);
                }
                assert_eq!(batch.bounds, expected);
            }
            shown.sort();
            shown
        };
        let mut check = |levels: &[u8], draws, expected: &[u8]| {
            scene.select(levels);
            assert!(scene.instances.is_empty());
            assert_eq!(scene.batches.len(), draws);
            assert_eq!(positions(&scene.batches), expected);
            // Both static cubes and one solid variant per plot cast shadows.
            assert_eq!(positions(scene.casters()), [1, 3, 5, 7, 64]);
        };
        check(&[1; 64], 2, &[2, 4, 6, 7, 64]);
        let mut levels = [1; 64];
        levels[2] = 0;
        check(&levels, 4, &[2, 3, 6, 7, 64]);
        check(&[0; 64], 3, &[1, 3, 5, 7, 64]);
        check(&[1; 64], 2, &[2, 4, 6, 7, 64]);
    }

    #[test]
    fn a_spanning_brick_keeps_its_far_corner_when_the_owner_leaves_view() {
        // A 4×5 stair tread straddles both edges of a 16-stud culling
        // cell. Only its southeast corner is inside the camera planes.
        let cube = Bounds::from_vertices(&cube());
        let tread = Bounds {
            min: Vec3::ZERO,
            max: Vec3::new(4., 4. / 3., 5.),
        };
        let records = [
            [1., 14., 4., 13., 1., 1., 1., 1., 1., 1., 0.],
            [0., 14., 4., 13., 4., 4. / 3., 5., 1., 1., 1., 0.],
        ];
        let meshes = [cube, tread];
        let selectors = [9 | (1 << 8), 9 | (1 << 16)];
        let mut scene = Prepared::with_selectors(records.as_flattened(), &meshes, true, &selectors)
            .finish(&meshes, &[]);
        let mut planes = [Vec4::ZERO; 6];
        planes[0] = Vec4::new(1., 0., 0., -16.5);
        planes[1] = Vec4::new(0., 0., 1., -16.5);
        for owner in [0, 1] {
            let mut levels = [1 - owner; 64];
            levels[9] = owner;
            scene.select(&levels);
            assert_eq!(scene.batches[0].mesh, usize::from(owner));
            for draws in [&scene.batches[..], scene.casters()] {
                assert_eq!(draws.len(), 1);
                assert_eq!(draws[0].count, 1);
                assert!(draws[0].bounds.visible(&planes));
            }
        }
    }

    #[test]
    fn inactive_detail_cannot_keep_a_hidden_draw_visible() {
        let meshes = [Bounds::from_vertices(&cube())];
        let glass = crate::packed_material(4 << 14);
        let rows = [0., glass].map(|material| {
            [0., 1., 6.].map(|x| [0., x, 0., 12., 1., 1., 1., 1., 1., 1., material])
        });
        let near = 1 << 8;
        let far = 1 << 16;
        let mut scene = Prepared::with_selectors(
            rows.as_flattened().as_flattened(),
            &meshes,
            true,
            &[near, near, far, near, near, far],
        )
        .finish(&meshes, &[]);
        let mut walls = occlusion::Occlusion::default();
        walls.clear(Vec3::ZERO, perspective(Vec3::ZERO, Vec3::Z, 1.2, 1.5, 0.));
        walls.add(Bounds {
            min: Vec3::new(-1., -1., 4.),
            max: Vec3::new(1., 1., 5.),
        });
        for level in [0, 1, 0] {
            scene.select(&[level]);
            for draws in [&scene.batches, &scene.glass] {
                assert_eq!(draws.len(), 1);
                assert_eq!(draws[0].count, if level == 0 { 1 } else { 2 });
                assert_eq!(walls.hides(draws[0].bounds), level == 1);
            }
            assert_eq!(scene.casters().len(), 1);
            assert_eq!(scene.casters()[0].bounds.min.x, 6.);
        }
    }

    #[test]
    fn a_variant_requires_all_requested_bits_and_no_excluded_bits() {
        let meshes = [Bounds::from_vertices(&cube())];
        let selector = u32::from_le_bytes([5, 0x81, 0x42, 0]);
        let mut scene = Prepared::with_selectors(
            &[0., 0., 0., 0., 1., 1., 1., 1., 1., 1., 0.],
            &meshes,
            true,
            &[selector],
        )
        .finish(&meshes, &[]);
        for level in 0..=u8::MAX {
            let mut levels = [0; 64];
            levels[5] = level;
            scene.select(&levels);
            assert_eq!(scene.batches.len(), usize::from(level & 0xc3 == 0x81));
        }
    }

    #[test]
    fn clipped_terrain_keeps_the_physical_column_and_cap_height() {
        let meshes = [Bounds::from_vertices(&cube())];
        for (layers, cap) in [(12., 4.), (13., 1.)] {
            let rows = [
                [0., 8., -6., 0., 8., 12., 8., 1., 1., 1., 1.],
                [-layers, 8., -6., 0., 8., 12., 8., 1., 1., 1., -1.25],
            ];
            let selectors = [[1, 0, 1, 6], [1, 1, 0, 6]].map(u32::from_le_bytes);
            let scene = Prepared::with_selectors(rows.as_flattened(), &meshes, true, &selectors)
                .finish(&meshes, &[]);
            assert_eq!(scene.columns.len(), 1);
            assert_eq!(scene.columns[0].min.y, -6.);
            assert_eq!(scene.columns[0].max.y, 6.);
            for level in [0, 1] {
                let mut window = terrain::Window::default();
                window.rebuild(
                    IVec2::ZERO,
                    std::iter::once((IVec2::ZERO, &*scene.supports, &[0, level][..])),
                );
                assert_eq!(window.instances.len(), 1);
                let wall = window.instances[0];
                assert_eq!(wall.offset[1], 4.);
                if level == 0 {
                    assert_eq!(wall.scale[1], 2.);
                } else {
                    assert_eq!(wall.offset[1] + wall.scale[1], (18. - cap) / 3.);
                    assert_eq!(wall.material, crate::stack_material(layers - cap, -1.25));
                }
            }
        }
    }

    #[test]
    fn clipped_beds_and_banks_reach_the_cap_on_the_quad_grid() {
        let meshes = [Bounds::from_vertices(&cube())];
        for top in -48..=crate::page::grid::COMPACT_ELEVATION {
            let layers = if top < 0 { 1 } else { top + 1 };
            let cap = if layers % 4 == 0 { 4 } else { 1 };
            for depth in 6..=12_u8 {
                let row = [
                    -(layers as f32),
                    0.,
                    -55. / 3.,
                    0.,
                    8.,
                    (top + 55) as f32 / 3.,
                    8.,
                    1.,
                    1.,
                    1.,
                    0.,
                ];
                let selector = u32::from_le_bytes([0, 1, 0, depth]);
                let scene =
                    Prepared::with_selectors(&row, &meshes, true, &[selector]).finish(&meshes, &[]);
                let wall = scene.supports.active(&[1]).next().unwrap();
                let end = (top - cap) as f32 / 3.;
                let actual = wall.offset[1] + wall.scale[1];
                assert!(actual >= end && actual - end < 0.00001);
                assert_eq!(
                    wall.offset[1],
                    (top - i32::from(depth)).max(-55) as f32 / 3.
                );
            }
        }
    }

    #[test]
    fn layered_shore_skirt_and_low_detail_cells_share_a_base_without_changing_samples() {
        let meshes = [Bounds::from_vertices(&cube())];
        let rows = [
            [0., 0., -55. / 3., 0., 4., 58. / 3., 8., 1., 1., 1., 1.],
            [0., 4., -55. / 3., 0., 4., 51. / 3., 8., 1., 1., 1., 1.],
            [0., 0., -55. / 3., 0., 8., 49. / 3., 8., 1., 1., 1., 0.],
            [0., 4., -4. / 3., 0., 4., 4. / 3., 8., 0., 0., 1., 6.],
        ];
        let selectors =
            [[0, 0, 32, 13], [0, 0, 32, 6], [0, 32, 0, 4], [0; 4]].map(u32::from_le_bytes);
        let prepared = Prepared::with_selectors(rows.as_flattened(), &meshes, true, &selectors);
        let original = Prepared::with_selectors(
            rows.as_flattened(),
            &meshes,
            true,
            &selectors.map(|s| s & 0x00ff_ffff),
        );
        assert_eq!(prepared.columns.len(), 3);
        for (a, b) in prepared.columns.iter().zip(&original.columns) {
            assert_eq!(a.min, b.min);
            assert_eq!(a.max, b.max);
        }
        let scene = prepared.finish(&meshes, &[]);
        let before = original.finish(&meshes, &[]);
        assert_eq!(scene.supports.active(&[]).count(), 0);
        let skirt = scene.supports.active(&[32]).next().unwrap();
        assert_eq!(skirt.offset[1], -10. / 3.);
        assert!(scene.instances[..2]
            .iter()
            .all(|i| i.offset[1] == -10. / 3.));
        assert_eq!(
            bytemuck::bytes_of(&scene.instances[2]),
            bytemuck::bytes_of(&before.instances[3])
        );
    }

    #[test]
    fn terrain_variants_share_a_single_column_for_picking_and_shore_depth() {
        let meshes = [Bounds::from_vertices(&cube()); 2];
        let rows = [
            [0., 8., -6., 0., 8., 12., 8., 1., 1., 1., 1.],
            [-12., 8., -6., 0., 8., 12., 8., 1., 1., 1., -1.25],
            [1., 8., 5., 0., 8., 1., 8., 1., 1., 1., 0.],
            [0., 0., -6., 0., 8., 6., 8., 0., 0., 1., 5.],
        ];
        let selectors = [(1 << 16) | 1, (1 << 8) | 1, (1 << 8) | 1, 0];
        let mut scene = Prepared::with_selectors(rows.as_flattened(), &meshes, true, &selectors)
            .finish(&meshes, &[]);
        let upload = std::mem::take(&mut scene.instances);
        assert_eq!(upload.len(), 4);
        let (vp, _) = explorer(Vec3::new(12., 6., 4.), 0., 1.4, 32., 32.);
        for level in [0, 1, 0] {
            scene.select(&[0, level]);
            assert_eq!(scene.columns.len(), 2);
            assert_eq!(scene.pick(vp, 0., 0.), Some([1, 0]));
            // Cast the entire column once, without the separate cap or water.
            let [caster] = scene.casters() else {
                panic!("expected one terrain caster");
            };
            assert_eq!((caster.mesh, caster.count), (0, 1));
            let column = upload[caster.start as usize / size_of::<Instance>()];
            assert_eq!(column.scale[1], 12.);
            assert_eq!(scene.batches.len(), 1 + level as usize);
            let base = upload[scene.batches[0].start as usize / size_of::<Instance>()];
            if level == 0 {
                assert_eq!(base.scale[1], 12.);
            } else {
                assert_eq!(base.scale[1], 12. - 4. / 3.);
                assert_eq!(base.material, crate::stack_material(8., -1.25));
                assert_eq!(scene.batches[1].mesh, 1);
            }
            assert_eq!(scene.water.len(), 1);
            let sheet = upload[scene.water[0].start as usize / size_of::<Instance>()];
            assert_eq!(sheet.material, 5. + 16.);
            // The six-stud lake and dry bank contribute equal areas.
            let packed = (-sheet.offset[1] - 64.) as u32;
            assert_eq!((packed >> 6) & 63, 9);
        }
    }

    #[test]
    fn pick_chunks_returns_the_nearest_translated_plot() {
        let meshes = [Bounds::from_vertices(&cube())];
        let block = |z| Scene::build(&[0., 56., 0., z, 8., 4., 8., 1., 1., 1., 1.], &meshes, true);
        let (north, south) = (block(56.), block(0.));
        let far = (&north, Vec3::new(-64., 0., -64.));
        let near = (&south, Vec3::new(-64., 0., 0.));
        let eye = Vec3::new(-4., 2., 32.);
        let vp = perspective(eye, eye - Vec3::Z, 1., 1., 0.);
        let pick = |chunks: &[(&Scene, Vec3)]| pick_chunks(chunks.iter().copied(), vp, 0., 0.);
        assert_eq!(pick(&[far, near]), Some([-1, 0]));
        assert_eq!(pick(&[near, far]), Some([-1, 0]));
        assert_eq!(pick(&[far]), Some([-1, -1]));
        assert_eq!(pick(&[]), None);
    }

    #[test]
    fn four_separate_chunks_agree_on_their_shared_depth() {
        let meshes = [Bounds::from_vertices(&cube())];
        let chunks =
            [(56., 56., 1.), (0., 56., 3.), (56., 0., 5.), (0., 0., 7.)].map(|(x, z, h)| {
                let water = [0., x, -h, z, 8., h, 8., 0., 0., 1., 5.];
                let at = Vec3::new(
                    if x > 0. { -64. } else { 0. },
                    0.,
                    if z > 0. { -64. } else { 0. },
                );
                (Prepared::new(&water, &meshes, true), at)
            });
        for (i, (chunk, at)) in chunks.iter().enumerate() {
            let halo: Vec<_> = chunks
                .iter()
                .filter(|(_, other)| other != at)
                .map(|(neighbour, other)| neighbour.columns[0].translated(*other - *at))
                .collect();
            let scene = chunk.finish(&meshes, &halo);
            assert_eq!(scene.columns, chunk.columns);
            assert_eq!(scene.instances.len(), 1);
            let packed = (-scene.instances[0].offset[1] - 64.) as u32;
            assert_eq!((packed >> (6 * (3 - i))) & 63, 12);
        }
    }

    #[test]
    fn open_ocean_merges_within_culling_cells_and_keeps_all_picking_columns() {
        let meshes = [Bounds::from_vertices(&cube())];
        let mut rows = Vec::new();
        for i in (0..64).rev() {
            let x = (i % 8 * 8) as f32;
            let z = (i / 8 * 8) as f32;
            rows.push([0., x, -18., z, 8., 18., 8., 0., 0., 1., 4.]);
        }
        for (walking, batches, span) in [(true, 16, 16.), (false, 1, 64.)] {
            let scene = Scene::build(rows.as_flattened(), &meshes, walking);
            assert_eq!(scene.columns.len(), 64);
            assert_eq!(scene.water.len(), batches);
            assert_eq!(scene.instances.len(), batches);
            for batch in &scene.water {
                assert_eq!(batch.count, 1);
                let sheet = scene.instances[batch.start as usize / size_of::<Instance>()];
                assert_eq!(sheet.scale, [span, 18., span]);
                assert_eq!(sheet.material, 4.);
                let packed = (-sheet.offset[1] - 64.) as u32;
                assert_eq!([0, 6, 12, 18].map(|s| (packed >> s) & 63), [54; 4]);
                let min = Vec3::new(sheet.offset[0], 0., sheet.offset[2]);
                assert_eq!(batch.bounds.min, min);
                assert_eq!(batch.bounds.max, min + Vec3::new(span, 0., span));
            }
            let (vp, _) = explorer(Vec3::new(52., 0., 44.), 0., 1.4, 8., 8.);
            assert_eq!(scene.pick(vp, 0., 0.), Some([6, 5]));
        }
    }

    #[test]
    fn water_merges_only_matching_paint_kind_and_interpolation() {
        let meshes = [Bounds::from_vertices(&cube())];
        let left = [0., 0., -3., 0., 8., 3., 8., 0., 0., 1., 5.];
        let mut right = left;
        right[1] = 8.;
        for field in [10, 7, 5] {
            // water kind, red channel, physical depth
            let mut other = right;
            other[field] += 1.;
            other[2] = -other[5];
            let scene = Scene::build([left, other].as_flattened(), &meshes, true);
            assert_eq!(scene.water[0].count, 2);
            if field == 5 {
                assert_ne!(scene.instances[0].offset[1], scene.instances[1].offset[1]);
            }
        }
        // A shared north-south depth gradient is safe to extend east.
        let bank = [0., 0., -3., -8., 8., 4., 8., 0., 0., 1., 8.];
        let mut east = bank;
        east[1] = 8.;
        let scene = Scene::build([left, right, bank, east].as_flattened(), &meshes, true);
        assert_eq!(scene.water[0].count, 1);
        let sheet = scene.instances[0];
        assert_eq!(sheet.scale, [16., 3., 8.]);
        assert_eq!(sheet.material, 5. + 32.);
        let packed = (-sheet.offset[1] - 64.) as u32;
        assert_eq!([0, 6, 12, 18].map(|s| (packed >> s) & 63), [5, 5, 9, 9]);
    }

    #[test]
    fn water_batch_with_falling_and_raised_sheets_retains_draw_order() {
        let rows = [
            [0., 8., -3., 0., 8., 3., 8., 0., 0., 1., 6.],
            [0., 8., 0., 2., 0.2, 4., 3., 0., 1., 1., 7.],
            [0., 8., 3.8, 2., 3., 0.2, 3., 0., 1., 1., 6.],
            [0., 0., -3., 0., 8., 3., 8., 0., 0., 1., 6.],
        ];
        let scene = Scene::build(rows.as_flattened(), &[Bounds::from_vertices(&cube())], true);
        assert_eq!(scene.water[0].count, 4);
        assert_eq!(scene.instances[0].offset[0], 8.);
        assert_eq!(scene.instances[1].material, 7.);
        assert_eq!(scene.instances[2].offset[1], 3.8);
        assert_eq!(scene.instances[3].offset[0], 0.);
    }

    // Sample the original cell centres to detect both holes and overlapping
    // sheets, including masked strips now represented by one longer edge.
    fn check_bank(sheets: &[Instance], x: i32, z: i32, expected: impl Fn(i32, i32) -> f32) {
        for u in (x..x + 8).step_by(2) {
            for v in (z..z + 8).step_by(2) {
                let mut covering = sheets.iter().filter(|s| {
                    let [a, _, b] = s.offset;
                    let [w, _, d] = s.scale;
                    (a..a + w).contains(&(u as f32 + 1.)) && (b..b + d).contains(&(v as f32 + 1.))
                });
                assert_eq!(covering.next().unwrap().material, expected(u, v));
                assert!(covering.next().is_none());
            }
        }
    }

    #[test]
    fn stepped_shore_uses_packed_depth_and_preserves_every_physical_bed() {
        let meshes = [Bounds::from_vertices(&cube())];
        let mut rows = Vec::new();
        for i in 0..16 {
            let x = (i % 4 * 2) as f32;
            let z = (i / 4 * 2) as f32;
            let h = 1. + x / 2.;
            rows.push([0., x, -h, z, 2., h, 2., 0., 0., 1., 6.]);
        }
        rows.push([0., -8., -3., 0., 8., 4., 8., 0., 0., 1., 8.]);
        let scene = Scene::build(rows.as_flattened(), &meshes, true);
        assert_eq!(scene.columns.len(), 17);
        for col in &scene.columns[..16] {
            assert_eq!(col.min.y, -1. - col.min.x / 2.);
        }
        assert_eq!(scene.water[0].count, 2);
        check_bank(
            &scene.instances,
            0,
            0,
            |x, _| if x == 0 { 6. + 8. } else { 6. },
        );
        for sheet in scene.instances {
            // Mean depth is 2.5 studs, halved by the dry western plot.
            let packed = (-sheet.offset[1] - 64.) as u32;
            assert_eq!([0, 6, 12, 18].map(|s| (packed >> s) & 63), [4, 8, 4, 8]);
        }
    }

    #[test]
    fn adding_and_evicting_a_partial_bank_rebuilds_only_local_water() {
        let meshes = [Bounds::from_vertices(&cube())];
        let lake = Prepared::new(
            &[0., 0., -6., 0., 8., 6., 8., 0., 0., 1., 5.],
            &meshes,
            true,
        );
        let bank = Prepared::new(
            &[0., 62., -6., 2., 2., 7., 4., 1., 1., 1., 8.],
            &meshes,
            true,
        );
        assert!(lake.has_water());
        assert!(!bank.has_water());
        let open = lake.finish(&meshes, &[]);
        let halo = [bank.columns[0].translated(-64. * Vec3::X)];
        let closed = lake.finish(&meshes, &halo);
        assert_eq!(closed.columns, lake.columns);
        assert_eq!(closed.instances.len(), 4);
        assert_ne!(open.instances[0].offset[1], closed.instances[0].offset[1]);
        check_bank(&closed.instances, 0, 0, |x, z| match (x, z) {
            (0, 2 | 4) => 5. + 8.,
            _ => 5.,
        });
        let reopened = lake.finish(&meshes, &[]);
        assert_eq!(reopened.instances.len(), 1);
        assert_eq!(reopened.instances[0].material, 5.);
        assert_eq!(reopened.instances[0].offset, open.instances[0].offset);
    }

    #[test]
    fn shore_samples_pick_and_mask_foam_without_drawing_extra_boxes() {
        let scene = Scene::build(
            [
                [0., 8., -3., 0., 6., 4., 8., 1., 1., 1., 8.],
                [0., 0., -3., 0., 8., 3., 8., 1., 1., 1., 5.],
            ]
            .as_flattened(),
            &[Bounds::from_vertices(&cube())],
            true,
        );
        assert!(scene.batches.is_empty());
        assert_eq!(scene.columns.len(), 2);
        assert_eq!(scene.instances.len(), 1);
        assert_eq!(scene.instances[0].material, 5. + 16.);
        let (vp, _) = explorer(Vec3::new(11., 1., 4.), 0., 1.4, 32., 32.);
        assert_eq!(scene.pick(vp, 0., 0.), Some([1, 0]));
    }

    #[test]
    fn merged_supports_end_at_the_cap_but_pick_the_whole_stack() {
        let scene = Scene::build(
            [
                [-13., 0., -1., 0., 8., 5., 8., 1., 1., 1., -1.25],
                [-3., 8., -1., 0., 6., 2., 2., 1., 1., 1., -28.04],
                [-12., 0., -1., 8., 8., 5., 8., 1., 1., 1., -1.25],
                [-4., 8., 0., 2., 6., 4. / 3., 2., 1., 1., 1., -1.25],
            ]
            .as_flattened(),
            &[Bounds::from_vertices(&cube())],
            true,
        );
        assert_eq!(scene.columns.len(), 4);
        assert_eq!(scene.columns[0].max, Vec3::new(8., 4., 8.));
        assert_eq!(scene.columns[1].max, Vec3::new(14., 1., 2.));
        assert_eq!(scene.instances.len(), 3);
        // 13 layers leave a Quad on top. Exactly 12 finish with a Full.
        let remainder = scene.instances[0];
        assert_eq!(remainder.scale[1], 5. - 1. / 3.);
        assert_eq!(remainder.material, 8. + 128. * 12. + 1.25);
        let full = scene.instances[2];
        assert_eq!(full.scale[1], 5. - 4. / 3.);
        assert_eq!(full.material, 8. + 128. * 8. + 1.25);
        let quad = scene.instances[1];
        assert_eq!(quad.scale[1], 2. - 1. / 3.);
        assert_eq!(quad.material, 8. + 128. * 2. + 28.04);
    }

    #[test]
    fn exact_water_plate_remains_pickable_without_a_filler_column() {
        let scene = Scene::build(
            &[0., 0., -1. / 3., 0., 8., 1. / 3., 8., 1., 1., 1., 2.],
            &[Bounds::from_vertices(&cube())],
            false,
        );
        assert!(scene.batches.is_empty());
        let (vp, _) = explorer(Vec3::new(4., 0., 4.), 0., 1.4, 32., 32.);
        assert_eq!(scene.pick(vp, 0., 0.), Some([0, 0]));
    }

    #[test]
    fn water_uses_the_cubes_first_face_but_never_enters_shadow_batches() {
        let vertices = cube();
        let uv: Vec<_> = vertices[..6].iter().map(|v| v.position).collect();
        assert_eq!(
            uv,
            [
                [0., 0., 1.],
                [1., 0., 1.],
                [1., 1., 1.],
                [1., 1., 1.],
                [0., 1., 1.],
                [0., 0., 1.],
            ]
        );
        let scene = Scene::build(
            [
                // Lake, river, two beds and a raised bank on the west.
                [0., 0., -6., 0., 8., 6., 8., 0., 0., 1., 5.],
                [0., 8., -3., 0., 8., 3., 8., 0., 0., 1., 6.],
                [0., 0., -9., 0., 8., 3., 8., 1., 1., 1., 1.],
                [0., 8., -9., 0., 8., 6., 8., 1., 1., 1., 1.],
                [0., -8., -9., 0., 8., 12., 8., 1., 1., 1., 1.],
            ]
            .as_flattened(),
            &[Bounds::from_vertices(&vertices)],
            true,
        );
        assert_eq!(scene.batches.iter().map(|b| b.count).sum::<u32>(), 3);
        assert_eq!(scene.water.len(), 1);
        let batch = &scene.water[0];
        assert_eq!((batch.start, batch.count), (120, 2));
        assert_eq!((batch.bounds.min.y, batch.bounds.max.y), (0., 0.));
        // West shore bit only. Neither adjacent water nor unloaded plots foam.
        assert_eq!(scene.instances[3].material, 5. + 8.);
        assert_eq!(scene.instances[3].scale[1], 6.);
        assert_eq!(scene.instances[4].material, 6.);
        let (vp, _) = explorer(Vec3::new(4., 0., 4.), 0., 0.6, 32., 32.);
        assert_eq!(scene.pick(vp, 0., 0.), Some([0, 0]));
    }

    #[test]
    fn depth_at_a_shared_corner_is_identical_in_all_four_sheets() {
        let scene = Scene::build(
            [
                [0., -8., -1., -8., 8., 1., 8., 0., 0., 1., 5.],
                [0., 0., -3., -8., 8., 3., 8., 0., 0., 1., 5.],
                [0., -8., -5., 0., 8., 5., 8., 0., 0., 1., 5.],
                [0., 0., -7., 0., 8., 7., 8., 0., 0., 1., 5.],
            ]
            .as_flattened(),
            &[Bounds::from_vertices(&cube())],
            true,
        );
        assert_eq!(scene.instances.len(), 4);
        for sheet in scene.instances {
            let [x, y, z] = sheet.offset;
            let central = u32::from(x < 0.) + 2 * u32::from(z < 0.);
            let packed = (-y - 64.) as u32;
            let depth = |i: u32| (packed >> (6 * i)) & 63;
            assert_eq!(depth(central), 12); // mean of 1, 3, 5 and 7 studs in Quads
            assert_eq!(depth(central ^ 3), (3. * sheet.scale[1]) as u32);
            assert_eq!(sheet.material, 5.);
        }
    }

    #[test]
    fn partial_shore_only_foams_along_the_touching_two_studs() {
        let scene = Scene::build(
            [
                [0., -8., -3., 0., 8., 3., 8., 0., 0., 1., 6.],
                [0., 0., -6., 2., 2., 7., 2., 1., 1., 1., 1.],
                [0., -2., -6., -2., 2., 7., 2., 1., 1., 1., 1.],
            ]
            .as_flattened(),
            &[Bounds::from_vertices(&cube())],
            true,
        );
        assert_eq!(scene.water[0].count, 4);
        check_bank(&scene.instances[2..], -8, 0, |x, z| match (x, z) {
            (-2, 2) => 6. + 16., // east
            (-2, 0) => 6. + 32., // north
            _ => 6.,
        });
        let (vp, _) = explorer(Vec3::new(-1., 1., -1.), 0., 1.4, 8., 8.);
        assert_eq!(scene.pick(vp, 0., 0.), Some([-1, -1]));
    }

    #[test]
    fn waterfall_and_spring_do_not_steal_plot_selection() {
        let scene = Scene::build(
            [
                [0., 0., 0., 2., 0.2, 4., 3., 0., 1., 1., 7.],
                [0., -2., 3.9, 2., 2., 0.1, 3., 0., 1., 1., 6.],
            ]
            .as_flattened(),
            &[Bounds::from_vertices(&cube())],
            false,
        );
        assert!(scene.columns.is_empty() && scene.batches.is_empty());
        assert_eq!(scene.water.len(), 2);
        assert_eq!(scene.water[0].bounds.min.y, 4.);
        assert_eq!(scene.water[1].bounds.min.y, 0.);
    }

    #[test]
    fn medium_plates_draw_but_only_the_underlying_plot_is_picked() {
        let scene = Scene::build(
            [
                [0., -8., 0., -8., 8., 4., 8., 1., 1., 1., 2.],
                [0., -4., 4. - 1. / 3., -2., 4., 1. / 3., 2., 1., 1., 1., 3.],
            ]
            .as_flattened(),
            &[Bounds::from_vertices(&cube())],
            true,
        );
        assert_eq!(scene.instances.len(), 2);
        assert_eq!(scene.instances[0].scale[1], 4. - 1. / 3.);
        assert_eq!(scene.instances[1].scale[1], 1. / 3.);
        assert_eq!(scene.columns.len(), 1);
        assert_eq!(scene.columns[0].max.y, 4.);
        let (vp, _) = explorer(Vec3::new(-2., 4., -1.), 0., 1.4, 32., 32.);
        assert_eq!(scene.pick(vp, 0., 0.), Some([-1, -1]));
    }

    #[test]
    fn landscape_culls_chunks_and_merges_adjacent_visible_ranges_after_rebasing() {
        let mut bytes = Vec::new();
        for (x, z) in [
            (-9, -3),
            (0, -5),
            (0, -5),
            (0, -3),
            (0, -2),
            (0, 4),
            (1, -5),
        ] {
            let mut vertex = [0; LANDSCAPE_STRIDE];
            vertex[6..8].copy_from_slice(&[x as u8, z as u8]);
            for _ in 0..3 {
                bytes.extend(vertex);
            }
        }
        let landscape = Landscape::build(&bytes);
        assert_eq!(landscape.0.len(), 6);
        let view = page::View::new(perspective(Vec3::ZERO, -Vec3::Z, 1., 1.5, 0.), Vec3::ZERO);
        // Skip the side and rear chunks. The near overlap becomes visible
        // after movement in +Z, while the -3 chunk drops out moving toward -Z.
        assert!(landscape.visible(&view, IVec2::ZERO).eq([3..12, 18..21]));
        assert!(landscape.visible(&view, -IVec2::Y).eq([3..15, 18..21]));
        assert!(landscape.visible(&view, IVec2::Y).eq([3..9, 18..21]));
    }

    #[test]
    fn skyline_culling_preserves_towers_above_the_terrain() {
        let eye = Vec3::Y * 160.;
        let view = page::View::new(perspective(eye, eye - Vec3::Z, 0.25, 1., 0.), eye);
        let mut face = [0; 3 * LANDSCAPE_STRIDE];
        face[7] = (-4i8) as u8;
        assert_eq!(
            Landscape::build(&face).visible(&view, IVec2::ZERO).count(),
            0
        );
        face[LANDSCAPE_STRIDE + 2..LANDSCAPE_STRIDE + 4].copy_from_slice(&480i16.to_le_bytes());
        assert_eq!(
            Landscape::build(&face).visible(&view, IVec2::ZERO).next(),
            Some(0..3)
        );
    }

    #[test]
    fn two_chunk_skyline_cells_remain_visible_at_the_frustum_edge() {
        let camera = perspective(
            Vec3::ZERO,
            -Vec3::Z,
            std::f32::consts::FRAC_PI_2,
            1.015625,
            0.,
        );
        let view = page::View::new(camera, Vec3::ZERO);
        // At Z = -2048 the left clip edge is X = -2080, cutting only
        // the eastern half of the 128-stud cell starting at X = -2176.
        let mut face = [0; 3 * LANDSCAPE_STRIDE];
        face[6..8].copy_from_slice(&[(-34i8) as u8, (-32i8) as u8]);
        assert_eq!(
            Landscape::build(&face).visible(&view, IVec2::ZERO).count(),
            0
        );
        face[11] = 2;
        assert_eq!(
            Landscape::build(&face).visible(&view, IVec2::ZERO).next(),
            Some(0..3)
        );
    }

    #[test]
    fn walking_projection_contains_the_horizon_without_moving_the_near_plane() {
        let camera = perspective(Vec3::ZERO, -Vec3::Z, 1.2, 1.5, 0.);
        let depth = |distance| camera.project_point3(-Vec3::Z * distance).z;
        assert!(depth(0.08).abs() < 1e-5);
        assert!((0.0..1.0).contains(&depth(4096.)));
        assert!(depth(4352.) > 1.);
    }

    #[test]
    fn camera_culls_behind_and_shifts_the_chase_view() {
        let matrix = perspective(Vec3::Z * 5., Vec3::ZERO, 1.2, 1.5, 0.24);
        assert!((matrix.project_point3(Vec3::ZERO).y + 0.24).abs() < 1e-5);
        let mut bounds = Bounds::EMPTY;
        bounds.extend(Bounds::from_vertices(&cube()), Instance::IDENTITY);
        assert!(bounds.visible(&planes(matrix)));
        bounds.min.z += 10.;
        bounds.max.z += 10.;
        assert!(!bounds.visible(&planes(matrix)));
    }
}
