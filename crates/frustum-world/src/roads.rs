//! A district owns 12×12 routing cells. Neighbours independently survey the same pair
//! of cells at each boundary, including the shared road width and elevation.
//! Only the plan is cached. Edits can cut a route without moving its neighbours.
mod curve;
use curve::Curve;
mod navigation;
pub use navigation::*;
mod route;
mod structures;
use structures::Structure;
mod tiles;

use crate::{homestead::Home, terrain, RoadSettings, Shore, World};
use frustum_content::{Feature, Placement, RoadStyle, TerrainSmoothing};
use std::collections::BTreeMap;
use std::sync::{Arc, Mutex, OnceLock};

type Point = [i32; 2];
// The routing grid stays 32 studs wide even when a junction spans several cells.
const CELL_PLOTS: i32 = 4;
const CELL_STUDS: i32 = CELL_PLOTS * crate::PLOT_STUDS;
const ROUNDABOUT_STUDS: i32 = 2 * CELL_STUDS;
const ROUNDABOUT_PLOTS: i32 = ROUNDABOUT_STUDS / crate::PLOT_STUDS;
const RING_MARGIN: i32 = (ROUNDABOUT_PLOTS - CELL_PLOTS) / 2;
const ISLAND_RADIUS: i32 = 8;
const RING_LANE_RADIUS: f64 = 17.;
const SIDE: i32 = 12;
const PLOTS: i32 = SIDE * CELL_PLOTS;
const DIRECTIONS: [Point; 4] = [[0, -1], [1, 0], [0, 1], [-1, 0]];

#[derive(Debug)]
pub(super) struct Deck {
    structure: Structure,
    pub base: i32,
    pub heights: [i32; 16],
    pub color: u32,
    pub id: &'static str,
    parts: Box<[Placement]>,
}

impl Deck {
    pub fn feature(&self) -> Feature<'_> {
        Feature {
            id: self.id,
            parts: &self.parts,
            offset: [0, 0],
        }
    }

    pub fn shore(&self, ground: u64, settings: RoadSettings) -> Option<Shore> {
        (self.heights != [self.base; 16]).then_some(Shore {
            kind: "terrain",
            heights: self.heights,
            water: 0,
            smoothing: Some(TerrainSmoothing {
                enabled: true,
                max_step_height: settings.max_step_height,
                min_plate_size: 2,
                merge_flat_plates: settings.merge_flat_tiles,
            }),
            finish: Some(ground),
        })
    }
}

type District = BTreeMap<Point, Arc<Deck>>;

// A border may need to know whether the opposite side found a viable
// continuation. Resolve connectivity first, and only then rasterize tiles.
// Requests for another district's graph never wait on its geometry.
#[derive(Debug, Default)]
struct Entry {
    graph: OnceLock<Graph>,
    decks: OnceLock<District>,
}
#[derive(Debug)]
struct Graph {
    nodes: Vec<route::Node>,
    doors: Vec<Entrance>,
}

impl Entry {
    fn graph(&self, world: &World, origin: Point) -> &Graph {
        self.graph.get_or_init(|| {
            // A crossing checks two cells beyond the border. Include another
            // cell for offset door landings in the far approach.
            let margin = 3 * CELL_PLOTS;
            let homes = world.road_sites(
                origin.map(|n| n.saturating_sub(margin)),
                origin.map(|n| n.saturating_add(PLOTS + margin - 1)),
            );
            let doors: Vec<_> = homes
                .iter()
                .filter_map(|&h| entrance(world, h, &homes))
                .collect();
            let nodes = route::network(world, origin, &homes, &doors);
            Graph { nodes, doors }
        })
    }
}

#[derive(Debug, Default)]
pub(super) struct Cache(Mutex<BTreeMap<Point, Arc<Entry>>>);

// Centre routing cells on multiples of four plots. The usual building
// sites then occupy one cell instead of obstructing four adjacent cells.
// Take the remainder before shifting to stay inside the signed plot range.
fn offset(coord: i32, span: i32) -> i32 {
    (coord.rem_euclid(span) - CELL_PLOTS / 2).rem_euclid(span)
}

