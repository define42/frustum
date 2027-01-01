//! At most one natural house per chunk. Only door changes, removals and
//! player-built structures need storage in a save or a streamed region.
use crate::building_parts::{partition, BuildingPlot};
use crate::{chunk_of, door::StreetDoor, origin, terrain, Structure, World};
use frustum_architecture::{generate, Palette, Plan};
use frustum_brick::DOOR_DESIGNS;
use frustum_content::HouseStyle;
use std::sync::{Mutex, OnceLock};

const PALETTES: [Palette; 3] = [Palette::Classic, Palette::Coastal, Palette::Orchard];
const OUTWARD: [[i32; 2]; 4] = [[0, 1], [-1, 0], [0, -1], [1, 0]];
pub(super) const NATURAL: &str = "building.";

pub(super) fn home_id([cx, cz]: [i32; 2]) -> String {
    format!("home-{cx}x{cz}")
}

// Physics can visit the same site many times per tick. Cache only the
// seed/pack result, including unsuitable sites. Check edits on every lookup
// so game transactions can safely share this bounded cache.
#[derive(Debug, Default)]
pub(super) struct Sites([Mutex<Option<Candidate>>; 32]);

#[derive(Debug)]
struct Candidate {
    chunk: [i32; 2],
    home: Option<Home>,
}

#[derive(Clone, Copy, Debug)]
pub(super) struct Home {
    pub plot: [i32; 2],
    pub elevation: i32,
    direction: u8,
    palette: usize,
    door_design: u8,
}

struct Design {
    door: [i32; 2],
    leaves: Vec<StreetDoor>,
    lots: Vec<BuildingPlot>,
}

const COUNT: usize = PALETTES.len() * 4 * DOOR_DESIGNS.len();
static DESIGNS: [OnceLock<Design>; COUNT] = [const { OnceLock::new() }; COUNT];

pub(super) fn cached_plots() -> impl Iterator<Item = &'static BuildingPlot> {
    DESIGNS
        .iter()
        .filter_map(OnceLock::get)
        .flat_map(|d| &d.lots)
}

impl Home {
    pub fn contains(self, [px, pz]: [i32; 2]) -> bool {
        let [x, z] = self.plot;
        (x..=x + 2).contains(&px) && (z..=z + 2).contains(&pz)
    }

    pub fn plan(self) -> Plan {
        Plan {
            direction: self.direction,
            palette: PALETTES[self.palette],
            door_design: self.door_design,
            ..Plan::default()
        }
    }

    pub fn structure(self) -> Structure {
        Structure {
            id: home_id(chunk_of(self.plot)),
            plot: self.plot,
            elevation: self.elevation,
            plan: self.plan(),
        }
    }

    // Render and collide with the very same architectural bricks. Share the
    // immutable designs across worlds instead of allocating per query.
    fn design(self) -> &'static Design {
        let variant = usize::from(self.door_design) * PALETTES.len() + self.palette;
        DESIGNS[variant * 4 + usize::from(self.direction)].get_or_init(|| {
            // Share clearance geometry in house coordinates across sites.
            let plan = self.plan();
            let model = generate(&plan).expect("valid house plan");
            let leaves = model
                .parts
                .iter()
                .filter_map(|part| StreetDoor::from_part(&plan, part, [0; 2], 0))
                .collect();
            let lots = partition(model.size, model.parts);
            Design {
                door: model.door,
                leaves,
                lots,
            }
        })
    }

    pub fn door(self) -> [i32; 2] {
        self.design().door
    }

    pub fn leaves(self) -> &'static [StreetDoor] {
        &self.design().leaves
    }

    pub fn geometry(self, [x, z]: [i32; 2]) -> &'static BuildingPlot {
        let index = (z - self.plot[1]) * 3 + (x - self.plot[0]);
        &self.design().lots[index as usize]
    }
}

pub(super) fn home_chunk(id: &str) -> Option<[i32; 2]> {
    let (x, z) = id.strip_prefix("home-")?.split_once('x')?;
    let chunk = [x.parse().ok()?, z.parse().ok()?];
    origin(chunk).ok()?;
    Some(chunk)
}

impl World {
    pub(super) fn initial_home(&self, id: &str) -> Option<Structure> {
        let chunk = home_chunk(id)?;
        let house = self.candidate(chunk)?.structure();
        (house.id == id).then_some(house)
    }

    pub(super) fn home_by_id(&self, id: &str) -> Option<Structure> {
        let house = self.home_in(home_chunk(id)?, None)?.structure();
        (house.id == id).then_some(house)
    }

    pub(super) fn home_at(&self, plot: [i32; 2]) -> Option<Home> {
        self.home_in(chunk_of(plot), Some(plot))
    }

