//! Mesh one independently drawable chunk. Keep its outer walls intact so
//! switching a neighbor to the skyline or the detailed scene cannot open gaps.
//! All geometry stays on the integer stud / Quad grid until the vertex shader.

use crate::STUDS;

const AIR: u32 = u32::MAX;
const POSITIVE: u32 = 1 << 31;

pub(super) struct Block {
    pub at: [i32; 3],
    pub size: [i32; 3],
    pub color: u32,
    pub material: u8,
}

impl Block {
    fn end(&self, axis: usize) -> i32 {
        self.at[axis] + self.size[axis]
    }

    pub fn fits(&self) -> bool {
        // Leave overhanging architecture and unusually tall custom templates
        // as regular instances, with their original placement ownership.
        self.at[1] >= i32::from(i16::MIN)
            && self.end(1) <= i32::from(i16::MAX)
            && [0, 2]
                .into_iter()
                .all(|i| self.at[i] % STUDS + self.size[i] <= STUDS)
    }
}

/// Merge only cells with the same paint, material and outward normal.
/// Return false for a poor reduction or a large scratch grid. The caller
/// discards any partially emitted faces and retains the original instances.
pub(super) fn mesh(blocks: &[Block], owner: u8, faces: &mut Vec<u8>) -> bool {
    if blocks.is_empty() {
        return true;
    }
    // Compress coordinates at block boundaries. A flat chunk normally has
    // just 8 × 1 × 8 cells, regardless of how deep the ground is.
    let coords: [Vec<i32>; 3] = std::array::from_fn(|axis| {
        let mut edges = Vec::with_capacity(2 * blocks.len());
        for b in blocks {
            edges.extend([b.at[axis], b.end(axis)]);
        }
        edges.sort_unstable();
        edges.dedup();
        edges
    });
    let dim = coords.each_ref().map(|c| c.len() - 1);
    // One air cell on all sides lets the same sweep handle exterior faces.
    let [x, y, z] = dim.map(|n| n + 2);
    let stride = [1, x, x * y];
    if x * y * z > 256 * 1024 {
        return false;
    }
    let mut grid = vec![AIR; x * y * z];
    let start = stride.iter().sum::<usize>();
    for b in blocks {
        let [xs, ys, zs] = std::array::from_fn(|axis| {
            let edges = &coords[axis];
            edges.binary_search(&b.at[axis]).unwrap()..edges.binary_search(&b.end(axis)).unwrap()
        });
        let paint = b.color | (u32::from(b.material) << 24);
        for k in zs {
            for j in ys.clone() {
                let base = start + j * stride[1] + k * stride[2];
                grid[base + xs.start..base + xs.end].fill(paint);
            }
        }
    }

    // Require at least a third fewer triangles than six-sided boxes.
    // Sparse decorations can otherwise turn into six records per instance.
    let limit = faces.len() + blocks.len() * 4 * 16;
    let mut mask = Vec::new();
    for axis in 0..3 {
        let u = (axis + 1) % 3;
        let v = (axis + 2) % 3;
        let (w, h) = (dim[u], dim[v]);
        mask.resize(w * h, AIR);
        for (i, &plane) in coords[axis].iter().enumerate() {
            let base = start + i * stride[axis];
            let mut exposed = false;
            for (row, line) in mask.chunks_exact_mut(w).enumerate() {
                let mut p = base + row * stride[v];
                for cell in line {
                    let (back, front) = (grid[p - stride[axis]], grid[p]);
                    p += stride[u];
                    if (back == AIR) != (front == AIR) {
                        *cell = if back == AIR { front } else { back | POSITIVE };
                        exposed = true;
                    }
                }
            }
            if !exposed {
                continue;
            }

            // Consume each exposed patch once, expanding across rows first
            // and then down through matching runs. Consumed cells reset to air.
            for index in 0..mask.len() {
                let paint = mask[index];
                if paint == AIR {
                    continue;
                }
                let (a, b) = (index % w, index / w);
                let mut right = a + 1;
                while right < w && mask[b * w + right] == paint {
                    right += 1;
                }
                let mut bottom = b + 1;
                while bottom < h
                    && mask[bottom * w + a..bottom * w + right]
                        .iter()
                        .all(|&m| m == paint)
                {
                    bottom += 1;
                }
                for row in b..bottom {
                    mask[row * w + a..row * w + right].fill(AIR);
                }

                if faces.len() + 16 > limit {
                    return false;
                }
                let mut point = [0; 3];
                point[axis] = plane;
                point[u] = coords[u][a];
                point[v] = coords[v][b];
                let normal = 2 * axis as u8 + u8::from(paint & POSITIVE != 0);
                for n in point {
                    faces.extend((n as i16).to_le_bytes());
                }
                faces.extend([owner * 8 + normal, 0]);
                faces.extend(((coords[u][right] - point[u]) as u16).to_le_bytes());
                faces.extend(((coords[v][bottom] - point[v]) as u16).to_le_bytes());
                let [material, r, g, b] = (paint & !POSITIVE).to_be_bytes();
                faces.extend([r, g, b, material]);
            }
        }
    }
    true
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::BTreeMap;

    type Surface = BTreeMap<([i32; 3], u8), u32>;

    fn cell(at: [i32; 3]) -> Block {
        Block {
            at,
            size: [1, 1, 1],
            color: 0x203040,
            material: 0,
        }
    }

    // Independent reference: step one unit in each direction and keep
    // exactly the sides that have no occupied neighbor.
    fn exterior(blocks: &[Block]) -> Surface {
        let mut volume = BTreeMap::new();
        for b in blocks {
            for x in b.at[0]..b.end(0) {
                for y in b.at[1]..b.end(1) {
                    for z in b.at[2]..b.end(2) {
                        volume.insert([x, y, z], b.color | u32::from(b.material) << 24);
                    }
                }
            }
        }
        let mut sides = Surface::new();
        for (&at, &paint) in &volume {
            for face in 0..6 {
                let mut other = at;
                let axis = face / 2;
                other[axis] += if face % 2 == 0 { -1 } else { 1 };
                if !volume.contains_key(&other) {
                    let mut corner = at;
                    corner[axis] = at[axis].max(other[axis]);
                    sides.insert((corner, face as u8), paint);
                }
            }
        }
        sides
    }

    fn unpack(bytes: &[u8]) -> Surface {
        let mut sides = Surface::new();
        for row in bytes.as_chunks::<16>().0 {
            let word = |i| u16::from_le_bytes([row[i], row[i + 1]]);
            let corner = [0, 2, 4].map(|i| i32::from(word(i) as i16));
            assert_eq!(word(6) >> 3, 0);
            let face = row[6] & 7;
            let axis = face as usize / 2;
            let paint = u32::from_be_bytes([row[15], row[12], row[13], row[14]]);
            for u in 0..word(8) {
                for v in 0..word(10) {
                    let mut at = corner;
                    at[(axis + 1) % 3] += i32::from(u);
                    at[(axis + 2) % 3] += i32::from(v);
                    assert!(sides.insert((at, face), paint).is_none());
                }
            }
        }
        sides
    }

    #[test]
    fn solid_wall_becomes_six_faces() {
        let blocks: Vec<_> = (0..8)
            .flat_map(|x| (0..5).map(move |y| cell([x, y, 0])))
            .collect();
        let mut faces = Vec::new();
        assert!(mesh(&blocks, 0, &mut faces));
        assert_eq!(faces.len(), 6 * 16);
        assert_eq!(unpack(&faces), exterior(&blocks));
    }

    #[test]
    fn partial_contacts_holes_paint_and_material_boundaries_match_unit_grid() {
        let mut blocks = Vec::new();
        for x in 0..10 {
            for y in 0..7 {
                // A doorway reaches the floor. A separate window has a sill.
                if (y < 5 && (1..4).contains(&x)) || ((2..5).contains(&y) && (6..9).contains(&x)) {
                    continue;
                }
                blocks.push(Block {
                    color: if y == 5 { 0 } else { 0x203040 },
                    ..cell([x, y, 3])
                });
            }
        }
        for x in [0, 5] {
            blocks.push(Block {
                size: [5, 1, 8],
                material: if x == 0 { 1 } else { 2 },
                ..cell([x, -1, 0])
            });
        }
        blocks.push(Block {
            size: [3, 2, 2],
            color: 0xffffff,
            ..cell([4, 0, 4])
        });
        let mut faces = Vec::new();
        assert!(mesh(&blocks, 0, &mut faces));
        assert_eq!(unpack(&faces), exterior(&blocks));
    }

    #[test]
    fn sparse_or_unrepresentable_geometry_stays_instanced() {
        assert!(!mesh(&[cell([0, 0, 0])], 0, &mut Vec::new()));
        assert!(!Block {
            size: [2, 1, 1],
            ..cell([63, 0, 0])
        }
        .fits());
        assert!(!cell([0, 32767, 0]).fits());
        assert!(cell([255, 32766, 255]).fits());
        let tall: Vec<_> = (0..128).map(|i| cell([i % 64, i * 10, i % 64])).collect();
        assert!(!mesh(&tall, 0, &mut Vec::new()));
    }
}
