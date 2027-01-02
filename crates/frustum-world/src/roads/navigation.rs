//! Route on the same, reciprocal cell exits used to paint the street.
//! Lane coordinates use studs; graph coordinates use the NW plot of a cell.
use super::{
    district, in_roundabout, offset, route::Node, tiles, Point, World, CELL_PLOTS, CELL_STUDS,
    DIRECTIONS, RING_LANE_RADIUS, RING_MARGIN, ROUNDABOUT_STUDS,
};
use crate::PLOT_STUDS;
use schemars::JsonSchema;
use serde::Serialize;
use std::cmp::Reverse;
use std::collections::{BTreeMap, BinaryHeap};

#[derive(Debug, Clone, PartialEq, Serialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct VehicleRoute {
    pub distance_studs: f64,
    /// Right-hand lane centres in world studs [x, y, z], Y relative to sea level.
    pub waypoints: Vec<[f64; 3]>,
    pub steps: Vec<VehicleStep>,
}

#[derive(Debug, Clone, PartialEq, Serialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct VehicleStep {
    /// Northwest plot of the routing cell.
    pub cell: [i32; 2],
    /// Zero-based index into the route's waypoints.
    pub first_waypoint: usize,
    pub maneuver: VehicleManeuver,
    pub bridge: bool,
    pub tunnel: bool,
    pub switchback: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub enum VehicleManeuver {
    Straight,
    Left,
    Right,
    Roundabout,
}

const LIMIT: usize = 256;
const HALF: f64 = CELL_STUDS as f64 / 2.;
type Centre = [f64; 2];

fn blocks(a: Point, b: Point) -> u64 {
    (u64::from(a[0].abs_diff(b[0])) + u64::from(a[1].abs_diff(b[1]))) / CELL_PLOTS as u64
}

impl World {
    /// Find a right-hand route between two generated street plots. Endpoints
    /// snap to lane centres in their respective cells. Never leave a partial
    /// route when the search exhausts its 256-cell budget.
    pub fn vehicle_route(&self, from: Point, to: Point) -> Result<VehicleRoute, String> {
        if !self.generator.scales.roads.enabled {
            return Err("Generated roads are disabled".into());
        }
        let endpoint = |p: Point| {
            if self.road(p).is_none_or(|deck| deck.id == "paving.path") {
                return Err(format!("Plot {p:?} is not a generated street"));
            }
            let cell = p.map(|v| v - offset(v, CELL_PLOTS));
            let node = self.road_node(cell);
            // Only the inner half of each approach belongs to the ring.
            if let Some(centre) = node.ring.filter(|&c| in_roundabout(c, p)) {
                return Ok(centre);
            }
            // Part of the lane can occupy a previously empty diagonal
            // cell. Both approaches and the inside all share one turn.
            Ok(node.curve.map_or(cell, |c| c.corner(cell)))
        };
        let start = endpoint(from)?;
        let goal = endpoint(to)?;
        let cells = self.vehicle_cells(start, goal)?;
        let mut route = VehicleRoute {
            distance_studs: 0.,
            waypoints: Vec::new(),
            steps: Vec::new(),
        };
        for (i, &cell) in cells.iter().enumerate() {
            let node = self.road_node(cell);
            // The original graph still connects the two approaches. Emit
            // their replacement geometry once at the logical corner.
            if node.curve.is_some_and(|c| c.cell != [0; 2]) {
                continue;
            }
            let arm = |&next: &Point| {
                DIRECTIONS
                    .iter()
                    .position(|&[x, z]| {
                        [x * CELL_PLOTS, z * CELL_PLOTS] == [next[0] - cell[0], next[1] - cell[1]]
                    })
                    .expect("consecutive road cells")
            };
            let entry = i.checked_sub(1).map(|p| arm(&cells[p]));
            let exit = cells.get(i + 1).map(arm);
            let ring_arm = node
                .ring
                .filter(|&c| blocks(cell, c) == 1)
                .as_ref()
                .map(arm);
            let centre = cell.map(|c| f64::from(c) * f64::from(PLOT_STUDS) + HALF);
            let relative = |p: Point| {
                std::array::from_fn(|a| (f64::from(p[a]) + 0.5) * f64::from(PLOT_STUDS) - centre[a])
            };
            let (maneuver, samples) =
                lane(node, entry, exit, ring_arm, relative(from), relative(to))
                    .ok_or("No drivable lane between these plots")?;
            route.steps.push(VehicleStep {
                cell,
                first_waypoint: route.waypoints.len(),
                maneuver,
                bridge: node.bridge,
                tunnel: node.tunnel,
                switchback: node.switchback,
            });
            for [dx, dz] in samples {
                let x = centre[0] + dx;
                let z = centre[1] + dz;
                let [u, v] = [dx, dz].map(|n| (n + HALF).floor() as i32);
                let plot = [
                    cell[0] + u.div_euclid(PLOT_STUDS),
                    cell[1] + v.div_euclid(PLOT_STUDS),
                ];
                let deck = self
                    .road(plot)
                    .ok_or("Route interrupted by a missing road deck")?;
                let tread =
                    (v.rem_euclid(PLOT_STUDS) / 2 * 4 + u.rem_euclid(PLOT_STUDS) / 2) as usize;
                let y = f64::from(deck.heights[tread] + 1) / 3.;
                if let Some([a, b, c]) = route.waypoints.last() {
                    route.distance_studs +=
                        ((x - a).powi(2) + (y - b).powi(2) + (z - c).powi(2)).sqrt();
                }
                route.waypoints.push([x, y, z]);
            }
        }
        Ok(route)
    }

