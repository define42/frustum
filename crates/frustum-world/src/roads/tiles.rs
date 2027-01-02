//! Paint a 24×24 junction in stud coordinates, then pack each 8×8 plot
//! separately. Sidewalks and stripes replace asphalt at the same elevation.
use super::{Spec, CELL_STUDS};
use crate::RoadSettings;
use frustum_brick::{
    id::{BrickId, Parameters},
    Height, Shape,
};
use frustum_content::{Placement, RoadStyle};

const CENTRE: i32 = CELL_STUDS / 2;
const LAST: i32 = CELL_STUDS - 1;

const WALK: u32 = 0xbfc6cc;
pub(super) const PATH: u32 = 0xe1bb85;
const DASH: u32 = 0xffc936;
const CROSSING: u32 = 0xfbf9ee;

pub(super) fn color(style: RoadStyle) -> u32 {
    match style {
        RoadStyle::Asphalt => 0x414955,
        RoadStyle::Gravel => 0x877b68,
        RoadStyle::Sandstone => 0xc89260,
        RoadStyle::Cobblestone => 0x6a7480,
        RoadStyle::Snow => 0xa2b9cf,
        RoadStyle::Basalt => 0x352f3f,
    }
}

pub(super) fn surface(spec: &Spec) -> u32 {
    let Some((other, weight)) = spec.transition else {
        return color(spec.style);
    };
    let a = color(spec.style).to_be_bytes();
    let b = color(other).to_be_bytes();
    let w = u16::from(weight);
    u32::from_be_bytes(std::array::from_fn(|i| {
        ((u16::from(a[i]) * (100 - w) + u16::from(b[i]) * w + 50) / 100) as u8
    }))
}

// A 24-stud street leaves two 8-stud lanes between the sidewalks. An
// intermediate width in a taper shares any extra space between both walks.
fn carriageway(width: i32) -> i32 {
    if width <= 8 {
        width
    } else {
        (width + 8) / 2
    }
}

// Distances from the inside corner, measured at stud centres in half
// studs so a curve agrees exactly on native and Wasm. Its centreline
// radius is 12 studs and its two lane centres have radii 8 and 16.
fn bend(u: i32, v: i32, a: i32, b: i32, road: u32) -> Option<u32> {
    // Interpolate the two radii without rounding a taper to whole studs.
    // Rounding before the radius test can leave holes in a narrow walk.
    let r2 = (2 * u + 1).pow(2) + (2 * v + 1).pow(2);
    let span = (u + v).max(1);
    let mix = |x: i32, y: i32| if u + v == 0 { x.max(y) } else { x * u + y * v };
    let within = |width: i32| {
        let centre = CELL_STUDS * span;
        ((centre - width).pow(2)..(centre + width).pow(2)).contains(&(r2 * span.pow(2)))
    };
    let width = mix(a, b);
    // Widen the outside sidewalk with the carriageway wherever the bend
    // has a spare stud. Keep its two straight approaches exactly 24 wide.
    let main = a.min(b) == CELL_STUDS;
    let outer_walk = main && u.max(v) < LAST && (48 * 48..50 * 50).contains(&r2);
    if !within(width) && !outer_walk {
        return None;
    }
    // Leave an extra stud on the outside of a full-width bend for the
    // swing of a car's front corners, away from the straight approaches.
    let flare = main && u.max(v) < 20 && (40 * 40..42 * 42).contains(&r2);
    if !within(mix(carriageway(a), carriageway(b))) && !flare {
        Some(WALK)
    } else if a.min(b) >= 16 && within(2 * span) && (2..6).contains(&u.min(v)) {
        Some(DASH)
    } else {
        Some(if width < 8 * span { PATH } else { road })
    }
}

