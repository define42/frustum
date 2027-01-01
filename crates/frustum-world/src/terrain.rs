//! Random-access terrain in world plots. No chunk-local state or neighbours
//! are needed, even for the parts of rivers and ridges that cross a boundary.

use frustum_content::{BiomeSettings, Habitat, Hydrology, Pack, WaterSettings};

mod caves;
mod contours;
mod formations;
mod lakes;
mod regions;
pub(super) use caves::CaveSites;
pub(super) use regions::transition;

// Natural relief is measured on the same scale for every biome. Peak boosts
// and formations can raise the final surface above this range.
const BASE_CEILING: i64 = 144;
const PEAK_START: i64 = 80;

#[derive(Clone, Copy, Debug)]
pub(super) struct Generator {
    pub(super) seed: u32,
    pub(super) scales: crate::WorldScales,
    offset: [i64; 2],
    pub(super) water: Hydrology,
    rotated: bool,
    pub(super) regional: bool,
    boost_peaks: bool,
}

impl Generator {
    #[cfg(test)]
    pub fn new(seed: u32, version: u32, water: Hydrology) -> Self {
        Self::scaled(seed, version, water, Default::default())
    }

    pub fn scaled(seed: u32, version: u32, water: Hydrology, scales: crate::WorldScales) -> Self {
        let phase = hash(seed, 0, 0, 0);
        let mut generator = Self {
            seed,
            scales: Default::default(),
            water,
            offset: [(phase & 255) as i64, ((phase >> 8) & 255) as i64],
            rotated: phase & (1 << 16) != 0,
            regional: version == 2,
            boost_peaks: true,
        };
        // Choose the translation once, before any plots or edits are read.
        // Look for natural dry land at the map centre and server spawn.
        // The ordinary dry-spawn search still handles obstructions.
        if generator.regional {
            for i in 0..64 {
                let key = hash(seed, i, 0, 44);
                generator.offset = [key as i16 as i64, (key >> 16) as i16 as i64];
                if [[0, 0], [0, 4]].into_iter().all(|p| {
                    let [coast, lake, bank] = Site::new(generator, p).margins();
                    coast > 70 && lake > 110 && bank > 80
                }) {
                    break;
                }
            }
        }
        // Scale around world zero after choosing the common seed offset.
        // Tuning water must not move every climate or formation grid.
        generator.scales = scales;
        generator
    }

    /// Survey the original slope independently of a biome's summit height.
    pub(super) fn base_relief(self) -> Self {
        Self {
            boost_peaks: false,
            ..self
        }
    }
}

pub(crate) use contours::shoreline;

/// Surface of one 8×8-stud plot.
#[derive(Clone, Copy, Debug, Eq, PartialEq, serde::Serialize)]
pub struct Surface<B = String> {
    /// ID borrowed from the current pack in hot paths and owned in exported plots.
    pub biome: B,
    /// Top of the ground before studs, in signed sea-relative Quad layers.
    pub elevation: i32,
    /// Surface water kind. An independent lake has its own waterline.
    #[serde(rename = "lakeLevel", skip_serializing_if = "Option::is_none")]
    pub lake_level: Option<i32>,
    #[serde(skip)]
    pub(crate) cave_water: Option<crate::Span>,
    /// Regional water uses sea level when lakeLevel is absent.
    pub water: Option<&'static str>,
    /// Named, full-plot surface one Quad above the supporting terrain.
    #[serde(rename = "surfaceId", skip_serializing_if = "Option::is_none")]
    pub surface_id: Option<B>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub formation: Option<frustum_content::FormationKind>,
    /// Stable biome-local name of the formation at this plot.
    #[serde(rename = "formationId", skip_serializing_if = "Option::is_none")]
    pub formation_id: Option<B>,
    /// World plot coordinates of the generated cave's surface landing.
    #[serde(rename = "caveEntrance", skip_serializing_if = "Option::is_none")]
    pub cave_entrance: Option<[i32; 2]>,
    /// A generated passage uses absolute boundaries like an edited column.
    #[serde(skip)]
    pub(crate) cavity: Option<crate::Span>,
}

impl<B> Surface<B> {
    pub(super) fn needs_profile(&self) -> bool {
        self.sparse() || (self.water.is_none() && !crate::compact_height(self.elevation))
    }