    // Treat damage or building edits on the generated deck as a closure
    // of its junction. An edit on the grass beside a narrow street is fine.
    fn closed_street(&self, cell: Point) -> bool {
        if self.changes.edits.is_empty()
            && self.changes.removed.is_empty()
            && self.lots.is_empty()
            && self.placed.is_empty()
        {
            return false;
        }
        let node = self.road_node(cell);
        if let Some(curve) = node.curve {
            // There are no intervening branches. Every trip through any
            // part of this bend visits its logical corner.
            return curve.cell == [0; 2]
                && curve.cells().any(|[x, z]| {
                    self.damaged_deck([cell[0] + x * CELL_PLOTS, cell[1] + z * CELL_PLOTS], None)
                });
        }
        self.damaged_deck(cell, node.ring)
    }

    fn damaged_deck(&self, cell: Point, ring: Option<Point>) -> bool {
        // Check the whole 8×8-plot junction at its logical centre. A cut
        // on the remaining straight closes only that approach.
        let margin = if ring == Some(cell) { RING_MARGIN } else { 0 };
        let extent = |c| c - margin..=c + (CELL_PLOTS - 1 + margin);
        for z in extent(cell[1]) {
            for x in extent(cell[0]) {
                let plot = [x, z];
                if ring.is_some_and(|c| c != cell && in_roundabout(c, plot)) {
                    continue;
                }
                let overwritten = self.edit(plot).is_some()
                    || self.lots.contains_key(&plot)
                    || self.placed.contains_key(&plot);
                if !overwritten && !self.removed_in(plot, PLOT_STUDS) {
                    continue;
                }
                if let Some(deck) = self.generated_road(plot) {
                    if overwritten
                        || deck.parts.iter().any(|part| {
                            part.key.starts_with("road-")
                                && self.missing_part(plot, deck.base, [0; 2], part)
                        })
                    {
                        return true;
                    }
                }
            }
        }
        false
    }

