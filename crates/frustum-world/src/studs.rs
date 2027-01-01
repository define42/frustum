//! Contact masks for near-field rendering. Compute building contacts
//! before partitioning into plots, then extract one 8×8 mask per brick.
use crate::{World, PLOT_STUDS};
use frustum_brick::{architecture::Piece, id::BrickId};
use frustum_content::{Feature, Placement};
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
    /// Use the plot index when available, including for buildings with
    /// individual parts and their caps owned by different plots.
    pub fn stud_coverage_at(&self, plot: [i32; 2], feature: &Feature<'_>) -> Cow<'_, StudCoverage> {
        if self.removed_in(plot, PLOT_STUDS) {
            return Cow::Owned(StudCoverage {
                ground: 0,
                parts: vec![0; feature.parts.len()],
            });
        }
        if self.is_large_template(feature.id) {
            if let Some(site) = self.scenery_at(plot) {
                let g = self.scenery_geometry(site, plot);
                if g.matches(feature) {
                    return Cow::Borrowed(&g.coverage);
                }
            }
        }
        if feature.id.starts_with(crate::homestead::NATURAL) {
            let geometry = self
                .lots
                .get(&plot)
                .map(|lot| &lot.geometry)
                .or_else(|| self.landmark_geometry(plot))
                .or_else(|| self.home_at(plot).map(|home| home.geometry(plot)));
            if let Some(g) = geometry.filter(|g| g.matches(feature)) {
                return Cow::Borrowed(&g.coverage);
            }
        }
        self.stud_coverage(feature)
    }

    /// Share the post-merge result across plots and world snapshots. Use
    /// stud_coverage_at when the caller already knows the plot coordinate.
    pub fn stud_coverage(&self, feature: &Feature<'_>) -> Cow<'_, StudCoverage> {
        if feature.id.starts_with(crate::homestead::NATURAL) {
            let geometry = if feature.id == crate::homestead::NATURAL {
                crate::homestead::cached_plots().find(|g| g.matches(feature))
            } else if feature.id == crate::landmark::FEATURE {
                crate::landmark::cached_geometry().find(|g| g.matches(feature))
            } else {
                self.lots
                    .values()
                    .map(|lot| &lot.geometry)
                    .find(|g| g.matches(feature))
            };
            if let Some(g) = geometry {
                return Cow::Borrowed(&g.coverage);
            }
        }
        if let Some(cache) = self.templates.get(feature.id) {
            if let Some(Ok(Some(design))) = cache.design.get() {
                if let Some(g) = design.cached_plots().find(|g| g.matches(feature)) {
                    return Cow::Borrowed(&g.coverage);
                }
            }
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
    let (caps, parts) = contact_masks(feature.parts, feature.offset, [PLOT_STUDS; 2]);
    StudCoverage {
        ground: caps.window(0, 0, 0),
        parts,
    }
}

// A house or template uses one 32×32 tile per layer. Larger sites only
// allocate tiles where parts actually make contact.
#[derive(Default)]
pub(super) struct Caps(BTreeMap<[i32; 3], [u32; 32]>);

// The footprint's origin relative to each tile it overlaps. A negative
// offset means the left or top edge is in the preceding tile.
fn tiles(x: i32, y: i32, z: i32, w: i32, d: i32) -> impl Iterator<Item = ([i32; 3], i32, i32)> {
    (z / 32..=(z + d - 1) / 32).flat_map(move |v| {
        (x / 32..=(x + w - 1) / 32).map(move |u| ([u, y, v], x - 32 * u, z - 32 * v))
    })
}

impl Caps {
    pub fn window(&self, x: i32, y: i32, z: i32) -> u64 {
        let mut bytes = [0; 8];
        for (tile, u, v) in tiles(x, y, z, 8, 8) {
            let Some(rows) = self.0.get(&tile) else {
                continue;
            };
            let dest = &mut bytes[(-v).max(0) as usize..];
            for (byte, row) in dest.iter_mut().zip(&rows[v.max(0) as usize..]) {
                *byte |= if u < 0 { row << -u } else { row >> u } as u8;
            }
        }
        u64::from_le_bytes(bytes)
    }
}

pub(super) fn contact_masks(
    parts: &[Placement],
    [ox, oz]: [i32; 2],
    [width, depth]: [i32; 2],
) -> (Caps, Vec<u64>) {
    let mut caps = Caps::default();
    let mut tops = vec![([0; 3], 0u64); parts.len()];
    for (part, top) in parts.iter().zip(&mut tops) {
        let [x, y, z] = part.at;
        let Ok(id) = BrickId::try_from(part.brick_id) else {
            continue;
        };
        let Ok(mut brick) = id.brick() else { continue };
        let [w, d] = Piece::new(part.at, brick).footprint();
        let (x, z) = (x.saturating_add(ox), z.saturating_add(oz));
        if x < 0 || z < 0 || x > width - w || z > depth - d {
            continue;
        }
        let finish = id.decode();
        let opaque = finish.opacity == 7 && finish.transmission == 0;
        brick.dimensions.include_bottom_pockets = false;
        let mut studs = 0u64;
        // A wide roof still covers studs beneath it. Its own studs stay
        // visible because the renderer only accepts an 8×8 hidden mask.
        let maskable = w <= 8 && d <= 8;
        for (tile, tx, tz) in tiles(x, y, z, w, d) {
            let rows = caps.0.entry(tile).or_default();
            for v in 0..brick.studs_z {
                for u in 0..brick.studs_x {
                    let (dx, dz) = brick.rotate_cell(i32::from(u), i32::from(v));
                    let (col, row) = (tx + dx, tz + dz);
                    if !(0..32).contains(&col) || !(0..32).contains(&row) {
                        continue;
                    }
                    if maskable && brick.has_stud(u, v) {
                        studs |= 1u64 << (dz * 8 + dx);
                    }
                    if opaque && brick.covers_stud(u, v) {
                        rows[row as usize] |= 1 << col;
                    }
                }
            }
        }
        if let Some(y) = y.checked_add(brick.height_layers()) {
            *top = ([x, y, z], studs);
        }
    }
    let hidden = tops
        .into_iter()
        .map(|([x, y, z], studs)| {
            if studs == 0 {
                return 0;
            }
            let covered = caps.window(x, y, z) & studs;
            if covered == studs {
                u64::MAX
            } else {
                covered
            }
        })
        .collect();
    (caps, hidden)
}

#[cfg(test)]
mod tests;
