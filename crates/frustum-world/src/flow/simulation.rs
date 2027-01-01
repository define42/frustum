//! A work item is one 2×2 stud column in an aligned four-Quad course.
//! The four separate levels keep plates, low ceilings and thin channels
//! intact. Each event depends only on the course above and its four sides.
use super::{plot, Plot, Point, Volume};
use crate::{physics::Query, MiningSection, World, WorldBrickId, SEA_LEVEL, SKY_LIMIT};
use frustum_brick::{architecture::Piece, id::BrickId};
use std::collections::{HashMap, HashSet, VecDeque};

const SOURCE: u8 = 8; // Seven lateral steps, two studs per step.
const CACHE_SIZE: usize = 256;
// A new plot can require procedural generation and a shore layout. Limit
// those misses separately from cheap lookups in an active waterfall.
const SAMPLE_BUDGET: usize = 16;

#[derive(Clone, Copy, Debug, Eq, PartialEq, Hash)]
struct Cell {
    p: Point,
    y: u16,
}

impl Cell {
    fn sides(self) -> [Cell; 4] {
        let [x, z] = self.p;
        [[x - 2, z], [x + 2, z], [x, z - 2], [x, z + 2]].map(|p| Self { p, ..self })
    }

    fn above(self) -> Option<Cell> {
        self.y.checked_add(4).map(|y| Self { y, ..self })
    }

    fn below(self) -> Option<Cell> {
        self.y.checked_sub(4).map(|y| Self { y, ..self })
    }
}

#[derive(Default, Debug, Eq, PartialEq, Clone, Copy)]
struct Water {
    // Includes falling water, which may only travel down.
    wet: u8,
    // Remaining head at each supported layer. Decreases strictly along
    // horizontal paths, so stale circuits drain after losing their feed.
    side: [u8; 4],
}

#[derive(Default, Debug, Clone, Copy)]
struct Geometry {
    // Bits 0 and 5 are the immediately adjacent layers below and above.
    solid: u8,
    source: u8,
}

// Store the actual collision spans, including packed shore pieces and
// bricks overhanging a plot edge. A solid touching any part of a 2×2 cell
// blocks that layer. Never treat transient colliders as permanent sources.
type Obstacles = [Vec<(u16, u16, bool)>; 16];

fn sample(world: &World, [px, pz]: Plot) -> Obstacles {
    let [x, z] = [px, pz].map(|n| f64::from(n) * 8.);
    let mut result = Obstacles::default();
    let boundary = |v: f64| ((v * 3.).round() + f64::from(SEA_LEVEL)) as u16;
    world.contacts([x, z], [x + 8., z + 8.], Query::Sources, &mut |c, _| {
        let (lo, hi) = (boundary(c.min[1]), boundary(c.max[1]));
        if hi <= lo {
            return;
        }
        let cells = |axis: usize, base: f64| {
            let from = ((c.min[axis] - base) * 0.5).floor().clamp(0., 4.) as usize;
            let to = ((c.max[axis] - base) * 0.5).ceil().clamp(0., 4.) as usize;
            from..to
        };
        for j in cells(2, z) {
            for i in cells(0, x) {
                result[j * 4 + i].push((lo, hi, c.water));
            }
        }
    });
    result
}

/// Derived water is reconstructed from durable cuts. One server owns the
/// queue. Once the active front settles, idle ticks do no terrain work.
#[derive(Debug, Default)]
pub struct WaterSimulation {
    sections: VecDeque<MiningSection>,
    removed: VecDeque<WorldBrickId>,
    queue: VecDeque<Cell>,
    queued: HashSet<Cell>,
    water: HashMap<Cell, Water>,
    geometry: HashMap<Plot, Obstacles>,
    sampled: usize,
}

impl WaterSimulation {
    /// Keep old cuts compressed until the simulation has time to visit them.
    /// An entire mined section could otherwise enqueue 24,576 cells at once.
    pub fn new(world: &World) -> Self {
        Self {
            sections: world.changes().mined.iter().cloned().collect(),
            removed: world.changes().removed.iter().copied().collect(),
            ..Self::default()
        }
    }

    pub fn is_idle(&self) -> bool {
        self.queue.is_empty() && self.sections.is_empty() && self.removed.is_empty()
    }

