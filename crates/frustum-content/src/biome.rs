//! A tile is addressed in world space, but placements are relative to the preview.
//! Sampling uses only the world coordinate, seed and channel, never a stream cursor.

use crate::{Asset, Assets, BiomeSettings, Placement, Resolved, WaterSettings, MAX_PARTS};
use frustum_brick::{architecture::Piece, id::BrickId, Height, Shape};
use std::collections::{btree_map::Entry, BTreeMap};
use std::sync::OnceLock;

pub(crate) const TILE: i32 = 8;
pub const MAX_SCENERY_PLOTS: i32 = 4;
pub const MAX_BUILDING_PLOTS: i32 = 128;

/// Smallest plot rectangle enclosing the rotated, resolved template.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Footprint {
    pub size: [i32; 2],
    /// Translation in studs from the authored origin to the level site.
    pub offset: [i32; 2],
}

/// A proposed site, before the world checks terrain and reservations.
#[derive(Clone, Copy, Debug)]
pub struct Scenery<'a> {
    pub template: &'a str,
    pub formation_id: Option<&'a str>,
    pub plot: [i32; 2],
    pub footprint: Footprint,
}

impl Scenery<'_> {
    pub fn plots(self) -> impl Iterator<Item = [i32; 2]> {
        let [x, z] = self.plot;
        let [w, d] = self.footprint.size;
        (0..d).flat_map(move |v| (0..w).map(move |u| [x + u, z + v]))
    }
}

fn brick(p: &Placement) -> Result<frustum_brick::Brick, String> {
    BrickId::try_from(p.brick_id)
        .map_err(|e| e.to_string())?
        .brick()
        .map_err(|e| e.to_string())
}

// Use the rotated footprints, not the template origin. An odd spare stud
// stays on the positive side of the tile.
pub(crate) fn center(parts: &[Placement]) -> Result<[i32; 2], String> {
    let bounds = footprint(parts)?;
    if bounds.size != [1, 1] {
        return Err("template must fit an 8×8 tile".into());
    }
    Ok(bounds.offset)
}

pub(crate) fn footprint(parts: &[Placement]) -> Result<Footprint, String> {
    if parts.iter().map(|p| p.at[1]).min() != Some(0) {
        return Err("template minimum Y must be 0".into());
    }
    let mut lo = [i32::MAX; 2];
    let mut hi = [i32::MIN; 2];
    for p in parts {
        let [x, y, z] = p.at;
        if y >= 32_800 || x.unsigned_abs() > 32_800 || z.unsigned_abs() > 32_800 {
            return Err("template exceeds the grid when placed on the ground".into());
        }
        let size = Piece::new(p.at, brick(p)?).footprint();
        for (i, start) in [x, z].into_iter().enumerate() {
            lo[i] = lo[i].min(start);
            hi[i] = hi[i].max(start + size[i]);
        }
    }
    let size = std::array::from_fn(|i| (hi[i] - lo[i] + TILE - 1) / TILE);
    if size.iter().any(|&n| n > MAX_BUILDING_PLOTS) {
        return Err(format!(
            "template must fit within {MAX_BUILDING_PLOTS} plots on each axis"
        ));
    }
    let offset = std::array::from_fn(|i| (size[i] * TILE - (hi[i] - lo[i])) / 2 - lo[i]);
    Ok(Footprint { size, offset })
}

fn check_scenery(bounds: Footprint) -> Result<(), String> {
    if bounds.size.iter().any(|&n| n > MAX_SCENERY_PLOTS) {
        return Err("scenery must fit within 32×32 studs (4×4 plots)".into());
    }
    Ok(())
}

// A surface deck is one continuous contact surface. Check the actual rotated
// footprints so physics can use one box without bridging a gap.
fn surface_deck(parts: &[Placement]) -> Result<(), String> {
    let mut mask = 0u64;
    for part in parts {
        let [x, y, z] = part.at;
        let b = brick(part)?;
        let p = BrickId::try_from(part.brick_id)
            .map_err(|e| e.to_string())?
            .decode();
        let [w, d] = Piece::new(part.at, b).footprint();
        if y != 0
            || x < 0
            || z < 0
            || x + w > TILE
            || z + d > TILE
            || b.shape != Shape::Tile
            || b.height != Height::Quad
            || p.opacity != 7
            || p.transmission != 0
        {
            return Err("surface requires opaque Quad tiles within the 8×8 plot at Y=0".into());
        }
        for j in z..z + d {
            for i in x..x + w {
                let bit = 1u64 << (j * TILE + i);
                if mask & bit != 0 {
                    return Err("overlapping surface tiles".into());
                }
                mask |= bit;
            }
        }
    }
    if mask != u64::MAX {
        return Err("surface tiles must cover the full 8×8 plot".into());
    }
    Ok(())
}

/// Prepared once per registry or pack. Zones stay in asset ID order for ties.
#[derive(Debug, Default)]
pub(crate) struct Biomes {
    zones: Vec<Zone>,
    pub(crate) footprints: BTreeMap<String, Footprint>,
    surface_zones: BTreeMap<String, usize>,
    water: Option<usize>,
    climate: OnceLock<Box<[OnceLock<usize>]>>,
    pub(crate) variable_regions: bool,
}

