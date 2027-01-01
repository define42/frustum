//! Independent inland lakes. Survey a complete footprint before changing any
//! plot, including the dry approach and every block of the retaining bank.
use super::{formations, sample, CaveSites, Site, Surface};
use crate::{absolute_y, Span, World};
use frustum_content::FormationKind::Lake;
use std::sync::Mutex;

#[derive(Debug)]
struct Survey {
    center: [i64; 2],
    biome: Box<str>,
    accepted: bool,
}

#[derive(Debug)]
pub(super) struct LakeSites([Mutex<Option<Survey>>; 128]);

impl LakeSites {
    pub(super) fn new() -> Self {
        Self(std::array::from_fn(|_| Mutex::new(None)))
    }

    pub(super) fn apply<'a>(
        &self,
        world: &'a World,
        caves: &CaveSites,
        landmark: Option<crate::landmark::Site>,
        plot: [i32; 2],
        surface: &mut Surface<&'a str>,
    ) {
        if surface.water.is_some() || surface.formation.is_some() {
            return;
        }
        let biome = surface.biome;
        let forms = &world.pack.biome(biome).unwrap().formations;
        let Some(group) = world
            .pack
            .formation_groups(biome)
            .iter()
            .find(|g| forms[g.root].kind == Lake)
        else {
            return;
        };
        let site = Site::new(world.generator, plot);
        let Some(cell) = formations::cell(&site, forms, group) else {
            return;
        };
        let f = &forms[group.root];
        let r = site.scales.formation_scale.length(f.radius.unwrap()).max(4);
        let [u, v] = cell.local;
        let flooded = f
            .cave
            .as_ref()
            .is_some_and(|c| (cell.key >> 24) % 100 < u64::from(c.flooded_percent));
        let steps = if flooded { 0 } else { f.lake_steps() };
        let start = -r - 2 - steps;
        let in_site = |x: i64, z: i64| {
            x * x + z * z <= (r + 2) * (r + 2)
                || (steps > 0 && (start..=-r - 1).contains(&x) && z.abs() <= 1)
        };
        if !in_site(u, v) {
            return;
        }
        let center = std::array::from_fn(|i| i64::from(plot[i]) - cell.offset[i]);
        let [dx, dz] = cell.direction;
        let at = |x: i64, z: i64| {
            Some([
                i32::try_from(center[0] + x * dx - z * dz).ok()?,
                i32::try_from(center[1] + x * dz + z * dx).ok()?,
            ])
        };
        // One lake profile per biome. All samples of a site share its
        // seed, orientation, dimensions and level, even across chunk seams.
        let slot = &self.0[cell.key as usize % self.0.len()];
        let cached = slot
            .lock()
            .unwrap()
            .as_ref()
            .filter(|s| s.center == center && &*s.biome == biome)
            .map(|s| s.accepted);
        let accepted = cached.unwrap_or_else(|| {
            let inspect = |p| {
                if landmark.is_some_and(|l| l.index(p).is_some()) {
                    return false;
                }
                let mut base = sample(world.generator, p, &world.pack);
                if base.biome != biome || base.water.is_some() || base.formation.is_some() {
                    return false;
                }
                let [coast, lake, bank] = Site::new(world.generator, p).margins();
                if coast < 90 || lake < 105 || bank < 75 {
                    return false;
                }
                // Standalone caves take priority. Their surveys only use base terrain.
                caves.apply(world, p, &mut base);
                base.formation.is_none()
            };
            let accepted = (start..=r + 2).all(|x| {
                let half = if x < -r - 2 { 1 } else { r + 2 };
                (-half..=half).all(|z| !in_site(x, z) || at(x, z).is_some_and(inspect))
            });
            *slot.lock().unwrap() = Some(Survey {
                center,
                biome: biome.into(),
                accepted,
            });
            accepted
        });
        if !accepted {
            return;
        }

        let low = f.min_elevation.unwrap();
        let range = f.max_elevation.unwrap() - low + 1;
        let level = low + ((cell.key >> 40) % range as u64) as i32;
        let depth = i32::from(f.max_depth.unwrap());
        let d2 = u * u + v * v;
        surface.formation = Some(Lake);
        surface.formation_id = Some(f.id());
        // A dry lip and a shallow shelf allow a swimmer to climb out.
        surface.elevation = level + 3;
        if d2 < r * r {
            let bed_depth = if d2 >= (r - 1) * (r - 1) {
                depth.min(3)
            } else {
                (depth * (r * r - d2) as i32 / (r * r) as i32).max(1)
            };
            surface.elevation = level - bed_depth;
            surface.water = Some("lake");
            surface.lake_level = Some(level);
        }
        let Some(cave) = &f.cave else { return };
        let ceiling = level - depth - i32::from(cave.min_rock_thickness);
        let floor = ceiling - i32::from(cave.height);
        let entry = if flooded { -r / 2 } else { start };
        surface.cave_entrance = at(entry, 0);
        if flooded && u == entry && v == 0 {
            // One continuous shaft, with no solid or internal water cap.
            surface.elevation = floor;
            return;
        }
        if !flooded && v == 0 && u <= -r - 2 {
            surface.elevation -= (level + 3 - floor) * (u - start) as i32 / steps as i32;
            return;
        }
        let tunnel = (entry..=0).contains(&u) && v == 0;
        let chamber = (-1..=r / 2).contains(&u) && v.abs() <= 1;
        if !tunnel && !chamber {
            return;
        }
        let pool = if !flooded && u >= 1 {
            i32::from(cave.underground_lake_depth)
        } else {
            0
        };
        let gap = Span {
            bottom: absolute_y(floor - pool).unwrap(),
            top: absolute_y(ceiling).unwrap(),
        };
        surface.cavity = Some(gap);
        surface.cave_water = if flooded {
            Some(gap)
        } else if pool > 0 {
            Some(Span {
                bottom: gap.bottom,
                top: absolute_y(floor).unwrap(),
            })
        } else {
            None
        };
    }
}
