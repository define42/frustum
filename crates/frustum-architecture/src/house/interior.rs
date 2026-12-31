//! Furnishings use the same local stud grid, finishes and collision as the shell.
//! Each floor meets its walls at x,z = 2 and 22. Heights are in Quad layers.
use super::{finish, glass, quad, shaped, tile, Builder, Palette, Parameters, Shape};

const WALNUT: u32 = 0x684332;
const BIRCH: u32 = 0xd5a374;
const LINEN: u32 = 0xf6efda;
const INK: u32 = 0x2b3541;

struct Furnishings {
    cabinet: u32,
    fabric: u32,
    accent: u32,
    quilt: u32,
}

impl Palette {
    fn furnishings(self) -> Furnishings {
        match self {
            Self::Classic => Furnishings {
                cabinet: 0x4b726c,
                fabric: 0x2a6669,
                accent: 0xd88d40,
                quilt: 0x557992,
            },
            Self::Coastal => Furnishings {
                cabinet: 0x73949e,
                fabric: 0x355376,
                accent: 0xe59a75,
                quilt: 0x509894,
            },
            Self::Orchard => Furnishings {
                cabinet: 0x74835c,
                fabric: 0xa1513c,
                accent: 0xdaa84b,
                quilt: 0x739169,
            },
        }
    }
}

fn metal(color: u32) -> Parameters {
    Parameters {
        metalness: 1,
        ..finish(color, 6)
    }
}

fn round(p: Parameters) -> Parameters {
    shaped(p, Shape::RoundBrick, 0)
}

impl Builder {
    pub(super) fn interior(&mut self, palette: Palette) {
        let home = palette.furnishings();
        self.ground_floor(&home);
        self.upper_floor();
        self.stair_library(&home);
        self.kitchen(&home);
        self.sitting_room(&home);
        self.bedroom(&home);
        self.bathroom(&home);
    }

    fn ground_floor(&mut self, home: &Furnishings) {
        // Fit studded bases under the cabinets, stairs and furniture only.
        // The parquet, rug and mounting surfaces all finish at layer four.
        let wood = finish(0xba8660, 10);
        let parquet = shaped(wood, Shape::Tile, 0);
        let wool = |rgb| shaped(finish(rgb, 15), Shape::Tile, 0);
        let mut lay = |x, z, w, d, p| self.course([x, 0, z], [w, d], p);
        lay(2, 2, 8, 3, parquet);
        lay(10, 2, 12, 3, wood);
        lay(2, 5, 4, 11, wood);
        lay(6, 5, 3, 7, wood);
        lay(6, 12, 1, 4, wood);
        lay(7, 12, 2, 4, parquet);
        lay(9, 5, 4, 11, parquet);
        lay(2, 16, 11, 6, parquet);
        lay(13, 5, 9, 3, parquet);
        lay(13, 8, 8, 2, wood);
        lay(21, 8, 1, 2, parquet);
        lay(13, 10, 9, 1, parquet);
        lay(18, 11, 4, 11, wood);
        lay(13, 18, 5, 4, parquet);
        // Flat-woven border around the coffee table, flush with the hall.
        let border = wool(home.accent);
        for z in [11, 17] {
            lay(13, z, 5, 1, border);
        }
        for x in [13, 17] {
            lay(x, 12, 1, 5, border);
        }
        lay(14, 12, 2, 4, finish(LINEN, 15));
        lay(16, 12, 1, 4, wool(LINEN));
        lay(14, 16, 3, 1, wool(LINEN));
    }