#[derive(Debug)]
struct Zone {
    id: String,
    ground: u64,
    settings: Box<BiomeSettings>,
    color: [u8; 3],
    temperature: [i32; 2],
    moisture: [i32; 2],
    density: u8,
    scenery_chance: u8,
    building_chance: u8,
    vegetation: Vec<Choice>,
    small_scenery: Vec<Choice>,
    large_scenery: Vec<Choice>,
    buildings: Vec<Choice>,
    limited_buildings: Vec<(Choice, u16)>,
    groups: Vec<crate::FormationGroup>,
    arches: Vec<Arch>,
}

#[derive(Debug)]
struct Arch {
    index: usize,
    bounds: Footprint,
    salt: u64,
}

#[derive(Debug)]
struct Choice {
    template: String,
    footprint: Footprint,
    end: u64,
}

fn draw(pool: &[Choice], roll: u64) -> Option<&Choice> {
    let value = roll % pool.last()?.end;
    Some(&pool[pool.partition_point(|c| c.end <= value)])
}

fn pool<'a>(
    id: &str,
    entries: impl Iterator<Item = (&'a str, u16, Option<u16>)>,
) -> Result<BTreeMap<&'a str, (u64, Option<u16>)>, String> {
    let mut weights = BTreeMap::new();
    for (name, weight, limit) in entries {
        if weight == 0 {
            return Err(format!("{id}: weight for {name} must be positive"));
        }
        if limit.is_some_and(|max| !(1..=64).contains(&max)) {
            return Err(format!("{id}: maxInstances must be 1..64"));
        }
        let (total, previous) = weights.entry(name).or_insert((0, limit));
        if *previous != limit || (limit.is_some() && (*total != 0 || weight != 1)) {
            return Err(format!(
                "{id}: use a single unweighted maxInstances entry for {name}"
            ));
        }
        *total += u64::from(weight);
    }
    Ok(weights)
}

