//! Generate signed 64 × 64 stud chunks from a content pack and a seed.
//! No generated chunk is retained by the world. Consumers choose their cache size.
#![deny(unsafe_code)]

mod action;
mod avatar;
mod brick_page;
mod building_parts;
#[cfg(any(test, target_arch = "wasm32"))]
mod controls;
mod door;
mod flow;
mod grid;
mod homestead;
mod landscape;
pub mod live;
mod mining;
mod physics;
mod plates;
#[cfg(any(test, target_arch = "wasm32"))]
mod prediction;
mod roads;
mod scale;
mod scenery;
mod section;
mod section_edit;
mod settlement;
mod shore_layers;
mod smoothing;
mod studs;
mod template_building;
mod terrain;
mod volume;
#[cfg(target_arch = "wasm32")]
mod wasm;
mod water;
mod world_brick;
#[cfg(not(target_arch = "wasm32"))]
pub use flow::WaterSimulation;
pub use mining::{MiningSection, MiningTarget, MINING_REACH};
pub use section::{SectionKind, TerrainFace, TerrainSampler, TerrainSection};
pub use section_edit::{SectionEdit, TerrainFill};
pub use volume::{
    absolute_y, elevation, Span, TerrainColumn, BEDROCK, MAX_INTERVALS, SEA_LEVEL, SECTION_HEIGHT,
    SKY_LIMIT, STREET_LEVEL,
};
pub use world_brick::WorldBrickId;

pub use action::{DoorAction, WorldAction};
pub use avatar::{avatar_brick, avatar_mesh};
pub use frustum_architecture::{DoorLayout, DoorOverride, Kind, Palette, Plan};
pub use frustum_camera as camera;
pub use frustum_content::{MAX_ELEVATION, MIN_ELEVATION};
pub use frustum_physics::{Input, Player, State, DT, RADIUS as PLAYER_RADIUS};
pub use grid::{LOCAL_REACH, PAGE_CHUNKS, PLOTS, PLOT_STUDS, STUDS};
pub use landscape::{Landscape, LANDSCAPE_DRIFT, LANDSCAPE_REACH};
pub use scale::{RoadSettings, Scale, WorldScales};
pub use settlement::{DoorLeaf, Paving, Structure, MAX_BUILDINGS};
pub use shore_layers::{ShoreBrick, ShoreLayers};
pub use studs::{stud_rows, StudCoverage};
pub use terrain::Surface;
pub use water::{Basin, Shore};

use frustum_brick::{id::BrickId, Height};
use frustum_content::{merge_bricks, Feature, Pack, Placement};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use std::{
    borrow::Cow,
    collections::BTreeMap,
    sync::{Arc, OnceLock},
};

/// Shared base colours for the browser radar and MCP overview.
/// Water kinds and biome IDs are independent namespaces.
#[derive(Serialize)]
pub struct MapColors<'a> {
    pub biomes: BTreeMap<&'a str, [u8; 3]>,
    pub water: BTreeMap<&'static str, [u8; 3]>,
    pub particles: BTreeMap<&'a str, &'a [frustum_content::Particle]>,
    pub surfaces: BTreeMap<&'a str, &'a frustum_content::SurfaceSettings>,
}

/// Newly seeded worlds use regional climates. Existing saves pin their generator.
pub const GENERATOR_VERSION: u32 = 2;

pub const fn supports_generator(version: u32) -> bool {
    matches!(version, 1 | 2)
}

/// Lowest possible bed surface below sea level, in Quad layers.
pub const MAX_WATER_DEPTH: i32 = 54;
/// Bottom of the deepest bed plate. Extend solid walls to this level.
pub const COAST_BASE: i32 = -MAX_WATER_DEPTH - 1;
pub const MAX_PARTS: usize = frustum_content::MAX_PARTS;
pub const MAX_EDITS: usize = 4096;
// Each flat plot owns a surface cap. Buried rock is implicit.
pub const MAX_FEATURE_PARTS: usize = MAX_PARTS / (PLOTS * PLOTS) as usize - 1;

fn compact_height(y: i32) -> bool {
    (1..=grid::COMPACT_ELEVATION).contains(&y)
}

fn fits_height(parts: &[Placement], base: i32) -> bool {
    parts.iter().all(|p| {
        let y = base + p.at[1];
        y >= MIN_ELEVATION
            && y + BrickId::try_from(p.brick_id)
                .unwrap()
                .brick()
                .unwrap()
                .height_layers()
                <= MAX_ELEVATION
    })
}

fn check_feature(feature: Feature<'_>) -> Result<(), String> {
    if feature.parts.len() > MAX_FEATURE_PARTS {
        return Err(format!(
            "{} exceeds the world feature limit of {MAX_FEATURE_PARTS} parts",
            feature.id
        ));
    }
    world_brick::check_unique(feature.parts).map_err(|e| format!("{}: {e}", feature.id))
}

/// Divide with floor semantics so plot -1 belongs to chunk -1.
pub fn chunk_of(plot: [i32; 2]) -> [i32; 2] {
    plot.map(|p| p.div_euclid(PLOTS))
}

/// First signed world plot of the chunk. A whole chunk fits or the address is rejected.
pub fn origin(chunk: [i32; 2]) -> Result<[i32; 2], String> {
    let [Some(x), Some(z)] = chunk.map(|c| c.checked_mul(PLOTS)) else {
        return Err("Chunk outside the signed plot grid".into());
    };
    Ok([x, z])
}

