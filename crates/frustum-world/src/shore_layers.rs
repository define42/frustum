//! Pack each horizontal course separately. A short stack can share a brick
//! with a taller neighbour, including across plot edges within a chunk.
use crate::{chunk_of, Shore, World, PLOTS, PLOT_STUDS, STUDS};
use frustum_brick::{architecture::Piece, id::BrickId, Height};
use frustum_content::{join_cells, pack_cells, sweep_cells};
use std::{
    collections::BTreeMap,
    sync::{Arc, Mutex},
};

pub(super) type ShoreProfiles = Arc<[crate::TerrainColumn; 16]>;

#[derive(Debug)]
pub(super) struct Contacts {
    pub bricks: Vec<crate::WorldBrickId>,
    pub profiles: BTreeMap<[i32; 2], ShoreProfiles>,
}

// Collision and aiming need the same packed courses many times per tick.
// Keep immutable lists local to one world, bounded even during long walks.
#[derive(Debug, Default)]
pub(super) struct ContactCache(Mutex<BTreeMap<[i32; 2], Arc<Contacts>>>);

impl Clone for ContactCache {
    fn clone(&self) -> Self {
        Self::default()
    }
}

impl World {
    pub(super) fn shore_contacts(&self, chunk: [i32; 2]) -> Arc<Contacts> {
        let mut cache = self.shore_cache.0.lock().unwrap();
        if let Some(ids) = cache.get(&chunk) {
            return ids.clone();
        }
        if cache.len() >= 64 {
            cache.pop_first();
        }
        let layout = self.chunk_columns(chunk).expect("validated shoreline");
        let ids = Arc::new(Contacts {
            bricks: layout.layers.bricks().collect(),
            profiles: layout
                .columns
                .into_iter()
                .filter_map(|(plot, col, _)| col.shore_profiles.map(|cells| (plot, cells)))
                .collect(),
        });
        cache.insert(chunk, ids.clone());
        ids
    }

    pub(super) fn invalidate_shore(&mut self, chunk: [i32; 2]) {
        self.shore_cache.0.get_mut().unwrap().remove(&chunk);
    }
}

/// One physical brick above a detailed shore's shared foundation.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct ShoreBrick {
    pub brick_id: u64,
    /// Minimum X/Z in studs relative to the owning plot, bottom Y in absolute Quads.
    pub at: [i32; 3],
    /// At least one cell has no brick above it.
    pub exposed: bool,
    /// Covered studs on a partially exposed deck, in rotated 8×8 rows.
    pub hidden_studs: u64,
}

/// Independent layout for a chunk. A spanning brick belongs to the plot
/// containing its minimum corner. No placement extends into another chunk.
pub struct ShoreLayers {
    pub(super) modified: bool,
    chunk: [i32; 2],
    plots: [Vec<ShoreBrick>; (PLOTS * PLOTS) as usize],
}

