//! Paint junctions in stud coordinates, then pack each 8×8 plot
//! separately. Sidewalks and stripes replace asphalt at the same elevation.
mod furniture;
pub(super) use furniture::furnish;

use super::{Spec, CELL_STUDS, ISLAND_RADIUS, RING_LANE_RADIUS, ROUNDABOUT_STUDS};
use crate::RoadSettings;
use frustum_brick::{
    id::{BrickId, Parameters},
    Height, Shape,
};
use frustum_content::{Placement, RoadStyle};

const CENTRE: i32 = CELL_STUDS / 2;
const LAST: i32 = CELL_STUDS - 1;
const RING_CENTRE: i32 = ROUNDABOUT_STUDS / 2;

fn span(spec: &Spec) -> i32 {
    if spec.roundabout {
        ROUNDABOUT_STUDS
    } else {
        CELL_STUDS
    }
}

pub(super) const WALK: u32 = 0xbfc6cc;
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

// Sidewalks grow through a taper from a local street to a main road.
// Once each is four studs wide, all extra width goes to the two lanes.
pub(super) fn carriageway(width: i32) -> i32 {
    width - ((width - 8) / 2).clamp(0, 8)
}

// Distances from the inside corner, measured at stud centres in half
// studs so a curve agrees exactly on native and Wasm. Its centreline
// radius is 16 studs and the default lane centres have radii 10 and 22.
fn bend(u: i32, v: i32, a: i32, b: i32, road: u32) -> Option<u32> {
    // Interpolate the two radii without rounding a taper to whole studs.
    // Rounding before the radius test can leave holes in a narrow walk.
    let r2 = (2 * u + 1).pow(2) + (2 * v + 1).pow(2);
    let span = (u + v).max(1);
    let mix = |x: i32, y: i32| if u + v == 0 { x.max(y) } else { x * u + y * v };
    // The optional 8-stud lanes need one extra stud on the outside for
    // a car's front corners. The default 12-stud lanes have room already.
    let flare = if a == 24 && b == 24 && u.max(v) < CENTRE + carriageway(a) / 2 {
        2 * span
    } else {
        0
    };
    let within = |width: i32, flare: i32| {
        let centre = CELL_STUDS * span;
        ((centre - width).pow(2)..(centre + width + flare).pow(2)).contains(&(r2 * span.pow(2)))
    };
    let width = mix(a, b);
    if !within(width, flare) {
        return None;
    }
    if !within(mix(carriageway(a), carriageway(b)), flare) {
        Some(WALK)
    } else if a.min(b) >= 16
        && within(2 * span, 0)
        && ((2..6).contains(&u.min(v)) || u.abs_diff(v) <= 2)
    {
        Some(DASH)
    } else {
        Some(if width < 8 * span { PATH } else { road })
    }
}

// Use half studs throughout, sampling the centres of the same pixels
// for the annulus, island and plot reservations.
fn ring_radius_squared(x: i32, z: i32) -> i32 {
    let last = ROUNDABOUT_STUDS - 1;
    (2 * x - last).pow(2) + (2 * z - last).pow(2)
}

pub(super) fn roundabout_plot(origin: [i32; 2]) -> bool {
    // All four approach mouths also lie in plots touched by the circle.
    let [x, z] = origin.map(|a| RING_CENTRE.clamp(a, a + crate::PLOT_STUDS - 1));
    ring_radius_squared(x, z) < ROUNDABOUT_STUDS.pow(2)
}

pub(super) fn roundabout(exits: [u8; 4], x: i32, z: i32, road: u32) -> Option<u32> {
    let c = RING_CENTRE;
    let last = ROUNDABOUT_STUDS - 1;
    let dx = (x - c).max(c - 1 - x);
    let dz = (z - c).max(c - 1 - z);
    // Rotate each quadrant to face north. The arrow now points west.
    let (arm, stripe) = if dz > dx {
        if z < c {
            (0, x)
        } else {
            (2, last - x)
        }
    } else if x >= c {
        (1, z)
    } else {
        (3, last - z)
    };
    let across = dx.min(dz);
    let along = dx.max(dz);
    let r2 = ring_radius_squared(x, z);
    let yellow = 2 * (ISLAND_RADIUS + 2);
    if (yellow.pow(2)..(yellow + 4).pow(2)).contains(&r2) {
        return Some(DASH);
    }
    let lane = RING_LANE_RADIUS as i32;
    let wing = (along - lane).max(lane - 1 - along);
    let tip = c - 6;
    if wing == 0 && (tip..c + 6).contains(&stripe)
        || wing <= 2 && (tip + wing..tip + wing + 2).contains(&stripe)
    {
        return Some(CROSSING);
    }

    // Keep four studs of sidewalk around the outside. Leave each arm
    // straight across the zebra crossing, then flare it into the ring.
    let radius = c - 4;
    if r2 < (2 * radius).pow(2) {
        return Some(road);
    }
    let width = i32::from(exits[arm]);
    if width > 0 {
        let half = carriageway(width) / 2;
        let flare = (radius - along).max(0) / 2;
        if across < half + flare {
            let crossing = width >= 16
                && (c - 3..c - 1).contains(&along)
                && across < half - 1
                && stripe % 2 == 1;
            return Some(if crossing { CROSSING } else { road });
        }
        if across < width / 2 + flare {
            return Some(WALK);
        }
    }
    (r2 < ROUNDABOUT_STUDS.pow(2)).then_some(WALK)
}

