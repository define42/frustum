//! Perspective camera only. Test precise nearby faces first. Local solid
//! and distant draws can also be hidden by several solids covering different tiles.
mod grid;
use super::{planes, Bounds};
use glam::{Mat4, Vec3, Vec4};

const FACE_REACH: f32 = 48.;
pub(super) const REACH: f32 = 96.;
const MAX_FACES: usize = 8;
const MARGIN: f32 = 0.03;

/// Partial coverage can justify checking smaller draws, never skipping them.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum Coverage {
    Clear,
    Partial,
    Full,
}

struct Face {
    axis: usize,
    positive: bool,
    distance: f32,
    slopes: Vec4,
    priority: f32,
}

// The four outward extents perpendicular to an axis, relative to the eye.
fn sides(b: Bounds, axis: usize) -> Vec4 {
    let (u, v) = ((axis + 1) % 3, (axis + 2) % 3);
    Vec4::new(-b.min[u], b.max[u], -b.min[v], b.max[v])
}

impl Face {
    fn hides(&self, b: Bounds) -> bool {
        let i = self.axis;
        let (near, far) = if self.positive {
            (b.min[i], b.max[i])
        } else {
            (-b.max[i], -b.min[i])
        };
        if near <= self.distance + MARGIN {
            return false;
        }
        // The cone through the face expands linearly. Test both ends of
        // the target since a slope can be negative for an off-axis wall.
        let limit = (self.slopes * near).min(self.slopes * far);
        sides(b, i).cmplt(limit).all()
    }
}

#[derive(Default)]
pub(crate) struct Occlusion {
    eye: Vec3,
    axis_weight: Vec3,
    planes: [Vec4; 6],
    near: Option<Vec3>,
    faces: Vec<Face>,
    grid: grid::Grid,
}

impl Occlusion {
    pub(crate) fn clear(&mut self, eye: Vec3, clip: Mat4) {
        self.faces.clear();
        self.grid.clear(clip);
        self.eye = eye;
        self.planes = planes(clip);
        self.near = None;
        let forward = clip.row(3).truncate();
        if forward == Vec3::ZERO {
            return; // Orthographic cameras have parallel rays.
        }
        // A face perpendicular to the view can hide scenery straight
        // ahead. Side-on faces still matter towards the screen edges.
        self.axis_weight = forward.abs() + Vec3::splat(0.125);
        // Bound the near rectangle on each world axis, including lens shift.
        // A face beyond this bound cannot be clipped away on any visible ray.
        let inverse = clip.inverse();
        let mut extent = Vec3::ZERO;
        for x in [-1., 1.] {
            for y in [-1., 1.] {
                let p = inverse.project_point3(Vec3::new(x, y, 0.));
                if !p.is_finite() {
                    return;
                }
                extent = extent.max((p - eye).abs());
            }
        }
        self.near = Some(extent + MARGIN);
    }

    pub(super) fn overlaps(&self, bounds: Bounds) -> bool {
        bounds.visible(&self.planes)
    }

    pub(crate) fn add(&mut self, bounds: Bounds) {
        let Some(near) = self.near else { return };
        let b = bounds.translated(-self.eye);
        let gap = b.min.max(-b.max).max(Vec3::ZERO);
        let distance_sq = gap.length_squared();
        if distance_sq > REACH * REACH || !b.min.cmple(b.max).all() || !bounds.visible(&self.planes)
        {
            return;
        }
        self.grid.add(self.eye, bounds);
        if distance_sq > FACE_REACH * FACE_REACH {
            return;
        }
        for axis in 0..3 {
            let distance = gap[axis];
            if distance <= near[axis] {
                continue;
            }
            // Inset the projected edges to allow for rounding and rasterization.
            let edges = sides(b, axis) - Vec4::splat(MARGIN + 0.001 * distance);
            let width = edges.x + edges.y;
            let height = edges.z + edges.w;
            if width <= 0. || height <= 0. {
                continue;
            }
            // Estimate the shorter angular span at the face centre. The
            // distance/range factor accounts for foreshortening. This keeps
            // long strips and nearby floor tiles from displacing useful
            // walls. The ranking alone never rejects a batch.
            let mut center = (b.min + b.max) * 0.5;
            center[axis] = distance;
            let priority =
                self.axis_weight[axis] * width.min(height) * distance / center.length_squared();
            if self.faces.len() == MAX_FACES && self.faces[MAX_FACES - 1].priority >= priority {
                continue;
            }
            let index = self.faces.partition_point(|f| f.priority >= priority);
            if self.faces.len() == MAX_FACES {
                self.faces.pop();
            }
            self.faces.insert(
                index,
                Face {
                    axis,
                    positive: b.min[axis] > 0.,
                    distance,
                    slopes: edges / distance,
                    priority,
                },
            );
        }
    }

