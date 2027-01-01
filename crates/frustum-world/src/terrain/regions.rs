//! Version 2. Climate varies on the scale of a journey, with local relief
//! and shore detail independent of the spacing of the climate centres.
use super::{hash, noise, Generator, Site};
use frustum_content::{BiomeSettings, Pack};

// Site::axes rotates the plot grid and scales distances by sqrt(5).
// Thus 300 units are about 1,073 studs and a half band is about 79 studs.
const SPACING: i64 = 300;
const JITTER: i64 = SPACING / 4;

#[derive(Clone, Copy)]
struct Centre {
    x: i64,
    z: i64,
    distance2: i64,
    temperature: i16,
    moisture: u8,
}

impl Centre {
    const FAR: Self = Self {
        x: 0,
        z: 0,
        distance2: i64::MAX,
        temperature: 0,
        moisture: 0,
    };

    fn biome(self, pack: &Pack) -> (&str, &BiomeSettings) {
        pack.land_biome(self.temperature, self.moisture)
            .expect("validated land biomes")
    }
}

pub(super) struct Region {
    first: Centre,
    second: Centre,
    uplift: i64,
}

impl Site {
    pub(super) fn regional_coast(&self, scale: i64) -> i64 {
        let (x, z, scale) = self.grid(self.scales.water_scale, scale);
        let (a, b) = (2 * x + z, 2 * z - x);
        let coast = 238
            + noise(self.seed, a, b, 660 * scale, 4)
            + noise(self.seed, x, z, 82 * scale, 5) / 5
            + noise(self.seed, a, b, 55 * scale, 6) / 17
            + noise(self.seed, x, z, 9 * scale, 30) / 48;
        // Steepen the signed field after increasing the wavelength so
        // narrow beaches still give way to a full-depth ocean.
        4 * coast
    }

    pub(super) fn regional_lake(&self, scale: i64) -> i64 {
        let (x, z, scale) = self.grid(self.scales.water_scale, scale);
        let (a, b) = (2 * x + z, 2 * z - x);
        let lake = 760
            - noise(self.seed, a, b, 190 * scale, 7)
            - noise(self.seed, x, z, 31 * scale, 8) / 5
            - noise(self.seed, a, b, 29 * scale, 31) / 16;
        3 * lake
    }

    pub(super) fn region(&self, pack: &Pack) -> Region {
        let (x, z, unit) = self.grid(self.scales.biome_scale, 1);
        let (a, b) = (2 * x + z, 2 * z - x);
        // Two wavelengths displace the sampling point before finding the
        // closest climates. Both sides see the same warped boundary.
        let warp = |c| {
            noise(self.seed, a, b, 205 * unit, c) / 18
                + noise(self.seed, a, b, 54 * unit, c + 1) / 70
        };
        let nearest = |n: i64| (n + unit / 2).div_euclid(unit);
        let (x, z) = (nearest(a) + warp(34), nearest(b) + warp(36));
        let [cx, cz] = [x, z].map(|v| (v + SPACING / 2).div_euclid(SPACING));
        let (mut first, mut second) = (Centre::FAR, Centre::FAR);
        let mut uplift = 0;
        // The default climate fits in 3x3 centres. Include one more ring
        // for enlarged cells and wide transitions, even at grid boundaries.
        let radius = if pack.variable_regions() { 2 } else { 1 };
        for i in cx - radius..=cx + radius {
            for j in cz - radius..=cz + radius {
                let key = hash(self.seed, i, j, 38);
                let u = i * SPACING + (key % (2 * JITTER + 1) as u64) as i64 - JITTER;
                let v = j * SPACING + ((key >> 16) % (2 * JITTER + 1) as u64) as i64 - JITTER;
                let distance2 = (u - x).pow(2) + (v - z).pow(2);
                let mut centre = Centre {
                    x: u,
                    z: v,
                    distance2,
                    temperature: ((key >> 32) % 40) as i16 - 7,
                    moisture: (10 + (key >> 48) % 54) as u8,
                };
                // Cold centres lift the whole range, including its foothills
                // beyond the snowline. Pack edits cannot move the mountains.
                let mass = (13 - i64::from(centre.temperature)) * 7
                    - distance2 * 125 / (SPACING * SPACING);
                uplift = uplift.max(mass);
                // Power diagram. Vary cell area without moving peaks or
                // rescaling world coordinates on opposite sides of a seam.
                if pack.variable_regions() {
                    let size = i64::from(centre.biome(pack).1.region_size);
                    centre.distance2 += (100 - size) * SPACING * SPACING / 200;
                }
                if centre.distance2 < first.distance2 {
                    second = first;
                    first = centre;
                } else if centre.distance2 < second.distance2 {
                    second = centre;
                }
            }
        }
        Region {
            first,
            second,
            uplift: uplift.min(100),
        }
    }
}

impl Region {
    pub(super) fn biome<'a>(&self, pack: &'a Pack) -> (&'a str, &'a BiomeSettings) {
        self.first.biome(pack)
    }

    // Taper only the extra lift on the high side of a climate boundary.
    // Use the distances we already have, without sampling adjacent plots.
    pub(super) fn peak_boost(&self, pack: &Pack, settings: &BiomeSettings) -> u16 {
        let boost = settings.peak_boost;
        let band = 2 * SPACING * i64::from(settings.transition_width);
        let delta = self.second.distance2 - self.first.distance2;
        if boost == 0 || delta >= band {
            return boost;
        }
        let shared = boost.min(self.second.biome(pack).1.peak_boost);
        shared + (i64::from(boost - shared) * delta / band) as u16
    }

    pub(super) fn elevation(&self, site: &Site) -> i64 {
        let (x, z, unit) = site.grid(site.scales.biome_scale, 1);
        let (a, b) = (2 * x + z, 2 * z - x);
        let hills = 20
            + noise(site.seed, x, z, 52 * unit, 9) / 100
            + noise(site.seed, a, b, 34 * unit, 10) / 180;
        // Long, connected crests with smaller peaks and saddles. Keep the
        // same two-dimensional climate in a valley between snowy ridges.
        let ridge = 1024 - noise(site.seed, a, 2 * b, 125 * unit, 39).abs();
        let summit = noise(site.seed, x, z, 13 * unit, 40) / 46;
        hills + self.uplift * (48 + ridge / 16 + summit) / 100
    }
}

/// Adjacent biome and percentage to borrow from it for paint and vegetation.
/// A point on the perpendicular bisector gets exactly half from each side.
pub(crate) fn transition<'a>(
    generator: Generator,
    plot: [i32; 2],
    pack: &'a Pack,
    primary: &str,
) -> Option<(&'a str, u8)> {
    if !generator.regional {
        return None;
    }
    let Region { first, second, .. } = Site::new(generator, plot).region(pack);
    let (neighbour, other) = second.biome(pack);
    let width = pack.biome(primary)?.transition_width;
    if width == 0 || other.transition_width == 0 || neighbour == primary {
        return None;
    }
    let half_band = (i64::from(width) + i64::from(other.transition_width)) / 2;
    let delta = second.distance2 - first.distance2;
    let d2 = (second.x - first.x).pow(2) + (second.z - first.z).pow(2);
    if delta * delta >= 4 * half_band * half_band * d2 {
        return None;
    }
    let weight = 50 - 25 * delta / (half_band * d2.isqrt());
    (weight > 0).then_some((neighbour, weight as u8))
}