    // Unit edge costs and an admissible Manhattan heuristic. Both district
    // graphs must agree on every exit. The priority queue also orders ties.
    fn vehicle_cells(&self, start: Point, goal: Point) -> Result<Vec<Point>, String> {
        let budget = "Vehicle route exceeds the 256-cell search limit";
        if blocks(start, goal) >= LIMIT as u64 {
            return Err(budget.into());
        }
        let mut queue = BinaryHeap::from([Reverse((blocks(start, goal), 0, start))]);
        let mut reached = BTreeMap::from([(start, (0_u64, None))]);
        let mut visits = 0;
        while let Some(Reverse((_, cost, cell))) = queue.pop() {
            if cost != reached[&cell].0 {
                continue;
            }
            visits += 1;
            if visits > LIMIT {
                return Err(budget.into());
            }
            if self.closed_street(cell) {
                continue;
            }
            if cell == goal {
                let mut path = vec![cell];
                let mut previous = reached[&cell].1;
                while let Some(p) = previous {
                    path.push(p);
                    previous = reached[&p].1;
                }
                path.reverse();
                return Ok(path);
            }
            let node = self.road_node(cell);
            for (d, [dx, dz]) in DIRECTIONS.iter().copied().enumerate() {
                let width = node.exits[d];
                if width < 8 {
                    continue;
                }
                let Some(x) = cell[0].checked_add(dx * CELL_PLOTS) else {
                    continue;
                };
                let Some(z) = cell[1].checked_add(dz * CELL_PLOTS) else {
                    continue;
                };
                let next = [x, z];
                if reached.get(&next).is_some_and(|&(c, _)| c <= cost + 1)
                    || district(next).is_none()
                    || self.road_node(next).exits[(d + 2) % 4] != width
                {
                    continue;
                }
                reached.insert(next, (cost + 1, Some(cell)));
                queue.push(Reverse((cost + 1 + blocks(next, goal), cost + 1, next)));
            }
        }
        Err("No connected vehicle route between these street plots".into())
    }
}

// An endpoint in a junction has a choice of approaches. Snap to the closest
// legal lane, preserving the travel order when both plots share one cell.
fn lane(
    node: Node,
    entry: Option<usize>,
    exit: Option<usize>,
    ring_arm: Option<usize>,
    from: Centre,
    to: Centre,
) -> Option<(VehicleManeuver, Vec<Centre>)> {
    let mut best = None;
    let mut error = f64::INFINITY;
    let dead_end = node.exits.iter().filter(|&&w| w >= 8).count() == 1;
    for a in 0..4 {
        if entry.is_some_and(|d| d != a) {
            continue;
        }
        for b in 0..4 {
            if (a == b && !node.roundabout) || exit.is_some_and(|d| d != b) {
                continue;
            }
            let (wa, wb) = (node.exits[a], node.exits[b]);
            if (wa < 8 || wb < 8) && !(dead_end && (a + 2) % 4 == b && wa.max(wb) >= 8) {
                continue;
            }
            let (turn, mut points) = trajectory(node, a, b);
            // Before snapping endpoints, exclude a dead-end cap or the
            // half of a straight already covered by the roundabout.
            if wa < 8 || ring_arm == Some(a) {
                points.drain(..points.len() / 2);
            } else if wb < 8 || ring_arm == Some(b) {
                points.truncate(points.len() / 2);
            }
            let closest = |[x, z]: Centre| {
                points
                    .iter()
                    .enumerate()
                    .map(|(i, [u, v])| (i, (x - u).powi(2) + (z - v).powi(2)))
                    .min_by(|a, b| a.1.total_cmp(&b.1))
                    .unwrap()
            };
            let (first, start) = if entry.is_none() {
                closest(from)
            } else {
                (0, 0.)
            };
            let (last, end) = if exit.is_none() {
                closest(to)
            } else {
                (points.len() - 1, 0.)
            };
            if first <= last && start + end < error {
                error = start + end;
                // A trip confined to the straight diagonal between two
                // bends doesn't cross the midpoint of either turn.
                let crosses = |mid| first < mid && last >= mid;
                let turning = if let Some(curve) = node.curve {
                    let mid = (curve.first_turn_fraction() * points.len() as f64).round() as usize;
                    crosses(mid) || crosses(points.len() - mid)
                } else {
                    crosses(points.len() / 2)
                };
                let maneuver =
                    if matches!(turn, VehicleManeuver::Left | VehicleManeuver::Right) && !turning {
                        VehicleManeuver::Straight
                    } else {
                        turn
                    };
                best = Some((maneuver, points[first..=last].to_vec()));
            }
        }
    }
    best
}

fn lane_offset(width: u8) -> f64 {
    // Local roads share a single lane.
    if width == 8 {
        0.
    } else {
        f64::from(tiles::carriageway(i32::from(width))) / 4.
    }
}