impl ShoreLayers {
    pub(super) fn apply_removals(
        &mut self,
        world: &World,
        columns: &mut [([i32; 2], crate::Column<'_>, u64)],
    ) {
        if !world.removed_in(self.chunk, STUDS) {
            return;
        }
        let origin = self.chunk.map(|v| v * PLOTS);
        for (i, pieces) in self.plots.iter_mut().enumerate() {
            let plot = [origin[0] + i as i32 % PLOTS, origin[1] + i as i32 / PLOTS];
            pieces.retain(|b| {
                let id = crate::WorldBrickId::at(plot, b.at, b.brick_id);
                if !world.is_removed(id) {
                    return true;
                }
                // Only exact matches in this generated layout may cut terrain.
                // A rotated course can cross both plot axes within its chunk.
                let brick = BrickId::try_from(id.brick_id).unwrap().brick().unwrap();
                let [w, d] = Piece::new([0; 3], brick).footprint().map(i32::from);
                let bottom = id.y as u16;
                let gap = crate::Span {
                    bottom,
                    top: bottom + brick.height_layers() as u16,
                };
                let [x, z] = [id.x, id.z].map(|n| n.rem_euclid(i64::from(STUDS)) as i32);
                for v in (z..z + d).step_by(2) {
                    for u in (x..x + w).step_by(2) {
                        let col =
                            &mut columns[(v / PLOT_STUDS * PLOTS + u / PLOT_STUDS) as usize].1;
                        if col.shore_profiles.is_none() {
                            col.shore_profiles = Some(Arc::new(std::array::from_fn(|i| {
                                col.terrain_at([(i % 4) as i32 * 2, (i / 4) as i32 * 2])
                                    .into_owned()
                            })));
                        }
                        let cells = Arc::make_mut(col.shore_profiles.as_mut().unwrap());
                        cells[(v % 8 / 2 * 4 + u % 8 / 2) as usize]
                            .cavities
                            .push(gap);
                    }
                }
                self.modified = true;
                false
            });
        }
        // Removing a feature on dry land must not alter neighbouring banks.
        if self.modified {
            for (_, col, _) in columns {
                if let Some(cells) = &mut col.shore_profiles {
                    for cell in Arc::make_mut(cells) {
                        cell.merge_cuts();
                    }
                }
            }
            for piece in self.plots.iter_mut().flatten() {
                piece.hidden_studs = 0;
                piece.exposed = true;
            }
        }
    }

    pub(super) fn bricks(&self) -> impl Iterator<Item = crate::WorldBrickId> + '_ {
        let origin = self.chunk.map(|v| v * PLOTS);
        self.plots.iter().enumerate().flat_map(move |(i, pieces)| {
            let plot = [origin[0] + i as i32 % PLOTS, origin[1] + i as i32 / PLOTS];
            pieces
                .iter()
                .map(move |b| crate::WorldBrickId::at(plot, b.at, b.brick_id))
        })
    }

    /// Physical courses in increasing Y, excluding the 8×8 support.
    /// The argument is an absolute plot coordinate.
    pub fn owned(&self, plot: [i32; 2]) -> &[ShoreBrick] {
        if chunk_of(plot) != self.chunk {
            return &[];
        }
        let [x, z] = plot.map(|p| p.rem_euclid(PLOTS));
        &self.plots[(z * PLOTS + x) as usize]
    }
}

impl World {
    /// Reconstruct the physical shoreline pieces for one independently loaded chunk.
    pub fn shore_layers(&self, chunk: [i32; 2]) -> Result<ShoreLayers, String> {
        Ok(self.chunk_columns(chunk)?.layers)
    }
}

// One bit per 2×2 stud cell, with one u32 per row of a 64×64 stud chunk.
const SIDE: usize = STUDS as usize / 2;
const _: () = assert!(SIDE == u32::BITS as usize);

// Coordinates and extents here are in 2×2 cells, relative to the chunk.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
struct Rect {
    x: u8,
    z: u8,
    w: u8,
    d: u8,
    exposed: bool,
    // Bits for buried 2×2 cells, four cells per row after packing.
    buried: u16,
}

impl Rect {
    fn hidden_studs(self) -> u64 {
        let mut cells = self.buried;
        let mut hidden = 0;
        while cells != 0 {
            let i = cells.trailing_zeros();
            hidden |= 0x303u64 << (16 * (i / 4) + 2 * (i % 4));
            cells &= cells - 1;
        }
        hidden
    }
}

fn pack(mut original: Vec<Rect>) -> Vec<Rect> {
    if original.len() < 2 {
        return original;
    }
    let mut cells = [0u32; SIDE];
    let mut exposed = [0u32; SIDE];
    for r in &original {
        let mask = ((1u32 << r.w) - 1) << r.x;
        for row in r.z as usize..(r.z + r.d) as usize {
            cells[row] |= mask;
            if r.exposed {
                exposed[row] |= mask;
            }
        }
    }
    let limit = original.len();
    let mut packed = Vec::with_capacity(limit);
    let emit = |packed: &mut Vec<Rect>, x: u8, z: u8, w: u8, d: u8| {
        if packed.len() == limit {
            return false;
        }
        let mask = ((1u32 << w) - 1) << x;
        let mut visible = false;
        let mut buried = 0;
        for row in z..z + d {
            let top = exposed[row as usize] & mask;
            visible |= top != 0;
            buried |= (((mask ^ top) >> x) as u16) << (4 * (row - z));
        }
        packed.push(Rect {
            x,
            z,
            w,
            d,
            exposed: visible,
            buried: if visible { buried } else { 0 },
        });
        true
    };
    if !pack_cells(cells, |x, z, w, d| emit(&mut packed, x, z, w, d)) {
        // Greedy packing can strand fragments. Keep safe joins elsewhere
        // by trying again without cutting any input piece.
        packed.clear();
        let pieces = original.iter().map(|r| [r.x, r.z, r.w, r.d]);
        if !join_cells(pieces, |x, z, w, d| emit(&mut packed, x, z, w, d)) || packed.len() == limit
        {
            std::mem::swap(&mut packed, &mut original);
        }
    }

    // A wide plate across a step can leave a small piece on each end.
    // Reuse the input buffer for trials. Stop before emitting a tie so
    // a different seam alone never replaces the large-plate layout.
    let mut trial = original;
    for turned in [false, true] {
        if packed.len() <= 2 {
            break;
        }
        trial.clear();
        if sweep_cells(cells, turned, |x, z, w, d| {
            trial.len() + 1 < packed.len() && emit(&mut trial, x, z, w, d)
        }) {
            std::mem::swap(&mut packed, &mut trial);
        }
    }
    packed
}

/// Each key fixes bottom Y, body height, paint, direction and every finish
/// field. Normalize the footprint to 2×2 before comparing design IDs.
#[derive(Default)]
pub(super) struct Builder(BTreeMap<(i32, u64), Vec<Rect>>);

impl Builder {
    pub(super) fn add(
        &mut self,
        plot: [i32; 2],
        shore: Shore,
        land: Option<u64>,
    ) -> Result<(), String> {
        let [x, z] = plot.map(|p| (p.rem_euclid(PLOTS) * PLOT_STUDS / 2) as u8);
        let base = shore.base();
        let dry = Shore::dry_design(land)?;
        for (i, [w, d]) in shore.rectangles() {
            let top = shore.heights[i];
            let mut design = Shore::cell_design(dry, top);
            let mut y = base;
            while y < top {
                let full = top - y >= 4;
                design.height = if full { Height::Full } else { Height::Quad };
                let id = BrickId::encode(design).map_err(|e| e.to_string())?.raw();
                let next = y + if full { 4 } else { 1 };
                self.0.entry((y, id)).or_default().push(Rect {
                    x: x + (i % 4) as u8,
                    z: z + (i / 4) as u8,
                    w: w / 2,
                    d: d / 2,
                    exposed: next == top,
                    buried: 0,
                });
                y = next;
            }
        }
        Ok(())
    }