/// A replacement for one plot. A terrain edit clears its original feature.
#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Edit {
    pub plot: [i32; 2],
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[schemars(range(min = -32748, max = 32787))]
    pub elevation: Option<i32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub column: Option<TerrainColumn>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub template: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub paving: Option<Paving>,
}

impl Edit {
    fn height(&self) -> Option<i32> {
        self.column
            .as_ref()
            .map(|c| elevation(c.top))
            .or(self.elevation)
    }
}

/// Portable save data. Store the matching content pack alongside this document.
#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Changes {
    pub seed: u32,
    pub generator_version: u32,
    pub content_checksum: u32,
    #[serde(flatten, skip_serializing_if = "WorldScales::is_unit")]
    pub scales: WorldScales,
    #[schemars(length(max = MAX_EDITS))]
    pub edits: Vec<Edit>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub mined: Vec<MiningSection>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub removed: Vec<WorldBrickId>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    #[schemars(length(max = MAX_BUILDINGS))]
    pub buildings: Vec<Structure>,
}

#[derive(Debug, Eq, PartialEq)]
pub struct Plot {
    pub column: Option<TerrainColumn>,
    pub surface: Surface,
    pub basin: Option<Basin>,
    pub shore: Option<Shore>,
    pub beach: bool,
    pub feature: Option<String>,
    /// Owned bricks followed by the feature. X and Z relative to this plot.
    /// A shore or building brick belongs to its minimum corner and can extend
    /// into another plot in the same chunk. A building roof or arch can
    /// also extend from a neighboring chunk. Collision queries include both.
    pub parts: Vec<Placement>,
}

/// Visible geometry for a renderer. The feature borrows the same placements
/// as collision queries. Buried fill does not need to be expanded into bricks.
pub struct VisiblePlot<'a> {
    pub column: Option<Cow<'a, TerrainColumn>>,
    pub surface: Surface<&'a str>,
    pub basin: Option<Basin>,
    pub shore: Option<Shore>,
    pub beach: bool,
    /// Ground brick ID including the low-frequency terrain tint.
    pub tone: u64,
    /// Level surface samples as (ID, minimum local X, minimum local Z) in studs.
    /// One 8×8 on flat plots. On shores these rectangles are for sampling
    /// height and finish. Use World::shore_layers for physical brick boundaries.
    /// Read that height at `shore.heights[(z / 2 * 4 + x / 2) as usize]`.
    pub plates: Vec<(u64, i32, i32)>,
    /// Original mount in Quads relative to sea level, independent of mining.
    pub feature_y: i32,
    /// Fixed template borrowed directly from the pack or the building.
    /// Use feature() to include per-plot generated paving.
    pub feature: Option<Feature<'a>>,
    road: Option<Arc<roads::Deck>>,
}

impl VisiblePlot<'_> {
    /// Keep a particular road deck alive even when its district leaves the cache.
    pub fn feature(&self) -> Option<Feature<'_>> {
        self.feature
            .or_else(|| self.road.as_ref().map(|r| r.feature()))
    }
}

#[derive(Debug, Eq, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PlotInfo {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub column: Option<TerrainColumn>,
    pub coord: [i32; 2],
    pub surface: Surface,
    pub basin: Option<Basin>,
    pub shore: Option<Shore>,
    pub beach: bool,
    pub feature: Option<String>,
    /// Number of consecutive entries in Chunk::parts for this plot.
    pub part_count: usize,
}

#[derive(Debug, Eq, PartialEq)]
pub struct Chunk {
    pub coord: [i32; 2],
    /// In increasing Z, then X order.
    pub plots: Vec<PlotInfo>,
    /// X and Z are relative to the chunk. Y is in sea-relative Quad layers.
    pub parts: Vec<Placement>,
}

// Keep a second placement list only when bricks combined. Distant tree
// colours depend on the original brick sizes and are cached separately.
#[derive(Debug, Default)]
struct CachedTemplate {
    vertical: OnceLock<(i32, i32)>,
    design: OnceLock<Result<Option<Box<scenery::Design>>, String>>,
    // Explicit edits keep the configured contact rules even outside a biome.
    surface_id: Option<String>,
    // Beds use plot-local offsets and land uses centered, merged geometry.
    // Keep distinct renderer cache keys even when they share the same template.
    reef_id: OnceLock<String>,
    merged: OnceLock<Option<Box<[Placement]>>>,
    tree: OnceLock<Box<[brick_page::Tier]>>,
    coverage: OnceLock<([i32; 2], StudCoverage)>,
}

/// A read-only base world with a sparse list of plot overrides in coordinate order.
/// Clones share the immutable pack and lot geometry. Edits replace only the
/// affected lots, allowing a server to validate a transaction on a copy.
#[derive(Clone, Debug)]
pub struct World {
    generator: terrain::Generator,
    pack: Arc<Pack>,
    templates: Arc<BTreeMap<String, CachedTemplate>>,
    changes: Changes,
    shore_cache: shore_layers::ContactCache,
    slopes: Arc<smoothing::Cache>,
    roads: Arc<roads::Cache>,
    flow: flow::Flow,
    lots: BTreeMap<[i32; 2], Arc<settlement::Lot>>,
    // Plot to northwest anchor for explicitly placed large scenery.
    placed: BTreeMap<[i32; 2], [i32; 2]>,
    sites: Arc<homestead::Sites>,
    surveys: Arc<scenery::Surveys>,
    caves: Option<Arc<terrain::CaveSites>>,
    has_sparse_formations: bool,
    water_color: u32,
}

