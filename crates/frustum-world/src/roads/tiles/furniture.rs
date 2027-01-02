//! Sidewalk fixtures and the raised traffic island. Each fixture and its
//! supporting tile belong to the same 8×8 plot, even at a district seam.
use super::{
    approach, pack, ring_radius_squared, span, street, Placement, RoadSettings, Spec, CELL_STUDS,
    ISLAND_RADIUS, LAST, RING_CENTRE, WALK,
};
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
    let c = RING_CENTRE;
    if !spec
        .origin
        .iter()
        .all(|n| (c - ISLAND_RADIUS..c + ISLAND_RADIUS).contains(n))
    {
        return;
    }
    // Mirror one quadrant of the raised garden into the four central
    // plots. Give each 2×2 shrub its own studded mounting surface.
    let shrubs = [[0, 0], [1, 4], [4, 1]].map(|offset| {
        std::array::from_fn(|i| {
            if spec.origin[i] < c {
                6 - offset[i]
            } else {
                offset[i]
            }
        })
    });
    let y = spec.heights[0] + 1;
    let rim = pack(settings, |i, j| {
        let (x, z) = (i as i32, j as i32);
        let r2 = ring_radius_squared(ox + x, oz + z);
        let planter = shrubs
            .iter()
            .any(|&[u, v]| (u..u + 2).contains(&x) && (v..v + 2).contains(&z));
        let color = if r2 < (2 * (ISLAND_RADIUS - 1)).pow(2) {
            0x83a948
        } else {
            WHITE
        };
        (r2 < (2 * ISLAND_RADIUS).pow(2)).then_some((y, color, planter))
    });
    for mut tile in rim {
        let [x, _, z] = tile.at;
        tile.key = format!("island-rim-{x}-{z}");
        parts.push(tile);
    }
    for (i, [x, z]) in shrubs.into_iter().enumerate() {
        add(
            parts,
            "island",
            [x, y + 1, z],
            Parameters::new(2, 2, 0x347351),
        );
        let mut top = y + 5;
        if i == 0 {
            add(
                parts,
                "island",
                [x, top, z],
                Parameters::new(2, 2, 0x50964a),
            );
            top += 4;
        }
        let color = match i {
            0 => WHITE,
            1 => AMBER,
            _ => RED,
        };
        let flower = Parameters {
            height: Height::Quad,
            shape_type: Shape::RoundBrick as u8,
            ..Parameters::new(1, 1, color)
        };
        add(
            parts,
            "island",
            [x + i32::from(ox < c), top, z + i32::from(oz < c)],
            flower,
        );
    }
}

// A north approach faces south. Rotate the post, its sign and its lamp
// together to the right-hand sidewalk of each approaching lane.
fn rotate(size: i32, direction: usize, x: i32, z: i32, w: i32, d: i32) -> [i32; 4] {
    match direction {
        0 => [x, z, w, d],
        1 => [size - z - d, x, d, w],
        2 => [size - x - w, size - z - d, w, d],
        _ => [z, size - x - w, d, w],
    }
}

#[derive(Clone, Copy)]
enum Sign {
    Chevron { left: bool },
    Yield,
    Junction,
    DeadEnd,
}

