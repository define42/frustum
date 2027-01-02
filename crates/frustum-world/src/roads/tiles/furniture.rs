//! Sidewalk fixtures and the raised traffic island. Each fixture and its
//! supporting tile belong to the same 8×8 plot, even at a district seam.
use super::{approach, pack, street, Placement, RoadSettings, Spec, CELL_STUDS, LAST, WALK};
use frustum_brick::{
    id::{BrickId, Parameters},
    Height, Shape,
};

const POST: u32 = 0x34465a;
const TRIM: u32 = 0x64768b;
const LIGHT: u32 = 0xffe6a3;
const RED: u32 = 0xd73135;
const WHITE: u32 = 0xfffbe9;
const BLUE: u32 = 0x206bb2;
const AMBER: u32 = 0xffba24;

fn add(parts: &mut Vec<Placement>, name: &str, at: [i32; 3], design: Parameters) {
    let [x, y, z] = at;
    parts.push(Placement {
        key: format!("{name}-{x}-{y}-{z}"),
        brick_id: BrickId::encode(design).unwrap().raw(),
        at,
        swing: 0,
    });
}

fn island(spec: &Spec, settings: RoadSettings, parts: &mut Vec<Placement>) {
    let [ox, oz] = spec.origin;
    if !(8..24).contains(&ox) || !(8..24).contains(&oz) {
        return;
    }
    // A level four-stud radius planter. Compute its footprint in half
    // studs like the ring so all four quadrants agree at their seams.
    let y = spec.heights[0] + 1;
    let rim = pack(settings, |i, j| {
        let r2 = (2 * (ox + i as i32) - LAST).pow(2) + (2 * (oz + j as i32) - LAST).pow(2);
        let planter = (14..18).contains(&(ox + i as i32)) && (14..18).contains(&(oz + j as i32));
        (r2 < 64).then_some((y, if r2 < 36 { 0x83a948 } else { WHITE }, planter))
    });
    for mut tile in rim {
        let [x, _, z] = tile.at;
        tile.key = format!("island-rim-{x}-{z}");
        parts.push(tile);
    }
    let [x, z] = spec.origin.map(|n| if n == 8 { 6 } else { 0 });
    add(
        parts,
        "island",
        [x, y + 1, z],
        Parameters::new(2, 2, 0x347351),
    );
    let flower = Parameters {
        height: Height::Quad,
        shape_type: Shape::RoundBrick as u8,
        ..Parameters::new(1, 1, if x == z { AMBER } else { RED })
    };
    add(parts, "island", [x + 1, y + 5, z], flower);
}

// A north approach faces south. Rotate the post, its sign and its lamp
// together to the right-hand sidewalk of each approaching lane.
fn rotate(direction: usize, x: i32, z: i32, w: i32, d: i32) -> [i32; 4] {
    match direction {
        0 => [x, z, w, d],
        1 => [CELL_STUDS - z - d, x, d, w],
        2 => [CELL_STUDS - x - w, CELL_STUDS - z - d, w, d],
        _ => [z, CELL_STUDS - x - w, d, w],
    }
}

// Build the symbol one coloured row at a time on the traffic-facing
// side of the bracket. Each panel also reads from behind the post.
fn sign(spec: &Spec, d: usize, arms: usize, mut panel: impl FnMut(i32, i32, i32, Height, u32)) {
    if arms == 2 {
        // A black chevron on amber points towards the other exit.
        let positive = spec.exits[(d + 1) % 4] != 0;
        for (h, offset) in [(21, 0), (23, 1), (25, 2), (27, 1), (29, 0)] {
            let start = if positive { offset } else { 2 - offset };
            for y in [h, h + 1] {
                if start > 0 {
                    panel(0, y, start, Height::Quad, AMBER);
                }
                panel(start, y, 2, Height::Quad, POST);
                if start < 2 {
                    panel(start + 2, y, 2 - start, Height::Quad, AMBER);
                }
            }
        }
    } else if spec.roundabout {
        // An inverted red triangle tells approaching drivers to yield.
        panel(1, 21, 1, Height::Full, RED);
        panel(0, 25, 3, Height::Quad, RED);
        for (u, color) in [(0, RED), (1, WHITE), (2, RED)] {
            panel(u, 26, 1, Height::Full, color);
        }
        panel(0, 30, 3, Height::Quad, RED);
    } else {
        // Blue crossroads sign, or a red bar across a dead-end stem.
        for (u, color) in [(0, BLUE), (1, WHITE), (2, BLUE)] {
            panel(u, 21, 1, Height::Full, color);
            if arms > 1 {
                panel(u, 26, 1, Height::Full, color);
            }
        }
        panel(0, 25, 3, Height::Quad, if arms == 1 { RED } else { WHITE });
        if arms == 1 {
            panel(0, 26, 3, Height::Full, BLUE);
        }
    }
}