    fn upper_floor(&mut self) {
        let oak = finish(0xc4936c, 10);
        let parquet = shaped(oak, Shape::Tile, 0);
        // A three-stud landing across the back. The void continues two studs
        // past the lowest tread to clear the avatar's head on the ascent.
        self.course([2, 24, 2], [14, 3], parquet);
        self.course([6, 24, 5], [2, 17], oak);
        self.course([2, 24, 18], [4, 4], oak);
        self.course([8, 24, 5], [8, 3], parquet);
        // A tiled runner and the washroom tiles share their supporting
        // plates with the bed and plumbing, keeping every aisle flush.
        let ceramic = finish(0xb7cac2, 8);
        for y in 24..27 {
            self.course([8, y, 8], [8, 8], quad(oak));
            self.course([16, y, 2], [6, 6], quad(ceramic));
        }
        self.course([8, 27, 8], [8, 2], quad(oak));
        self.course([8, 27, 10], [5, 6], tile(oak));
        self.course([13, 27, 10], [3, 6], quad(oak));
        self.course([8, 24, 16], [8, 6], oak);
        self.course([16, 27, 2], [6, 3], quad(ceramic));
        self.course([16, 27, 5], [6, 3], tile(ceramic));
        self.course([16, 24, 8], [6, 2], ceramic);
        self.course([16, 24, 10], [6, 12], oak);
    }

    fn stair_library(&mut self, home: &Furnishings) {
        // The built-in shelves are also the bearing wall under the landing.
        let pine = finish(BIRCH, 10);
        let frame = finish(WALNUT, 12);
        for y in (4..24).step_by(4) {
            self.course([6, y, 5], [1, 7], frame);
        }
        self.course([7, 4, 5], [2, 7], pine);
        let books = [
            home.fabric,
            0xbf5744,
            home.accent,
            LINEN,
            0x446281,
            0x718758,
        ];
        for (row, y) in [8, 13, 18, 23].into_iter().enumerate() {
            self.course([7, y, 5], [2, 7], quad(pine));
            if y == 23 {
                break;
            }
            for z in [5, 8, 11] {
                self.course([7, y + 1, z], [2, 1], frame);
            }
            for (i, z) in [6, 7, 9, 10].into_iter().enumerate() {
                let rgb = books[(row * 2 + i) % books.len()];
                self.course(
                    [7, y + 1, z],
                    [1 + ((row + i) % 3 == 0) as i32, 1],
                    finish(rgb, 14),
                );
            }
        }
        // Short stepped cheek at the foot and a continuous upstairs guard.
        for (z, courses) in [(12, 4), (13, 3), (14, 2)] {
            for i in 0..courses {
                self.course([6, 4 + i * 4, z], [1, 1], pine);
            }
            self.course([6, 4 + 4 * courses, z], [1, 1], tile(frame));
        }
        for (x, z) in [(6, 5), (6, 8), (6, 11), (6, 14), (6, 18), (2, 18), (4, 18)] {
            for y in [28, 32] {
                self.course([x, y, z], [1, 1], frame);
            }
        }
        self.course([6, 36, 5], [1, 14], tile(pine));
        self.course([2, 36, 18], [4, 1], tile(pine));
    }

    fn kitchen(&mut self, home: &Furnishings) {
        let paint = finish(home.cabinet, 9);
        let steel = metal(0xb1baba);
        let stone = finish(0xf1dfbf, 7);
        let oven = finish(INK, 5);
        // Cabinets, a dark glazed oven and the two refrigerator doors.
        self.course([10, 4, 2], [9, 2], paint);
        self.course([10, 8, 2], [9, 2], paint);
        for (x, w) in [(10, 4), (17, 2)] {
            self.course([x, 4, 4], [w, 1], paint);
            self.course([x, 8, 4], [w, 1], quad(finish(WALNUT, 10)));
            for y in 9..12 {
                self.course([x, y, 4], [w, 1], quad(paint));
            }
        }
        self.course([14, 4, 4], [3, 1], oven);
        self.course([14, 8, 4], [3, 1], finish(0x384858, 3));
        self.course([19, 4, 2], [3, 3], steel);
        self.course([19, 8, 2], [3, 3], quad(oven));
        for y in [9, 13, 17] {
            self.course([19, y, 2], [3, 3], steel);
        }
        self.course([19, 21, 2], [3, 3], tile(steel));
        // A recessed sink below the rear window, with a chrome mixer.
        self.course([10, 12, 2], [1, 3], tile(stone));
        self.course([11, 12, 4], [3, 1], tile(stone));
        self.course([11, 12, 3], [2, 1], tile(metal(0x5d828e)));
        self.course([13, 12, 2], [1, 2], tile(stone));
        self.course([11, 12, 2], [2, 1], quad(steel));
        self.course([12, 13, 2], [1, 1], round(steel));
        self.course([12, 17, 2], [1, 2], tile(steel));
        // Black ceramic cooktop with two round hobs.
        self.course([14, 12, 2], [3, 3], quad(oven));
        for x in [14, 16] {
            self.course([x, 13, 3], [1, 1], quad(round(steel)));
        }
        self.course([17, 12, 2], [2, 3], quad(stone));
        // A pot of herbs by the window.
        self.course([18, 13, 2], [1, 1], round(finish(0xb66343, 12)));
        self.course(
            [18, 17, 2],
            [1, 2],
            shaped(finish(0x57814b, 14), Shape::RidgeTile, 0),
        );
        self.breakfast_table(home);
    }

