//! Masonry courses and studded access structures.

use super::Piece;
use crate::{Brick, Height, Shape};

// Use Full courses wherever possible. A single Full course cannot tie
// neighbouring parts together, so split it when the structure needs a bond.
fn courses(height: u16, bond: bool) -> impl Iterator<Item = (i32, Height)> {
    let full = if bond && height == 4 { 0 } else { height / 4 };
    (0..full)
        .map(|i| (i32::from(i * 4), Height::Full))
        .chain((full * 4..height).map(|y| (i32::from(y), Height::Quad)))
}

// Start alternate rows with a half brick so no joint lines up with the
// preceding course. A run that fits on one brick needs no joint.
fn lengths(run: i32, length: u8, stagger: bool) -> impl Iterator<Item = (i32, u8)> {
    let length = i32::from(length);
    let first = if stagger && run > length {
        length / 2
    } else {
        length.min(run)
    };
    std::iter::once((0, first as u8)).chain(
        (first..run)
            .step_by(length as usize)
            .map(move |x| (x, length.min(run - x) as u8)),
    )
}

fn layers(height: Height) -> i32 {
    match height {
        Height::Quad => 1,
        Height::Full => 4,
    }
}

fn block(at: [i32; 3], width: u8, depth: u8, height: Height) -> Piece {
    Piece::new(
        at,
        Brick {
            height,
            ..Brick::new(width, depth)
        },
    )
}

/// A running-bond wall along +X with its base at the origin and a studded cap.
///
/// Width and height are 1–256, depth is 1–32 and brick length is 2–32.
/// Height counts Quad layers. A one-layer wall must fit on one brick.
pub fn wall(width: u16, height: u16, depth: u8, brick_length: u8) -> Result<Vec<Piece>, String> {
    if !(1..=256).contains(&width)
        || !(1..=256).contains(&height)
        || !(1..=32).contains(&depth)
        || !(2..=32).contains(&brick_length)
    {
        return Err("Use wall width and height 1–256, depth 1–32 and brick length 2–32".into());
    }
    let bond = width > u16::from(brick_length);
    if height == 1 && bond {
        return Err("A wall wider than one brick needs at least two Quad layers".into());
    }
    let mut parts = Vec::new();
    for (row, (y, h)) in courses(height, bond).enumerate() {
        for (x, w) in lengths(i32::from(width), brick_length, row % 2 == 1) {
            let mut p = block([x, y, 0], w, depth, h);
            p.accent = y > 0 && y + layers(h) == i32::from(height);
            parts.push(p);
        }
    }
    Ok(parts)
}

/// A solid flight with its highest tread at Z = 0, ascending toward −Z.
///
/// Width and step count are 1–32. Each step rises 1–8 Quad layers and
/// extends 1–16 cells along Z. Try a rise of 2 and a tread of 2.
pub fn stairs(width: u8, steps: u8, rise: u8, tread: u8) -> Result<Vec<Piece>, String> {
    if !(1..=32).contains(&width)
        || !(1..=32).contains(&steps)
        || !(1..=8).contains(&rise)
        || !(1..=16).contains(&tread)
    {
        return Err("Use stair width and steps 1–32, rise 1–8 and tread 1–16".into());
    }
    let mut parts = Vec::new();
    for i in 0..steps {
        let run = i32::from(steps - i) * i32::from(tread);
        let base = i32::from(i) * i32::from(rise);
        for (row, (y, h)) in courses(u16::from(rise), false).enumerate() {
            // Measure from the front. The next step bridges every lower
            // joint even at a one-layer rise, since the tread is at most 16.
            for (offset, d) in lengths(run, 32, row % 2 == 1) {
                let z = run - offset - i32::from(d);
                let mut p = block([0, base + y, z], width, d, h);
                p.accent = i % 2 == 1;
                parts.push(p);
            }
        }
    }
    Ok(parts)
}

/// Two piers with a Full Arch Brick seated on their inner columns.
///
/// Span is the clear width (1–30 cells), clearance is the height to the
/// spring line (1–256 Quad layers), and depth and pier width are 1–32 cells.
/// The arch adds four layers above the piers, including a three-layer rise
/// at the centre of the opening. The tunnel runs along Z.
pub fn arch(span: u8, clearance: u16, depth: u8, pier_width: u8) -> Result<Vec<Piece>, String> {
    if !(1..=30).contains(&span)
        || !(1..=256).contains(&clearance)
        || !(1..=32).contains(&depth)
        || !(1..=32).contains(&pier_width)
    {
        return Err("Use arch span 1–30, clearance 1–256, depth and pier width 1–32".into());
    }
    let right = i32::from(pier_width + span);
    let mut parts = Vec::new();
    for (y, h) in courses(clearance, false) {
        for x in [0, right] {
            parts.push(block([x, y, 0], pier_width, depth, h));
        }
    }
    let y = i32::from(clearance);
    if pier_width > 1 {
        for x in [0, right + 1] {
            parts.push(block([x, y, 0], pier_width - 1, depth, Height::Full));
        }
    }
    let arch = Brick {
        shape: Shape::ArchBrick,
        ..Brick::new(span + 2, depth)
    };
    parts.push(Piece::new([i32::from(pier_width) - 1, y, 0], arch).accent());
    Ok(parts)
}

// Width on one side of the centre line of a stepped octagon. Keep at
// least four cells at each end so the smallest rings meet at the corners.
fn half_row(radius: i32, z: i32) -> i32 {
    let row = z.max(-1 - z);
    if row >= radius {
        return 0;
    }
    let cut = (3 * radius / 5).min((radius - 2).max(0));
    radius.min(2 * radius - 1 - row - cut)
}