// The direction is the arm's outward normal. Facing into the junction,
// the driver's right is (dz, -dx), since north is -Z.
fn on_arm(arm: usize, side: f64, along: f64) -> Centre {
    let [x, z] = DIRECTIONS[arm].map(f64::from);
    [x * along + z * side, z * along - x * side]
}

fn trajectory(node: Node, a: usize, b: usize) -> (VehicleManeuver, Vec<Centre>) {
    use VehicleManeuver::*;
    let (wa, wb) = (node.exits[a], node.exits[b]);
    let offset = |w| lane_offset(if w < 8 { wa.max(wb) } else { w });
    let (incoming, outgoing) = (offset(wa), offset(wb));
    let turn = match (b + 4 - a) % 4 {
        1 => Left,
        2 => Straight,
        _ => Right,
    };
    if let Some(curve) = node.curve {
        let length = curve.length();
        let radius_offset = if turn == Left { incoming } else { -incoming };
        let count = length.ceil() as i32;
        let points = (0..count)
            .map(|i| {
                let t = (f64::from(i) + 0.5) * length / f64::from(count);
                let along = if a.is_multiple_of(2) { length - t } else { t };
                curve.point(along, radius_offset).map(|p| p - HALF)
            })
            .collect();
        return (turn, points);
    }
    if node.roundabout {
        return (Roundabout, circulate(a, b, incoming, outgoing));
    }
    let p = on_arm(a, incoming, HALF);
    let q = on_arm(b, -outgoing, HALF);
    // Straight samples sit in the middle of each 2-stud tread, so ascending
    // and descending traffic follow exactly the same grade in reverse.
    let points = if turn == Straight {
        let n = CELL_STUDS / 2;
        (0..n)
            .map(|i| {
                let t = (f64::from(i) + 0.5) / f64::from(n);
                on_arm(
                    a,
                    incoming + (outgoing - incoming) * t,
                    HALF * (1. - 2. * t),
                )
            })
            .collect()
    } else if wa.max(wb) <= 16 && node.exits.iter().filter(|&&w| w > 0).count() >= 3 {
        // At a narrow junction a full quadrant cuts over the verge. Hold
        // each tangent longer so the turn stays on the crossing streets.
        let u = on_arm(a, incoming, 3.);
        let v = on_arm(b, -outgoing, 3.);
        (0..20)
            .map(|i| cubic(p, u, v, q, (f64::from(i) + 0.5) / 20.))
            .collect()
    } else {
        // Quarter ellipse between the two edge tangents. Equal lane widths
        // give a circular arc matching the painted bend exactly.
        let c = if a.is_multiple_of(2) {
            [q[0], p[1]]
        } else {
            [p[0], q[1]]
        };
        (0..20)
            .map(|i| {
                let angle = (f64::from(i) + 0.5) * std::f64::consts::FRAC_PI_2 / 20.;
                let (s, k) = angle.sin_cos();
                std::array::from_fn(|j| c[j] + (p[j] - c[j]) * k + (q[j] - c[j]) * s)
            })
            .collect()
    };
    (turn, points)
}

fn cubic(p: Centre, u: Centre, v: Centre, q: Centre, t: f64) -> Centre {
    let a = 1. - t;
    std::array::from_fn(|i| {
        a.powi(3) * p[i] + 3. * a * a * t * u[i] + 3. * a * t * t * v[i] + t.powi(3) * q[i]
    })
}

