//! Per-player animation of the shared type-42 pose atlas.
use crate::avatar::POSES;
#[cfg(target_arch = "wasm32")]
use wasm_bindgen::prelude::*;

// Distances between opposite foot contacts. The atlas is baked at full
// sprint reach, so blending it toward neutral scales the entire stride.
const WALK: f64 = 2.;
const BACK: f64 = 1.6;
const SPRINT: f64 = 2.5;

#[derive(Default)]
#[cfg_attr(target_arch = "wasm32", wasm_bindgen)]
pub struct AvatarGait {
    last_time: f64,
    previous_distance: Option<f64>,
    phase: f64,
    length: f64,
    footfall: bool,
    stride: f64,
    air: f64,
    reversing: bool,
    pub(crate) hip_turn: f64,
    pub(crate) lean: f32,
    pub(crate) weights: [f32; POSES],
}

#[cfg_attr(target_arch = "wasm32", wasm_bindgen)]
impl AvatarGait {
    #[cfg_attr(target_arch = "wasm32", wasm_bindgen(constructor))]
    pub fn new() -> Self {
        // Start over one supporting boot. The first contact occurs half a
        // step into travel, in either direction.
        Self {
            phase: 2.,
            ..Self::default()
        }
    }

    /// True for the update on which a new sole touches down. Both audio
    /// and rendering follow the same phase even if a frame was skipped.
    #[cfg_attr(target_arch = "wasm32", wasm_bindgen(getter))]
    pub fn footfall(&self) -> bool {
        self.footfall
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
        self.footfall = false;
        self.lean = 0.;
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

        // Local and remote players report their actual speed, including
        // acceleration and the effect of sliding along a wall.
        let run = ((vx.hypot(vz) - 8.5) / (14. - 8.5)).clamp(0., 1.);
        let reach = if self.reversing {
            BACK
        } else {
            WALK + run * (SPRINT - WALK)
        };
        if self.length == 0. || self.stride < 0.01 {
            self.length = reach;
        }
        let delta = distance - previous;
        if grounded && moving && delta > 0. && delta <= 3. {
            // Measure progress about mid-stance, where the ankle is directly
            // under the hip. Preserve the planted foot's offset whenever the
            // reach changes, including while accelerating into a sprint.
            let old = self.length;
            self.length += (reach - old) * ease;
            // At a contact both soles are down. Select the stance about
            // to begin, so departing that exact pose cannot sound it twice.
            let sign = if self.reversing { -1. } else { 1. };
            let along = (self.phase * sign).rem_euclid(8.);
            let start = (along / 4.).floor() * 4.;
            let offset = (along - start - 2.) * old / 4.;
            let next = (2. + (offset + delta) * 4. / self.length).max(0.);
            self.footfall = next >= 4.;
            self.phase = ((start + next) * sign).rem_euclid(8.);
        }
        let i = self.phase as usize % 8;
        let t = self.phase.fract();
        let drive = (1. - self.air) * self.stride;
        let walk = drive * self.length / SPRINT;
        // Pitch the upper body forward up to ten degrees during a sprint.
        self.lean =
            (drive * ((self.length - WALK) / (SPRINT - WALK)).max(0.) * 10_f64.to_radians()) as f32;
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
        walk(&mut gait, PI, [0., 1.], 25);
        // 0.4 studs backward is a quarter backstep. Subsequent forward
        // travel cancels it, even as the stride returns to walking length.
        assert!((gait.phase - 1.).abs() < 1e-5);
        assert!((gait.weights[1] - 0.64).abs() < 1e-4);
        walk(&mut gait, PI, [0., -1.], 24);
        assert!((gait.phase - 2.).abs() < 1e-5);
        assert!((gait.weights[2] - 0.8).abs() < 1e-4);
    }

    #[test]
    fn landing_exactly_on_a_contact_reports_it_once_in_either_direction() {
        for (vz, step) in [(-8.5, WALK), (8.5, BACK)] {
            let mut gait = AvatarGait::new();
            for (i, d) in [0., step / 2., step / 2. + 0.1].into_iter().enumerate() {
                gait.update(1, PI, d, true, 0., 0., vz, true, 0., 100. * i as f64);
                assert_eq!(gait.footfall(), i == 1);
            }
        }
    }

    #[test]
    fn a_delayed_reverse_sample_can_span_more_than_one_contact() {
        let mut gait = AvatarGait::new();
        for d in [0., 0.8, 3.2] {
            gait.update(1, PI, d, true, 0., 0., 8.5, true, 0., 100. * d);
        }
        assert!(gait.footfall());
        assert!((gait.phase - 2.).abs() < 1e-5);
        assert!(gait.weights.iter().all(|w| (0. ..=1.).contains(w)));
    }

    #[test]
    fn contacts_track_actual_distance_for_walking_sprinting_strafing_and_reverse() {
        for (vx, vz, reach) in [
            (0., -8.5, WALK),
            (8.5, 0., WALK),
            (0., -14., SPRINT),
            (0., 8.5, BACK),
        ] {
            let mut gait = AvatarGait::new();
            let mut contacts = 0;
            // Uneven samples straddle foot contacts without landing on one.
            for i in 0..=120 {
                let distance = i as f64 * 0.095;
                gait.update(1, PI, distance, true, vx, 0., vz, true, 0., 16. * i as f64);
                contacts += usize::from(gait.footfall());
                assert_eq!(contacts, (distance / reach + 0.5).floor() as usize);
            }
            let weight = gait.weights[..8].iter().sum::<f32>();
            assert!((weight - (reach / SPRINT) as f32).abs() < 1e-5);
            if reach == SPRINT {
                assert!((gait.lean - 10_f32.to_radians()).abs() < 1e-5);
            } else {
                assert_eq!(gait.lean, 0.);
            }
            let phase = gait.phase;
            // A jump, teleport or stationary update mustn't replay footsteps.
            for (time, grounded, distance, moving) in [
                (1936., false, 12.7, true),
                (1952., true, 65., true),
                (1968., true, 65., false),
            ] {
                gait.update(1, PI, distance, grounded, vx, 0., vz, moving, 0., time);
                assert!(!gait.footfall());
                assert_eq!(gait.phase, phase);
            }
        }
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
            // The unassigned portion of a short step belongs to neutral.
            let total = gait.air + (1. - gait.air) * WALK / SPRINT;
            assert!((weights.iter().sum::<f32>() - total as f32).abs() < 1e-5);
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
        assert!(gait.weights[..8].iter().sum::<f32>() > 0.7);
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
