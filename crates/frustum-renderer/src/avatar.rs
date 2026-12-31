//! One neutral type-42 mesh and fifteen poses shared by the crowd.
#[repr(C)]
#[derive(Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
pub struct Vertex {
    pub position: [f32; 3],
    pub normal: [f32; 3],
    pub color: [f32; 3],
    pub yaw_influence: f32,
}

use crate::fabric::{fabric, Rgb};
#[cfg(test)]
use crate::fabric::{rgb, JACKETS};
use crate::scene::Bounds;
use glam::{Mat4, Vec3, Vec4};

// Both the lean pivot and the yaw axis pass through this point in figure_vertex.
const BELT: Vec3 = Vec3::new(0., 2., 0.);

/// Bound the uploaded positions once, including zero-filled atlas rows.
/// Lean and per-part yaw can rotate a vertex but cannot change its radius.
pub fn pose_radius(data: &[f32], stride: usize) -> f32 {
    let mut squared = BELT.length_squared();
    for vertex in data.chunks_exact(stride) {
        let d = Vec3::from_slice(vertex).distance_squared(BELT);
        if !d.is_finite() {
            return f32::INFINITY;
        }
        squared = squared.max(d);
    }
    // Leave room for rounding in the GPU blends and rotations.
    squared.sqrt() * 1.001
}

/// The label shader extends the quad equally to both sides of the anchor
/// and upward by the full height. Its visibility is independent of the body.
pub fn label_visible([x, y, z, width, height]: [f32; 5], clip: Mat4, viewport: [f32; 4]) -> bool {
    let p = clip * Vec4::new(x, y, z, 1.);
    if !p.is_finite() || viewport[0] <= 0. || viewport[1] <= 0. {
        return true;
    }
    let pad = 1e-4 * p.w.abs().max(1.);
    p.z >= -pad
        && p.z <= p.w + pad
        && p.x.abs() <= (1. + width / viewport[0]) * p.w + pad
        && p.y <= p.w + pad
        && p.y >= -(1. + 2. * height / viewport[1]) * p.w - pad
}

/// The vertex shader replaces the two fabric dyes. All other colours are
/// already linear and need no per-player adjustment.
pub fn neutral(data: &[f32], stride: usize) -> Vec<Vertex> {
    let (jacket, sleeve) = fabric(1);
    data.chunks_exact(stride)
        .map(|vertex| {
            let color = [vertex[6], vertex[7], vertex[8]];
            let matches = |dye: Rgb| (0..3).all(|i| (color[i] - dye[i]).abs() < 1e-5);
            let color = if matches(jacket) {
                [-1.; 3]
            } else if matches(sleeve) {
                [-2.; 3]
            } else {
                color
            };
            Vertex {
                position: [vertex[0], vertex[1], vertex[2]],
                normal: [vertex[3], vertex[4], vertex[5]],
                color,
                yaw_influence: vertex.get(9).copied().unwrap_or_default(),
            }
        })
        .collect()
}

// The shader fetches two adjacent RGBA texels per vertex. A single upload
// for each pose serves every visible minifigure for the whole session.
pub const WIDTH: usize = 512;
pub const POSES: usize = 15;

pub fn texels(data: &[f32]) -> Vec<[f32; 4]> {
    let mut out = Vec::new();
    for &[x, y, z, nx, ny, nz, ..] in data.as_chunks::<9>().0 {
        out.push([x, y, z, 0.]);
        out.push([nx, ny, nz, 0.]);
    }
    out.resize(out.len().next_multiple_of(WIDTH), [0.; 4]);
    out
}

/// Up to two step poses, two jump poses and one glance can overlap.
/// The neutral pose supplies the remainder. Send only these weights and
/// transforms each frame, regardless of the mesh's vertex count.
#[repr(C)]
#[derive(Clone, Copy, bytemuck::Zeroable, bytemuck::Pod)]
pub struct Player {
    pub transform: [f32; 4],
    pub jacket: Rgb,
    pub sleeve: Rgb,
    pub rows: [f32; 4],
    pub weights: [f32; 4],
    pub fifth: [f32; 2],
    pub hip_turn: f32,
    pub lean: [f32; 2],
}

impl Player {
    pub fn visible(&self, radius: f32, planes: &[Vec4; 6]) -> bool {
        // The shader adds weighted differences from neutral. Custom blends
        // may exceed unit total weight, leaving a negative neutral weight.
        let total = self.weights.iter().sum::<f32>() + self.fifth[1];
        let extent = Vec3::splat(radius * (total + (1. - total).abs()));
        let center = Vec3::from_slice(&self.transform) + BELT;
        if !center.is_finite() || !extent.is_finite() {
            return true;
        }
        Bounds {
            min: center - extent,
            max: center + extent,
        }
        .visible(planes)
    }

