//! Grid occupancy and stud connections for standard Frustum placements.

use crate::blueprint::Model;
use frustum_brick::{Brick, Height, Shape, Slope};
use serde_json::{json, Value};
use std::collections::{BTreeMap, HashMap, HashSet};

const MAX_COLLISIONS: usize = 32;
const MAX_SEPARATED: usize = 64;

// All studs at one point connect to all matching pockets. In an overlapping
// model a spanning tree gives the same components as the full set of pairs.
#[derive(Default)]
struct Joint {
    studs: Vec<usize>,
    joined: bool,
}

fn connectors(b: Brick, x: i32, z: i32) -> (bool, bool) {
    let rear = b.studs_z > 1 && z == i32::from(b.studs_z) - 1;
    let side = b.studs_x > 1 && x == i32::from(b.studs_x) - 1;
    let (stud, seat) = match b.shape {
        Shape::Brick => (true, true),
        Shape::Minifigure => unreachable!("articulated feet are handled in figure_cells"),
        Shape::Tile => (false, true),
        Shape::Slope => (rear, true),
        Shape::InnerCorner => (rear || side, true),
        Shape::ConvexCorner => (rear && side, true),
        Shape::InvertedSlope => (true, rear),
        Shape::ConvexInvertedSlope => (true, rear && side),
    };
    (stud, seat && b.dimensions.include_bottom_pockets)
}

// With standard studs and slopes, the closest point on the stud is its
// +X,+Z tip corner in the upper brick's local coordinates.
fn clears_stud(upper: Brick, slope: Option<Slope>, x: i32, z: i32) -> bool {
    let Some(s) = slope else { return false };
    let d = upper.dimensions;
    let tip = d.base_size / 2.0 - d.stud_height * d.angle_degrees.to_radians().tan();
    let edge = |i: i32, n: u8| (i as f64 + 0.5 - n as f64 / 2.0) * d.pitch + tip;
    let dz = s.z.grade * (s.z.ridge - edge(z, upper.studs_z));
    let dx =
        s.x.map_or(0.0, |a| a.grade * (a.ridge - edge(x, upper.studs_x)));
    dz.max(dx) >= d.stud_height
}

/// One local cell after rotation, relative to the minimum world corner.
pub(crate) struct Cell {
    pub bottom: i32,
    pub top: i32,
    pub dx: i32,
    pub dz: i32,
    pub stud: bool,
    pub pocket: bool,
    pub blocks_stud: bool,
}

fn layers(b: Brick) -> i32 {
    if b.height == Height::Full {
        4
    } else {
        1
    }
}

/// A posed figure's arms and feet can reach outside its mounting grid.
/// Bound each triangle in its own grid columns, so a raised hand does not
/// reserve the entire column down to the floor. Like slope checks, this is a
/// conservative envelope within a cell, not a triangle intersection test.
fn figure_cells(b: Brick) -> Result<Vec<Cell>, String> {
    let mesh = b.mesh().map_err(|e| e.to_string())?;
    let pose = b.figure.pose;
    let [width, depth] = crate::editor::footprint(b).map(f64::from);
    let pitch = b.dimensions.pitch;
    let mut bounds = BTreeMap::new();
    for triangle in mesh.positions.as_chunks::<3>().0 {
        let mut min = [f64::INFINITY; 3];
        let mut max = [f64::NEG_INFINITY; 3];
        for v in triangle {
            for i in 0..3 {
                min[i] = min[i].min(f64::from(v[i]) / pitch);
                max[i] = max[i].max(f64::from(v[i]) / pitch);
            }
        }
        let span = |axis: usize, count: f64| {
            let from = (min[axis] + count / 2. + 1e-6).floor() as i32;
            let to = (max[axis] + count / 2. - 1e-6).floor() as i32;
            from..=from.max(to)
        };
        for x in span(0, width) {
            for z in span(2, depth) {
                let (lo, hi) = bounds.entry((x, z)).or_insert((min[1], max[1]));
                *lo = lo.min(min[1]);
                *hi = hi.max(max[1]);
            }
        }
    }
    let mut result = Vec::new();
    for ((dx, dz), (lo, hi)) in bounds {
        let bottom = ((lo * 3. + 1e-5).floor() as i32).max(0);
        let top = ((hi * 3. - 1e-5).ceil() as i32).max(bottom + 1);
        let pocket = b.dimensions.include_bottom_pockets
            && bottom == 0
            && [pose.right_leg, pose.left_leg]
                .iter()
                .enumerate()
                .any(|(x, angle)| *angle == 0 && rotate_cell(b, x as i32, 0) == (dx, dz));
        let blocks_stud =
            !pocket && (lo - f64::from(bottom) / 3.) * pitch < b.dimensions.stud_height;
        result.push(Cell {
            dx,
            dz,
            bottom,
            top,
            pocket,
            stud: false,
            blocks_stud,
        });
    }
    Ok(result)
}