    fn recover(&mut self, world: &World, budget: usize) {
        // Leave room for live edits. Recovery only expands a bounded number
        // of entries, even if several old cuts touch the same water cell.
        for _ in 0..SAMPLE_BUDGET {
            if self.queue.len() >= budget {
                break;
            }
            if let Some(section) = self.sections.front_mut() {
                if let Some((x, y, z)) = section.take_excavation(world) {
                    self.excavate(world, x, y, z, None);
                } else {
                    self.sections.pop_front();
                }
            } else if let Some(id) = self.removed.pop_front() {
                self.excavate(world, id.x, id.y, id.z, Some(id));
            } else {
                break;
            }
        }
    }

    fn enqueue(&mut self, cell: Cell) {
        if self.queued.insert(cell) {
            self.queue.push_back(cell);
        }
    }

    /// Called only after committing an excavation. A failed edit must not
    /// start water in neighbouring air. Coordinates match the mining API.
    pub fn excavate(&mut self, world: &World, x: i64, y: u32, z: i64, brick: Option<WorldBrickId>) {
        if y >= u32::from(SKY_LIMIT) || plot([x, z]).is_none() {
            return;
        }
        let mut wake = true;
        let (x, z, w, h, d) = if let Some(id) = brick {
            let Some(b) = BrickId::try_from(id.brick_id)
                .ok()
                .and_then(|b| b.brick().ok())
            else {
                return;
            };
            let [w, d] = Piece::new([0; 3], b).footprint().map(i64::from);
            let h = b.height_layers() as u32;
            if b.shape == frustum_brick::Shape::Door {
                // Both possible swings extend beyond the mounted footprint.
                // Always discard the cached obstruction, even for dry doors.
                wake = world.is_removed(id)
                    || (-4..=4).any(|i| {
                        (-4..=4).any(|j| {
                            let p = [x.div_euclid(2) * 2 + i * 2, z.div_euclid(2) * 2 + j * 2];
                            (y.saturating_sub(4) / 4 * 4..(y + h + 4).min(u32::from(SKY_LIMIT)))
                                .step_by(4)
                                .any(|k| self.water.contains_key(&Cell { p, y: k as u16 }))
                        })
                    });
                (x - 5, z - 5, w + 10, h, d + 10)
            } else {
                (x, z, w, h, d)
            }
        } else {
            (x.div_euclid(8) * 8, z.div_euclid(8) * 8, 8, 1, 8)
        };
        for u in (x.div_euclid(2) * 2..x + w).step_by(2) {
            for v in (z.div_euclid(2) * 2..z + d).step_by(2) {
                let p = [u, v];
                let Some(key) = plot(p) else { continue };
                self.geometry.remove(&key);
                if !wake {
                    continue;
                }
                for bottom in (y / 4 * 4..(y + h).min(u32::from(SKY_LIMIT))).step_by(4) {
                    let cell = Cell {
                        p,
                        y: bottom as u16,
                    };
                    self.enqueue(cell);
                    if let Some(a) = cell.above().filter(|a| self.water.contains_key(a)) {
                        self.enqueue(a);
                    }
                }
            }
        }
    }

    fn geometry(&mut self, world: &World, cell: Cell) -> Geometry {
        let Some(key) = plot(cell.p) else {
            return Geometry {
                solid: 63,
                source: 0,
            };
        };
        if self.geometry.len() >= CACHE_SIZE && !self.geometry.contains_key(&key) {
            self.geometry.clear();
        }
        let columns = self.geometry.entry(key).or_insert_with(|| {
            self.sampled += 1;
            sample(world, key)
        });
        let [u, v] = cell.p.map(|a| a.rem_euclid(8) as usize / 2);
        let y = i32::from(cell.y);
        let mut g = Geometry::default();
        for &(lo, hi, water) in &columns[v * 4 + u] {
            let a = (i32::from(lo) - y + 1).clamp(0, 6);
            let b = (i32::from(hi) - y + 1).clamp(0, 6);
            let mask = (1u8 << b) - (1u8 << a);
            if water {
                g.source |= mask;
            } else {
                g.solid |= mask;
            }
        }
        if cell.y == 0 {
            g.solid |= 1;
        }
        if cell.y == SKY_LIMIT - 3 {
            g.solid |= 0b110000;
        }
        g.source &= !g.solid;
        g
    }