fn street(spec: &Spec, x: i32, z: i32, road: u32) -> Option<u32> {
    let [n, e, s, w] = spec.exits.map(i32::from);
    let arms = spec.exits.iter().filter(|&&width| width != 0).count();
    let dx = (x - CENTRE).max(CENTRE - 1 - x);
    let dz = (z - CENTRE).max(CENTRE - 1 - z);
    if arms == 2 {
        if n + s != 0 && e + w != 0 {
            let u = if e != 0 { LAST - x } else { x };
            let v = if s != 0 { LAST - z } else { z };
            return bend(u, v, n + s, e + w, road);
        }
        // Keep four studs straight on each approach and taper the middle.
        let (a, b, along, across) = if n == 0 { (w, e, x, dz) } else { (n, s, z, dx) };
        let span = CELL_STUDS - 7;
        let t = (along - 3).clamp(0, span);
        let half = (a * (span - t) + b * t + span) / (2 * span);
        if across >= half {
            return None;
        }
        return Some(if across >= (carriageway(2 * half) + 1) / 2 {
            WALK
        } else if half >= 7 && across == 0 && (2..6).contains(&(along % 8)) {
            DASH
        } else if half >= 4 {
            road
        } else {
            PATH
        });
    }

    // Round the inside curb at junctions. A square four-stud curb cuts
    // into the swept area of even a six-stud car turning in the near lane.
    let vertical = if z < CENTRE { n } else { s };
    let horizontal = if x < CENTRE { w } else { e };
    if vertical == CELL_STUDS && horizontal == CELL_STUDS && dx >= 8 && dz >= 8 {
        let r2 = (LAST - 2 * dx).pow(2) + (LAST - 2 * dz).pow(2);
        return Some(if r2 < 8 * 8 { WALK } else { road });
    }
    // A crossing spans the carriageway, leaving one stud of asphalt
    // between its stripes and each curb and between adjacent cells.
    let mut walk = false;
    let mut path = false;
    for (width, across, along, stripe) in [(vertical, dx, dz, x), (horizontal, dz, dx, z)] {
        if across >= width / 2 {
            continue;
        }
        let edge = carriageway(width) / 2;
        if width < 8 {
            path = true;
        } else if across >= edge {
            walk = true;
        } else if width >= 16
            && arms >= 3
            && (9..11).contains(&along)
            && across < edge - 1
            && stripe % 2 == 1
        {
            return Some(CROSSING);
        } else {
            return Some(road);
        }
    }
    if walk {
        return Some(WALK);
    }
    if path {
        return Some(PATH);
    }
    // Finish a dead end with a semicircle on the side without a strip.
    if arms == 1 {
        let r2 = (2 * dx + 1).pow(2) + (2 * dz + 1).pow(2);
        let width = i32::from(spec.hub);
        if r2 < width.pow(2) {
            return Some(if r2 >= carriageway(width).pow(2) {
                WALK
            } else if width >= 8 {
                road
            } else {
                PATH
            });
        }
    }
    None
}

// Rotate the entrance to face south. Proceed straight out, then turn
// towards the junction. At a bend, aim for its arc, since a narrow path
// can pass several studs away from the centre of the routing cell.
fn approach(spec: &Spec, x: i32, z: i32, width: u8) -> bool {
    let Some(([u, v], outward)) = spec.approach else {
        return false;
    };
    let [n, e, s, w] = spec.exits.map(|a| a != 0);
    let (a, b) = if n != s && e != w {
        // The nearest grid point on the arc midway through the turn.
        (if e { 16 } else { 8 }, if s { 16 } else { 8 })
    } else {
        (CENTRE, CENTRE)
    };
    let (x, z, u, v, a, b) = match outward {
        0 => (x, LAST - z, u, CELL_STUDS - v, a, CELL_STUDS - b),
        1 => (z, x, v, u, b, a),
        2 => (x, z, u, v, a, b),
        _ => (z, LAST - x, v, CELL_STUDS - u, b, CELL_STUDS - a),
    };
    let half = i32::from(width / 2);
    let turn = (b - half).max(v);
    (v..turn + 2 * half).contains(&z)
        && ((u - half..u + half).contains(&x)
            || z >= turn && (a.min(u) - half..a.max(u) + half).contains(&x))
}

pub(super) fn pave(spec: &Spec, settings: RoadSettings) -> Vec<Placement> {
    let road = surface(spec);
    pack(settings, |i, j| {
        let x = spec.origin[0] + i as i32;
        let z = spec.origin[1] + j as i32;
        // A verge separates unrelated roads. It may trim a sidewalk,
        // never the carriageway or the path to a building entrance.
        let verge = [z == 0, x == LAST, z == LAST, x == 0]
            .into_iter()
            .zip(spec.verges)
            .any(|(edge, verge)| edge && verge);
        street(spec, x, z, road)
            .filter(|&rgb| rgb != WALK || !verge)
            .or_else(|| approach(spec, x, z, settings.path_width).then_some(PATH))
            .map(|rgb| (spec.heights[j / 2 * 4 + i / 2], rgb))
    })
}