    pub(super) fn sparse(&self) -> bool {
        use frustum_content::FormationKind::{Cave, DryBasin, Lake};
        matches!(self.formation, Some(Cave | DryBasin | Lake))
    }
}

impl Surface<&str> {
    pub fn into_owned(self) -> Surface {
        Surface {
            biome: self.biome.to_owned(),
            elevation: self.elevation,
            water: self.water,
            surface_id: self.surface_id.map(str::to_owned),
            formation: self.formation,
            formation_id: self.formation_id.map(str::to_owned),
            cave_entrance: self.cave_entrance,
            cavity: self.cavity,
            cave_water: self.cave_water,
            lake_level: self.lake_level,
        }
    }
}

// Coordinate counter with the SplitMix64 finalizer. Only the hash wraps.
pub(super) fn hash(seed: u32, x: i64, z: i64, channel: u64) -> u64 {
    let mut n = u64::from(seed)
        .wrapping_add((x as u64).wrapping_mul(0x9e3779b97f4a7c15))
        .wrapping_add((z as u64).wrapping_mul(0xd1b54a32d192ed03))
        .wrapping_add(channel.wrapping_mul(0x94d049bb133111eb));
    n = (n ^ (n >> 30)).wrapping_mul(0xbf58476d1ce4e5b9);
    n = (n ^ (n >> 27)).wrapping_mul(0x94d049bb133111eb);
    n ^ (n >> 31)
}

// Signed value noise, smoothed with 3t²−2t³ in fixed point.
pub(super) fn noise(seed: u32, x: i64, z: i64, step: i64, channel: u64) -> i64 {
    const Q: i64 = 1024;
    let smooth = |v: i64| {
        let t = v.rem_euclid(step) * Q / step;
        t * t * (3 * Q - 2 * t) / (Q * Q)
    };
    let [u, v] = [x, z].map(|p| p.div_euclid(step));
    let [dx, dz] = [x, z].map(smooth);
    let at = |i, j| (hash(seed, i, j, channel) >> 53) as i64 - Q;
    let row = |j| (Q - dx) * at(u, j) + dx * at(u + 1, j);
    ((Q - dz) * row(v) + dz * row(v + 1)) / (Q * Q)
}

// An irregular summit in each 16-plot cell. Octagonal contours give the
// mountains hard ridgelines. Even the tallest peak reaches zero within
// 12 plots, so the surrounding eight cells include every possible influence.
fn mountains(seed: u32, x: i64, z: i64) -> i64 {
    let [u, v] = [x, z].map(|p| p.div_euclid(16));
    let mut height = 0;
    for i in u - 1..=u + 1 {
        for j in v - 1..=v + 1 {
            let h = hash(seed, i, j, 1);
            let dx = (x - 16 * i - (h & 15) as i64).abs();
            let dz = (z - 16 * j - ((h >> 4) & 15) as i64).abs();
            let summit = ((h >> 8) % 121) as i64;
            height = height.max(summit - 10 * dx.max(dz) - 4 * dx.min(dz));
        }
    }
    height
}

// Keep the signed distances that define a water body's outline and the
// ones used to shape its bed in exactly the same coordinate system.
struct Site {
    offset: [i64; 2],
    scales: crate::WorldScales,
    seed: u32,
    water: Hydrology,
    x: i64,
    z: i64,
    rotated: bool,
    regional: bool,
}

impl Site {
    fn new(generator: Generator, plot: [i32; 2]) -> Self {
        Self {
            seed: generator.seed,
            offset: generator.offset,
            scales: generator.scales,
            water: generator.water,
            regional: generator.regional,
            x: i64::from(plot[0]) + generator.offset[0],
            z: i64::from(plot[1]) + generator.offset[1],
            rotated: generator.rotated,
        }
    }

    // Numerators and common denominator in noise-grid coordinates.
    // Carry fractional plots through to the noise functions so a detailed
    // shore cell and its parent plot always sample the same field.
    fn grid(&self, scale: crate::Scale, resolution: i64) -> (i64, i64, i64) {
        let factor = i64::from(scale.percent());
        if factor == 100 {
            return (self.x, self.z, resolution);
        }
        let translate = |v, origin| v * 100 + origin * resolution * (factor - 100);
        (
            translate(self.x, self.offset[0]),
            translate(self.z, self.offset[1]),
            resolution * factor,
        )
    }

    fn axes(&self) -> (i64, i64) {
        (2 * self.x + self.z, 2 * self.z - self.x)
    }

