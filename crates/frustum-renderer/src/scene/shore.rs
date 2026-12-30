//! Reconstruct one optical depth field from the physical columns in the
//! loaded window. Never infer a shoreline from an unloaded neighbour.
use super::{Bounds, Instance};
use std::{cell::OnceCell, collections::BTreeMap};

#[derive(Default)]
struct Plot {
    dry: u16,
    area: u32,
    volume: f32,
    packed_depths: OnceCell<f32>,
}

#[derive(Default)]
pub(super) struct Shore(BTreeMap<[i32; 2], Plot>);

// One bit per 2×2 cell, in four rows from the plot's northwest corner.
// The client sends merged ground and individual water cells or plots.
// Sample those cells before merging sheets. Leave other shapes unchanged.
fn footprint(at: [f32; 3], size: [f32; 3], dry: bool) -> Option<([i32; 2], u16)> {
    let [x, _, z] = at;
    let [width, _, depth] = size;
    if x % 2. != 0. || z % 2. != 0. {
        return None;
    }
    let [x, z] = [x, z].map(|n| n as i32);
    let pos = [x.div_euclid(8), z.div_euclid(8)];
    let (u, v) = (x.rem_euclid(8) / 2, z.rem_euclid(8) / 2);
    if width == 8. && depth == 8. && u == 0 && v == 0 {
        return Some((pos, u16::MAX));
    }
    if width == 2. && depth == 2. {
        return Some((pos, 1 << (4 * v + u)));
    }
    if !dry
        || ![width, depth]
            .iter()
            .all(|n| matches!(*n, 2. | 4. | 6. | 8.))
    {
        return None;
    }
    let (w, d) = (width as i32 / 2, depth as i32 / 2);
    if u + w > 4 || v + d > 4 {
        return None;
    }
    let row = ((1u16 << w) - 1) << u;
    let mut mask = 0;
    for r in v..v + d {
        mask |= row << (4 * r);
    }
    Some((pos, mask))
}

impl Shore {
    pub fn from_columns<'a>(columns: impl IntoIterator<Item = &'a Bounds>) -> Self {
        let mut shore = Self::default();
        for b in columns {
            // The solid under a water instance is already represented by
            // the water column. Counting it twice biases the edge depths.
            if b.max.y < 0. {
                continue;
            }
            let size = b.max - b.min;
            let dry = b.max.y > 0.;
            let Some((pos, mask)) = footprint(b.min.into(), size.into(), dry) else {
                continue;
            };
            let plot = shore.0.entry(pos).or_default();
            let area = mask.count_ones();
            plot.area += area;
            if dry {
                plot.dry |= mask;
            } else {
                plot.volume += size.y * area as f32;
            }
        }
        shore
    }

    fn corners(&self, [x, z]: [i32; 2]) -> f32 {
        // Each corner visits the same four plots in a fixed order on
        // both sides of a seam. Six bits cover the 54-Quad deepest bed.
        let mut depths = 0u32;
        for i in 0..4 {
            let (u, v) = (x + (i & 1), z + (i >> 1));
            let (mut volume, mut area) = (0., 0);
            for p in [[u - 1, v - 1], [u, v - 1], [u - 1, v], [u, v]] {
                if let Some(plot) = self.0.get(&p) {
                    volume += plot.volume;
                    area += plot.area;
                }
            }
            let depth = (3. * volume / area.max(1) as f32).round().clamp(0., 54.);
            depths |= (depth as u32) << (6 * i);
        }
        // Sea-level quads use the redundant Y offset as an exact 24-bit
        // payload. Keep it below the world's lowest possible physical Y.
        -64. - depths as f32
    }

    pub fn emit(&self, mut water: Instance, out: &mut Vec<Instance>) {
        let Some((pos, cells)) = footprint(water.offset, water.scale, false) else {
            out.push(water);
            return;
        };
        let [x, z] = pos;
        // All the 2×2 sheets on this plot share one set of four samples.
        let plot = &self.0[&pos];
        water.offset[1] = *plot.packed_depths.get_or_init(|| self.corners(pos));
        let dry = |p| self.0.get(&p).map_or(0, |col| col.dry);
        let local = plot.dry;
        let sides = [
            dry([x - 1, z]),
            dry([x + 1, z]),
            dry([x, z - 1]),
            dry([x, z + 1]),
        ];
        // An ordinary plot still costs two triangles. Only split its sheet
        // if a dry neighbour covers part of an edge, to localize the foam.
        if water.scale[0] == 8. {
            let edges = [0x8888, 0x1111, 0xf000, 0x000f];
            let mut mask = 0;
            let mut split = false;
            for (i, edge) in edges.into_iter().enumerate() {
                let covered = sides[i] & edge;
                if covered == edge {
                    mask |= 8 << i;
                } else if covered != 0 {
                    split = true;
                }
            }
            if !split {
                water.material += mask as f32;
                out.push(water);
                return;
            }
        }
        let cell = cells.trailing_zeros() as usize;
        let count = cells.count_ones() as usize;
        for index in cell..cell + count {
            let u = (index % 4) as i32;
            let v = (index / 4) as i32;
            let mut tile = water;
            tile.offset[0] = (x * 8 + u * 2) as f32;
            tile.offset[2] = (z * 8 + v * 2) as f32;
            tile.scale[0] = 2.;
            tile.scale[2] = 2.;
            for (i, (a, b)) in [(u - 1, v), (u + 1, v), (u, v - 1), (u, v + 1)]
                .into_iter()
                .enumerate()
            {
                let bits = if (0..4).contains(&a) && (0..4).contains(&b) {
                    local
                } else {
                    sides[i]
                };
                let bit = b.rem_euclid(4) * 4 + a.rem_euclid(4);
                if bits & (1 << bit) != 0 {
                    tile.material += (8 << i) as f32;
                }
            }
            out.push(tile);
        }
    }
}