// Do not survey a partial district at the signed plot limits. Both sides
// of a crossing use this check before reserving any road surface.
fn district(plot: Point) -> Option<Point> {
    let start = |v: i32| {
        let n = v.checked_sub(offset(v, PLOTS))?;
        n.checked_add(PLOTS - 1)?;
        Some(n)
    };
    Some([start(plot[0])?, start(plot[1])?])
}
fn index([x, z]: Point) -> usize {
    ((offset(z, PLOTS) / CELL_PLOTS) * SIDE + offset(x, PLOTS) / CELL_PLOTS) as usize
}

impl World {
    /// Street or path occupying this plot, including explicit paving edits.
    pub fn paving_at(&self, plot: Point) -> Option<crate::Paving> {
        if let Some(edit) = self.edit(plot) {
            return edit.paving;
        }
        self.road(plot).map(|deck| {
            if deck.id == "paving.path" {
                crate::Paving::Path
            } else {
                crate::Paving::Road
            }
        })
    }

    fn road_entry(&self, key: Point) -> Arc<Entry> {
        let mut plans = self.roads.0.lock().unwrap();
        if plans.len() >= 64 && !plans.contains_key(&key) {
            let far = *plans
                .keys()
                .max_by_key(|p| p[0].abs_diff(key[0]).max(p[1].abs_diff(key[1])))
                .unwrap();
            plans.remove(&far);
        }
        plans.entry(key).or_default().clone()
    }

    fn road_node(&self, p: Point) -> route::Node {
        let origin = district(p).expect("surveyed road cell");
        self.road_entry(origin).graph(self, origin).nodes[index(p)]
    }

    // Smoothing and route surveys must see the same unedited grade after a
    // terrain override and when streaming only part of an edited region.
    pub(super) fn generated_road(&self, plot: Point) -> Option<Arc<Deck>> {
        if !self.generator.scales.roads.enabled {
            return None;
        }
        let origin = district(plot)?;
        let entry = self.road_entry(origin);
        entry
            .decks
            .get_or_init(|| plan(self, origin, entry.graph(self, origin)))
            .get(&plot)
            .cloned()
    }
    pub(super) fn road(&self, plot: Point) -> Option<Arc<Deck>> {
        if !self.generator.scales.roads.enabled
            || self.edit(plot).is_some()
            || self.lots.contains_key(&plot)
            || self.placed.contains_key(&plot)
        {
            return None;
        }
        self.generated_road(plot)
    }
}

// Rasterize the junction one normal 8×8 terrain plot at a time.
struct Spec {
    curve: Option<Curve>,
    alternate_side: bool,
    roundabout: bool,
    bridge: bool,
    tunnel: bool,
    switchback: bool,
    origin: Point,
    exits: [u8; 4],
    verges: [bool; 4],
    hub: u8,
    approach: Option<(Point, u8)>,
    heights: [i32; 16],
    style: RoadStyle,
    transition: Option<(RoadStyle, u8)>,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
struct Entrance {
    // Northwest plot of the routing cell and stud position on its near edge.
    cell: Point,
    point: Point,
    outward: u8,
    height: i32,
    // Zero to three plots between the door and the first unobstructed cell.
    extra: i32,
}

fn entrance(world: &World, home: Home<'_>, homes: &[Home<'_>]) -> Option<Entrance> {
    let rules = world
        .pack
        .biome(world.generated_surface(home.plot).biome)?
        .roads?;
    if !rules.connect_buildings {
        return None;
    }
    // Building rotations count clockwise from +Z. Road indices start at -Z.
    let outward = (home.plan().direction + 2) % 4;
    let [dx, dz] = DIRECTIONS[outward as usize];
    let along = usize::from(dz != 0);
    let across = 1 - along;
    let forward = dx + dz > 0;
    let mut at = home.plot;
    at[along] = if forward {
        at[along].checked_add(home.size()[along])?
    } else {
        at[along].checked_sub(1)?
    };
    if !(1..crate::grid::COMPACT_ELEVATION - 2).contains(&home.elevation) {
        return None;
    }
    let width = home.size()[across] * 8;
    let center = home.door()[across].clamp(0, width - 1);
    at[across] += center / 8;
    let n = offset(at[along], CELL_PLOTS);
    let extra = if forward { -n } else { n + 1 }.rem_euclid(CELL_PLOTS);
    at[along] = at[along].checked_add(extra * (dx + dz))?;
    district(at)?;
    let cell = at.map(|n| n - offset(n, CELL_PLOTS));
    let half = i32::from(world.generator.scales.roads.path_width / 2);
    let mut point = [0; 2];
    point[along] = if forward { 0 } else { CELL_STUDS };
    point[across] = ((at[across] - cell[across]) * 8 + center % 8).clamp(half, CELL_STUDS - half);
    let door = Entrance {
        cell,
        point,
        outward,
        extra,
        // One Quad of tile sits on this grade, just below the Full foundation.
        height: home.elevation + 2,
    };
    if door.landings(half).any(|(plot, _, _)| {
        district(plot).is_none()
            || homes.iter().any(|h| h.contains(plot))
            || !route::passable(world, plot)
    }) {
        return None;
    }
    Some(door)
}

