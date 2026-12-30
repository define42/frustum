//! Random-access terrain in world plots. No chunk-local state or neighbours
//! are needed, even for the parts of rivers and ridges that cross a boundary.

use crate::BIOMES;
use frustum_content::Pack;

/// Surface of one 8×8-stud plot.
#[derive(Clone, Copy, Debug, Eq, PartialEq, serde::Serialize)]
pub struct Surface {
    /// Forest, grassland, desert, alpine, or ocean for any water surface.
    pub biome: &'static str,
    /// Top of the ground before studs, in Quad layers above sea level.
    pub elevation: i32,
    /// Water at level zero: river, lake or ocean.
    pub water: Option<&'static str>,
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

// One meandering channel per oblique strip. Distance to the bank is in
// 64ths of a plot. The valley tapers out before reaching a strip boundary.
fn river(seed: u32, x: i64, z: i64) -> i64 {
    const STRIP: i64 = 52 * 64;
    let across = x * 64 + z * 16;
    let strip = across.div_euclid(STRIP);
    let bend = noise(seed, strip * 29, z, 29, 2) / 2 + noise(seed, strip * 11, z, 11, 3) / 6;
    (across.rem_euclid(STRIP) - STRIP / 2 - bend).abs() - 84
}

/// Sample a signed world plot. Coordinates widen before any shifts or turns
/// so the entire i32 grid has the same behaviour in native and Wasm builds.
pub(crate) fn sample(seed: u32, plot: [i32; 2], pack: &Pack) -> Surface {
    let phase = hash(seed, 0, 0, 0);
    let x = i64::from(plot[0]) + (phase & 255) as i64;
    let z = i64::from(plot[1]) + ((phase >> 8) & 255) as i64;
    let (a, b) = (2 * x + z, 2 * z - x);
    let coast = 470
        + noise(seed, a, b, 112, 4)
        + noise(seed, x, z, 20, 5) / 3
        + noise(seed, a, b, 14, 6) / 9;
    let lake = 780 - noise(seed, a, b, 30, 7) - noise(seed, x, z, 5, 8) / 4;
    let bank = if phase & (1 << 16) == 0 {
        river(seed, x, z)
    } else {
        river(seed, z, -x)
    };
    for (margin, kind) in [(coast, "ocean"), (lake, "lake"), (bank, "river")] {
        if margin <= 0 {
            return Surface {
                biome: "ocean",
                elevation: 0,
                water: Some(kind),
            };
        }
    }

    // Lower the foothills towards each shore rather than cutting vertical
    // walls where a river, lake or coastline meets a mountain.
    let hills =
        24 + (coast - 470) / 90 + noise(seed, x, z, 15, 9) / 86 + noise(seed, a, b, 13, 10) / 150;
    let shore = 1 + (coast / 6).min(lake / 7).min(bank / 5);
    let elevation = (hills + mountains(seed, x, z)).min(shore).clamp(1, 144);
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
    let land = &BIOMES[..BIOMES.len() - 1];
    let biome = pack
        .closest_biome(land, temperature as i16, moisture.clamp(0, 100) as u8)
        .expect("World::new requires every land biome");
    Surface {
        biome,
        elevation: elevation as i32,
        water: None,
    }
}

#[cfg(all(test, not(target_arch = "wasm32")))]
mod tests {
    use super::{Pack, Surface};
    use frustum_content::Registry;
    use std::{collections::BTreeSet, path::Path, sync::OnceLock};

    fn sample(seed: u32, plot: [i32; 2]) -> Surface {
        static PACK: OnceLock<Pack> = OnceLock::new();
        let pack = PACK.get_or_init(|| {
            let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples/world/content");
            let registry = Registry::load(path).unwrap();
            Pack::from_bytes(&registry.compile().unwrap()).unwrap()
        });
        super::sample(seed, plot, pack)
    }

    #[test]
    fn seeded_landmarks_are_stable_across_plot_and_lattice_boundaries() {
        let summit = sample(17_427, [-7, -6]);
        assert_eq!((summit.biome, summit.elevation), ("alpine", 115));
        assert_eq!(sample(17_427, [0, 0]).elevation, 3);
        assert_eq!(sample(62_346, [0, 0]).water, Some("lake"));
        assert_eq!(sample(42, [0, 0]).water, Some("ocean"));
        for x in -16..16 {
            for z in -16..16 {
                let y = sample(17_427, [x, z]).elevation;
                for next in [[x + 1, z], [x, z + 1]] {
                    assert!(y.abs_diff(sample(17_427, next).elevation) <= 24);
                }
            }
        }
    }

    #[test]
    fn distant_regions_have_varied_terrain_and_level_water() {
        let mut kinds = BTreeSet::new();
        for x in 0..128 {
            for z in 0..128 {
                let p = [i32::MIN + x, i32::MAX - z];
                let s = sample(u32::MAX, p);
                if let Some(water) = s.water {
                    assert_eq!((s.biome, s.elevation), ("ocean", 0));
                    kinds.insert(water);
                } else {
                    assert!((1..=144).contains(&s.elevation));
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
                "grassland",
                "river",
                "lake",
                "ocean"
            ])
        );
    }
}