// The merge and departure curves meet the circulating lane at 45°.
// The first exit shares the same tangent. Each further exit adds 90°.
fn circulate(a: usize, b: usize, inset: f64, outset: f64) -> Vec<Centre> {
    use std::f64::consts::{FRAC_1_SQRT_2, FRAC_PI_2, FRAC_PI_4};
    const EDGE: f64 = ROUNDABOUT_STUDS as f64 / 2.;
    const CONTROL: f64 = 10.;
    const CORNER: f64 = RING_LANE_RADIUS * FRAC_1_SQRT_2;
    const OFFSET: f64 = CONTROL * FRAC_1_SQRT_2;
    const SAMPLES: i32 = 20;
    let merge = |arm, side: f64, sign: f64, i| {
        // Cubic control points lie on the incoming lane and circle tangent.
        let t = (f64::from(i) + 0.5) / f64::from(SAMPLES);
        let [x, z] = cubic(
            [side, EDGE],
            [side, EDGE - CONTROL],
            [CORNER - OFFSET, CORNER + OFFSET],
            [CORNER, CORNER],
            t,
        );
        on_arm(arm, sign * x, z)
    };
    let n = ((a + 3 - b) % 4) as i32 * SAMPLES;
    let phase = (a as f64 - 2.) * FRAC_PI_2 + FRAC_PI_4;
    (0..SAMPLES)
        .map(|i| merge(a, inset, 1., i))
        .chain((0..n).map(|i| {
            // Decreasing angles run counterclockwise in map coordinates.
            let angle = phase - (f64::from(i) + 0.5) * FRAC_PI_2 / f64::from(SAMPLES);
            [
                RING_LANE_RADIUS * angle.cos(),
                RING_LANE_RADIUS * angle.sin(),
            ]
        }))
        .chain((0..SAMPLES).rev().map(|i| merge(b, outset, -1., i)))
        .collect()
}

#[cfg(all(test, not(target_arch = "wasm32")))]
mod tests {
    use super::*;
    use frustum_content::{Pack, Registry};
    use std::{path::Path, sync::LazyLock};

    fn world() -> World {
        static DATA: LazyLock<Vec<u8>> = LazyLock::new(|| {
            let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../content");
            Registry::load(path).unwrap().compile().unwrap()
        });
        World::configured(201, Pack::from_bytes(&DATA).unwrap()).unwrap()
    }

    #[test]
    fn both_lanes_cross_districts_and_reject_cuts_and_footpaths() {
        let mut w = world();
        let a = [0, 72];
        let b = [20, 72];
        let east = w.vehicle_route(a, b).unwrap();
        let west = w.vehicle_route(b, a).unwrap();
        for (r, z) in [(east, 582.), (west, 570.)] {
            assert_eq!(r.distance_studs, 160.);
            assert_eq!(r.steps.len(), 6);
            assert!(r.waypoints.iter().all(|p| p[2] == z && p[1] == 145. / 3.));
        }
        let same = w.vehicle_route([10, 70], [12, 70]).unwrap();
        assert_eq!(same.steps.len(), 1);
        assert_eq!(same.distance_studs, 16.);
        assert!(w.vehicle_route([76, 36], b).is_err());
        assert!(w.vehicle_route([i32::MIN, i32::MAX], b).is_err());
        let cut = [4, 72];
        let deck = w.road(cut).unwrap();
        let part = &deck.parts[0];
        let id = crate::WorldBrickId::mounted(cut, deck.base, [0; 2], part);
        w.changes.removed.push(id);
        assert!(w.vehicle_route(a, b).is_err());
        w.changes.removed.clear();
        w.edit_terrain(cut, 24).unwrap();
        assert!(w.vehicle_route(a, b).is_err());
    }

    #[test]
    fn samples_follow_bridge_tunnel_and_switchback_grades() {
        let w = world();
        let bridge = w.vehicle_route([87, 58], [87, 65]).unwrap();
        assert!(bridge.steps.iter().all(|s| s.bridge));
        assert!(bridge.waypoints.iter().all(|p| p[1] == 8.));
        let tunnel = w.vehicle_route([214, 183], [229, 183]).unwrap();
        assert!(tunnel.steps.iter().all(|s| s.tunnel));
        assert!(tunnel.waypoints.iter().all(|p| p[1] == 71. / 3.));
        let pass = w.vehicle_route([36, -13], [44, -13]).unwrap();
        let turns: Vec<_> = pass
            .steps
            .iter()
            .filter(|s| s.switchback)
            .map(|s| s.maneuver)
            .collect();
        assert_eq!(turns, [VehicleManeuver::Right; 2]);
        assert!(pass.waypoints.first().unwrap()[1] < pass.waypoints.last().unwrap()[1]);
        for w in pass.waypoints.windows(2) {
            assert!((w[0][1] - w[1][1]).abs() <= 1. / 3. + 1e-10);
        }
    }