impl World {
    /// Start a game using the JSON generation profile.
    pub fn configured(seed: u32, pack: Pack) -> Result<Self, String> {
        Self::with_scales(seed, pack, GENERATOR_VERSION, WorldScales::configured()?)
    }

    /// Base generator with native plot dimensions, for authored worlds.
    pub fn new(seed: u32, pack: Pack) -> Result<Self, String> {
        Self::new_with_version(seed, pack, GENERATOR_VERSION)
    }

    /// Reproduce a seeded world or a historical tour with a known generator.
    pub fn new_with_version(seed: u32, pack: Pack, version: u32) -> Result<Self, String> {
        Self::with_scales(seed, pack, version, WorldScales::default())
    }

    pub fn with_scales(
        seed: u32,
        pack: Pack,
        version: u32,
        scales: WorldScales,
    ) -> Result<Self, String> {
        scales.roads.validate()?;
        if version == 1 && !scales.is_unit() {
            return Err("World scales require generator version 2".into());
        }
        if !supports_generator(version) {
            return Err("Unsupported world generator version".into());
        }
        let (water_id, water) = pack
            .water_biome()
            .ok_or("World requires one biome with world.water and a land biome")?;
        for rule in &water.underwater {
            check_feature(pack.feature(&rule.template)?)?;
        }
        let ocean = pack.sample_plot(water_id, seed, [0; 2])?.ground;
        let water_color = BrickId::try_from(ocean)
            .map_err(|e| e.to_string())?
            .decode()
            .color;
        let changes = Changes {
            seed,
            generator_version: version,
            content_checksum: pack.checksum(),
            scales,
            edits: Vec::new(),
            mined: Vec::new(),
            removed: Vec::new(),
            buildings: Vec::new(),
        };
        let mut templates: BTreeMap<_, _> = pack
            .index()
            .iter()
            .filter(|(_, meta)| meta.kind == "template")
            .map(|(id, _)| (id.clone(), CachedTemplate::default()))
            .collect();
        for (id, surface) in pack.surfaces() {
            for name in &surface.templates {
                templates
                    .get_mut(name)
                    .expect("validated surface template")
                    .surface_id = Some(id.to_owned());
            }
        }
        let generator = terrain::Generator::scaled(seed, version, water.terrain, scales);
        use frustum_content::FormationKind::{Cave, DryBasin, Lake};
        let has_formation = |kind| {
            pack.biomes()
                .any(|(_, b)| b.formations.iter().any(|f| f.kind == kind))
        };
        let lakes = has_formation(Lake);
        let caves =
            (has_formation(Cave) || lakes).then(|| Arc::new(terrain::CaveSites::new(lakes)));
        let has_sparse_formations = caves.is_some() || has_formation(DryBasin);
        let world = Self {
            sites: Arc::new(homestead::Sites::new(&pack, generator)?),
            generator,
            caves,
            has_sparse_formations,
            pack: Arc::new(pack),
            templates: Arc::new(templates),
            changes,
            shore_cache: Default::default(),
            slopes: Arc::default(),
            roads: Arc::default(),
            flow: Default::default(),
            lots: BTreeMap::new(),
            placed: BTreeMap::new(),
            surveys: Arc::default(),
            water_color,
        };
        for (name, _) in world.pack.biomes() {
            for template in world.pack.biome_templates(name)? {
                if !world.sites.includes(template)
                    || world
                        .pack
                        .footprint(template)?
                        .size
                        .into_iter()
                        .all(|n| n <= frustum_content::MAX_SCENERY_PLOTS)
                {
                    world.design(template)?;
                }
            }
        }
        Ok(world)
    }

    /// Select the saved generator before checking any site, edit or building.
    pub fn restore(changes: Changes, pack: Pack) -> Result<Self, String> {
        let mut world = Self::restore_region(changes, pack)?;
        // Before clearance checks, saves could have doors through walls. Once
        // all sites exist, close only blocked leaves, preserving each finish
        // and preferred swing. Closing one can obstruct a facing doorway.
        loop {
            let blocked: Vec<_> = world
                .blocked_doors()
                .map(|(id, leaf)| (id.to_owned(), leaf))
                .collect();
            if blocked.is_empty() {
                return Ok(world);
            }
            for (id, leaf) in blocked {
                let mut building = world.structure(&id).unwrap().clone();
                building.set_leaf(leaf, false, None)?;
                world.install_building(building)?;
            }
        }
    }

    // A streamed region can omit terrain edits immediately beyond its edge.
    // The full world has already checked clearance for its doors.
    fn restore_region(changes: Changes, pack: Pack) -> Result<Self, String> {
        if changes.content_checksum != pack.checksum() {
            return Err("The save requires a different content pack".into());
        }
        let world = Self::with_scales(
            changes.seed,
            pack,
            changes.generator_version,
            changes.scales,
        )?;
        world.apply_region(changes)
    }

