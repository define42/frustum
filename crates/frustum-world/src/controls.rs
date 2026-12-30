//! Browser walking controls shared by offline and networked players.
//! Pointer ownership and key state stay with the browser.

use crate::{Input, DT};

#[derive(Default)]
pub(crate) struct WalkControls {
    stick: [f64; 2],
    jump_pending: bool,
    partial_tick: f64,
}

impl WalkControls {
    /// Offset from the pad centre in CSS pixels. Return the axes for the thumb.
    pub fn set_stick(&mut self, x: f64, z: f64) -> [f64; 2] {
        let length = x.hypot(z);
        self.stick = if length < 4.0 {
            [0.0; 2]
        } else {
            let scale = 1.0 / length.max(33.0);
            [x * scale, z * scale]
        };
        self.stick
    }

    pub fn queue_jump(&mut self) {
        self.jump_pending = true;
    }

    /// Keep a short tap until a full physics tick, including on 120 Hz displays.
    pub fn advance(
        &mut self,
        elapsed: f64,
        yaw_degrees: f64,
        [right, down]: [f64; 2],
        jump_held: bool,
        shift_held: bool,
        in_water: bool,
    ) -> Option<(Input, u32)> {
        self.partial_tick += elapsed.clamp(0.0, 0.15) / DT;
        let ticks = self.partial_tick.floor() as u32;
        if ticks == 0 {
            return None;
        }
        self.partial_tick -= f64::from(ticks);

        // Both views use the camera heading, even when a wall deflects velocity.
        let [x, z] = self.stick;
        let (u, v) = (right + x, down + z);
        let length = u.hypot(v).max(1.0);
        let (sin, cos) = yaw_degrees.to_radians().sin_cos();
        let (s, c) = (sin / length, cos / length);
        let input = Input {
            movement: [c * u + s * v, c * v - s * u].map(|n| n.clamp(-1.0, 1.0)),
            jump: std::mem::take(&mut self.jump_pending) || jump_held,
            // The physics controller uses the sprint button to dive in water.
            sprint: shift_held || (!in_water && x.hypot(z) > 0.9),
        };
        Some((input, ticks))
    }
}

/// Scale swipes to the viewport. All angles here are in degrees.
pub(crate) fn drag(
    [yaw, pitch]: [f64; 2],
    first_person: bool,
    [dx, dy]: [f64; 2],
    width: f64,
) -> [f64; 2] {
    let degrees = 180.0 / (width * 0.65).max(350.0);
    let pitch = pitch + dy * degrees;
    let pitch = if first_person {
        pitch.clamp(-84.0, 84.0)
    } else {
        pitch.clamp(-35.0, 72.0)
    };
    [(yaw - dx * degrees) % 360.0, pitch]
}

pub(crate) fn zoom(first_person: bool, current: f64, factor: f64) -> f64 {
    let next = current * factor;
    if first_person {
        next.clamp(0.5, 1.15)
    } else {
        next.clamp(7.0, 32.0)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::f64::consts::FRAC_1_SQRT_2;

    fn close([x, z]: [f64; 2], [u, v]: [f64; 2]) {
        assert!((x - u).hypot(z - v) < 1e-12, "got [{x}, {z}]");
    }

    #[test]
    fn held_stick_tracks_camera_and_combines_with_keys() {
        let mut controls = WalkControls::default();
        for first in [false, true] {
            close(controls.set_stick(0.0, -55.0), [0.0, -1.0]);
            let (forward, _) = controls
                .advance(DT, 0.0, [0.0; 2], false, false, false)
                .unwrap();
            close(forward.movement, [0.0, -1.0]);
            assert!(forward.sprint);
            let [yaw, _] = drag([0.0; 2], first, [325.0, 0.0], 1000.0);
            let (turned, _) = controls
                .advance(DT, yaw, [0.0; 2], false, false, false)
                .unwrap();
            close(turned.movement, [1.0, 0.0]);
            let (diagonal, _) = controls
                .advance(DT, yaw, [1.0, 0.0], false, false, false)
                .unwrap();
            close(diagonal.movement, [FRAC_1_SQRT_2; 2]);
            controls.set_stick(0.0, 0.0);
            let (strafe, _) = controls
                .advance(DT, yaw, [1.0, 0.0], false, true, false)
                .unwrap();
            close(strafe.movement, [0.0, 1.0]);
            assert!(strafe.sprint);
        }
    }

    #[test]
    fn dead_zone_analog_speed_and_sprint_threshold() {
        let mut controls = WalkControls::default();
        close(controls.set_stick(2.0, 3.0), [0.0; 2]);
        for pixels in [4.0, 16.5, 29.6, 29.8, 33.0, 55.0] {
            controls.set_stick(pixels, 0.0);
            let (input, _) = controls
                .advance(DT, 0.0, [0.0; 2], false, false, false)
                .unwrap();
            close(input.movement, [(pixels / 33.0).min(1.0), 0.0]);
            assert_eq!(input.sprint, pixels > 29.7);
        }
    }

    #[test]
    fn jump_waits_for_tick_and_releases_after_one_batch() {
        let mut controls = WalkControls::default();
        controls.queue_jump();
        let mut step = |seconds, held| controls.advance(seconds, 0.0, [0.0; 2], held, false, false);
        assert!(step(DT / 2.0, false).is_none());
        let (input, ticks) = step(2.0 * DT, false).unwrap();
        assert_eq!(ticks, 2);
        assert!(input.jump);
        assert!(!step(DT / 2.0, false).unwrap().0.jump);
        assert!(step(DT, true).unwrap().0.jump);
        assert_eq!(step(5.0, false).unwrap().1, 9);
    }

    #[test]
    fn phone_drag_wraps_yaw_and_respects_each_view_limit() {
        close(
            drag([300.0, 0.0], false, [-175.0, -200.0], 360.0),
            [30.0, -35.0],
        );
        close(drag([0.0; 2], true, [175.0, 200.0], 360.0), [-90.0, 84.0]);
        assert_eq!(zoom(false, 19.0, 0.1), 7.0);
        assert_eq!(zoom(true, 1.0, 2.0), 1.15);
    }
}
