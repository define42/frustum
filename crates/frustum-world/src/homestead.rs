//! One deterministic building proposal per 8×8 plot cell. Cells have a
//! seed-dependent offset from render chunks, so a site may cross two seams.
use crate::building_parts::{partition, BuildingPlot};
use crate::{
    chunk_of, door::StreetDoor, origin, template_building, terrain, Structure, World, PLOTS,
    PLOT_STUDS,
};
use frustum_architecture::Plan;
use frustum_content::Pack;
use std::sync::{Mutex, OnceLock};

const OUTWARD: [[i32; 2]; 4] = [[0, 1], [-1, 0], [0, -1], [1, 0]];
pub(super) const NATURAL: &str = "building.";

pub(super) fn home_id([cx, cz]: [i32; 2]) -> String {
    format!("home-{cx}x{cz}")
}

fn home_cell(id: &str) -> Option<[i32; 2]> {
    let (x, z) = id.strip_prefix("home-")?.split_once('x')?;
    let cell = [x.parse().ok()?, z.parse().ok()?];
    origin(cell).ok()?;
    Some(cell)
}

// Cache only the seed/pack result. Edits are checked on each lookup so
// transactions can share a bounded survey cache and immutable geometry.
#[derive(Debug)]
pub(super) struct Sites {
    offset: [i32; 2],
    surveys: [Mutex<Option<Candidate>>; 32],
    templates: Vec<Blueprint>,
}

#[derive(Debug)]
struct Blueprint {
    name: String,
    size: [i32; 2],
    default_plan: Plan,
    variants: Vec<OnceLock<Result<Box<Design>, String>>>,
}

#[derive(Debug)]
struct Candidate {
    cell: [i32; 2],
    site: Option<Site>,
}

#[derive(Clone, Copy, Debug)]
struct Site {
    plot: [i32; 2],
    elevation: i32,
    template: usize,
    variant: usize,
}

#[derive(Clone, Copy, Debug)]
pub(super) struct Home<'a> {
    pub plot: [i32; 2],
    pub elevation: i32,
    pub cell: [i32; 2],
    pub name: &'a str,
    design: &'a Design,
}

#[derive(Debug)]
struct Design {
    plan: Plan,
    size: [i32; 2],
    door: [i32; 2],
    leaves: Vec<StreetDoor>,
    lots: Vec<BuildingPlot>,
}

impl Sites {
    pub fn new(pack: &Pack, seed: u32, version: u32) -> Result<Self, String> {
        let phase = if version == 1 {
            0
        } else {
            terrain::hash(seed, 0, 0, 75)
        };
        let offset = std::array::from_fn(|i| ((phase >> i) & 1) as i32 * (PLOTS / 2));
        let mut names: Vec<_> = pack.building_templates().collect();
        names.sort_unstable();
        names.dedup();
        let mut templates = Vec::new();
        for name in names {
            let default_plan = template_building::plan(pack, name, 0, 0)
                .map_err(|why| format!("{name}: {why}"))?;
            let size = pack.footprint(name)?.size;
            // Four rotations, up to four local anchors and a slot per
            // possible generated door design. Allocate the model on first use.
            let count = pack
                .generator(name)
                .map_or(1, |_| frustum_brick::DOOR_DESIGNS.len());
            templates.push(Blueprint {
                name: name.into(),
                size,
                default_plan,
                variants: (0..16 * count).map(|_| OnceLock::new()).collect(),
            });
        }
        Ok(Self {
            offset,
            templates,
            surveys: Default::default(),
        })
    }

    fn index(&self, name: &str) -> Option<usize> {
        self.templates
            .binary_search_by(|b| b.name.as_str().cmp(name))
            .ok()
    }

    pub fn includes(&self, name: &str) -> bool {
        self.index(name).is_some()
    }

    fn cell(&self, p: [i32; 2]) -> [i32; 2] {
        std::array::from_fn(|i| p[i].saturating_sub(self.offset[i]).div_euclid(PLOTS))
    }

    pub fn cached_plots(&self) -> impl Iterator<Item = &BuildingPlot> {
        self.templates
            .iter()
            .flat_map(|t| &t.variants)
            .filter_map(OnceLock::get)
            .filter_map(|v| v.as_ref().ok())
            .flat_map(|d| &d.lots)
    }

    fn home(&self, cell: [i32; 2], site: Site) -> Home<'_> {
        let template = &self.templates[site.template];
        Home {
            plot: site.plot,
            elevation: site.elevation,
            cell,
            name: &template.name,
            design: template.variants[site.variant]
                .get()
                .unwrap()
                .as_ref()
                .unwrap(),
        }
    }
}

