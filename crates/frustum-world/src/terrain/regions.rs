//! Version 2. Climate varies on the scale of a journey, with local relief
//! and shore detail independent of the spacing of the climate centres.
use super::{hash, noise, Generator, Site, BIOMES};
use frustum_content::Pack;

// Site::axes rotates the plot grid and scales distances by sqrt(5).
// Thus 300 units are about 1,073 studs and a half band is about 79 studs.
const SPACING: i64 = 300;
const HALF_BAND: i64 = 22;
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

    fn biome(self, pack: &Pack) -> &'static str {
        pack.closest_biome(&BIOMES[..4], self.temperature, self.moisture)
            .expect("World::new requires every land biome")
    }
}

pub(super) struct Region {
    first: Centre,
    second: Centre,
    uplift: i64,
}

impl Site {
    pub(super) fn regional_coast(&self, scale: i64) -> i64 {
        let (a, b) = self.axes();
        let coast = 238
            + noise(self.seed, a, b, 660 * scale, 4)
            + noise(self.seed, self.x, self.z, 82 * scale, 5) / 5
            + noise(self.seed, a, b, 55 * scale, 6) / 17
            + noise(self.seed, self.x, self.z, 9 * scale, 30) / 48;
        // Steepen the signed field after increasing the wavelength so
        // narrow beaches still give way to a full-depth ocean.
        4 * coast
    }

    pub(super) fn regional_lake(&self, scale: i64) -> i64 {
        let (a, b) = self.axes();
        let lake = 760
            - noise(self.seed, a, b, 190 * scale, 7)
            - noise(self.seed, self.x, self.z, 31 * scale, 8) / 5
            - noise(self.seed, a, b, 29 * scale, 31) / 16;
        3 * lake
    }

    pub(super) fn region(&self) -> Region {
        let (a, b) = self.axes();
        // Two wavelengths displace the sampling point before finding the
        // closest climates. Both sides see the same warped boundary.
        let warp = |c| noise(self.seed, a, b, 205, c) / 18 + noise(self.seed, a, b, 54, c + 1) / 70;
        let (x, z) = (a + warp(34), b + warp(36));
        let [cx, cz] = [x, z].map(|v| (v + SPACING / 2).div_euclid(SPACING));
        let (mut first, mut second) = (Centre::FAR, Centre::FAR);
        let mut uplift = 0;
        // Quarter-cell jitter keeps every possible winner and every
        // centre influencing the transition within this 3x3 neighbourhood.
        for i in cx - 1..=cx + 1 {
            for j in cz - 1..=cz + 1 {
                let key = hash(self.seed, i, j, 38);
                let u = i * SPACING + (key % (2 * JITTER + 1) as u64) as i64 - JITTER;
                let v = j * SPACING + ((key >> 16) % (2 * JITTER + 1) as u64) as i64 - JITTER;
                let distance2 = (u - x).pow(2) + (v - z).pow(2);
                let centre = Centre {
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
                if distance2 < first.distance2 {
                    second = first;
                    first = centre;
                } else if distance2 < second.distance2 {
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
    pub(super) fn biome(&self, pack: &Pack) -> &'static str {
        self.first.biome(pack)
    }

    pub(super) fn elevation(&self, site: &Site, [coast, lake, bank]: [i64; 3]) -> i64 {
        let (a, b) = site.axes();
        let hills = 20
            + noise(site.seed, site.x, site.z, 52, 9) / 100
            + noise(site.seed, a, b, 34, 10) / 180;
        // Long, connected crests with smaller peaks and saddles. Keep the
        // same two-dimensional climate in a valley between snowy ridges.
        let ridge = 1024 - noise(site.seed, a, 2 * b, 125, 39).abs();
        let summit = noise(site.seed, site.x, site.z, 13, 40) / 46;
        let height = hills + self.uplift * (48 + ridge / 16 + summit) / 100;
        let shore = 1 + (coast / 6).min(lake / 7).min(bank / 5);
        height.min(shore).clamp(1, 144)
    }
}

/// Adjacent biome and percentage to borrow from it for paint and vegetation.
/// A point on the perpendicular bisector gets exactly half from each side.
pub(crate) fn transition(
    generator: Generator,
    plot: [i32; 2],
    pack: &Pack,
    primary: &str,
) -> Option<(&'static str, u8)> {
    if !generator.regional {
        return None;
    }
    let Region { first, second, .. } = Site::new(generator, plot).region();
    let delta = second.distance2 - first.distance2;
    let d2 = (second.x - first.x).pow(2) + (second.z - first.z).pow(2);
    if delta * delta >= 4 * HALF_BAND * HALF_BAND * d2 {
        return None;
    }
    let neighbour = second.biome(pack);
    let weight = 50 - 25 * delta / (HALF_BAND * d2.isqrt());
    (neighbour != primary && weight > 0).then_some((neighbour, weight as u8))
}
