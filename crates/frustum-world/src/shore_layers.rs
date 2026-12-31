//! Pack each horizontal course separately. A short stack can share a brick
//! with a taller neighbour, including across plot edges within a chunk.
use crate::{chunk_of, Shore, World, PLOTS, PLOT_STUDS, STUDS};
use frustum_brick::{id::BrickId, Height};
use std::collections::BTreeMap;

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
    chunk: [i32; 2],
    plots: [Vec<ShoreBrick>; (PLOTS * PLOTS) as usize],
}

impl ShoreLayers {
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

fn pack(original: Vec<Rect>) -> Vec<Rect> {
    if original.len() < 2 {
        return original;
    }
    let mut cells = [0u32; SIDE];
    let mut exposed = [0u32; SIDE];
    let mut first = SIDE;
    let mut end = 0;
    for r in &original {
        let mask = ((1u32 << r.w) - 1) << r.x;
        first = first.min(r.z as usize);
        end = end.max((r.z + r.d) as usize);
        for row in r.z as usize..(r.z + r.d) as usize {
            cells[row] |= mask;
            if r.exposed {
                exposed[row] |= mask;
            }
        }
    }
    let mut packed = Vec::with_capacity(original.len());
    // Largest area first. At equal area prefer long runs, then width,
    // increasing Z and X. Taking long runs before short protrusions
    // prevents a single step in front of a row from splitting it.
    const SIZES: [(usize, usize); 16] = [
        (4, 4),
        (4, 3),
        (3, 4),
        (3, 3),
        (4, 2),
        (2, 4),
        (3, 2),
        (2, 3),
        (4, 1),
        (1, 4),
        (2, 2),
        (3, 1),
        (1, 3),
        (2, 1),
        (1, 2),
        (1, 1),
    ];
    for (w, d) in SIZES {
        for z in first..(end + 1).saturating_sub(d) {
            let mut starts = cells[z];
            if starts == 0 {
                continue;
            }
            for row in &cells[z + 1..z + d] {
                starts &= row;
            }
            // A start must contain w consecutive occupied cells in every row.
            let common = starts;
            for shift in 1..w {
                starts &= common >> shift;
            }
            while starts != 0 {
                let x = starts.trailing_zeros() as usize;
                let mask = ((1u32 << w) - 1) << x;
                let mut visible = false;
                let mut buried = 0;
                for row in z..z + d {
                    cells[row] &= !mask;
                    visible |= exposed[row] & mask != 0;
                    buried |= (((!exposed[row] & mask) >> x) as u16) << (4 * (row - z));
                }
                // A large rectangle can strand smaller fragments. Keep
                // the original partition if this course would cost more.
                if packed.len() == original.len() {
                    return original;
                }
                packed.push(Rect {
                    x: x as u8,
                    z: z as u8,
                    w: w as u8,
                    d: d as u8,
                    exposed: visible,
                    buried: if visible { buried } else { 0 },
                });
                starts &= !mask;
            }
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
        ShoreLayers { chunk, plots }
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