// Build the symbol one coloured row at a time on the traffic-facing
// side of the bracket. Each panel also reads from behind the post.
fn sign(icon: Sign, mut panel: impl FnMut(i32, i32, i32, Height, u32)) {
    if let Sign::Chevron { left } = icon {
        // A black chevron on amber points towards the other exit.
        for (h, offset) in [(21, 0), (23, 1), (25, 2), (27, 1), (29, 0)] {
            let start = if left { offset } else { 2 - offset };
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
    } else if let Sign::Yield = icon {
        // An inverted red triangle tells approaching drivers to yield.
        panel(1, 21, 1, Height::Full, RED);
        panel(0, 25, 3, Height::Quad, RED);
        for (u, color) in [(0, RED), (1, WHITE), (2, RED)] {
            panel(u, 26, 1, Height::Full, color);
        }
        panel(0, 30, 3, Height::Quad, RED);
    } else {
        // Blue crossroads sign, or a red bar across a dead-end stem.
        let end = matches!(icon, Sign::DeadEnd);
        for (u, color) in [(0, BLUE), (1, WHITE), (2, BLUE)] {
            panel(u, 21, 1, Height::Full, color);
            if !end {
                panel(u, 26, 1, Height::Full, color);
            }
        }
        panel(0, 25, 3, Height::Quad, if end { RED } else { WHITE });
        if end {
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
    let size = span(spec);
    let mut mount = |d: usize, across: i32, along: i32, icon: Option<Sign>| {
        let icon = icon.filter(|_| settings.signs);
        if icon.is_none() && !settings.streetlights {
            return;
        }
        let [x, z, _, _] = rotate(size, d, across, along, 1, 1);
        let [ox, oz] = spec.origin;
        // A curved sidewalk can continue into a different routing cell.
        // Keep the entire four-stud bracket and sign with the post.
        if !(0..8).contains(&(x - ox))
            || !(0..8).contains(&(z - oz))
            || across % 8 > 4
            || (icon.is_some() && along % 8 == 0)
            || (across == 0 && spec.verges[(d + 3) % 4])
            || street(spec, x, z, 0) != Some(WALK)
            || approach(spec, x, z, settings.path_width)
        {
            return;
        }
        let y = spec.heights[((z - oz) / 2 * 4 + (x - ox) / 2) as usize] + 1;
        let mut place =
            |name, [u, h, v]: [i32; 3], [w, depth]: [i32; 2], shape: Shape, height, color| {
                let [x, z, w, depth] = rotate(size, d, across + u, along + v, w, depth);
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
        if let Some(icon) = icon {
            place(
                "sign",
                [0, 20, -1],
                [4, 2],
                Shape::Brick,
                Height::Quad,
                TRIM,
            );
            sign(icon, |x, h, width, height, color| {
                place("sign", [x, h, -1], [width, 1], Shape::Brick, height, color)
            });
        }
        if settings.streetlights {
            let top = 20 + i32::from(icon.is_some());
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
    };

    if let Some(curve) = spec.curve {
        if !(settings.streetlights || settings.signs && spec.switchback) {
            return;
        }
        // Walk in from both ends of the bend. The driver's right sidewalk
        // follows the larger radius on left turns and the smaller on right.
        let [sx, sz] = curve.arms;
        let length = curve.length();
        for (from_x, arm, left) in [
            (true, if sx > 0 { 1 } else { 3 }, sx == sz),
            (false, if sz > 0 { 2 } else { 0 }, sx != sz),
        ] {
            let mut lamp = |t: f64, right: bool, icon| {
                let along = if from_x { t } else { length - t };
                let side = if right == left { 15.5 } else { -15.5 };
                let [x, z] = curve.point(along, side).map(|p| p.floor() as i32);
                let d = if right { arm } else { (arm + 2) % 4 };
                let [u, v, _, _] = rotate(size, (4 - d) % 4, x, z, 1, 1);
                mount(d, u, v, icon);
            };
            // Share the two approach lamps with any chevrons. On the
            // diagonal, stagger a second lamp on the opposite sidewalk.
            lamp(8., true, spec.switchback.then_some(Sign::Chevron { left }));
            if curve.reach == 2 {
                lamp(45., false, None);
            } else if from_x {
                // Both approaches share the lamp outside the apex.
                lamp(length / 2., left, None);
            }
        }
        return;
    }

    let arms = spec.exits.iter().filter(|&&w| w != 0).count();
    for (d, &width) in spec.exits.iter().enumerate() {
        // Leave narrower sidewalks, paths and door landings unobstructed.
        if width < 24 {
            continue;
        }
        let across = (size - i32::from(width)) / 2;
        let bend = arms == 2 && spec.exits[(d + 2) % 4] == 0;
        if arms == 2 && !spec.switchback && spec.exits.iter().all(|&w| w == 0 || w == width) {
            if bend {
                // On an unsigned corner, light the outside of the bend.
                if spec.exits[(d + 1) % 4] != 0 {
                    let radius = CELL_STUDS - across;
                    let mid = (radius.pow(2) / 2).isqrt();
                    mount(d, LAST - mid, mid, None);
                }
            } else if (d >= 2) == spec.alternate_side {
                // Keep one pole at the centre of each straight cell.
                let along = CELL_STUDS / 2 - i32::from(d == 1 || d == 2);
                mount(d, across, along, None);
            }
            continue;
        }
        let along = if bend || arms != 2 { 2 } else { 12 };
        let icon = match arms {
            1 => Some(Sign::DeadEnd),
            2 if bend && spec.switchback => Some(Sign::Chevron {
                left: spec.exits[(d + 1) % 4] != 0,
            }),
            2 => None,
            _ if spec.roundabout => Some(Sign::Yield),
            _ => Some(Sign::Junction),
        };
        mount(d, across, along, icon);
    }
}

#[test]
fn curved_lamps_fit_their_plots_and_chevrons_point_to_the_exit() {
    use crate::roads::Curve;
    let check = |curve: Curve| {
        let [sx, sz] = curve.arms;
        let mut s = super::tests::spec([0; 4]);
        s.switchback = true;
        let mut lamps = 0;
        let mut signs = [0; 2];
        for cell in curve.cells() {
            s.curve = Some(Curve { cell, ..curve });
            for i in 0..16 {
                let [ox, oz] = [8 * (i % 4), 8 * (i / 4)];
                s.origin = [ox, oz];
                let mut parts = Vec::new();
                furnish(&s, RoadSettings::default(), &mut parts);
                let mut base = None;
                for p in parts {
                    let b = BrickId::try_from(p.brick_id).unwrap().decode();
                    let [x, y, z] = p.at;
                    assert!(x >= 0 && x + i32::from(b.studs_x) <= 8);
                    assert!(z >= 0 && z + i32::from(b.studs_z) <= 8);
                    if y == 1 {
                        assert_eq!(street(&s, ox + x, oz + z, 0), Some(WALK));
                    }
                    lamps += i32::from(b.emission > 0);
                    // Follow the dark stripe from the bottom row to the arrow tip.
                    if !p.key.starts_with("sign-") || b.color >= 0x800000 {
                        continue;
                    }
                    if y == 22 {
                        base = Some([x, z]);
                    } else if y == 26 {
                        let (axis, right, exit) = match cell {
                            [u, 0] if u == sx * curve.reach => (1, -sx, sz),
                            [0, v] if v == sz * curve.reach => (0, sz, sx),
                            _ => panic!("chevron off the approach"),
                        };
                        let start = base.unwrap()[axis];
                        let side = s.origin[axis] + start - CELL_STUDS / 2;
                        assert!((12..=16).contains(&(side * right)));
                        assert_eq!([x, z][axis] - start, 2 * exit);
                        signs[axis] += 1;
                    }
                }
            }
        }
        assert_eq!(lamps, if curve.reach == 1 { 3 } else { 4 });
        assert_eq!(signs, [1; 2]);
    };
    for reach in [1, 2] {
        for arms in [[1, 1], [1, -1], [-1, 1], [-1, -1]] {
            check(Curve {
                arms,
                cell: [0; 2],
                reach,
                switchback: true,
                level: 10,
                tips: [10; 2],
            });
        }
    }
}