pub(crate) fn prepare(assets: &Assets, resolved: &Resolved) -> Result<Biomes, String> {
    let mut zones = Vec::new();
    let mut water_index = None;
    let mut offsets = BTreeMap::new();
    let mut decks = BTreeMap::new();
    let mut surfaces = BTreeMap::new();
    for (id, asset) in assets {
        let Asset::Biome {
            ground,
            world,
            roads,
            temperature: [cold, hot],
            moisture: [dry, wet],
            vegetation,
            scenery,
            buildings,
            density,
            scenery_chance,
            building_chance,
            ..
        } = asset
        else {
            continue;
        };
        if cold > hot || *cold < -50 || *hot > 50 {
            return Err(format!(
                "{id}: expected ordered temperature range within -50..50"
            ));
        }
        if dry > wet || *wet > 100 {
            return Err(format!(
                "{id}: expected ordered moisture range within 0..100"
            ));
        }
        for (field, chance) in [
            ("density", density),
            ("sceneryChance", scenery_chance),
            ("buildingChance", building_chance),
        ] {
            if *chance > 100 {
                return Err(format!("{id}: {field} must be 0..100"));
            }
        }
        let code = ground
            .parse::<BrickId>()
            .map_err(|e| format!("{id}: ground: {e}"))?;
        let b = code.brick().map_err(|e| format!("{id}: ground: {e}"))?;
        if (b.shape, b.height, b.studs_x, b.studs_z) != (Shape::Brick, Height::Quad, 8, 8) {
            return Err(format!("{id}: ground {ground} must be an 8×8 Quad brick"));
        }
        if let Some(roads) = roads {
            if world.water.is_some() {
                return Err(format!("{id}: roads require a land biome"));
            }
            if !(1..=100).contains(&roads.routing_cost) {
                return Err(format!("{id}: routingCost must be 1..100"));
            }
        }
        let groups = world.validate().map_err(|why| format!("{id}: {why}"))?;
        for rule in &world.particles {
            if let Some(name) = &rule.template {
                if !vegetation.iter().any(|entry| &entry.template == name) {
                    return Err(format!("{id}: unknown particle vegetation template {name}"));
                }
            }
            if rule.source == Some(crate::ParticleSource::Water) && world.water.is_none() {
                return Err(format!("{id}: water particles require a water biome"));
            }
        }
        let require_static = |name: &str| {
            if matches!(
                assets.get(name),
                Some(Asset::Template {
                    generator: Some(_),
                    ..
                })
            ) {
                return Err(format!(
                    "{id}: generated template {name} is only allowed in buildings"
                ));
            }
            Ok(())
        };
        let mut arches = Vec::new();
        for (index, f) in world.formations.iter().enumerate() {
            if let Some(name) = &f.template {
                require_static(name)?;
                let parts = resolved
                    .get(name)
                    .ok_or_else(|| format!("{id}: missing arch template {name}"))?;
                let bounds = footprint(parts).map_err(|e| format!("{id}/{name}: {e}"))?;
                check_scenery(bounds).map_err(|e| format!("{id}/{name}: {e}"))?;
                if bounds.size == [1, 1] {
                    return Err(format!("{id}: arch {name} requires a multi-plot template"));
                }
                arches.push(Arch {
                    index,
                    bounds,
                    salt: f.salt(),
                });
            }
        }
        for (key, surface) in &world.surfaces {
            // An explicit template edit can land outside its defining biome.
            // A name and each of its templates must resolve unambiguously.
            if let Some((previous, _)) = surfaces.insert(key, (surface, zones.len())) {
                if previous != surface {
                    return Err(format!("{id}: conflicting surface {key}"));
                }
            }
            for name in &surface.templates {
                require_static(name)?;
                if let Some(old) = decks.insert(name, key) {
                    if old != key {
                        return Err(format!("{id}: template {name} has multiple surfaces"));
                    }
                    continue;
                }
                let parts = resolved
                    .get(name)
                    .ok_or_else(|| format!("{id}: missing surface template {name}"))?;
                surface_deck(parts).map_err(|why| format!("{id}/{key}/{name}: {why}"))?;
            }
        }
        if let Some(water) = &world.water {
            if water_index.replace(zones.len()).is_some() {
                return Err("Only one biome may define world.water".into());
            }
            for land in [&water.beach_biome, &water.reclaimed_land] {
                if !matches!(assets.get(land), Some(Asset::Biome {world, ..}) if world.water.is_none())
                {
                    return Err(format!("{id}: expected land biome {land}"));
                }
            }
            for rule in &water.underwater {
                let name = &rule.template;
                require_static(name)?;
                let parts = resolved
                    .get(name)
                    .ok_or_else(|| format!("{id}: unknown underwater template {name}"))?;
                center(parts).map_err(|e| format!("{id}/{name}: {e}"))?;
                for part in parts.iter() {
                    let [x, y, z] = part.at;
                    let b = brick(part)?;
                    let top = y + b.height_layers();
                    let [w, d] = Piece::new(part.at, b).footprint();
                    if x < 0
                        || z < 0
                        || x + w > TILE
                        || z + d > TILE
                        || top + 2 > i32::from(rule.depth[0])
                    {
                        return Err(format!("{id}/{name}: underwater template must fit inside the plot and leave two layers of water"));
                    }
                }
            }
        }
        // Keep cumulative weights independent and ordered by template ID
        // within each pool. Repeated entries contribute to the same draw.
        enum Category {
            Vegetation,
            Scenery,
            Building,
        }
        let mut plants = Vec::<Choice>::new();
        let mut small_scenery = Vec::new();
        let mut large_scenery = Vec::new();
        let mut structures = Vec::new();
        let mut limited_buildings = Vec::new();
        fn weights(entries: &[crate::Weighted]) -> impl Iterator<Item = (&str, u16, Option<u16>)> {
            entries
                .iter()
                .map(|entry| (entry.template.as_str(), entry.weight, None))
        }
        for (category, entries) in [
            (Category::Vegetation, pool(id, weights(vegetation))?),
            (Category::Scenery, pool(id, weights(scenery))?),
            (
                Category::Building,
                pool(
                    id,
                    buildings
                        .iter()
                        .map(|b| (b.template.as_str(), b.weight, b.max_instances)),
                )?,
            ),
        ] {
            for (name, (weight, limit)) in entries {
                if !matches!(category, Category::Building) {
                    require_static(name)?;
                }
                let footprint = match offsets.entry(name) {
                    Entry::Vacant(slot) => {
                        let parts = resolved
                            .get(name)
                            .ok_or_else(|| format!("{id}: unresolved template {name}"))?;
                        *slot.insert(footprint(parts).map_err(|e| format!("{id}/{name}: {e}"))?)
                    }
                    Entry::Occupied(slot) => *slot.get(),
                };
                if matches!(category, Category::Scenery) {
                    check_scenery(footprint).map_err(|e| format!("{id}/{name}: {e}"))?;
                }
                let pool = match (&category, footprint.size) {
                    (Category::Vegetation, [1, 1]) => &mut plants,
                    (Category::Vegetation, _) => {
                        return Err(format!("{id}/{name}: vegetation must fit an 8×8 tile"))
                    }
                    (Category::Scenery, [1, 1]) => &mut small_scenery,
                    _ if world.water.is_some() => {
                        return Err(format!(
                            "{id}/{name}: buildings and large scenery require a land biome"
                        ))
                    }
                    (Category::Scenery, _) => &mut large_scenery,
                    (Category::Building, _) => {
                        if let Some(limit) = limit {
                            limited_buildings.push((
                                Choice {
                                    template: name.to_owned(),
                                    footprint,
                                    end: 0,
                                },
                                limit,
                            ));
                            continue;
                        }
                        &mut structures
                    }
                };
                pool.push(Choice {
                    template: name.to_owned(),
                    footprint,
                    end: pool.last().map_or(0, |c| c.end) + weight,
                });
            }
        }
        let mut settings = world.clone();
        settings.roads = *roads;
        zones.push(Zone {
            id: id.clone(),
            ground: code.raw(),
            settings,
            color: world.map_color.unwrap_or_else(|| {
                let [_, r, g, b] = code.decode().color.to_be_bytes();
                [r, g, b]
            }),
            temperature: [i32::from(*cold), i32::from(*hot)],
            moisture: [i32::from(*dry), i32::from(*wet)],
            density: *density,
            scenery_chance: *scenery_chance,
            building_chance: *building_chance,
            vegetation: plants,
            small_scenery,
            large_scenery,
            buildings: structures,
            limited_buildings,
            groups,
            arches,
        });
    }
    for zone in &zones {
        if let Some(c) = zone.choices().find(|c| decks.contains_key(&c.template)) {
            return Err(format!(
                "{}: surface {} cannot also be scenery",
                zone.id, c.template
            ));
        }
    }
    let surface_zones = surfaces
        .into_iter()
        .map(|(name, (_, zone))| (name.clone(), zone))
        .collect();
    let variable_regions = zones.iter().any(|z| {
        z.settings.water.is_none()
            && (z.settings.region_size != 100 || z.settings.transition_width > 22)
    });
    Ok(Biomes {
        // Reuse measured bounds when sizing building cells and validating
        // entrances. Some designs contain tens of thousands of parts.
        footprints: offsets
            .into_iter()
            .map(|(id, bounds)| (id.to_owned(), bounds))
            .collect(),
        surface_zones,
        water: water_index,
        variable_regions,
        climate: OnceLock::new(),
        zones,
    })
}

