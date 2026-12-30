mod shore;

use crate::page;
use bytemuck::{Pod, Zeroable};
use glam::{IVec2, Mat4, Vec3, Vec4};
use std::{collections::BTreeMap, ops::Range};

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
    /// Input material 8 marks a bounds-only shoreline sample. It is removed
    /// before draw batching. Opaque supports use [crate::stack_material].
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

#[derive(Clone, Copy)]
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
pub struct Landscape(Vec<(IVec2, f32, Range<u32>)>);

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
            let end = start + group.len() as u32 * 3;
            chunks.push((chunk, span, start..end));
            start = end;
        }
        Self(chunks)
    }

    pub fn visible<'a>(
        &'a self,
        view: &'a page::View,
        offset: IVec2,
    ) -> impl Iterator<Item = Range<u32>> + 'a {
        let ranges = self.0.iter().filter_map(move |(anchor, span, range)| {
            let chunk = *anchor + offset;
            if view.covered(chunk) {
                return None;
            }
            let min = Vec3::new(chunk.x as f32, 0., chunk.y as f32) * 64.;
            let bounds = Bounds {
                min,
                max: min + Vec3::new(*span, 255. / 3., *span),
            };
            bounds.visible(&view.planes).then(|| (0, range.clone()))
        });
        page::merged(ranges).map(|(_, range)| range)
    }
}

pub struct Batch {
    pub mesh: usize,
    pub start: u64,
    pub count: u32,
    pub bounds: Bounds,
}

#[derive(Default)]
pub struct Scene {
    pub batches: Vec<Batch>,
    pub water: Vec<Batch>,
    pub instances: Vec<Instance>,
    columns: Vec<Bounds>,
}

impl Scene {
    /// Each packed record contains the design index and one Instance. Group by
    /// mesh and spatial cell so walking past a wall doesn't draw every stud.
    /// A negative index selects the unit cube under a separate terrain cap.
    /// Its magnitude gives the physical stack height, excluding the skirt
    /// down to bedrock but including the cap.
    pub fn build(records: &[f32], meshes: &[Bounds], walking: bool) -> Self {
        let mut groups = BTreeMap::<_, Vec<Instance>>::new();
        let mut scene = Self::default();
        for row in records.as_chunks::<11>().0 {
            let layers = (-row[0]).max(0.);
            let mesh = row[0].max(0.) as usize;
            let mut instance = *bytemuck::from_bytes::<Instance>(bytemuck::cast_slice(&row[1..]));
            let [x, _, z] = instance.offset;
            let water = mesh == 0 && (4.0..=7.0).contains(&instance.material);
            let cell = if walking && (mesh != 0 || water) {
                16.
            } else {
                64.
            };
            let key = (
                water,
                mesh,
                (x / cell).floor() as i32,
                (z / cell).floor() as i32,
            );
            let pool =
                water && instance.material != 7. && instance.offset[1] + instance.scale[1] == 0.;
            // Physical bricks can span multiple heights and plots. Retain the
            // original sampled columns solely for picking and bank depth.
            let sample = row[0] == 0. && instance.material == 8.;
            if sample || layers > 0. || instance.material == 1. || instance.material == 2. || pool {
                let mut bounds = Bounds::EMPTY;
                bounds.extend(meshes[0], instance);
                scene.columns.push(bounds);
                if sample {
                    continue;
                }
                // Picking and optical depth need the original surface. Only
                // shorten the draw instance by the height of the real cap.
                if layers > 0. || instance.material == 2. {
                    let cap = if layers > 0. && layers % 4. == 0. {
                        4.
                    } else {
                        1.
                    };
                    if layers > 0. {
                        instance.material = crate::stack_material(layers - cap, instance.material);
                    }
                    instance.scale[1] -= cap / 3.;
                    if instance.scale[1] <= 0. {
                        continue;
                    }
                }
            }
            groups.entry(key).or_default().push(instance);
        }
        let shore = if groups.keys().any(|key| key.0) {
            shore::Shore::from_columns(&scene.columns)
        } else {
            shore::Shore::default()
        };
        for ((water, mesh, _, _), instances) in groups {
            let mut bounds = Bounds::EMPTY;
            let start = scene.instances.len();
            for instance in instances {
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
            let batches = if water {
                &mut scene.water
            } else {
                &mut scene.batches
            };
            batches.push(Batch {
                mesh,
                start: (start * size_of::<Instance>()) as u64,
                count: (scene.instances.len() - start) as u32,
                bounds,
            });
        }
        scene
    }

    pub fn pick(&self, view_proj: Mat4, x: f32, y: f32) -> Option<[i32; 2]> {
        let inverse = view_proj.inverse();
        let origin = inverse.project_point3(Vec3::new(x, y, 0.));
        let ray = (inverse.project_point3(Vec3::new(x, y, 1.)) - origin).normalize();
        self.columns
            .iter()
            .filter_map(|column| column.hit(origin, ray).map(|d| (column.min, d)))
            .min_by(|a, b| a.1.total_cmp(&b.1))
            .map(|(p, _)| [(p.x as i32).div_euclid(8), (p.z as i32).div_euclid(8)])
    }
}

pub fn explorer(focus: Vec3, yaw: f32, pitch: f32, w: f32, h: f32) -> (Mat4, Vec3) {
    let direction = Vec3::new(
        yaw.sin() * pitch.cos(),
        pitch.sin(),
        yaw.cos() * pitch.cos(),
    );
    let eye = focus + 655. * direction;
    let projection = Mat4::orthographic_rh(-w / 2., w / 2., -h / 2., h / 2., 1., 1400.);
    (projection * Mat4::look_to_rh(eye, -direction, Vec3::Y), eye)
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
        assert_eq!(scene.water[0].count, 16);
        for sheet in &scene.instances[2..] {
            let [x, _, z] = sheet.offset;
            assert_eq!(sheet.scale, [2., 3., 2.]);
            let edge = match (x, z) {
                (-2., 2.) => 16., // east
                (-2., 0.) => 32., // north
                _ => 0.,
            };
            assert_eq!(sheet.material, 6. + edge);
        }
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
