//! Cached world-space emission paths. Select nearby paths once per draw,
//! then animate camera-facing quads in a single depth-tested GPU pass.
use crate::scene::{planes, Bounds};
use glam::{Mat4, Vec3};

const BUDGET: usize = 480;
const REACH: f32 = 112.;
// origin/seed, color/opacity, velocity/lifetime, radius/growth/spread/wind,
// shape/emission/time/count. The GPU gets age in place of time.
type Record = [f32; 20];

struct Source {
    data: Record,
    bounds: Bounds,
}

#[derive(Default)]
pub(super) struct Particles {
    sources: Vec<Source>,
    candidates: Vec<(usize, f32, f32)>,
    pub visible: Vec<Record>,
    pub seconds: f64,
    pub focus: Vec3,
}

impl Particles {
    pub fn replace(&mut self, data: &[f32]) {
        self.sources.clear();
        self.visible.clear();
        for &row in data.as_chunks::<20>().0 {
            if !row.iter().all(|v| v.is_finite())
                || row[11] <= 0.
                || row[7] <= 0.
                || !(1.0..=16.).contains(&row[19])
            {
                continue;
            }
            let start = Vec3::from_slice(&row);
            let end = start + Vec3::from_slice(&row[8..]) * row[11];
            // Enclose the full path, including the corners of a rotated
            // billboard, its initial displacement and the entire wind arc.
            let sway = row[14] + row[15];
            let extent = Vec3::new(sway, 0., sway) + Vec3::splat(1.42 * row[12] * row[13].max(1.));
            self.sources.push(Source {
                data: row,
                bounds: Bounds {
                    min: start.min(end) - extent,
                    max: start.max(end) + extent,
                },
            });
        }
    }

    pub fn prepare(&mut self, clip: Mat4, day: f32, diagnostics: bool) {
        self.visible.clear();
        if diagnostics || self.sources.is_empty() {
            return;
        }
        let planes = planes(clip);
        self.candidates.clear();
        for (i, s) in self.sources.iter().enumerate() {
            let time = match s.data[18] {
                1. => day,
                -1. => 1. - day,
                _ => 1.,
            };
            if time <= 0. {
                continue;
            }
            let nearest = self.focus.clamp(s.bounds.min, s.bounds.max);
            let d2 = self.focus.distance_squared(nearest);
            if d2 < REACH * REACH && s.bounds.visible(&planes) {
                self.candidates.push((i, d2, time));
            }
        }
        // No more than BUDGET sources can contribute, even with count=1.
        let order = |a: &(usize, f32, f32), b: &(usize, f32, f32)| {
            a.1.total_cmp(&b.1)
                .then_with(|| self.sources[a.0].data[3].total_cmp(&self.sources[b.0].data[3]))
        };
        if self.candidates.len() > BUDGET {
            self.candidates.select_nth_unstable_by(BUDGET, order);
            self.candidates.truncate(BUDGET);
        }
        self.candidates.sort_unstable_by(order);
        for &(i, d2, time) in &self.candidates {
            let mut row = self.sources[i].data;
            row[7] *= time * ((REACH - d2.sqrt()) / 28.).min(1.);
            let count = row[19] as usize;
            let seed = row[3];
            // Reduce in f64 so arbitrary lifetimes wrap cleanly even across
            // the water shader's 128-second boundary and long sessions.
            let phase = (self.seconds / f64::from(row[11])).rem_euclid(1.) as f32;
            for k in 0..count.min(BUDGET - self.visible.len()) {
                row[3] = (seed + k as f32 * 0.618_034).fract();
                row[18] = (phase + seed + k as f32 / count as f32).fract();
                self.visible.push(row);
            }
            if self.visible.len() == BUDGET {
                break;
            }
        }
        self.visible.reverse();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn source(x: f32) -> Record {
        [
            x, 0., 0.5, 0.2, 1., 1., 1., 1., 0., 0., 0., 3., 0.1, 1., 0., 0., 0., 0., 0., 6.,
        ]
    }

    #[test]
    fn motion_bounds_time_and_overlays_gate_submission() {
        let mut p = Particles::default();
        let mut s = source(4.);
        s[8] = -2.;
        s[18] = -1.;
        p.replace(&[source(-4.), s].concat());
        p.prepare(Mat4::IDENTITY, 1., false);
        assert!(p.visible.is_empty());
        p.seconds = 127.99;
        p.prepare(Mat4::IDENTITY, 0., false);
        assert_eq!(p.visible.len(), 6);
        let before = p.visible[0][18];
        p.seconds = 128.01;
        p.prepare(Mat4::IDENTITY, 0., false);
        assert!((p.visible[0][18] - before - 0.02 / 3.).abs() < 1e-5);
        p.prepare(Mat4::IDENTITY, 0., true);
        assert!(p.visible.is_empty());
        p.focus = Vec3::splat(200.);
        p.prepare(Mat4::IDENTITY, 0., false);
        assert!(p.visible.is_empty());
    }

    #[test]
    fn spend_the_fixed_budget_nearby_and_clear_old_sources() {
        let mut p = Particles::default();
        let mut data = source(0.9).repeat(BUDGET + 1);
        data.extend(source(0.1));
        p.replace(&data);
        p.prepare(Mat4::IDENTITY, 0., false);
        assert_eq!(p.visible.len(), BUDGET);
        assert_eq!(p.visible.last().unwrap()[0], 0.1);
        p.replace(&[]);
        assert!(p.visible.is_empty());
    }
}