    #[test]
    fn multi_cell_bends_route_both_ways_on_the_actual_treads() {
        let w = world();
        for (corner, a, b, reach, switchback) in [
            ([82, 186], [73, 188], [84, 177], 2, false), // forest diagonal
            ([390, 138], [392, 133], [398, 140], 1, false), // glacier
            ([-170, 474], [-168, 469], [-162, 476], 1, true), // climbing hairpin
        ] {
            let curve = w.road_node(corner).curve.unwrap();
            assert_eq!(curve.reach, reach);
            for (from, to, turn, radius) in [
                (a, b, VehicleManeuver::Left, 54.),
                (b, a, VehicleManeuver::Right, 42.),
            ] {
                let route = w.vehicle_route(from, to).unwrap();
                let step = &route.steps[1];
                assert_eq!(step.cell, corner);
                assert_eq!(step.maneuver, turn);
                assert_eq!(step.switchback, switchback);
                let arc = &route.waypoints[step.first_waypoint..route.steps[2].first_waypoint];
                let length: f64 = arc
                    .windows(2)
                    .map(|w| (w[1][0] - w[0][0]).hypot(w[1][2] - w[0][2]))
                    .sum();
                let expected = radius * std::f64::consts::FRAC_PI_2
                    + f64::from(reach - 1) * 32. * std::f64::consts::SQRT_2;
                assert!((length - expected).abs() < 1.2);
                for pair in route.waypoints.windows(2) {
                    let [x, y, z] = pair[0];
                    let [u, h, v] = pair[1];
                    assert!((x - u).hypot(z - v) < 2.1);
                    assert!((y - h).abs() <= 1. / 3. + 1e-10);
                }
            }
        }
    }

    #[test]
    fn a_diagonal_accepts_endpoints_and_closes_when_cut_inside_the_turn() {
        let mut w = world();
        let inside = [80, 184];
        let a = [73, 188];
        let b = [84, 177];
        assert!(!w.road_node(inside).used());
        let half = w.vehicle_route(inside, b).unwrap();
        assert_eq!(half.steps[0].maneuver, VehicleManeuver::Left);
        assert!(half.distance_studs < w.vehicle_route(a, b).unwrap().distance_studs);
        let middle = w.vehicle_route([79, 185], [81, 183]).unwrap();
        assert_eq!(middle.steps[0].maneuver, VehicleManeuver::Straight);
        let deck = w.road(inside).unwrap();
        let id = crate::WorldBrickId::mounted(inside, deck.base, [0; 2], &deck.parts[0]);
        w.changes.removed.push(id);
        assert!(w.closed_street([82, 186]));
        assert!(w.vehicle_route(inside, b).is_err());
        if let Ok(detour) = w.vehicle_route(a, b) {
            assert!(detour.steps.iter().all(|s| s.cell != [82, 186]));
        }
        w.changes.removed.clear();
        assert!(w.vehicle_route(b, a).is_ok());
        w.edit_terrain(inside, 24).unwrap();
        assert!(w.vehicle_route([79, 185], b).is_err());
    }

    #[test]
    fn directions_exclude_turns_outside_the_trip() {
        let w = world();
        let climb = w.vehicle_route([220, -262], [231, -257]).unwrap();
        let turns = climb
            .steps
            .iter()
            .filter(|s| s.maneuver != VehicleManeuver::Straight);
        assert_eq!(
            turns.map(|s| s.maneuver).collect::<Vec<_>>(),
            [VehicleManeuver::Right; 2]
        );
        let tunnel = w.vehicle_route([212, 183], [230, 184]).unwrap();
        assert!(tunnel
            .steps
            .iter()
            .all(|s| s.maneuver == VehicleManeuver::Straight));
    }

    #[test]
    fn narrow_junctions_keep_lane_centres_on_the_street() {
        let mut node = Node::default();
        node.exits = [8; 4];
        for exit in [1, 3] {
            let (_, points) = trajectory(node, 0, exit);
            assert!(points.iter().all(|[x, z]| x.abs().min(z.abs()) < 4.));
        }
    }

