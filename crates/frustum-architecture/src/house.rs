//! Two storeys on the same 24 × 24 pad. Facades are drawn from the outside
//! in, so all four sides can use the same inset, sill and glazing details.
mod interior;

use super::{standard, Builder, DoorLayout, Height, Kind, Palette, Parameters, Plan, Shape};

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum HouseRoof {
    /// The entrance is in the gable end.
    Gable,
    /// Four slopes meet above the centre of the plan.
    Hip,
    /// The ridge runs parallel to the street.
    Crosswise,
}

impl Plan {
    /// Shared by the brick design and its distant landscape silhouette.
    pub fn house_roof(&self) -> HouseRoof {
        match self.palette {
            Palette::Classic => HouseRoof::Gable,
            Palette::Coastal => HouseRoof::Hip,
            Palette::Orchard => HouseRoof::Crosswise,
        }
    }
}

impl Palette {
    pub(super) fn house_colors(self) -> [u32; 4] {
        // Masonry, sash, roof, dressed stone or painted trim.
        match self {
            Self::Classic => [0xad6351, 0xede2cc, 0x48515d, 0xd8c6a9],
            Self::Coastal => [0xe8e5d9, 0x365364, 0x566e78, 0xf6f0de],
            Self::Orchard => [0xe1caaa, 0x604234, 0xa05139, 0xb69b77],
        }
    }

    fn door(self) -> u32 {
        match self {
            Self::Classic => 0x30504b,
            Self::Coastal => 0x365364,
            Self::Orchard => 0x566040,
        }
    }
}

fn finish(color: u32, roughness: u8) -> Parameters {
    Parameters {
        roughness,
        ..standard(color)
    }
}

fn shaped(p: Parameters, shape: Shape, direction: u8) -> Parameters {
    Parameters {
        shape_type: shape as u8,
        direction,
        ..p
    }
}

fn quad(p: Parameters) -> Parameters {
    Parameters {
        height: Height::Quad,
        ..p
    }
}

fn tile(p: Parameters) -> Parameters {
    quad(shaped(p, Shape::Tile, 0))
}

fn glass() -> Parameters {
    Parameters {
        transmission: 7,
        ..finish(0xb0ccda, 5)
    }
}

impl Builder {
    /// A north-facing course turned around the centre of the house. Turn
    /// the material's local axes too, before splitting along plot seams.
    fn face(&mut self, turn: u8, [x, y, z]: [i32; 3], [w, d]: [i32; 2], mut p: Parameters) {
        let (at, size) = match turn {
            0 => ([x, y, z], [w, d]),
            1 => ([24 - z - d, y, x], [d, w]),
            2 => ([24 - x - w, y, 24 - z - d], [w, d]),
            _ => ([z, y, 24 - x - w], [d, w]),
        };
        p.direction = (p.direction + turn) % 4;
        self.course(at, size, p);
    }

    fn window(&mut self, side: u8, y: i32, x: i32, width: i32, shutters: bool) {
        let sash = finish(self.post, 10);
        let stone = finish(self.trim, 13);
        // A projecting sill with a smooth drip edge. A wider sill also
        // supports the two painted shutters on the seaside house.
        self.face(side, [x, y + 4, 0], [width, 2], quad(stone));
        if shutters {
            self.face(side, [x - 1, y + 5, 0], [width + 2, 1], quad(stone));
            let paint = finish(0x507682, 11);
            for u in [x - 1, x + width] {
                for h in [6, 10, 14] {
                    self.face(side, [u, y + h, 0], [1, 1], paint);
                }
                self.face(side, [u, y + 18, 0], [1, 1], tile(paint));
            }
        }
        self.face(
            side,
            [x, y + 5 + i32::from(shutters), 0],
            [width, 1],
            tile(stone),
        );
        self.face(side, [x, y + 5, 1], [width, 1], quad(sash));
        // Bathroom windows admit light above eye level. Opaque sea-glass
        // panels protect the lower half, including the shower corner.
        let bath = y == 28 && ((side == 0 && x == 17) || (side == 1 && x == 4));
        for h in [6, 10] {
            if bath {
                self.face(side, [x, y + h, 1], [width, 1], finish(0xb9d3cf, 12));
            } else if width == 5 {
                for (offset, w, p) in [(0, 2, glass()), (2, 1, sash), (3, 2, glass())] {
                    self.face(side, [x + offset, y + h, 1], [w, 1], p);
                }
            } else {
                self.face(side, [x, y + h, 1], [width, 1], glass());
            }
        }
        // Raise the transom clear of the sightline across the landing.
        let high = side == 0 && (x == 10 || (x == 3 && y == 28));
        let (bar, pane) = if high { (18, 14) } else { (14, 15) };
        self.face(side, [x, y + bar, 1], [width, 1], quad(sash));
        self.face(side, [x, y + pane, 1], [width, 1], glass());
        // The lintels project inwards to carry the tiles or ceiling above.
        // End the west lintel flush with the wall at the stair opening.
        let depth = if side == 3 && y == 4 && x == 16 { 1 } else { 2 };
        self.face(side, [x, y + 19, 1], [width, depth], quad(stone));
    }