// SplitMix64's finalizer on a coordinate-specific counter. Explicit wrapping
// and integer interpolation keep the same map on every target.
fn sample(seed: u32, x: i64, z: i64, channel: u64) -> u64 {
    let mut n = u64::from(seed)
        .wrapping_add((x as u64).wrapping_mul(0x9e3779b97f4a7c15))
        .wrapping_add((z as u64).wrapping_mul(0xd1b54a32d192ed03))
        .wrapping_add(channel.wrapping_mul(0x94d049bb133111eb));
    n = (n ^ (n >> 30)).wrapping_mul(0xbf58476d1ce4e5b9);
    n = (n ^ (n >> 27)).wrapping_mul(0x94d049bb133111eb);
    n ^ (n >> 31)
}

fn field(seed: u32, x: i64, z: i64, channel: u64) -> i32 {
    const STEP: i64 = 6;
    let [u, v] = [x, z].map(|p| p.div_euclid(STEP));
    let [dx, dz] = [x, z].map(|p| p.rem_euclid(STEP));
    let corner = |a, b| (sample(seed, a, b, channel) % 101) as i64;
    let row = |b| (STEP - dx) * corner(u, b) + dx * corner(u + 1, b);
    let sum = (STEP - dz) * row(v) + dz * row(v + 1);
    ((sum + STEP * STEP / 2) / (STEP * STEP)) as i32
}

// Prefer a containing rectangle. In gaps, use the distance to the nearest
// edge. Break ties by priority, distance to the centre and sorted asset ID.
fn distance(value: i32, [min, max]: [i32; 2]) -> (i32, i32) {
    (
        (value - value.clamp(min, max)).pow(2),
        (2 * value - min - max).pow(2),
    )
}

impl Zone {
    fn score(&self, t: i32, m: i32) -> (i32, std::cmp::Reverse<i16>, i32) {
        let (dt, ct) = distance(t, self.temperature);
        let (dm, cm) = distance(m, self.moisture);
        (dt + dm, std::cmp::Reverse(self.settings.priority), ct + cm)
    }

    fn choices(&self) -> impl Iterator<Item = &Choice> {
        self.vegetation
            .iter()
            .chain(&self.small_scenery)
            .chain(&self.large_scenery)
            .chain(&self.buildings)
            .chain(self.limited_buildings.iter().map(|(c, _)| c))
    }

    fn choose(&self, seed: u32, x: i64, z: i64) -> Option<&Choice> {
        // A rock wins a tie with a plant. A missed scenery draw never
        // changes which plant is selected, or vice versa.
        if !self.small_scenery.is_empty()
            && sample(seed, x, z, 5) % 100 < u64::from(self.scenery_chance)
        {
            return draw(&self.small_scenery, sample(seed, x, z, 6));
        }
        if self.vegetation.is_empty() || sample(seed, x, z, 3) % 100 >= u64::from(self.density) {
            return None;
        }
        draw(&self.vegetation, sample(seed, x, z, 4))
    }

