//! Shared browser and live-render lighting. Tick zero is sunrise in the east.
use glam::{Mat4, Vec3};

pub const DAY: u32 = 20 * 60 * 8;
pub(super) type RoadLights = [[f32; 4]; 8];

#[repr(C)]
#[derive(Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
pub(super) struct Lighting {
    pub sun: [f32; 4],   // direction to the active sun or moon, geometry shadows
    pub orbit: [f32; 4], // true solar direction, cloud occlusion
    pub cycle: [f32; 4], // daylight, twilight, night, direct light at the horizon
}

fn ramp(a: f32, b: f32, x: f32) -> f32 {
    let v = ((x - a) / (b - a)).clamp(0., 1.);
    v * v * (3. - 2. * v)
}

impl Lighting {
    // Keep lit sources contiguous so the fragment loop can stop at its
    // first zero. A negative input marks a tunnel lamp that's on at noon.
    #[cfg(any(target_arch = "wasm32", test))]
    pub fn road_lights(&self, sources: &RoadLights) -> RoadLights {
        let mut lights = RoadLights::default();
        let mut dst = lights.iter_mut();
        for &[x, y, z, gain] in sources {
            let power = if gain < 0. {
                -gain
            } else {
                gain * (1. - self.cycle[0])
            };
            if power > 0. {
                *dst.next().unwrap() = [x, y, z, power];
            }
        }
        lights
    }

    pub fn new(tick: u32, shadows: bool, clouds: bool) -> Self {
        let tick = tick % DAY;
        // Repeat exactly the same arc for the moon. A half day later a cached
        // geometry shadow can still be used, but the sky and colours differ.
        let angle = std::f32::consts::TAU * (tick % (DAY / 2)) as f32 / DAY as f32;
        let (height, east) = angle.sin_cos();
        let (up, south) = 63_f32.to_radians().sin_cos();
        let source = Vec3::new(east, height * up, height * south);
        let solar = if tick < DAY / 2 { source } else { -source };
        let day = ramp(0.03, 0.48, solar.y);
        let night = 1. - ramp(-0.22, 0.015, solar.y);
        let direct = ramp(0., 0.115, source.y);
        // Fade out before projecting long, grazing rays onto the cloud deck.
        let shade = if clouds {
            (0.92 - 0.44 * night) * ramp(0.05, 0.26, source.y)
        } else {
            0.
        };
        Self {
            sun: source.extend(f32::from(shadows)).into(),
            orbit: solar.extend(shade).into(),
            cycle: [day, 1. - day - night, night, direct],
        }
    }

    pub fn projection(&self, center: Vec3, extent: f32) -> [[f32; 4]; 4] {
        let eye = center + Vec3::from_slice(&self.sun) * 500.;
        (Mat4::orthographic_rh(-extent, extent, -extent, extent, 1., 1000.)
            * Mat4::look_at_rh(eye, center, Vec3::Y))
        .to_cols_array_2d()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn streetlights_follow_dusk_while_tunnels_stay_lit() {
        let mut sources = RoadLights::default();
        sources[0] = [1., 10., 4., 1.];
        sources[1] = [7., 8., 4., -0.75];
        let lamps = |tick| Lighting::new(tick, true, true).road_lights(&sources);
        assert_eq!(lamps(DAY / 4)[0], [7., 8., 4., 0.75]);
        assert_eq!(lamps(DAY / 4)[1], [0.; 4]);
        let dusk = lamps(DAY / 2 - 300);
        assert!(dusk[0][3] > 0. && dusk[0][3] < 1.);
        assert_eq!(dusk[1], [7., 8., 4., 0.75]);
        assert_eq!(lamps(3 * DAY / 4)[0], sources[0]);
    }

    #[test]
    fn east_to_west_orbit_and_moon() {
        let sky = |t| Lighting::new(t, true, true);
        let dawn = sky(0);
        let noon = sky(DAY / 4);
        let dusk = sky(DAY / 2);
        let midnight = sky(3 * DAY / 4);
        assert_eq!(dawn.orbit[0], 1.);
        assert_eq!(dusk.orbit[0], -1.);
        assert_eq!(dawn.orbit, sky(DAY).orbit);
        assert_eq!(dawn.cycle[3], 0.);
        assert_eq!(dusk.cycle[3], 0.);
        assert!((noon.orbit[1].asin().to_degrees() - 63.).abs() < 0.001);
        assert_eq!(noon.sun, midnight.sun);
        assert_eq!(noon.cycle, [1., 0., 0., 1.]);
        assert_eq!(midnight.cycle, [0., 0., 1., 1.]);
        assert_eq!(noon.orbit[3], 0.92);
        assert!((midnight.orbit[3] - 0.48).abs() < 1e-6);
    }

    #[test]
    fn shadows_are_independent_and_projections_keep_the_light_centered() {
        let center = Vec3::new(32., 0., 32.);
        for t in 0..DAY {
            let cloud = Lighting::new(t, false, true);
            let solid = Lighting::new(t, true, false);
            let both = Lighting::new(t, true, true);
            assert_eq!(solid.sun, both.sun);
            assert_eq!(cloud.orbit, both.orbit);
            assert_eq!(solid.orbit[3], 0.);
            assert_eq!(cloud.sun[3], 0.);
            let light = Mat4::from_cols_array_2d(&both.projection(center, 110.));
            let ray = Vec3::from_slice(&both.sun);
            let a = light.project_point3(center);
            let b = light.project_point3(center + 50. * ray);
            assert!(a.truncate().length() < 1e-5 && b.truncate().length() < 1e-5);
            assert!(a.z > b.z && b.z > 0.);
        }
    }
}