    fn facade(&mut self, side: u8, y: i32, plan: &Plan) {
        let palette = plan.palette;
        let front = side == 2;
        let side_wall = side % 2 == 1;
        let entrance = front && y == 4;
        let wall = finish(self.wall, 14);
        let wood = finish(self.post, 12);
        // The end walls own the corners. Reserve the middle opening on
        // the street for either one or two moving leaves.
        let start = if side_wall { 2 } else { 1 };
        let openings: &[(i32, i32)] = if side_wall {
            &[(4, 4), (16, 4)]
        } else if entrance && plan.entrance_layout() == DoorLayout::Double {
            &[(2, 5), (8, 8), (17, 5)]
        } else if entrance {
            &[(2, 5), (10, 4), (17, 5)]
        } else {
            &[(3, 4), (10, 4), (17, 4)]
        };
        let pier = |b: &mut Self, left, end| {
            let span = end - left;
            let oak = palette == Palette::Orchard && !side_wall && (left == 1 || end == 23);
            let p = if oak { wood } else { wall };
            for h in (0..20).step_by(4) {
                if entrance && span == 3 && h == 8 {
                    // The single door leaves a three-stud pier on each side.
                    let x = 24 - end;
                    for u in [x, x + 2] {
                        b.course([u, y + h, 22], [1, 1], wall);
                    }
                    b.lantern(x + 1);
                } else if side_wall && left == 8 && h == 16 && !(side == 3 && y == 4) {
                    // There is no window to carry the centre of the side wall.
                    for k in 0..4 {
                        b.face(
                            side,
                            [left, y + h + k, 1],
                            [span, if k == 3 { 2 } else { 1 }],
                            quad(wall),
                        );
                    }
                } else {
                    b.face(side, [left, y + h, 1], [span, 1], p);
                }
            }
        };
        let mut left = start;
        for (i, &(x, width)) in openings.iter().enumerate() {
            pier(self, left, x);
            if !(entrance && i == 1) {
                // The deep window seat ties the inner bedroom floor to
                // the beam above the doors, even on a four-chunk site.
                if front && y == 28 && x == 10 {
                    // One 4 × 2 brick, entirely within the entrance plot.
                    self.face(side, [x, y, 1], [width, 2], wall);
                    self.parts.last_mut().unwrap().key = "window-seat".into();
                } else {
                    self.face(side, [x, y, 1], [width, 1], wall);
                }
                let shutters = front && palette == Palette::Coastal && y == 28 && x != 10;
                self.window(side, y, x, width, shutters);
            }
            left = x + width;
        }
        pier(self, left, 24 - start);
    }

    // Two small brackets sit just outside the door frame. Each lamp
    // rests on the same projecting plate that's seated in the wall.
    fn lantern(&mut self, x: i32) {
        let bronze = Parameters {
            metalness: 1,
            ..finish(0x584537, 9)
        };
        let light = Parameters {
            emission: 1,
            ..finish(0xffda95, 8)
        };
        self.course([x, 12, 22], [1, 2], quad(bronze));
        for y in 13..16 {
            self.course([x, y, 22], [1, 1], quad(finish(self.wall, 14)));
        }
        self.course([x, 13, 23], [1, 1], shaped(light, Shape::RoundBrick, 0));
        self.course([x, 17, 23], [1, 1], tile(bronze));
    }

