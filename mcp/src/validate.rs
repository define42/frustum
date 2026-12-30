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
        Shape::ArchBrick => (true, b.studs_x >= 3 && (x == 0 || side)),
        Shape::RoundBrick => {
            let fits = b.round_connector(x as u8, z as u8);
            (fits, fits)
        }
        Shape::Tile | Shape::RidgeTile => (false, true),
        Shape::Slope => (rear, true),
        Shape::InnerCorner => (rear || side, true),
        Shape::ConvexCorner => (rear && side, true),
        Shape::InvertedSlope => (true, rear),
        Shape::ConvexInvertedSlope => (true, rear && side),
        Shape::InvertedInnerCorner => (true, rear || side),
    };
    (stud, seat && b.dimensions.include_bottom_pockets)
}

// Check the closest point of a cell or square stud base to the ellipse centre.
// Doubling both lengths lets us divide by the diameter on each local axis.
fn round_intersects(b: Brick, x: i32, z: i32, side: f64) -> bool {
    let d = b.dimensions;
    let distance = |i: i32, count: u8| {
        let offset = f64::from((2 * i + 1 - i32::from(count)).abs()) * d.pitch;
        (offset - side).max(0.0) / (f64::from(count) * d.pitch - d.clearance)
    };
    distance(x, b.studs_x).powi(2) + distance(z, b.studs_z).powi(2) <= 1.0
}

// With standard studs and slopes, the closest point on the stud is its
// +X,+Z tip corner in the upper brick's local coordinates.
fn clears_stud(upper: Brick, slope: Option<Slope>, x: i32, z: i32) -> bool {
    let Some(s) = slope else { return false };
    let d = upper.dimensions;
    let tip = d.base_size / 2.0 - d.stud_height * d.angle_degrees.to_radians().tan();
    let edge = |i: i32, n: u8| (i as f64 + 0.5 - n as f64 / 2.0) * d.pitch + tip;
    let dz = s.z.grade * (s.z.ridge - edge(z, upper.studs_z));
    let clearance = s.x.map_or(dz, |a| {
        let dx = a.grade * (a.ridge - edge(x, upper.studs_x));
        if s.convex {
            dz.max(dx)
        } else {
            dz.min(dx)
        }
    });
    clearance >= d.stud_height
}

/// One local cell after rotation, relative to the minimum world corner.
pub(crate) struct Cell {
    pub dx: i32,
    pub dz: i32,
    pub stud: bool,
    pub pocket: bool,
    pub blocks_stud: bool,
}

pub(crate) fn layers(b: Brick) -> i32 {
    if b.height == Height::Full {
        4
    } else {
        1
    }
}

