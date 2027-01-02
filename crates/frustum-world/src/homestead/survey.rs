//! An instance cap needs a finite, deterministic search. Survey pristine
//! terrain once so a streamed region never depends on chunk load order.
use super::{plots, relief, terrain, Design, Home, Pack, Site, Sites, World, PLOTS, PLOT_STUDS};
use crate::{chunk_of, MAX_ELEVATION};
use frustum_content::{BuildingPlacement, Placement};
use std::sync::{Arc, Mutex};

impl Sites {
    pub(super) fn surveyed(&self) -> impl Iterator<Item = Home<'_>> {
        self.limited
            .iter()
            .map(|&s| self.home(self.cell(s.plot), s))
    }

    pub(crate) fn surveyed_at(&self, p: [i32; 2]) -> Option<Home<'_>> {
        // The vast majority of plots are outside any surveyed site.
        let site = self.limited.iter().find(|site| {
            let b = &self.templates[site.template];
            let pad = i32::from(b.placement.blend_radius).max(2);
            (0..2).all(|i| (site.plot[i] - pad..site.plot[i] + b.size[i] + pad).contains(&p[i]))
        })?;
        Some(self.home(self.cell(site.plot), *site))
    }

    pub(super) fn survey_limited(
        &mut self,
        generator: terrain::Generator,
        pack: &Pack,
    ) -> Result<(), String> {
        for (biome, name, maximum) in pack.limited_buildings() {
            let template = self.index(name).expect("registered building");
            let b = &self.templates[template];
            let variant = b.variants.len() - 1;
            let design = b.variants[variant]
                .get_or_init(|| b.aligned_design(pack))
                .as_ref()
                .map_err(|why| format!("{name}: {why}"))?;
            let limit = relief(b.placement);
            let mut remaining = maximum;
            for plot in candidates(design.size) {
                let cell = self.cell(plot);
                let pad = design.radius.max(2);
                // One owner per cell and enough space for both aprons.
                if self.surveyed().any(|h| {
                    h.cell == cell
                        || (0..2).all(|i| {
                            let gap = pad + h.design.radius.max(2);
                            h.plot[i] < plot[i] + design.size[i] + gap
                                && plot[i] < h.plot[i] + h.size()[i] + gap
                        })
                }) {
                    continue;
                }
                let Some(elevation) = design.survey(plot, generator, pack, biome, limit) else {
                    continue;
                };
                self.limited.push(Site {
                    plot,
                    template,
                    variant,
                    elevation,
                });
                remaining -= 1;
                if remaining == 0 {
                    break;
                }
            }
        }
        Ok(())
    }
}

// Survey outwards in rings, leaving room around spawn. Align to chunks so
// every instance of the same design can share its split decks and colliders.
fn candidates(size: [i32; 2]) -> impl Iterator<Item = [i32; 2]> {
    let half = size.map(|n| (n + PLOTS - 1) / PLOTS / 2);
    let start = 12.max(8 + half[0].max(half[1]));
    (start..=96).flat_map(move |r| {
        (-r..r).flat_map(move |i| {
            [[i, -r], [r, i], [-i, r], [-r, -i]]
                .map(|centre| std::array::from_fn(|axis| (centre[axis] - half[axis]) * PLOTS))
        })
    })
}

impl super::Blueprint {
    fn aligned_design(&self, pack: &Pack) -> Result<Arc<Design>, String> {
        let build = || Design::new(pack, &self.name, self.default_plan.clone(), [0; 2]);
        if pack.generator(&self.name).is_some() || self.size.into_iter().all(|n| n <= PLOTS / 2) {
            return build();
        }
        // Different worlds can use the same large model. Retain one design
        // and require identical immutable source geometry and placement rules.
        struct Cached {
            parts: Arc<[Placement]>,
            placement: BuildingPlacement,
            design: Arc<Design>,
        }
        static LAST: Mutex<Option<Cached>> = Mutex::new(None);
        let parts = pack.shared_parts(&self.name)?;
        let mut last = LAST.lock().expect("building design cache");
        if let Some(hit) = last
            .as_ref()
            .filter(|c| Arc::ptr_eq(&c.parts, &parts) && c.placement == self.placement)
        {
            return Ok(hit.design.clone());
        }
        let design = build()?;
        *last = Some(Cached {
            parts,
            placement: self.placement,
            design: design.clone(),
        });
        Ok(design)
    }
}

impl Design {
    fn destination(&self, plot: [i32; 2]) -> [i32; 2] {
        [plot[0] + self.door[0] / PLOT_STUDS, plot[1] + self.size[1]]
    }

    fn survey(
        &self,
        plot: [i32; 2],
        generator: terrain::Generator,
        pack: &Pack,
        biome: &str,
        limit: i32,
    ) -> Option<i32> {
        let sample = |p| {
            let s = terrain::sample(generator, p, pack);
            (s.biome == biome && s.water.is_none() && s.surface_id.is_none() && !s.sparse())
                .then_some(s.elevation)
        };
        let entrance = self.destination(plot);
        let y = sample(entrance)?;
        if y <= i32::from(generator.water.beach_height) || y + self.height > MAX_ELEVATION {
            return None;
        }
        let [w, d] = self.size;
        // Reject distant biome transitions and steep hills before the full
        // footprint scan. A flat-only template requires the final surface
        // to be level, including any uplift from the biome's peaks.
        let base = if limit == 0 {
            generator
        } else {
            generator.base_relief()
        };
        let grade = |p| terrain::sample(base, p, pack);
        let reference = grade(entrance).elevation;
        let suitable = |p| {
            let s = grade(p);
            s.biome == biome
                && s.water.is_none()
                && s.surface_id.is_none()
                && !s.sparse()
                && (s.elevation - reference).abs() <= limit
        };
        for x in [0, w / 2, w - 1] {
            for z in [0, d / 2, d - 1] {
                if !suitable([plot[0] + x, plot[1] + z]) {
                    return None;
                }
            }
        }
        for p in self.approach(plot) {
            if sample(p)?.abs_diff(y) > 4
                || pack
                    .sample_plot(biome, generator.seed, p)
                    .ok()?
                    .feature
                    .is_some()
                || terrain::transition(generator, p, pack, biome).is_some()
            {
                return None;
            }
        }
        let r = self.radius;
        plots(plot.map(|p| p - r), self.size.map(|n| n + 2 * r))
            .all(suitable)
            .then_some(y)
    }
}

impl Home<'_> {
    pub(super) fn intersects(self, chunk: [i32; 2]) -> bool {
        let start = chunk_of(self.plot);
        let end = chunk_of(std::array::from_fn(|i| self.plot[i] + (self.size()[i] - 1)));
        (0..2).all(|i| (start[i]..=end[i]).contains(&chunk[i]))
    }
}

impl World {
    /// Include potential sites even if an edit currently suppresses them.
    pub fn surveyed_footprints(&self) -> impl Iterator<Item = ([i32; 2], [i32; 2])> + '_ {
        self.sites.surveyed().map(Home::footprint)
    }

    /// Building plots whose edits can suppress an explorer destination.
    pub fn surveyed_buildings(&self) -> impl Iterator<Item = ([i32; 2], [i32; 2])> + '_ {
        self.sites.surveyed().map(|h| (h.plot, h.size()))
    }

    /// The south approach of each active, instance-limited building.
    pub fn building_destinations(&self) -> Vec<(&str, [i32; 2])> {
        self.sites
            .surveyed()
            .filter_map(|h| self.existing_home(h))
            .map(|h| (h.name, h.design.destination(h.plot)))
            .collect()
    }
}