pub(super) fn landing(axis: usize, start: i32, end: i32, settings: RoadSettings) -> Vec<Placement> {
    pack(settings, |i, j| {
        (start..end)
            .contains(&([i, j][axis] as i32))
            .then_some((0, PATH))
    })
}

fn pack(
    settings: RoadSettings,
    pixel: impl Fn(usize, usize) -> Option<(i32, u32)>,
) -> Vec<Placement> {
    let mut cells: [[_; 8]; 8] = std::array::from_fn(|z| std::array::from_fn(|x| pixel(x, z)));
    // Find the largest rectangle anchored at each unused stud. Unmerged
    // grids keep 2×2 terrain subdivisions, split further for narrow stripes.
    let limit = |n: usize| {
        if settings.merge_flat_tiles {
            8
        } else {
            n / 2 * 2 + 2
        }
    };
    let mut parts = Vec::new();
    for z in 0..8 {
        for x in 0..8 {
            let Some((y, rgb)) = cells[z][x] else {
                continue;
            };
            let (mut width, mut depth) = (1, 1);
            let mut span = limit(x) - x;
            for (j, row) in cells[z..limit(z)].iter().enumerate() {
                span = row[x..x + span]
                    .iter()
                    .take_while(|&&v| v == Some((y, rgb)))
                    .count();
                if span == 0 {
                    break;
                }
                if span * (j + 1) > width * depth {
                    (width, depth) = (span, j + 1);
                }
            }
            for row in &mut cells[z..z + depth] {
                row[x..x + width].fill(None);
            }
            let mut p = Parameters::new(width as u8, depth as u8, rgb);
            p.shape_type = Shape::Tile as u8;
            p.height = Height::Quad;
            parts.push(Placement {
                key: format!("road-{x}-{z}"),
                brick_id: BrickId::encode(p).expect("opaque road tile").raw(),
                at: [x as i32, y, z as i32],
                swing: 0,
            });
        }
    }
    parts
}

#[cfg(test)]
mod tests {
    use super::*;

    fn spec(exits: [u8; 4]) -> Spec {
        Spec {
            origin: [0; 2],
            verges: [false; 4],
            exits,
            hub: *exits.iter().max().unwrap(),
            approach: None,
            heights: [0; 16],
            style: RoadStyle::Asphalt,
            transition: None,
        }
    }

    #[test]
    fn all_exits_join_across_plot_boundaries_including_mixed_widths() {
        // Flood from the first paved stud. Every arm must reach every other
        // through a shared edge, even on a two-stud curved path.
        for widths in 1..7usize.pow(4) {
            let exits =
                std::array::from_fn(|i| [0, 2, 4, 6, 8, 16, 24][widths / 7usize.pow(i as u32) % 7]);
            let s = spec(exits);
            let mut cells: [[bool; 24]; 24] = std::array::from_fn(|z| {
                std::array::from_fn(|x| street(&s, x as i32, z as i32, 1).is_some())
            });
            let mut visit = Vec::new();
            for (i, &w) in exits.iter().enumerate() {
                for a in 12 - w / 2..12 + w / 2 {
                    let a = usize::from(a);
                    let (x, z) = [(a, 0), (23, a), (a, 23), (0, a)][i];
                    assert!(cells[z][x], "{exits:?} at {x},{z}");
                    if visit.is_empty() {
                        visit.push((x, z));
                    }
                }
            }
            while let Some((x, z)) = visit.pop() {
                if x < 24 && z < 24 && cells[z][x] {
                    cells[z][x] = false;
                    visit.extend([
                        (x + 1, z),
                        (x, z + 1),
                        (x.wrapping_sub(1), z),
                        (x, z.wrapping_sub(1)),
                    ]);
                }
            }
            assert!(cells.iter().flatten().all(|&b| !b), "{exits:?}");
        }
    }

