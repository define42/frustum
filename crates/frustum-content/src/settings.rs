//! Per-biome authoring settings shared by native, MCP and Wasm worlds.
//! Postcard needs all fields in a fixed order even when JSON omits defaults.
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "lowercase")]
pub enum HouseStyle {
    Classic,
    Coastal,
    Orchard,
}

/// Optional subdivision of unoccupied dry terrain plots.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(default, rename_all = "camelCase", deny_unknown_fields)]
pub struct TerrainSmoothing {
    pub enabled: bool,
    /// Maximum rise between adjacent steps in Quad layers.
    #[schemars(range(min = 1))]
    pub max_step_height: u8,
    /// Smallest footprint edge in studs (2, 4 or 8).
    #[schemars(schema_with = "plate_sizes")]
    pub min_plate_size: u8,
    /// Join adjacent cells with equal tops into rectangular plates.
    pub merge_flat_plates: bool,
}

fn plate_sizes(_: &mut schemars::SchemaGenerator) -> schemars::Schema {
    schemars::json_schema!({"type": "integer", "enum": [2, 4, 8]})
}

impl Default for TerrainSmoothing {
    fn default() -> Self {
        Self {
            enabled: false,
            max_step_height: 3,
            min_plate_size: 2,
            merge_flat_plates: true,
        }
    }
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(default, rename_all = "camelCase", deny_unknown_fields)]
pub struct BiomeSettings {
    /// RGB bytes for the overview map. Defaults to the ground brick's colour.
    pub map_color: Option<[u8; 3]>,
    /// Higher priority wins when multiple climate ranges match.
    pub priority: i16,
    /// Relative influence on neighbouring regional cells. Neutral at 100.
    #[schemars(range(min = 50, max = 150))]
    pub region_size: u8,
    /// Half width of the regional blend in climate grid units. Zero disables it.
    #[schemars(range(max = 60))]
    pub transition_width: u8,
    /// Signed Quad offset from the regional baseline (street level).
    pub elevation_offset: i16,
    /// Percent of natural relief, including mountain ridges.
    #[schemars(range(max = 300))]
    pub roughness: u16,
    pub terrain_smoothing: TerrainSmoothing,
    /// Extra Quad layers on high ground, ramping from zero at layer 80
    /// to this amount at layer 144. Lowlands and lake beds stay unchanged.
    #[schemars(range(max = 32643))]
    pub peak_boost: u16,
    /// Use the greener low-frequency ground tint.
    pub green_tint: bool,
    /// Keep peaks when sampling the distant landscape.
    pub preserve_peaks: bool,
    /// Allow the shared city landmark on suitable sites in this biome.
    pub landmark: bool,
    /// Equally likely palette choices. Repeated entries give extra weight.
    #[schemars(length(min = 1, max = 64))]
    pub house_styles: Vec<HouseStyle>,
    /// Allowed door design indices. Repeated entries give extra weight.
    #[schemars(length(min = 1, max = 64), inner(range(max = 4)))]
    pub door_designs: Vec<u8>,
    /// Local landforms. Links refer to IDs in this biome.
    #[schemars(length(max = 32))]
    pub formations: Vec<crate::Formation>,
    /// Material, contact and particle rules indexed by surface ID.
    pub surfaces: std::collections::BTreeMap<String, crate::SurfaceSettings>,
    /// Ambient, terrain, water, vegetation and brick particle emitters.
    #[schemars(length(max = 4))]
    pub particles: Vec<crate::Particle>,
    /// Only the water biome defines this block. Other biomes compete for land.
    pub water: Option<Box<WaterSettings>>,
}