    pub fn new(
        id: u32,
        transform: [f32; 4],
        weights: &[f32],
        rows_per_pose: u32,
        hip_turn: f32,
        lean: f32,
    ) -> Self {
        let (jacket, sleeve) = fabric(id);
        let mut player = Self {
            transform,
            jacket,
            sleeve,
            rows: [0.; 4],
            weights: [0.; 4],
            fifth: [0.; 2],
            // Omitted scalar arguments arrive from JavaScript as NaN.
            hip_turn: if hip_turn.is_finite() { hip_turn } else { 0. },
            lean: [lean.sin(), lean.cos()],
        };
        for (i, (pose, &weight)) in weights
            .iter()
            .take(POSES)
            .enumerate()
            .filter(|&(_, &w)| w > 0. && w <= 1.)
            .enumerate()
        {
            let row = (pose as u32 * rows_per_pose) as f32;
            if i == 4 {
                player.fifth = [row, weight];
                break;
            }
            player.rows[i] = row;
            player.weights[i] = weight;
        }
        player
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::scene::{explorer, perspective, planes};

    #[test]
    fn body_bounds_cover_custom_poses_and_extrapolated_blends() {
        let clip = planes(explorer(BELT, 0., 0., 10., 10.).0);
        let neutral = pose_radius(&[2., 2., 0., 0., 0., 1., 1., 0., 0., 1.], 10);
        let extended = pose_radius(&[-4., 2., 0., 0., 0., 1., 1., 0., 0.], 9);
        let player = |x, weights: &[f32]| Player::new(1, [x, 0., 0., 0.], weights, 1, 0., 0.);
        let edge = player(8.9, &[1.]);
        assert!(!edge.visible(neutral, &clip));
        assert!(edge.visible(extended, &clip));
        assert!(!player(9.1, &[1.]).visible(extended, &clip));
        // Five poses at x = -2 can move a neutral vertex at x = 2 to x = -3.
        assert!(!player(7.8, &[0.25; 4]).visible(neutral, &clip));
        assert!(player(7.8, &[0.25; 5]).visible(neutral, &clip));
        assert!(edge.visible(f32::INFINITY, &clip));
    }

    #[test]
    fn shifted_camera_retains_near_and_partly_visible_players() {
        let clip = planes(perspective(BELT, BELT - Vec3::Z, 1., 1., 0.5));
        let visible =
            |x, y, z| Player::new(1, [x, y, z, 2.], &[0.3, 0.7], 1, -1.2, 0.17).visible(3., &clip);
        assert!(!visible(0., 0., 20.));
        assert!(!visible(30., 0., -10.));
        assert!(visible(0., 0., 1.));
        assert!(visible(6., 0., -10.));
        assert!(visible(0., 9., -10.));
        assert!(!visible(0., -9., -10.));
    }

    #[test]
    fn label_can_overlap_the_view_when_its_anchor_is_outside() {
        let clip = explorer(Vec3::ZERO, 0., 0., 10., 10.).0;
        let visible = |x, y| label_visible([x, y, 0., 20., 10.], clip, [100., 100., 0., 0.]);
        assert!(visible(5.9, -5.9));
        assert!(visible(-5.9, 0.));
        assert!(!visible(6.1, 0.));
        assert!(!visible(0., -6.1));
        assert!(!visible(0., 5.1));
        assert!(!label_visible(
            [0., 0., 1., 20., 10.],
            perspective(Vec3::ZERO, -Vec3::Z, 1., 1., 0.),
            [100., 100., 0., 0.]
        ));
    }

    #[test]
    fn players_share_pose_data_but_keep_their_own_transforms_and_uniforms() {
        let data: Vec<f32> = [JACKETS[0], 0xff9827, 0xf3b080]
            .into_iter()
            .flat_map(|hex| {
                let [r, g, b] = rgb(hex);
                [1., 2., 3., 0., 0., 1., r, g, b]
            })
            .collect();
        let base = neutral(&data, 9);
        assert!(base.iter().all(|v| v.yaw_influence == 0.));
        assert_eq!(base[0].color, [-1.; 3]);
        assert_eq!(base[1].color, [-2.; 3]);
        assert_eq!(base[2].color, rgb(0xf3b080));
        let pose = texels(&data);
        assert_eq!(pose.len(), WIDTH);
        assert_eq!(pose[4], [1., 2., 3., 0.]);
        assert_eq!(pose[5], [0., 0., 1., 0.]);
        let player = Player::new(2, [1., 2., 3., 4.], &[], 1, f32::NAN, 0.);
        assert_eq!(player.lean, [0., 1.]);
        assert_eq!(player.hip_turn, 0.);
        assert_eq!(player.transform, [1., 2., 3., 4.]);
        assert_eq!(player.jacket, rgb(JACKETS[1]));
        assert_ne!(player.sleeve, rgb(0xff9827));
        assert_eq!(player.weights, [0.; 4]);
    }

    #[test]
    fn packs_every_active_pose_across_walk_jump_and_glance() {
        let mut weights = [0.; POSES];
        for i in [0, 7, 9, 10, 12] {
            weights[i] = 0.125;
        }
        let player = Player::new(1, [0.; 4], &weights, 48, -1.2, 0.12);
        assert_eq!(player.lean, [0.12_f32.sin(), 0.12_f32.cos()]);
        assert_eq!(player.hip_turn, -1.2);
        assert_eq!(player.rows, [0., 336., 432., 480.]);
        assert_eq!(player.weights, [0.125; 4]);
        assert_eq!(player.fifth, [576., 0.125]);
        assert_eq!(size_of::<Player>(), 92);
    }

    #[test]
    fn rigged_neutral_keeps_yaw_weights_separate_from_fabric() {
        let mut data = Vec::new();
        for turn in [1., 0.6, 0.] {
            data.extend([1., 2., 3., 0., 0., 1.]);
            data.extend(fabric(1).0);
            data.push(turn);
        }
        let vertices = neutral(&data, 10);
        assert_eq!(size_of::<Vertex>(), 40);
        assert_eq!(vertices.len(), 3);
        for (v, turn) in vertices.iter().zip([1., 0.6, 0.]) {
            assert_eq!(v.position, [1., 2., 3.]);
            assert_eq!(v.normal, [0., 0., 1.]);
            assert_eq!(v.color, [-1.; 3]);
            assert_eq!(v.yaw_influence, turn);
        }
    }
}