    fn breakfast_table(&mut self, home: &Furnishings) {
        let chair = finish(home.cabinet, 11);
        for (x, back, seat) in [(13, 13, 14), (19, 20, 19)] {
            self.course([x, 4, 8], [2, 2], chair);
            self.course([seat, 8, 8], [1, 2], tile(finish(home.accent, 14)));
            self.course([back, 8, 8], [1, 2], chair);
            self.course([back, 12, 8], [1, 2], tile(chair));
        }
        for x in [15, 18] {
            self.block(x, 4, 8, 1, 2, WALNUT);
        }
        let wood = finish(BIRCH, 10);
        self.course([15, 8, 8], [4, 2], quad(wood));
        self.course([15, 9, 8], [4, 2], quad(wood));
        self.course([15, 10, 8], [4, 2], quad(wood));
        for x in [15, 18] {
            self.course([x, 11, 8], [1, 1], quad(round(finish(LINEN, 6))));
        }
        self.course([16, 11, 9], [1, 1], quad(round(finish(home.accent, 7))));
        self.course([17, 11, 9], [1, 1], quad(round(finish(0xaa4936, 7))));
    }

    fn sitting_room(&mut self, home: &Furnishings) {
        let velvet = finish(home.fabric, 15);
        let base = finish(WALNUT, 12);
        // Three upholstered seats, a sloping back and contrasting bolsters.
        self.course([18, 4, 11], [4, 9], quad(base));
        self.course([18, 5, 11], [4, 9], velvet);
        for z in [11, 19] {
            self.course([18, 9, z], [4, 1], velvet);
            self.course([18, 13, z], [4, 1], tile(velvet));
        }
        for (z, d, shade) in [(12, 2, home.accent), (14, 3, LINEN), (17, 2, home.accent)] {
            self.course([18, 9, z], [2, d], tile(velvet));
            self.course(
                [20, 9, z],
                [2, d],
                shaped(finish(shade, 15), Shape::Slope, 3),
            );
        }
        // Low table, dark trestles and a pair of books.
        for z in [12, 15] {
            self.course([14, 4, z], [2, 1], base);
        }
        self.course([14, 8, 12], [2, 4], quad(finish(BIRCH, 9)));
        self.course([14, 9, 13], [1, 2], quad(finish(0xaa4936, 13)));
        self.course([14, 10, 13], [1, 2], tile(finish(LINEN, 14)));
        self.lamp_table(4, 20);
    }

    fn lamp_table(&mut self, floor: i32, z: i32) {
        self.block(19, floor, z, 3, 2, WALNUT);
        self.course([19, floor + 4, z], [3, 2], quad(finish(BIRCH, 10)));
        self.course([20, floor + 5, z], [1, 1], round(metal(0xc48d43)));
        let shade = Parameters {
            emission: 1,
            ..finish(0xffda95, 14)
        };
        self.course([19, floor + 9, z], [3, 2], round(shade));
    }

