#![doc = include_str!("../README.md")]
#![forbid(unsafe_code)]

use frustum_brick::{
    id::{BrickId, Parameters},
    Height, Shape,
};
use frustum_content::{merge_bricks, Placement};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "lowercase", deny_unknown_fields)]
pub enum Kind {
    #[default]
    House,
    Shop,
    Tower,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "lowercase", deny_unknown_fields)]
pub enum Palette {
    #[default]
    Classic,
    Coastal,
    Orchard,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Plan {
    pub kind: Kind,
    /// Clockwise quarter turns from a south-facing entrance.
    #[serde(default)]
    #[schemars(range(max = 3))]
    pub direction: u8,
    /// Open both leaves of the front door.
    #[serde(default = "open")]
    pub open: bool,
    #[serde(default)]
    pub palette: Palette,
}

const fn open() -> bool {
    true
}

impl Default for Plan {
    fn default() -> Self {
        Self {
            kind: Kind::House,
            direction: 0,
            open: true,
            palette: Palette::Classic,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Building {
    /// Width and depth in studs after rotation.
    pub size: [i32; 2],
    /// Local [x, z] at the centre of the entrance.
    pub door: [i32; 2],
    /// Minimum corners measured from the rotated footprint's northwest corner.
    pub parts: Vec<Placement>,
}

/// Local bounds of the stair run. The upper Y coordinate includes the final
/// rise onto the landing. Units match `Building::parts`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Flight {
    pub min: [i32; 3],
    pub max: [i32; 3],
    /// Clockwise quarter turns from climbing north.
    pub direction: u8,
}

impl Kind {
    fn dimensions(self) -> [i32; 2] {
        match self {
            Kind::House => [24, 24],
            Kind::Shop => [24, 16],
            Kind::Tower => [16, 16],
        }
    }

    fn flights(self) -> (Flight, Option<Flight>) {
        let [width, depth] = self.dimensions();
        let side = if width == 16 { 6 } else { 8 };
        let (low, high) = if depth == 24 { (8, 19) } else { (5, 10) };
        let first = Flight {
            min: [side, 4, low],
            max: [width - side, 28, high],
            direction: 0,
        };
        let second = (self == Kind::Tower).then_some(Flight {
            min: [2, 28, low],
            max: [6, 52, high],
            direction: 2,
        });
        (first, second)
    }
}

const OAK: u32 = 0x78432c;
const GOLD: u32 = 0xf6b13f;
const CREAM: u32 = 0xfff0cc;
const STONE: u32 = 0x818397;
const FLOOR: u32 = 0xc98d5d;

fn standard(color: u32) -> Parameters {
    Parameters {
        roughness: 11,
        ..Parameters::new(1, 1, color)
    }
}

struct Builder {
    width: i32,
    depth: i32,
    wall: u32,
    post: u32,
    roof: u32,
    trim: u32,
    parts: Vec<Placement>,
    door_leaves: Vec<[i32; 3]>,
}

impl Builder {
    // Split horizontal courses at plot boundaries. Slopes run across a
    // single plot in the direction of their incline, even after turning.
    fn course(&mut self, [x, y, z]: [i32; 3], [w, d]: [i32; 2], mut p: Parameters) {
        let mut u = x;
        while u < x + w {
            let a = (x + w - u).min(8 - u % 8);
            let mut v = z;
            while v < z + d {
                let b = (z + d - v).min(8 - v % 8);
                let [sx, sz] = if p.direction % 2 == 0 { [a, b] } else { [b, a] };
                p.studs_x = sx as u8;
                p.studs_z = sz as u8;
                self.parts.push(Placement {
                    key: format!("b{u}-{y}-{v}"),
                    brick_id: BrickId::encode(p).expect("valid building design").raw(),
                    at: [u, y, v],
                });
                v += b;
            }
            u += a;
        }
    }

    fn piece(&mut self, at: [i32; 3], size: [i32; 2], color: u32, shape: Shape, direction: u8) {
        let mut p = standard(color);
        p.shape_type = shape as u8;
        p.direction = direction;
        self.course(at, size, p);
    }

    fn block(&mut self, x: i32, y: i32, z: i32, w: i32, d: i32, color: u32) {
        self.course([x, y, z], [w, d], standard(color));
    }

    // The sill, paired uprights and deck above frame each plot's glazing.
    fn bays(&mut self, y: i32, edge: i32, side: bool, start: i32, end: i32) {
        let wall = standard(self.wall);
        let post = standard(self.post);
        let trim = standard(self.trim);
        let glass = Parameters {
            transmission: 7,
            roughness: 5,
            ..Parameters::new(1, 1, 0xb9e8ff)
        };
        let tower = self.width == 16;
        // The ground-floor flower boxes and shop counters occupy the
        // lowest course between the front posts.
        let boxes = !tower && !side && edge == self.depth - 2 && y == 4;
        let mut bay = |a: i32, b: i32, layer: i32, design: Parameters| {
            if side {
                self.course([edge, layer, a], [1, b - a], design)
            } else {
                self.course([a, layer, edge], [b - a, 1], design)
            }
        };
        bay(start, end, y, wall);
        bay(start, end, y + 4, trim);
        if !tower {
            // End posts meet the adjoining wall or door jamb as before.
            for j in [8, 12, 16] {
                bay(start, start + 1, y + j, post);
                bay(end - 1, end, y + j, post);
            }
            // Keep each square post on one side of the plot boundary.
            // Glaze up to its actual edge, including the stud at the joint.
            let first_joint = (start / 8 + 1) * 8;
            let posts = (first_joint..end).step_by(8).map(|joint| {
                if 2 * joint <= start + end {
                    joint
                } else {
                    joint - 2
                }
            });
            let mut left = start + 1;
            for right in posts.clone().chain(std::iter::once(end - 1)) {
                for j in [8, 12, 16] {
                    if !(boxes && j == 8) {
                        bay(left, right, y + j, glass);
                    }
                }
                left = right + 2;
            }
            // Extend the posts outward to keep the room clear.
            let outer = if edge == 1 { 0 } else { edge };
            for along in posts {
                let (x, z) = if side { (outer, along) } else { (along, outer) };
                for j in [8, 12, 16] {
                    self.course([x, y + j, z], [2, 2], post);
                }
            }
            return;
        }

        let mut a = start;
        while a < end {
            let b = end.min(a + 8 - a % 8);
            let pier = if b - a >= 5 { 2 } else { 1 };
            for j in [8, 12, 16] {
                bay(a, a + pier, y + j, post);
                if b - a > 1 {
                    bay(b - pier, b, y + j, post);
                }
                if b - a > 2 * pier {
                    bay(a + pier, b - pier, y + j, glass);
                }
            }
            a = b;
        }
    }

    fn storey(&mut self, y: i32, door: Option<bool>) {
        let (w, d) = (self.width, self.depth);
        self.bays(y, 1, false, 1, w - 1);
        for x in [1, w - 2] {
            self.bays(y, x, true, 2, d - 2);
        }
        let Some(open) = door else {
            self.bays(y, d - 2, false, 1, w - 1);
            return;
        };
        let c = w / 2;
        self.bays(y, d - 2, false, 1, c - 4);
        self.bays(y, d - 2, false, c + 4, w - 1);
        for j in 0..5 {
            let h = y + 4 * j;
            for x in [c - 4, c + 3] {
                self.block(
                    x,
                    h,
                    d - 2,
                    1,
                    2,
                    if j == 0 || j == 4 { GOLD } else { self.post },
                );
            }
            // The paired three-stud leaves pivot inward against the jambs.
            let color = match j {
                1 | 3 => self.post,
                2 => self.roof,
                _ => OAK,
            };
            for x in [c - 3, c] {
                let (x, z, width, depth) = if open {
                    (if x == c { c + 3 } else { c - 4 }, d - 5, 1, 3)
                } else {
                    (x, d - 2, 3, 1)
                };
                self.door_leaves.push([x, h, z]);
                self.block(x, h, z, width, depth, color);
            }
        }
    }

    // Two Quads make a half-height step without filling the whole
    // staircase with thin plates.
    fn half_step(&mut self, x: i32, y: i32, z: i32, width: i32) {
        let mut plate = standard(FLOOR);
        plate.height = Height::Quad;
        for layer in [y, y + 1] {
            self.course([x, layer, z], [width, 1], plate);
        }
    }

    // Five Full courses support the stairs. The landing adds the sixth.
    fn flight(&mut self, flight: Flight) {
        let (w, d) = (self.width, self.depth);
        let [left, y, low] = flight.min;
        let [right, _, high] = flight.max;
        let south = flight.direction == 2;
        let house = high - low == 11;
        for i in 0..5 {
            let h = y + i * 4;
            if house {
                let depth = 2 * (5 - i);
                self.block(left, h, low, right - left, depth, OAK);
                self.half_step(left, h, low + depth, right - left);
            } else {
                // Compact shops and towers have one stud per Full rise.
                let z = if south { low + i } else { low };
                let color = if i % 2 == 0 { OAK } else { FLOOR };
                self.block(left, h, z, right - left, 5 - i, color);
            }
        }
        let h = y + 20;
        if south {
            // Leave room to approach the first rise under the deck.
            let opening = low - 3;
            self.block(0, h, 0, right, opening, FLOOR);
            self.block(0, h, opening, left, high - opening, FLOOR);
            self.block(0, h, high, right, d - high, FLOOR);
            self.block(right, h, 0, w - right, d, FLOOR);
        } else {
            // A continuous lintel rests on both doorposts even when open.
            self.block(0, h, d - 2, w, 2, FLOOR);
            self.block(0, h, 0, left, d - 2, FLOOR);
            self.block(right, h, 0, w - right, d - 2, FLOOR);
            self.block(left, h, 0, right - left, low, FLOOR);
        }
    }

    // Bright produce on the shop counters, or flowers on the house sills.
    fn window_boxes(&mut self, colors: [u32; 3]) {
        for x in [2, 17] {
            self.block(x, 12, self.depth - 2, 5, 2, 0x457764);
            for (i, c) in colors.into_iter().enumerate() {
                self.piece(
                    [x + 2 * i as i32, 16, self.depth - 1],
                    [1, 1],
                    c,
                    Shape::RidgeTile,
                    0,
                );
            }
        }
    }

    fn house(&mut self) {
        self.window_boxes([0xea4758, CREAM, 0xea4758]);
        self.storey(28, None);
        // The last half step fits between the newels just below the landing.
        self.half_step(9, 24, 8, 6);
        for x in [8, 15] {
            for h in (24..48).step_by(4) {
                self.block(x, h, 8, 1, 1, self.post);
            }
        }
        self.block(0, 48, 0, 24, 24, self.post);
        // A stepped pitched roof with continuous inclined eaves, a raised
        // ridge and a terracotta chimney breaking through its west face.
        for i in 0..5 {
            let y = 52 + 4 * i;
            let x = i * 2;
            let c = if i == 0 { self.trim } else { self.roof };
            if i == 3 {
                self.piece([x, y, 0], [2, 4], c, Shape::Slope, 3);
                self.piece([x, y, 6], [2, 18], c, Shape::Slope, 3);
            } else {
                self.piece([x, y, 0], [2, 24], c, Shape::Slope, 3);
            }
            self.piece([22 - x, y, 0], [2, 24], c, Shape::Slope, 1);
            self.block(x + 2, y, 0, 20 - 2 * x, 23, self.wall);
            // Timber gable with a diamond-shaped sun motif at its centre.
            let span = match i {
                0 => 10,
                1 | 3 => 2,
                2 => 3,
                _ => 1,
            };
            let edge = 10 - x - span;
            if edge > 0 {
                self.block(x + 2, y, 23, edge, 1, self.wall);
                self.block(12 + span, y, 23, edge, 1, self.wall);
            }
            if i == 2 {
                self.block(9, y, 23, 2, 1, self.post);
                self.block(11, y, 23, 2, 1, GOLD);
                self.block(13, y, 23, 2, 1, self.post);
            } else {
                self.block(12 - span, y, 23, span * 2, 1, self.post);
            }
        }
        self.piece([10, 72, 0], [4, 24], self.trim, Shape::RidgeTile, 1);
        for h in (64..80).step_by(4) {
            self.block(6, h, 4, 2, 2, if h == 76 { self.post } else { 0xb95839 });
        }
    }

    fn shop(&mut self) {
        self.window_boxes([0xe93f33, GOLD, 0x8ac149]);
        // A striped awning and a low balustrade enclose a roof terrace.
        for x in (0..24).step_by(2) {
            self.piece(
                [x, 28, 14],
                [2, 2],
                if x % 4 == 0 { self.roof } else { CREAM },
                Shape::Slope,
                2,
            );
        }
        for y in [28, 32] {
            let c = if y == 28 { self.wall } else { self.post };
            self.block(1, y, 1, 22, 1, c);
            for x in [1, 22] {
                self.block(x, y, 2, 1, 12, c);
            }
        }
        self.block(1, 32, 14, 22, 1, self.post);
        for x in [1, 22] {
            for z in [1, 14] {
                self.block(x, 36, z, 1, 1, GOLD);
            }
        }
    }

    fn tower(&mut self) {
        for y in [52, 56] {
            let c = if y == 52 { self.trim } else { self.wall };
            for z in [0, 14] {
                self.block(0, y, z, 16, 2, c);
            }
            for x in [0, 14] {
                self.block(x, y, 2, 2, 12, c);
            }
        }
        for x in [0, 14] {
            for z in [4, 10] {
                self.block(x, 60, z, 2, 2, self.wall);
                self.block(z, 60, x, 2, 2, self.wall);
            }
            for z in [0, 14] {
                self.block(x, 60, z, 2, 2, self.post);
                self.block(x, 64, z, 2, 2, self.wall);
                self.piece([x, 68, z], [2, 2], self.roof, Shape::RidgeTile, 0);
            }
        }
    }
}

impl Plan {
    /// Stair volumes follow the same dimensions and rotation as the brickwork.
    pub fn flights(&self) -> impl Iterator<Item = Flight> {
        let (kind, turns) = (self.kind, self.direction);
        let (first, second) = kind.flights();
        std::iter::once(first).chain(second).map(move |mut f| {
            let mut size = kind.dimensions();
            for _ in 0..turns {
                let [x, y, z] = f.min;
                let [u, h, v] = f.max;
                f.min = [size[1] - v, y, x];
                f.max = [size[1] - z, h, u];
                f.direction = (f.direction + 1) % 4;
                size.swap(0, 1);
            }
            f
        })
    }

    /// Wall, post, roof and trim paints as 24-bit sRGB, including tower stone.
    pub fn colors(&self) -> [u32; 4] {
        let mut colors = match self.palette {
            Palette::Classic => [0xffdfa0, 0x603a30, 0xc64733, 0xea893a],
            Palette::Coastal => [0xfff7dc, 0x25445d, 0x287da1, 0x62c8bc],
            Palette::Orchard => [0xf5dfaa, 0x583a44, 0x377464, 0x94bb68],
        };
        if self.kind == Kind::Tower {
            colors[0] = 0xe0d5be;
            colors[1] = 0x5c6380;
        }
        colors
    }
}

fn unrotated(plan: &Plan) -> Builder {
    let [width, depth] = plan.kind.dimensions();
    let [wall, post, roof, trim] = plan.colors();
    let mut b = Builder {
        width,
        depth,
        wall,
        post,
        roof,
        trim,
        parts: Vec::new(),
        door_leaves: Vec::with_capacity(10),
    };
    b.block(0, 0, 0, width, depth, STONE);
    b.storey(4, Some(plan.open));
    let (first, second) = plan.kind.flights();
    b.flight(first);
    if let Some(second) = second {
        b.storey(second.min[1], None);
        b.flight(second);
    }
    match plan.kind {
        Kind::House => b.house(),
        Kind::Shop => b.shop(),
        Kind::Tower => b.tower(),
    }
    b
}

/// Generate a building on a flat pad. Rotation is about the full footprint.
/// Keys refer to the unrotated local brick corner, independent of direction.
pub fn generate(plan: &Plan) -> Result<Building, String> {
    if plan.direction > 3 {
        return Err("Building direction must be 0–3".into());
    }
    let mut b = unrotated(plan);
    // Both leaves must swing independently, even where they meet matching
    // timber on the jambs. Merge the fixed masonry before turning the plan.
    merge_bricks(&mut b.parts, [0, 0], |p| b.door_leaves.contains(&p.at));
    let mut size = [b.width, b.depth];
    let mut door = [b.width / 2, b.depth - 1];
    for _ in 0..plan.direction {
        for p in &mut b.parts {
            let mut id = BrickId::try_from(p.brick_id)
                .map_err(|e| e.to_string())?
                .decode();
            let d = if id.direction % 2 == 0 {
                id.studs_z
            } else {
                id.studs_x
            };
            let [x, y, z] = p.at;
            p.at = [size[1] - z - i32::from(d), y, x];
            id.direction = (id.direction + 1) % 4;
            p.brick_id = BrickId::encode(id).map_err(|e| e.to_string())?.raw();
        }
        door = [size[1] - door[1], door[0]];
        size.swap(0, 1);
    }
    b.parts.sort_by_key(|p| p.at[1]);
    Ok(Building {
        size,
        door,
        parts: b.parts,
    })
}

#[cfg(test)]
mod tests;