    // Reuse immutable template geometry and surveys when a peer receives a
    // different set of edits for the same world. Rebuild only mutable indexes.
    #[cfg(any(test, target_arch = "wasm32"))]
    fn replace_region(&self, changes: Changes) -> Result<Self, String> {
        let c = self.changes();
        if (
            changes.seed,
            changes.generator_version,
            changes.scales,
            changes.content_checksum,
        ) != (c.seed, c.generator_version, c.scales, c.content_checksum)
        {
            return Err("Region belongs to a different world".into());
        }
        let world = Self {
            generator: self.generator,
            pack: self.pack.clone(),
            templates: self.templates.clone(),
            changes: Changes {
                edits: vec![],
                buildings: vec![],
                mined: vec![],
                removed: vec![],
                ..*c
            },
            shore_cache: Default::default(),
            slopes: self.slopes.clone(),
            roads: self.roads.clone(),
            flow: Default::default(),
            lots: BTreeMap::new(),
            placed: BTreeMap::new(),
            sites: self.sites.clone(),
            surveys: self.surveys.clone(),
            caves: self.caves.clone(),
            has_sparse_formations: self.has_sparse_formations,
            water_color: self.water_color,
        };
        world.apply_region(changes)
    }

    fn apply_region(mut self, changes: Changes) -> Result<Self, String> {
        if changes.edits.len() > MAX_EDITS {
            return Err(format!("Save exceeds {MAX_EDITS} plot edits"));
        }
        let mut edits = changes.edits;
        edits.sort_unstable_by_key(|e| e.plot);
        for edit in edits {
            if self
                .changes
                .edits
                .last()
                .is_some_and(|e| e.plot == edit.plot)
            {
                return Err("Duplicate plot in save".into());
            }
            self.check_edit(&edit)?;
            self.index_scenery(&edit);
            self.changes.edits.push(edit);
        }
        if changes.buildings.len() > MAX_BUILDINGS {
            return Err("Too many buildings in save".into());
        }
        for building in changes.buildings {
            if self.structure(&building.id).is_some() {
                return Err("Duplicate building in save".into());
            }
            self.install_building(building)?;
        }
        self.load_mining(changes.mined)?;
        let mut removed = changes.removed;
        removed.sort_unstable();
        for id in &removed {
            MiningSection::containing(id.x, id.y, id.z)?;
        }
        if removed.windows(2).any(|p| p[0] == p[1]) {
            return Err("Duplicate removed brick".into());
        }
        self.changes.removed = removed;
        Ok(self)
    }

    pub fn changes(&self) -> &Changes {
        &self.changes
    }

    pub fn pack(&self) -> &Pack {
        &self.pack
    }