    // A formation has its own grid independent of ordinary vegetation density.
    // Jitter the complete rectangle within the cell, including on negative axes.
    fn arch_at(&self, arch: &Arch, seed: u32, p: [i32; 2], percent: u16) -> Option<Scenery<'_>> {
        let f = &self.settings.formations[arch.index];
        // Even at half scale a cell fits the entire unscaled arch (at most 4 plots).
        let spacing = (i64::from(f.spacing.unwrap()) * i64::from(percent) + 50) / 100;
        let [a, b] = p.map(|x| i64::from(x).div_euclid(spacing));
        let chance = self.settings.formation_chance;
        if chance < 100 && sample(seed, a, b, !arch.salt) % 100 >= u64::from(chance) {
            return None;
        }
        let key = sample(seed, a, b, arch.salt);
        let mut plot = [0; 2];
        for (i, cell) in [a, b].into_iter().enumerate() {
            let width = i64::from(arch.bounds.size[i]);
            let delta = (key >> (i * 32)) % (spacing + 1 - width) as u64;
            let x = cell * spacing + delta as i64;
            if !(x..x + width).contains(&i64::from(p[i])) || x + width - 1 > i64::from(i32::MAX) {
                return None;
            }
            plot[i] = x.try_into().ok()?;
        }
        Some(Scenery {
            template: f.template.as_deref().unwrap(),
            formation_id: Some(f.id()),
            plot,
            footprint: arch.bounds,
        })
    }

    fn scenery_at(&self, seed: u32, p: [i32; 2], percent: u16) -> Option<Scenery<'_>> {
        // Earlier arch reservations win over later proposals and weighted
        // scenery. Reject the entire intersecting site from every plot.
        let mut prior = self.arches.as_slice();
        let mut selected = None;
        for (i, arch) in self.arches.iter().enumerate() {
            if let Some(site) = self.arch_at(arch, seed, p, percent) {
                prior = &self.arches[..i];
                selected = Some(site);
                break;
            }
        }
        let site = selected.or_else(|| self.weighted_scenery(seed, p))?;
        if prior.iter().any(|a| {
            site.plots()
                .any(|q| self.arch_at(a, seed, q, percent).is_some())
        }) {
            return None;
        }
        Some(site)
    }

    // One candidate per disjoint cell. Five is coprime to the chunk width,
    // so sites can span either seam without needing a neighbour's state.
    // Keep the small-template draws independent of additions to this pool.
    fn weighted_scenery(&self, seed: u32, p: [i32; 2]) -> Option<Scenery<'_>> {
        const CELL: i64 = MAX_SCENERY_PLOTS as i64 + 1;
        if self.large_scenery.is_empty() {
            return None;
        }
        let [x, z] = p.map(|v| i64::from(v).div_euclid(CELL));
        if sample(seed, x, z, 38) % 100 >= u64::from(self.scenery_chance) {
            return None;
        }
        let c = draw(&self.large_scenery, sample(seed, x, z, 39))?;
        let mut plot = [0; 2];
        for (i, cell) in [x, z].into_iter().enumerate() {
            let n = i64::from(c.footprint.size[i]);
            let range = (CELL + 1 - n) as u64;
            let start = cell * CELL + (sample(seed, x, z, 40 + i as u64) % range) as i64;
            if !(start..start + n).contains(&i64::from(p[i])) || start + n - 1 > i64::from(i32::MAX)
            {
                return None;
            }
            plot[i] = start.try_into().ok()?;
        }
        Some(Scenery {
            template: &c.template,
            formation_id: None,
            plot,
            footprint: c.footprint,
        })
    }
}

/// A reusable, centered template on one 8 × 8 stud plot.
#[derive(Clone, Copy, Debug)]
pub struct Feature<'a> {
    pub id: &'a str,
    pub parts: &'a [Placement],
    pub offset: [i32; 2],
}

/// Ground design and optional template selected at a world coordinate.
#[derive(Clone, Copy, Debug)]
pub struct Sample<'a> {
    pub ground: u64,
    pub feature: Option<Feature<'a>>,
}

impl Biomes {
    pub(crate) fn surface(&self, id: &str) -> Option<&crate::SurfaceSettings> {
        self.zones[*self.surface_zones.get(id)?]
            .settings
            .surfaces
            .get(id)
    }

    pub(crate) fn surfaces(&self) -> impl Iterator<Item = (&str, &crate::SurfaceSettings)> {
        self.surface_zones
            .iter()
            .map(|(id, &z)| (id.as_str(), &self.zones[z].settings.surfaces[id]))
    }

    pub(crate) fn iter(&self) -> impl Iterator<Item = (&str, &BiomeSettings)> {
        self.zones
            .iter()
            .map(|z| (z.id.as_str(), z.settings.as_ref()))
    }

    pub(crate) fn groups(&self, id: &str) -> &[crate::FormationGroup] {
        self.named(id).map_or(&[], |z| z.groups.as_slice())
    }

    pub(crate) fn settings(&self, id: &str) -> Option<&BiomeSettings> {
        self.named(id).ok().map(|z| z.settings.as_ref())
    }

    pub(crate) fn color(&self, id: &str) -> Option<[u8; 3]> {
        self.named(id).ok().map(|z| z.color)
    }

    pub(crate) fn water(&self) -> Option<(&str, &WaterSettings)> {
        let zone = &self.zones[self.water?];
        Some((&zone.id, zone.settings.water.as_deref()?))
    }

    pub(crate) fn land(&self, temperature: i16, moisture: u8) -> Option<(&str, &BiomeSettings)> {
        let t = i32::from(temperature.clamp(-50, 50));
        let m = i32::from(moisture.min(100));
        let climate = self
            .climate
            .get_or_init(|| (0..101 * 101).map(|_| OnceLock::new()).collect());
        let slot = &climate[((t + 50) * 101 + m) as usize];
        let index = slot.get_or_init(|| {
            self.zones
                .iter()
                .enumerate()
                .filter(|(_, z)| z.settings.water.is_none())
                .min_by_key(|(_, z)| z.score(t, m))
                .map_or(usize::MAX, |(i, _)| i)
        });
        let z = self.zones.get(*index)?;
        Some((&z.id, &z.settings))
    }

    pub(crate) fn building_chance(&self, id: &str) -> u8 {
        self.named(id).map_or(0, |zone| zone.building_chance)
    }

    pub(crate) fn building(&self, id: &str, roll: u64) -> Option<&str> {
        draw(&self.named(id).ok()?.buildings, roll).map(|c| c.template.as_str())
    }

    pub(crate) fn building_templates(&self) -> impl Iterator<Item = &str> {
        self.repeating_building_templates()
            .chain(self.limited_buildings().map(|(_, template, _)| template))
    }

