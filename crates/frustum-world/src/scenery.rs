//! Large scenery uses the same ownership, contact masks and incoming
//! colliders as architecture. The site, not a loaded chunk, owns placement.
use super::{
    building_parts::{check_parts, partition, split, BuildingPlot},
    terrain, Edit, World, PLOTS, PLOT_STUDS, STUDS,
};
use frustum_content::{Footprint, Placement, Scenery, MAX_SCENERY_PLOTS};
use std::sync::{Mutex, OnceLock};

const SIDE: usize = MAX_SCENERY_PLOTS as usize;

// Only the terrain survey is shared by snapshots. Check mutable reservations
// on every lookup so removing an edit can immediately restore the site.
#[derive(Debug, Default)]
pub(super) struct Surveys([Mutex<Option<Survey>>; 32]);

#[derive(Debug)]
struct Survey {
    plot: [i32; 2],
    size: [i32; 2],
    elevation: Option<i32>,
}

#[derive(Debug)]
pub(super) struct Design {
    bounds: Footprint,
    // A non-rectangular part cannot be divided at this plot joint.
    blocked: [[bool; SIDE]; 2],
    // A site spans at most one chunk joint per axis. Slot zero is uncut.
    variants: [[OnceLock<Result<Vec<BuildingPlot>, String>>; SIDE]; SIDE],
}

impl Design {
    pub(super) fn cached_plots(&self) -> impl Iterator<Item = &BuildingPlot> {
        self.variants
            .iter()
            .flatten()
            .filter_map(OnceLock::get)
            .filter_map(|v| v.as_ref().ok())
            .flatten()
    }

    pub(super) fn new(bounds: Footprint, parts: &[Placement]) -> Result<Self, String> {
        if bounds.size.iter().any(|&n| n > MAX_SCENERY_PLOTS) {
            return Err("Scenery templates must fit within 32×32 studs".into());
        }
        let mut blocked = [[false; SIDE]; 2];
        check_parts(bounds, parts, |first, last| {
            for i in 0..2 {
                blocked[i][first[i] + 1..last[i] + 1].fill(true);
            }
        })?;
        Ok(Self {
            bounds,
            blocked,
            variants: Default::default(),
        })
    }

    fn joints(&self, anchor: [i32; 2]) -> [usize; 2] {
        std::array::from_fn(|i| {
            let cut = PLOTS - anchor[i].rem_euclid(PLOTS);
            if cut < self.bounds.size[i] {
                cut as usize
            } else {
                0
            }
        })
    }

    fn fits(&self, anchor: [i32; 2]) -> bool {
        let [x, z] = self.joints(anchor);
        !self.blocked[0][x] && !self.blocked[1][z]
    }

    // Validate the actual split pieces. A collision on one chunk boundary
    // must not invalidate an uncut site or a different boundary.
    fn variant(&self, parts: &[Placement], anchor: [i32; 2]) -> Result<&[BuildingPlot], String> {
        let [x, z] = self.joints(anchor);
        self.variants[z][x]
            .get_or_init(|| {
                if !self.fits(anchor) {
                    return Err("Shaped scenery part crosses a chunk edge".into());
                }
                let shifted = parts.iter().cloned().map(|mut p| {
                    p.at[0] += self.bounds.offset[0];
                    p.at[2] += self.bounds.offset[1];
                    p
                });
                // Keep authored sizes unless a chunk edge crosses the part.
                let pieces = if x == 0 && z == 0 {
                    shifted.collect()
                } else {
                    let pieces = split(shifted, anchor, STUDS)?;
                    crate::world_brick::check_unique(&pieces)?;
                    pieces
                };
                Ok(partition(self.bounds.size.map(|n| n * PLOT_STUDS), pieces))
            })
            .as_deref()
            .map_err(Clone::clone)
    }
}

impl World {
    pub(super) fn design(&self, id: &str) -> Result<Option<&Design>, String> {
        let cache = self
            .templates
            .get(id)
            .ok_or_else(|| format!("Unknown template {id:?}"))?;
        cache
            .design
            .get_or_init(|| {
                let bounds = self.pack.footprint(id)?;
                if bounds.size == [1, 1] {
                    super::check_feature(self.pack.feature(id)?)?;
                    Ok(None)
                } else {
                    Design::new(bounds, self.pack.resolve(id)?).map(|d| Some(Box::new(d)))
                }
            })
            .as_ref()
            .map(|d| d.as_deref())
            .map_err(Clone::clone)
    }