    /// The distant page header includes hidden pieces but needs no design IDs.
    pub(super) fn count(self) -> u32 {
        self.0
            .into_values()
            .map(|sheet| pack(sheet).len() as u32)
            .sum()
    }

    pub(super) fn finish(self, chunk: [i32; 2]) -> ShoreLayers {
        let mut plots = std::array::from_fn(|_| Vec::new());
        for ((y, id), sheet) in self.0 {
            let mut design = BrickId::try_from(id).expect("encoded shore cell").decode();
            for r in pack(sheet) {
                let [u, v] = [r.x, r.z].map(|n| 2 * i32::from(n));
                let [w, d] = [2 * r.w, 2 * r.d];
                let owner = v / PLOT_STUDS * PLOTS + u / PLOT_STUDS;
                [design.studs_x, design.studs_z] = if design.direction % 2 == 0 {
                    [w, d]
                } else {
                    [d, w]
                };
                let brick_id = BrickId::encode(design)
                    .expect("2 to 8 stud rectangular brick")
                    .raw();
                plots[owner as usize].push(ShoreBrick {
                    brick_id,
                    at: [u % PLOT_STUDS, y, v % PLOT_STUDS],
                    exposed: r.exposed,
                    // Each cell's stack has one finish, including the
                    // courses above the current piece.
                    hidden_studs: if design.opacity == 7 && design.transmission == 0 {
                        r.hidden_studs()
                    } else {
                        0
                    },
                });
            }
        }
        ShoreLayers {
            chunk,
            plots,
            modified: false,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rect(x: u8, z: u8, w: u8, d: u8) -> Rect {
        Rect {
            x,
            z,
            w,
            d,
            exposed: true,
            buried: 0,
        }
    }

    #[test]
    fn avoid_stranding_both_ends_of_a_strip() {
        // Taking a 6×4 plate in the middle leaves two isolated corner cells.
        let original = vec![rect(2, 0, 1, 4), rect(0, 1, 2, 2)];
        assert_eq!(pack(original.clone()), original);
    }

    #[test]
    fn recut_a_stepped_shore_in_both_directions_without_exposing_buried_studs() {
        // A 6×4 plate with a 2×2 at either end of its right edge.
        // Shift the seam to make a 2×8 and a 4×4 at the far chunk corner.
        let middle = Rect {
            exposed: false,
            ..rect(29, 29, 3, 2)
        };
        let input = [middle, rect(31, 28, 1, 1), rect(31, 31, 1, 1)];
        let strip = Rect {
            buried: 0x0110,
            ..rect(31, 28, 1, 4)
        };
        let square = Rect { w: 2, ..middle };
        assert_eq!(pack(input.to_vec()), [strip, square]);

        let transpose = |r: Rect| Rect {
            x: r.z,
            z: r.x,
            w: r.d,
            d: r.w,
            ..r
        };
        let turned = Rect {
            buried: 0b0110,
            ..transpose(strip)
        };
        assert_eq!(pack(input.map(transpose).to_vec()), [turned, square]);
    }

    #[test]
    fn keep_the_longer_plate_when_strips_would_only_move_a_seam() {
        let island = rect(10, 10, 1, 1);
        let input = vec![rect(1, 0, 3, 1), rect(0, 0, 1, 3), island];
        assert_eq!(pack(input), [rect(0, 0, 4, 1), rect(0, 1, 1, 2), island]);
    }

    #[test]
    fn merge_partially_covered_run_at_the_far_chunk_edge() {
        let hidden = Rect {
            exposed: false,
            ..rect(28, 31, 2, 1)
        };
        let run = pack(vec![hidden, rect(30, 31, 2, 1)]);
        assert_eq!(
            run,
            [Rect {
                buried: 3,
                ..rect(28, 31, 4, 1)
            }]
        );
        assert_eq!(run[0].hidden_studs(), 0x0f0f);
    }
}