    pub(crate) fn limited_buildings(&self) -> impl Iterator<Item = (&str, &str, u16)> {
        self.zones.iter().flat_map(|z| {
            z.limited_buildings
                .iter()
                .map(|(c, max)| (z.id.as_str(), c.template.as_str(), *max))
        })
    }

    pub(crate) fn repeating_building_templates(&self) -> impl Iterator<Item = &str> {
        self.zones
            .iter()
            .flat_map(|z| &z.buildings)
            .map(|c| c.template.as_str())
    }

    fn named(&self, id: &str) -> Result<&Zone, String> {
        self.zones
            .binary_search_by(|zone| zone.id.as_str().cmp(id))
            .map(|i| &self.zones[i])
            .map_err(|_| format!("unknown biome {id}"))
    }

    pub(crate) fn closest<'a>(
        &self,
        candidates: &[&'a str],
        temperature: i16,
        moisture: u8,
    ) -> Option<&'a str> {
        let t = i32::from(temperature.clamp(-50, 50));
        let m = i32::from(moisture.min(100));
        candidates
            .iter()
            .filter_map(|&id| self.named(id).ok().map(|z| (z.score(t, m), id)))
            .min()
            .map(|(_, id)| id)
    }

    pub(crate) fn templates(&self, id: &str) -> Result<impl Iterator<Item = &str>, String> {
        let zone = self.named(id)?;
        let decks = zone
            .settings
            .surfaces
            .values()
            .flat_map(|surface| surface.templates.iter());
        Ok(zone
            .choices()
            .map(|c| c.template.as_str())
            .chain(
                zone.settings
                    .formations
                    .iter()
                    .filter_map(|f| f.template.as_deref()),
            )
            .chain(decks.map(String::as_str)))
    }

    pub(crate) fn scenery_at(
        &self,
        id: &str,
        seed: u32,
        p: [i32; 2],
        percent: u16,
    ) -> Option<Scenery<'_>> {
        self.named(id).ok()?.scenery_at(seed, p, percent)
    }

    pub(crate) fn sample_plot<'a>(
        &'a self,
        resolved: &'a Resolved,
        id: &str,
        seed: u32,
        coord: [i32; 2],
    ) -> Result<Sample<'a>, String> {
        let zone = self.named(id)?;
        let [x, z] = coord.map(i64::from);
        let feature = zone.choose(seed, x, z).map(|c| Feature {
            id: &c.template,
            parts: &resolved[&c.template],
            offset: c.footprint.offset,
        });
        Ok(Sample {
            ground: zone.ground,
            feature,
        })
    }
}