    // Evaluate the same field in whole plots or at stud resolution.
    fn coast(&self, scale: i64) -> i64 {
        if !self.water.oceans {
            return 1_000_000;
        }
        self.coast_field(scale) - i64::from(self.water.sea_level)
    }

    fn coast_field(&self, scale: i64) -> i64 {
        let (a, b) = self.axes();
        if self.regional {
            return self.regional_coast(scale);
        }
        470 + noise(self.seed, a, b, 112 * scale, 4)
            + noise(self.seed, self.x, self.z, 20 * scale, 5) / 3
            + noise(self.seed, a, b, 14 * scale, 6) / 9
    }

    fn lake(&self, scale: i64) -> i64 {
        if !self.water.lakes {
            return 1_000_000;
        }
        self.lake_field(scale) - i64::from(self.water.lake_level)
    }

    fn lake_field(&self, scale: i64) -> i64 {
        let (a, b) = self.axes();
        if self.regional {
            return self.regional_lake(scale);
        }
        780 - noise(self.seed, a, b, 30 * scale, 7)
            - noise(self.seed, self.x, self.z, 5 * scale, 8) / 4
    }

    // One meandering channel per oblique strip. Units are 64ths of a plot
    // across the strip and whole plots along it.
    fn river(&self) -> Channel {
        self.river_at(1)
    }

    fn river_at(&self, resolution: i64) -> Channel {
        let (x, z, unit) = self.grid(self.scales.water_scale, resolution);
        let (u, v) = if self.rotated { (z, -x) } else { (x, z) };
        let strip =
            i64::from(
                self.water
                    .river_spacing
                    .unwrap_or(if self.regional { 208 } else { 52 }),
            ) * 64;
        let across = (u * 64 + v * 16).div_euclid(unit);
        Channel {
            width: i64::from(self.water.river_width),
            half_strip: strip / 2,
            regional: self.regional,
            seed: self.seed,
            strip: across.div_euclid(strip),
            offset: across.rem_euclid(strip) - strip / 2,
            v,
            unit,
        }
    }

    fn sandbar(&self, resolution: i64) -> i64 {
        let (x, z, unit) = self.grid(self.scales.water_scale, resolution);
        noise(self.seed, x, z, 5 * unit, 17)
    }

    fn margins(&self) -> [i64; 3] {
        [self.coast(1), self.lake(1), self.river().bank()]
    }

    fn elevation(&self, [coast, lake, bank]: [i64; 3]) -> i64 {
        // Lower the foothills towards each shore rather than cutting vertical
        // walls where a river, lake or coastline meets a mountain.
        let (a, b) = self.axes();
        let natural_coast = if self.water.oceans {
            coast + i64::from(self.water.sea_level)
        } else {
            self.coast_field(1)
        };
        let hills = 24
            + (natural_coast - 470) / 90
            + noise(self.seed, self.x, self.z, 15, 9) / 86
            + noise(self.seed, a, b, 13, 10) / 150;
        let shore = 1 + (coast / 6).min(lake / 7).min(bank / 5);
        (hills + mountains(self.seed, self.x, self.z))
            .min(shore)
            .clamp(1, BASE_CEILING)
    }
}

struct Channel {
    width: i64,
    half_strip: i64,
    regional: bool,
    seed: u32,
    strip: i64,
    offset: i64,
    v: i64,
    unit: i64,
}

impl Channel {
    fn bend(&self, v: i64, scale: i64) -> i64 {
        let meander = if self.regional {
            noise(self.seed, self.strip * 131 * scale, v, 131 * scale, 33)
        } else {
            0
        };
        let bend = meander
            + noise(self.seed, self.strip * 29 * scale, v, 29 * scale, 2) / 2
            + noise(self.seed, self.strip * 11 * scale, v, 11 * scale, 3) / 6;
        // Very close channels must keep both banks in their own strip.
        // Leave 32 units for the sub-plot width changes and scallops.
        const MAX_BEND: i64 = 1024 + 1024 / 2 + 1024 / 6;
        let room = self.half_strip - self.width - 32;
        if self.regional && room < MAX_BEND {
            bend * room / MAX_BEND
        } else {
            bend
        }
    }

