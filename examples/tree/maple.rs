//! Positions use the lower corner of each part. A Full brick is four Quad
//! layers tall, so all connections and offsets stay on an integer grid.
use super::{Brick, Height, Part, Shape};
use Height::{Full, Quad};
use Shape::{ConvexCorner, ConvexInvertedSlope, InvertedSlope, Slope, Tile};

struct Maple {
    parts: Vec<Part>,
    state: u32,
}

pub(super) fn tree(seed: u32) -> Vec<Part> {
    let mut m = Maple {
        parts: Vec::new(),
        state: seed,
    };
    m.ground();
    m.branches();
    // Stagger the crowns around the ends of the branches, leaving windows
    // between them. The third coordinate is depth, the last is leaf radius.
    for (x, y, z, radius) in [
        (-8, 29, 2, 4),
        (8, 33, 0, 4),
        (0, 37, 6, 3),
        (-5, 41, -6, 4),
        (3, 45, -6, 3),
        (-4, 49, 1, 4),
        (5, 53, 1, 4),
        (-1, 63, -4, 4),
    ] {
        m.crown(x, y, z, radius);
    }
    m.parts.sort_by_key(|p| p.pos[1]);
    m.parts
}

impl Maple {
    // Use the high bits of a seeded sequence so the same command reproduces
    // the same arrangement, including in an offline build.
    fn pick(&mut self, n: u32) -> usize {
        self.state = self.state.wrapping_mul(1664525).wrapping_add(1013904223);
        ((u64::from(self.state) * u64::from(n)) >> 32) as usize
    }

    fn put(
        &mut self,
        pos: [i32; 3],
        size: [u8; 2],
        height: Height,
        shape: Shape,
        direction: u8,
        color: usize,
    ) {
        let [w, d] = size;
        let (x, z) = if direction % 2 == 0 { (w, d) } else { (d, w) };
        let brick = Brick {
            height,
            shape,
            direction,
            ..Brick::new(x, z)
        };
        self.parts.push(Part { brick, pos, color });
    }

    fn block(&mut self, pos: [i32; 3], size: [u8; 2], color: usize) {
        self.put(pos, size, Full, Shape::Brick, 0, color);
    }

    fn plate(&mut self, pos: [i32; 3], size: [u8; 2], color: usize) {
        self.put(pos, size, Quad, Shape::Brick, 0, color);
    }

    fn ground(&mut self) {
        // Alternate the lengths of the plates to lock the octagonal base.
        for (y, color) in [0, 0, 1, 2, 3].into_iter().enumerate() {
            if y % 2 == 0 {
                for z in -6i32..=6 {
                    let r = 7 - (z.abs() - 3).max(0);
                    self.plate([-r, y as i32, z], [(2 * r + 1) as u8, 1], color);
                }
            } else {
                for x in -7i32..=7 {
                    let r = 6 - (x.abs() - 4).max(0);
                    self.plate([x, y as i32, -r], [1, (2 * r + 1) as u8], color);
                }
            }
        }

        // Lichen-covered stones and clumps of wildflowers around the roots.
        for (x, z, dir) in [(-6, 2, 3), (3, 3, 2), (4, -4, 1), (-5, -4, 0)] {
            self.plate([x, 5, z], [2, 2], 5);
            self.put([x, 6, z], [2, 2], Full, ConvexCorner, dir, 6);
        }
        for (x, z, w, d) in [
            (-4, 3, 2, 2),
            (-2, 4, 2, 2),
            (4, 1, 1, 2),
            (5, 0, 2, 3),
            (2, -5, 2, 2),
            (-3, -5, 2, 1),
            (-6, -1, 2, 2),
            (0, -6, 1, 2),
        ] {
            self.plate([x, 5, z], [w, d], 4);
            self.plate([x, 6, z], [1, 1], 12);
            self.put([x, 7, z], [1, 1], Quad, Tile, 0, 16);
        }
        for (x, z, dir) in [(0, 5, 0), (2, 5, 1), (5, -1, 2), (-5, 1, 3), (-1, -6, 0)] {
            self.put([x, 5, z], [1, 1], Quad, Slope, dir, 14);
        }
    }

