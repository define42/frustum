//! Dry terraces share the shoreline grid so picking, collisions, mining and
//! brick generation all see the same surface.
use crate::{Shore, Surface, World};
use frustum_brick::{architecture::Piece, id::BrickId};
use frustum_content::{Feature, TerrainSmoothing};

impl World {
    pub(super) fn terraces(
        &self,
        [x, z]: [i32; 2],
        surface: Surface<&str>,
        feature: Option<Feature<'_>>,
    ) -> Option<Shore> {
        let settings = self.pack.biome(surface.biome)?.terrain_smoothing;
        if !settings.enabled
            || settings.min_plate_size == 8
            || surface.elevation <= 0
            || surface.water.is_some()
            || surface.sparse()
        {
            return None;
        }
        // Sample the generator, never finished columns. This is independent of
        // chunk loading order and edits cannot move an adjacent mined brick.
        let mut samples = [surface.elevation; 9];
        for (i, h) in samples.iter_mut().enumerate() {
            if i == 4 {
                continue;
            }
            let p = [
                x.saturating_add(i as i32 % 3 - 1),
                z.saturating_add(i as i32 / 3 - 1),
            ];
            let other = self.generated_surface(p);
            // A waterfall needs a level landing at its bank lip.
            if other.water == Some("river")
                && crate::terrain::waterfall(self.generator, p, &self.pack)
                    == Some([x - p[0], z - p[1]])
            {
                return None;
            }
            if other.water.is_none() && !other.sparse() && other.elevation > 0 {
                *h = other.elevation;
            }
        }
        let step = i32::from(settings.max_step_height);
        let low = *samples.iter().min().unwrap();
        let high = *samples.iter().max().unwrap();
        // Keep one large cap where the entire neighbourhood fits one step.
        // On gentle slopes try four quadrants before using the finest grid.
        if high - low <= step {
            return None;
        }
        let reach = (high - surface.elevation).max(surface.elevation - low);
        let mut grid = settings;
        if feature.is_none() && reach <= 2 * step {
            grid.min_plate_size = 4;
        }
        let mut heights = interpolate(samples, grid);
        if let Some(feature) = feature {
            fit_base(&mut heights, settings, feature, surface.elevation);
        }
        (heights.iter().any(|&h| h != heights[0])).then_some(Shore {
            kind: "terrain",
            heights,
            water: 0,
            smoothing: Some(settings),
        })
    }
}

// Keep the original mounting height (and saved brick identities). Only level
// cells under the roots, and leave room below low overhanging branches.
fn fit_base(heights: &mut [i32; 16], settings: TerrainSmoothing, feature: Feature<'_>, mount: i32) {
    let size = i32::from(settings.min_plate_size);
    let step = i32::from(settings.max_step_height);
    let mut clearance = [i32::MAX; 16];
    let highest = *heights.iter().max().unwrap();
    let [ox, oz] = feature.offset;
    for part in feature.parts {
        let [x, y, z] = part.at;
        if y > 0 && mount + y >= highest {
            continue;
        }
        let brick = BrickId::try_from(part.brick_id).unwrap().brick().unwrap();
        let [w, d] = Piece::new(part.at, brick).footprint();
        for row in (oz + z) / size..=(oz + z + d - 1) / size {
            for col in (ox + x) / size..=(ox + x + w - 1) / size {
                let cell = &mut clearance[(row * 4 + col) as usize];
                *cell = (*cell).min(y);
            }
        }
    }
    // A bound at one cell relaxes by one step per grid edge. Applying
    // these bounds to the whole slope preserves the step limit in both axes.
    for (i, bottom) in clearance.into_iter().enumerate() {
        if bottom == i32::MAX {
            continue;
        }
        for (j, h) in heights.iter_mut().enumerate() {
            let dx = (j as i32 % 4 * 2 / size - i as i32 % 4).abs();
            let dz = (j as i32 / 4 * 2 / size - i as i32 / 4).abs();
            let rise = step * (dx + dz);
            *h = (*h).min(mount + bottom + rise);
            if bottom == 0 {
                *h = (*h).max(mount - rise);
            }
        }
    }
}

fn interpolate(mut h: [i32; 9], settings: TerrainSmoothing) -> [i32; 16] {
    let n = 8 / i32::from(settings.min_plate_size);
    let rise = n * i32::from(settings.max_step_height);
    // Bound each edge of the sample lattice before interpolation. A corner
    // must satisfy both incident edges. Their intervals overlap at h[4].
    for i in [1, 3, 5, 7] {
        h[i] = h[i].clamp(h[4] - rise, h[4] + rise);
    }
    for (i, a, b) in [(0, 1, 3), (2, 1, 5), (6, 3, 7), (8, 5, 7)] {
        h[i] = h[i].clamp(h[a].max(h[b]) - rise, h[a].min(h[b]) + rise);
    }
    // Bilinear interpolation at plate centres. Keep the denominator until
    // the final rounding so the rise limit holds on both axes.
    let scale = 2 * n;
    let offset = |cell| 2 * (cell * n / 4) + 1 - n;
    std::array::from_fn(|i| {
        let x: i32 = offset(i as i32 % 4);
        let z: i32 = offset(i as i32 / 4);
        let a = 4 + x.signum();
        let b = 4 + 3 * z.signum();
        let blend = |p, q, d: i32| p * (scale - d.abs()) + q * d.abs();
        let near = blend(h[4], h[a as usize], x);
        let far = blend(h[b as usize], h[(a + b - 4) as usize], x);
        (blend(near, far, z) + scale * scale / 2) / (scale * scale)
    })
}