/// Compact sea-level sheets within one culling batch, after sampling the
/// original columns and marking each bank. Keep the draw order of batches
/// containing a waterfall, raised spring or non-grid sheet.
pub(super) fn merge(sheets: &mut [Instance]) -> usize {
    let mut count = sheets.len();
    if count < 2
        || sheets
            .iter()
            .any(|s| s.offset[1] > -64. || s.material as u32 & 7 == 7)
    {
        return count;
    }

    // Merge rows, then equal-width runs down columns. A mask on the axis
    // of the join would move a foam edge. Matching side masks can extend
    // along the resulting strip without moving the bank.
    for (axis, mask) in [(0, 8 | 16), (2, 32 | 64)] {
        let cross = 2 - axis;
        sheets[..count].sort_unstable_by_key(|s| (s.offset[cross] as i32, s.offset[axis] as i32));
        let mut kept = 1;
        for i in 1..count {
            let next = sheets[i];
            let prev = &mut sheets[kept - 1];
            // Within a plot the shader interpolates the same packed corners
            // in plot coordinates, independent of the sheet size. Adjacent
            // plots share their edge samples, so equal packs across a plot
            // boundary imply zero slope along the join axis.
            if prev.offset[cross] == next.offset[cross]
                && prev.scale[cross] == next.scale[cross]
                && prev.offset[axis] + prev.scale[axis] == next.offset[axis]
                && prev.offset[1] == next.offset[1]
                && prev.paint == next.paint
                && prev.material == next.material
                && prev.material as u32 & mask == 0
            {
                prev.scale[axis] += next.scale[axis];
            } else {
                sheets[kept] = next;
                kept += 1;
            }
        }
        count = kept;
    }
    count
}

#[cfg(test)]
mod tests {
    use super::*;
    use glam::Vec3;

    fn column(x: i32, z: i32, w: i32, d: i32, top: f32) -> Bounds {
        Bounds {
            min: Vec3::new(x as f32, -4., z as f32),
            max: Vec3::new((x + w) as f32, top, (z + d) as f32),
        }
    }

    #[test]
    fn merged_bank_matches_individual_cells_in_every_position() {
        for w in 1..=4 {
            for d in 1..=4 {
                for u in 0..=4 - w {
                    for v in 0..=4 - d {
                        let (x, z) = (-8 + u * 2, -16 + v * 2);
                        let merged = Shore::from_columns(&[column(x, z, 2 * w, 2 * d, 1.)]);
                        let mut cells = Vec::new();
                        for row in 0..d {
                            for col in 0..w {
                                cells.push(column(x + 2 * col, z + 2 * row, 2, 2, 1.));
                            }
                        }
                        let split = Shore::from_columns(&cells);
                        let plot = &merged.0[&[-1, -2]];
                        assert_eq!(plot.area, (w * d) as u32);
                        assert_eq!(plot.dry, split.0[&[-1, -2]].dry);
                    }
                }
            }
        }
    }

    #[test]
    fn merged_bank_preserves_local_and_cross_plot_foam_and_depth() {
        // A 6×4 bank reaches the east edge of the negative plot, covering
        // only its middle two rows. All remaining cells have four studs of water.
        let mut columns = vec![column(-6, -6, 6, 4, 1.), column(0, -8, 8, 8, 0.)];
        for x in (-8..0).step_by(2) {
            for z in (-8..0).step_by(2) {
                if x == -8 || z == -8 || z == -2 {
                    columns.push(column(x, z, 2, 2, 0.));
                }
            }
        }
        let shore = Shore::from_columns(&columns);
        let plot = &shore.0[&[-1, -1]];
        assert_eq!((plot.dry, plot.area, plot.volume), (0x0ee0, 16, 40.));
        let sheet = |x, z, side| Instance {
            offset: [x, -4., z],
            scale: [side, 4., side],
            material: 5.,
            ..Instance::IDENTITY
        };
        let mut out = Vec::new();
        shore.emit(sheet(-8., -6., 2.), &mut out);
        assert_eq!(out[0].material, 5. + 16.); // east
        let packed = (-out[0].offset[1] - 64.) as u32;
        // 10 wet cells out of 16 on the west, 26 out of 32 on the east.
        assert_eq!(packed, 8 | (10 << 6) | (8 << 12) | (10 << 18));
        out.clear();
        shore.emit(sheet(0., -8., 8.), &mut out);
        assert_eq!(out.len(), 16);
        for tile in out {
            let [x, _, z] = tile.offset;
            let west = x == 0. && (z == -6. || z == -4.);
            assert_eq!(tile.material, if west { 5. + 8. } else { 5. });
        }
    }
}