    // Preserve both the foundation and the two clear plots outside the
    // front door, even if a temporary edit currently hides this house.
    pub(super) fn house_reserves(&self, p: [i32; 2]) -> bool {
        let Some(home) = self.candidate(chunk_of(p)) else {
            return false;
        };
        let [dx, dz] = OUTWARD[usize::from(home.direction)];
        home.contains(p)
            || (2..=3).any(|n| p == [home.plot[0] + 1 + n * dx, home.plot[1] + 1 + n * dz])
    }

    pub(super) fn home_in(&self, chunk: [i32; 2], only: Option<[i32; 2]>) -> Option<Home> {
        let home = self.candidate(chunk)?;
        if only.is_some_and(|p| !home.contains(p)) {
            return None;
        }
        let [x, z] = home.plot;
        if !self.lots.is_empty() || !self.changes.edits.is_empty() {
            for px in x..=x + 2 {
                for pz in z..=z + 2 {
                    if self.lots.contains_key(&[px, pz]) || self.edit([px, pz]).is_some() {
                        return None;
                    }
                }
            }
        }
        Some(home)
    }

    fn candidate(&self, chunk: [i32; 2]) -> Option<Home> {
        // Leave the starting meadow open. The entire site and its two-plot
        // approach fit inside one chunk, even at the signed grid limits.
        if chunk == [0, 0] || self.landmark_chunk(chunk) {
            return None;
        }
        let [cx, cz] = chunk;
        let bits = terrain::hash(self.seed(), i64::from(cx), i64::from(cz), 16);
        let index = (bits >> 59) as usize;
        {
            let slot = self.sites.0[index].lock().expect("site cache");
            if let Some(site) = slot.as_ref().filter(|s| s.chunk == chunk) {
                return site.home;
            }
        }
        // A screenshot may survey distant sites in parallel with physics.
        // Do the deterministic work outside the shared cache lock.
        let home = self.survey(chunk, bits);
        *self.sites.0[index].lock().expect("site cache") = Some(Candidate { chunk, home });
        home
    }

    fn survey(&self, chunk: [i32; 2], bits: u64) -> Option<Home> {
        let [ox, oz] = origin(chunk).ok()?;
        let x = ox + 2 + (bits & 1) as i32;
        let z = oz + 2 + ((bits >> 1) & 1) as i32;
        let sample = |p| self.generated_surface(p);
        let centre = sample([x + 1, z + 1]);
        if (bits >> 16) % 100 >= u64::from(self.pack.house_chance(centre.biome)) {
            return None;
        }
        let mut low = centre.elevation;
        let mut high = low;
        for px in x..=x + 2 {
            for pz in z..=z + 2 {
                let s = sample([px, pz]);
                if s.water.is_some() || s.surface_id.is_some() || s.sparse() {
                    return None;
                }
                low = low.min(s.elevation);
                high = high.max(s.elevation);
            }
        }
        // Face a natural clearing. Level the foundation with the first plot
        // outside the door so even the full-height sill is one automatic step.
        let clearing = |p| {
            let s = sample(p);
            if s.water.is_some()
                || s.surface_id.is_some()
                || s.sparse()
                || self.natural(p, s).ok()?.0.feature.is_some()
            {
                return None;
            }
            Some(s.elevation)
        };
        for turn in 0..4 {
            let direction = (((bits >> 2) & 3) as u8 + turn) % 4;
            let [dx, dz] = OUTWARD[usize::from(direction)];
            let Some(y) = clearing([x + 1 + 2 * dx, z + 1 + 2 * dz]) else {
                continue;
            };
            if high - y > 6 || y - low > 6 {
                continue;
            }
            if clearing([x + 1 + 3 * dx, z + 1 + 3 * dz]).is_some_and(|h| h.abs_diff(y) <= 4) {
                let settings = self.pack.biome(centre.biome)?;
                let styles = &settings.house_styles;
                let doors = &settings.door_designs;
                let style = styles[((bits >> 4) % styles.len() as u64) as usize];
                let home = Home {
                    plot: [x, z],
                    elevation: y,
                    direction,
                    palette: match style {
                        HouseStyle::Classic => 0,
                        HouseStyle::Coastal => 1,
                        HouseStyle::Orchard => 2,
                    },
                    // Preserve historical tours and the default plan of v1 saves.
                    door_design: if self.changes.generator_version == 1 {
                        doors[0]
                    } else {
                        doors[((bits >> 32) % doors.len() as u64) as usize]
                    },
                };
                if !crate::compact_height(y)
                    && !home
                        .design()
                        .lots
                        .iter()
                        .all(|l| crate::fits_height(&l.owned, y))
                {
                    continue;
                }
                return Some(home);
            }
        }
        None
    }
}