impl Design {
    fn new(pack: &Pack, name: &str, plan: Plan, plot: [i32; 2]) -> Result<Box<Self>, String> {
        let model = template_building::model(pack, Some(name), &plan, plot)?;
        let leaves = model
            .parts
            .iter()
            .filter_map(|part| StreetDoor::from_part(&plan, part, [0; 2], 0))
            .collect();
        let lots = partition(model.size, model.parts);
        Ok(Box::new(Self {
            plan,
            size: model.size.map(|s| s / PLOT_STUDS),
            door: model.door,
            leaves,
            lots,
        }))
    }

    // Clear both sides of entrances straddling a plot boundary. Each
    // landing and the plot beyond it must be free of obstacles.
    fn approach(&self, plot: [i32; 2]) -> impl Iterator<Item = [i32; 2]> {
        let delta = OUTWARD[usize::from(self.plan.direction)];
        let across = usize::from(delta[0] != 0);
        let along = 1 - across;
        let width = self.size[across] * PLOT_STUDS;
        let radius = if self.leaves.len() > 1 { 4 } else { 2 };
        let start = (self.door[across] - radius).clamp(0, width - 1) / PLOT_STUDS;
        let end = (self.door[across] + radius - 1).clamp(0, width - 1) / PLOT_STUDS;
        let edge = if delta[along] < 0 {
            0
        } else {
            self.size[along] - 1
        };
        (start..=end).flat_map(move |u| {
            (1..=2).map(move |n| {
                let mut p = plot;
                p[across] += u;
                p[along] += edge + n * delta[along];
                p
            })
        })
    }
}

impl<'a> Home<'a> {
    pub fn contains(self, p: [i32; 2]) -> bool {
        (0..2).all(|i| p[i] >= self.plot[i] && p[i].abs_diff(self.plot[i]) < self.size()[i] as u32)
    }

    pub fn size(self) -> [i32; 2] {
        self.design.size
    }
    pub fn plan(self) -> Plan {
        self.design.plan.clone()
    }
    pub fn procedural(self, pack: &Pack) -> bool {
        pack.generator(self.name).is_some()
    }
    pub fn structure(self) -> Structure {
        Structure {
            id: home_id(self.cell),
            template: Some(self.name.into()),
            plot: self.plot,
            elevation: self.elevation,
            plan: self.plan(),
        }
    }
    pub fn door(self) -> [i32; 2] {
        self.design.door
    }
    pub fn leaves(self) -> &'a [StreetDoor] {
        &self.design.leaves
    }

    pub fn geometry(self, [x, z]: [i32; 2]) -> &'a BuildingPlot {
        let index = (z - self.plot[1]) * self.size()[0] + (x - self.plot[0]);
        &self.design.lots[index as usize]
    }
}

fn plots([x, z]: [i32; 2], [w, d]: [i32; 2]) -> impl Iterator<Item = [i32; 2]> {
    (0..d).flat_map(move |v| (0..w).map(move |u| [x + u, z + v]))
}

impl World {
    pub(super) fn initial_home(&self, id: &str) -> Option<Structure> {
        let home = self.candidate(home_cell(id)?)?.structure();
        (home.id == id).then_some(home)
    }

    pub(super) fn home_by_id(&self, id: &str) -> Option<Structure> {
        self.home_for_id(id).map(Home::structure)
    }

