#![doc = include_str!("../README.md")]
#![forbid(unsafe_code)]

mod follow;
mod steps;

pub use follow::Follow;
use frustum_physics::Scene;
use serde::Serialize;
pub use steps::StepHeight;

/// Height of the figure's eyes above its soles, in studs.
pub const EYE_HEIGHT: f64 = 4.65;
/// Default distance from the chase target in studs.
pub const DEFAULT_DISTANCE: f64 = 14.;
/// Default downward chase angle of 18°, in radians.
pub const DEFAULT_PITCH: f64 = 18_f64.to_radians();

const PIVOT_HEIGHT: f64 = 3.25;
const CLEARANCE: f64 = 0.4;
const MIN_DISTANCE: f64 = 4.5;
const MAX_DISTANCE: f64 = 64.;

/// The two player views and a free camera controlled by the host.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum Mode {
    First,
    #[default]
    Chase,
    Explorer,
}

impl Mode {
    /// Cycle chase → first person → explorer → chase.
    pub fn next(self) -> Self {
        match self {
            Self::Chase => Self::First,
            Self::First => Self::Explorer,
            Self::Explorer => Self::Chase,
        }
    }
}

/// A look-at camera in absolute studs, with +Y up.
#[derive(Clone, Copy, Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Frame {
    pub eye: [f64; 3],
    pub target: [f64; 3],
    /// Hide the local figure at eye level, including during chase fallback.
    pub show_avatar: bool,
}

// Keep the look direction distinct from the renderer's vertical up vector.
fn backward(yaw: f64, pitch: f64) -> [f64; 3] {
    const LIMIT: f64 = 89_f64.to_radians();
    let yaw = if yaw.is_finite() { yaw } else { 0. };
    let pitch = if pitch.is_finite() {
        pitch.clamp(-LIMIT, LIMIT)
    } else {
        0.
    };
    let (x, z) = yaw.sin_cos();
    let (y, horizontal) = pitch.sin_cos();
    [x * horizontal, y, z * horizontal]
}

/// Look from the player's eyes. Angles are radians, zero faces −Z and
/// positive pitch looks down. The player supplies a clear standing volume.
pub fn first_person([x, y, z]: [f64; 3], yaw: f64, pitch: f64) -> Frame {
    let eye = [x, y + EYE_HEIGHT, z];
    let dir = backward(yaw, pitch);
    Frame {
        eye,
        target: std::array::from_fn(|i| eye[i] - dir[i]),
        show_avatar: false,
    }
}

/// Follow a player, pulling in before walls or adjusting pitch under ceilings.
/// A blocked close-up falls back to the same pose as [`first_person`].
pub fn chase(
    scene: &(impl Scene + ?Sized),
    feet: [f64; 3],
    yaw: f64,
    pitch: f64,
    distance: f64,
) -> Frame {
    let distance = if distance.is_finite() {
        distance.min(MAX_DISTANCE)
    } else {
        DEFAULT_DISTANCE
    };
    if distance < MIN_DISTANCE {
        return first_person(feet, yaw, pitch);
    }
    let target = [feet[0], feet[1] + PIVOT_HEIGHT, feet[2]];
    let requested = backward(yaw, pitch).map(|v| v * distance);
    let (fraction, rise) = sweep(scene, target, requested);
    let mut free = distance * fraction;
    let mut offset = requested.map(|v| v * fraction);

    // Keep the requested horizontal separation in a tunnel. Trace again:
    // the flatter path can meet a low wall the original angle cleared.
    if fraction < 1. && rise.abs() < requested[1].abs() {
        let flatter = [requested[0], rise, requested[2]];
        let (safe, _) = sweep(scene, target, flatter);
        let length = flatter.iter().map(|v| v * v).sum::<f64>().sqrt() * safe;
        if length > free {
            free = length;
            offset = flatter.map(|v| v * safe);
        }
    }
    if free < MIN_DISTANCE {
        return first_person(feet, yaw, pitch);
    }
    Frame {
        eye: std::array::from_fn(|i| target[i] + offset[i]),
        target,
        show_avatar: true,
    }
}

// A dry chase camera stays above water. Let it follow swimmers through the surface.
// Return its clear fraction and a shallower vertical offset to try if blocked.
fn sweep(scene: &(impl Scene + ?Sized), pivot: [f64; 3], offset: [f64; 3]) -> (f64, f64) {
    let min = [0, 2].map(|i| pivot[i] + offset[i].min(0.) - CLEARANCE);
    let max = [0, 2].map(|i| pivot[i] + offset[i].max(0.) + CLEARANCE);
    let mut fraction = 1_f64;
    let mut rise = offset[1].abs();
    scene.visit(min, max, &mut |c| {
        if c.water && pivot[1] - PIVOT_HEIGHT < c.max[1] {
            return;
        }
        let (mut enter, mut exit) = (0_f64, 1_f64);
        let mut limit = 0.;
        for axis in [0, 2, 1] {
            let lo = c.min[axis] - pivot[axis] - CLEARANCE;
            let hi = c.max[axis] - pivot[axis] + CLEARANCE;
            // After clipping X/Z, the far end of this overlap must still
            // fit below the ceiling (or above the floor for negative pitch).
            if axis == 1 && exit > 0. {
                limit = lo.max(-hi) / exit;
            }
            let delta = offset[axis];
            if delta.abs() < 1e-12 {
                if lo > 0. || hi < 0. {
                    return;
                }
            } else {
                let (a, b) = (lo / delta, hi / delta);
                enter = enter.max(a.min(b));
                exit = exit.min(a.max(b));
                if enter > exit {
                    return;
                }
            }
        }
        fraction = fraction.min(enter);
        if limit > 0. {
            rise = rise.min(limit * 0.999);
        }
    });
    (fraction, rise.copysign(offset[1]))
}
