//! Expand one blueprint in file order using a single seeded sequence.
//! Coordinates count world X/Z cells and Quad layers along Y.
use super::blueprint::{Finish, Part};
use frustum_brick::{Brick, Height, Shape};
use Height::{Full, Quad};
use Shape::{ConvexCorner, ConvexInvertedSlope, InvertedSlope, Slope};

pub(super) struct Builder {
    pub parts: Vec<Part>,
    state: u32,
}

impl Builder {
    pub fn new(seed: u32) -> Self {
        Self {
            parts: Vec::new(),
            state: seed,
        }
    }

    // Use the high bits of a seeded sequence so the same command reproduces
    // the same arrangement, including in an offline build.
    pub fn pick(&mut self, n: u32) -> usize {
        self.state = self.state.wrapping_mul(1664525).wrapping_add(1013904223);
        ((u64::from(self.state) * u64::from(n)) >> 32) as usize
    }

    pub fn put(
        &mut self,
        pos: [i32; 3],
        size: [u8; 2],
        height: Height,
        shape: Shape,
        direction: u8,
        color: usize,
    ) -> &mut Part {
        let [w, d] = size;
        let (x, z) = if direction % 2 == 0 { (w, d) } else { (d, w) };
        let brick = Brick {
            height,
            shape,
            direction,
            ..Brick::new(x, z)
        };
        self.parts.push(Part {
            brick,
            pos,
            color,
            finish: Finish::default(),
            instance_id: None,
        });
        self.parts.last_mut().unwrap()
    }

    fn block(&mut self, pos: [i32; 3], size: [u8; 2], color: usize) {
        self.put(pos, size, Full, Shape::Brick, 0, color);
    }

    fn plate(&mut self, pos: [i32; 3], size: [u8; 2], color: usize) {
        self.put(pos, size, Quad, Shape::Brick, 0, color);
    }

    pub fn crown(&mut self, [x, y, z]: [i32; 3], r: i32, colors: [usize; 6], finish: Finish) {
        let first = self.parts.len();
        // Spread from the branch into a dark, tapered 5 × 5 underside.
        self.plate([x - 1, y, z - 1], [3, 3], colors[0]);
        self.block([x, y + 1, z], [1, 1], colors[0]);
        for (i, (dx, dz)) in [(-2, -2), (1, -2), (1, 1), (-2, 1)].into_iter().enumerate() {
            let shade = colors[self.pick(2)];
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
                colors[1],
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
            let shade = colors[1 + self.pick(2)];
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
                let shade = colors[1 + self.pick(3)];
                let low = edge && self.pick(4) == 0;
                let h = if low { Quad } else { Full };
                if edge && self.pick(3) == 0 {
                    self.put([x + dx, y + 6, row], size, h, Slope, dir, shade);
                } else {
                    self.put([x + dx, y + 6, row], size, h, Shape::Brick, 0, shade);
                    let level = if low { y + 7 } else { y + 10 };
                    let sun = colors[2 + self.pick(3)];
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
                        let color = colors[4 + self.pick(2)];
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
        for part in &mut self.parts[first..] {
            part.finish = finish;
        }
    }
}
