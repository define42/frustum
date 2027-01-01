//! Pick one site from the unedited regional terrain. The server and every
//! streamed region must agree without knowing about each other's edits.
use crate::{terrain, PLOTS, PLOT_STUDS};
use frustum_content::Pack;
use std::sync::Mutex;

pub(super) const SIDE: i32 = 7 * PLOTS;
// The Great Gate faces south, 26 studs west of the centre.
pub(super) const APPROACH_X: i32 = (SIDE * PLOT_STUDS / 2 - 26) / PLOT_STUDS;

#[derive(Clone, Copy, Debug)]
pub(crate) struct Site {
    pub origin: [i32; 2],
    pub elevation: i32,
}

pub(super) fn find(generator: terrain::Generator, pack: &Pack) -> Option<Site> {
    let seed = generator.seed;
    let scales = generator.scales;
    // Rebuilding a region for a door change should not repeat the survey.
    // Bound the cache even when a server hosts many different seeds.
    struct Entry {
        seed: u32,
        checksum: u32,
        scales: crate::WorldScales,
        site: Option<Site>,
    }
    static CACHE: [Mutex<Option<Entry>>; 16] = [const { Mutex::new(None) }; 16];
    let mut slot = CACHE[seed as usize % CACHE.len()]
        .lock()
        .expect("site cache");
    let checksum = pack.checksum();
    if let Some(hit) = slot
        .as_ref()
        .filter(|e| (e.seed, e.checksum, e.scales) == (seed, checksum, scales))
    {
        return hit.site;
    }
    let site = survey(generator, pack);
    *slot = Some(Entry {
        seed,
        checksum,
        scales,
        site,
    });
    site
}

fn survey(generator: terrain::Generator, pack: &Pack) -> Option<Site> {
    if !pack
        .biomes()
        .any(|(_, settings)| settings.landmark && settings.water.is_none())
    {
        return None;
    }
    let seed = generator.seed;
    let sample = |p| terrain::sample(generator, p, pack);
    let tallest = (0..(SIDE * SIDE) as usize)
        .map(|i| super::roof(i).0)
        .max()
        .unwrap();
    let candidate = |[x, z]: [i32; 2]| {
        // Match the first natural plot outside the gate. Keep its path
        // clear of vegetation, including trees borrowed from another biome.
        let approach = [x + APPROACH_X, z + SIDE];
        let gate = sample(approach);
        if !pack.biome(gate.biome)?.landmark
            || gate.surface_id.is_some()
            || gate.sparse()
            || gate.elevation <= 4
            || gate.elevation + tallest > crate::MAX_ELEVATION
            || pack
                .sample_plot(gate.biome, seed, approach)
                .ok()?
                .feature
                .is_some()
            || terrain::transition(generator, approach, pack, gate.biome).is_some()
        {
            return None;
        }
        // Check the underlying slope before the summit boost. Changing the
        // height of surrounding peaks should not relocate a graded city.
        // The gate and the full footprint still use the final terrain.
        let grade = |p| terrain::sample(generator.base_relief(), p, pack);
        let gate_grade = grade(approach).elevation;
        for u in [0, SIDE / 2, SIDE - 1] {
            for v in [0, SIDE / 2, SIDE - 1] {
                let s = grade([x + u, z + v]);
                if s.biome != gate.biome || s.elevation.abs_diff(gate_grade) > 48 {
                    return None;
                }
            }
        }
        for j in z..z + SIDE {
            for i in x..x + SIDE {
                let s = sample([i, j]);
                if s.biome != gate.biome
                    || s.water.is_some()
                    || s.surface_id.is_some()
                    || s.sparse()
                {
                    return None;
                }
            }
        }
        Some(Site {
            origin: [x, z],
            elevation: gate.elevation,
        })
    };

    // Survey outward every two chunks. Leave at least eight chunks around
    // spawn untouched and bound the work even for packs with no Alpine land.
    for r in 6..=48 {
        for i in -r..r {
            for centre in [[i, -r], [r, i], [-i, r], [-r, -i]] {
                let origin = centre.map(|v| (2 * v - 3) * PLOTS);
                if let Some(site) = candidate(origin) {
                    return Some(site);
                }
            }
        }
    }
    None
}

#[cfg(all(test, not(target_arch = "wasm32")))]
#[test]
fn default_site_is_dry_alpine_before_grading() {
    let path =
        std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples/world/content");
    let registry = frustum_content::Registry::load(path).unwrap();
    let pack = Pack::from_bytes(&registry.compile().unwrap()).unwrap();
    let generator = terrain::Generator::new(201, 2, pack.water_biome().unwrap().1.terrain);
    let site = find(generator, &pack).unwrap();
    assert_eq!(site.origin, [-56, 184]);
    // This site's survey crosses a ridge above the base elevation limit.
    let ridge = find(terrain::Generator::new(80, 2, generator.water), &pack).unwrap();
    assert_eq!(ridge.origin, [224 - APPROACH_X, 494 - SIDE + 2]);
    let [x, z] = site.origin;
    for j in z..z + SIDE {
        for i in x..x + SIDE {
            let s = terrain::sample(generator, [i, j], &pack);
            assert_eq!((s.biome, s.water), ("alpine", None));
        }
    }
    let approach = [x + APPROACH_X, z + SIDE];
    assert_eq!(
        site.elevation,
        terrain::sample(generator, approach, &pack).elevation
    );
}
