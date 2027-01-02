//! Search only pristine terrain. Every candidate has room for a full-width
//! turn, including the sidewalk on the outside of a bend.
mod passes;

use super::{
    terrain, Curve, Entrance, Home, Point, World, CELL_PLOTS, CELL_STUDS, DIRECTIONS, SIDE,
};
use std::cmp::Reverse;
use std::collections::{BinaryHeap, VecDeque};

const HALF_TREADS: i32 = CELL_STUDS / 4;
const CUT_FILL: i32 = 10;
const N: usize = SIDE as usize;
const CELLS: usize = N * N;
type Grid = Vec<Node>;

#[derive(Clone, Copy, Default, Debug)]
pub(super) struct Node {
    cost: i32, // Zero marks a blocked site.
    natural: i32,
    pub level: i32,
    pub bridge: bool,
    pub tunnel: bool,
    pub switchback: bool,
    pub roundabout: bool,
    // NW plot of the logical junction that occupies part of this cell.
    pub ring: Option<Point>,
    pub curve: Option<Curve>,
    border: bool,
    pub door: Option<Entrance>,
    pub exits: [u8; 4],
}

fn neighbor(i: usize, d: usize) -> Option<usize> {
    match d {
        0 => i.checked_sub(N),
        1 => (i % N < N - 1).then_some(i + 1),
        2 => (i + N < CELLS).then_some(i + N),
        _ => (!i.is_multiple_of(N)).then(|| i - 1),
    }
}

fn rim(i: usize) -> bool {
    i.is_multiple_of(N) || i % N == N - 1 || !(N..CELLS - N).contains(&i)
}

impl Node {
    fn fixed(&self) -> bool {
        self.border || self.door.is_some() || self.bridge || self.tunnel
    }

    // A disconnected border cap or an offset doorway may approach an
    // unrelated sidewalk at a different height. Keep a grass verge there.
    pub(super) fn verges(&self, nodes: &[Node], i: usize, path_width: u8) -> [bool; 4] {
        std::array::from_fn(|d| {
            let Some(j) = neighbor(i, d) else {
                return false;
            };
            let other = nodes[j];
            if self.exits[d] != 0 || !other.used() {
                return false;
            }
            // A narrower street leaves its own margin. Only an offset
            // doorway can use that margin all the way up to this sidewalk.
            self.cap_direction().is_some() && other.exits.contains(&(CELL_STUDS as u8))
                || other.door.is_some_and(|door| {
                    let axis = door.across();
                    let half = i32::from(path_width / 2);
                    match DIRECTIONS[d][axis] {
                        1 => door.point[axis] == half,
                        -1 => door.point[axis] == CELL_STUDS - half,
                        _ => false,
                    }
                })
        })
    }

    pub(super) fn cap_direction(&self) -> Option<Point> {
        if !self.border || self.exits.iter().filter(|&&w| w > 0).count() != 1 {
            return None;
        }
        self.exits
            .iter()
            .position(|&n| n > 0)
            .map(|d| DIRECTIONS[d])
    }
    pub(super) fn used(&self) -> bool {
        self.exits != [0; 4]
    }

    // One level junction or bend, or a straight with seven 2-stud treads on
    // either side of its two centre rows. Keep landings and border pairs fixed.
    fn run(&self) -> i32 {
        if self.fixed() {
            return 0;
        }
        match self.exits.map(|n| n != 0) {
            [false, true, false, true] | [true, false, true, false] => HALF_TREADS - 1,
            _ => 0,
        }
    }

    pub(super) fn height(&self, nodes: &[Node], i: usize, x: i32, z: i32) -> i32 {
        if let Some(curve) = self.curve {
            return curve.height(x, z);
        }
        if self.run() == 0 {
            return self.level;
        }
        let axis = if self.exits[0] > 0 { z } else { x };
        if let Some(corner) = self.ring {
            let centre = super::index(corner);
            // The ring takes the inner eight treads. Ramp the remaining
            // eight from the rim to the unchanged far edge of this cell.
            let k = if i > centre {
                axis + 1 - HALF_TREADS
            } else {
                HALF_TREADS - axis
            };
            let y = nodes[centre].level;
            let tip = self.outer_height(nodes, i, centre);
            return y + ((tip - y) * k.max(0) + HALF_TREADS / 2).div_euclid(HALF_TREADS);
        }
        self.straight_height(nodes, i, axis)
    }