    fn bank(&self) -> i64 {
        if self.width == 0 {
            return 1_000_000;
        }
        (self.offset - self.bend(self.v, self.unit)).abs() - self.width
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct WaterProfile {
    /// Positive distance from sea level to the bed, in Quad layers.
    pub depth: i32,
    /// Downstream X/Z drift in studs per second.
    pub current: [f64; 2],
}

/// Two shallow terraces lead into a sloping bed. The shelf widths and
/// slopes use each field's own units, including 64ths of a plot on rivers.
fn bed(inward: i64, terrace: i64, slope: i64, deepest: i64) -> i32 {
    let inward = inward.max(0);
    if inward < 2 * terrace {
        (2 + inward / terrace) as i32
    } else {
        (4 + (inward - 2 * terrace) / slope).min(deepest) as i32
    }
}

pub(crate) fn water_profile(generator: Generator, plot: [i32; 2], kind: &str) -> WaterProfile {
    let site = Site::new(generator, plot);
    let mut current = [0.; 2];
    let [sea, lake, river] = generator.water.depth_limits.map(i64::from);
    let depth = match kind {
        "ocean" => bed(-site.coast(1), 24, 10, sea),
        "lake" => bed(-site.lake(1), 36, 9, lake),
        "river" => {
            let channel = site.river();
            let inward = -channel.bank();
            // The centre line moves -16/64 plots per step before the bend.
            // Use a centred difference in the same strip at both samples.
            let unit = channel.unit;
            let du = (channel.bend(channel.v + unit, unit)
                - channel.bend(channel.v - unit, unit)
                - 32) as f64
                / 128.;
            let speed =
                0.5 + 2. * inward.clamp(0, channel.width) as f64 / channel.width.max(1) as f64;
            let dv = speed / (1. + du * du).sqrt();
            current = if site.rotated {
                [-dv, du * dv]
            } else {
                [du * dv, dv]
            };
            // Sandbars widen the shallow shelf along short stretches of bank.
            let bar = site.sandbar(1).max(0) / 42;
            bed(inward - bar, 12, 3, river)
        }
        _ => unreachable!("unknown water kind"),
    };
    WaterProfile { depth, current }
}

/// The dry strip of sand continues onto river banks beside sandbars.
pub(crate) fn beach(generator: Generator, plot: [i32; 2]) -> bool {
    let site = Site::new(generator, plot);
    let [coast, lake, bank] = site.margins();
    let [sea_width, lake_width, river_width] = generator.water.beach_widths.map(i64::from);
    coast > 0
        && lake > 0
        && bank > 0
        && (coast < sea_width || lake < lake_width || bank < river_width && site.sandbar(1) > 160)
}

/// Leave two layers of clear water above even the tallest piece of scenery.
pub(crate) fn underwater<'a>(
    water: &'a WaterSettings,
    seed: u32,
    plot: [i32; 2],
    kind: &str,
    depth: i32,
) -> Option<&'a str> {
    let [x, z] = plot.map(i64::from);
    let roll = (hash(seed, x, z, 18) % 100) as u8;
    let mut patch = None;
    let habitat = match kind {
        "ocean" => Habitat::Ocean,
        "river" => Habitat::River,
        "lake" => Habitat::Lake,
        _ => return None,
    };
    water
        .underwater
        .iter()
        .find(|r| {
            roll < r.chance
                && (r.habitat == Habitat::Any || r.habitat == habitat)
                && (i32::from(r.depth[0])..=i32::from(r.depth[1])).contains(&depth)
                && (r.patch[0]..=r.patch[1])
                    .contains(patch.get_or_insert_with(|| noise(seed, x, z, 4, 19) as i16))
        })
        .map(|r| r.template.as_str())
}

/// On a river plot, point to a dry bank high enough to feed a waterfall.
/// The caller can suppress the spring if an edit has replaced that bank.
pub(crate) fn waterfall(generator: Generator, [x, z]: [i32; 2], pack: &Pack) -> Option<[i32; 2]> {
    let seed = generator.seed;
    if hash(seed, i64::from(x), i64::from(z), 20) & 7 != 0 {
        return None;
    }
    [[1, 0], [-1, 0], [0, 1], [0, -1]]
        .into_iter()
        .find(|&[dx, dz]| {
            let (Some(u), Some(v)) = (x.checked_add(dx), z.checked_add(dz)) else {
                return false;
            };
            sample(generator, [u, v], pack).elevation >= 6
        })
}