    fn resolve(&mut self, world: &World, cell: Cell) -> Water {
        let g = self.geometry(world, cell);
        let filled = g.solid | g.source;
        if filled & 30 == 30 {
            return Water::default();
        }
        let mut head = [0; 4];
        for other in cell.sides() {
            let source = self.geometry(world, other).source;
            let side = self.water.get(&other).copied().unwrap_or_default().side;
            for i in 0..4 {
                let incoming = if source & (2 << i) != 0 {
                    SOURCE
                } else {
                    side[i]
                };
                head[i] = head[i].max(incoming.saturating_sub(1));
            }
        }

        // Fill down before spilling sideways. A fall into the next course
        // renews lateral reach, but cannot push water back up a shaft.
        let mut down = if cell
            .above()
            .and_then(|a| self.water.get(&a))
            .is_some_and(|s| s.wet & 1 != 0)
        {
            SOURCE
        } else {
            0
        };
        let mut water = Water::default();
        for i in (0..4).rev() {
            if filled & (2 << i) != 0 {
                down = 0;
                continue;
            }
            if g.source & (4 << i) != 0 {
                down = SOURCE;
            }
            down = down.max(head[i]);
            if down != 0 {
                water.wet |= 1 << i;
                water.side[i] = down;
            }
        }
        let mut supported = filled & 1 != 0;
        for i in 0..4 {
            if filled & (2 << i) != 0 {
                supported = true;
            } else {
                supported &= water.wet & (1 << i) != 0;
                if !supported {
                    water.side[i] = 0;
                }
            }
        }
        water
    }

    /// Advance at most one frontier, even with a large budget. Return true
    /// only for visible changes, never for a change in remaining reach.
    pub fn step(&mut self, world: &mut World, budget: usize) -> bool {
        // Evaluate against one snapshot. Otherwise a west-facing stream
        // could move four cells during the same tick as an east-facing
        // stream moves just one, depending on excavation order.
        self.recover(world, budget);
        self.sampled = 0;
        let mut updates = Vec::new();
        for _ in 0..budget.min(self.queue.len()) {
            if self.sampled >= SAMPLE_BUDGET {
                break;
            }
            let cell = self.queue.pop_front().unwrap();
            self.queued.remove(&cell);
            let old = self.water.get(&cell).copied().unwrap_or_default();
            let next = self.resolve(world, cell);
            if next != old {
                updates.push((cell, old, next));
            }
        }
        let mut changed = false;
        for (cell, old, next) in updates {
            if next.wet == 0 {
                self.water.remove(&cell);
            } else {
                self.water.insert(cell, next);
            }
            if old.wet != next.wet {
                update(world, cell, next.wet);
                changed = true;
            }
            if (old.wet ^ next.wet) & 1 != 0 {
                if let Some(below) = cell.below() {
                    self.enqueue(below);
                }
            }
            if old.side != next.side {
                for side in cell.sides() {
                    self.enqueue(side);
                }
            }
        }
        changed
    }
}

// Replace only the four levels of one cell. Adjacent runs coalesce, so a
// long waterfall costs a single interval in snapshots and collision.
fn update(world: &mut World, Cell { p: [x, z], y }: Cell, wet: u8) {
    let key = plot([x, z]).unwrap();
    let rows = world.flow.entry(key).or_default();
    let top = y.saturating_add(4);
    let mut lo = y;
    let mut hi = top;
    rows.retain(|&(u, a, v, b)| {
        if (u, v) != (x, z) || b < y || a > top {
            return true;
        }
        lo = lo.min(a);
        hi = hi.max(b);
        false
    });
    let mut insert = |a, b| {
        if a < b {
            rows.push((x, a, z, b));
        }
    };
    let mut start = lo;
    for i in 0..top - y {
        if wet & (1 << i) == 0 {
            insert(start, y + i);
            start = y + i + 1;
        }
    }
    insert(start, hi);
    if rows.is_empty() {
        world.flow.remove(&key);
    } else {
        rows.sort_unstable_by_key(|&(x, y, z, _): &Volume| (x, z, y));
    }
}
