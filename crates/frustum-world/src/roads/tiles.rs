//! Paint a 16×16 junction in stud coordinates, then pack each quadrant
//! separately. Sidewalks and stripes replace asphalt at the same elevation.
use super::Spec;
use crate::RoadSettings;
use frustum_brick::{
    id::{BrickId, Parameters},
    Height, Shape,
};
use frustum_content::{Placement, RoadStyle};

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

// Coordinates relative to the inside corner. Sample stud centres in half
// studs for a round bend with exact integer arithmetic on native and Wasm.
// The radius is always eight studs, even for narrow paths. Taper between
// different widths, reaching the specified width exactly at either exit.
fn bend(u: i32, v: i32, a: i32, b: i32, road: u32) -> Option<u32> {
    let width = if u + v == 0 {
        a.max(b)
    } else {
        (a * u + b * v) / (u + v)
    };
    let r2 = (2 * u + 1).pow(2) + (2 * v + 1).pow(2);
    let within = |w: i32| (16 - w).pow(2) <= r2 && r2 < (16 + w).pow(2);
    if !within(width) {
        None
    } else if width > 12 && !within(12) {
        Some(WALK)
    } else {
        Some(if width < 8 { PATH } else { road })
    }
}

fn street(spec: &Spec, x: i32, z: i32, road: u32) -> Option<u32> {
    let [n, e, s, w] = spec.exits.map(i32::from);
    let arms = spec.exits.iter().filter(|&&width| width != 0).count();
    // At a narrow bend a third path from a doorway needs the centre of
    // the junction paved. A round cut there could leave a gap in its path.
    let path_junction = spec.approach.is_some() && spec.hub < 8;
    if arms == 2 && n + s != 0 && e + w != 0 && !path_junction {
        let u = if e != 0 { 15 - x } else { x };
        let v = if s != 0 { 15 - z } else { z };
        return bend(u, v, n + s, e + w, road);
    }

    let dx = (x - 8).max(7 - x);
    let dz = (z - 8).max(7 - z);
    // Taper the middle of a straight road where it narrows to a lane.
    if arms == 2 && (n + s == 0 || e + w == 0) {
        let (a, b, along, across) = if n == 0 { (w, e, x, dz) } else { (n, s, z, dx) };
        let t = (along - 3).clamp(0, 9);
        let half = (a * (9 - t) + b * t + 9) / 18;
        if across >= half {
            return None;
        }
        let sidewalk = (half - 3).max(0) / 2;
        return Some(if across >= half - sidewalk {
            WALK
        } else if half >= 7 && across == 0 && (2..6).contains(&(along % 8)) {
            DASH
        } else if half >= 4 {
            road
        } else {
            PATH
        });
    }

    // At a junction the carriageway continues through any intersecting
    // sidewalk. A pedestrian path, in turn, ends at the edge of a sidewalk.
    let strips = [
        (if z < 8 { n } else { s }, dx, dz),
        (if x < 8 { w } else { e }, dz, dx),
    ];
    let mut walk = false;
    let mut path = false;
    for (width, across, along) in strips {
        if across >= width / 2 {
            continue;
        }
        if width < 8 {
            path = true;
        } else if width == 16 && across >= 6 {
            walk = true;
        } else if width == 16 && arms >= 3 && along >= 6 && across % 2 == 1 {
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
        if r2 < i32::from(spec.hub).pow(2) {
            return Some(match spec.hub {
                16 if r2 >= 12 * 12 => WALK,
                8.. => road,
                _ => PATH,
            });
        }
    }
    None
}

// Rotate the entrance to face south. Proceed straight out, then turn
// towards the centre. Never lay a tile on the inside of a door threshold.
fn approach(spec: &Spec, x: i32, z: i32, width: u8) -> bool {
    let Some(([u, v], outward)) = spec.approach else {
        return false;
    };
    let (x, z, u, v) = match outward {
        0 => (x, 15 - z, u, 16 - v),
        1 => (z, x, v, u),
        2 => (x, z, u, v),
        _ => (z, 15 - x, v, 16 - u),
    };
    let half = i32::from(width / 2);
    let turn = (8 - half).max(v);
    (v..turn + 2 * half).contains(&z)
        && ((u - half..u + half).contains(&x)
            || z >= turn && (8.min(u) - half..8.max(u) + half).contains(&x))
}

pub(super) fn pave(spec: &Spec, settings: RoadSettings) -> Vec<Placement> {
    let road = surface(spec);
    pack(settings, |i, j| {
        let x = spec.origin[0] + i as i32;
        let z = spec.origin[1] + j as i32;
        // Keep a stud of grass between disconnected road shoulders.
        if spec.hub == 16
            && [z == 0, x == 15, z == 15, x == 0]
                .into_iter()
                .zip(spec.verges)
                .any(|(edge, verge)| edge && verge)
        {
            return None;
        }
        street(spec, x, z, road)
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
        for widths in 1..6usize.pow(4) {
            let exits =
                std::array::from_fn(|i| [0, 2, 4, 6, 8, 16][widths / 6usize.pow(i as u32) % 6]);
            let s = spec(exits);
            let mut cells: [[bool; 16]; 16] = std::array::from_fn(|z| {
                std::array::from_fn(|x| street(&s, x as i32, z as i32, 1).is_some())
            });
            let mut visit = Vec::new();
            for (i, &w) in exits.iter().enumerate() {
                for a in 8 - w / 2..8 + w / 2 {
                    let a = usize::from(a);
                    let (x, z) = [(a, 0), (15, a), (a, 15), (0, a)][i];
                    assert!(cells[z][x], "{exits:?} at {x},{z}");
                    if visit.is_empty() {
                        visit.push((x, z));
                    }
                }
            }
            while let Some((x, z)) = visit.pop() {
                if x < 16 && z < 16 && cells[z][x] {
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
    fn grade_and_paint_survive_packing_without_overlap() {
        let mut s = spec([16, 8, 16, 0]);
        s.transition = Some((RoadStyle::Gravel, 50));
        let mixed = surface(&s);
        s.style = RoadStyle::Gravel;
        s.transition = Some((RoadStyle::Asphalt, 50));
        assert_eq!(surface(&s), mixed);
        assert_eq!(street(&s, 2, 0, mixed), Some(CROSSING));
        assert_eq!(street(&s, 0, 5, mixed), Some(WALK));
        assert_eq!(street(&s, 15, 5, mixed), Some(mixed));
        s.heights = std::array::from_fn(|i| (i / 4) as i32);
        for origin in [[0, 0], [0, 8], [8, 0], [8, 8]] {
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
        let mut s = spec([0, 16, 0, 16]);
        s.approach = Some(([3, 8], 2));
        assert!(!approach(&s, 3, 7, 4));
        assert!(approach(&s, 3, 8, 4));
        assert!(approach(&s, 8, 8, 4));
        assert_eq!(street(&s, 3, 8, 1), Some(DASH));
        s.origin = [0, 8];
        let with_path = pave(&s, RoadSettings::default());
        s.approach = None;
        assert_eq!(with_path, pave(&s, RoadSettings::default()));

        // A two-stud path would miss the centre of a rounded bend.
        let mut narrow = spec([2, 2, 0, 0]);
        narrow.approach = Some(([8, 16], 0));
        assert!(approach(&narrow, 7, 9, 2));
        assert!(approach(&narrow, 7, 8, 2));
        assert_eq!(street(&narrow, 7, 7, 1), Some(PATH));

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
        let lane = spec([8, 0, 8, 0]);
        let merged = pave(&lane, RoadSettings::default());
        assert_eq!(merged.len(), 1);
        assert_eq!(merged[0].at, [4, 0, 0]);
        assert_eq!(
            pave(
                &lane,
                RoadSettings {
                    merge_flat_tiles: false,
                    ..Default::default()
                }
            )
            .len(),
            8
        );
    }
}