    pub fn is_large_template(&self, id: &str) -> bool {
        self.templates.contains_key(id) && matches!(self.design(id), Ok(Some(_)))
    }

    /// Bounds of an explicit placement, for streaming the complete edit.
    pub fn placed_size(&self, plot: [i32; 2]) -> [i32; 2] {
        if let Some(lot) = self.lots.get(&plot) {
            return lot.size;
        }
        if self.placed.get(&plot) == Some(&plot) {
            return self.scenery_at(plot).unwrap().footprint.size;
        }
        [1; 2]
    }

    /// An edit just outside a region can suppress a whole generated site.
    /// Inspect the unedited proposal so that the client makes the same choice.
    pub fn scenery_proposal(&self, p: [i32; 2]) -> Option<Scenery<'_>> {
        let raw = terrain::sample(self.generator, p, &self.pack);
        self.pack.scenery_at_scale(
            raw.biome,
            self.seed(),
            p,
            self.changes.scales.formation_scale.percent(),
        )
    }

    pub(super) fn scenery_geometry(&self, site: Scenery<'_>, p: [i32; 2]) -> &BuildingPlot {
        let design = self.design(site.template).unwrap().unwrap();
        let plots = design
            .variant(self.pack.resolve(site.template).unwrap(), site.plot)
            .expect("validated scenery site");
        &plots[((p[1] - site.plot[1]) * design.bounds.size[0] + (p[0] - site.plot[0])) as usize]
    }

    /// The entire site is suppressed by an edit to any occupied plot.
    /// Use the original terrain and house survey, never a recursive sample.
    pub fn scenery_at(&self, p: [i32; 2]) -> Option<Scenery<'_>> {
        let raw = terrain::sample(self.generator, p, &self.pack);
        self.scenery_on(p, raw.biome).map(|(site, _)| site)
    }

    pub(super) fn scenery_on(&self, p: [i32; 2], biome: &str) -> Option<(Scenery<'_>, i32)> {
        if let Some(&plot) = self.placed.get(&p) {
            let edit = self.edit(plot)?;
            let template = edit.template.as_deref()?;
            let footprint = self.design(template).ok()??.bounds;
            let y = edit
                .height()
                .unwrap_or_else(|| terrain::sample(self.generator, plot, &self.pack).elevation);
            return Some((
                Scenery {
                    formation_id: None,
                    plot,
                    template,
                    footprint,
                },
                y,
            ));
        }
        let site = self.pack.scenery_at_scale(
            biome,
            self.seed(),
            p,
            self.changes.scales.formation_scale.percent(),
        )?;
        let design = self.design(site.template).ok()??;
        if !design.fits(site.plot) {
            return None;
        }
        let y = self.scenery_height(site, biome)?;
        if !self.template_fits(site.template, y) {
            return None;
        }
        if (!self.changes.edits.is_empty() || !self.lots.is_empty())
            && site.plots().any(|at| {
                self.edit(at).is_some()
                    || self.placed.contains_key(&at)
                    || self.lots.contains_key(&at)
            })
        {
            return None;
        }
        design
            .variant(self.pack.resolve(site.template).ok()?, site.plot)
            .ok()?;
        Some((site, y))
    }

    fn scenery_height(&self, site: Scenery<'_>, biome: &str) -> Option<i32> {
        let plot = site.plot;
        let size = site.footprint.size;
        let [x, z] = plot.map(i64::from);
        let slot = &self.surveys.0[(terrain::hash(self.seed(), x, z, 71) % 32) as usize];
        if let Some(s) = slot
            .lock()
            .unwrap()
            .as_ref()
            .filter(|s| s.plot == plot && s.size == size)
        {
            return s.elevation;
        }
        // Every plot must have the same natural biome. A footprint straddling
        // a transition is ineligible from either side.
        let mut low = i32::MAX;
        let mut high = i32::MIN;
        let mut anchor = 0;
        let valid = site.plots().all(|at| {
            let s = self.generated_surface(at);
            if at == plot {
                anchor = s.elevation;
            }
            low = low.min(s.elevation);
            high = high.max(s.elevation);
            high - low <= 6
                && s.biome == biome
                && s.water.is_none()
                && s.formation.is_none()
                && s.surface_id.is_none()
                && s.elevation > i32::from(self.generator.water.beach_height)
                && !self.building_reserves(at)
        });
        let elevation = valid.then_some(anchor);
        *slot.lock().unwrap() = Some(Survey {
            plot,
            size,
            elevation,
        });
        elevation
    }

    // One edit at the northwest corner persists an entire template. The
    // reverse index is rebuilt on restore and never serialized.
    pub(super) fn check_scenery(&self, edit: &Edit) -> Result<(), String> {
        let plot = edit.plot;
        if self.placed.get(&plot).is_some_and(|&owner| owner != plot) {
            return Err("Plot is reserved by a scenery template".into());
        }
        let Some(template) = edit.template.as_deref() else {
            return Ok(());
        };
        let Some(design) = self.design(template)? else {
            return Ok(());
        };
        let footprint = design.bounds;
        if (0..2).any(|i| plot[i].checked_add(footprint.size[i] - 1).is_none()) {
            return Err("Scenery outside the signed plot grid".into());
        }
        if !design.fits(plot) {
            return Err(
                "Shaped scenery part crosses a chunk edge. Shift the anchor or adjust the template"
                    .into(),
            );
        }
        design.variant(self.pack.resolve(template)?, plot)?;
        let site = Scenery {
            formation_id: None,
            template,
            plot,
            footprint,
        };
        for p in site.plots() {
            if self.lots.contains_key(&p)
                || self.building_reserves(p)
                || self.placed.get(&p).is_some_and(|&owner| owner != plot)
                || self.has_mining(p)
                || (p != plot && self.edit(p).is_some())
            {
                return Err(format!("Scenery plot {p:?} is occupied"));
            }
            let s = self.generated_surface(p);
            if (s.water.is_some() || s.formation.is_some() || s.surface_id.is_some())
                && !(p == plot && edit.height().is_some())
            {
                return Err(format!("Scenery needs dry, unreserved ground at {p:?}"));
            }
        }
        Ok(())
    }

    pub(super) fn index_scenery(&mut self, edit: &Edit) {
        let plot = edit.plot;
        if self.placed.contains_key(&plot) {
            self.placed.retain(|_, owner| *owner != plot);
        }
        if let Some(template) = edit.template.as_deref() {
            if let Some(design) = self.design(template).unwrap() {
                let site = Scenery {
                    formation_id: None,
                    plot,
                    template,
                    footprint: design.bounds,
                };
                self.placed.extend(site.plots().map(|p| (p, plot)));
            }
        }
    }
}

