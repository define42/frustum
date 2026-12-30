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

fn footprint(at: [f32; 3], size: [f32; 3]) -> Option<([i32; 2], usize)> {
    let [x, _, z] = at;
    let side = size[0];
    if side != size[2] || (side != 8. && side != 2.) || x % side != 0. || z % side != 0. {
        return None;
    }
    let [u, v] = [x, z].map(|n| n as i32);
    let cell = (v.rem_euclid(8) * 2 + u.rem_euclid(8) / 2) as usize;
    Some(([u.div_euclid(8), v.div_euclid(8)], cell))
}

impl Shore {
    pub fn from_columns(columns: &[Bounds]) -> Self {
        let mut shore = Self::default();
        for b in columns {
            // The solid under a water instance is already represented by
            // the water column. Counting it twice biases the edge depths.
            if b.max.y < 0. {
                continue;
            }
            let size = b.max - b.min;
            let Some((pos, cell)) = footprint(b.min.into(), size.into()) else {
                continue;
            };
            let plot = shore.0.entry(pos).or_default();
            let area = if size.x == 8. { 16 } else { 1 };
            plot.area += area;
            if b.max.y > 0. {
                plot.dry |= if area == 16 { u16::MAX } else { 1 << cell };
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
        let Some((pos, cell)) = footprint(water.offset, water.scale) else {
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
        let count = if water.scale[0] == 8. { 16 } else { 1 };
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