pub(crate) fn generate(
    biomes: &Biomes,
    resolved: &Resolved,
    biome: Option<&str>,
    seed: u32,
    origin: [i32; 2],
    size: [u8; 2],
) -> Result<Vec<Placement>, String> {
    if !size.iter().all(|n| (1..=16).contains(n)) {
        return Err("region width and depth must be 1..16 tiles".into());
    }
    let zones = &biomes.zones;
    let fixed = match biome {
        Some(id) => Some(biomes.named(id)?),
        None if zones.is_empty() => return Err("no biomes defined".into()),
        None if zones.len() == 1 => zones.first(),
        None => None,
    };
    let zone_at = |x, z| {
        fixed.unwrap_or_else(|| {
            let t = field(seed, x, z, 1) - 50;
            let m = field(seed, x, z, 2);
            zones.iter().min_by_key(|zone| zone.score(t, m)).unwrap()
        })
    };
    let mut out = Vec::with_capacity(usize::from(size[0]) * usize::from(size[1]));
    for dz in 0..i32::from(size[1]) {
        for dx in 0..i32::from(size[0]) {
            let x = i64::from(origin[0]) + i64::from(dx);
            let z = i64::from(origin[1]) + i64::from(dz);
            let zone = zone_at(x, z);
            let tile = format!("tile/{x}/{z}");
            let [u, v] = [dx * TILE, dz * TILE];
            if out.len() == MAX_PARTS {
                return Err(format!("region exceeds {MAX_PARTS} parts"));
            }
            out.push(Placement {
                swing: 0,
                key: format!("{tile}/ground"),
                brick_id: zone.ground,
                at: [u, 0, v],
            });
            // A flat preview has no neighbouring chunks to supply missing
            // supports. Only include a site when the entire pad is in view.
            let site = i32::try_from(x)
                .ok()
                .zip(i32::try_from(z).ok())
                .and_then(|(x, z)| zone.scenery_at(seed, [x, z], 100))
                .filter(|s| {
                    s.plots().all(|p| {
                        (0..2).all(|i| {
                            p[i] >= origin[i] && p[i].abs_diff(origin[i]) < u32::from(size[i])
                        }) && zone_at(i64::from(p[0]), i64::from(p[1])).id == zone.id
                    })
                });
            let choice = match site {
                Some(s) if s.plot.map(i64::from) == [x, z] => Some((s.template, s.footprint)),
                Some(_) => None,
                None => zone
                    .choose(seed, x, z)
                    .map(|c| (c.template.as_str(), c.footprint)),
            };
            if let Some((name, bounds)) = choice {
                let parts = &resolved[name];
                if parts.len() > MAX_PARTS - out.len() {
                    return Err(format!("region exceeds {MAX_PARTS} parts"));
                }
                let [sx, sz] = bounds.offset;
                out.extend(parts.iter().map(|p| Placement {
                    swing: 0,
                    key: format!("{tile}/{name}/{}", p.key),
                    at: [u + sx + p.at[0], 1 + p.at[1], v + sz + p.at[2]],
                    brick_id: p.brick_id,
                }));
            }
        }
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use crate::{Asset, Pack, Registry};

    fn assets() -> Vec<Asset> {
        serde_json::from_str(
            r#"[
          {"kind":"template","id":"reed","version":1,"parts":[
            {"key":"stem","brickId":"0x1730000362498060","at":[-17,0,9],"direction":1}
          ]},
          {"kind":"template","id":"tower","version":1,"parts":[
            {"key":"base","brickId":"0x1730000362498060","at":[0,0,0]},
            {"key":"cap","brickId":"0x1730000362498060","at":[0,4,0]}
          ]},
          {"kind":"biome","id":"cold","version":1,"ground":"0x17300003FFFF84E7",
           "temperature":[-50,-20],"moisture":[0,100],"density":0},
          {"kind":"biome","id":"warm","version":1,"ground":"0x17300000000084E7",
           "temperature":[20,50],"moisture":[0,100],"density":70,
           "vegetation":[{"template":"reed","weight":3},{"template":"tower","weight":1}]}
        ]"#,
        )
        .unwrap()
    }

    #[test]
    fn climate_gaps_and_weighted_features_have_stable_world_keys() {
        let reg = Registry::new(assets()).unwrap();
        // Both samples lie in the gap between the temperature ranges.
        let cold = reg.preview(None, 42, [-6, 0], [1, 1]).unwrap();
        assert_eq!(cold.len(), 1);
        assert_eq!(cold[0].brick_id, 0x1730_0003_FFFF_84E7);
        let warm = reg.preview(None, 42, [0, 0], [1, 1]).unwrap();
        assert_eq!(warm[0].key, "tile/0/0/ground");
        assert_eq!(warm[1].key, "tile/0/0/reed/stem");
        assert_eq!(warm[1].at, [2, 1, 3]); // rotated 1×4 at a signed offset
        let house = reg.preview(Some("warm"), 42, [1, 1], [1, 1]).unwrap();
        assert_eq!(house[1].at, [3, 1, 2]);
        assert_eq!(house[2].key, "tile/1/1/tower/cap");
        assert_eq!(house[2].at, [3, 5, 2]);
    }

    #[test]
    fn signed_subregions_match_across_input_orders_and_runtime_pack() {
        let mut defs = assets();
        let reg = Registry::new(defs.clone()).unwrap();
        let whole = reg.preview(None, 42, [-8, -8], [16, 16]).unwrap();
        assert_ne!(whole, reg.preview(None, 43, [-8, -8], [16, 16]).unwrap());
        let Asset::Biome { vegetation, .. } = defs.last_mut().unwrap() else {
            unreachable!()
        };
        // Split a weight across entries and reverse the catalogue order.
        vegetation[0].weight = 2;
        let mut extra = vegetation[0].clone();
        extra.weight = 1;
        vegetation.push(extra);
        defs.reverse();
        let pack = Pack::from_bytes(&Registry::new(defs).unwrap().compile().unwrap()).unwrap();
        let clipped = pack.preview(None, 42, [-3, -2], [7, 6]).unwrap();
        let expected: Vec<_> = whole
            .into_iter()
            .filter_map(|mut p| {
                p.at[0] -= 5 * 8;
                p.at[2] -= 6 * 8;
                ((0..7 * 8).contains(&p.at[0]) && (0..6 * 8).contains(&p.at[2])).then_some(p)
            })
            .collect();
        assert_eq!(clipped, expected);
    }

    #[test]
    fn explicit_biomes_and_density_extremes() {
        let mut defs = assets();
        if let Asset::Biome { density, .. } = defs.last_mut().unwrap() {
            *density = 100
        }
        let reg = Registry::new(defs).unwrap();
        let origin = [i32::MAX, i32::MIN];
        let full = reg.preview(Some("warm"), 0, origin, [2, 3]).unwrap();
        assert_eq!(full.iter().filter(|p| p.at[1] == 1).count(), 6);
        let bare = reg.preview(Some("cold"), 0, origin, [2, 3]).unwrap();
        assert_eq!(bare.len(), 6);
        assert_eq!(bare[5].at, [8, 0, 16]);
        assert_eq!(bare[5].key, "tile/2147483648/-2147483646/ground");
        assert!(reg.preview(Some("reed"), 0, origin, [1, 1]).is_err());
        for size in [[0, 2], [2, 17]] {
            assert!(reg.preview(None, 0, origin, size).is_err());
        }
    }

    #[test]
    fn building_weights_and_scenery_rolls_are_independent_of_vegetation() {
        use serde_json::json;
        let registry = |density, chance| {
            let mut defs = assets();
            let mut warm = serde_json::to_value(defs.pop().unwrap()).unwrap();
            warm["density"] = json!(density);
            warm["vegetation"] = json!([{"template":"reed","weight":1}]);
            warm["sceneryChance"] = json!(chance);
            warm["scenery"] = json!([{"template":"tower","weight":1}]);
            warm["buildingChance"] = json!(83);
            warm["buildings"] = json!([
                {"template":"tower","weight":2},
                {"template":"reed","weight":1},
                {"template":"tower","weight":1}
            ]);
            defs.push(serde_json::from_value(warm).unwrap());
            Registry::new(defs).unwrap()
        };
        let forest = registry(100, 50);
        let bare = registry(0, 50);
        let disabled = registry(0, 0);
        for reg in [&forest, &bare, &disabled] {
            assert_eq!(reg.biomes.building_chance("warm"), 83);
            assert_eq!(reg.biomes.building_chance("cold"), 0);
            assert_eq!(reg.biomes.building("cold", 0), None);
            for roll in 0..8 {
                let expected = if roll % 4 == 0 { "reed" } else { "tower" };
                assert_eq!(reg.biomes.building("warm", roll), Some(expected));
            }
        }
        let snapshot = |reg: &Registry| {
            let pack = Pack::from_bytes(&reg.compile().unwrap()).unwrap();
            (-16..16)
                .map(|x| {
                    pack.sample_plot("warm", 42, [x, 0])
                        .unwrap()
                        .feature
                        .map(|f| f.id.to_owned())
                })
                .collect::<Vec<_>>()
        };
        let populated = snapshot(&forest);
        let sparse = snapshot(&bare);
        assert!(snapshot(&disabled).iter().all(Option::is_none));
        assert!(sparse.iter().any(Option::is_some));
        assert!(sparse.iter().any(Option::is_none));
        for (plant, rock) in populated.iter().zip(&sparse) {
            assert_eq!(
                plant.as_deref(),
                Some(if rock.is_some() { "tower" } else { "reed" })
            );
        }
    }

    #[test]
    fn generators_are_reserved_for_buildings() {
        use serde_json::json;
        let mut defs = assets();
        let warm = serde_json::to_value(defs.pop().unwrap()).unwrap();
        defs.push(
            serde_json::from_value(json!({
                "kind":"template", "id":"inn", "version":1,
                "generator":{"type":"house","palette":"classic","doorDesigns":[2]}
            }))
            .unwrap(),
        );
        for category in ["vegetation", "scenery", "buildings"] {
            let mut biome = warm.clone();
            biome[category] = json!([{"template":"inn","weight":1}]);
            let asset = serde_json::from_value(biome).unwrap();
            let result = Registry::new(defs.iter().cloned().chain([asset]));
            if category == "buildings" {
                result.unwrap();
            } else {
                assert!(result.unwrap_err().contains("only allowed in buildings"));
            }
        }
    }

    #[test]
    fn only_biome_matches_override_and_empty_catalogues_report_errors() {
        let mut defs = assets();
        defs.retain(|a| a.id() != "cold");
        let reg = Registry::new(defs).unwrap();
        let sample = |id| reg.preview(id, 17, [-5, 6], [4, 3]).unwrap();
        assert_eq!(sample(None), sample(Some("warm")));
        let empty = Registry::default();
        for id in [None, Some("absent")] {
            assert!(empty.preview(id, 0, [0; 2], [1; 2]).is_err());
        }
    }

    #[test]
    fn invalid_biomes_and_oversized_features_are_rejected_before_sampling() {
        use serde_json::json;
        for (field, invalid) in [
            ("temperature", json!([21, 20])),
            ("temperature", json!([-51, 30])),
            ("moisture", json!([0, 101])),
            ("moisture", json!([50, 49])),
            ("density", json!(101)),
            ("buildingChance", json!(101)),
            ("sceneryChance", json!(101)),
            ("ground", json!("grass")),
            ("ground", json!("0x1730000362498060")),
            ("ground", json!("0x27300003FFFF84E7")),
            ("vegetation", json!([{"template":"reed","weight":0}])),
            ("scenery", json!([{"template":"reed","weight":0}])),
            ("buildings", json!([{"template":"tower","weight":0}])),
            ("buildings", json!([{"template":"grass","weight":1}])),
        ] {
            let mut defs = assets();
            let mut warm = serde_json::to_value(defs.pop().unwrap()).unwrap();
            warm[field] = invalid;
            defs.push(serde_json::from_value(warm).unwrap());
            assert!(Registry::new(defs).is_err(), "{field}");
        }
        for at in [[0, 1, 0], [32, 0, 0], [0, -1, 0]] {
            let mut defs = assets();
            if let Asset::Template { parts, .. } = &mut defs[1] {
                parts[0].at = at
            }
            assert!(Registry::new(defs).is_err());
        }
    }

    #[test]
    fn part_limit_counts_repeated_templates() {
        let mut defs = assets();
        if let Asset::Template { parts, .. } = &mut defs[0] {
            let base = parts.pop().unwrap();
            for i in 0..400 {
                parts.push(crate::Reference {
                    key: format!("layer{i}"),
                    at: [0, i * 4, 0],
                    ..base.clone()
                });
            }
        }
        if let Asset::Biome {
            density,
            vegetation,
            ..
        } = defs.last_mut().unwrap()
        {
            *density = 100;
            vegetation.truncate(1);
        }
        let reg = Registry::new(defs).unwrap();
        let err = reg.preview(Some("warm"), 0, [0, 0], [16, 16]).unwrap_err();
        assert!(err.contains("100000"));
    }
}
