//! Weighted and instance-limited buildings share designs, terrain grading,
//! generated IDs and edit semantics. Only the search for a site differs.
mod survey;
#[cfg(all(test, not(target_arch = "wasm32")))]
mod tests;
use crate::building_parts::{partition, BuildingPlot};
use crate::{
    chunk_of, door::StreetDoor, origin, template_building, terrain, Structure, World, PLOTS,
    PLOT_STUDS,
};
use frustum_architecture::Plan;
use frustum_content::{BuildingPlacement, Pack};
use std::sync::{Arc, LazyLock, Mutex, OnceLock};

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
    stride: i32,
    repeating_margin: i32,
    repeating_blend: bool,
    limited: Vec<Site>,
    surveys: [Mutex<Option<Candidate>>; 32],
    templates: Vec<Blueprint>,
}

#[derive(Debug)]
struct Blueprint {
    name: String,
    size: [i32; 2],
    default_plan: Plan,
    placement: BuildingPlacement,
    variants: Vec<OnceLock<Result<Arc<Design>, String>>>,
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

// A survey needs the entrance and extent. Only a viewer approaching the
// site or a collision query needs the individual plot masks and colliders.
type Lots = LazyLock<Vec<BuildingPlot>, Box<dyn FnOnce() -> Vec<BuildingPlot> + Send + Sync>>;

#[derive(Debug)]
struct Design {
    plan: Plan,
    size: [i32; 2],
    door: [i32; 2],
    leaves: Vec<StreetDoor>,
    lots: Lots,
    height: i32,
    radius: i32,
    weights: OnceLock<Vec<u8>>,
}

impl Sites {
    pub fn new(pack: &Pack, generator: terrain::Generator) -> Result<Self, String> {
        let seed = generator.seed;
        let phase = if !generator.regional {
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
                placement: pack.placement(name),
                // The last variant has the authored orientation and a
                // chunk-aligned anchor, independent of the local cell grid.
                variants: (0..=16 * count).map(|_| OnceLock::new()).collect(),
            });
        }
        let mut sites = Self {
            offset,
            templates,
            limited: vec![],
            stride: PLOTS,
            repeating_margin: 0,
            repeating_blend: false,
            surveys: Default::default(),
        };
        // Keep a two-plot approach and any blend within the proposal cell.
        // Round to whole chunks so each jitter always has the same seams.
        for id in pack.repeating_building_templates() {
            let b = &sites.templates[sites.index(id).unwrap()];
            let width = b.size[0].max(b.size[1]);
            let radius = i32::from(b.placement.blend_radius);
            sites.repeating_blend |= radius != 0;
            sites.repeating_margin = sites.repeating_margin.max(width - 1 + radius);
            let required = width + 2 * radius.max(2);
            sites.stride = sites.stride.max((required + PLOTS - 1) / PLOTS * PLOTS);
        }
        if generator.regional {
            sites.survey_limited(generator, pack)?;
        }
        Ok(sites)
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
        std::array::from_fn(|i| p[i].saturating_sub(self.offset[i]).div_euclid(self.stride))
    }

    pub fn cached_plots(&self) -> impl Iterator<Item = &BuildingPlot> {
        self.templates
            .iter()
            .flat_map(|t| &t.variants)
            .filter_map(OnceLock::get)
            .filter_map(|v| v.as_ref().ok())
            .filter_map(|d| LazyLock::get(&d.lots))
            .flatten()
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
    fn new(pack: &Pack, name: &str, plan: Plan, plot: [i32; 2]) -> Result<Arc<Self>, String> {
        let model = template_building::model(pack, Some(name), &plan, plot)?;
        let leaves = model
            .parts
            .iter()
            .filter_map(|part| StreetDoor::from_part(&plan, part, [0; 2], 0))
            .collect();
        let height = model
            .parts
            .iter()
            .map(|p| {
                let id = frustum_brick::id::BrickId::try_from(p.brick_id).unwrap();
                p.at[1] + id.brick().unwrap().height_layers()
            })
            .max()
            .unwrap();
        Ok(Arc::new(Self {
            plan,
            size: model.size.map(|s| s / PLOT_STUDS),
            door: model.door,
            leaves,
            height,
            lots: LazyLock::new(Box::new(move || partition(model.size, model.parts))),
            radius: i32::from(pack.placement(name).blend_radius),
            weights: OnceLock::new(),
        }))
    }

    // Spread the grading around occupied plots. Empty corners of an
    // irregular footprint can keep their natural elevation. A breadth-first
    // pass visits each plot at most once regardless of the blend radius.
    fn grading(&self) -> Vec<u8> {
        let r = self.radius;
        let [w, d] = self.size.map(|n| n + 2 * r);
        let mut weights = vec![0; (w * d) as usize];
        let mut queue = std::collections::VecDeque::new();
        for (i, g) in self.lots.iter().enumerate() {
            if g.owned.is_empty() && g.incoming.is_empty() {
                continue;
            }
            let x = i as i32 % self.size[0] + r;
            let z = i as i32 / self.size[0] + r;
            weights[(z * w + x) as usize] = (r + 1) as u8;
            queue.push_back((x, z));
        }
        while let Some((x, z)) = queue.pop_front() {
            let next = weights[(z * w + x) as usize] - 1;
            if next == 0 {
                continue;
            }
            // All sources lie at least r plots inside the expanded bounds.
            for j in z - 1..=z + 1 {
                for i in x - 1..=x + 1 {
                    let weight = &mut weights[(j * w + i) as usize];
                    if *weight == 0 {
                        *weight = next;
                        queue.push_back((i, j));
                    }
                }
            }
        }
        weights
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

    fn footprint(self) -> ([i32; 2], [i32; 2]) {
        let r = self.design.radius;
        (self.plot.map(|p| p - r), self.size().map(|n| n + 2 * r))
    }

    fn distance(self, p: [i32; 2]) -> u32 {
        (0..2)
            .map(|i| p[i].abs_diff(p[i].clamp(self.plot[i], self.plot[i] + (self.size()[i] - 1))))
            .max()
            .unwrap()
    }

    pub(super) fn grade(self, p: [i32; 2], natural: i32) -> i32 {
        let r = self.design.radius;
        if r == 0 {
            return self.elevation;
        }
        let x = p[0] - self.plot[0] + r;
        let z = p[1] - self.plot[1] + r;
        let weights = self.design.weights.get_or_init(|| self.design.grading());
        let weight = weights[(z * (self.size()[0] + 2 * r) + x) as usize];
        natural + (self.elevation - natural) * i32::from(weight) / (r + 1)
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

fn relief(placement: BuildingPlacement) -> i32 {
    if placement.flatten_terrain {
        i32::from(placement.max_elevation_difference)
    } else {
        0
    }
}

fn plots([x, z]: [i32; 2], [w, d]: [i32; 2]) -> impl Iterator<Item = [i32; 2]> {
    (0..d).flat_map(move |v| (0..w).map(move |u| [x + u, z + v]))
}

impl World {
    // Survey proposals before applying mutable edits. Loading a new set of
    // neighbouring edits must never reroute a street under an existing player.
    pub(super) fn road_sites(&self, min: [i32; 2], max: [i32; 2]) -> Vec<Home<'_>> {
        let first = self.sites.cell(min);
        let last = self.sites.cell(max);
        (first[1]..=last[1])
            .flat_map(|z| (first[0]..=last[0]).filter_map(move |x| self.candidate([x, z])))
            .chain(self.sites.surveyed().filter(|h| {
                (0..2).all(|axis| {
                    h.plot[axis] <= max[axis] && h.plot[axis] + (h.size()[axis] - 1) >= min[axis]
                })
            }))
            .collect()
    }

    pub(super) fn initial_home(&self, id: &str) -> Option<Structure> {
        let home = self.proposal_by_cell(home_cell(id)?)?.structure();
        (home.id == id).then_some(home)
    }

    pub(super) fn home_by_id(&self, id: &str) -> Option<Structure> {
        self.home_for_id(id).map(Home::structure)
    }

    pub(super) fn home_for_id(&self, id: &str) -> Option<Home<'_>> {
        let home = self.active(self.proposal_by_cell(home_cell(id)?)?)?;
        (home_id(home.cell) == id).then_some(home)
    }

    pub(super) fn home_at(&self, plot: [i32; 2]) -> Option<Home<'_>> {
        if let Some(home) = self.sites.surveyed_at(plot) {
            return home.contains(plot).then(|| self.active(home)).flatten();
        }
        self.home_in(self.sites.cell(plot), Some(plot))
    }

    pub(super) fn nearby_home(&self, plot: [i32; 2]) -> Option<Home<'_>> {
        if let Some(home) = self.sites.surveyed_at(plot) {
            return self.active(home);
        }
        self.home_in(self.sites.cell(plot), None)
    }

    pub(super) fn blending_home(&self, plot: [i32; 2]) -> Option<Home<'_>> {
        let home = self.sites.surveyed_at(plot).or_else(|| {
            self.sites
                .repeating_blend
                .then(|| self.candidate(self.sites.cell(plot)))
                .flatten()
        })?;
        if home.distance(plot) > home.design.radius as u32 {
            return None;
        }
        self.existing_home(home)
    }

    pub(super) fn has_wide_home(&self, chunk: [i32; 2]) -> bool {
        let wide = |h: Home| h.size().into_iter().any(|n| n > PLOTS / 2) && h.intersects(chunk);
        if self.sites.repeating_margin >= PLOTS / 2 {
            self.homes_in_chunk(chunk).any(wide)
        } else {
            self.sites
                .surveyed()
                .any(|h| wide(h) && self.active(h).is_some())
        }
    }

    pub(super) fn homes_in_chunk(&self, chunk: [i32; 2]) -> impl Iterator<Item = Home<'_>> {
        let start = origin(chunk).expect("valid chunk");
        let first = self.sites.cell(start);
        let last = self.sites.cell(start.map(|v| v + (PLOTS - 1)));
        (first[1]..=last[1])
            .flat_map(move |z| (first[0]..=last[0]).filter_map(move |x| self.home_in([x, z], None)))
            .chain(
                self.sites
                    .surveyed()
                    .filter(move |h| h.intersects(chunk))
                    .filter_map(|h| self.active(h)),
            )
    }

    fn proposal_by_cell(&self, cell: [i32; 2]) -> Option<Home<'_>> {
        self.sites
            .surveyed()
            .find(|h| h.cell == cell)
            .or_else(|| self.candidate(cell))
    }

    // Include edits suppressing a neighbouring site's visible half when streaming.
    pub fn building_proposal(&self, p: [i32; 2]) -> Option<([i32; 2], [i32; 2])> {
        let home = self
            .sites
            .surveyed_at(p)
            .or_else(|| self.candidate(self.sites.cell(p)))?;
        home.contains(p).then(|| home.footprint())
    }

    pub fn repeating_building_margin(&self) -> i32 {
        self.sites.repeating_margin
    }

    pub(super) fn building_reserves(&self, p: [i32; 2]) -> bool {
        self.sites.surveyed_at(p).is_some()
            || self.candidate(self.sites.cell(p)).is_some_and(|home| {
                home.distance(p) <= home.design.radius as u32
                    || home.design.approach(home.plot).any(|q| q == p)
            })
    }

    pub(super) fn home_in(&self, cell: [i32; 2], only: Option<[i32; 2]>) -> Option<Home<'_>> {
        let home = self.candidate(cell)?;
        if only.is_some_and(|p| !home.contains(p)) {
            return None;
        }
        self.active(home)
    }

    // A changed door stores the building as a plan. Its surroundings
    // and destination remain in place while the same building is there.
    fn existing_home<'a>(&self, home: Home<'a>) -> Option<Home<'a>> {
        if let Some(lot) = self.lots.get(&home.plot) {
            let saved = self.structure(lot.id())?;
            return (saved.id == home_id(home.cell)
                && saved.template.as_deref() == Some(home.name)
                && saved.plot == home.plot
                && saved.elevation == home.elevation
                && saved.plan.direction == home.design.plan.direction)
                .then_some(home);
        }
        self.active(home)
    }

    fn active<'a>(&self, home: Home<'a>) -> Option<Home<'a>> {
        // For a large footprint, check sparse changes instead of looking up
        // thousands of empty plots on every collision or mesh query.
        if !self.lots.is_empty() || !self.changes.edits.is_empty() {
            let [w, d] = home.size();
            let occupied = if w * d > 16 {
                let end = [home.plot[0] + (w - 1), i32::MAX];
                let range = [home.plot[0], i32::MIN]..=end;
                self.lots
                    .range(range.clone())
                    .any(|(&p, _)| home.contains(p))
                    || self.placed.range(range).any(|(&p, _)| home.contains(p))
                    || {
                        let edits = &self.changes.edits;
                        let start = edits.partition_point(|e| e.plot[0] < home.plot[0]);
                        edits[start..]
                            .iter()
                            .take_while(|e| e.plot[0] <= end[0])
                            .any(|e| home.contains(e.plot))
                    }
            } else {
                plots(home.plot, home.size()).any(|p| {
                    self.lots.contains_key(&p)
                        || self.edit(p).is_some()
                        || self.placed.contains_key(&p)
                })
            };
            if occupied {
                return None;
            }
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
        let stride = self.sites.stride;
        let mut start = [0; 2];
        for i in 0..2 {
            start[i] = cell[i]
                .checked_mul(stride)?
                .checked_add(self.sites.offset[i])?;
            start[i].checked_add(stride - 1)?;
        }
        if self.sites.surveyed().any(|h| h.cell == cell) {
            return None;
        }
        let middle = stride / 2 - 1;
        let jitter = [bits as i32 & 1, (bits >> 1) as i32 & 1];
        let centre = self.generated_surface(std::array::from_fn(|i| start[i] + middle + jitter[i]));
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
                && self.sites.surveyed_at(p).is_none())
            .then_some(s)
        };
        for turn in 0..4 {
            plan.direction = (((bits >> 2) & 3) as u8 + turn) % 4;
            let mut size = blueprint.size;
            if plan.direction % 2 == 1 {
                size.swap(0, 1);
            }
            // Leave room for the two-plot approach on every possible side.
            let radius = i32::from(blueprint.placement.blend_radius);
            let pad = radius.max(2);
            let plot = std::array::from_fn(|i| {
                let centre = middle + jitter[i];
                start[i] + (centre - size[i] / 2).clamp(pad, stride - pad - size[i])
            });
            if radius > 0
                && !plots(plot.map(|p| p - radius), size.map(|n| n + 2 * radius))
                    .all(|p| suitable(p).is_some())
            {
                continue;
            }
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
                if (self.sites.offset[i] != 0 || stride > PLOTS) && size[i] > 1 {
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
                let limit = relief(blueprint.placement);
                high - y <= limit
                    && y - low <= limit
                    && s.elevation.abs_diff(y) <= 4
                    && self
                        .natural(p, s)
                        .is_ok_and(|(sample, _)| sample.feature.is_none())
            }) {
                continue;
            }
            let elevation = height?;
            if elevation + design.height > crate::MAX_ELEVATION {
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
