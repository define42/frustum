//! Contact masks for near-field rendering. A plot is exactly eight rows of
//! eight studs. No grid or placement data changes when studs are omitted.
use crate::{World, PLOT_STUDS};
use frustum_brick::{architecture::Piece, id::BrickId};
use frustum_content::Feature;
use std::{borrow::Cow, collections::BTreeMap};

const _: () = assert!(PLOT_STUDS == 8);

/// Bits run along X from the low bit, then along Z one byte at a time.
/// Part masks use the rotated footprint relative to its minimum corner.
#[derive(Clone, Debug, Default)]
pub struct StudCoverage {
    /// Plot cells touching opaque parts at the surface.
    pub ground: u64,
    /// One mask per placement. All bits set means every stud is buried.
    pub parts: Vec<u64>,
}

/// Convert the packed mask to the row layout of Brick::mesh_with_hidden_studs.
pub fn stud_rows(hidden: u64) -> [u32; 8] {
    hidden.to_le_bytes().map(u32::from)
}

impl World {
    /// Share the post-merge template result across plots and world snapshots.
    /// Edited structures and generated building fragments have unique layouts.
    pub fn stud_coverage(&self, feature: &Feature<'_>) -> Cow<'_, StudCoverage> {
        if let Some(cache) = self.templates.get(feature.id) {
            // A feature obtained from another pack, or its unmerged template,
            // can have the same ID with different placement indices.
            if let Some(merged) = cache.merged.get() {
                let parts = merged
                    .as_deref()
                    .or_else(|| self.pack.resolve(feature.id).ok());
                if parts.is_some_and(|p| std::ptr::eq(p, feature.parts)) {
                    let (offset, cached) = cache
                        .coverage
                        .get_or_init(|| (feature.offset, coverage(feature)));
                    if *offset == feature.offset {
                        return Cow::Borrowed(cached);
                    }
                }
            }
        }
        Cow::Owned(coverage(feature))
    }
}

fn coverage(feature: &Feature<'_>) -> StudCoverage {
    let mut bottoms = BTreeMap::<i32, u64>::new();
    let mut tops = vec![(0, 0, 0u64); feature.parts.len()];
    let [ox, oz] = feature.offset;
    for (part, top) in feature.parts.iter().zip(&mut tops) {
        let [x, y, z] = part.at;
        // World placements are validated, but callers can also supply a
        // custom feature. Never let a cell wrap into the next row or plot.
        let Ok(id) = BrickId::try_from(part.brick_id) else {
            continue;
        };
        let Ok(mut brick) = id.brick() else { continue };
        let [w, d] = Piece::new(part.at, brick).footprint();
        let (x, z) = (x.saturating_add(ox), z.saturating_add(oz));
        if x < 0 || z < 0 || x > PLOT_STUDS - w || z > PLOT_STUDS - d {
            continue;
        }
        let finish = id.decode();
        let opaque = finish.opacity == 7 && finish.transmission == 0;
        brick.dimensions.include_bottom_pockets = false;
        let mut studs = 0u64;
        let mut seats = 0u64;
        for v in 0..brick.studs_z {
            for u in 0..brick.studs_x {
                let (dx, dz) = brick.rotate_cell(i32::from(u), i32::from(v));
                let cell = 1u64 << (dz * 8 + dx);
                if brick.has_stud(u, v) {
                    studs |= cell;
                }
                if opaque && brick.covers_stud(u, v) {
                    seats |= cell;
                }
            }
        }
        let shift = z * 8 + x;
        if seats != 0 {
            *bottoms.entry(y).or_default() |= seats << shift;
        }
        if let Some(y) = y.checked_add(brick.height_layers()) {
            *top = (y, shift, studs);
        }
    }
    let parts = tops
        .into_iter()
        .map(|(top, shift, studs)| {
            if studs == 0 {
                return 0;
            }
            let covered = (bottoms.get(&top).copied().unwrap_or(0) >> shift) & studs;
            if covered == studs {
                u64::MAX
            } else {
                covered
            }
        })
        .collect();
    StudCoverage {
        ground: bottoms.get(&0).copied().unwrap_or(0),
        parts,
    }
}

#[cfg(test)]
mod tests;
