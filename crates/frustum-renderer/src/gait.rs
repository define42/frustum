//! Per-player animation of the shared type-42 pose atlas.
use crate::avatar::POSES;
#[cfg(target_arch = "wasm32")]
use wasm_bindgen::prelude::*;

#[derive(Default)]
#[cfg_attr(target_arch = "wasm32", wasm_bindgen)]
pub struct AvatarGait {
    last_time: f64,
    previous_distance: Option<f64>,
    phase: f64,
    stride: f64,
    air: f64,
    reversing: bool,
    pub(crate) hip_turn: f64,
    pub(crate) weights: [f32; POSES],
}

#[cfg_attr(target_arch = "wasm32", wasm_bindgen)]
impl AvatarGait {
    #[cfg_attr(target_arch = "wasm32", wasm_bindgen(constructor))]
    pub fn new() -> Self {
        Self::default()
    }

    /// Use the displayed pose and actual velocity after collision resolution.
    /// Return whether the viewer should keep drawing while the body settles.
    #[allow(clippy::too_many_arguments)]
    pub fn update(
        &mut self,
        id: u32,
        yaw: f64,
        distance: f64,
        grounded: bool,
        vx: f64,
        vy: f64,
        vz: f64,
        moving: bool,
        feet: f64,
        time_ms: f64,
    ) -> bool {
        let now = time_ms / 1000.;
        let dt = (now - self.last_time).clamp(0., 0.1);
        self.last_time = now;
        let ease = 1. - (-25. * dt).exp();
        let stride = if moving { 1. } else { 0. };
        let air = if grounded { 0. } else { 1. };
        self.stride += (stride - self.stride) * ease;
        self.air += (air - self.air) * ease;

        self.weights.fill(0.);
        let previous = self.previous_distance.replace(distance).unwrap_or(distance);

        // Tread water even at rest, using the foot height shared by local and
        // remote players. The viewer controls the redraw rate for idle swimmers.
        if feet < -3.8 && (!grounded || feet < -4.) {
            self.reversing = false;
            self.hip_turn = 0.;
            let stroke = 0.5 + 0.5 * (now * 3.5 + distance * 0.65 + f64::from(id)).sin();
            self.weights[13] = stroke as f32;
            self.weights[14] = (1. - stroke) as f32;
            return false;
        }

        // A wall slide can turn the hips independently of the gaze. Use
        // hysteresis near a strafe to avoid swapping feet on small corrections.
        let turn = if moving && grounded && (vx != 0. || vz != 0.) {
            let (s, c) = yaw.sin_cos();
            let forward = vx * s + vz * c;
            let sideways = vx * c - vz * s;
            let threshold = if self.reversing { 0.05 } else { 0.25 };
            self.reversing = forward < -vx.hypot(vz) * threshold;
            if self.reversing {
                (-sideways).atan2(-forward)
            } else {
                sideways.atan2(forward)
            }
        } else {
            self.reversing = false;
            0.
        };
        self.hip_turn += (turn - self.hip_turn) * ease;

        // Two 2.2-stud steps per cycle. Reverse phase continuously when backing up.
        let delta = (distance - previous).max(0.) % 4.4;
        let sign = if self.reversing { -1. } else { 1. };
        self.phase = (self.phase + sign * delta * 8. / 4.4 + 8.) % 8.;
        let i = self.phase as usize;
        let t = self.phase.fract();
        let walk = (1. - self.air) * self.stride;
        self.weights[i] = (walk * (1. - t)) as f32;
        self.weights[(i + 1) % 8] = (walk * t) as f32;

        // Blend launch, apex and landing by vertical speed.
        let speed = (vy / 19.5).clamp(-1., 1.);
        self.weights[8] = (self.air * speed.max(0.)) as f32;
        self.weights[9] = (self.air * (1. - speed.abs())) as f32;
        self.weights[10] = (self.air * (-speed).max(0.)) as f32;

        // Stagger the two idle glances. Unused weight belongs to the rest pose.
        let glance = (now * 0.85 + (f64::from(id) - 1.) * 1.7).sin().powi(5);
        let head = if glance > 0. { 11 } else { 12 };
        self.weights[head] = ((1. - self.air) * (1. - self.stride) * glance.abs()) as f32;
        self.stride > 0.01 || self.hip_turn.abs() > 0.01
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::f64::consts::{FRAC_PI_2, PI};

    fn walk(gait: &mut AvatarGait, yaw: f64, [x, z]: [f64; 2], ticks: usize) -> bool {
        let speed = x.hypot(z);
        let mut settling = false;
        for _ in 0..ticks {
            let time = (gait.last_time + 1. / 60.) * 1000.;
            let distance = gait.previous_distance.unwrap_or_default() + speed / 60.;
            settling = gait.update(1, yaw, distance, true, x, 0., z, speed > 0., 0., time);
        }
        settling
    }

    #[test]
    fn wall_slide_turns_legs_relative_to_gaze_then_settles() {
        let mut gait = AvatarGait::new();
        // One degree off a head-on impact, the wall blocks all Z motion.
        let angle = 1_f64.to_radians();
        let yaw = PI - angle;
        assert!(walk(&mut gait, yaw, [angle.sin(), 0.], 60));
        assert!((yaw + gait.hip_turn - FRAC_PI_2).abs() < 1e-5);
        assert!(walk(&mut gait, yaw, [0., 0.], 1));
        assert!(!walk(&mut gait, yaw, [0., 0.], 59));
        assert!(gait.hip_turn.abs() < 1e-5);
        assert!(gait.weights[..8].iter().all(|&weight| weight < 0.01));
    }

    #[test]
    fn strafe_and_reverse_keep_their_side_near_the_transition() {
        let mut gait = AvatarGait::new();
        walk(&mut gait, PI, [0.5, 0.], 60);
        assert!((gait.hip_turn + FRAC_PI_2).abs() < 1e-5);
        walk(&mut gait, PI, [1., 0.1], 1);
        assert!(!gait.reversing);
        walk(&mut gait, PI, [0., 1.], 60);
        assert!(gait.reversing);
        assert!(gait.hip_turn.abs() < 1e-5);
        walk(&mut gait, PI, [1., 0.1], 1);
        assert!(gait.reversing);
        walk(&mut gait, PI, [1., 0.], 1);
        assert!(!gait.reversing);
    }

    #[test]
    fn backpedaling_reverses_the_stride_without_resetting_phase() {
        let mut gait = AvatarGait::new();
        walk(&mut gait, PI, [0., 0.], 1);
        // At one stud per second, 33 ticks advance one of eight poses.
        walk(&mut gait, PI, [0., 1.], 33);
        assert!(gait.weights[7] > 0.99);
        walk(&mut gait, PI, [0., -1.], 33);
        assert!(gait.weights[0] > 0.99);
    }

    #[test]
    fn jump_blends_launch_apex_and_landing_and_clears_the_hip_turn() {
        let mut gait = AvatarGait::new();
        walk(&mut gait, PI, [1., 0.], 60);
        for (i, vy) in [24., 9.75, 0., -9.75, -24.].into_iter().enumerate() {
            let ms = 1100. + 100. * i as f64;
            gait.update(1, PI, 1., false, 1., vy, 0., true, 0., ms);
            let weights = &gait.weights;
            let expected = [
                [1., 0., 0.],
                [0.5, 0.5, 0.],
                [0., 1., 0.],
                [0., 0.5, 0.5],
                [0., 0., 1.],
            ][i];
            for (&weight, target) in weights[8..11].iter().zip(expected) {
                assert!((f64::from(weight) - gait.air * target).abs() < 1e-6);
            }
            assert!((weights.iter().sum::<f32>() - 1.).abs() < 1e-5);
        }
        assert!(gait.hip_turn.abs() < 1e-5);
    }

    #[test]
    fn swim_strokes_replace_land_poses_and_continue_when_stationary() {
        let mut gait = AvatarGait::new();
        walk(&mut gait, PI, [1., 0.], 60);
        let mut stroke = None;
        for ms in [1100., 1400.] {
            assert!(!gait.update(1, PI, 1., false, 0., 0., 0., false, -4., ms));
            assert_eq!(gait.hip_turn, 0.);
            assert_eq!(&gait.weights[..13], &[0.; 13]);
            assert_eq!(gait.weights[13] + gait.weights[14], 1.);
            assert_ne!(stroke, Some(gait.weights[13]));
            stroke = Some(gait.weights[13]);
        }
        // A swimmer can rest on the bottom. Shallow ground is still walkable.
        gait.update(1, PI, 2., true, 1., 0., 0., true, -4.1, 1500.);
        assert_eq!(gait.weights[13] + gait.weights[14], 1.);
        gait.update(1, PI, 2., true, 1., 0., 0., true, -4., 1600.);
        assert_eq!(&gait.weights[13..], &[0., 0.]);
        assert!(gait.weights[..8].iter().sum::<f32>() > 0.9);
    }

    #[test]
    fn idle_glances_are_staggered_by_player_id() {
        let mut gait = AvatarGait::new();
        let ms = 1000. * FRAC_PI_2 / 0.85;
        assert!(!gait.update(1, PI, 0., true, 0., 0., 0., false, 0., ms));
        assert_eq!(&gait.weights[11..13], &[1., 0.]);
        assert!(!gait.update(3, PI, 0., true, 0., 0., 0., false, 0., ms));
        assert_eq!(gait.weights[11], 0.);
        assert!(gait.weights[12] > 0.8);
    }
}