fn adjust(
    height: i64,
    baseline: i64,
    settings: &BiomeSettings,
    margins: [i64; 3],
    peak_boost: u16,
) -> i32 {
    let [coast, lake, bank] = margins;
    let shore = 1 + (coast / 6).min(lake / 7).min(bank / 5);
    let relief = (height - baseline) * i64::from(settings.roughness) / 100;
    let plateau = baseline + i64::from(settings.elevation_offset);
    // Keep natural relief and the peak ramp on their original scale.
    // Extend authored plateaus inland, tapering to the same shore cells.
    let ground = if (1..=BASE_CEILING).contains(&plateau) {
        (plateau + relief).min(shore).clamp(1, BASE_CEILING)
    } else {
        let bank_height = (baseline + relief).min(shore).clamp(1, BASE_CEILING);
        bank_height + (plateau + relief - bank_height) * (shore - 15).clamp(0, 16) / 16
    };
    // Use the shore-limited height so the boost fades out completely
    // below the mountains. Sculpt level pools and channels afterwards.
    let extra = (ground.min(BASE_CEILING) - PEAK_START).max(0) * i64::from(peak_boost)
        / (BASE_CEILING - PEAK_START);
    (ground + extra).clamp(crate::MIN_ELEVATION.into(), crate::MAX_ELEVATION.into()) as i32
}

/// Sample a signed world plot. Coordinates widen before any shifts or turns
/// so the entire i32 grid has the same behaviour in native and Wasm builds.
pub(crate) fn sample<'a>(generator: Generator, plot: [i32; 2], pack: &'a Pack) -> Surface<&'a str> {
    let seed = generator.seed;
    let site = Site::new(generator, plot);
    let [coast, lake, bank] = site.margins();
    for (margin, kind) in [(coast, "ocean"), (lake, "lake"), (bank, "river")] {
        if margin <= 0 {
            return Surface {
                biome: pack.water_biome().expect("validated world water").0,
                elevation: 0,
                water: Some(kind),
                surface_id: None,
                formation: None,
                formation_id: None,
                cave_entrance: None,
                cavity: None,
                cave_water: None,
                lake_level: None,
            };
        }
    }
    let boost = |amount| if generator.boost_peaks { amount } else { 0 };
    let land = |biome, settings: &'a BiomeSettings, height, baseline, peak_boost| {
        let mut s = Surface {
            biome,
            elevation: adjust(
                height,
                baseline,
                settings,
                [coast, lake, bank],
                boost(peak_boost),
            ),
            water: None,
            surface_id: None,
            formation: None,
            formation_id: None,
            cave_entrance: None,
            cavity: None,
            cave_water: None,
            lake_level: None,
        };
        if !settings.formations.is_empty() {
            let shore = 1 + (coast / 6).min(lake / 7).min(bank / 5);
            formations::sculpt(
                &site,
                &settings.formations,
                pack.formation_groups(biome),
                (baseline + i64::from(settings.elevation_offset)).min(crate::MAX_ELEVATION.into()),
                shore,
                &mut s,
                |dx, dz| {
                    // A level summit needs the natural height at its centre.
                    // Sample the base terrain directly, without sculpting again.
                    let center = Site {
                        x: site.x - dx,
                        z: site.z - dz,
                        ..site
                    };
                    let margins = center.margins();
                    let (height, lift) = if center.regional {
                        let r = center.region(pack);
                        (r.elevation(&center), r.peak_boost(pack, settings))
                    } else {
                        (center.elevation(margins), settings.peak_boost)
                    };
                    i64::from(adjust(height, baseline, settings, margins, boost(lift)))
                },
            );
            // A ridge can exceed the base ceiling even without a boost.
            // Keep the entire slope survey on the natural elevation scale.
            if !generator.boost_peaks {
                s.elevation = s.elevation.min(BASE_CEILING as i32);
            }
        }
        s
    };
    if generator.regional {
        let region = site.region(pack);
        let (biome, settings) = region.biome(pack);
        return land(
            biome,
            settings,
            region.elevation(&site),
            BiomeSettings::REGIONAL_BASELINE,
            region.peak_boost(pack, settings),
        );
    }
    let Site { x, z, .. } = site;
    let (a, b) = site.axes();
    let elevation = site.elevation([coast, lake, bank]);
    let warmth = noise(seed, a, b, 69, 11) + noise(seed, x, z, 14, 12) / 3;
    // Temperature falls one degree per three Quad layers. Warm air
    // increases evaporation, and the floodplain retains extra moisture.
    let temperature = 24 - (elevation - warmth / 85).div_euclid(3);
    let rain = noise(seed, x, z, 31, 13) + noise(seed, a, b, 18, 14) / 3;
    let floodplain = if bank < 255 { 180 } else { 0 };
    let mut moisture = 42 + (rain + floodplain).div_euclid(40) - warmth.max(0) / 48;
    // Sandy coastlines and warm lake shores drain quickly.
    if coast < 84 || (lake < 50 && warmth > 0) {
        moisture = moisture.min(5 + coast.min(lake) / 5);
    }
    let (biome, settings) = pack
        .land_biome(temperature as i16, moisture.clamp(0, 100) as u8)
        .expect("validated land biomes");
    land(biome, settings, elevation, 24, settings.peak_boost)
}