fn street(spec: &Spec, x: i32, z: i32, road: u32) -> Option<u32> {
    if spec.roundabout {
        return roundabout(spec.exits, x, z, road);
    }
    if let Some(curve) = spec.curve {
        let (distance, dash) = curve.stripe([x, z]);
        return if distance >= f64::from(CELL_STUDS / 2) {
            None
        } else if distance >= f64::from(carriageway(CELL_STUDS) / 2) {
            Some(WALK)
        } else {
            Some(if dash { DASH } else { road })
        };
    }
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

    // Match the inside curb of a bend where two main roads meet.
    let vertical = if z < CENTRE { n } else { s };
    let horizontal = if x < CENTRE { w } else { e };
    if vertical == horizontal
        && vertical >= 24
        && (carriageway(vertical) / 2..vertical / 2).contains(&dx.min(dz))
    {
        let r2 = (LAST - 2 * dx).pow(2) + (LAST - 2 * dz).pow(2);
        let radius = CELL_STUDS - carriageway(vertical);
        return Some(if r2 < radius.pow(2) { WALK } else { road });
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
            && (CENTRE - 3..CENTRE - 1).contains(&along)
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
        let near = (CENTRE.pow(2) / 2).isqrt();
        let far = CELL_STUDS - near;
        (if e { far } else { near }, if s { far } else { near })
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

pub(super) fn pave(spec: &Spec, settings: RoadSettings, fixtures: &[Placement]) -> Vec<Placement> {
    // Smooth tiles have no top studs. Split out only the cells immediately
    // under a fixture and use studded plates there before merging rectangles.
    let mut mounts = [[false; 8]; 8];
    for part in fixtures {
        let [x, y, z] = part.at;
        if y != spec.heights[(z / 2 * 4 + x / 2) as usize] + 1 {
            continue;
        }
        let brick = BrickId::try_from(part.brick_id).unwrap().decode();
        for row in &mut mounts[z as usize..(z + i32::from(brick.studs_z)) as usize] {
            row[x as usize..(x + i32::from(brick.studs_x)) as usize].fill(true);
        }
    }
    let road = surface(spec);
    let last = span(spec) - 1;
    pack(settings, |i, j| {
        let x = spec.origin[0] + i as i32;
        let z = spec.origin[1] + j as i32;
        // A verge separates unrelated roads. It may trim a sidewalk,
        // never the carriageway or the path to a building entrance.
        let verge = [z == 0, x == last, z == last, x == 0]
            .into_iter()
            .zip(spec.verges)
            .any(|(edge, verge)| edge && verge);
        street(spec, x, z, road)
            .filter(|&rgb| rgb != WALK || !verge)
            .or_else(|| approach(spec, x, z, settings.path_width).then_some(PATH))
            .map(|rgb| (spec.heights[j / 2 * 4 + i / 2], rgb, mounts[j][i]))
    })
}

pub(super) fn landing(axis: usize, start: i32, end: i32, settings: RoadSettings) -> Vec<Placement> {
    pack(settings, |i, j| {
        (start..end)
            .contains(&([i, j][axis] as i32))
            .then_some((0, PATH, false))
    })
}

fn pack(
    settings: RoadSettings,
    pixel: impl Fn(usize, usize) -> Option<(i32, u32, bool)>,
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
            let Some((y, rgb, mount)) = cells[z][x] else {
                continue;
            };
            let (mut width, mut depth) = (1, 1);
            let mut span = limit(x) - x;
            for (j, row) in cells[z..limit(z)].iter().enumerate() {
                span = row[x..x + span]
                    .iter()
                    .take_while(|&&v| v == Some((y, rgb, mount)))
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
            if !mount {
                p.shape_type = Shape::Tile as u8;
            }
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

    pub(super) fn spec(exits: [u8; 4]) -> Spec {
        Spec {
            curve: None,
            alternate_side: false,
            origin: [0; 2],
            verges: [false; 4],
            exits,
            hub: *exits.iter().max().unwrap(),
            approach: None,
            heights: [0; 16],
            style: RoadStyle::Asphalt,
            transition: None,
            roundabout: false,
            bridge: false,
            tunnel: false,
            switchback: false,
        }
    }

    #[test]
    fn all_exits_join_across_plot_boundaries_including_mixed_widths() {
        // Flood from the first paved stud. Every arm must reach every other
        // through a shared edge, even on a two-stud curved path.
        const WIDTHS: [u8; 8] = [0, 2, 4, 6, 8, 16, 24, 32];
        const N: usize = CELL_STUDS as usize;
        for widths in 1..WIDTHS.len().pow(4) {
            let exits =
                std::array::from_fn(|i| WIDTHS[widths / WIDTHS.len().pow(i as u32) % WIDTHS.len()]);
            let s = spec(exits);
            let mut cells: [[bool; N]; N] = std::array::from_fn(|z| {
                std::array::from_fn(|x| street(&s, x as i32, z as i32, 1).is_some())
            });
            let mut visit = Vec::new();
            for (i, &w) in exits.iter().enumerate() {
                let half = usize::from(w / 2);
                for a in N / 2 - half..N / 2 + half {
                    let (x, z) = [(a, 0), (N - 1, a), (a, N - 1), (0, a)][i];
                    assert!(cells[z][x], "{exits:?} at {x},{z}");
                    if visit.is_empty() {
                        visit.push((x, z));
                    }
                }
            }
            while let Some((x, z)) = visit.pop() {
                if x < N && z < N && cells[z][x] {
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
    fn two_twelve_stud_lanes_between_four_stud_sidewalks() {
        let w = RoadSettings::default().main_road_width;
        let north = spec([w, 0, w, 0]);
        let east = spec([0, w, 0, w]);
        for x in 0..32 {
            for z in 0..32 {
                let rgb = street(&north, x, z, 1).unwrap();
                assert_eq!(street(&east, z, x, 1), Some(rgb));
                assert_eq!(rgb == WALK, !(4..28).contains(&x));
                assert_eq!(
                    rgb == DASH,
                    (15..17).contains(&x) && (2..6).contains(&(z % 8))
                );
            }
        }
    }

    #[test]
    fn six_stud_cars_can_turn_in_both_lanes() {
        // Sweep a 6×12 stud rectangle around both lane centres at the
        // northwest corner. Include the overhang beyond the front wheels.
        for (w, lanes) in [(32, [10., 22.]), (24, [12., 20.])] {
            for exits in [[w, 0, 0, w], [w, w, 0, w], [w, 0, w, w], [w; 4]] {
                let turn = spec(exits);
                for degree in 0..=90 {
                    let (sin, cos) = f64::from(degree).to_radians().sin_cos();
                    for lane in lanes {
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
    }

    #[test]
    fn six_by_twelve_cars_clear_both_curbs_across_multi_cell_turns() {
        use crate::roads::Curve;
        for reach in [1, 2] {
            for arms in [[1, 1], [1, -1], [-1, 1], [-1, -1]] {
                let curve = Curve {
                    arms,
                    cell: [0; 2],
                    reach,
                    level: 50,
                    tips: [60, 40],
                    switchback: false,
                };
                let mut s = spec([0; 4]);
                let mut sample = |p: [f64; 2]| {
                    let [x, z] = p.map(|a| a.floor() as i32);
                    let cell = [x, z].map(|a| a.div_euclid(CELL_STUDS));
                    if !curve.cells().any(|c| c == cell) {
                        // The ends of a car can overhang the approach seam.
                        return None;
                    }
                    s.curve = Some(Curve { cell, ..curve });
                    street(&s, x.rem_euclid(CELL_STUDS), z.rem_euclid(CELL_STUDS), 1)
                };
                for i in 0..=180 {
                    let t = curve.length() * f64::from(i) / 180.;
                    for lane in [-6., 6.] {
                        let centre = curve.point(t, lane);
                        let outside = curve.point(t, lane + 1.);
                        let [x, z] = [outside[0] - centre[0], outside[1] - centre[1]];
                        for side in [-3., 3.] {
                            for end in -6..=6 {
                                let p = [
                                    centre[0] + side * x - f64::from(end) * z,
                                    centre[1] + side * z + f64::from(end) * x,
                                ];
                                let [u, v] =
                                    std::array::from_fn(|a| (p[a] - 16.) * f64::from(arms[a]));
                                if u.max(v) < f64::from(32 * reach + 16) {
                                    assert!(matches!(sample(p), Some(1 | DASH)), "{curve:?} {p:?}");
                                }
                            }
                        }
                    }
                }
            }
        }
    }

    #[test]
    fn roundabout_keeps_its_exits_and_a_clear_circulating_lane() {
        for exits in [[32; 4], [32, 32, 32, 0], [32, 8, 32, 32]] {
            let mut s = spec(exits);
            s.roundabout = true;
            // Match the exact throat of each approach, including a single
            // lane or the continuous sidewalk on the closed side of a T.
            for t in 0..64 {
                for (i, [x, z]) in [[t, 0], [63, t], [63 - t, 63], [0, 63 - t]]
                    .into_iter()
                    .enumerate()
                {
                    let width = i32::from(exits[i]);
                    let across = (t - 32).max(31 - t);
                    let pixel = street(&s, x, z, 1);
                    assert_eq!(pixel == Some(1), across < carriageway(width) / 2);
                    if width == 32 {
                        assert_eq!(pixel == Some(WALK), (12..16).contains(&across));
                        assert_eq!(pixel.is_some(), across < 16);
                    }
                }
            }
            for (x, z) in [(26, 14), (49, 26), (37, 49), (14, 37)] {
                assert_eq!(street(&s, x, z, 1), Some(CROSSING));
            }
            // Two studs of asphalt separate the arrowhead from the yellow circle.
            assert_eq!(street(&s, 29, 17, 1), Some(CROSSING));
            assert_eq!(street(&s, 29, 18, 1), Some(1));
            assert_eq!(street(&s, 30, 19, 1), Some(1));
            assert_eq!(street(&s, 32, 21, 1), Some(DASH));
            assert_eq!(street(&s, 21, 2, 1), Some(CROSSING));
            for ox in (0..64).step_by(8) {
                for oz in (0..64).step_by(8) {
                    let used =
                        (ox..ox + 8).any(|x| (oz..oz + 8).any(|z| street(&s, x, z, 1).is_some()));
                    assert_eq!(used, roundabout_plot([ox, oz]));
                }
            }
            // Sweep a 6×12 vehicle around the full ring, including the
            // side facing a missing or narrower arm of the junction.
            for degree in 0..360 {
                let (sin, cos) = f64::from(degree).to_radians().sin_cos();
                for side in -3..=3 {
                    for end in -6..=6 {
                        let r = RING_LANE_RADIUS + f64::from(side);
                        let t = f64::from(end);
                        let x = (32. + r * cos - t * sin).floor() as i32;
                        let z = (32. + r * sin + t * cos).floor() as i32;
                        assert!(matches!(street(&s, x, z, 1), Some(1 | DASH | CROSSING)));
                        assert!(ring_radius_squared(x, z) >= (2 * ISLAND_RADIUS).pow(2));
                    }
                }
            }
        }
    }

    #[test]
    fn lamps_and_signs_stand_on_their_own_tile_and_clear_the_footway() {
        for (exits, roundabout, switchback) in [
            ([32; 4], true, false),
            ([32, 32, 32, 0], true, false),
            ([32, 8, 32, 32], true, false),
            ([32, 32, 0, 0], false, true),
            ([32, 32, 0, 0], false, false),
            ([24, 0, 0, 24], false, false),
            ([32, 8, 32, 0], false, false),
            ([0, 0, 32, 0], false, false),
            ([24, 0, 24, 0], false, false),
            ([0, 32, 0, 32], false, false),
            ([8; 4], false, false),
        ] {
            let mut s = spec(exits);
            s.roundabout = roundabout;
            s.switchback = switchback;
            if exits == [0, 32, 0, 32] {
                s.heights = std::array::from_fn(|i| (i % 4) as i32);
            }
            for flags in 0..4 {
                let settings = RoadSettings {
                    streetlights: flags & 1 != 0,
                    signs: flags & 2 != 0,
                    ..RoadSettings::default()
                };
                let (mut lamps, mut signs, mut island) = (0, false, false);
                for ox in (0..span(&s)).step_by(8) {
                    for oz in (0..span(&s)).step_by(8) {
                        s.origin = [ox, oz];
                        let mut fixtures = Vec::new();
                        furnish(&s, settings, &mut fixtures);
                        let mut parts = pave(&s, settings, &fixtures);
                        parts.extend(fixtures);
                        let mut cells = std::collections::BTreeSet::new();
                        for p in &parts {
                            let id = BrickId::try_from(p.brick_id).unwrap();
                            let design = id.decode();
                            let [x, y, z] = p.at;
                            lamps += usize::from(design.emission == 6);
                            signs |= p.key.starts_with("sign-");
                            island |= p.key.starts_with("island-");
                            let floor = s.heights[(z / 2 * 4 + x / 2) as usize];
                            if p.key.starts_with("island-") {
                                assert!(y > floor);
                            } else if !p.key.starts_with("road-") && y <= floor + 18 {
                                assert_eq!([design.studs_x, design.studs_z], [1, 1]);
                                assert_eq!(street(&s, ox + x, oz + z, 0), Some(WALK));
                                assert!(cells.contains(&[x, y - 1, z]));
                            }
                            for u in x..x + i32::from(design.studs_x) {
                                for v in z..z + i32::from(design.studs_z) {
                                    assert!((0..8).contains(&u) && (0..8).contains(&v));
                                    for h in y..y + id.brick().unwrap().height_layers() {
                                        assert!(cells.insert([u, h, v]), "{p:?}");
                                    }
                                }
                            }
                        }
                    }
                }
                assert_eq!(island, roundabout);
                let main = exits.iter().filter(|&&w| w >= 24).count();
                let unsigned = exits.iter().filter(|&&w| w > 0).count() == 2 && !switchback;
                let count = if unsigned { 1 } else { main };
                assert_eq!(lamps, if settings.streetlights { count } else { 0 });
                assert_eq!(signs, settings.signs && main > 0 && !unsigned);
            }
        }
    }

    #[test]
    fn grade_and_paint_survive_packing_without_overlap() {
        let mut s = spec([32, 8, 32, 0]);
        s.transition = Some((RoadStyle::Gravel, 50));
        let mixed = surface(&s);
        s.style = RoadStyle::Gravel;
        s.transition = Some((RoadStyle::Asphalt, 50));
        assert_eq!(surface(&s), mixed);
        assert_eq!(street(&s, 5, 1, mixed), Some(CROSSING));
        assert_eq!(street(&s, 0, 5, mixed), Some(WALK));
        assert_eq!(street(&s, 31, 14, mixed), Some(mixed));
        s.heights = std::array::from_fn(|i| (i / 4) as i32);
        for origin in (0..4).flat_map(|x| (0..4).map(move |z| [8 * x, 8 * z])) {
            s.origin = origin;
            let mut mask = [[false; 8]; 8];
            for tile in pave(&s, RoadSettings::default(), &[]) {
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
        let mut s = spec([0, 32, 0, 32]);
        s.approach = Some(([3, 16], 2));
        assert!(!approach(&s, 3, 15, 4));
        assert!(approach(&s, 3, 16, 4));
        assert!(approach(&s, 16, 16, 4));
        assert_eq!(street(&s, 3, 16, 1), Some(DASH));
        s.origin = [0, 16];
        let with_path = pave(&s, RoadSettings::default(), &[]);
        s.approach = None;
        assert_eq!(with_path, pave(&s, RoadSettings::default(), &[]));

        // A two-stud path would miss the centre of a rounded bend.
        let mut narrow = spec([2, 2, 0, 0]);
        narrow.approach = Some(([1, 32], 0));
        assert!(approach(&narrow, 0, 31, 2));
        assert!(approach(&narrow, 20, 11, 2));
        assert_eq!(street(&narrow, 20, 11, 1), Some(PATH));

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
        let mut lane = spec([32, 0, 32, 0]);
        lane.origin = [0, 0];
        let merged = pave(&lane, RoadSettings::default(), &[]);
        assert_eq!(merged.len(), 2);
        assert_eq!(merged[0].at, [0, 0, 0]);
        assert_eq!(merged[1].at, [4, 0, 0]);
        assert_eq!(
            pave(
                &lane,
                RoadSettings {
                    merge_flat_tiles: false,
                    ..Default::default()
                },
                &[]
            )
            .len(),
            16
        );
    }
}