/// A tower centred at X = Z = 0, with a studded rim and contrasting trim.
///
/// Radius is 2–16 cells, height is 2–256 Quad layers. Solid towers use
/// cylindrical Round Bricks. Hollow towers use interlocking octagonal
/// courses with a two-cell wall, or a one-cell square wall at radius 2.
pub fn tower(radius: u8, height: u16, hollow: bool) -> Result<Vec<Piece>, String> {
    if !(2..=16).contains(&radius) || !(2..=256).contains(&height) {
        return Err("Use tower radius 2–16 and height 2–256".into());
    }
    let r = i32::from(radius);
    let mut parts = Vec::new();
    for (row, (y, h)) in courses(height, true).enumerate() {
        let top = y + layers(h);
        let trim = top == i32::from(height) || (row == 0 && height >= 9);
        if !hollow {
            let brick = Brick {
                shape: Shape::RoundBrick,
                height: h,
                ..Brick::new(2 * radius, 2 * radius)
            };
            let mut p = Piece::new([-r, y, -r], brick);
            p.accent = trim;
            parts.push(p);
            continue;
        }
        // Neighbours along X share a brick in the first course. Turning the
        // next course ties neighbours along Z without changing the footprint.
        for z in -r..r {
            let outer = half_row(r, z);
            let inner = half_row((r - 2).max(1), z);
            let mut strip = |x, w| {
                let mut p = block([x, y, z], w as u8, 1, h).turned((row % 2) as u8);
                p.accent = trim;
                parts.push(p);
            };
            if inner == 0 {
                strip(-outer, 2 * outer);
            } else {
                strip(-outer, outer - inner);
                strip(inner, outer - inner);
            }
        }
    }
    Ok(parts)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::BTreeSet;

    #[test]
    fn wall_staggers_joints_even_at_one_full_brick_high() {
        let w = wall(11, 4, 2, 4).unwrap();
        let row = |y| {
            w.iter()
                .filter(|p| p.at[1] == y)
                .map(|p| (p.at[0], p.brick.studs_x))
                .collect::<Vec<_>>()
        };
        assert_eq!(row(0), [(0, 4), (4, 4), (8, 3)]);
        assert_eq!(row(1), [(0, 2), (2, 4), (6, 4), (10, 1)]);
        assert_eq!(row(2), row(0));
        assert_eq!(row(3), row(1));
        assert!(w
            .iter()
            .all(|p| p.brick.height == Height::Quad && p.accent == (p.at[1] == 3)));
        assert_eq!(wall(4, 4, 1, 4).unwrap().len(), 1);
    }

    #[test]
    fn treads_are_studded_and_continuously_supported() {
        for (steps, rise, tread) in [(7, 2, 2), (5, 1, 16), (4, 5, 11), (32, 8, 16)] {
            let stairs = stairs(6, steps, rise, tread).unwrap();
            let mut tops = vec![0; usize::from(steps) * usize::from(tread)];
            for p in stairs {
                let [x, y, z] = p.at;
                assert_eq!((x, p.brick.studs_x, p.brick.shape), (0, 6, Shape::Brick));
                for top in &mut tops[z as usize..][..usize::from(p.brick.studs_z)] {
                    assert_eq!(*top, y);
                    *top += layers(p.brick.height);
                }
            }
            for (i, t) in tops.chunks(usize::from(tread)).rev().enumerate() {
                assert!(t.iter().all(|&y| y == (i as i32 + 1) * i32::from(rise)));
            }
        }
    }

    #[test]
    fn arch_seats_on_the_inside_of_each_pier() {
        for pier in [1, 3, 32] {
            let pieces = arch(8, 19, 3, pier).unwrap();
            let lintel = pieces.last().unwrap();
            assert_eq!(lintel.at, [i32::from(pier) - 1, 19, 0]);
            assert_eq!(lintel.footprint(), [10, 3]);
            assert_eq!(lintel.brick.shape, Shape::ArchBrick);
            assert_eq!(lintel.brick.mesh().unwrap().pocket_count, 6);
            for p in pieces.iter().filter(|p| p.at[1] < 19) {
                assert!(p.at[0] == 0 || p.at[0] == i32::from(pier) + 8);
                assert_eq!(p.brick.studs_x, pier);
                assert!(p.at[1] + layers(p.brick.height) <= 19);
            }
        }
    }

    #[test]
    fn tower_bonds_preserve_the_opening_at_every_radius() {
        for r in 2..=16 {
            let shell = tower(r, 2, true).unwrap();
            let mut rows = [BTreeSet::new(), BTreeSet::new()];
            for p in shell {
                let [x, y, z] = p.at;
                let [w, d] = p.footprint();
                for i in x..x + w {
                    for j in z..z + d {
                        assert!(rows[y as usize].insert((i, j)));
                    }
                }
            }
            assert_eq!(rows[0], rows[1]);
            assert!(!rows[0].contains(&(0, 0)));
            assert!(rows[0].contains(&(-i32::from(r), 0)));
            let solid = tower(r, 9, false).unwrap();
            assert_eq!(solid.len(), 3);
            assert!(solid
                .iter()
                .all(|p| p.brick.shape == Shape::RoundBrick && p.brick.round_connector(r, r)));
        }
    }

    #[test]
    fn rejects_disconnected_or_out_of_range_requests() {
        assert!(wall(9, 1, 1, 8).is_err());
        assert!(wall(256, 2, 1, 1).is_err());
        assert!(wall(u16::MAX, 2, 1, 4).is_err());
        assert!(stairs(1, 0, 1, 1).is_err());
        assert!(stairs(1, 1, 0, 1).is_err());
        assert!(arch(31, 1, 1, 1).is_err());
        assert!(arch(1, 1, 1, 0).is_err());
        assert!(tower(17, 2, true).is_err());
        assert!(tower(2, 1, true).is_err());
    }
}