impl Default for BiomeSettings {
    fn default() -> Self {
        Self {
            map_color: None,
            priority: 0,
            region_size: 100,
            transition_width: 22,
            elevation_offset: 0,
            roughness: 100,
            terrain_smoothing: TerrainSmoothing::default(),
            peak_boost: 0,
            green_tint: false,
            preserve_peaks: false,
            landmark: false,
            house_styles: vec![
                HouseStyle::Classic,
                HouseStyle::Coastal,
                HouseStyle::Orchard,
            ],
            door_designs: (0..frustum_brick::DOOR_DESIGNS.len() as u8).collect(),
            formations: Vec::new(),
            particles: Vec::new(),
            surfaces: Default::default(),
            water: None,
        }
    }
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct WaterSettings {
    /// Ground source for exposed sand.
    pub beach_biome: String,
    /// Land biome used when an edit raises a submerged plot.
    pub reclaimed_land: String,
    #[serde(default)]
    pub terrain: Hydrology,
    /// Ordered, first matching rule wins. Each rule uses the same seeded roll.
    #[serde(default)]
    #[schemars(length(max = 64))]
    pub underwater: Vec<Underwater>,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(default, rename_all = "camelCase", deny_unknown_fields)]
pub struct Hydrology {
    pub oceans: bool,
    pub lakes: bool,
    /// Positive values expand water along the coastline.
    #[schemars(range(min = -800, max = 800))]
    pub sea_level: i16,
    /// Positive values expand lakes.
    #[schemars(range(min = -800, max = 800))]
    pub lake_level: i16,
    /// Half width in 64ths of a plot. Zero disables rivers.
    #[schemars(range(max = 256))]
    pub river_width: u16,
    /// Distance between river channels in plots. Omit for generator defaults.
    #[schemars(range(min = 32, max = 1024))]
    pub river_spacing: Option<u16>,
    /// Depth caps in Quad layers for ocean, lake and river respectively.
    #[schemars(inner(range(min = 4, max = 54)))]
    pub depth_limits: [u8; 3],
    /// Width of sand along the coast, lakes and rivers in their own margin units.
    #[schemars(inner(range(max = 1024)))]
    pub beach_widths: [u16; 3],
    #[schemars(range(max = 144))]
    pub beach_height: u8,
    pub lake_color: [u8; 3],
    pub river_color: [u8; 3],
}

impl Default for Hydrology {
    fn default() -> Self {
        Self {
            oceans: true,
            lakes: true,
            sea_level: 0,
            lake_level: 0,
            river_width: 84,
            river_spacing: None,
            depth_limits: [54, 30, 18],
            beach_widths: [72, 0, 18],
            beach_height: 4,
            lake_color: [51, 155, 194],
            river_color: [92, 202, 217],
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "lowercase")]
pub enum Habitat {
    Any,
    Ocean,
    Lake,
    River,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Underwater {
    /// Template with plot-local X/Z positions and base at Y=0 on the bed.
    pub template: String,
    pub habitat: Habitat,
    #[schemars(inner(range(min = 2, max = 54)))]
    pub depth: [u8; 2],
    /// Exclusive threshold for a seeded roll in 0..100.
    #[schemars(range(max = 100))]
    pub chance: u8,
    /// Inclusive range of the local patch noise.
    #[schemars(inner(range(min = -1024, max = 1024)))]
    pub patch: [i16; 2],
}

/// Sea-relative Quad boundaries shared by content validation and the world.
pub const MIN_ELEVATION: i32 = -32_748;
pub const MAX_ELEVATION: i32 = MIN_ELEVATION + u16::MAX as i32;

impl BiomeSettings {
    /// Land elevation before regional relief and biome adjustments, in Quads.
    pub const REGIONAL_BASELINE: i64 = 20;

    pub(crate) fn validate(&self) -> Result<Vec<crate::FormationGroup>, &'static str> {
        if self.terrain_smoothing.max_step_height == 0
            || !matches!(self.terrain_smoothing.min_plate_size, 2 | 4 | 8)
        {
            return Err(
                "terrainSmoothing requires positive maxStepHeight and minPlateSize of 2, 4 or 8",
            );
        }
        if !(50..=150).contains(&self.region_size)
            || self.transition_width > 60
            || self.roughness > 300
            || self.peak_boost > (MAX_ELEVATION - 144) as u16
        {
            return Err(
                "invalid regionSize, transitionWidth, elevationOffset, roughness or peakBoost",
            );
        }
        if !(1..=64).contains(&self.house_styles.len())
            || !(1..=64).contains(&self.door_designs.len())
            || self
                .door_designs
                .iter()
                .any(|&i| usize::from(i) >= frustum_brick::DOOR_DESIGNS.len())
        {
            return Err("expected 1–64 houseStyles and valid doorDesigns");
        }
        if self.water.is_some() && (!self.formations.is_empty() || !self.surfaces.is_empty()) {
            return Err("formations and surfaces belong to land biomes");
        }
        crate::particle::validate(&self.particles, false)?;
        let groups = crate::formation::validate(
            &self.formations,
            Self::REGIONAL_BASELINE + i64::from(self.elevation_offset),
            &self.surfaces,
        )?;
        if let Some(water) = &self.water {
            let t = water.terrain;
            if t.sea_level.unsigned_abs() > 800
                || t.lake_level.unsigned_abs() > 800
                || t.river_width > 256
                || t.river_spacing.is_some_and(|s| !(32..=1024).contains(&s))
                || t.depth_limits.iter().any(|d| !(4..=54).contains(d))
                || t.beach_widths.iter().any(|&w| w > 1024)
                || t.beach_height > 144
            {
                return Err("invalid water terrain settings");
            }
            if water.underwater.len() > 64
                || water.underwater.iter().any(|r| {
                    r.chance > 100
                        || r.depth[0] < 2
                        || r.depth[1] > 54
                        || r.depth[0] > r.depth[1]
                        || r.patch[0] < -1024
                        || r.patch[1] > 1024
                        || r.patch[0] > r.patch[1]
                })
            {
                return Err(
                    "invalid underwater chance, depth or patch range, or more than 64 rules",
                );
            }
        }
        Ok(groups)
    }
}