    fn outer_height(&self, nodes: &[Node], i: usize, centre: usize) -> i32 {
        let edge = if i > centre { 2 * HALF_TREADS - 1 } else { 0 };
        self.straight_height(nodes, i, edge)
    }

    fn straight_height(&self, nodes: &[Node], i: usize, axis: i32) -> i32 {
        let positive = if self.exits[0] > 0 { 2 } else { 1 };
        let d = if axis < HALF_TREADS {
            (positive + 2) % 4
        } else {
            positive
        };
        let j = neighbor(i, d).expect("interior road");
        let steps = self.run() + 1 + nodes[j].run();
        let k = if axis < HALF_TREADS {
            HALF_TREADS - 1 - axis
        } else {
            axis - HALF_TREADS
        };
        (self.level * (steps - k) + nodes[j].level * k + steps / 2) / steps
    }
}

pub(super) fn passable(world: &World, p: Point) -> bool {
    terrain_cost(world, p).is_some()
}
fn terrain_cost(world: &World, at: Point) -> Option<(i32, i32)> {
    let s = world.generated_surface(at);
    if s.water.is_some()
        || s.elevation <= 0
        || terrain::shoreline(world.generator, at, s, &world.pack).is_some()
    {
        return None;
    }
    Some((s.elevation, land_cost(world, at, s)?))
}

fn land_cost(world: &World, at: Point, s: terrain::Surface<&str>) -> Option<i32> {
    if s.surface_id.is_some()
        || s.needs_profile()
        || world
            .pack
            .scenery_at_scale(
                s.biome,
                world.seed(),
                at,
                world.generator.scales.formation_scale.percent(),
            )
            .is_some()
    {
        return None;
    }
    let rule = world.pack.biome(s.biome)?.roads?;
    Some(i32::from(rule.routing_cost))
}