#[cfg(all(test, not(target_arch = "wasm32")))]
mod tests {
    use super::{beach, shoreline, underwater, water_profile, waterfall, Pack, Surface};
    use frustum_content::Registry;
    use std::{collections::BTreeSet, path::Path, sync::OnceLock};

    fn legacy(seed: u32) -> super::Generator {
        super::Generator::new(seed, 1, Default::default())
    }

    fn pack() -> &'static Pack {
        static PACK: OnceLock<Pack> = OnceLock::new();
        PACK.get_or_init(|| {
            let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples/world/content");
            let registry = Registry::load(path).unwrap();
            Pack::from_bytes(&registry.compile().unwrap()).unwrap()
        })
    }

    fn sample(seed: u32, plot: [i32; 2]) -> Surface<&'static str> {
        super::sample(legacy(seed), plot, pack())
    }

    #[test]
    fn scales_share_a_seed_origin_and_sample_climate_and_water_independently() {
        use super::{Generator, Site};
        let native = Generator::new(201, 2, Default::default());
        let scales = serde_json::from_str(r#"{"biomeScale":0.5,"waterScale":0.75}"#).unwrap();
        let smaller = Generator::scaled(201, 2, native.water, scales);
        assert_eq!(native.offset, smaller.offset);
        for i in -90..90 {
            let p = [i * 3, (i % 7 - 3) * 21];
            let scaled = Site::new(smaller, p);
            let climate = Site::new(native, p.map(|x| x * 2));
            let a = scaled.region(pack());
            let b = climate.region(pack());
            assert_eq!(a.biome(pack()).0, b.biome(pack()).0);
            assert_eq!(a.elevation(&scaled), b.elevation(&climate));
            let q = p.map(|x| x / 3 * 4);
            assert_eq!(scaled.margins(), Site::new(native, q).margins());
            for kind in ["lake", "ocean", "river"] {
                assert_eq!(
                    water_profile(smaller, p, kind),
                    water_profile(native, q, kind)
                );
            }
        }
    }

    #[test]
    fn narrow_river_spacing_keeps_both_banks_inside_the_channel_strip() {
        let water = frustum_content::Hydrology {
            river_spacing: Some(32),
            river_width: 256,
            ..Default::default()
        };
        let generator = super::Generator::new(42, 2, water);
        for z in -512..512 {
            let channel = super::Site::new(generator, [z * 61, z]).river();
            assert_eq!(channel.half_strip, 32 * 32);
            assert!(channel.bend(channel.v, 1).abs() + channel.width + 32 <= channel.half_strip);
            assert_eq!(channel.bend(channel.v, 1), channel.bend(channel.v * 8, 8));
        }
    }

    #[test]
    fn regional_biomes_and_basins_span_hundreds_of_studs() {
        // Sparse transects of the default pack. Each plot contributes the
        // width of its entire run, so small outcrops count proportionally.
        let mut land = Vec::new();
        let mut snow = Vec::new();
        let mut oceans = Vec::new();
        let mut lakes = Vec::new();
        for seed in 42..=49 {
            let generator = super::Generator::new(seed, 2, Default::default());
            for z in [-384, -128, 128, 384] {
                let row: Vec<_> = (-768..768)
                    .map(|x| {
                        let s = super::sample(generator, [x, z], pack());
                        s.water.unwrap_or(s.biome)
                    })
                    .collect();
                for run in row.chunk_by(|a, b| a == b) {
                    let widths = std::iter::repeat_n(run.len() * 8, run.len());
                    match run[0] {
                        "ocean" => oceans.extend(widths),
                        "lake" => lakes.extend(widths),
                        "river" => (),
                        biome => {
                            if biome == "alpine" {
                                snow.extend(widths.clone());
                            }
                            land.extend(widths);
                        }
                    }
                }
            }
        }
        let median = |mut v: Vec<usize>| {
            let mid = v.len() / 2;
            *v.select_nth_unstable(mid).1
        };
        assert!((700..=1_000).contains(&median(land)));
        assert!(median(snow) >= 600);
        assert!(median(oceans) >= 1_500);
        assert!(median(lakes) >= 250);
    }

    #[test]
    fn grass_and_forest_share_their_boundary_in_version_two() {
        let generator = super::Generator::new(201, 2, Default::default());
        // Crossing the boundary swaps the primary biome and leaves both
        // sides near an even mix. The interior retains its own palette.
        let blend = |z| {
            let p = [0, z];
            let s = super::sample(generator, p, pack());
            assert!(s.water.is_none());
            (s.biome, super::transition(generator, p, pack(), s.biome))
        };
        assert!(matches!(blend(0), ("grassland", Some(("forest", 35..=50)))));
        assert!(matches!(
            blend(-2),
            ("forest", Some(("grassland", 35..=50)))
        ));
        assert_eq!(blend(20), ("grassland", None));
        assert_eq!(
            super::transition(legacy(201), [0, 0], pack(), "grassland"),
            None
        );
    }

    #[test]
    fn seeded_landmarks_are_stable_across_plot_and_lattice_boundaries() {
        // Check the natural relief independently of deliberate cliff drops.
        let natural = |plot| {
            let site = super::Site::new(legacy(17_427), plot);
            site.elevation(site.margins())
        };
        assert_eq!(natural([-7, -6]), 115);
        let summit = sample(17_427, [-7, -6]);
        assert_eq!((summit.biome, summit.elevation), ("alpine", 170));
        assert_eq!(summit.formation_id, Some("high-spine"));
        assert_eq!(sample(17_427, [0, 0]).elevation, 1);
        assert_eq!(sample(62_346, [0, 0]).water, Some("lake"));
        assert_eq!(sample(42, [0, 0]).water, Some("ocean"));
        for x in -16..16 {
            for z in -16..16 {
                let y = natural([x, z]);
                for next in [[x + 1, z], [x, z + 1]] {
                    assert!(y.abs_diff(natural(next)) <= 24);
                }
            }
        }
    }

    #[test]
    fn alpine_peak_boost_preserves_lake_and_shore_cells() {
        let pack = pack();
        let terrain = super::Generator::new(201, 2, pack.water_biome().unwrap().1.terrain);
        let base = terrain.base_relief();
        let peak = [266, -108];
        assert_eq!(super::sample(terrain, peak, pack).elevation, 228);
        assert!(super::sample(base, peak, pack).elevation < 228);
        let mut lake = false;
        let mut bank = false;
        for z in -154..=-124 {
            let p = [304, z];
            let before = super::sample(base, p, pack);
            let after = super::sample(terrain, p, pack);
            let cells = shoreline(base, p, before, pack);
            assert_eq!(before.water, after.water);
            assert_eq!(cells, shoreline(terrain, p, after, pack));
            lake |= before.water == Some("lake");
            bank |= cells.is_some_and(|(kind, _)| kind == "lake");
        }
        assert!(lake && bank);
    }

    #[test]
    fn beds_descend_from_the_sand_and_leave_clear_water_over_reefs() {
        assert!(beach(legacy(42), [3, -8]));
        for (plot, kind, depth) in [
            ([3, -7], "ocean", 3),
            ([0, 0], "ocean", 29),
            ([-26, -12], "ocean", 54),
            ([22, 6], "lake", 2),
            ([20, 9], "lake", 8),
        ] {
            assert_eq!(sample(42, plot).water, Some(kind));
            assert!(!beach(legacy(42), plot));
            let basin = water_profile(legacy(42), plot, kind);
            assert_eq!(basin.depth, depth);
            assert_eq!(basin.current, [0.; 2]);
        }
        for (plot, feature, height) in [
            ([-1, -2], "coral", 5),
            ([-5, -1], "kelp", 11),
            ([-2, 1], "rocks", 4),
        ] {
            let depth = water_profile(legacy(42), plot, "ocean").depth;
            assert_eq!(
                underwater(pack().water_biome().unwrap().1, 42, plot, "ocean", depth),
                Some(feature)
            );
            assert_eq!(
                underwater(
                    pack().water_biome().unwrap().1,
                    42,
                    plot,
                    "ocean",
                    height + 1
                ),
                None
            );
        }
    }

    #[test]
    fn rivers_follow_bends_and_receive_springs_from_dry_banks() {
        let bar = water_profile(legacy(42), [20, -3], "river");
        assert_eq!(bar.depth, 2);
        let bend = water_profile(legacy(42), [19, -15], "river");
        assert!(bar.current[0] < 0. && bend.current[0] > 0.);
        assert!(bar.current[1] > 0. && bend.current[1] > 0.);
        assert!(water_profile(legacy(17_427), [0, 1], "river").current[0] < 0.);
        assert_eq!(sample(42, [19, -15]).water, Some("river"));
        assert_eq!(waterfall(legacy(42), [-44, 30], pack()), Some([-1, 0]));
        let bank = sample(42, [-45, 30]);
        assert_eq!((bank.water, bank.elevation), (None, 12));
    }

    #[test]
    fn the_shoreline_crosses_plot_interiors_and_shelves_offshore() {
        for (plot, expected) in [
            ([4, -8], "ocean"),
            ([21, -10], "river"),
            ([53, 41], "lake"),
            // Both sides of the sandbar where a river meets the east shore.
            ([58, 41], "lake"),
            ([58, 42], "river"),
        ] {
            let surface = sample(42, plot);
            let (kind, heights) = shoreline(legacy(42), plot, surface, pack()).unwrap();
            assert_eq!(kind, expected);
            assert!(heights.iter().any(|&h| h > 0));
            assert!(heights.iter().any(|&h| h < 0));
            assert!(heights.iter().all(|&h| h != 0));
        }

        // A seed-selected island rises in the lake without moving its
        // coarse footprint. The next plot has a descending sandy shelf.
        let centre = [52, 40];
        let lake = sample(42, centre);
        assert_eq!(lake.water, Some("lake"));
        assert!(shoreline(legacy(42), centre, lake, pack())
            .unwrap()
            .1
            .iter()
            .all(|&h| h > 0));
        let (_, shelf) = shoreline(legacy(42), [53, 41], sample(42, [53, 41]), pack()).unwrap();
        assert!(shelf[0] > 0 && shelf[5] < 0 && shelf[15] < -12);

        // Deep ocean, a river mouth and the bank supporting a waterfall.
        for plot in [[0, 0], [-30, -43], [-45, 30]] {
            assert_eq!(shoreline(legacy(42), plot, sample(42, plot), pack()), None);
        }
    }

    #[test]
    fn distant_regions_have_varied_terrain_and_level_water() {
        let mut kinds = BTreeSet::new();
        for x in 0..128 {
            for z in 0..128 {
                let p = [i32::MIN + x, i32::MAX - z];
                let s = sample(u32::MAX, p);
                if let Some((kind, heights)) = shoreline(legacy(u32::MAX), p, s, pack()) {
                    assert!(heights
                        .iter()
                        .all(|&h| h != 0 && h > -crate::MAX_WATER_DEPTH));
                    if let Some(water) = s.water {
                        assert_eq!(water, kind);
                    } else {
                        for i in [5, 6, 9, 10] {
                            assert_eq!(heights[i], s.elevation);
                        }
                    }
                }
                if let Some(water) = s.water {
                    assert_eq!((s.biome, s.elevation), ("ocean", 0));
                    let basin = water_profile(legacy(u32::MAX), p, water);
                    assert!((2..=54).contains(&basin.depth));
                    let [u, v] = basin.current;
                    assert_eq!(u.hypot(v) > 0., water == "river");
                    assert!(u.hypot(v) <= 2.5 + 1e-12);
                    kinds.insert(water);
                } else {
                    assert!((1..=crate::MAX_ELEVATION).contains(&s.elevation));
                    kinds.insert(s.biome);
                }
            }
        }
        assert_eq!(
            kinds,
            BTreeSet::from([
                "alpine",
                "desert",
                "forest",
                "glacier",
                "grassland",
                "river",
                "lake",
                "ocean",
                "volcanic"
            ])
        );
    }
}