    pub fn map_colors(&self) -> MapColors<'_> {
        let water = self.water_rules().terrain;
        MapColors {
            surfaces: self.pack.surfaces().collect(),
            particles: self
                .pack
                .biomes()
                .filter(|(_, b)| !b.particles.is_empty())
                .map(|(id, b)| (id, b.particles.as_slice()))
                .collect(),
            biomes: self
                .pack
                .biomes()
                .map(|(id, _)| (id, self.pack.map_color(id).unwrap()))
                .collect(),
            // The ocean uses the water biome's own map colour.
            water: BTreeMap::from([("lake", water.lake_color), ("river", water.river_color)]),
        }
    }

    pub fn seed(&self) -> u32 {
        self.changes.seed
    }

    fn edit(&self, plot: [i32; 2]) -> Option<&Edit> {
        let edits = &self.changes.edits;
        edits
            .binary_search_by_key(&plot, |e| e.plot)
            .ok()
            .map(|i| &edits[i])
    }

    /// Sample the terrain surface, including any excavation open to the sky.
    pub fn sample(&self, plot: [i32; 2]) -> Surface<&str> {
        if self.has_mining(plot) {
            return self.column(plot).expect("validated terrain").surface;
        }
        let mut surface = self.surface_at(plot, self.home_at(plot)).0;
        if let Some(deck) = self.road(plot) {
            surface.elevation = deck.base;
        }
        surface
    }

    fn water_rules(&self) -> &frustum_content::WaterSettings {
        self.pack.water_biome().expect("validated world water").1
    }

    fn surface_at(
        &self,
        plot: [i32; 2],
        home: Option<homestead::Home>,
    ) -> (Surface<&str>, Option<frustum_content::Scenery<'_>>) {
        let mut surface = self.generated_surface(plot);
        let scenery = self.scenery_on(plot, surface.biome).map(|(site, y)| {
            surface.elevation = y;
            if let Some(id) = site.formation_id {
                surface.formation = Some(frustum_content::FormationKind::Arch);
                surface.formation_id = Some(id);
            }
            site
        });
        if let Some(site) = home.or_else(|| self.blending_home(plot)) {
            surface.elevation = site.grade(plot, surface.elevation);
        }
        if let Some(y) = self
            .lots
            .get(&plot)
            .map(|lot| lot.elevation)
            .or_else(|| self.edit(plot).and_then(Edit::height))
        {
            surface.elevation = y;
            if surface.water.take().is_some() && surface.lake_level.is_none() {
                surface.biome = &self.water_rules().reclaimed_land;
            }
        }
        // Edits and buildings replace the natural deck.
        if let Some(edit) = self.edit(plot) {
            surface.surface_id = edit
                .template
                .as_ref()
                .and_then(|id| self.templates[id].surface_id.as_deref());
            if edit.height().is_some() || !surface.sparse() {
                surface.formation = None;
                surface.formation_id = None;
                surface.cave_entrance = None;
                surface.cavity = None;
                surface.cave_water = None;
                surface.lake_level = None;
            }
        } else if surface.formation.is_some() && (self.lots.contains_key(&plot) || home.is_some()) {
            surface.surface_id = None;
            surface.formation = None;
            surface.formation_id = None;
            surface.cave_entrance = None;
            surface.cavity = None;
            surface.cave_water = None;
            surface.lake_level = None;
        }
        (surface, scenery)
    }

    fn check_edit(&self, edit: &Edit) -> Result<(), String> {
        if self.has_mining(edit.plot) {
            return Err("Restore mined cells before replacing terrain".into());
        }
        if let Some(lot) = self.lots.get(&edit.plot) {
            return Err(format!("Plot is reserved by {}", lot.feature().id));
        }
        if edit.paving.is_some() && (edit.template.is_some() || edit.elevation.is_none()) {
            return Err("Paving needs a height and an empty plot".into());
        }
        if let Some(column) = &edit.column {
            if edit.elevation.is_some() || edit.paving.is_some() {
                return Err("Supply one terrain representation per plot".into());
            }
            column.validate()?;
            if edit.template.is_some() && column.water.iter().any(|w| w.bottom >= column.top) {
                return Err("Structures need dry ground".into());
            }
        } else if let Some(y) = edit.elevation {
            if absolute_y(y).is_none() {
                return Err("Elevation outside bedrock and sky boundaries".into());
            }
        } else if edit.template.is_none() {
            return Err("Empty plot edit".into());
        } else if self.generated_surface(edit.plot).water.is_some() {
            return Err("Raise the terrain before placing a structure on water".into());
        }
        let base = || {
            edit.height()
                .unwrap_or_else(|| self.generated_surface(edit.plot).elevation)
        };
        let parts = if let Some(id) = &edit.template {
            if self.sites.includes(id) || self.pack.generator(id).is_some() {
                return Err(format!("Building template {id} requires a building record"));
            }
            Some(self.pack.resolve(id)?)
        } else {
            edit.paving.map(|p| p.feature().parts)
        };
        if parts.is_some_and(|parts| !fits_height(parts, base())) {
            return Err("Placement crosses bedrock or sky limit".into());
        }
        self.check_scenery(edit)
    }

    fn replace(&mut self, edit: Edit) -> Result<(), String> {
        self.check_edit(&edit)?;
        if self.changes.edits.len() >= MAX_EDITS && self.edit(edit.plot).is_none() {
            return Err(format!("Limit is {MAX_EDITS} plot edits"));
        }
        self.store_checked_edit(edit);
        Ok(())
    }

    // Callers check reservations and capacity before committing the batch.
    fn store_checked_edit(&mut self, edit: Edit) {
        let index = self
            .changes
            .edits
            .binary_search_by_key(&edit.plot, |e| e.plot);
        self.index_scenery(&edit);
        match index {
            Ok(i) => self.changes.edits[i] = edit,
            Err(i) => self.changes.edits.insert(i, edit),
        }
    }

    /// Set land height, replacing any water or feature at the plot.
    pub fn edit_terrain(&mut self, plot: [i32; 2], elevation: i32) -> Result<(), String> {
        self.change_site(false, |world| {
            world.replace(Edit {
                plot,
                elevation: Some(elevation),
                column: None,
                template: None,
                paving: None,
            })
        })
    }

    /// Center a template on its dry footprint, starting at its northwest plot.
    pub fn place_structure(&mut self, plot: [i32; 2], template: &str) -> Result<(), String> {
        if self.sites.includes(template) || self.pack.generator(template).is_some() {
            let surface = self.generated_surface(plot);
            if surface.water.is_some() {
                return Err("Buildings need dry ground".into());
            }
            return self.place_building(Structure {
                id: format!("site-{}x{}", plot[0], plot[1]),
                template: Some(template.into()),
                plot,
                elevation: surface.elevation,
                plan: template_building::plan(&self.pack, template, 0, 0)?,
            });
        }
        let elevation = self.edit(plot).and_then(|e| e.elevation);
        let column = self.edit(plot).and_then(|e| e.column.clone());
        self.change_site(false, |world| {
            world.replace(Edit {
                plot,
                elevation,
                column,
                template: Some(template.into()),
                paving: None,
            })
        })
    }

    /// Discard plot edits in this chunk and whole buildings that intersect it.
    pub fn regenerate_chunk(&mut self, chunk: [i32; 2]) -> Result<(), String> {
        origin(chunk)?;
        self.change_site(false, |world| {
            world.clear_sites(chunk);
            world.changes.mined.retain(|s| s.chunk != chunk);
            world.changes.removed.retain(|p| {
                [p.x, p.z].map(|n| n.div_euclid(i64::from(STUDS))) != chunk.map(i64::from)
            });
            let anchors: std::collections::BTreeSet<_> = world
                .placed
                .iter()
                .filter_map(|(&p, &owner)| (chunk_of(p) == chunk).then_some(owner))
                .collect();
            world.placed.retain(|_, owner| !anchors.contains(owner));
            world
                .changes
                .edits
                .retain(|e| chunk_of(e.plot) != chunk && !anchors.contains(&e.plot));
            Ok(())
        })
    }

    fn column(&self, coord: [i32; 2]) -> Result<Column<'_>, String> {
        let mut col = self.unpacked_column(coord)?;
        if col.shore.is_some() && self.removed_in(chunk_of(coord), STUDS) {
            col.shore_profiles = self
                .shore_contacts(chunk_of(coord))
                .profiles
                .get(&coord)
                .cloned()
                .or(col.shore_profiles);
        }
        Ok(col)
    }

    // Chunk packing must not recursively query its own contact cache.
    fn unpacked_column(&self, coord: [i32; 2]) -> Result<Column<'_>, String> {
        let mut col = self.base_column(coord)?;
        self.apply_mining(coord, &mut col);
        Ok(col)
    }

    fn base_column(&self, coord: [i32; 2]) -> Result<Column<'_>, String> {
        let home = self.home_at(coord);
        let (surface, scenery) = self.surface_at(coord, home);
        let mut column = self.ground(coord, surface)?;
        if let Some(deck) = self.road(coord) {
            debug_assert!(home.is_none() && scenery.is_none());
            column.surface.elevation = deck.base;
            column.feature_y = deck.base;
            column.feature = None;
            column.shore = deck.shore(column.ground, self.generator.scales.roads);
            column.road = Some(deck);
            return Ok(column);
        }
        if let Some(kind) = column.surface.water.filter(|_| column.profile.is_none()) {
            let basin = self.basin(coord, kind);
            column.feature_y = -basin.depth;
            column.basin = Some(basin);
            column.feature = self.reef(coord, kind, basin.depth);
        } else if let Some(lot) = self.lots.get(&coord) {
            column.feature = Some(lot.feature());
            column.building = Some(&lot.geometry);
        } else if let Some(site) = home {
            column.site = Some((site.cell, site.name));
            let geometry = site.geometry(coord);
            column.feature = Some(geometry.feature(homestead::NATURAL));
            column.building = Some(geometry);
        } else if let Some(site) = scenery {
            let geometry = self.scenery_geometry(site, coord);
            column.feature = Some(geometry.feature(site.template));
            column.building = Some(geometry);
        } else if let Some(feature) = &mut column.feature {
            // Landscape sampling uses ground() directly, so it retains the
            // original tree paints and never pays for a local brick merge.
            if let Some(cache) = self.templates.get(feature.id) {
                let merged = cache.merged.get_or_init(|| {
                    let mut parts = feature.parts.to_vec();
                    merge_bricks(&mut parts, feature.offset.map(|v| -v), |_| false);
                    (parts.len() < feature.parts.len()).then(|| parts.into_boxed_slice())
                });
                if let Some(parts) = merged {
                    feature.parts = parts;
                }
            }
        }
        // Only single-plot vegetation may share dry terraces. Buildings,
        // authored decks, edits, reefs and springs keep their level supports.
        if column.building.is_none()
            && column.surface.surface_id.is_none()
            && self.edit(coord).is_none()
            && column.profile.is_none()
            && column.basin.is_none_or(|b| b.spring.is_none())
        {
            if let Some((kind, heights)) =
                terrain::shoreline(self.generator, coord, column.surface, &self.pack)
            {
                column.shore = column.feature.is_none().then_some(Shore {
                    kind,
                    heights,
                    water: self.water_color,
                    smoothing: None,
                    finish: None,
                });
            } else if !column.beach && column.basin.is_none() && !self.building_reserves(coord) {
                self.terraces(coord, &mut column)?;
            }
        }
        Ok(column)
    }

    // Survey natural vegetation independently of edits. Generated buildings
    // must find the same clear approach as the player's collision queries.
    fn natural(
        &self,
        coord: [i32; 2],
        surface: Surface<&str>,
    ) -> Result<(frustum_content::Sample<'_>, Option<Blend>), String> {
        let mut sample = self.pack.sample_plot(surface.biome, self.seed(), coord)?;
        if let Some(id) = surface.surface_id {
            let choices = &self.pack.surface(id).expect("validated surface").templates;
            let [x, z] = coord.map(i64::from);
            let name =
                &choices[(terrain::hash(self.seed(), x, z, 63) % choices.len() as u64) as usize];
            sample.feature = Some(Feature {
                id: name,
                parts: self.pack.resolve(name)?,
                offset: [0, 0],
            });
            return Ok((sample, None));
        }
        let blend = if surface.water.is_none() {
            terrain::transition(self.generator, coord, &self.pack, surface.biome)
        } else {
            None
        };
        let Some((other, weight)) = blend else {
            return Ok((sample, None));
        };
        let adjacent = self.pack.sample_plot(other, self.seed(), coord)?;
        let [x, z] = coord.map(i64::from);
        if terrain::hash(self.seed(), x, z, 43) % 100 < u64::from(weight) {
            sample.feature = adjacent.feature;
        }
        Ok((
            sample,
            Some(Blend {
                ground: adjacent.ground,
                weight,
            }),
        ))
    }

    fn template_fits(&self, id: &str, y: i32) -> bool {
        let &(low, high) = self.templates[id].vertical.get_or_init(|| {
            self.pack
                .resolve(id)
                .unwrap()
                .iter()
                .fold((0, 0), |(lo, hi), p| {
                    let brick = BrickId::try_from(p.brick_id).unwrap().brick().unwrap();
                    (lo.min(p.at[1]), hi.max(p.at[1] + brick.height_layers()))
                })
        });
        y + low >= MIN_ELEVATION && y + high <= MAX_ELEVATION
    }

    // Shared ground and plant sampling for local bricks and distant terrain.
    fn ground<'a>(
        &'a self,
        coord: [i32; 2],
        surface: Surface<&'a str>,
    ) -> Result<Column<'a>, String> {
        let (sample, blend) = self.natural(coord, surface)?;
        let edit = self.edit(coord);
        // A template replaces scenery only. A height override replaces the bank.
        let beach = surface.water.is_none()
            && surface.surface_id.is_none()
            && !surface.needs_profile()
            && surface.elevation <= i32::from(self.generator.water.beach_height)
            && edit.is_none_or(|e| e.height().is_none())
            && terrain::beach(self.generator, coord);
        let ground = if beach {
            self.pack
                .sample_plot(&self.water_rules().beach_biome, self.seed(), coord)?
                .ground
        } else {
            sample.ground
        };
        let feature = if self.placed.contains_key(&coord) {
            None
        } else if let Some(edit) = edit {
            edit.template
                .as_deref()
                .map(|id| self.pack.feature(id))
                .transpose()?
                .or_else(|| edit.paving.map(Paving::feature))
        } else if surface.water.is_some()
            || surface.sparse()
            || beach
            || self.blending_home(coord).is_some()
        {
            None
        } else {
            sample
                .feature
                .filter(|f| self.template_fits(f.id, surface.elevation))
        };
        Ok(Column {
            shore_profiles: None,
            profile: edit
                .and_then(|e| e.column.as_ref())
                .map(Cow::Borrowed)
                .or_else(|| {
                    surface.needs_profile().then(|| {
                        Cow::Owned(TerrainColumn {
                            top: absolute_y(surface.elevation).expect("generated terrain in range"),
                            cavities: surface.cavity.into_iter().collect(),
                            water: surface
                                .cave_water
                                .into_iter()
                                .chain(surface.lake_level.map(|level| Span {
                                    bottom: absolute_y(surface.elevation).unwrap(),
                                    top: absolute_y(level).unwrap(),
                                }))
                                .collect(),
                        })
                    })
                }),
            site: None,
            road: None,
            building: None,
            feature_y: surface.elevation,
            surface,
            basin: None,
            shore: None,
            beach,
            ground,
            green_tint: self.pack.biome(surface.biome).unwrap().green_tint,
            blend: if beach || edit.is_some_and(|e| e.height().is_some()) {
                None
            } else {
                blend
            },
            feature,
        })
    }

    pub fn visible_plot(&self, coord: [i32; 2]) -> Result<VisiblePlot<'_>, String> {
        self.visible_column(coord, &self.column(coord)?)
    }

    fn visible_column<'a>(
        &'a self,
        coord: [i32; 2],
        column: &Column<'a>,
    ) -> Result<VisiblePlot<'a>, String> {
        let tone = column.ground_tone(self.seed(), coord)?;
        Ok(VisiblePlot {
            surface: column.surface,
            basin: column.basin,
            shore: column.shore,
            beach: column.beach,
            tone,
            plates: column.plates(tone)?,
            feature_y: column.feature_y,
            feature: column.feature,
            road: column.road.clone(),
            column: column.profile.clone(),
        })
    }

    pub fn plot(&self, coord: [i32; 2]) -> Result<Plot, String> {
        let mut parts = Vec::new();
        let column = self.column(coord)?;
        let layers = if column.shore.is_some() {
            Some(self.shore_layers(chunk_of(coord))?)
        } else {
            None
        };
        let owned = layers.as_ref().map_or(&[][..], |l| l.owned(coord));
        column.check_anchors(coord, owned)?;
        column.append(
            self,
            column.ground_tone(self.seed(), coord)?,
            coord,
            [0; 2],
            owned,
            &mut parts,
        )?;
        Ok(Plot {
            surface: column.surface.into_owned(),
            basin: column.basin,
            shore: column.shore,
            beach: column.beach,
            feature: column.feature_id(),
            column: column.profile.map(Cow::into_owned),
            parts,
        })
    }

    // Sample all plots before assigning bricks. Native exports and both Wasm
    // views use this same layout, including the owner of every spanning piece.
    fn chunk_columns(&self, chunk: [i32; 2]) -> Result<ChunkColumns<'_>, String> {
        let [x, z] = origin(chunk)?;
        let mut builder = shore_layers::Builder::default();
        let mut columns = Vec::with_capacity((PLOTS * PLOTS) as usize);
        for dz in 0..PLOTS {
            for dx in 0..PLOTS {
                let plot = [x + dx, z + dz];
                let col = self.unpacked_column(plot)?;
                let tone = col.ground_tone(self.seed(), plot)?;
                if let Some(shore) = col.shore {
                    builder.add(plot, shore, col.surface.water.is_none().then_some(tone))?;
                }
                columns.push((plot, col, tone));
            }
        }
        let mut layers = builder.finish(chunk);
        self.remember_shore(&layers);
        for ([u, v], cells) in layers.apply_removals(self) {
            columns[((v - z) * PLOTS + (u - x)) as usize]
                .1
                .shore_profiles = Some(cells);
        }
        // Validate the same physical layout for native and Wasm exports,
        // before any render-only instancing, culling or door animation.
        for (plot, column, _) in &columns {
            column.check_anchors(*plot, layers.owned(*plot))?;
        }
        Ok(ChunkColumns { columns, layers })
    }

    /// Generate one chunk in isolation. Its neighbors never need to be resident.
    pub fn chunk(&self, coord: [i32; 2]) -> Result<Chunk, String> {
        let layout = self.chunk_columns(coord)?;
        let mut plots = Vec::with_capacity(layout.columns.len());
        let mut parts = Vec::new();
        for (coord, column, tone) in layout.columns {
            let start = parts.len();
            column.append(
                self,
                tone,
                coord,
                coord.map(|p| p.rem_euclid(PLOTS) * PLOT_STUDS),
                layout.layers.owned(coord),
                &mut parts,
            )?;
            plots.push(PlotInfo {
                coord,
                surface: column.surface.into_owned(),
                basin: column.basin,
                shore: column.shore,
                beach: column.beach,
                feature: column.feature_id(),
                part_count: parts.len() - start,
                column: column.profile.map(Cow::into_owned),
            });
        }
        Ok(Chunk {
            coord,
            plots,
            parts,
        })
    }
}

