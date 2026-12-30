use super::{chase, first_person, sweep, Frame, Scene, EYE_HEIGHT, MIN_DISTANCE, PIVOT_HEIGHT};

/// Collision-aware chase camera with a short, time-based recovery after a wall.
/// Keep one per viewer and reset it with `Follow::default()` when switching views.
#[derive(Default)]
pub struct Follow {
    last: Option<(f64, f64)>,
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

        // Retain only the length, never an old direction or world position.
        // Shortening always takes effect on the same frame as the obstacle.
        let mut arm = reach;
        if let (Some((then, previous)), Some(time)) = (self.last, now) {
            if previous < reach && time >= then {
                // Don't jump to full extension after an idle redraw.
                let elapsed = (time - then).min(if self.settling { 100. } else { 24. });
                let remaining = (reach - previous) * (-elapsed / 110.).exp();
                if remaining > 0.02 {
                    arm -= remaining;
                }
            }
        }
        self.last = now.map(|time| (time, arm));
        self.settling = arm < reach;
        if !self.settling {
            return clear;
        }
        let ray = offset.map(|v| v * (arm / reach));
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
            target: std::array::from_fn(|i| eye[i] - offset[i] / reach),
            show_avatar: false,
        }
    }
}
