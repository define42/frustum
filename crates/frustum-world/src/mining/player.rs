//! Browser requests name a solid stud and Quad layer. Only the authoritative
//! simulation supplies the player's position and the terrain being queried.
use super::{address, cut};
use crate::{camera::EYE_HEIGHT, elevation, Player, World, PLOT_STUDS};
use frustum_physics::{Collider, Scene};

pub const MINING_REACH: f64 = 12.0;

// Clip a segment to a closed solid. In particular, a ray that only touches
// the edge of a wall must not grant access through a sealed corner.
fn entry(eye: [f64; 3], delta: [f64; 3], solid: Collider) -> Option<f64> {
    let (mut near, mut far) = (0_f64, 1_f64);
    for i in 0..3 {
        let lo = solid.min[i] - eye[i];
        let hi = solid.max[i] - eye[i];
        if delta[i] == 0. {
            if lo > 0. || hi < 0. {
                return None;
            }
        } else {
            let a = lo / delta[i];
            let b = hi / delta[i];
            near = near.max(a.min(b));
            far = far.min(a.max(b));
            if near > far {
                return None;
            }
        }
    }
    Some(near)
}

/// A visible mining cell and a solid point inside it. Bounds are absolute
/// world studs, including Y, suitable for projecting over the walking view.
#[derive(Debug, serde::Serialize)]
pub struct MiningTarget {
    pub x: i64,
    pub y: u32,
    pub z: i64,
    pub min: [f64; 3],
    pub max: [f64; 3],
    pub protected: bool,
}

impl World {
    /// Pick the first solid under the crosshair, then independently check
    /// that the player can reach it from their eyes (also in chase view).
    pub fn mining_target(
        &self,
        position: [f64; 3],
        eye: [f64; 3],
        direction: [f64; 3],
        spawn: [f64; 3],
    ) -> Option<MiningTarget> {
        let length = |v: [f64; 3]| v.iter().map(|n| n * n).sum::<f64>().sqrt();
        let distance = length(std::array::from_fn(|i| position[i] - eye[i]));
        let norm = length(direction);
        if !distance.is_finite()
            || distance > 72.
            || !norm.is_finite()
            || norm < 1e-8
            || eye.iter().any(|v| v.abs() > 2e10)
        {
            return None;
        }
        let delta = direction.map(|v| v / norm * (distance + EYE_HEIGHT + MINING_REACH + 1.));
        let min = [0, 2].map(|i| eye[i] + delta[i].min(0.));
        let max = [0, 2].map(|i| eye[i] + delta[i].max(0.));
        let mut nearest = 1.;
        self.visit(min, max, &mut |c| {
            if !c.water {
                if let Some(t) = entry(eye, delta, c) {
                    nearest = f64::min(nearest, t);
                }
            }
        });
        if nearest >= 1. {
            return None;
        }
        // Step just inside the surface, even on a negative plot boundary.
        let [a, b, c]: [f64; 3] = std::array::from_fn(|i| eye[i] + delta[i] * (nearest + 1e-6));
        let (x, z) = (a.floor() as i64, c.floor() as i64);
        let y = (b * 3. + f64::from(crate::SEA_LEVEL)).floor();
        if !(0. ..f64::from(crate::SKY_LIMIT)).contains(&y) {
            return None;
        }
        let y = y as u32;
        let (plot, section, layer) = address(x, y, z).ok()?;
        let solid = self
            .visible_mining_cell(position, x, y as u16, z, plot, cut(section, layer))
            .ok()?;
        let base = self.base_column(plot).ok()?;
        if base.shore.is_some() {
            return None;
        }
        let range = cut(section, layer);
        let supports_spawn = [0, 2]
            .into_iter()
            .all(|i| (solid.min[i]..solid.max[i]).contains(&spawn[i]))
            && (spawn[1] - solid.max[1]).abs() < 1e-5;
        Some(MiningTarget {
            x,
            y,
            z,
            min: solid.min,
            max: solid.max,
            protected: supports_spawn || super::mineable(&base, range).is_err(),
        })
    }

    fn visible_mining_cell(
        &self,
        position: [f64; 3],
        x: i64,
        y: u16,
        z: i64,
        plot: [i32; 2],
        range: crate::Span,
    ) -> Result<Collider, String> {
        let mut eye = position;
        eye[1] += EYE_HEIGHT;
        let target = [
            x as f64 + 0.5,
            (f64::from(elevation(y)) + 0.5) / 3.,
            z as f64 + 0.5,
        ];
        let delta: [f64; 3] = std::array::from_fn(|i| target[i] - eye[i]);
        if delta.iter().map(|d| d * d).sum::<f64>() > MINING_REACH * MINING_REACH {
            return Err("Mining target is out of reach".into());
        }

        // Clip the requested cell to actual solid terrain. A partial surface
        // or an existing cavity must not offer a nearer, imaginary hit.
        let profile = self.terrain_at([x, z])?;
        let span = profile
            .solids()
            .find(|s| s.contains(y))
            .and_then(|s| s.intersect(range))
            .ok_or("Mining target is empty")?;
        let side = f64::from(PLOT_STUDS);
        let [u, v] = plot.map(|p| f64::from(p) * side);
        let solid = Collider::solid(
            [u, f64::from(elevation(span.bottom)) / 3., v],
            [u + side, f64::from(elevation(span.top)) / 3., v + side],
        );
        let hit = entry(eye, delta, solid).ok_or("Missing terrain hit")?;
        let min = [0, 2].map(|i| eye[i].min(target[i]));
        let max = [0, 2].map(|i| eye[i].max(target[i]));
        let mut blocked = false;
        self.visit(min, max, &mut |c| {
            if !blocked && !c.water && entry(eye, delta, c).is_some_and(|t| t < hit) {
                blocked = true;
            }
        });
        if blocked {
            return Err("Mining target is obstructed".into());
        }

        Ok(solid)
    }

    /// Mine one visible cell and commit its effects while the world is exclusively
    /// borrowed. On failure roll back the single bit, including any new section.
    pub fn mine_for_player(
        &mut self,
        player: &Player,
        x: i64,
        y: u32,
        z: i64,
        commit: impl FnOnce(&World) -> Result<(), String>,
    ) -> Result<u16, String> {
        let (plot, section, layer) = address(x, y, z)?;
        self.visible_mining_cell(
            player.state().position,
            x,
            y as u16,
            z,
            plot,
            cut(section, layer),
        )?;
        let removed = self.commit_mining(plot, section, layer, commit)?;
        if removed == 0 {
            return Err("Mining target is empty".into());
        }
        Ok(removed)
    }
}