impl Entrance {
    fn across(self) -> usize {
        usize::from(DIRECTIONS[self.outward as usize][0] != 0)
    }

    // Use exactly the same footprint to check obstructions and place paving.
    fn landings(self, half: i32) -> impl Iterator<Item = (Point, i32, i32)> {
        let axis = self.across();
        let forward = DIRECTIONS[self.outward as usize][1 - axis] > 0;
        (1..=self.extra).flat_map(move |distance| {
            (0..CELL_PLOTS).filter_map(move |side| {
                let start = self.point[axis] - side * 8;
                let (lo, hi) = ((start - half).max(0), (start + half).min(8));
                if lo >= hi {
                    return None;
                }
                let mut p = self.cell;
                p[axis] += side;
                let shift = if forward {
                    -distance
                } else {
                    CELL_PLOTS - 1 + distance
                };
                p[1 - axis] = p[1 - axis].checked_add(shift)?;
                Some((p, lo, hi))
            })
        })
    }
}

fn grade_landing(out: &mut District, door: Entrance, origin: Point, world: &World) {
    let settings = world.generator.scales.roads;
    let half = i32::from(settings.path_width / 2);
    for (p, lo, hi) in door.landings(half) {
        if !inside(origin, p) {
            continue;
        }
        let node = world.road_node(door.cell);
        if node.door != Some(door) || !node.used() {
            continue;
        }
        let parts = tiles::landing(door.across(), lo, hi, settings);
        out.insert(
            p,
            Arc::new(Deck {
                structure: Structure::Ground,
                base: door.height,
                heights: [door.height; 16],
                color: tiles::PATH,
                id: "paving.path",
                parts: parts.into_boxed_slice(),
            }),
        );
    }
}

fn inside(origin: Point, p: Point) -> bool {
    (0..2).all(|a| p[a] >= origin[a] && p[a].abs_diff(origin[a]) < PLOTS as u32)
}

// A roundabout extends half a cell past each edge of its logical junction.
fn in_roundabout(corner: Point, plot: Point) -> bool {
    (0..2).all(|a| {
        (-RING_MARGIN..CELL_PLOTS + RING_MARGIN).contains(&plot[a].saturating_sub(corner[a]))
    })
}