    #[test]
    fn roundabout_routes_join_the_shortened_straights_counterclockwise() {
        let w = world();
        let arms = [[83, 118], [89, 123], [84, 129], [78, 124]];
        for from in arms {
            for to in arms.into_iter().filter(|&p| p != from) {
                let r = w.vehicle_route(from, to).unwrap();
                assert_eq!(r.steps.len(), 3);
                let step = &r.steps[1];
                assert_eq!(step.cell, [82, 122]);
                assert_eq!(step.maneuver, VehicleManeuver::Roundabout);
                let ring = step.first_waypoint..r.steps[2].first_waypoint;
                for (i, &[x, _, z]) in r.waypoints.iter().enumerate() {
                    let (u, v) = (x - 672., z - 992.);
                    assert_eq!(u.abs().max(v.abs()) < 32., ring.contains(&i));
                    assert!(u.hypot(v) >= RING_LANE_RADIUS - 1e-8);
                }
                for pair in r.waypoints.windows(2) {
                    let [x, y, z] = pair[0];
                    let [u, h, v] = pair[1];
                    assert!((x - 672.) * (v - 992.) < (z - 992.) * (u - 672.));
                    assert!((x - u).hypot(z - v) <= 2.);
                    assert!((y - h).abs() <= 1. / 3. + 1e-10);
                }
            }
        }
    }

    #[test]
    fn roundabout_endpoints_and_cuts_belong_to_their_actual_pavement() {
        let mut w = world();
        let centre = [82, 122];
        let inside = [81, 121]; // Previously outside the junction, off both axes.
        let approach = [79, 124];
        let route = w.vehicle_route(inside, [84, 126]).unwrap();
        assert_eq!(route.steps.len(), 1);
        assert_eq!(route.steps[0].cell, centre);
        assert_eq!(route.steps[0].maneuver, VehicleManeuver::Roundabout);
        // The second cut shares a routing cell with the approach.
        for cut in [inside, [80, 124]] {
            let deck = w.road(cut).unwrap();
            let id = crate::WorldBrickId::mounted(cut, deck.base, [0; 2], &deck.parts[0]);
            w.changes.removed.push(id);
            assert!(w.closed_street(centre));
            assert!(w.vehicle_route(inside, [84, 126]).is_err());
            assert!(w.vehicle_route(approach, [78, 124]).is_ok());
            w.changes.removed.clear();
        }
        w.edit_terrain(approach, 24).unwrap();
        assert!(w.closed_street([78, 122]));
        assert!(!w.closed_street(centre));
        assert!(w.vehicle_route(inside, [84, 126]).is_ok());
    }

    #[test]
    fn a_six_by_twelve_car_clears_the_island_and_curbs_during_every_merge() {
        use super::super::ISLAND_RADIUS;
        let c = ROUNDABOUT_STUDS / 2;
        for exits in [[32; 4], [32, 32, 32, 0], [32, 8, 32, 32]] {
            for a in 0..4 {
                for b in 0..4 {
                    if exits[a] == 0 || exits[b] == 0 {
                        continue;
                    }
                    let points = circulate(a, b, lane_offset(exits[a]), lane_offset(exits[b]));
                    for step in points.windows(2) {
                        let [x, z] = step[0];
                        let [u, v] = step[1];
                        let d = (u - x).hypot(v - z);
                        let (dx, dz) = ((u - x) / d, (v - z) / d);
                        for side in [-3., 3.] {
                            for end in -6..=6 {
                                // The straight approach repeats the edge of the mouth.
                                let stud = |v: f64| (c + v.floor() as i32).clamp(0, 2 * c - 1);
                                let i = stud(x + f64::from(end) * dx - side * dz);
                                let j = stud(z + f64::from(end) * dz + side * dx);
                                let r2 = (2 * (i - c) + 1).pow(2) + (2 * (j - c) + 1).pow(2);
                                assert!(r2 >= (2 * ISLAND_RADIUS).pow(2));
                                assert!(
                                    tiles::roundabout(exits, i, j, 1)
                                        .is_some_and(|p| p != tiles::WALK),
                                    "{exits:?} {a} to {b} at {i},{j}"
                                );
                            }
                        }
                    }
                }
            }
        }
    }
}
