//! Survey each seeded entrance and its entire passage before carving it.
use super::{formations, sample, Site, Surface};
use crate::{absolute_y, Span, World, MAX_ELEVATION};
use frustum_content::FormationKind::Cave;
use std::sync::Mutex;

#[derive(Debug)]
struct Survey {
    entrance: [i64; 2],
    direction: [i64; 2],
    biome: Box<str>,
    landing: Option<i32>,
}

/// Cache accepted and rejected candidates. The cache belongs to one seed,
/// scale and pack, and never depends on which edits a client receives.
#[derive(Debug)]
pub(crate) struct CaveSites {
    surveys: [Mutex<Option<Survey>>; 64],
    lakes: Option<Box<super::lakes::LakeSites>>,
    // Keep the seed's reserved footprint while restoring edits and even
    // when an imported world skips the landmark.
    landmark: Option<crate::landmark::Site>,
}

impl CaveSites {
    pub(crate) fn new(landmark: Option<crate::landmark::Site>, lakes: bool) -> Self {
        Self {
            surveys: std::array::from_fn(|_| Mutex::new(None)),
            landmark,
            lakes: lakes.then(|| Box::new(super::lakes::LakeSites::new())),
        }
    }

    pub(super) fn apply<'a>(
        &self,
        world: &'a World,
        plot: [i32; 2],
        surface: &mut Surface<&'a str>,
    ) {
        if surface.water.is_some() || surface.formation.is_some() {
            return;
        }
        let forms = &world.pack.biome(surface.biome).unwrap().formations;
        let Some(group) = world
            .pack
            .formation_groups(surface.biome)
            .iter()
            .find(|group| forms[group.root].kind == Cave)
        else {
            return;
        };
        let site = Site::new(world.generator, plot);
        let Some(cell) = formations::cell(&site, forms, group) else {
            return;
        };
        let f = &forms[group.root];
        let [length, width] = f.cave_size(|n| site.scales.formation_scale.length(n));
        let [u, v] = cell.local;
        let row = u + length / 2;
        let col = v + width / 2;
        if !(-1..length).contains(&row) || !(0..width).contains(&col) {
            return;
        }
        let direction = cell.direction;
        let side = [-direction[1], direction[0]];
        let entrance =
            std::array::from_fn(|i| i64::from(plot[i]) - row * direction[i] - v * side[i]);
        let at = |r: i64, c: i64| {
            let [Ok(x), Ok(z)] = std::array::from_fn(|i| {
                i32::try_from(entrance[i] + r * direction[i] + c * side[i])
            }) else {
                return None;
            };
            Some([x, z])
        };
        let biome = surface.biome;
        let depth = i32::from(f.depth.unwrap());
        let clearance = i32::from(f.height.unwrap());
        let steps = f.cave_steps();
        let slot = &self.surveys[cell.key as usize % self.surveys.len()];
        let cached = slot
            .lock()
            .unwrap()
            .as_ref()
            .filter(|s| s.entrance == entrance && s.direction == direction && &*s.biome == biome)
            .map(|s| s.landing);
        let landing = cached.unwrap_or_else(|| {
            let survey = || {
                let inspect = |r, c| {
                    let p = at(r, c)?;
                    if self.landmark.is_some_and(|site| site.index(p).is_some()) {
                        return None;
                    }
                    let base = sample(world.generator, p, &world.pack);
                    if base.biome != biome || base.water.is_some() || base.formation.is_some() {
                        return None;
                    }
                    let [coast, lake, bank] = Site::new(world.generator, p).margins();
                    (coast >= 90 && lake >= 105 && bank >= 75).then_some(base.elevation)
                };
                let landing = inspect(0, 0)?;
                let roof = landing - depth + clearance + 3;
                if landing - depth < crate::MIN_ELEVATION || roof > MAX_ELEVATION {
                    return None;
                }
                for c in -width / 2..width - width / 2 {
                    if inspect(-1, c)?.abs_diff(landing) > 5 {
                        return None;
                    }
                    for r in 0..length {
                        inspect(r, c)?;
                    }
                }
                Some(landing)
            };
            let landing = survey();
            *slot.lock().unwrap() = Some(Survey {
                entrance,
                direction,
                biome: biome.into(),
                landing,
            });
            landing
        });
        let Some(landing) = landing else { return };
        surface.formation = Some(Cave);
        surface.formation_id = Some(f.id());
        surface.cave_entrance = at(0, 0);
        // The plot before the landing keeps its natural grade. Mark it as
        // part of the site so vegetation and house surveys leave access clear.
        if row < 0 {
            return;
        }
        if row <= steps {
            surface.elevation = landing - depth * row as i32 / steps as i32;
        } else {
            let floor = landing - depth;
            let roof = floor + clearance;
            surface.cavity = Some(Span {
                bottom: absolute_y(floor).unwrap(),
                top: absolute_y(roof).unwrap(),
            });
            surface.elevation = surface.elevation.max(roof + 3);
        }
    }
}

impl World {
    /// Generated land and water before player edits, buildings or grading.
    pub(crate) fn generated_surface(&self, plot: [i32; 2]) -> Surface<&str> {
        let mut surface = sample(self.generator, plot, &self.pack);
        if let Some(sites) = &self.caves {
            sites.apply(self, plot, &mut surface);
            if let Some(lakes) = &sites.lakes {
                lakes.apply(self, sites, sites.landmark, plot, &mut surface);
            }
        }
        surface
    }
}