fn survey(world: &World, homes: &[Home<'_>], doors: &[Entrance], p: Point) -> Option<Node> {
    let mut low = i32::MAX;
    let mut high = 0;
    let mut sum = 0;
    let mut cost = 0;
    for z in p[1]..=p[1] + (CELL_PLOTS - 1) {
        for x in p[0]..=p[0] + (CELL_PLOTS - 1) {
            let at = [x, z];
            if homes.iter().any(|h| h.contains(at)) {
                return None;
            }
            let (y, weight) = terrain_cost(world, at)?;
            cost += weight;
            low = low.min(y);
            high = high.max(y);
            sum += y;
        }
    }
    let door = doors.iter().find(|e| e.cell == p).copied();
    if high - low > 24 && door.is_none() {
        return None;
    }
    let area = CELL_PLOTS * CELL_PLOTS;
    let natural = door.map_or((sum + area / 2) / area, |e| e.height);
    Some(Node {
        cost: (4 * cost + area / 2) / area + high - low,
        natural,
        level: natural,
        door,
        ..Node::default()
    })
}

// Both districts choose the lowest-cost crossing by inspecting the same
// absolute pairs in the same order. No dependency on another cached plan.
fn crossing(
    world: &World,
    origin: Point,
    homes: &[Home<'_>],
    doors: &[Entrance],
    nodes: &[Node],
    d: usize,
) -> Option<(usize, i32)> {
    let [dx, dz] = DIRECTIONS[d];
    let mut best = None;
    for u in 2..N - 2 {
        let i = [u, u * N + N - 1, (N - 1) * N + u, u * N][d];
        let a = nodes[i];
        if a.cost == 0 || a.door.is_some() {
            continue;
        }
        let x = origin[0] + CELL_PLOTS * (i % N) as i32;
        let z = origin[1] + CELL_PLOTS * (i / N) as i32;
        let p = [
            x.checked_add(CELL_PLOTS * dx)?,
            z.checked_add(CELL_PLOTS * dz)?,
        ];
        super::district(p)?;
        let Some(b) = survey(world, homes, doors, p) else {
            continue;
        };
        if b.door.is_some() {
            continue;
        }
        let rise = (a.natural - b.natural).abs();
        if rise > 10 {
            continue;
        }
        // Reserve one straight approach inside both districts. This
        // keeps unrelated main roads from running flush along a border.
        let near = nodes[neighbor(i, (d + 2) % 4)?];
        let far_at = [
            p[0].checked_add(CELL_PLOTS * dx)?,
            p[1].checked_add(CELL_PLOTS * dz)?,
        ];
        let Some(far) = survey(world, homes, doors, far_at) else {
            continue;
        };
        if near.cost == 0 || near.door.is_some() || far.door.is_some() {
            continue;
        }
        let ramp = (near.natural - a.natural).abs() + (far.natural - b.natural).abs();
        let salt = terrain::hash(world.seed(), x.min(p[0]) as i64, z.min(p[1]) as i64, 127);
        let score = a.cost
            + b.cost
            + rise * 4
            + ramp * 2
            + ((2 * u + 1) as i32 - SIDE).abs()
            + (salt % 13) as i32;
        let candidate = (score, u, i, (a.natural + b.natural + 1) / 2);
        if best.is_none_or(|v| candidate < v) {
            best = Some(candidate);
        }
    }
    best.map(|(_, _, i, y)| (i, y))
}

// Full-width streets reach both sides of their routing cell. A switchback
// that doubles back immediately can pinch a sidewalk or leave a cliff in
// the middle of the pavement. Check each interior pair once, north and east.
fn touches_unrelated_street(nodes: &[Node]) -> bool {
    let wide = |node: &Node| !node.border && node.exits.contains(&(CELL_STUDS as u8));
    nodes.iter().enumerate().any(|(i, node)| {
        wide(node)
            && (0..2).any(|d| node.exits[d] == 0 && neighbor(i, d).is_some_and(|j| wide(&nodes[j])))
    })
}

// A* joins the closest viable point of an existing network. Manhattan
// distance to its enclosing box is an admissible lower bound. Stable queue
// ordering resolves equal-cost routes identically on native and Wasm.
fn attach(nodes: &mut Grid, start: usize, targets: &[bool; CELLS], width: u8, step: i32) -> bool {
    let mut bounds = [N, N, 0, 0];
    for (i, _) in targets.iter().enumerate().filter(|(_, t)| **t) {
        bounds = [
            bounds[0].min(i % N),
            bounds[1].min(i / N),
            bounds[2].max(i % N),
            bounds[3].max(i / N),
        ];
    }
    if bounds[0] == N {
        return false;
    }
    let estimate = |i: usize| {
        let (x, z) = (i % N, i / N);
        (x.abs_diff(x.clamp(bounds[0], bounds[2])) + z.abs_diff(z.clamp(bounds[1], bounds[3])))
            as i32
            * 4
    };
    let mut queue = BinaryHeap::from([Reverse((estimate(start), 0, start))]);
    let mut previous: [Option<(usize, usize)>; CELLS] = [None; CELLS];
    let mut distance = [i32::MAX; CELLS];
    distance[start] = 0;
    while let Some(Reverse((_, cost, i))) = queue.pop() {
        if distance[i] != cost {
            continue;
        }
        if targets[i] {
            let mut trial = nodes.clone();
            let mut next = i;
            while let Some((j, d)) = previous[next] {
                trial[j].exits[d] = width;
                trial[next].exits[(d + 2) % 4] = width;
                next = j;
            }
            if width == CELL_STUDS as u8 && touches_unrelated_street(&trial) {
                continue;
            }
            if grade(&mut trial, step) {
                *nodes = trial;
                return true;
            }
            continue;
        }
        // Join a main street as soon as the sidewalks meet. Continuing
        // alongside it would block alternatives with a lower-cost dead end.
        let alongside = width == CELL_STUDS as u8
            && (0..4).any(|d| neighbor(i, d).is_some_and(|j| targets[j] && !nodes[j].border));
        for d in 0..4 {
            let Some(j) = neighbor(i, d) else {
                continue;
            };
            if alongside && !targets[j] {
                continue;
            }
            let dest = &nodes[j];
            if dest.cost == 0 || (!targets[j] && (dest.door.is_some() || dest.border)) {
                continue;
            }
            if width > 8 && rim(j) && (!dest.border || rim(i)) {
                continue;
            }
            if nodes[i].border && rim(j) || dest.border && rim(i) {
                continue;
            }
            let rise = (dest.natural - nodes[i].natural).abs();
            let turn = previous[i].is_some_and(|(_, last)| last != d);
            let weight =
                cost + dest.cost + rise * 3 + 12 * i32::from(turn) + 12 * i32::from(rim(j));
            if weight < distance[j] {
                distance[j] = weight;
                previous[j] = Some((i, d));
                queue.push(Reverse((weight + estimate(j), weight, j)));
            }
        }
    }
    false
}

// Propagate the highest and lowest reachable grades from all landings at
// once. Also propagate the natural heights in both directions so cut and
// fill share the work. The midpoint of two step-limited profiles is still
// step-limited. Never change a boundary to solve a problem on just one side.
fn grade(nodes: &mut [Node], step: i32) -> bool {
    let mut bounds = [[0; 4]; CELLS];
    let mut queue = VecDeque::new();
    let mut pending = [false; CELLS];
    for (i, node) in nodes.iter().enumerate().filter(|(_, n)| n.used()) {
        let y = node.natural;
        let adjustment = if node.fixed() { 0 } else { CUT_FILL };
        bounds[i] = [(y - adjustment).max(1), y + adjustment, y, y];
        queue.push_back(i);
        pending[i] = true;
    }
    while let Some(i) = queue.pop_front() {
        pending[i] = false;
        for (d, &width) in nodes[i].exits.iter().enumerate() {
            if width == 0 {
                continue;
            }
            let Some(j) = neighbor(i, d) else {
                continue;
            };
            let max = step * (nodes[i].run() + 1 + nodes[j].run());
            let [a, b, c, e] = bounds[i];
            let [lo, hi, up, down] = bounds[j];
            let next = [
                lo.max(a - max),
                hi.min(b + max),
                up.max(c - max),
                down.min(e + max),
            ];
            if next[0] > next[1] {
                return false;
            }
            if next != bounds[j] {
                bounds[j] = next;
                if !pending[j] {
                    queue.push_back(j);
                    pending[j] = true;
                }
            }
        }
    }
    for (i, node) in nodes.iter_mut().enumerate().filter(|(_, n)| n.used()) {
        let [lo, hi, up, down] = bounds[i];
        node.level = ((up + down + 1) / 2).clamp(lo, hi);
    }
    true
}

pub(super) fn network(
    world: &World,
    origin: Point,
    homes: &[Home<'_>],
    doors: &[Entrance],
) -> Grid {
    let settings = world.generator.scales.roads;
    let mut nodes: Grid = (0..CELLS)
        .map(|i| {
            let p = [
                origin[0] + CELL_PLOTS * (i % N) as i32,
                origin[1] + CELL_PLOTS * (i / N) as i32,
            ];
            survey(world, homes, doors, p).unwrap_or_default()
        })
        .collect();
    let mut connections = Vec::new();
    // Prefer a through street first. The perpendicular pair can either
    // intersect it or join at separate T-junctions.
    for d in [0, 2, 1, 3] {
        if let Some((i, y)) = crossing(world, origin, homes, doors, &nodes, d) {
            nodes[i].exits[d] = settings.main_road_width;
            nodes[i].natural = y;
            nodes[i].level = y;
            nodes[i].border = true;
            connections.push((i, settings.main_road_width));
        }
    }
    for (i, node) in nodes.iter().enumerate() {
        if node.door.is_some() {
            connections.push((i, settings.local_road_width));
        }
    }
    let mut targets = [false; CELLS];
    let mut passes = None;
    let step = i32::from(settings.max_step_height);
    for (i, width) in connections {
        if !attach(&mut nodes, i, &targets, width, step)
            && width == CELL_STUDS as u8
            && targets.contains(&true)
            && (settings.bridges || settings.tunnels || settings.switchbacks)
        {
            let terrain =
                passes.get_or_insert_with(|| passes::survey(world, origin, homes, &nodes));
            passes::attach(&mut nodes, terrain, i, &targets, settings);
        }
        targets[i] = true;
        for (j, node) in nodes.iter().enumerate() {
            if node.used() && !node.border && !node.bridge && !node.tunnel {
                targets[j] = true;
            }
        }
    }
    if settings.roundabouts && settings.main_road_width == CELL_STUDS as u8 {
        reserve_roundabouts(world, origin, &mut nodes, homes, doors, step);
    }
    expand_bends(world, origin, &mut nodes, step);
    nodes
}

// A 64-stud roundabout covers a full junction plus half of each
// neighbouring cell. Reserve all approaches before fitting wide bends.
fn reserve_roundabouts(
    world: &World,
    origin: Point,
    nodes: &mut [Node],
    homes: &[Home<'_>],
    doors: &[Entrance],
    step: i32,
) {
    use super::{in_roundabout, tiles, RING_MARGIN, ROUNDABOUT_PLOTS};
    let half_path = i32::from(world.generator.scales.roads.path_width / 2);
    for i in 0..nodes.len() {
        let hub = nodes[i];
        if rim(i) || hub.fixed() || hub.exits.iter().filter(|&&w| w == CELL_STUDS as u8).count() < 3
        {
            continue;
        }
        let corner = [
            origin[0] + (i % N) as i32 * CELL_PLOTS,
            origin[1] + (i / N) as i32 * CELL_PLOTS,
        ];
        let cells = || (i - N..=i + N).step_by(N).flat_map(|j| j - 1..=j + 1);
        // Off-axis cells must be free. Every connected arm must continue
        // straight and have enough length left to meet the existing grade.
        if !cells().all(|j| {
            let site = nodes[j];
            if site.ring.is_some() || site.door.is_some() || site.bridge || site.tunnel {
                return false;
            }
            if i == j {
                return true;
            }
            let Some(d) = (0..4).find(|&d| neighbor(i, d) == Some(j)) else {
                return !site.used();
            };
            let width = hub.exits[d];
            if width == 0 {
                return !site.used();
            }
            let straight = if d % 2 == 0 {
                [width, 0, width, 0]
            } else {
                [0, width, 0, width]
            };
            if site.exits != straight {
                return false;
            }
            if site.border {
                (site.level - hub.level).abs() <= step
            } else {
                (site.outer_height(nodes, j, i) - hub.level).abs() <= HALF_TREADS * step
            }
        }) {
            continue;
        }
        // Survey just the plots that will actually be paved, including the
        // inside corners that did not belong to the original road network.
        let fits = (0..ROUNDABOUT_PLOTS).all(|z| {
            (0..ROUNDABOUT_PLOTS).all(|x| {
                if !tiles::roundabout_plot([x * crate::PLOT_STUDS, z * crate::PLOT_STUDS]) {
                    return true;
                }
                let p = [corner[0] - RING_MARGIN + x, corner[1] - RING_MARGIN + z];
                !homes.iter().any(|h| h.contains(p))
                    && terrain_cost(world, p)
                        .is_some_and(|(y, _)| (y - hub.level).abs() <= CUT_FILL)
            })
        });
        if !fits
            || doors.iter().any(|d| {
                d.landings(half_path)
                    .any(|(p, _, _)| in_roundabout(corner, p))
            })
        {
            continue;
        }
        nodes[i].roundabout = true;
        for j in cells() {
            nodes[j].ring = Some(corner);
        }
    }
}

// Keep the surveyed graph for connectivity. Reserve the entire swept area
// before changing any tiles, so later turns cannot reuse an approach or
// cut across the inside of a previous bend.
fn expand_bends(world: &World, origin: Point, nodes: &mut [Node], step: i32) {
    const W: u8 = CELL_STUDS as u8;
    for i in 0..nodes.len() {
        let n = nodes[i];
        let arms = match n.exits {
            [W, W, 0, 0] => [1, -1],
            [0, W, W, 0] => [1, 1],
            [0, 0, W, W] => [-1, 1],
            [W, 0, 0, W] => [-1, -1],
            _ => continue,
        };
        let pos = [i as i32 % SIDE, i as i32 / SIDE];
        let centre = std::array::from_fn(|a| origin[a] + pos[a] * CELL_PLOTS + CELL_PLOTS / 2);
        let biome = world
            .pack
            .biome(world.generated_surface(centre).biome)
            .unwrap();
        // Keep the climbing traverse long on mountain roads and hairpins.
        let max_reach = if n.switchback || biome.peak_boost > 0 {
            1
        } else {
            2
        };
        for reach in (1..=max_reach).rev() {
            // District crossings and their shared grades stay fixed.
            if rim(i) || (0..2).any(|a| !(1..SIDE - 1).contains(&(pos[a] + reach * arms[a]))) {
                continue;
            }
            let at = |[x, z]: Point| (i as i32 + x + SIDE * z) as usize;
            let mut curve = Curve {
                arms,
                cell: [0; 2],
                reach,
                switchback: n.switchback,
                level: n.level,
                tips: [0; 2],
            };
            let fits = curve.cells().all(|cell| {
                let site = nodes[at(cell)];
                if site.fixed() || site.ring.is_some() || site.curve.is_some() || site.cost == 0 {
                    return false;
                }
                match cell {
                    [0, 0] => true,
                    [_, 0] => site.exits == [0, W, 0, W],
                    [0, _] => site.exits == [W, 0, W, 0],
                    _ => !site.used() && (site.natural - n.level).abs() <= CUT_FILL,
                }
            });
            if !fits {
                continue;
            }
            // Meet the unmodified straight on its exact last tread.
            for axis in 0..2 {
                let mut cell = [0; 2];
                cell[axis] = arms[axis] * reach;
                let j = at(cell);
                let edge = if arms[axis] > 0 {
                    CELL_STUDS / 2 - 1
                } else {
                    0
                };
                curve.tips[axis] = nodes[j].height(nodes, j, edge, edge);
            }
            if curve
                .tips
                .iter()
                .any(|tip| (tip - n.level).abs() > curve.rise_limit(step))
            {
                continue;
            }
            for cell in curve.cells() {
                nodes[at(cell)].curve = Some(Curve { cell, ..curve });
            }
            break;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::WorldScales;
    use frustum_content::{Pack, Registry};
    use std::{path::Path, sync::LazyLock};

    fn world(scales: WorldScales) -> World {
        static CONTENT: LazyLock<Vec<u8>> = LazyLock::new(|| {
            let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../content");
            Registry::load(path).unwrap().compile().unwrap()
        });
        World::with_scales(201, Pack::from_bytes(&CONTENT).unwrap(), 2, scales).unwrap()
    }

    #[test]
    fn bend_reservations_preserve_obstructions_and_steep_approaches() {
        let w = world(WorldScales::configured().unwrap());
        let origin = [50, 146];
        let entry = w.road_entry(origin);
        let mut nodes = entry.graph(&w, origin).nodes.clone();
        let corner = super::super::index([82, 186]);
        assert_eq!(nodes[corner].curve.unwrap().reach, 2);
        for n in &mut nodes {
            n.curve = None;
        }
        // A blocked outer approach leaves room for a quarter circle.
        // Blocking the inside of that circle requires a compact corner.
        nodes[corner - 2].tunnel = true;
        let mut reduced = nodes.clone();
        expand_bends(&w, origin, &mut reduced, 1);
        assert_eq!(reduced[corner].curve.unwrap().reach, 1);
        assert!(reduced[corner - 2].curve.is_none());
        nodes[corner - N - 1].cost = 0;
        expand_bends(&w, origin, &mut nodes, 1);
        assert!(nodes[corner].curve.is_none());
        assert!(nodes[corner - N - 1].curve.is_none());
        // The grades at the two ends of this hairpin are too far apart
        // for the shortened approaches to meet at the original level.
        let steep = w.road_node([34, -18]);
        assert!(steep.switchback && steep.curve.is_none());
    }

    #[test]
    fn roundabouts_leave_obstructed_or_steep_junctions_intact() {
        let w = world(WorldScales::configured().unwrap());
        let corner = [82, 122];
        let origin = super::super::district(corner).unwrap();
        let entry = w.road_entry(origin);
        let mut nodes = entry.graph(&w, origin).nodes.clone();
        let i = super::super::index(corner);
        assert!(nodes[i].roundabout);
        for n in &mut nodes {
            n.ring = None;
            n.roundabout = false;
            n.curve = None;
        }
        let check = |mut trial: Grid, fits: bool| {
            reserve_roundabouts(&w, origin, &mut trial, &[], &[], 1);
            assert_eq!(trial[i].exits, [32; 4]);
            assert_eq!(trial[i].roundabout, fits);
            assert_eq!(trial[i + N + 1].ring, fits.then_some(corner));
        };
        check(nodes.clone(), true);
        let mut bridge = nodes.clone();
        bridge[i - 1].bridge = true;
        check(bridge, false);
        let mut street = nodes.clone();
        street[i + N + 1].exits = [8, 0, 8, 0];
        check(street, false);
        // The short approach has just eight steps to reach the original grade.
        for j in [i - 1, i - 2] {
            nodes[j].level = nodes[i].level + HALF_TREADS + 1;
        }
        check(nodes, false);
    }

    #[test]
    fn shortened_approaches_meet_the_ring_and_the_original_outer_tread() {
        let w = world(WorldScales::configured().unwrap());
        let corner = [82, 122];
        let origin = super::super::district(corner).unwrap();
        let mut nodes = w.road_entry(origin).graph(&w, origin).nodes.clone();
        let i = super::super::index(corner);
        let level = nodes[i].level;
        for d in 0..4 {
            let j = neighbor(i, d).unwrap();
            let outer = neighbor(j, d).unwrap();
            let rise = if d % 2 == 0 { 8 } else { -8 };
            nodes[j].level = level + rise;
            nodes[outer].level = level + rise;
            for k in 0..HALF_TREADS {
                let t = if j > i {
                    HALF_TREADS + k
                } else {
                    HALF_TREADS - 1 - k
                };
                let y = nodes[j].height(&nodes, j, t, t);
                assert_eq!(y, level + (k + 1) * rise.signum());
            }
        }
    }

    #[test]
    fn optional_routes_respect_their_switches_and_width() {
        let configured = |change: fn(&mut crate::RoadSettings)| {
            let mut profile = WorldScales::configured().unwrap();
            change(&mut profile.roads);
            world(profile)
        };
        let features = |w: World| {
            [
                w.road_node([86, 58]).bridge,
                w.road_node([214, 182]).tunnel,
                w.road_node([34, -18]).switchback,
                w.road_node([82, 122]).roundabout,
            ]
        };
        assert_eq!(features(configured(|_| {})), [true; 4]);
        assert_eq!(features(configured(|s| s.main_road_width = 24)), [false; 4]);
        let w = configured(|s| s.bridges = false);
        assert!(!w.road_node([86, 58]).bridge);
        let w = configured(|s| s.tunnels = false);
        assert!(!w.road_node([214, 182]).tunnel);
        let w = configured(|s| s.switchbacks = false);
        assert!(!w.road_node([34, -18]).switchback);
        let w = configured(|s| s.roundabouts = false);
        assert!(!w.road_node([82, 122]).roundabout);
        assert_eq!(w.road_node([82, 122]).exits, [32; 4]);
    }

    #[test]
    fn mountain_routes_have_reciprocal_graded_approaches_and_level_spans() {
        let w = world(WorldScales::configured().unwrap());
        for p in [[86, 58], [214, 182], [34, -18], [-82, -90]] {
            let origin = super::super::district(p).unwrap();
            let entry = w.road_entry(origin);
            let nodes = &entry.graph(&w, origin).nodes;
            for (i, n) in nodes.iter().enumerate().filter(|(_, n)| n.used()) {
                if n.bridge || n.tunnel {
                    assert!(matches!(n.exits, [0, 32, 0, 32] | [32, 0, 32, 0]));
                    assert_eq!(n.run(), 0);
                    assert!(!n.bridge || n.level >= 18);
                }
                for (d, &width) in n.exits.iter().enumerate().filter(|(_, w)| **w > 0) {
                    let [dx, dz] = DIRECTIONS[d];
                    let next = [
                        origin[0] + (i as i32 % SIDE + dx) * CELL_PLOTS,
                        origin[1] + (i as i32 / SIDE + dz) * CELL_PLOTS,
                    ];
                    let other = w.road_node(next);
                    assert_eq!(other.exits[(d + 2) % 4], width);
                    assert!((n.level - other.level).abs() <= n.run() + 1 + other.run());
                    if (n.bridge && other.bridge)
                        || (n.tunnel && other.tunnel)
                        || neighbor(i, d).is_none()
                    {
                        assert_eq!(n.level, other.level);
                    }
                }
            }
        }
    }
}