    #[test]
    fn two_eight_stud_lanes_leave_room_for_six_stud_cars() {
        let straight = spec([24, 0, 24, 0]);
        for x in 0..24 {
            for z in 0..24 {
                let rgb = street(&straight, x, z, 1).unwrap();
                assert_eq!(rgb == WALK, !(4..20).contains(&x));
            }
        }
        // Sweep a 6×12 stud rectangle around both lane centres at the
        // northwest corner. Include the overhang beyond the front wheels.
        for exits in [[24, 0, 0, 24], [24, 24, 0, 24], [24, 24, 24, 24]] {
            let turn = spec(exits);
            for degree in 0..=90 {
                let (sin, cos) = f64::from(degree).to_radians().sin_cos();
                for lane in [8., 16.] {
                    for side in -3..=3 {
                        for end in -6..=6 {
                            let radius = lane + f64::from(side);
                            let length = f64::from(end);
                            let x = (radius * cos - length * sin).floor() as i32;
                            let z = (radius * sin + length * cos).floor() as i32;
                            if x >= 0 && z >= 0 {
                                assert!(
                                    matches!(street(&turn, x, z, 1), Some(1 | DASH | CROSSING)),
                                    "{exits:?}, lane {lane}, {degree}° at {x},{z}"
                                );
                            }
                        }
                    }
                }
            }
        }
    }

    #[test]
    fn grade_and_paint_survive_packing_without_overlap() {
        let mut s = spec([24, 8, 24, 0]);
        s.transition = Some((RoadStyle::Gravel, 50));
        let mixed = surface(&s);
        s.style = RoadStyle::Gravel;
        s.transition = Some((RoadStyle::Asphalt, 50));
        assert_eq!(surface(&s), mixed);
        assert_eq!(street(&s, 5, 1, mixed), Some(CROSSING));
        assert_eq!(street(&s, 0, 5, mixed), Some(WALK));
        assert_eq!(street(&s, 23, 10, mixed), Some(mixed));
        s.heights = std::array::from_fn(|i| (i / 4) as i32);
        for origin in (0..3).flat_map(|x| (0..3).map(move |z| [8 * x, 8 * z])) {
            s.origin = origin;
            let mut mask = [[false; 8]; 8];
            for tile in pave(&s, RoadSettings::default()) {
                let [x, y, z] = tile.at;
                let p = BrickId::try_from(tile.brick_id).unwrap().decode();
                assert_eq!(p.height, Height::Quad);
                assert_eq!(p.shape_type, Shape::Tile as u8);
                for v in z..z + i32::from(p.studs_z) {
                    for u in x..x + i32::from(p.studs_x) {
                        assert_eq!(v / 2, y);
                        assert!(!std::mem::replace(&mut mask[v as usize][u as usize], true));
                        let rgb = street(&s, origin[0] + u, origin[1] + v, mixed).unwrap();
                        assert!(rgb
                            .to_be_bytes()
                            .into_iter()
                            .zip(p.color.to_be_bytes())
                            .all(|(a, b)| a.abs_diff(b) <= 2));
                    }
                }
            }
            assert!(mask.iter().flatten().all(|&b| b));
        }
    }

    #[test]
    fn path_starts_outside_door_and_main_road_markings_take_precedence() {
        let mut s = spec([0, 24, 0, 24]);
        s.approach = Some(([3, 12], 2));
        assert!(!approach(&s, 3, 11, 4));
        assert!(approach(&s, 3, 12, 4));
        assert!(approach(&s, 12, 12, 4));
        assert_eq!(street(&s, 3, 12, 1), Some(DASH));
        s.origin = [0, 8];
        let with_path = pave(&s, RoadSettings::default());
        s.approach = None;
        assert_eq!(with_path, pave(&s, RoadSettings::default()));

        // A two-stud path would miss the centre of a rounded bend.
        let mut narrow = spec([2, 2, 0, 0]);
        narrow.approach = Some(([1, 24], 0));
        assert!(approach(&narrow, 0, 23, 2));
        assert!(approach(&narrow, 15, 8, 2));
        assert_eq!(street(&narrow, 15, 8, 1), Some(PATH));

        for axis in 0..2 {
            let strip = landing(axis, 3, 7, RoadSettings::default());
            assert_eq!(strip.len(), 1);
            assert_eq!(strip[0].at, [[3, 0, 0], [0, 0, 3]][axis]);
            let p = BrickId::try_from(strip[0].brick_id).unwrap().decode();
            assert_eq!([p.studs_x, p.studs_z], [[4, 8], [8, 4]][axis]);
        }
    }

    #[test]
    fn level_streets_merge_only_when_requested() {
        let mut lane = spec([8, 0, 8, 0]);
        lane.origin = [8, 0];
        let merged = pave(&lane, RoadSettings::default());
        assert_eq!(merged.len(), 1);
        assert_eq!(merged[0].at, [0, 0, 0]);
        assert_eq!(
            pave(
                &lane,
                RoadSettings {
                    merge_flat_tiles: false,
                    ..Default::default()
                }
            )
            .len(),
            16
        );
    }
}