pub(in crate::roads) fn furnish(spec: &Spec, settings: RoadSettings, parts: &mut Vec<Placement>) {
    if spec.bridge || spec.tunnel {
        return;
    }
    if spec.roundabout {
        island(spec, settings, parts);
    }
    let arms = spec.exits.iter().filter(|&&w| w != 0).count();
    for (d, &width) in spec.exits.iter().enumerate() {
        // Leave narrower sidewalks, paths and door landings unobstructed.
        if width < 24 {
            continue;
        }
        let across = (CELL_STUDS - i32::from(width)) / 2;
        let bend = arms == 2 && spec.exits[(d + 2) % 4] == 0;
        let signed = settings.signs && (arms != 2 || bend && spec.switchback);
        if !signed && !settings.streetlights {
            continue;
        }
        let along = if bend || arms != 2 { 2 } else { 12 };
        let [x, z, _, _] = rotate(d, across, along, 1, 1);
        let [ox, oz] = spec.origin;
        if x / 8 * 8 != ox
            || z / 8 * 8 != oz
            || (across == 0 && spec.verges[(d + 3) % 4])
            || street(spec, x, z, 0) != Some(WALK)
            || approach(spec, x, z, settings.path_width)
        {
            continue;
        }
        let y = spec.heights[((z - oz) / 2 * 4 + (x - ox) / 2) as usize] + 1;
        let mut place =
            |name, [u, h, v]: [i32; 3], [w, depth]: [i32; 2], shape: Shape, height, color| {
                let [x, z, w, depth] = rotate(d, across + u, along + v, w, depth);
                let design = Parameters {
                    height,
                    shape_type: shape as u8,
                    emission: if color == LIGHT { 6 } else { 0 },
                    ..Parameters::new(w as u8, depth as u8, color)
                };
                add(parts, name, [x - ox, y + h, z - oz], design);
            };
        // One stud at the outer edge leaves a continuous three-stud
        // footway. The first projecting bracket clears a standing player.
        let post = if settings.streetlights {
            "streetlight"
        } else {
            "sign"
        };
        place(post, [0, 0, 0], [1, 1], Shape::Brick, Height::Full, TRIM);
        for h in [4, 8, 12, 16] {
            place(
                post,
                [0, h, 0],
                [1, 1],
                Shape::RoundBrick,
                Height::Full,
                POST,
            );
        }
        if signed {
            place(
                "sign",
                [0, 20, -1],
                [4, 2],
                Shape::Brick,
                Height::Quad,
                TRIM,
            );
            sign(spec, d, arms, |x, h, width, height, color| {
                place("sign", [x, h, -1], [width, 1], Shape::Brick, height, color)
            });
        }
        if settings.streetlights {
            let top = 20 + i32::from(signed);
            for h in [top, top + 4, top + 8] {
                place(
                    post,
                    [0, h, 0],
                    [1, 1],
                    Shape::RoundBrick,
                    Height::Full,
                    POST,
                );
            }
            place(
                post,
                [1, top + 11, 0],
                [3, 1],
                Shape::Brick,
                Height::Quad,
                LIGHT,
            );
            place(
                post,
                [0, top + 12, 0],
                [4, 1],
                Shape::Tile,
                Height::Quad,
                POST,
            );
        }
    }
}