fn rotate_cell(b: Brick, x: i32, z: i32) -> (i32, i32) {
    let (w, l) = (i32::from(b.studs_x), i32::from(b.studs_z));
    match b.direction {
        0 => (x, z),
        1 => (l - 1 - z, x),
        2 => (w - 1 - x, l - 1 - z),
        _ => (z, w - 1 - x),
    }
}

/// Process cells from the bottom up, including elevated limbs. A brick
/// can start below a ledge even when its hand passes above that ledge.
pub(crate) fn ordered_cells(model: &Model) -> Result<Vec<(usize, Cell)>, String> {
    let mut result = Vec::new();
    for (i, p) in model.parts.iter().enumerate() {
        for cell in cells(p.brick)? {
            result.push((i, cell));
        }
    }
    result.sort_by_key(|(i, c)| i64::from(model.parts[*i].pos[1]) + i64::from(c.bottom));
    Ok(result)
}

/// Share the exact same contact and overhang rules for queries and validation.
pub(crate) fn cells(b: Brick) -> Result<Vec<Cell>, String> {
    let (w, l) = (i32::from(b.studs_x), i32::from(b.studs_z));
    if !(1..=32).contains(&w) || !(1..=32).contains(&l) || b.direction > 3 {
        return Err("Use dimensions from 1 to 32 and a direction from 0 to 3".into());
    }
    if b.shape == Shape::Minifigure {
        return figure_cells(b);
    }
    let underside = match b.shape {
        Shape::InvertedSlope | Shape::ConvexInvertedSlope => {
            b.mesh().map_err(|e| e.to_string())?.slope
        }
        _ => None,
    };
    let mut result = Vec::with_capacity((w * l) as usize);
    for x in 0..w {
        for z in 0..l {
            let (dx, dz) = rotate_cell(b, x, z);
            let (stud, pocket) = connectors(b, x, z);
            let blocks_stud = !pocket && !clears_stud(b, underside, x, z);
            result.push(Cell {
                bottom: 0,
                top: layers(b),
                dx,
                dz,
                stud,
                pocket,
                blocks_stud,
            });
        }
    }
    Ok(result)
}

// Report components relative to the largest one, breaking ties in model order.
fn components(neighbors: &[Vec<usize>], ids: &[u64]) -> (usize, Vec<u64>) {
    let mut group = vec![0; ids.len()];
    let (mut count, mut largest, mut largest_size) = (0, 0, 0);
    for start in 0..ids.len() {
        if group[start] != 0 {
            continue;
        }
        count += 1;
        group[start] = count;
        let mut size = 0;
        let mut stack = vec![start];
        while let Some(i) = stack.pop() {
            size += 1;
            for &j in &neighbors[i] {
                if group[j] == 0 {
                    group[j] = count;
                    stack.push(j);
                }
            }
        }
        if size > largest_size {
            largest = count;
            largest_size = size;
        }
    }
    let separated = ids
        .iter()
        .zip(group)
        .filter_map(|(&id, g)| (g != largest).then_some(id))
        .collect();
    (count, separated)
}