#[cfg(all(test, not(target_arch = "wasm32")))]
mod tests {
    use crate::World;
    use frustum_content::{Pack, Registry};
    use std::path::Path;

    #[test]
    fn all_bundled_ground_templates_have_unique_anchors() {
        let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../content");
        let bytes = Registry::load(path).unwrap().compile().unwrap();
        let world = World::new(42, Pack::from_bytes(&bytes).unwrap()).unwrap();
        for name in world.pack().index().keys() {
            if let Ok(bounds) = world.pack().footprint(name) {
                if bounds
                    .size
                    .iter()
                    .any(|&n| n > frustum_content::MAX_SCENERY_PLOTS)
                {
                    assert!(world.design(name).is_err());
                    crate::world_brick::check_unique(world.pack().resolve(name).unwrap()).unwrap();
                    continue;
                }
                let Some(design) = world.design(name).unwrap_or_else(|e| panic!("{name}: {e}"))
                else {
                    continue;
                };
                let parts = world.pack().resolve(name).unwrap();
                // Each axis can be uncut or split at any interior plot joint.
                for z in 0..design.bounds.size[1] {
                    for x in 0..design.bounds.size[0] {
                        let anchor = [-x, -z];
                        if design.fits(anchor) {
                            design
                                .variant(parts, anchor)
                                .unwrap_or_else(|e| panic!("{name} at {anchor:?}: {e}"));
                        }
                    }
                }
            }
        }
    }
}