    pub(super) fn home_for_id(&self, id: &str) -> Option<Home<'_>> {
        let home = self.home_in(home_cell(id)?, None)?;
        (home_id(home.cell) == id).then_some(home)
    }

    pub(super) fn home_at(&self, plot: [i32; 2]) -> Option<Home<'_>> {
        self.home_in(self.sites.cell(plot), Some(plot))
    }

    pub(super) fn nearby_home(&self, plot: [i32; 2]) -> Option<Home<'_>> {
        self.home_in(self.sites.cell(plot), None)
    }

    pub(super) fn homes_in_chunk(&self, chunk: [i32; 2]) -> impl Iterator<Item = Home<'_>> {
        let start = origin(chunk).expect("valid chunk");
        let first = self.sites.cell(start);
        let last = self.sites.cell(start.map(|v| v + (PLOTS - 1)));
        (first[1]..=last[1])
            .flat_map(move |z| (first[0]..=last[0]).filter_map(move |x| self.home_in([x, z], None)))
    }

    // Include edits suppressing a neighbouring site's visible half when streaming.
    pub fn building_proposal(&self, p: [i32; 2]) -> Option<([i32; 2], [i32; 2])> {
        let home = self.candidate(self.sites.cell(p))?;
        home.contains(p).then(|| (home.plot, home.size()))
    }

    pub(super) fn building_reserves(&self, p: [i32; 2]) -> bool {
        self.candidate(self.sites.cell(p))
            .is_some_and(|home| home.contains(p) || home.design.approach(home.plot).any(|q| q == p))
    }

    pub(super) fn home_in(&self, cell: [i32; 2], only: Option<[i32; 2]>) -> Option<Home<'_>> {
        let home = self.candidate(cell)?;
        if only.is_some_and(|p| !home.contains(p)) {
            return None;
        }
        if (!self.lots.is_empty() || !self.changes.edits.is_empty())
            && plots(home.plot, home.size()).any(|p| {
                self.lots.contains_key(&p) || self.edit(p).is_some() || self.placed.contains_key(&p)
            })
        {
            return None;
        }
        Some(home)
    }

    fn candidate(&self, cell: [i32; 2]) -> Option<Home<'_>> {
        if self.sites.templates.is_empty() {
            return None;
        }
        let [cx, cz] = cell.map(i64::from);
        let bits = terrain::hash(self.seed(), cx, cz, 16);
        let slot = &self.sites.surveys[(bits >> 59) as usize];
        if let Some(c) = slot
            .lock()
            .expect("site cache")
            .as_ref()
            .filter(|s| s.cell == cell)
        {
            return c.site.map(|site| self.sites.home(cell, site));
        }
        let site = self.survey(cell, bits);
        *slot.lock().expect("site cache") = Some(Candidate { cell, site });
        site.map(|site| self.sites.home(cell, site))
    }

    fn survey(&self, cell: [i32; 2], bits: u64) -> Option<Site> {
        let base = origin(cell).ok()?;
        let offset = self.sites.offset;
        // Reject partial cells at the extreme signed edges.
        for i in 0..2 {
            base[i].checked_add(offset[i] + PLOTS - 1)?;
        }
        let start: [i32; 2] = std::array::from_fn(|i| base[i] + offset[i]);
        let jitter = [bits as i32 & 1, (bits >> 1) as i32 & 1];
        let centre = self.generated_surface(std::array::from_fn(|i| start[i] + 3 + jitter[i]));
        if (bits >> 16) % 100 >= u64::from(self.pack.building_chance(centre.biome)) {
            return None;
        }
        let [cx, cz] = cell.map(i64::from);
        let name = self
            .pack
            .building(centre.biome, terrain::hash(self.seed(), cx, cz, 82))?;
        let template = self.sites.index(name)?;
        let blueprint = &self.sites.templates[template];
        let roll = if self.changes.generator_version == 1 {
            0
        } else {
            bits >> 32
        };
        let generator = self.pack.generator(name);
        let mut plan = generator.map_or_else(|| blueprint.default_plan.clone(), |g| g.plan(roll));
        let door = generator.map_or(0, |_| usize::from(plan.door_design));
        let suitable = |p| {
            let s = self.generated_surface(p);
            (s.water.is_none()
                && s.surface_id.is_none()
                && !s.sparse()
                && chunk_of(p) != [0, 0]
                && !self.landmark_chunk(chunk_of(p)))
            .then_some(s)
        };
        for turn in 0..4 {
            plan.direction = (((bits >> 2) & 3) as u8 + turn) % 4;
            let mut size = blueprint.size;
            if plan.direction % 2 == 1 {
                size.swap(0, 1);
            }
            // Leave room for the two-plot approach on every possible side.
            let plot = std::array::from_fn(|i| {
                let centre = 3 + jitter[i];
                start[i] + (centre - size[i] / 2).clamp(2, PLOTS - 2 - size[i])
            });
            let Some((low, high)) =
                plots(plot, size).try_fold((i32::MAX, i32::MIN), |(low, high), p| {
                    let y = suitable(p)?.elevation;
                    Some((low.min(y), high.max(y)))
                })
            else {
                continue;
            };
            // Equivalent uncut anchors share a model. A shifted axis has
            // two possible cuts, determined by that axis's jitter bit.
            let mut seam = 0;
            for i in 0..2 {
                if offset[i] != 0 && size[i] > 1 {
                    seam |= (jitter[i] as usize) << i;
                }
            }
            let variant = (door * 4 + usize::from(plan.direction)) * 4 + seam;
            let Ok(design) = blueprint.variants[variant]
                .get_or_init(|| Design::new(&self.pack, name, plan.clone(), plot))
            else {
                continue;
            };
            let mut height = None;
            if !design.approach(plot).all(|p| {
                let Some(s) = suitable(p) else {
                    return false;
                };
                let y = *height.get_or_insert(s.elevation);
                high - y <= 6
                    && y - low <= 6
                    && s.elevation.abs_diff(y) <= 4
                    && self
                        .natural(p, s)
                        .is_ok_and(|(sample, _)| sample.feature.is_none())
            }) {
                continue;
            }
            let elevation = height?;
            if !self.template_fits(name, elevation) {
                continue;
            }
            return Some(Site {
                plot,
                elevation,
                template,
                variant,
            });
        }
        None
    }
}