struct ChunkColumns<'a> {
    columns: Vec<([i32; 2], Column<'a>, u64)>,
    layers: ShoreLayers,
}

struct Blend {
    ground: u64,
    weight: u8,
}

/// One plot with an implicit solid base, or an explicit vertical profile.
/// Detailed shores use layer placements shared across plots in the chunk.
struct Column<'a> {
    shore_profiles: Option<shore_layers::ShoreProfiles>,
    profile: Option<Cow<'a, TerrainColumn>>,
    site: Option<([i32; 2], &'a str)>,
    building: Option<&'a building_parts::BuildingPlot>,
    blend: Option<Blend>,
    surface: Surface<&'a str>,
    green_tint: bool,
    basin: Option<Basin>,
    shore: Option<Shore>,
    beach: bool,
    ground: u64,
    // Capture the original mounting plane before excavation lowers the ground.
    feature_y: i32,
    feature: Option<Feature<'a>>,
    road: Option<Arc<roads::Deck>>,
}

impl Column<'_> {
    fn feature(&self) -> Option<Feature<'_>> {
        self.feature
            .or_else(|| self.road.as_ref().map(|r| r.feature()))
    }

    fn floor(&self) -> i32 {
        self.profile.as_ref().map_or_else(
            || self.basin.map_or(self.surface.elevation, |b| -b.depth),
            |c| elevation(c.top),
        )
    }

    // Generate the name only for exported data. Collision queries borrow
    // the shared building design without allocating a name per plot.
    fn feature_id(&self) -> Option<String> {
        self.feature().map(|f| {
            if let Some((cell, _)) = self.site {
                format!("building.{}", homestead::home_id(cell))
            } else {
                f.id.to_owned()
            }
        })
    }

    fn cap_height(&self) -> i32 {
        if self.profile.is_some() {
            1
        } else {
            cap_layers(self.surface.elevation + 1)
        }
    }

    // A flat surface at bedrock still supplies the terrain face's paint.
    // There is no solid layer below it to receive a physical cap.
    fn cap_bottom(&self) -> Option<i32> {
        (self.floor() > MIN_ELEVATION).then(|| self.floor() - self.cap_height())
    }

    fn shore_top(&self, shore: Shore) -> i32 {
        self.profile
            .as_ref()
            .map_or_else(|| shore.base(), |p| elevation(p.top))
    }

    fn count(&self, layers: &[ShoreBrick]) -> usize {
        let ground = if self.shore.is_some() {
            usize::from(self.profile.as_ref().is_none_or(|p| p.top > BEDROCK)) + layers.len()
        } else {
            usize::from(self.cap_bottom().is_some())
        };
        ground + self.feature().map_or(0, |f| f.parts.len())
    }

    fn append(
        &self,
        world: &World,
        tone: u64,
        [x, z]: [i32; 2],
        [u, v]: [i32; 2],
        layers: &[ShoreBrick],
        out: &mut Vec<Placement>,
    ) -> Result<(), String> {
        if out.len() + self.count(layers) > MAX_PARTS {
            return Err(format!("Chunk exceeds {MAX_PARTS} parts"));
        }
        let prefix = format!("tile/{x}/{z}");
        if let Some(shore) = self.shore {
            shore.append(&prefix, [u, v], self.shore_top(shore), layers, out);
        } else if let Some(start) = self.cap_bottom() {
            out.push(Placement {
                swing: 0,
                key: format!("{prefix}/ground"),
                at: [u, start, v],
                brick_id: self.flat_plate(tone)?,
            });
        }
        if let Some(Feature {
            id: _,
            parts,
            offset: [ox, oz],
        }) = self.feature()
        {
            let top = self.feature_y;
            let id = self.feature_id().unwrap();
            for part in parts {
                if world.missing_part([x, z], top, [ox, oz], part) {
                    continue;
                }
                let [px, py, pz] = part.at;
                out.push(Placement {
                    swing: part.swing,
                    key: format!("{prefix}/{id}/{}", part.key),
                    brick_id: part.brick_id,
                    at: [u + ox + px, top + py, v + oz + pz],
                });
            }
        }
        Ok(())
    }
}

fn cap_layers(layers: i32) -> i32 {
    if layers > 0 && layers % 4 == 0 {
        4
    } else {
        1
    }
}
