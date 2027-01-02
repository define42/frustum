//! Recut matching courses by sweeping bands in both directions. The
//! original whole-piece layout wins ties, including at a chunk edge.
use super::{merge_group, BrickId, Placement, Rect, CHUNK, PLOT};

type Rows = [u64; CHUNK];

fn transpose<const N: usize>(input: &[u64; N]) -> [u64; N] {
    let mut out = [0; N];
    for (z, &row) in input.iter().enumerate() {
        let mut bits = row;
        while bits != 0 {
            out[bits.trailing_zeros() as usize] |= 1 << z;
            bits &= bits - 1;
        }
    }
    out
}

// Group adjacent columns that start and end together. Buildings cut at
// band boundaries. Shorelines can take a full strip from any starting row.
fn strips<const MAX: usize>(
    rows: &mut [u64],
    band: std::ops::Range<usize>,
    turned: bool,
    mut emit: impl FnMut(Rect) -> bool,
) -> bool {
    let boundary = band.end;
    for z in band {
        let high = (z + MAX).min(boundary);
        while rows[z] != 0 {
            let shift = rows[z].leading_zeros();
            let bit = (1u64 << 63) >> shift;
            let mut end = z + 1;
            let mut same = rows[z];
            while end < high && rows[end] & bit != 0 {
                same &= rows[end];
                end += 1;
            }
            if end < high {
                same &= !rows[end];
            }
            let w = ((same << shift).leading_ones() as usize).min(MAX);
            let x = u64::BITS as usize - shift as usize - w;
            let d = end - z;
            let r = Rect { x, z, w, d };
            for row in &mut rows[z..end] {
                *row &= !r.mask();
            }
            let piece = if turned {
                Rect {
                    x: z,
                    z: x,
                    w: d,
                    d: w,
                }
            } else {
                r
            };
            if !emit(piece) {
                return false;
            }
        }
    }
    true
}

/// Sweep a layer of 2×2 stud cells in strips up to four cells long.
/// With `turned`, sweep along X instead of Z. Output coordinates always
/// use the original axes. Returning false from the callback stops the scan.
pub fn sweep_cells(
    cells: [u32; CHUNK / 2],
    turned: bool,
    mut emit: impl FnMut(u8, u8, u8, u8) -> bool,
) -> bool {
    let mut rows = cells.map(u64::from);
    if turned {
        rows = transpose(&rows);
    }
    strips::<{ PLOT / 2 }>(&mut rows, 0..CHUNK / 2, turned, |r| {
        emit(r.x as u8, r.z as u8, r.w as u8, r.d as u8)
    })
}

// In each band take contiguous columns with the same vertical extent.
// This can turn 4+8+4 into 8+8, and wrap a corner by moving one stud from
// the end of a nine-stud run into a shorter perpendicular wall.
fn sweep(mut rows: Rows, turned: bool, from_end: bool, limit: usize, out: &mut Vec<Rect>) {
    out.clear();
    let first = rows.iter().position(|&r| r != 0).unwrap();
    let last = rows.iter().rposition(|&r| r != 0).unwrap() + 1;
    let mut low = first;
    while low < last {
        let high = if from_end {
            last - (last - low - 1) / PLOT * PLOT
        } else {
            (low + PLOT).min(last)
        };
        if !strips::<PLOT>(&mut rows, low..high, turned, |r| {
            out.push(r);
            out.len() < limit
        }) {
            return;
        }
        low = high;
    }
}

pub(super) fn improve(
    group: &[(usize, Rect)],
    parts: &mut [Placement],
    removed: &mut [bool],
    deck: Option<&Rows>,
) {
    let mut source = Vec::new();
    let mut rows = [0; CHUNK];
    let mut area = 0;
    for &(i, mut r) in group {
        if removed[i] {
            continue;
        }
        // Whole joins keep their minimum corner but may have grown.
        let id = BrickId::try_from(parts[i].brick_id).unwrap().decode();
        (r.w, r.d) = (id.studs_x as usize, id.studs_z as usize);
        if id.direction % 2 != 0 {
            std::mem::swap(&mut r.w, &mut r.d);
        }
        for z in r.rows() {
            if rows[z] & r.mask() != 0 {
                return;
            }
            rows[z] |= r.mask();
        }
        area += r.w * r.d;
        source.push((i, r));
    }
    let lower = area.div_ceil(PLOT * PLOT).max(2);
    if source.len() <= lower {
        return;
    }
    let mut limit = source.len();
    let mut best = Vec::new();
    let mut trial = Vec::with_capacity(limit);
    'axes: for turned in [false, true] {
        let input = if turned { transpose(&rows) } else { rows };
        for from_end in [true, false] {
            sweep(input, turned, from_end, limit, &mut trial);
            if trial.len() < limit
                && deck.is_none_or(|below| {
                    trial
                        .iter()
                        .all(|r| r.rows().any(|z| below[z] & r.mask() != 0))
                })
            {
                limit = trial.len();
                std::mem::swap(&mut best, &mut trial);
                if limit == lower {
                    break 'axes;
                }
            }
        }
    }
    if best.is_empty() {
        return;
    }

    // Reuse a unique source key for each piece. Prefer existing anchors
    // and assign the remaining keys in spatial order, independent of input.
    source.sort_unstable_by_key(|(_, r)| (r.z, r.x));
    best.sort_unstable_by_key(|r| (r.z, r.x));
    let mut spare = Vec::new();
    let mut slots = vec![None; best.len()];
    for (i, old) in source {
        if let Ok(j) = best.binary_search_by_key(&(old.z, old.x), |r| (r.z, r.x)) {
            slots[j] = Some((i, old));
        } else {
            spare.push((i, old));
        }
    }
    let mut recut = Vec::with_capacity(best.len());
    for (r, slot) in best.into_iter().zip(slots) {
        let (i, old) = slot.unwrap_or_else(|| spare.pop().unwrap());
        let p = &mut parts[i];
        p.at[0] += r.x as i32 - old.x as i32;
        p.at[2] += r.z as i32 - old.z as i32;
        let mut id = BrickId::try_from(p.brick_id).unwrap().decode();
        (id.studs_x, id.studs_z) = (r.w as u8, r.d as u8);
        if id.direction % 2 != 0 {
            std::mem::swap(&mut id.studs_x, &mut id.studs_z);
        }
        p.brick_id = BrickId::encode(id).unwrap().raw();
        recut.push((i, r));
    }
    for (i, _) in spare {
        removed[i] = true;
    }
    // A band boundary can now separate two short runs. Close those
    // seams too, so another pass over this course cannot save more.
    if recut.len() > lower {
        merge_group::<CHUNK>(&recut, None, parts, removed);
    }
}