    pub(super) fn finish(&mut self) {
        self.grid.reduce();
    }

    pub(crate) fn hides(&self, bounds: Bounds) -> bool {
        if self.faces.is_empty() || !bounds.min.cmple(bounds.max).all() {
            return false;
        }
        let b = bounds.translated(-self.eye);
        self.faces.iter().any(|f| f.hides(b))
    }

    pub(crate) fn hides_solid(&self, bounds: Bounds) -> bool {
        self.hides(bounds) || self.grid.hides(bounds)
    }

    pub(crate) fn distant(&self, bounds: Bounds) -> Coverage {
        if self.hides(bounds) {
            Coverage::Full
        } else {
            self.grid.coverage(bounds)
        }
    }

    // Conservative bounds of the eye and the entire near rectangle,
    // including the margin computed for a shifted or pitched lens.
    pub(super) fn near_bounds(&self) -> Option<Bounds> {
        self.near.map(|extent| Bounds {
            min: self.eye - extent,
            max: self.eye + extent,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::scene::{explorer, perspective};

    fn rect(min: [f32; 3], max: [f32; 3]) -> Bounds {
        Bounds {
            min: min.into(),
            max: max.into(),
        }
    }

    fn forward() -> Occlusion {
        let mut occlusion = Occlusion::default();
        occlusion.clear(Vec3::ZERO, perspective(Vec3::ZERO, Vec3::Z, 1.2, 1.5, 0.));
        occlusion
    }

    #[test]
    fn wall_hides_whole_batches_and_water_but_never_its_own_face() {
        let mut o = forward();
        let wall = rect([-2., -2., 4.], [2., 2., 5.]);
        let water = rect([-8., -3., 20.], [8., -3., 36.]);
        o.add(wall);
        assert!(o.hides(water));
        assert!(o.hides(rect([-8., -3., 20.], [8., 9., 36.])));
        assert!(!o.hides(wall));
        assert!(!o.hides(rect([-1., -1., 3.], [1., 1., 10.])));
        assert!(!o.hides(water.translated(Vec3::X * 2.))); // grazing
        assert!(!o.hides(water.translated(Vec3::Y * 14.))); // above wall
        let (clip, eye) = explorer(Vec3::ZERO, 0., 0.4, 8., 8.);
        o.clear(eye, clip);
        o.add(wall);
        assert!(!o.hides(water));
    }

    #[test]
    fn opening_and_off_axis_far_corner_remain_visible() {
        let mut o = forward();
        o.add(rect([-4., -3., 4.], [-1., 3., 5.]));
        o.add(rect([1., -3., 4.], [4., 3., 5.]));
        assert!(!o.hides(rect([-5., -1., 8.], [5., 1., 10.])));
        for x in [-4., 4.] {
            let target = rect([x - 0.5, -1., 8.], [x + 0.5, 1., 10.]);
            assert!(o.hides(target));
            // Only the far corners peek through the opening.
            assert!(!o.hides(Bounds {
                max: target.max + 10. * Vec3::Z,
                ..target
            }));
        }
    }

    #[test]
    fn near_clip_and_camera_inside_an_occluder_are_safe() {
        let mut o = forward();
        let target = rect([-2., -2., 10.], [2., 2., 20.]);
        for z in [-1., 0., 0.04, 0.08, 0.081] {
            o.add(rect([-5., -4., z], [5., 4., 1.]));
            assert!(!o.hides(target));
        }
        o.add(rect([-5., -4., 0.2], [5., 4., 1.]));
        assert!(o.hides(target));
    }

    #[test]
    fn a_wide_oblique_wall_or_floor_can_extend_behind_the_camera() {
        let eye = Vec3::new(0., 2., 0.);
        let mut o = Occlusion::default();
        let water = rect([0., 0., 16.], [24., 0., 32.]);
        let view = perspective(eye, eye + Vec3::new(0.7, -0.2, 1.), 1.2, 1.5, 0.24);
        o.clear(eye, view);
        o.add(rect([-32., 0., 2.], [32., 28., 3.]));
        assert!(o.hides(water));

        o.clear(eye, view);
        assert!(!o.hides(water));
        o.add(rect([-32., -1., -32.], [32., 0., 32.]));
        assert!(!o.hides(water)); // coincident top
        assert!(o.hides(water.translated(-Vec3::Y * 2.)));
    }

    #[test]
    fn translated_and_pitched_views_work_on_every_axis() {
        let eye = Vec3::new(61., 5., -72.);
        let mut o = Occlusion::default();
        for axis in [Vec3::X, Vec3::Y, Vec3::Z] {
            for direction in [-axis, axis] {
                let center = eye + 4. * direction;
                let target = eye + 30. * direction;
                o.clear(eye, perspective(eye, center + Vec3::ONE, 1.2, 1.5, 0.24));
                let half = Vec3::splat(2.) - 1.5 * axis;
                o.add(Bounds {
                    min: center - half,
                    max: center + half,
                });
                let batch = Bounds {
                    min: target - Vec3::ONE,
                    max: target + Vec3::ONE,
                };
                assert!(o.hides(batch));
                assert!(!o.hides(batch.translated(-60. * direction)));
            }
        }
    }

    #[test]
    fn a_near_wall_displaces_small_distant_faces() {
        let mut o = forward();
        for z in 8..40 {
            o.add(rect([-1., -1., z as f32], [1., 1., z as f32 + 1.]));
        }
        o.add(rect([-2., -2., 4.], [2., 2., 5.]));
        assert_eq!(o.faces.len(), MAX_FACES);
        assert!(o.hides(rect([-2., -1., 6.], [2., 1., 7.])));
    }

    #[test]
    fn a_wall_ahead_survives_a_full_budget_of_ground_and_floor_faces() {
        let wall = rect([-2., -2., 16.], [2., 2., 17.]);
        let trees = rect([-3., -3., 32.], [3., 3., 48.]);
        for wall_first in [true, false] {
            let mut o = forward();
            if wall_first {
                o.add(wall);
            }
            for x in [-8., 0.] {
                for z in [2., 10.] {
                    for y in [-4., 3.] {
                        o.add(rect([x, y, z], [x + 8., y + 1., z + 8.]));
                    }
                }
            }
            if !wall_first {
                assert!(!o.hides(trees));
                o.add(wall);
            }
            assert_eq!(o.faces.len(), MAX_FACES);
            assert!(o.hides(trees));
            assert!(!o.hides(trees.translated(Vec3::X * 2.)));
        }
    }

    #[test]
    fn distant_draw_requires_unbroken_coverage_in_front_of_its_nearest_corner() {
        let target = rect([-26., -8., 100.], [26., 8., 140.]);
        let left = rect([-4., -3., 5.], [0.8, 3., 6.]);
        let right = rect([-0.8, -5., 10.], [6., 5., 12.]);
        for (a, b) in [(left, right), (right, left)] {
            let mut o = forward();
            o.add(a);
            assert_eq!(o.distant(target), Coverage::Partial);
            o.add(b);
            assert!(!o.hides(target)); // Neither face suffices by itself.
            assert_eq!(o.distant(target), Coverage::Full);
            assert_ne!(
                o.distant(rect([-1., -0.4, 9.], [2., 0.4, 40.])),
                Coverage::Full
            );
            assert_ne!(o.distant(target.translated(Vec3::Y * 52.)), Coverage::Full);
            o.clear(Vec3::ZERO, perspective(Vec3::ZERO, Vec3::Z, 1.2, 1.5, 0.));
            // An opening inside a single tile still lets light through.
            o.add(rect([-4., -3., 5.], [0.11, 3., 6.]));
            o.add(rect([0.3, -5., 10.], [6., 5., 12.]));
            assert_ne!(o.distant(target), Coverage::Full);
        }
    }

    #[test]
    fn grid_stays_conservative_at_the_lens_and_screen_edges() {
        let target = rect([-140., -75., 100.], [140., 75., 125.]);
        let mut o = forward();
        o.add(rect([-6., -7., 0.07], [6., 7., 6.]));
        assert_ne!(o.distant(target), Coverage::Full);
        assert_ne!(o.grid.coverage(target), Coverage::Full);
        o.add(rect([-12., -7., 4.], [1., 7., 6.]));
        o.add(rect([-1., -7., 7.], [12., 7., 8.]));
        assert_eq!(o.grid.coverage(target), Coverage::Full);
        assert_ne!(o.grid.coverage(Bounds::EMPTY), Coverage::Full);
        assert_ne!(
            o.grid.coverage(rect([-1., -1., -8.], [1., 1., 18.])),
            Coverage::Full
        );
        let (clip, eye) = explorer(Vec3::ZERO, 0., 0.4, 8., 8.);
        o.clear(eye, clip);
        o.add(rect([-12., -7., 4.], [12., 7., 6.]));
        assert_ne!(o.distant(target), Coverage::Full);
    }
}