    fn porch(&mut self, plan: &Plan) {
        let stone = finish(self.trim, 13);
        let roof = finish(self.roof, 13);
        let double = plan.entrance_layout() == DoorLayout::Double;
        let x = if double { 7 } else { 9 };
        for u in [x, 23 - x] {
            for h in (4..24).step_by(4) {
                let p = if h == 4 || h == 20 {
                    stone
                } else {
                    finish(self.post, 11)
                };
                self.course([u, h, 23], [1, 1], p);
            }
        }
        self.entrance(4, plan, finish(plan.palette.door(), 9));
        if double {
            // The paired entrance needs a continuous beam and both end returns.
            self.course([8, 24, 22], [8, 2], stone);
            for (x, corner, direction) in [(1, 6, 3), (18, 16, 2)] {
                self.course([x, 24, 22], [5, 2], shaped(stone, Shape::InvertedSlope, 2));
                self.course(
                    [corner, 24, 22],
                    [2, 2],
                    shaped(stone, Shape::InvertedInnerCorner, direction),
                );
                self.course([x.min(corner), 28, 23], [7, 1], tile(stone));
            }
            self.course([8, 28, 23], [8, 1], shaped(roof, Shape::Slope, 2));
            return;
        }

        if plan.door_tiles {
            self.course([10, 4, 23], [4, 1], tile(stone));
        }
        match plan.palette {
            Palette::Classic => {
                // A glazed fanlight repeats the arch in the gable.
                self.course([9, 24, 22], [6, 1], glass());
                self.course([9, 24, 23], [6, 1], shaped(stone, Shape::ArchBrick, 0));
                self.course([9, 28, 23], [6, 1], tile(stone));
            }
            Palette::Coastal => {
                self.course([9, 24, 22], [6, 2], stone);
                self.course([9, 28, 23], [6, 1], shaped(roof, Shape::Slope, 2));
            }
            Palette::Orchard => {
                self.course([9, 24, 22], [6, 2], finish(self.post, 11));
                // The two slopes rise to a short ridge over the doorstep.
                for (u, direction) in [(9, 3), (13, 1)] {
                    self.course([u, 28, 23], [2, 1], shaped(roof, Shape::Slope, direction));
                }
                self.course([11, 28, 23], [2, 1], shaped(roof, Shape::RidgeTile, 1));
            }
        }
    }

    fn house_decks(&mut self, plan: &Plan) {
        let foundation = finish(0x85817a, 14);
        for z in [0, 22] {
            self.course([0, 0, z], [24, 2], foundation);
        }
        for x in [0, 22] {
            self.course([x, 0, 2], [2, 20], foundation);
        }

        // Continue the masonry and timber posts between floors. Only the
        // full-width double porch wraps a stone band around the house.
        let double = plan.entrance_layout() == DoorLayout::Double;
        let rim = if double {
            finish(self.trim, 13)
        } else {
            finish(self.wall, 14)
        };
        let timber = !double && plan.palette == Palette::Orchard;
        let start = if timber { 2 } else { 1 };
        self.course([start, 24, 1], [24 - 2 * start, 1], rim);
        for x in [1, 22] {
            self.course([x, 24, 2], [1, 20], rim);
            if timber {
                for z in [1, 22] {
                    self.course([x, 24, z], [1, 1], finish(self.post, 12));
                }
            }
        }
        if !double {
            // Leave six studs for the porch beam above the front door.
            for x in [start, 15] {
                self.course([x, 24, 22], [9 - start, 1], rim);
            }
        }
    }

    fn side_stair(&mut self) {
        let flight = Kind::House.flights().0;
        let [left, base, landing] = flight.min;
        let width = flight.max[0] - left;
        // Full oak supports alternate with half steps. The landing itself
        // is the final half rise. Keep all treads inside the ramp collider.
        for i in 0..=5 {
            let y = base + 4 * i;
            let depth = 2 * (5 - i);
            if depth > 0 {
                self.block(left, y, landing, width, depth, super::OAK);
            }
            self.half_step(left, y, landing + depth, width);
        }
    }

    pub(super) fn house(&mut self, plan: &Plan) {
        self.house_decks(plan);
        for y in [4, 28] {
            for side in 0..4 {
                self.facade(side, y, plan);
            }
        }
        self.porch(plan);
        self.side_stair();
        self.interior(plan.palette);
        let cornice = finish(self.trim, 12);
        self.course([2, 48, 2], [20, 20], cornice);
        for side in 0..4 {
            self.face(
                side,
                [0, 48, 0],
                [2, 2],
                shaped(cornice, Shape::ConvexInvertedSlope, 0),
            );
            self.face(
                side,
                [2, 48, 0],
                [20, 2],
                shaped(cornice, Shape::InvertedSlope, 0),
            );
        }
        self.roof(plan.house_roof());
    }
}