/// Share the exact same contact and overhang rules for queries and validation.
pub(crate) fn cells(b: Brick) -> Result<Vec<Cell>, String> {
    let (w, l) = (i32::from(b.studs_x), i32::from(b.studs_z));
    if !(1..=32).contains(&w) || !(1..=32).contains(&l) || b.direction > 3 {
        return Err("Use dimensions from 1 to 32 and a direction from 0 to 3".into());
    }
    let underside = match b.shape {
        Shape::InvertedSlope | Shape::ConvexInvertedSlope | Shape::InvertedInnerCorner => {
            b.mesh().map_err(|e| e.to_string())?.slope
        }
        _ => None,
    };
    let mut result = Vec::with_capacity((w * l) as usize);
    for x in 0..w {
        // The entire tunnel has the same profile along local Z.
        let arch_clear = b.shape == Shape::ArchBrick && b.arch_clears_stud(x as u8);
        for z in 0..l {
            if b.shape == Shape::RoundBrick && !round_intersects(b, x, z, b.dimensions.pitch) {
                continue;
            }
            let (dx, dz) = match b.direction {
                0 => (x, z),
                1 => (l - 1 - z, x),
                2 => (w - 1 - x, l - 1 - z),
                _ => (z, w - 1 - x),
            };
            let (stud, pocket) = connectors(b, x, z);
            let blocks_stud = !pocket
                && match b.shape {
                    // The open rim cutouts clear studs without seating them.
                    Shape::RoundBrick => {
                        !b.dimensions.include_bottom_pockets
                            && round_intersects(b, x, z, b.dimensions.base_size)
                    }
                    Shape::ArchBrick => !arch_clear,
                    _ => !clears_stud(b, underside, x, z),
                };
            result.push(Cell {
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
    let mut order: Vec<_> = (0..ids.len()).collect();
    order.sort_by_key(|&i| model.parts[i].pos[1]);
    let mut columns = HashMap::<_, Vec<(i64, usize)>>::new();
    let mut joints = HashMap::<_, Joint>::new();
    let mut collisions = BTreeMap::new();
    let mut neighbors = vec![Vec::new(); ids.len()];
    for i in order {
        let part = &model.parts[i];
        let [x0, layer, z0] = part.pos.map(i64::from);
        let top = layer + i64::from(layers(part.brick));
        let layout = cells(part.brick).map_err(|e| format!("Instance {}: {e}", ids[i]))?;
        for cell in layout {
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
        "limitations": "Uses full cells for inclined bodies, arch openings and partially covered round edges. Only seated studs connect parts. Does not assess load, balance or print tolerances."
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
    fn inverted_inner_corner_needs_clearance_under_both_planes() {
        let corner = Brick {
            shape: Shape::InvertedInnerCorner,
            direction: 1,
            ..Brick::new(3, 3)
        };
        let mut stack = model(vec![
            part([0, 0, 0], Brick::new(1, 1)),
            part([0, 4, 0], corner),
        ]);
        // After the turn the pockets run along X=0 and Z=2. A stud at
        // (2,0) clears both planes, but a step toward either row clips one.
        for x in 0..3 {
            for z in 0..3 {
                stack.parts[0].pos = [x, 0, z];
                let report = validate(&stack, &[1, 2]).unwrap();
                let seated = x == 0 || z == 2;
                assert_eq!(report["valid"], seated, "{report}");
                if seated || (x, z) == (2, 0) {
                    assert_eq!(report["collisions"], json!([]));
                } else {
                    assert_eq!(report["collisions"][0]["kind"], "studInterference");
                    assert_eq!(report["collisions"][0]["at"], json!([x, 4, z]));
                }
            }
        }
    }

    #[test]
    fn round_edges_distinguish_occupied_cells_from_stud_interference() {
        let round = |n| Brick {
            shape: Shape::RoundBrick,
            ..Brick::new(n, n)
        };
        let mut stack = model(vec![
            part([0, 0, 0], Brick::new(1, 1)),
            part([0, 4, 0], round(6)),
        ]);
        // Even a solid 6 × 6 disc reaches into the corner cell but misses the stud.
        stack.parts[1].brick.dimensions.include_bottom_pockets = false;
        let report = validate(&stack, &[1, 2]).unwrap();
        assert_eq!(report["connectedComponents"], 2);
        assert_eq!(report["collisions"], json!([]));
        stack.parts[0].pos[0] = 1;
        let report = validate(&stack, &[1, 2]).unwrap();
        assert_eq!(report["collisions"][0]["kind"], "studInterference");
        stack.parts[1].brick.dimensions.include_bottom_pockets = true;
        let report = validate(&stack, &[1, 2]).unwrap();
        assert_eq!(report["collisions"], json!([]));
        assert_eq!(report["connectedComponents"], 2);
        stack.parts[0].pos = [0, 4, 0];
        let report = validate(&stack, &[1, 2]).unwrap();
        assert_eq!(report["collisions"][0]["kind"], "bodyOverlap");
        // A 7 × 7 disc leaves that entire corner cell free.
        stack.parts[1].brick = round(7);
        assert_eq!(validate(&stack, &[1, 2]).unwrap()["collisions"], json!([]));
    }

    #[test]
    fn arch_feet_and_tunnel_clearance_follow_the_local_span() {
        let arch = Brick {
            shape: Shape::ArchBrick,
            height: Height::Quad,
            direction: 1,
            ..Brick::new(5, 2)
        };
        // After the turn the feet are at world Z=0 and Z=4. Only the
        // centre stud clears the low tunnel between them.
        let layout = cells(arch).unwrap();
        assert_eq!(layout.len(), 10);
        for cell in layout {
            assert!(cell.stud);
            assert_eq!(cell.pocket, matches!(cell.dz, 0 | 4));
            assert_eq!(cell.blocks_stud, matches!(cell.dz, 1 | 3));
        }
        for width in [1, 2] {
            let narrow = Brick {
                studs_x: width,
                height: Height::Full,
                ..arch
            };
            assert!(cells(narrow)
                .unwrap()
                .iter()
                .all(|c| c.stud && !c.pocket && c.blocks_stud));
        }
    }

    #[test]
    fn arch_opening_clears_a_stud_but_reserves_the_body_cell() {
        let arch = Brick {
            shape: Shape::ArchBrick,
            ..Brick::new(4, 1)
        };
        let plate = Brick {
            height: Height::Quad,
            ..Brick::new(1, 1)
        };
        let mut stack = model(vec![part([1, 0, 0], plate), part([0, 1, 0], arch)]);
        let report = validate(&stack, &[1, 2]).unwrap();
        assert_eq!(report["connectedComponents"], 2);
        assert_eq!(report["collisions"], json!([]));
        stack.parts[1].brick.height = Height::Quad;
        let report = validate(&stack, &[1, 2]).unwrap();
        assert_eq!(report["collisions"][0]["kind"], "studInterference");
        stack.parts[1] = part([0, 0, 0], arch);
        let report = validate(&stack, &[1, 2]).unwrap();
        assert_eq!(report["collisions"][0]["kind"], "bodyOverlap");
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
