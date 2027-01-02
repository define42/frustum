//! When the dry route cannot be graded, search again with a direction and
//! remaining height range at each cell. Only straight runs gain elevation.
//! A bridge or bore is a single edge with two land abutments so branches
//! and level changes cannot be introduced in the middle of a span.
use super::{
    grade, land_cost, neighbor, rim, terrain, touches_unrelated_street, Grid, Home, Node, Point,
    World, CELLS, CELL_PLOTS, CELL_STUDS, CUT_FILL, HALF_TREADS, N,
};
use crate::{roads::structures::TUNNEL_HEIGHT, RoadSettings};
use std::cmp::Reverse;
use std::collections::BinaryHeap;

#[derive(Clone, Copy, Default)]
pub(super) struct Site {
    low: i32,
    high: i32,
    wet: i32,
    bank: bool,
    road: Node,
}

fn obstruction(world: &World, homes: &[Home<'_>], p: Point) -> Option<Site> {
    let mut site = Site {
        low: i32::MAX,
        ..Site::default()
    };
    let mut cost = 0;
    let mut sum = 0;
    for z in 0..CELL_PLOTS {
        for x in 0..CELL_PLOTS {
            let at = [p[0] + x, p[1] + z];
            if homes.iter().any(|h| h.contains(at)) {
                return None;
            }
            let s = world.generated_surface(at);
            if let Some(kind) = s.water {
                if !matches!(kind, "river" | "lake") || s.lake_level.is_some() || s.needs_profile()
                {
                    return None;
                }
                site.wet += 1;
                site.bank = true;
            } else {
                if s.elevation <= 0 {
                    return None;
                }
                cost += land_cost(world, at, s)?;
                site.bank |= terrain::shoreline(world.generator, at, s, &world.pack).is_some();
            }
            site.low = site.low.min(s.elevation);
            site.high = site.high.max(s.elevation);
            sum += s.elevation;
        }
    }
    let area = CELL_PLOTS * CELL_PLOTS;
    let relief = site.high - site.low;
    // Allow a mountain road to traverse a steeper side slope. The normal
    // cut/fill and tread limits still apply along the direction of travel.
    if world.generator.scales.roads.switchbacks && !site.bank && relief <= 48 {
        site.road.cost = (4 * cost + area / 2) / area + relief;
        site.road.natural = (sum + area / 2) / area;
    }
    Some(site)
}

pub(super) fn survey(
    world: &World,
    origin: Point,
    homes: &[Home<'_>],
    nodes: &[Node],
) -> Vec<Option<Site>> {
    nodes
        .iter()
        .enumerate()
        .map(|(i, &road)| {
            if road.cost > 0 {
                return Some(Site {
                    low: road.natural,
                    high: road.natural,
                    road,
                    ..Site::default()
                });
            }
            if rim(i) {
                return None;
            }
            let p = [
                origin[0] + CELL_PLOTS * (i % N) as i32,
                origin[1] + CELL_PLOTS * (i / N) as i32,
            ];
            obstruction(world, homes, p)
        })
        .collect()
}

#[derive(Clone, Copy)]
struct Span {
    bridge: bool,
    level: i32,
}

#[derive(Clone, Copy)]
struct Visit {
    at: usize,
    direction: usize,
    // Range of grades reachable on entering this cell.
    low: i32,
    high: i32,
    previous: Option<usize>,
    span: Option<Span>,
}

fn connect(
    nodes: &mut Grid,
    sites: &[Option<Site>],
    visits: &[Visit],
    mut end: Visit,
    settings: RoadSettings,
) -> bool {
    let mut trial = nodes.clone();
    let mut turns = Vec::new();
    let mut span = false;
    while let Some(prev) = end.previous {
        let start = visits[prev];
        let d = end.direction;
        let mut i = start.at;
        if trial[i].used() && start.previous.is_some() {
            return false; // The proposed route crosses its own span.
        }
        if trial[i].cost == 0 {
            trial[i] = sites[i].unwrap().road;
        }
        if start.previous.is_some() && start.direction != d {
            turns.push((i, start.direction, d));
        }
        while i != end.at {
            let j = neighbor(i, d).unwrap();
            if j != end.at && trial[j].used() {
                return false;
            }
            trial[i].exits[d] = CELL_STUDS as u8;
            trial[j].exits[(d + 2) % 4] = CELL_STUDS as u8;
            if j != end.at {
                let crossing = end.span.unwrap();
                trial[j].cost = 0;
                trial[j].bridge = crossing.bridge;
                trial[j].tunnel = !crossing.bridge;
                trial[j].natural = crossing.level;
                span = true;
            }
            i = j;
        }
        end = start;
    }
    if (!span && !settings.switchbacks)
        || touches_unrelated_street(&trial)
        || !grade(&mut trial, i32::from(settings.max_step_height))
    {
        return false;
    }
    // A hairpin comprises two same-handed bends and a climbing traverse.
    // Avoid marking a flat detour or an ordinary S bend as a switchback.
    if settings.switchbacks {
        for &[(a, _, out), (b, enter, _)] in turns.array_windows() {
            if out == (enter + 2) % 4 && trial[a].level.abs_diff(trial[b].level) >= 5 {
                trial[a].switchback = true;
                trial[b].switchback = true;
            }
        }
    }
    *nodes = trial;
    true
}

struct Link {
    at: usize,
    direction: usize,
    cost: i32,
    span: Option<Span>,
}

// Only dry ground can be a destination. Scan past the near bank or the
// shoulder of a ridge, stopping at an obstacle or after 160 studs.
fn links(
    nodes: &[Node],
    sites: &[Option<Site>],
    targets: &[bool; CELLS],
    settings: RoadSettings,
    i: usize,
) -> Vec<Link> {
    let mut links = Vec::new();
    let here = sites[i].unwrap().road.natural;
    for d in 0..4 {
        let mut j = i;
        let mut wet = 0;
        let mut bank = false;
        let mut floor = i32::MAX;
        let mut peak = 0;
        for len in 0..=5 {
            let Some(next) = neighbor(j, d) else { break };
            j = next;
            let Some(site) = sites[j] else { break };
            if (rim(j) && (!targets[j] || rim(i)))
                || nodes[j].door.is_some()
                || nodes[j].bridge
                || nodes[j].tunnel
            {
                break;
            }
            let dest = site.road;
            if dest.cost > 0 {
                let level = (here + dest.natural + 1) / 2;
                let span = if len == 0 {
                    None
                } else if settings.bridges && wet >= CELL_PLOTS {
                    // Sea-level channel, with room for a swimmer under the deck.
                    Some(Span {
                        bridge: true,
                        level: level.max(18),
                    })
                } else if settings.tunnels
                    && !bank
                    && peak >= level + TUNNEL_HEIGHT
                    && floor >= level - 8
                {
                    Some(Span {
                        bridge: false,
                        level,
                    })
                } else {
                    break;
                };
                let cost = dest.cost + (dest.natural - here).abs() * 3;
                let construction = if len == 0 { 0 } else { 80 + 36 * len };
                links.push(Link {
                    at: j,
                    direction: d,
                    cost: cost + construction,
                    span,
                });
            }
            // Do not mix a ridge and a river in the same span.
            if nodes[j].used() || rim(j) || (len > 0 && site.bank != bank) {
                break;
            }
            wet += site.wet;
            bank |= site.bank;
            floor = floor.min(site.low);
            peak = peak.max(site.high);
            if (bank && !settings.bridges)
                || (!bank && (!settings.tunnels || site.high < here + 10))
            {
                break;
            }
        }
    }
    links
}

impl Visit {
    fn extend(&self, id: usize, link: &Link, sites: &[Option<Site>], step: i32) -> Option<Self> {
        // A straight can gain height on both sides of its centre. Turns
        // have to be level. In either case respect the same cut/fill
        // limits used for the final simultaneous grading of the graph.
        let y = sites[self.at]?.road.natural;
        let ramp = if link.direction == self.direction {
            (HALF_TREADS - 1) * step
        } else {
            0
        };
        let lo = (self.low - ramp).max(y - CUT_FILL).max(1);
        let hi = (self.high + ramp).min(y + CUT_FILL);
        if lo > hi {
            return None;
        }
        let (mut low, mut high) = (lo - ramp - step, hi + ramp + step);
        if let Some(span) = link.span {
            if !(low..=high).contains(&span.level) {
                return None;
            }
            (low, high) = (span.level - step, span.level + step);
        }
        let dest = sites[link.at]?.road.natural;
        let slack = CUT_FILL + step * (HALF_TREADS - 1);
        (low <= dest + slack && high >= dest - slack).then_some(Self {
            at: link.at,
            direction: link.direction,
            low,
            high,
            previous: Some(id),
            span: link.span,
        })
    }

    fn revisits(&self, visits: &[Self], j: usize) -> bool {
        let mut prev = self.previous;
        while let Some(k) = prev {
            if visits[k].at == j {
                return true;
            }
            prev = visits[k].previous;
        }
        false
    }
}

pub(super) fn attach(
    nodes: &mut Grid,
    sites: &[Option<Site>],
    start: usize,
    targets: &[bool; CELLS],
    settings: RoadSettings,
) {
    let step = i32::from(settings.max_step_height);
    let mut queue = BinaryHeap::from([Reverse((0, 0usize))]);
    let mut visits = vec![Visit {
        at: start,
        direction: 4,
        low: nodes[start].natural,
        high: nodes[start].natural,
        previous: None,
        span: None,
    }];
    let mut seen = vec![Vec::new(); CELLS * 4];
    let mut edges: Vec<_> = (0..CELLS).map(|_| None).collect();
    while let Some(Reverse((cost, id))) = queue.pop() {
        let v = visits[id];
        let i = v.at;
        // A longer way round is worthwhile when it reaches the same
        // approach with more height available for the remaining climb.
        if v.previous.is_some() {
            let ranges = &mut seen[i * 4 + v.direction];
            if ranges.iter().any(|&(lo, hi)| lo <= v.low && hi >= v.high) {
                continue;
            }
            ranges.push((v.low, v.high));
        }
        if targets[i] {
            if connect(nodes, sites, &visits, v, settings) {
                return;
            }
            continue;
        }
        let candidates = edges[i].get_or_insert_with(|| links(nodes, sites, targets, settings, i));
        for link in candidates {
            if v.previous.is_some()
                && (link.direction == (v.direction + 2) % 4 || v.revisits(&visits, link.at))
            {
                continue;
            }
            if let Some(next) = v.extend(id, link, sites, step) {
                let turn = v.previous.is_some() && v.direction != link.direction;
                queue.push(Reverse((
                    cost + link.cost + 12 * i32::from(turn),
                    visits.len(),
                )));
                visits.push(next);
            }
        }
    }
}
