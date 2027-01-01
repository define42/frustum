//! Dry terraces share the shoreline grid so picking, collisions, mining and
//! brick generation all see the same surface.
use crate::{Shore, Surface, World};
use frustum_content::TerrainSmoothing;

impl World {
    pub(super) fn terraces(&self, [x, z]: [i32; 2], surface: Surface<&str>) -> Option<Shore> {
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
            if other.water.is_none() && !other.sparse() && other.elevation > 0 {
                *h = other.elevation;
            }
        }
        let heights = interpolate(samples, settings);
        (heights.iter().any(|&h| h != heights[0])).then_some(Shore {
            kind: "terrain",
            heights,
            water: 0,
            smoothing: Some(settings),
        })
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