fn plan(world: &World, origin: Point, graph: &Graph) -> District {
    let settings = world.generator.scales.roads;
    let mut out = District::new();
    let nodes = &graph.nodes;
    for (i, node) in nodes.iter().enumerate() {
        let hub = if node.curve.is_some() {
            CELL_STUDS as u8
        } else {
            *node.exits.iter().max().unwrap()
        };
        if hub == 0 {
            continue;
        }
        let corner = [
            origin[0] + CELL_PLOTS * (i as i32 % SIDE),
            origin[1] + CELL_PLOTS * (i as i32 / SIDE),
        ];
        // An isolated pair of border caps is not a street. A street
        // reaching the water or an impassable hill may still end here.
        if let Some([dx, dz]) = node.cap_direction() {
            let other = world.road_node([corner[0] + CELL_PLOTS * dx, corner[1] + CELL_PLOTS * dz]);
            if other.cap_direction().is_some() {
                continue;
            }
        }
        let verges = node.verges(nodes, i, settings.path_width);
        // A checkerboard of absolute routing cells alternates lamps along
        // either axis, including across district boundaries and world zero.
        let [cx, cz] = corner.map(|v| v.div_euclid(CELL_PLOTS));
        let alternate_side = (cx ^ cz) & 1 != 0;
        let margin = if node.roundabout { RING_MARGIN } else { 0 };
        let extent = -margin..CELL_PLOTS + margin;
        for dz in extent.clone() {
            for dx in extent.clone() {
                let p = [corner[0] + dx, corner[1] + dz];
                let local = [dx, dz].map(|v| (v + margin) * crate::PLOT_STUDS);
                // Only the junction owns the inner half of each approach.
                // The four corners of its bounding square stay natural.
                if node.roundabout {
                    if !tiles::roundabout_plot(local) {
                        continue;
                    }
                } else if node.ring.is_some_and(|c| in_roundabout(c, p)) {
                    continue;
                }
                let surface = world.generated_surface(p);
                let (style, transition) = if node.bridge || node.tunnel {
                    // A span has a single finish even across water biomes
                    // that do not permit roads on the underlying terrain.
                    (RoadStyle::Asphalt, None)
                } else {
                    let style = world
                        .pack
                        .biome(surface.biome)
                        .unwrap()
                        .roads
                        .unwrap()
                        .style;
                    let transition =
                        terrain::transition(world.generator, p, &world.pack, surface.biome)
                            .and_then(|(id, w)| Some((world.pack.biome(id)?.roads?.style, w)));
                    (style, transition)
                };
                let heights = if node.roundabout {
                    [node.level; 16]
                } else {
                    std::array::from_fn(|j| {
                        node.height(nodes, i, dx * 4 + j as i32 % 4, dz * 4 + j as i32 / 4)
                    })
                };
                let base = *heights.iter().min().unwrap();
                let spec = Spec {
                    curve: node.curve,
                    alternate_side,
                    roundabout: node.roundabout,
                    bridge: node.bridge,
                    tunnel: node.tunnel,
                    switchback: node.curve.map_or(node.switchback, |c| c.switchback),
                    origin: local,
                    exits: node.exits,
                    verges,
                    hub,
                    approach: node.door.map(|e| (e.point, e.outward)),
                    heights: heights.map(|h| h - base),
                    style,
                    transition,
                };
                let mut fixtures = Vec::new();
                let (structure, id) = if node.bridge || node.tunnel {
                    let bed = surface.water.map_or(0, |kind| {
                        -terrain::water_profile(world.generator, p, kind).depth - base
                    });
                    structures::build(&spec, &mut fixtures, bed, settings.streetlights);
                    if node.bridge {
                        (Structure::Bridge, "paving.bridge")
                    } else {
                        (Structure::Tunnel, "paving.tunnel")
                    }
                } else {
                    // Yield signs and lamps on the new rim replace any
                    // straight-road lamp at the same seam.
                    if node.ring.is_none() || node.roundabout {
                        tiles::furnish(&spec, settings, &mut fixtures);
                    }
                    let id = if node.roundabout {
                        "paving.roundabout"
                    } else if spec.switchback {
                        "paving.switchback"
                    } else if hub < 8 {
                        "paving.path"
                    } else {
                        "paving.road"
                    };
                    (Structure::Ground, id)
                };
                let mut parts = tiles::pave(&spec, settings, &fixtures);
                if parts.is_empty() {
                    continue;
                }
                parts.extend(fixtures);
                out.insert(
                    p,
                    Arc::new(Deck {
                        structure,
                        base,
                        heights,
                        color: tiles::surface(&spec),
                        id,
                        parts: parts.into_boxed_slice(),
                    }),
                );
            }
        }
    }
    for &door in graph.doors.iter().filter(|d| d.extra > 0) {
        grade_landing(&mut out, door, origin, world);
    }
    out
}