impl Builder {
    /// Overlap each row with the flat studded edge of the row below it.
    /// The fourth row ends at a plot joint. A tile caps that exposed row.
    fn roof(&mut self, style: HouseRoof) {
        let hip = style == HouseRoof::Hip;
        let turn = if style == HouseRoof::Gable { 3 } else { 0 };
        let slate = finish(self.roof, 13);
        let slope = shaped(slate, Shape::Slope, 0);
        let wall = finish(self.wall, 14);
        for (u, v) in [(0, 3), (2, 5), (4, 7), (6, 8), (8, 11)] {
            let y = 52 + 2 * u;
            let inset = if hip { v } else { 0 };
            for i in 0..if hip { 4 } else { 2 } {
                let side = (turn + if hip { i } else { i * 2 }) % 4;
                if hip {
                    self.face(
                        side,
                        [u, y, u],
                        [v - u, v - u],
                        shaped(slate, Shape::ConvexCorner, 0),
                    );
                }
                if style == HouseRoof::Crosswise && side == 2 && (2..=6).contains(&u) {
                    // Leave the middle plot for the street-facing dormer.
                    for x in [0, 16] {
                        self.face(side, [x, y, u], [8, v - u], slope);
                        if u == 6 {
                            self.face(side, [x, 68, 7], [8, 1], tile(slate));
                        }
                    }
                } else if i == 0 && u == 6 {
                    // Carry the stack through the pitch, seated on the
                    // previous roof course rather than balancing it on tiles.
                    self.face(side, [inset, y, u], [11 - inset, v - u], slope);
                    self.face(side, [14, y, u], [10 - inset, v - u], slope);
                    self.face(side, [inset, 68, 7], [11 - inset, 1], tile(slate));
                    self.face(side, [14, 68, 7], [10 - inset, 1], tile(slate));
                } else {
                    self.face(side, [inset, y, u], [24 - 2 * inset, v - u], slope);
                    if u == 6 {
                        self.face(side, [inset, 68, 7], [24 - 2 * inset, 1], tile(slate));
                    }
                }
            }
            if hip {
                self.course([v, y, v], [24 - 2 * v; 2], wall);
            } else {
                // Leave a reveal behind the glazing. The dark timber
                // backing keeps the masonry colour out of the panes.
                self.face(turn, [3, y, v], [18, 24 - 2 * v], finish(0x38414a, 14));
                for side in [(turn + 1) % 4, (turn + 3) % 4] {
                    self.gable(side, y, v);
                }
            }
        }
        if hip {
            for side in 0..4 {
                self.face(
                    side,
                    [10, 72, 10],
                    [2, 2],
                    shaped(slate, Shape::ConvexCorner, 0),
                );
            }
            self.course([11, 76, 11], [2, 2], tile(slate));
        } else {
            self.face(
                turn,
                [0, 72, 10],
                [24, 4],
                shaped(slate, Shape::RidgeTile, 0),
            );
        }

        if style == HouseRoof::Crosswise {
            self.dormer(slate);
        }

        let clay = finish(0x935748, 14);
        for h in [64, 68, 72, 76] {
            self.face(turn, [11, h, 6], [3, 2], clay);
        }
        self.face(turn, [11, 80, 6], [3, 2], quad(finish(0x544e49, 13)));
        for x in [11, 13] {
            self.face(turn, [x, 81, 6], [1, 1], shaped(clay, Shape::RoundBrick, 0));
        }
    }

    fn dormer(&mut self, slate: Parameters) {
        let oak = finish(self.post, 12);
        for (y, depth) in [(56, 3), (60, 5)] {
            for x in [8, 14] {
                self.face(2, [x, y, 2], [2, depth], oak);
            }
            self.face(2, [10, y, 2], [4, 1], glass());
            self.face(2, [10, y, 3], [4, depth - 1], finish(0x38414a, 14));
        }
        // The rear corners fold into the main roof at the two valleys.
        for (x, direction, corner, flashing) in [(8, 3, 0, 8), (13, 1, 1, 14)] {
            self.face(
                2,
                [x, 64, 1],
                [3, 5],
                shaped(slate, Shape::Slope, direction),
            );
            self.face(
                2,
                [x, 64, 6],
                [3, 2],
                shaped(slate, Shape::InnerCorner, corner),
            );
            self.face(2, [flashing, 68, 7], [2, 1], tile(slate));
        }
        self.face(2, [11, 64, 1], [2, 7], oak);
        self.face(2, [10, 68, 1], [4, 7], shaped(slate, Shape::RidgeTile, 1));
    }

    fn gable(&mut self, side: u8, y: i32, edge: i32) {
        let wall = finish(self.wall, 14);
        let trim = finish(self.trim, 12);
        // Set the end wall a stud behind the verge. Frame a recessed
        // attic light with a stone arch, with a ledge at its base.
        if y == 52 {
            self.face(side, [edge, y, 1], [24 - 2 * edge, 1], wall);
            self.face(side, [edge, y, 0], [24 - 2 * edge, 1], tile(trim));
        } else if y == 68 {
            self.face(side, [edge, y, 1], [24 - 2 * edge, 1], wall);
        } else {
            for x in [edge, 15] {
                self.face(side, [x, y, 1], [9 - edge, 1], wall);
            }
            if y == 64 {
                self.face(side, [9, y, 1], [6, 1], shaped(trim, Shape::ArchBrick, 0));
            } else {
                for x in [9, 14] {
                    self.face(side, [x, y, 1], [1, 1], trim);
                }
                self.face(side, [10, y, 1], [4, 1], glass());
            }
        }
    }
}
