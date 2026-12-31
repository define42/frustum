//! Largest-first rectangle packing for generated placements and terrain layers.
use crate::{biome::TILE, Placement};
use frustum_brick::{id::BrickId, Height, Shape};
use std::{cmp::Reverse, collections::BTreeMap};

const PLOT: usize = TILE as usize;
const CHUNK: usize = 64;

#[derive(Clone, Copy)]
struct Rect {
    x: usize,
    z: usize,
    w: usize,
    d: usize,
}

impl Rect {
    fn mask(self) -> u64 {
        ((1 << self.w) - 1) << self.x
    }

    fn rows(self) -> std::ops::Range<usize> {
        self.z..self.z + self.d
    }
}

// Edges that run through a whole input piece. A valid
// join may touch those edges inside its footprint but never on its border.
struct Seams<const N: usize> {
    x: [u64; N],
    z: [u64; N],
}

impl<const N: usize> Seams<N> {
    fn cuts(&self, r: Rect) -> bool {
        let mask = r.mask();
        let sides = mask ^ (mask << 1);
        let back = self.z.get(r.z + r.d).copied().unwrap_or(0);
        (self.z[r.z] | back) & mask != 0 || r.rows().any(|z| self.x[z] & sides != 0)
    }
}

// On a long run, prefer taking a rectangle from an end over stranding
// fragments on both sides, e.g. 1 + 1 + 7 + 1 becomes 2 + 8.
fn splits_run(rows: &[u64], r: Rect) -> bool {
    let mask = r.mask();
    (r.z != 0
        && rows[r.z - 1] & mask != 0
        && rows.get(r.z + r.d).is_some_and(|row| row & mask != 0))
        || (r.x != 0 && r.x + r.w < CHUNK && {
            let left = 1 << (r.x - 1);
            let right = 1 << (r.x + r.w);
            r.rows().any(|z| rows[z] & left != 0) && r.rows().any(|z| rows[z] & right != 0)
        })
}

// Every candidate is a strip of possible X positions for a fixed
// height, width and Z. Cell layers can start anywhere in a row. A
// whole-piece join must start at the corner of an existing placement.
struct Candidates {
    allowed: u64,
    z: usize,
    w: usize,
    d: usize,
}

fn pack<const N: usize>(
    cells: &mut [u64; N],
    candidates: impl IntoIterator<Item = Candidates>,
    mut emit: impl FnMut(Rect) -> bool,
) -> bool {
    for Candidates { allowed, z, w, d } in candidates {
        let mut starts = cells[z];
        if starts & allowed == 0 {
            continue;
        }
        for row in &cells[z + 1..z + d] {
            starts &= row;
        }
        // A start must cover w contiguous occupied cells in every row.
        let common = starts;
        for shift in 1..w {
            starts &= common >> shift;
        }
        starts &= allowed;
        while starts != 0 {
            let x = starts.trailing_zeros() as usize;
            let r = Rect { x, z, w, d };
            if !emit(r) {
                return false;
            }
            for row in r.rows() {
                cells[row] &= !r.mask();
            }
            starts &= !r.mask();
        }
    }
    true
}

/// Pack one layer of a 64×64 stud chunk, with one bit per 2×2 cell.
/// The callback receives X, Z, width and depth in cells. Returning false
/// stops the pass and returns false, e.g. to keep a cheaper original layout.
pub fn pack_cells(cells: [u32; CHUNK / 2], mut emit: impl FnMut(u8, u8, u8, u8) -> bool) -> bool {
    // At equal area prefer long runs, then width, increasing Z and X.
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
    let Some(first) = cells.iter().position(|&bits| bits != 0) else {
        return true;
    };
    let end = cells.iter().rposition(|&bits| bits != 0).unwrap() + 1;
    let candidates = SIZES.into_iter().flat_map(|(w, d)| {
        (first..(end + 1).saturating_sub(d)).map(move |z| Candidates {
            allowed: u64::MAX,
            z,
            w,
            d,
        })
    });
    pack(&mut cells.map(u64::from), candidates, |r| {
        emit(r.x as u8, r.z as u8, r.w as u8, r.d as u8)
    })
}

fn axis<const N: usize>(coord: i32, origin: i32) -> (i64, usize) {
    let relative = i64::from(coord) - i64::from(origin);
    (
        relative.div_euclid(N as i64),
        relative.rem_euclid(N as i64) as usize,
    )
}

/// Merge adjacent standard bricks or smooth tiles during world generation.
/// `origin` is a plot corner in the same X/Z coordinates as the placements.
/// Keep the northwest part's key and direction, and the order of surviving
/// placements. Use `protected` for moving parts such as individual door leaves.
pub fn merge_bricks(
    parts: &mut Vec<Placement>,
    origin: [i32; 2],
    protected: impl Fn(&Placement) -> bool,
) {
    merge::<PLOT>(parts, origin, protected);
}

/// Merge whole compatible bricks and tiles up to 8×8 across plot seams.
/// `origin` is a 64×64 chunk corner in the same X/Z studs as the placements.
/// No join crosses a chunk boundary. Unlike [merge_bricks], this assumes
/// stud coverage is computed per stud after the pass.
pub fn merge_chunk_bricks(
    parts: &mut Vec<Placement>,
    origin: [i32; 2],
    protected: impl Fn(&Placement) -> bool,
) {
    merge::<CHUNK>(parts, origin, protected);
}