/// Check full cell occupancy and whether every part belongs to one assembly.
pub fn validate(model: &Model, ids: &[u64]) -> Result<Value, String> {
    if ids.len() != model.parts.len() || ids.iter().collect::<HashSet<_>>().len() != ids.len() {
        return Err("Expected one unique instance ID per part".into());
    }

    // A bottom-up sweep keeps only overlapping layer intervals per column.
    // Stop comparing occupied cells after finding enough distinct bad pairs.
    let mut columns = HashMap::<_, Vec<(i64, usize)>>::new();
    let mut joints = HashMap::<_, Joint>::new();
    let mut collisions = BTreeMap::new();
    let mut neighbors = vec![Vec::new(); ids.len()];
    for (i, cell) in ordered_cells(model)? {
        let [x0, y, z0] = model.parts[i].pos.map(i64::from);
        let layer = y + i64::from(cell.bottom);
        let top = y + i64::from(cell.top);
        let (u, v) = (x0 + i64::from(cell.dx), z0 + i64::from(cell.dz));
        let at = [u, layer, v];
        if collisions.len() <= MAX_COLLISIONS {
            let active = columns.entry((u, v)).or_default();
            active.retain(|&(end, _)| end > layer);
            for &(_, j) in active.iter() {
                collisions
                    .entry((ids[j], ids[i]))
                    .or_insert(("bodyOverlap", at));
            }
            active.push((top, i));
        }
        if let Some(joint) = joints.get_mut(&at) {
            if cell.pocket {
                let n = if joint.joined { 1 } else { joint.studs.len() };
                for &j in &joint.studs[..n] {
                    neighbors[i].push(j);
                    neighbors[j].push(i);
                }
                joint.joined = true;
            } else if collisions.len() <= MAX_COLLISIONS && cell.blocks_stud {
                for &j in joint.studs.iter().take(MAX_COLLISIONS + 1) {
                    collisions
                        .entry((ids[j], ids[i]))
                        .or_insert(("studInterference", at));
                }
            }
        }
        if cell.stud {
            joints.entry([u, top, v]).or_default().studs.push(i);
        }
    }

    let (count, separated) = components(&neighbors, ids);
    let truncated = collisions.len() > MAX_COLLISIONS;
    let reports: Vec<_> = collisions
        .into_iter()
        .take(MAX_COLLISIONS)
        .map(|((a, b), (kind, at))| json!({"kind": kind, "instanceIds": [a,b], "at": at}))
        .collect();
    Ok(json!({
        "valid": reports.is_empty() && count == 1,
        "parts": ids.len(),
        "collisions": reports,
        "collisionsTruncated": truncated,
        "connectedComponents": count,
        "separated": &separated[..separated.len().min(MAX_SEPARATED)],
        "separatedCount": separated.len(),
        "separatedTruncated": separated.len() > MAX_SEPARATED,
        "limitations": "Uses full grid boxes for inclined bodies and conservative column bounds for posed figures. Only seated studs connect parts. Does not assess load, balance or print tolerances."
    }))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::blueprint::Part;

    fn part(pos: [i32; 3], brick: Brick) -> Part {
        Part {
            brick,
            pos,
            color: 0,
            instance_id: None,
        }
    }

    fn model(parts: Vec<Part>) -> Model {
        Model {
            name: "test".into(),
            seed: 42,
            season: None,
            palette: vec![("red".into(), 0xff0000)],
            parts,
        }
    }

    #[test]
    fn only_planted_feet_connect_in_each_direction() {
        let mut figure = Brick {
            shape: Shape::Minifigure,
            ..Brick::new(2, 1)
        };
        for direction in 0..4 {
            figure.direction = direction;
            for name in frustum_brick::POSES {
                figure.figure.pose = frustum_brick::Pose::named(name).unwrap();
                let layout = cells(figure).unwrap();
                assert!(!layout.iter().any(|c| c.stud));
                let feet: HashSet<_> = layout
                    .iter()
                    .filter(|c| c.pocket)
                    .map(|c| (c.dx, c.dz))
                    .collect();
                let right = rotate_cell(figure, 0, 0);
                let left = rotate_cell(figure, 1, 0);
                let expected = match name {
                    "sitting" => HashSet::new(),
                    "walking" => HashSet::from([right]),
                    _ => HashSet::from([right, left]),
                };
                assert_eq!(feet, expected, "{name} at direction {direction}");
                if feet.len() == 2 {
                    let deck = model(vec![
                        part([-2, 0, -2], Brick::new(6, 6)),
                        part([0, 4, 0], figure),
                    ]);
                    let report = validate(&deck, &[1, 2]).unwrap();
                    assert_eq!(
                        report["valid"], true,
                        "{name} at direction {direction}: {report}"
                    );
                }
            }
        }
    }

    #[test]
    fn a_low_tile_fits_under_an_arm_but_cannot_intersect_it() {
        let figure = Brick {
            shape: Shape::Minifigure,
            ..Brick::new(2, 1)
        };
        let tile = Brick {
            shape: Shape::Tile,
            height: Height::Quad,
            ..Brick::new(1, 1)
        };
        let mut stack = model(vec![part([0, 0, 0], figure), part([-1, 1, 0], tile)]);
        for (i, p) in stack.parts.iter_mut().enumerate() {
            p.instance_id = Some(i as u64 + 1);
        }
        let gravity =
            |m: &Model| crate::gravity::simulate(m, crate::gravity::Gravity { ground_layer: None });
        let below = validate(&stack, &[1, 2]).unwrap();
        assert_eq!(below["collisions"], json!([]));
        assert_eq!(gravity(&stack).unwrap()["moveCount"], 1);
        stack.parts[1].pos[1] = 9;
        let inside = validate(&stack, &[1, 2]).unwrap();
        assert_eq!(inside["collisions"][0]["kind"], "bodyOverlap");
        assert!(gravity(&stack).is_err());
    }

    #[test]
    fn real_maple_forms_one_assembly() {
        let maple = include_str!("../../examples/tree/maple.json");
        let tree = Model::from_json(maple, None, None).unwrap();
        let ids: Vec<_> = (1..=tree.parts.len() as u64).collect();
        let report = validate(&tree, &ids).unwrap();
        assert_eq!(report["valid"], true, "{report}");
        assert_eq!(report["connectedComponents"], 1);
        assert_eq!(report["collisions"], json!([]));
    }

    #[test]
    fn an_empty_model_is_not_an_assembly() {
        let empty = model(vec![]);
        let report = validate(&empty, &[]).unwrap();
        assert_eq!(report["valid"], false);
        assert_eq!(report["connectedComponents"], 0);
        assert!(validate(&empty, &[1]).is_err());
    }

    #[test]
    fn a_bridge_connects_supports_in_either_input_order() {
        let plate = Brick {
            height: Height::Quad,
            ..Brick::new(1, 1)
        };
        let mut stack = model(vec![
            part([-1, 1, 0], Brick::new(3, 1)),
            part([-1, 0, 0], plate),
            part([1, 0, 0], plate),
        ]);
        assert_eq!(validate(&stack, &[71, 3, 88]).unwrap()["valid"], true);
        stack.parts[2].brick.shape = Shape::Tile;
        let report = validate(&stack, &[71, 3, 88]).unwrap();
        assert_eq!(report["valid"], false);
        assert_eq!(report["connectedComponents"], 2);
        assert_eq!(report["separated"], json!([88]));
        assert_eq!(report["collisions"], json!([]));
    }

    #[test]
    fn rotated_studs_and_inverted_seats_must_match() {
        let slope = Brick {
            shape: Shape::Slope,
            direction: 1,
            ..Brick::new(1, 3)
        };
        let inverted = Brick {
            shape: Shape::InvertedSlope,
            ..slope
        };
        let mut stack = model(vec![part([0, 0, 0], slope), part([0, 4, 0], inverted)]);
        assert_eq!(validate(&stack, &[52, 97]).unwrap()["valid"], true);
        stack.parts[0].brick = Brick::new(1, 1);
        // The rear seat is at world X=0. The next cell clips the stud,
        // while the far end of the incline clears it without connecting.
        for (x, connected, collision) in [(0, true, false), (1, false, true), (2, false, false)] {
            stack.parts[0].pos[0] = x;
            let report = validate(&stack, &[52, 97]).unwrap();
            assert_eq!(report["valid"], connected);
            assert_eq!(
                report["collisions"].as_array().unwrap().len(),
                usize::from(collision)
            );
            if collision {
                assert_eq!(report["collisions"][0]["kind"], "studInterference");
                assert_eq!(report["collisions"][0]["at"], json!([1, 4, 0]));
            }
        }
    }

    #[test]
    fn overlaps_are_reported_once_per_pair_using_instance_ids() {
        let stack = model(vec![
            part([0, 0, 0], Brick::default()),
            part([0, 2, 0], Brick::default()),
        ]);
        let report = validate(&stack, &[592, 31]).unwrap();
        assert_eq!(report["valid"], false);
        assert_eq!(
            report["collisions"],
            json!([{
                "kind": "bodyOverlap", "instanceIds": [592, 31], "at": [0, 2, 0]
            }])
        );
        assert!(validate(&stack, &[1, 1]).is_err());
    }

    #[test]
    fn heavily_overlapping_models_have_bounded_diagnostics() {
        let ids: Vec<_> = (1..=1000).collect();
        let stack = model(ids.iter().map(|_| part([0; 3], Brick::new(1, 1))).collect());
        let report = validate(&stack, &ids).unwrap();
        assert_eq!(report["collisionsTruncated"], true);
        assert_eq!(
            report["collisions"].as_array().unwrap().len(),
            MAX_COLLISIONS
        );
        assert_eq!(report["separatedCount"], 999);
        assert_eq!(report["separated"].as_array().unwrap().len(), MAX_SEPARATED);
    }
}
