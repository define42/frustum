use super::{sweep, Scene, CLEARANCE, EYE_HEIGHT};
use frustum_physics::{HEIGHT, STEP_HEIGHT};

/// Smooth the vertical camera pivot before computing either walking view.
/// The player, interaction range and avatar always use the physical feet.
#[derive(Default)]
pub struct StepHeight {
    previous: Option<([f64; 3], f64)>,
    height: f64,
    velocity: f64,
}

impl StepHeight {
    fn snap(&mut self, feet: [f64; 3]) -> [f64; 3] {
        self.height = feet[1];
        self.velocity = 0.;
        feet
    }

    /// Pass the animation timestamp only while grounded and easing is enabled.
    /// Keep drawing until the returned height matches the physical height.
    pub fn sample(
        &mut self,
        scene: &(impl Scene + ?Sized),
        feet: [f64; 3],
        time_ms: Option<f64>,
    ) -> [f64; 3] {
        let [x, y, z] = feet;
        let now = time_ms.filter(|t| t.is_finite() && y >= 0.);
        let last = self.previous;
        self.previous = now.map(|time| (feet, time));
        let (Some(([px, py, pz], then)), Some(time)) = (last, now) else {
            return self.snap(feet);
        };
        // One batch of walking input covers at most 2.1 horizontal studs.
        // Discard history after a teleport or a clock reset.
        if self.height == y
            || time < then
            || (x - px).powi(2) + (z - pz).powi(2) > 9.
            || (y - py).abs() > STEP_HEIGHT + 1e-5
        {
            return self.snap(feet);
        }

        // Exact critically damped response, about 95% in 180 ms. Bound the
        // time advance so a slow frame or an idle redraw can't skip the ease.
        const RATE: f64 = 26.;
        let dt = (time - then).min(if self.height == py { 32. } else { 50. }) / 1000.;
        let gap = self.height - y;
        if self.velocity * gap > 0. {
            self.velocity = 0.;
        }
        let decay = (-RATE * dt).exp();
        let change = (self.velocity + RATE * gap) * dt;
        let mut lag = ((gap + change) * decay).clamp(-STEP_HEIGHT, STEP_HEIGHT);

        // Only a tall down-step can put the old eye above the player's
        // clear volume. Chase can also fall back to eye level at a doorway.
        if lag > HEIGHT - EYE_HEIGHT - CLEARANCE {
            lag *= sweep(scene, [x, y + EYE_HEIGHT, z], [0., lag, 0.]).0;
        }
        if lag * gap <= 0. || lag.abs() <= 0.002 {
            return self.snap(feet);
        }
        self.height = y + lag;
        self.velocity = (self.velocity - RATE * change) * decay;
        [x, self.height, z]
    }
}