    fn bedroom(&mut self, home: &Furnishings) {
        let wood = finish(WALNUT, 11);
        let linen = finish(LINEN, 15);
        let cover = finish(home.quilt, 15);
        // A double bed. The quilt folds back at the pillows. A woven runner
        // crosses its foot and two reading lights flank the headboard.
        self.course([13, 28, 12], [9, 7], quad(wood));
        self.course([13, 29, 12], [8, 7], linen);
        self.course([21, 29, 12], [1, 7], wood);
        self.course([21, 33, 12], [1, 7], wood);
        self.course([21, 37, 12], [1, 7], tile(wood));
        self.course([13, 33, 12], [1, 7], tile(cover));
        self.course([14, 33, 12], [2, 7], tile(finish(home.accent, 15)));
        self.course([16, 33, 12], [2, 7], tile(cover));
        self.course([18, 33, 12], [1, 7], quad(linen));
        self.course([18, 34, 12], [1, 7], tile(linen));
        for z in [12, 16] {
            self.course([19, 33, z], [2, 3], quad(linen));
            self.course([19, 34, z], [2, 3], tile(linen));
        }
        self.course([19, 33, 15], [2, 1], tile(linen));
        for z in [10, 19] {
            self.lamp_table(28, z);
        }

        // A wardrobe faces the foot of the bed. Set the doors in a dark
        // frame and recess the brass drawer pulls into the middle band.
        let door = finish(BIRCH, 10);
        let brass = metal(0xb88743);
        for y in [28, 32, 36, 40] {
            self.course([7, y, 17], [2, 5], wood);
            for z in [17, 20] {
                self.course([9, y, z], [1, 2], door);
            }
            self.course([9, y, 19], [1, 1], if y == 36 { brass } else { wood });
        }
        self.course([7, 44, 17], [3, 5], tile(wood));
    }

    fn bathroom(&mut self, home: &Furnishings) {
        // Screen the bathroom from the bed. The short return leaves a
        // three-stud passage off the landing. The long wall carries the roof.
        let plaster = finish(0xece1cf, 14);
        let porcelain = finish(0xf4f4ec, 6);
        let chrome = metal(0xb8c6ce);
        for y in (28..48).step_by(4) {
            self.course([15, y, 9], [if y == 44 { 6 } else { 7 }, 1], plaster);
            self.course([16, y, 2], [1, 3], plaster);
        }
        // Tiled shower tray, clear screen and chrome shower head.
        self.course([19, 28, 2], [3, 1], quad(porcelain));
        self.course([19, 28, 3], [1, 1], quad(porcelain));
        self.course([20, 28, 3], [2, 2], tile(porcelain));
        for y in [29, 33, 37, 41] {
            self.course([19, y, 2], [1, 2], glass());
            self.course([21, y, 2], [1, 1], round(chrome));
        }
        for y in [45, 46] {
            self.course([21, y, 2], [1, 1], quad(round(chrome)));
        }
        self.course([21, 47, 2], [1, 2], tile(chrome));
        // Cistern and bowl by the window.
        self.course([17, 28, 2], [2, 1], porcelain);
        self.course([17, 32, 2], [2, 1], porcelain);
        self.course([17, 36, 2], [2, 1], tile(porcelain));
        self.course([17, 28, 3], [2, 2], porcelain);
        self.course([17, 32, 3], [2, 2], tile(finish(0xc1dbdf, 6)));
        // A basin and metallic mirror above a painted vanity.
        let vanity = finish(home.cabinet, 8);
        for y in [28, 32] {
            self.course([18, y, 8], [4, 1], vanity);
        }

        self.course([18, 36, 8], [4, 1], quad(porcelain));
        for y in [37, 41] {
            self.course([18, y, 8], [4, 1], metal(0xc1d4df));
        }
        self.course([18, 45, 8], [4, 1], tile(vanity));
    }
}
