use super::{
    backward, chase, first_person, sweep, Frame, Scene, EYE_HEIGHT, MIN_DISTANCE, PIVOT_HEIGHT,
};

/// Collision-aware chase camera with a short, time-based recovery after a wall.
/// Keep one per viewer and reset it with `Follow::default()` when switching views.
#[derive(Default)]
pub struct Follow {
    last: Option<(f64, f64)>,
    pitch: f64,
    rise: f64,
    blocked: bool,
    settling: bool,
}

impl Follow {
    /// Whether a stationary viewer still needs another frame.
    pub fn settling(&self) -> bool {
        self.settling
    }

    /// Use the same coordinates and angles as [`chase`]. Pass the animation
    /// timestamp in milliseconds, or `None` to disable easing.
    pub fn frame(
        &mut self,
        scene: &(impl Scene + ?Sized),
        feet: [f64; 3],
        yaw: f64,
        pitch: f64,
        distance: f64,
        time_ms: Option<f64>,
    ) -> Frame {
        let clear = chase(scene, feet, yaw, pitch, distance);
        let offset: [f64; 3] = std::array::from_fn(|i| clear.eye[i] - clear.target[i]);
        let reach = offset.iter().map(|n| n * n).sum::<f64>().sqrt();
        let now = time_ms.filter(|t| t.is_finite());
        // Require a little more room to leave eye level than to enter it.
        // This keeps the avatar from flashing on and off at a doorway.
        let release = (MIN_DISTANCE + 0.75).min(distance);
        self.blocked = !clear.show_avatar || (self.blocked && reach + 1e-5 < release);
        if self.blocked {
            self.last = now.map(|time| (time, 0.));
            self.settling = false;
            return if clear.show_avatar {
                first_person(feet, yaw, pitch)
            } else {
                clear
            };
        }

        // Shortening always takes effect on the same frame as the obstacle.
        let mut arm = reach;
        let mut direction = offset.map(|v| v / reach);
        let mut tilting = false;
        if let (Some((then, previous)), Some(time)) = (self.last, now) {
            let elapsed = (time - then).min(if self.settling { 100. } else { 24. });
            if previous < reach && elapsed >= 0. {
                let remaining = (reach - previous) * (-elapsed / 110.).exp();
                if remaining > 0.02 {
                    arm -= remaining;
                }
            }

            // At a lintel the clear ray can switch abruptly between a long,
            // flat view and a short, pitched one. Limit only the automatic
            // tilt. Use the current yaw and recheck the whole proposed ray.
            if previous >= MIN_DISTANCE && self.pitch == pitch && elapsed >= 0. {
                // Allow up to 12 studs/s of tilt recovery. Count arm travel
                // in the same direction, reserving some tilt even if a low
                // wall ends up blocking that extension.
                let tilt = direction[1] - self.rise;
                let travel = (arm - previous) * self.rise * tilt.signum();
                let budget = (elapsed * 0.012).min(0.2);
                let limit = budget - travel.clamp(0., budget * 0.75);
                if tilt.abs() * arm > limit + 1e-6 {
                    let rise = self.rise + tilt.signum() * limit / arm;
                    let eased = backward(yaw, rise.clamp(-1., 1.).asin());
                    let ray = eased.map(|v| v * arm);
                    let safe = arm * sweep(scene, clear.target, ray).0;
                    // Allow for travel towards the wall between frames, but
                    // never pull in more than one extra stud just to ease tilt.
                    if safe >= MIN_DISTANCE && safe >= arm.min(previous) - 1. {
                        direction = eased;
                        arm = safe;
                        tilting = true;
                    }
                }
            }
        }
        self.pitch = pitch;
        self.rise = direction[1];
        self.last = now.map(|time| (time, arm));
        self.settling = tilting || arm < reach;
        if !self.settling {
            return clear;
        }
        let ray = direction.map(|v| v * arm);
        if arm >= MIN_DISTANCE {
            return Frame {
                eye: std::array::from_fn(|i| clear.target[i] + ray[i]),
                ..clear
            };
        }

        // Returning from eye level moves the pivot from eyes to chest.
        // Check the shifted ray too, since a low lintel can block only it.
        let mut pivot = clear.target;
        pivot[1] += (EYE_HEIGHT - PIVOT_HEIGHT) * (1. - arm / MIN_DISTANCE);
        let (safe, _) = sweep(scene, pivot, ray);
        let eye = std::array::from_fn(|i| pivot[i] + safe * ray[i]);
        Frame {
            eye,
            target: std::array::from_fn(|i| eye[i] - direction[i]),
            show_avatar: false,
        }
    }
}
