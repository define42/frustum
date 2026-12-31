//! Grid occupancy and stud connections for standard Frustum placements.

use crate::blueprint::Model;
use frustum_brick::{Brick, Height, Shape, Slope, DOOR_HEIGHT};
use serde_json::{json, Value};
use std::collections::{BTreeMap, HashMap, HashSet};

mod index;
pub(crate) use index::Index;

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
    let stud = b.has_stud(x as u8, z as u8);
    let seat = match b.shape {
        Shape::Door => false,
        Shape::ArchBrick => b.studs_x >= 3 && (x == 0 || side),
        Shape::RoundBrick => stud,
        Shape::InvertedSlope => rear,
        Shape::ConvexInvertedSlope => rear && side,
        Shape::InvertedInnerCorner => rear || side,
        Shape::Minifigure => unreachable!("articulated feet are handled in figure_cells"),
        Shape::Brick
        | Shape::Tile
        | Shape::RidgeTile
        | Shape::Slope
        | Shape::InnerCorner
        | Shape::ConvexCorner => true,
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
    pub bottom: i32,
    pub top: i32,
    pub dx: i32,
    pub dz: i32,
    pub stud: bool,
    pub pocket: bool,
    pub blocks_stud: bool,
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
                .any(|(x, angle)| *angle == 0 && b.rotate_cell(x as i32, 0) == (dx, dz));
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
            let (dx, dz) = b.rotate_cell(x, z);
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
                // The separate threshold tile fits in the first Quad.
                // A stud extending above that tile would hit the door.
                bottom: i32::from(b.shape == Shape::Door),
                top: b.height_layers(),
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

type Key = [i64; 2];

struct DoorSpan {
    part: usize,
    bottom: i64,
    top: i64,
}

struct DoorProbe {
    part: usize,
    row: [Key; 4],
    hinge: Key,
}

pub(crate) struct Lintel {
    pub beam: usize,
    pub ends: [[usize; 2]; 2],
    pub leaves: [usize; 2],
}

impl Lintel {
    pub fn links(&self, mut link: impl FnMut(usize, usize)) {
        for [a, b] in self.ends {
            link(self.beam, a);
            if a != b {
                link(self.beam, b);
            }
        }
    }
}

// Only retain cells at a door, its hinge and the possible lintel ends.
// Use the collision pass's actual occupied intervals, in bottom-up order.
// Mounting boxes miss extended arms and include the empty threshold layer.
#[derive(Default)]
pub(crate) struct DoorColumns {
    columns: HashMap<Key, Vec<DoorSpan>>,
    probes: Vec<DoorProbe>,
}

impl DoorColumns {
    pub fn new(model: &Model) -> Self {
        let mut result = Self::default();
        for (i, p) in model.parts.iter().enumerate() {
            if p.brick.shape != Shape::Door {
                continue;
            }
            let [x, _, z] = p.pos.map(i64::from);
            let at = |u, v| {
                let (dx, dz) = p.brick.rotate_cell(u, v);
                [x + i64::from(dx), z + i64::from(dz)]
            };
            let row = [0, 1, 2, 3].map(|u| at(u, 0));
            // The door can occupy either row beneath the two-stud-deep beam.
            let supports = [-1, 0, 1].map(|v| at(-1, v));
            for key in row.into_iter().chain(supports) {
                result.columns.entry(key).or_default();
            }
            result.probes.push(DoorProbe {
                part: i,
                row,
                hinge: at(-1, 0),
            });
        }
        result
    }

    pub fn record(&mut self, key: Key, part: usize, bottom: i64, top: i64) {
        if let Some(column) = self.columns.get_mut(&key) {
            column.push(DoorSpan { part, bottom, top });
        }
    }

    // For callers without a collision pass, keep and sort only relevant spans.
    pub fn collect(model: &Model) -> Result<Self, String> {
        let mut doors = Self::new(model);
        if !doors.probes.is_empty() {
            for (i, p) in model.parts.iter().enumerate() {
                let [x, y, z] = p.pos.map(i64::from);
                for c in cells(p.brick)? {
                    doors.record(
                        [x + i64::from(c.dx), z + i64::from(c.dz)],
                        i,
                        y + i64::from(c.bottom),
                        y + i64::from(c.top),
                    );
                }
            }
            for column in doors.columns.values_mut() {
                column.sort_by_key(|s| s.bottom);
            }
        }
        Ok(doors)
    }

    // Hinge contacts are independent of any obstruction above a leaf.
    pub fn lintels(
        self,
        model: &Model,
        hinge_link: &mut dyn FnMut(usize, usize),
    ) -> impl Iterator<Item = Lintel> {
        let Self { columns, probes } = self;
        let parts = &model.parts;
        let base = |i: usize| i64::from(parts[i].pos[1]);
        let above = |key, y| {
            let column = columns.get(&key)?;
            column
                .get(column.partition_point(|s| s.bottom < y))
                .map(|s| s.part)
        };
        let clip = |key, y| {
            let column = columns.get(&key)?;
            let s = column[..column.partition_point(|s| s.bottom <= y)].last()?;
            (y < s.top && matches!(parts[s.part].brick.shape, Shape::Brick | Shape::Tile))
                .then_some(s.part)
        };
        let mut lintels = HashMap::new();
        for DoorProbe { part, row, hinge } in probes {
            let top = base(part) + i64::from(DOOR_HEIGHT);
            let (Some(lower), Some(upper)) = (clip(hinge, base(part) + 1), clip(hinge, top - 1))
            else {
                continue;
            };
            hinge_link(part, lower);
            hinge_link(part, upper);

            // A hinged leaf and its posts can settle independently of the floor
            // above. Only the first piece over every cell of both leaves can be
            // the lintel. An unrelated higher course must not gain side links.
            let Some(j) = above(row[0], top) else {
                continue;
            };
            let beam = &parts[j];
            let dir = parts[part].brick.direction;
            let axis = usize::from(dir % 2);
            let end = usize::from(dir / 2);
            let [w, d] = crate::editor::footprint(beam.brick);
            let origin = [i64::from(beam.pos[0]), i64::from(beam.pos[2])];
            if beam.brick.shape != Shape::Brick
                || beam.brick.height != Height::Full
                || [w, d] != if axis == 0 { [8, 2] } else { [2, 8] }
                || row[0][axis] - origin[axis] != 7 * end as i64
                || row[1..].iter().any(|&cell| above(cell, top) != Some(j))
            {
                continue;
            }
            let support = |offset| {
                let mut key = origin;
                key[axis] += [-1, 8][end];
                key[1 - axis] += offset;
                let k = above(key, base(j))?;
                let p = &parts[k];
                (p.pos[1] == beam.pos[1]
                    && p.brick.shape == Shape::Brick
                    && p.brick.height == Height::Full)
                    .then_some(k)
            };
            if let [Some(a), Some(b)] = [0, 1].map(support) {
                lintels.entry((j, row[0][1 - axis])).or_insert([None; 2])[end] =
                    Some((part, [a, b]));
            }
        }
        lintels
            .into_iter()
            .filter_map(|((beam, _), [left, right])| {
                let (a, l) = left?;
                let (b, r) = right?;
                Some(Lintel {
                    beam,
                    ends: [l, r],
                    leaves: [a, b],
                })
            })
    }

    pub fn links(self, model: &Model, mut link: impl FnMut(usize, usize)) {
        for lintel in self.lintels(model, &mut link) {
            lintel.links(&mut link);
        }
    }

    fn connect(self, model: &Model, neighbors: &mut [Vec<usize>]) {
        self.links(model, |a, b| {
            neighbors[a].push(b);
            neighbors[b].push(a);
        });
    }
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
    validate_with_foundation(model, ids, &[])
}

/// Treat the given part indices as resting on one continuous foundation.
/// The generated terrain under these plates is omitted from the check.
pub(crate) fn validate_with_foundation(
    model: &Model,
    ids: &[u64],
    foundation: &[usize],
) -> Result<Value, String> {
    if ids.len() != model.parts.len() || ids.iter().collect::<HashSet<_>>().len() != ids.len() {
        return Err("Expected one unique instance ID per part".into());
    }

    // A bottom-up sweep keeps only overlapping layer intervals per column.
    // Stop comparing occupied cells after finding enough distinct bad pairs.
    let mut columns = HashMap::<_, Vec<(i64, usize)>>::new();
    let mut joints = HashMap::<_, Joint>::new();
    let mut collisions = BTreeMap::new();
    let mut neighbors = vec![Vec::new(); ids.len()];
    for pair in foundation.windows(2) {
        neighbors[pair[0]].push(pair[1]);
        neighbors[pair[1]].push(pair[0]);
    }
    let ordered = ordered_cells(model)?;
    let mut doors = DoorColumns::new(model);
    for (i, cell) in ordered {
        let [x0, y, z0] = model.parts[i].pos.map(i64::from);
        let layer = y + i64::from(cell.bottom);
        let top = y + i64::from(cell.top);
        let (u, v) = (x0 + i64::from(cell.dx), z0 + i64::from(cell.dz));
        let at = [u, layer, v];
        doors.record([u, v], i, layer, top);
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

    doors.connect(model, &mut neighbors);
    let truncated = collisions.len() > MAX_COLLISIONS;
    let reports: Vec<_> = collisions
        .into_iter()
        .take(MAX_COLLISIONS)
        .map(|((a, b), (kind, at))| json!({"kind": kind, "instanceIds": [a,b], "at": at}))
        .collect();
    Ok(report(ids, &neighbors, reports, truncated))
}

fn report(ids: &[u64], neighbors: &[Vec<usize>], reports: Vec<Value>, truncated: bool) -> Value {
    let (count, separated) = components(neighbors, ids);
    json!({
        "valid": reports.is_empty() && count == 1,
        "parts": ids.len(),
        "collisions": reports,
        "collisionsTruncated": truncated,
        "connectedComponents": count,
        "separated": &separated[..separated.len().min(MAX_SEPARATED)],
        "separatedCount": separated.len(),
        "separatedTruncated": separated.len() > MAX_SEPARATED,
        "limitations": "Uses full cells for inclined bodies, arch openings and partially covered round edges, plus conservative column bounds for posed figures. Checks stud connections, door hinge contacts and paired-door lintels. Does not assess load, balance or print tolerances."
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::blueprint::Part;

    fn part(pos: [i32; 3], brick: Brick) -> Part {
        Part {
            finish: Default::default(),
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
    fn door_clips_and_lintel_follow_the_hinge_in_every_direction() {
        use frustum_brick::architecture::Piece;
        let door = Brick {
            shape: Shape::Door,
            ..Brick::new(4, 1)
        };
        let tile = Brick {
            shape: Shape::Tile,
            height: Height::Quad,
            ..Brick::new(4, 1)
        };
        let mut parts = vec![
            part([0, 4, 0], door),
            part(
                [4, 4, 0],
                Brick {
                    direction: 2,
                    ..door
                },
            ),
            part([0, 4, 0], tile),
            part([-1, 0, 0], Brick::new(10, 1)),
            part([0, 24, 0], Brick::new(8, 2)),
        ];
        for layer in (4..24).step_by(4) {
            for x in [-1, 8] {
                parts.push(part([x, layer, 0], Brick::new(1, 1)));
            }
        }
        for x in [-1, 8] {
            parts.push(part([x, 24, 0], Brick::new(1, 2)));
        }
        let mut index = Index::default();
        for turns in 0..4 {
            let mut scene = model(
                parts
                    .iter()
                    .map(|p| {
                        let turned = Piece::new(p.pos, p.brick).turned(turns);
                        part(turned.at, turned.brick)
                    })
                    .collect(),
            );
            let mut check = |m: &Model| {
                let ids: Vec<_> = (1..=m.parts.len() as u64).collect();
                let result = validate(m, &ids).unwrap();
                assert_eq!(index.check(m, &ids).unwrap(), result);
                result
            };
            assert_eq!(check(&scene)["valid"], true);
            scene.parts[2].brick.shape = Shape::Brick;
            assert_eq!(check(&scene)["collisions"][0]["kind"], "studInterference");
            scene.parts[2].brick.height = Height::Full;
            assert_eq!(check(&scene)["collisions"][0]["kind"], "bodyOverlap");
            scene.parts[2].brick.shape = Shape::Tile;
            scene.parts[2].brick.height = Height::Quad;
            scene.parts[0].brick.direction = (turns + 2) % 4;
            assert_eq!(check(&scene)["connectedComponents"], 3);
            scene.parts[0].brick.direction = turns;
            // Both full end faces must meet beams at the lintel's height.
            scene.parts.last_mut().unwrap().brick.height = Height::Quad;
            assert_eq!(check(&scene)["connectedComponents"], 2);
            let narrow = Piece::new([8, 24, 0], Brick::new(1, 1)).turned(turns);
            *scene.parts.last_mut().unwrap() = part(narrow.at, narrow.brick);
            assert_eq!(check(&scene)["connectedComponents"], 2);
            scene.parts.pop();
            assert_eq!(check(&scene)["connectedComponents"], 2);
            scene.parts.pop();
            assert_eq!(check(&scene)["connectedComponents"], 2);
            scene.parts.pop(); // Missing the upper clip on the right wall.
            assert_eq!(check(&scene)["connectedComponents"], 3);
        }
    }

    #[test]
    fn a_shared_hinge_tile_connects_in_either_insertion_order() {
        let door = Brick {
            shape: Shape::Door,
            ..Brick::new(4, 1)
        };
        let tile = Brick {
            shape: Shape::Tile,
            height: Height::Quad,
            ..Brick::new(4, 1)
        };
        // The upper threshold also forms the top clip of the lower door.
        let mut scene = model(vec![
            part([-5, 0, 0], Brick::new(4, 1)),
            part([-2, 4, 0], Brick::new(2, 1)),
            part([0, 4, 0], door),
            part([-4, 23, 0], tile),
            part([-4, 23, 0], door),
        ]);
        for layer in (4..44).step_by(4) {
            scene.parts.push(part([-5, layer, 0], Brick::new(1, 1)));
        }
        let mut ids: Vec<_> = (1..=scene.parts.len() as u64).collect();
        let mut index = Index::default();
        for _ in 0..2 {
            let report = validate(&scene, &ids).unwrap();
            assert_eq!(report["valid"], true, "{report}");
            assert_eq!(index.check(&scene, &ids).unwrap(), report);
            scene.parts.swap(3, 4);
            ids.swap(3, 4);
        }
    }

    #[test]
    fn only_the_first_unobstructed_span_over_a_hinged_pair_can_be_a_lintel() {
        let door = Brick {
            shape: Shape::Door,
            ..Brick::new(4, 1)
        };
        let mut scene = model(vec![
            part([0, 0, 0], door),
            part(
                [4, 0, 0],
                Brick {
                    direction: 2,
                    ..door
                },
            ),
        ]);
        for x in [-1, 8] {
            for y in [0, 16] {
                scene.parts.push(part([x, y, 0], Brick::new(1, 1)));
            }
        }
        for y in [24, 32] {
            scene.parts.push(part([0, y, 0], Brick::new(8, 2)));
            for x in [-1, 8] {
                scene.parts.push(part([x, y, 0], Brick::new(1, 2)));
            }
        }
        let spans = |m: &Model| {
            let mut links = Vec::new();
            let mut doors = DoorColumns::new(m);
            for (i, cell) in ordered_cells(m).unwrap() {
                let [x, y, z] = m.parts[i].pos;
                doors.record(
                    [x + cell.dx, z + cell.dz].map(i64::from),
                    i,
                    (y + cell.bottom).into(),
                    (y + cell.top).into(),
                );
            }
            doors.links(m, |a, b| {
                if m.parts[a].brick.shape == Shape::Brick {
                    links.push((a, b));
                }
            });
            links
        };
        assert_eq!(spans(&scene), [(6, 7), (6, 8)]);
        // One corner of a round brick's bounding box can
        // overlap an upper clip without occupying its cell.
        let round = Brick {
            shape: Shape::RoundBrick,
            ..Brick::new(8, 8)
        };
        scene.parts.push(part([-8, 17, -7], round));
        assert_eq!(spans(&scene), [(6, 7), (6, 8)]);
        scene.parts.pop();
        // A piece behind the doors is fine, but an intervening course
        // in even one of the eight cells breaks the clear span.
        scene.parts.push(part([2, 20, 1], Brick::new(1, 1)));
        assert_eq!(spans(&scene), [(6, 7), (6, 8)]);
        scene.parts.last_mut().unwrap().pos[2] = 0;
        assert!(spans(&scene).is_empty());
        scene.parts.pop();
        scene.parts[8].pos[1] += 1;
        assert!(spans(&scene).is_empty());
        scene.parts[8].pos[1] -= 1;
        scene.parts.remove(5); // Missing upper clip.
        assert!(spans(&scene).is_empty());
        scene.parts.drain(..2); // Ordinary bricks do not connect at their sides.
        assert!(spans(&scene).is_empty());
    }

    #[test]
    fn index_tracks_layer_reordering_removal_and_rollback_by_id() {
        let brick = Brick::new(1, 1);
        let mut scene = model(vec![
            part([0, 4, 0], brick),
            part([8, 0, 0], brick),
            part([0, 0, 0], brick),
            part([8, 4, 0], brick),
        ]);
        let mut ids = vec![40, 100, 8, 7];
        let mut index = Index::default();
        let mut check = |m: &Model, ids: &[u64]| assert_eq!(index.check(m, ids), validate(m, ids));
        check(&scene, &ids);
        // Equal-sized components break ties in the new order.
        scene.parts.reverse();
        ids.reverse();
        check(&scene, &ids);
        let mut draft = scene.clone();
        draft.parts[0].pos[1] = 2;
        check(&draft, &ids); // Rejected overlap.
        draft.parts[3].pos[0] = 1;
        check(&draft, &ids); // The earlier collision is in an untouched column.
        check(&scene, &ids);
        scene.parts.remove(1);
        ids.remove(1);
        check(&scene, &ids);
        check(&scene, &[7, 7, 8]);
        scene.parts[2].brick.studs_x = 0;
        check(&scene, &ids);
        check(&model(vec![]), &[]);
        check(&draft, &[7, 8, 100, 40]);
    }

    #[test]
    fn index_updates_rotated_contacts_and_stud_interference() {
        let mut scene = model(vec![
            part(
                [0, 4, 0],
                Brick {
                    shape: Shape::InvertedSlope,
                    ..Brick::new(1, 3)
                },
            ),
            part([0, 0, 0], Brick::new(1, 1)),
        ]);
        let mut index = Index::default();
        let ids = [42, 3];
        for direction in 0..4 {
            scene.parts[0].brick.direction = direction;
            for step in 0..3 {
                scene.parts[1].pos = if direction % 2 == 0 {
                    [0, 0, step]
                } else {
                    [step, 0, 0]
                };
                assert_eq!(index.check(&scene, &ids), validate(&scene, &ids));
            }
        }
        let mut visitor = Brick {
            shape: Shape::Minifigure,
            ..Brick::new(2, 1)
        };
        scene.parts[1].pos = [-1, 8, 0];
        for name in frustum_brick::POSES {
            visitor.figure.pose = frustum_brick::Pose::named(name).unwrap();
            scene.parts[0].brick = visitor;
            assert_eq!(index.check(&scene, &ids), validate(&scene, &ids));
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
                let right = figure.rotate_cell(0, 0);
                let left = figure.rotate_cell(1, 0);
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
        assert_eq!(Index::default().check(&stack, &ids).unwrap(), report);
        assert_eq!(report["collisionsTruncated"], true);
        assert_eq!(
            report["collisions"].as_array().unwrap().len(),
            MAX_COLLISIONS
        );
        assert_eq!(report["separatedCount"], 999);
        assert_eq!(report["separated"].as_array().unwrap().len(), MAX_SEPARATED);
    }
}
