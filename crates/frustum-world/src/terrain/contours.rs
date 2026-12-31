//! Refine the original plot fields only near water. Coordinates are in studs
//! relative to a plot centre. Quantise the outline at the last step, when a
//! 2×2 cell becomes dry land or part of the submerged shelf.

use super::{bed, hash, noise, waterfall, Generator, Site, Surface};
use crate::PLOT_STUDS;

const SIDE: i64 = PLOT_STUDS as i64;

impl Site {
    fn at_stud(&self, dx: i64, dz: i64) -> Self {
        Self {
            x: self.x * SIDE + dx,
            z: self.z * SIDE + dz,
            ..*self
        }
    }

    // Follow the same centre line as the current. A broad change in width
    // affects both banks. Shorter scallops are independent on each side.
    fn river_edge(&self, dx: i64, dz: i64) -> i64 {
        let channel = self.river();
        let (u, v) = if self.rotated { (dz, -dx) } else { (dx, dz) };
        let along = channel.v * SIDE + v;
        let offset = channel.offset + 8 * u + 2 * v - channel.bend(along, SIDE);
        let width = noise(self.seed, channel.strip * 64, along, 64, 21) / 56;
        let edge = if offset < 0 { 22 } else { 23 };
        let scallop = noise(self.seed, channel.strip * 23, along, 23, edge) / 92;
        offset.abs() - channel.width - width - scallop
    }

    // Reserve a rim around each candidate so neighbouring cells never
    // need a search and a submerged shelf surrounds the exposed crown.
    fn island(&self) -> Option<[i64; 4]> {
        let (cell, rim) = if self.regional { (29, 5) } else { (7, 2) };
        let [i, j] = [self.x, self.z].map(|n| n.div_euclid(cell));
        let key = hash(self.seed, i, j, 24);
        // Space out islands in regional lakes. Leave most cells open water.
        if self.regional && key >> 62 != 0 {
            return None;
        }
        let span = (cell - 2 * rim) as u64;
        let x = cell * i + rim + (key % span) as i64;
        let z = cell * j + rim + ((key >> 8) % span) as i64;
        if (self.x - x).abs() > rim || (self.z - z).abs() > rim {
            return None;
        }
        let centre = Self { x, z, ..*self };
        if centre.lake(1) > -170 || centre.coast(1) < 80 || centre.river().bank() < 80 {
            return None;
        }
        for (u, v) in [(2, 0), (0, 2), (-2, 0), (0, -2)] {
            let rim = Self {
                x: x + u,
                z: z + v,
                ..centre
            };
            if rim.lake(1) > -20 {
                return None;
            }
        }
        Some([
            (self.x - x) * SIDE,
            (self.z - z) * SIDE,
            7 + ((key >> 16) % if self.regional { 19 } else { 5 }) as i64,
            7 + ((key >> 22) % if self.regional { 16 } else { 4 }) as i64,
        ])
    }
}

// A one-Quad lip separates dry sand from a wading shelf.
fn grade(margin: i64, rise: i64, depth: i32) -> i32 {
    if margin > 0 {
        (1 + margin / rise) as i32
    } else if margin > -rise {
        -1
    } else {
        -depth
    }
}

fn feeds_spring(generator: Generator, plot: [i32; 2], pack: &super::Pack) -> bool {
    [[1, 0], [-1, 0], [0, 1], [0, -1]]
        .into_iter()
        .any(|[dx, dz]| {
            let (Some(x), Some(z)) = (plot[0].checked_sub(dx), plot[1].checked_sub(dz)) else {
                return false;
            };
            waterfall(generator, [x, z], pack) == Some([dx, dz])
                && Site::new(generator, [x, z]).river().bank() <= 0
        })
}

/// Detail a narrow band of natural shore, or an island and its shelf.
/// Existing estuaries retain their depth and current at the ocean boundary.
pub(crate) fn shoreline(
    generator: Generator,
    plot: [i32; 2],
    surface: Surface<&str>,
    pack: &super::Pack,
) -> Option<(&'static str, [i32; 16])> {
    if surface.elevation > 15 {
        return None;
    }
    let seed = generator.seed;
    let site = Site::new(generator, plot);
    let coast = site.coast(1);
    if coast < -64 {
        return None;
    }
    let lake = site.lake(1);
    let bank = site.river().bank();
    let kind = match (coast <= 64, lake <= 105, bank <= 72) {
        (true, false, false) => "ocean",
        (false, true, _) if lake <= 0 || bank > 0 => "lake",
        (false, _, true) if bank >= -48 => "river",
        _ => return None,
    };
    if bank <= 72 && surface.water.is_none() {
        // Keep level landings along sandbars, except where a lake cuts
        // through the bank. Springs always need a level bank lip.
        if (lake > 105
            && surface.elevation <= i32::from(generator.water.beach_height)
            && super::beach(generator, plot))
            || (surface.elevation >= 6 && feeds_spring(generator, plot, pack))
        {
            return None;
        }
    }

    let island = if lake <= 0 { site.island() } else { None };
    if lake < -110 && island.is_none() {
        return None;
    }
    let [sea_depth, lake_depth, river_depth] = generator.water.depth_limits.map(i64::from);
    let heights = std::array::from_fn(|i| {
        let dx = 2 * (i as i64 % 4) - 3;
        let dz = 2 * (i as i64 / 4) - 3;
        // A standing player can still spawn at the original plot centre.
        if surface.water.is_none() && dx.abs() == 1 && dz.abs() == 1 {
            return surface.elevation;
        }
        let p = site.at_stud(dx, dz);
        let mut h = surface.elevation + 4;
        if coast <= 64 {
            let m = p.coast(SIDE) + noise(seed, p.x, p.z, 27, 25) / 64;
            h = h.min(grade(m, 6, bed(-m, 24, 10, sea_depth)));
        }
        // Where a river crosses a lake, carve both into the same bank.
        if lake <= 105 {
            let lobe = noise(seed, p.x, p.z, 29, 26);
            let m = p.lake(SIDE) - lobe / 32;
            h = h.min(grade(m, 7, bed(-m, 36, 9, lake_depth)));
        }
        if bank <= 72 {
            let m = site.river_edge(dx, dz);
            let bar = noise(seed, p.x, p.z, 5 * SIDE, 17).max(0) / 42;
            h = h.min(grade(m, 5, bed(-m - bar, 12, 3, river_depth)));
        }
        if let Some([x, z, a, b]) = island {
            let radius = (((x + dx) * b).pow(2) + ((z + dz) * a).pow(2)).isqrt();
            let edge = ((a * b - radius) * 2).div_euclid(a + b);
            let mound = if edge >= 0 { 1 + edge / 2 } else { 2 * edge };
            h = h.max((mound as i32).min(4));
        }
        h
    });
    let changed =
        heights.iter().any(|&h| h != heights[0]) || (surface.water.is_some() && heights[0] > 0);
    changed.then_some((kind, heights))
}