fn merge<const N: usize>(
    parts: &mut Vec<Placement>,
    origin: [i32; 2],
    protected: impl Fn(&Placement) -> bool,
) {
    let mut groups = BTreeMap::new();
    let mut bottoms = BTreeMap::new();
    for (index, part) in parts.iter().enumerate() {
        let Ok(id) = BrickId::try_from(part.brick_id) else {
            continue;
        };
        let mut p = id.decode();
        let Ok(shape) = Shape::try_from(p.shape_type) else {
            continue;
        };
        let plain = matches!(shape, Shape::Brick | Shape::Tile);
        let roof = N == PLOT
            && p.height == Height::Full
            && matches!(
                shape,
                Shape::Slope | Shape::InnerCorner | Shape::ConvexCorner | Shape::RidgeTile
            );
        if !plain && !roof {
            continue;
        }
        let [x, y, z] = part.at;
        let (px, x) = axis::<N>(x, origin[0]);
        let (pz, z) = axis::<N>(z, origin[1]);
        let (mut w, mut d) = (p.studs_x as usize, p.studs_z as usize);
        if p.direction % 2 == 1 {
            std::mem::swap(&mut w, &mut d);
        }
        if w > PLOT || d > PLOT || x + w > N || z + d > N {
            continue;
        }
        let r = Rect { x, z, w, d };
        if N == PLOT && p.transmission == 0 && p.opacity == 7 {
            let rows = bottoms.entry((px, y, pz)).or_insert([0u64; PLOT]);
            for row in r.rows() {
                rows[row] |= r.mask();
            }
        }
        if !plain || protected(part) {
            continue;
        }

        // Normalize only the footprint and rotation. All finish fields,
        // colour, height and shape must match exactly.
        p.studs_x = 1;
        p.studs_z = 1;
        p.direction = 0;
        let design = BrickId::encode(p).unwrap().raw();
        groups
            .entry((px, y, pz, design))
            .or_insert_with(Vec::new)
            .push((index, r));
    }

    let mut removed = vec![false; parts.len()];
    for ((px, y, pz, design), group) in groups {
        if group.len() < 2 {
            continue;
        }
        let mut cover = None;
        if N == PLOT {
            let p = BrickId::try_from(design).unwrap().decode();
            let height = if p.height == Height::Full { 4 } else { 1 };
            if p.shape_type == Shape::Brick as u8 {
                cover = y
                    .checked_add(height)
                    .and_then(|top| bottoms.get(&(px, top, pz)));
            }
        }
        merge_group::<N>(&group, cover, parts, &mut removed);
    }
    let mut flags = removed.into_iter();
    parts.retain(|_| !flags.next().unwrap());
}

fn merge_group<const N: usize>(
    group: &[(usize, Rect)],
    cover: Option<&[u64; PLOT]>,
    parts: &mut [Placement],
    removed: &mut [bool],
) {
    let mut cells = [[0u64; N]; 2];
    let mut ends = [[0u64; N]; 2];
    let mut seams = Seams {
        x: [0; N],
        z: [0; N],
    };
    for &(_, r) in group {
        let mask = r.mask();
        // Keep fully covered template pieces separate from exposed pieces.
        let hidden = cover.is_some_and(|rows| r.rows().all(|z| rows[z] & mask == mask));
        ends[hidden as usize][r.z + r.d - 1] |= 1 << (r.x + r.w - 1);
        for z in r.rows() {
            if (cells[0][z] | cells[1][z]) & mask != 0 {
                return;
            }
            cells[hidden as usize][z] |= mask;
            seams.x[z] |= mask & !(1 << r.x);
            if z != r.z {
                seams.z[z] |= mask;
            }
        }
    }
    let mut anchors = [[[0u8; 2]; N]; N];
    let mut choices = Vec::new();
    for (sheet, ends) in cells.iter_mut().zip(ends) {
        // A whole join runs from an existing northwest corner to an
        // existing southeast corner within 8×8. Look up only those ends,
        // even in a dense chunk with thousands of small placements.
        for &(_, a) in group {
            if sheet[a.z] & (1 << a.x) == 0 {
                continue;
            }
            let rights = (0xff << a.x) & (u64::MAX << (a.x + a.w - 1));
            let first = a.z + a.d - 1;
            for (offset, row) in ends[first..N.min(a.z + PLOT)].iter().enumerate() {
                let mut corners = row & rights;
                while corners != 0 {
                    let x = corners.trailing_zeros() as usize;
                    corners &= corners - 1;
                    let (w, d) = (x + 1 - a.x, a.d + offset);
                    if w == a.w && d == a.d {
                        continue;
                    }
                    let r = Rect { w, d, ..a };
                    if !seams.cuts(r) {
                        // Keep the sort key compact and independent of input order.
                        let split = N == CHUNK && splits_run(sheet, r);
                        choices.push((
                            Reverse((w * d) as u8),
                            split,
                            a.z as u8,
                            a.x as u8,
                            w as u8,
                            d as u8,
                        ));
                    }
                }
            }
        }
        choices.sort_unstable();
        let candidates = choices.drain(..).map(|(_, _, z, x, w, d)| Candidates {
            allowed: 1 << x,
            z: z as usize,
            w: w as usize,
            d: d as usize,
        });
        pack(sheet, candidates, |r| {
            anchors[r.z][r.x] = [r.w as u8, r.d as u8];
            true
        });
    }
    for &(index, r) in group {
        let [mut w, mut d] = anchors[r.z][r.x];
        if w == 0 {
            // Untouched parts are still present on their original sheet.
            removed[index] = (cells[0][r.z] | cells[1][r.z]) & (1 << r.x) == 0;
        } else {
            let mut p = BrickId::try_from(parts[index].brick_id).unwrap().decode();
            if p.direction % 2 == 1 {
                std::mem::swap(&mut w, &mut d);
            }
            p.studs_x = w;
            p.studs_z = d;
            parts[index].brick_id = BrickId::encode(p).unwrap().raw();
        }
    }
}
