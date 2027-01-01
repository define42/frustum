//! Runtime water, separate from the authored and generated source volumes.
//! On disk the terrain and excavations are the source of truth. Only the
//! server runs the simulation. Clients receive the resulting vertical spans.
use crate::{elevation, Span, TerrainColumn, World, PLOT_STUDS, STUDS};
use std::collections::BTreeMap;

#[cfg(not(target_arch = "wasm32"))]
mod simulation;
#[cfg(not(target_arch = "wasm32"))]
pub use simulation::WaterSimulation;

type Point = [i64; 2];
// Minimum X/Z in world studs, half-open Y interval in absolute Quads.
type Volume = (i64, u16, i64, u16);
type Plot = [i32; 2];
pub(super) type Flow = BTreeMap<Plot, Vec<Volume>>;

fn plot(p: Point) -> Option<Plot> {
    let [x, z] = p.map(|a| i32::try_from(a.div_euclid(i64::from(PLOT_STUDS))));
    Some([x.ok()?, z.ok()?])
}

impl World {
    /// Stream in stable order without scanning the whole world for each player.
    pub fn flow_in_region(&self, center: Plot, radius: i32) -> impl Iterator<Item = Volume> + '_ {
        let half = i64::from(radius.max(0));
        let n = i64::from(STUDS / PLOT_STUDS);
        let [x, z] = center.map(i64::from);
        let lo = (x - half) * n;
        let hi = (x + half + 1) * n - 1;
        let clamp = |a: i64| a.clamp(i64::from(i32::MIN), i64::from(i32::MAX)) as i32;
        self.flow
            .range([clamp(lo), i32::MIN]..=[clamp(hi), i32::MAX])
            .filter(move |([u, v], _)| {
                (lo..=hi).contains(&i64::from(*u))
                    && (i64::from(*v).div_euclid(n) - z).abs() <= half
            })
            .flat_map(|(_, spans)| spans.iter().copied())
    }

    pub fn clear_flow(&mut self) {
        self.flow.clear();
    }

    /// Does transient water reach the player's feet or standing body?
    pub fn flow_touches(&self, [x, y, z]: [f64; 3]) -> bool {
        const EPS: f64 = 1e-5;
        if self.flow.is_empty() {
            return false;
        }
        // Player::spawn checks both colliders at a shared edge.
        let key = |n: f64| (n / f64::from(PLOT_STUDS)).floor() as i32;
        (key(x - EPS)..=key(x + EPS)).any(|u| {
            (key(z - EPS)..=key(z + EPS)).any(|v| {
                self.flow.get(&[u, v]).is_some_and(|spans| {
                    spans.iter().any(|&(a, lo, b, hi)| {
                        (-EPS..=2. + EPS).contains(&(x - a as f64))
                            && (-EPS..=2. + EPS).contains(&(z - b as f64))
                            && y + frustum_physics::HEIGHT + EPS >= f64::from(elevation(lo)) / 3.
                            && y <= f64::from(elevation(hi)) / 3. + EPS
                    })
                })
            })
        })
    }

    #[cfg(target_arch = "wasm32")]
    pub(super) fn replace_flow(&mut self, spans: Vec<Volume>) -> Result<(), String> {
        let mut next = Flow::new();
        for row @ (x, lo, z, hi) in spans {
            let key = plot([x, z]).ok_or("Water outside world")?;
            if x % 2 != 0 || z % 2 != 0 || hi <= lo {
                return Err("Invalid flowing water volume".into());
            }
            next.entry(key).or_default().push(row);
        }
        for spans in next.values_mut() {
            spans.sort_unstable_by_key(|&(x, y, z, _)| (x, z, y));
            if spans
                .windows(2)
                .any(|p| p[0].0 == p[1].0 && p[0].2 == p[1].2 && p[0].3 >= p[1].1)
            {
                return Err("Expected disjoint water spans".into());
            }
        }
        self.flow = next;
        Ok(())
    }
}

impl TerrainColumn {
    /// Weld falling water to its source at a mined floor. Movement needs a
    /// single waterline, even if the player is below the original riverbed.
    pub(super) fn add_flow(&mut self, spans: &[Volume], [x, z]: Point) {
        let len = self.water.len();
        self.water.extend(
            spans.iter().filter_map(|&(u, bottom, v, top)| {
                ([u, v] == [x, z]).then_some(Span { bottom, top })
            }),
        );
        if len != 0 && len != self.water.len() {
            self.water.sort_unstable_by_key(|s| s.bottom);
            self.water.dedup_by(|next, prev| {
                if next.bottom > prev.top {
                    return false;
                }
                prev.top = prev.top.max(next.top);
                true
            });
        }
    }
}
