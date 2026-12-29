use super::{palette, tree};
use frustum_brick::id::{BrickId, Parameters};
use frustum_brick::{Brick, Height, Shape};
use std::collections::HashMap;

#[test]
fn seed_reproduces_the_same_parts() {
    let parts = tree(42);
    assert_eq!(parts, tree(42));
    assert_ne!(parts, tree(43));
}

#[test]
fn seasonal_colours_round_trip_through_studio_ids() {
    for season in ["summer", "autumn", "spring"] {
        for (name, rgb) in palette(season).unwrap() {
            let id = BrickId::encode(Parameters::new(1, 1, rgb)).unwrap();
            assert_eq!(id.decode().color, rgb, "{season} {name}");
        }
    }
}

// For the standard taper and slopes the closest point on a stud is its
// +X,+Z tip corner in the upper part's local frame.
fn clears_stud(upper: Brick, x: i32, z: i32, lower: Brick) -> bool {
    let Some(slope) = upper.mesh().unwrap().slope.filter(|s| s.inverted) else {
        return false;
    };
    let d = lower.dimensions;
    let tip = d.base_size / 2.0 - d.stud_height * d.angle_degrees.to_radians().tan();
    let edge =
        |i: i32, count: u8| (i as f64 + 0.5 - count as f64 / 2.0) * upper.dimensions.pitch + tip;
    let dz = slope.z.grade * (slope.z.ridge - edge(z, upper.studs_z));
    let dx = slope
        .x
        .map_or(0.0, |s| s.grade * (s.ridge - edge(x, upper.studs_x)));
    dz.max(dx) >= d.stud_height
}

#[test]
fn trees_form_one_connected_assembly_without_collisions() {
    for seed in [0, 1, 2, 7, 42, 83, 1234, 65535, 20260601, u32::MAX] {
        let parts = tree(seed);
        assert!(!parts.is_empty(), "empty tree for seed {seed}");
        let mut occupied = HashMap::new();
        let mut studs = HashMap::new();
        let mut bases = Vec::new();
        for (i, part) in parts.iter().enumerate() {
            let b = part.brick;
            let [x0, layer, z0] = part.pos;
            let (w, l) = (b.studs_x as i32, b.studs_z as i32);
            let height = match b.height {
                Height::Full => 4,
                Height::Quad => 1,
            };
            for x in 0..w {
                for z in 0..l {
                    let (dx, dz) = match b.direction {
                        0 => (x, z),
                        1 => (l - 1 - z, x),
                        2 => (w - 1 - x, l - 1 - z),
                        3 => (z, w - 1 - x),
                        _ => panic!("invalid direction for seed {seed}, part {i}"),
                    };
                    let cell = |y| [x0 + dx, y, z0 + dz];
                    for y in layer..layer + height {
                        if let Some(j) = occupied.insert(cell(y), i) {
                            panic!("seed {seed}: parts {j} and {i} overlap at {:?}", cell(y));
                        }
                    }
                    let rear = l > 1 && z == l - 1;
                    let side = w > 1 && x == w - 1;
                    let (stud, seat) = match b.shape {
                        Shape::Brick => (true, true),
                        Shape::Tile => (false, true),
                        Shape::Slope => (rear, true),
                        Shape::InnerCorner => (rear || side, true),
                        Shape::ConvexCorner => (rear && side, true),
                        Shape::InvertedSlope => (true, rear),
                        Shape::ConvexInvertedSlope => (true, rear && side),
                    };
                    if stud {
                        studs.insert(cell(layer + height), i);
                    }
                    bases.push((
                        i,
                        cell(layer),
                        x,
                        z,
                        seat && b.dimensions.include_bottom_pockets,
                    ));
                }
            }
        }

        // A bridge can connect two lower branches, so traverse both ways.
        let mut neighbors = vec![vec![]; parts.len()];
        for (i, cell, x, z, pocket) in bases {
            let Some(&j) = studs.get(&cell) else { continue };
            if pocket {
                neighbors[i].push(j);
                neighbors[j].push(i);
            } else {
                assert!(
                    clears_stud(parts[i].brick, x, z, parts[j].brick),
                    "seed {seed}: stud on part {j} intersects part {i} at {cell:?}"
                );
            }
        }
        let mut seen = vec![false; parts.len()];
        let mut stack = vec![0];
        while let Some(i) = stack.pop() {
            if !seen[i] {
                seen[i] = true;
                stack.extend(&neighbors[i]);
            }
        }
        if let Some(i) = seen.iter().position(|&connected| !connected) {
            panic!(
                "seed {seed}: part {i} disconnected from part 0: {:?}",
                parts[i]
            );
        }
    }
}