    fn branches(&mut self) {
        // Buttress roots and overlapping courses of bark.
        for (x, z, w, d, dir) in [
            (-1, -4, 2, 3, 0),
            (2, -1, 3, 2, 1),
            (0, 2, 2, 3, 2),
            (-4, 0, 3, 2, 3),
        ] {
            self.put([x, 5, z], [w, d], Full, Slope, dir, 8);
        }
        for (x, z, dir) in [(-3, -3, 0), (2, -3, 1), (2, 1, 2), (-2, 2, 3)] {
            self.put([x, 5, z], [2, 2], Full, ConvexCorner, dir, 7);
        }
        for (x, y, z, w, d, col) in [
            (-1, 5, -1, 3, 2, 7),
            (-1, 5, 1, 2, 1, 8),
            (1, 5, 1, 1, 1, 9),
            (-1, 9, -1, 1, 3, 7),
            (0, 9, -1, 2, 3, 8),
            (0, 13, -1, 2, 2, 8),
            (0, 13, 1, 2, 1, 7),
            (-1, 13, -1, 1, 1, 8),
            (-1, 17, -1, 2, 3, 8),
            (-2, 17, 0, 1, 2, 7),
            (-1, 21, -2, 2, 3, 7),
            (0, 25, -2, 2, 2, 8),
            (0, 29, -2, 2, 2, 7),
            (0, 33, -2, 1, 2, 8),
            (0, 37, -2, 1, 1, 7),
            (-8, 25, 1, 2, 2, 8),
            (7, 29, 0, 2, 2, 7),
            (0, 29, 5, 2, 2, 8),
            (0, 33, 6, 1, 1, 7),
            (0, 45, -3, 1, 2, 8),
            (0, 49, -3, 1, 1, 7),
            (0, 53, -3, 1, 1, 8),
            (0, 57, -3, 1, 1, 7),
        ] {
            self.block([x, y, z], [w, d], col);
        }

        self.plate([0, 61, -3], [1, 1], 7);
        self.plate([0, 62, -3], [1, 1], 8);

        // For each outward step, seat the high end of an inverted slope
        // on the branch below and leave the other end projecting freely.
        for (x, y, z, w, d, dir) in [
            (-3, 13, 0, 3, 2, 3),
            (-5, 17, 0, 3, 2, 3),
            (-7, 21, 1, 3, 1, 3),
            (1, 17, -1, 3, 2, 1),
            (3, 21, -1, 3, 2, 1),
            (5, 25, 0, 3, 1, 1),
            (-1, 21, 1, 2, 3, 2),
            (0, 25, 3, 2, 3, 2),
            (-3, 25, -2, 3, 1, 3),
            (-3, 29, -4, 2, 3, 0),
            (-5, 33, -4, 3, 1, 3),
            (-5, 37, -6, 1, 3, 0),
            (1, 33, -2, 3, 1, 1),
            (3, 37, -4, 1, 3, 0),
            (3, 41, -6, 1, 3, 0),
            (-2, 37, -1, 3, 1, 3),
            (-2, 41, -1, 1, 3, 2),
            (-4, 45, 1, 3, 1, 3),
            (0, 41, -2, 4, 1, 1),
            (3, 45, -2, 1, 4, 2),
            (3, 49, 1, 3, 1, 1),
        ] {
            let color = 7 + self.pick(2);
            self.put([x, y, z], [w, d], Full, InvertedSlope, dir, color);
        }
    }

    fn crown(&mut self, x: i32, y: i32, z: i32, r: i32) {
        // Spread from the branch into a dark, tapered 5 × 5 underside.
        self.plate([x - 1, y, z - 1], [3, 3], 10);
        self.block([x, y + 1, z], [1, 1], 10);
        for (i, (dx, dz)) in [(-2, -2), (1, -2), (1, 1), (-2, 1)].into_iter().enumerate() {
            let shade = 10 + self.pick(2);
            self.put(
                [x + dx, y + 1, z + dz],
                [2, 2],
                Full,
                ConvexInvertedSlope,
                i as u8,
                shade,
            );
        }
        for (dx, dz, w, d, dir) in [
            (0, -2, 1, 2, 0),
            (1, 0, 2, 1, 1),
            (0, 1, 1, 2, 2),
            (-2, 0, 2, 1, 3),
        ] {
            self.put(
                [x + dx, y + 1, z + dz],
                [w, d],
                Full,
                InvertedSlope,
                dir,
                11,
            );
        }

        // Each row bridges the underside. Randomly sized patches break
        // up the edges, with darker pieces under the sunlit tips.
        let depth = r - 1;
        for (dz, d, radius) in [
            (-depth, depth - 1, r - 1),
            (-1, 3, r),
            (2, depth - 1, r - 1),
        ] {
            let row = z + dz;
            let shade = 11 + self.pick(2);
            self.plate(
                [x - radius, y + 5, row],
                [(2 * radius + 1) as u8, d as u8],
                shade,
            );
            let mut dx = -radius;
            while dx <= radius {
                let w = (2 + self.pick(2) as i32).min(radius + 1 - dx);
                let first = dx == -radius;
                let last = dx + w > radius;
                let edge = first || last;
                let dir = if first {
                    3
                } else if last {
                    1
                } else if dz < 0 {
                    0
                } else {
                    2
                };
                let size = [w as u8, d as u8];
                let shade = 11 + self.pick(3);
                let low = edge && self.pick(4) == 0;
                let h = if low { Quad } else { Full };
                if edge && self.pick(3) == 0 {
                    self.put([x + dx, y + 6, row], size, h, Slope, dir, shade);
                } else {
                    self.put([x + dx, y + 6, row], size, h, Shape::Brick, 0, shade);
                    let level = if low { y + 7 } else { y + 10 };
                    let sun = 12 + self.pick(3);
                    let cap = if edge { Quad } else { Full };
                    let shape = if dz == -1 && !edge {
                        Shape::Brick
                    } else if self.pick(2) == 0 {
                        Slope
                    } else {
                        ConvexCorner
                    };
                    self.put([x + dx, level, row], size, cap, shape, dir, sun);
                    // A small tuft at the crest catches the light.
                    if shape == Shape::Brick {
                        let spot = dx + self.pick((w - 1) as u32) as i32;
                        let angle = self.pick(4) as u8;
                        let color = 14 + self.pick(2);
                        let height = if self.pick(2) == 0 { Quad } else { Full };
                        self.put(
                            [x + spot, level + 4, row + 1],
                            [2, 2],
                            height,
                            ConvexCorner,
                            angle,
                            color,
                        );
                    }
                }
                dx += w;
            }
        }
    }
}
