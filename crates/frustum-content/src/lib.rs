//! Reusable Frustum content. Author JSON with a [Store], resolve the entire
//! reference graph with a [Registry], then ship a precompiled [Pack].
#![forbid(unsafe_code)]

mod biome;
mod blueprint;
mod formation;
mod pack;
mod particle;
mod resolve;
mod settings;
#[cfg(not(target_arch = "wasm32"))]
mod store;

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
#[cfg(not(target_arch = "wasm32"))]
use std::path::Path;
use std::sync::Arc;

pub use biome::{Feature, Footprint, Sample, Scenery, MAX_BUILDING_PLOTS, MAX_SCENERY_PLOTS};
pub use blueprint::Blueprint;
pub use formation::{Formation, FormationGroup, FormationKind, LakeCave, SurfaceSettings};
pub use frustum_placement::{
    join_cells, merge_bricks, merge_chunk_bricks, pack_cells, repack_chunk_bricks, sweep_cells,
    Placement,
};
pub use pack::{Metadata, Pack};
pub use particle::{Particle, ParticleShape, ParticleSource, ParticleTime, ParticleValue};
pub use settings::{
    BiomeRoads, BiomeSettings, Habitat, Hydrology, RoadStyle, TerrainSmoothing, Underwater,
    WaterSettings, MAX_ELEVATION, MIN_ELEVATION,
};
#[cfg(not(target_arch = "wasm32"))]
pub use store::{PreparedStore, Store};

/// Upper bound on an expanded template or generated region.
pub const MAX_PARTS: usize = 100_000;
const MAX_ASSETS: usize = 10_000;

/// Stable, case-sensitive identifiers double as portable file stems and path segments.
pub fn valid_id(s: &str) -> bool {
    !s.is_empty()
        && s.len() <= 64
        && s.as_bytes()[0].is_ascii_lowercase()
        && s.bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || matches!(b, b'-' | b'_'))
        && !matches!(s, "con" | "prn" | "aux" | "nul")
        && !matches!(
            s.as_bytes(),
            [b'c', b'o', b'm', b'1'..=b'9'] | [b'l', b'p', b't', b'1'..=b'9']
        )
}

/// A template part has exactly one source. Only nested templates use a name.
#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize, JsonSchema)]
pub enum Source {
    /// Frustum v1 design ID with material, orientation and colour.
    #[serde(rename = "brickId")]
    Brick(#[schemars(regex(pattern = "^0[xX][0-9a-fA-F]{16}$"))] String),
    /// ID of a reusable template.
    #[serde(rename = "asset")]
    Template(#[schemars(regex(pattern = "^[a-z][a-z0-9_-]{0,63}$"))] String),
}

/// A named placement of a brick or another template.
#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Reference {
    /// Local stable name, unique within this template.
    #[schemars(regex(pattern = "^[a-z][a-z0-9_-]{0,63}$"))]
    pub key: String,
    #[serde(flatten)]
    pub source: Source,
    /// Studs on X and Z, Quad layers on Y. A brick's minimum corner or a child template's origin.
    #[schemars(inner(range(min = -32800, max = 32800)))]
    pub at: [i32; 3],
    /// Extra clockwise quarter turns about Y.
    #[serde(default)]
    #[schemars(range(min = 0, max = 3))]
    pub direction: u8,
}

impl Reference {
    pub fn brick(
        key: impl Into<String>,
        brick_id: impl Into<String>,
        at: [i32; 3],
        direction: u8,
    ) -> Self {
        Self {
            key: key.into(),
            source: Source::Brick(brick_id.into()),
            at,
            direction,
        }
    }

    pub fn template(
        key: impl Into<String>,
        asset: impl Into<String>,
        at: [i32; 3],
        direction: u8,
    ) -> Self {
        Self {
            key: key.into(),
            source: Source::Template(asset.into()),
            at,
            direction,
        }
    }
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Weighted {
    #[schemars(regex(pattern = "^[a-z][a-z0-9_-]{0,63}$"))]
    pub template: String,
    #[schemars(range(min = 1))]
    pub weight: u16,
}

/// A template is either in the weighted cell draw or capped per biome.
#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct BuildingChoice {
    #[schemars(regex(pattern = "^[a-z][a-z0-9_-]{0,63}$"))]
    pub template: String,
    #[serde(default = "one")]
    #[schemars(range(min = 1))]
    pub weight: u16,
    /// Survey up to this many suitable sites independently of buildingChance.
    #[serde(default)]
    #[schemars(range(min = 1, max = 64))]
    pub max_instances: Option<u16>,
}

fn one() -> u16 {
    1
}

/// Placement requirements shared by all biomes using a building template.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(default, rename_all = "camelCase", deny_unknown_fields)]
pub struct BuildingPlacement {
    /// Maximum relief in Quad layers at candidate sites.
    pub max_elevation_difference: u16,
    /// Allow grading to the entrance height. Otherwise require flat ground.
    pub flatten_terrain: bool,
    /// Distance in plots over which to blend the foundation into terrain.
    #[schemars(range(max = 16))]
    pub blend_radius: u8,
    /// South entrance's X coordinate in the template's authored studs.
    #[schemars(range(min = -32800, max = 32800))]
    pub entrance_x: Option<i32>,
}

impl Default for BuildingPlacement {
    fn default() -> Self {
        Self {
            max_elevation_difference: 6,
            flatten_terrain: true,
            blend_radius: 0,
            entrance_x: None,
        }
    }
}

impl BuildingPlacement {
    fn is_default(&self) -> bool {
        *self == Self::default()
    }

    fn check_entrance(&self, id: &str, biomes: &biome::Biomes) -> Result<(), String> {
        if let (Some(x), Some(bounds)) = (self.entrance_x, biomes.footprints.get(id)) {
            if !(0..bounds.size[0] * biome::TILE).contains(&(x + bounds.offset[0])) {
                return Err(format!("{id}: entranceX outside building footprint"));
            }
        }
        Ok(())
    }

    fn validate(&self) -> Result<(), String> {
        if self.blend_radius > 16 {
            return Err("blendRadius must be 0..16 plots".into());
        }
        if self.entrance_x.is_some_and(|x| x.unsigned_abs() > 32800) {
            return Err("entranceX must be within ±32800 studs".into());
        }
        Ok(())
    }
}

// Serde also accepts positional arrays for structs. In the authoring format
// require named fields, even inside lists. Postcard uses its own wire types.
fn objects<'de, D, T>(d: D) -> Result<Vec<T>, D::Error>
where
    D: serde::Deserializer<'de>,
    T: Deserialize<'de>,
{
    use serde::de::{value::MapAccessDeserializer, MapAccess, Visitor};
    use std::marker::PhantomData;

    struct Named<T>(T);
    struct Fields<T>(PhantomData<T>);

    impl<'de, T: Deserialize<'de>> Visitor<'de> for Fields<T> {
        type Value = Named<T>;
        fn expecting(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
            f.write_str("an object with named fields")
        }
        fn visit_map<M: MapAccess<'de>>(self, map: M) -> Result<Self::Value, M::Error> {
            T::deserialize(MapAccessDeserializer::new(map)).map(Named)
        }
    }

    impl<'de, T: Deserialize<'de>> Deserialize<'de> for Named<T> {
        fn deserialize<S: serde::Deserializer<'de>>(d: S) -> Result<Self, S::Error> {
            d.deserialize_map(Fields(PhantomData))
        }
    }
    Vec::<Named<T>>::deserialize(d).map(|items| items.into_iter().map(|item| item.0).collect())
}

/// Parametric building template. The first design is used in static previews.
#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Generator {
    #[serde(rename = "type")]
    pub kind: frustum_architecture::Kind,
    #[serde(default)]
    pub palette: frustum_architecture::Palette,
    /// Repeating a design increases its probability.
    #[serde(default = "all_doors")]
    #[schemars(length(min = 1, max = 64), inner(range(max = 4)))]
    pub door_designs: Vec<u8>,
}

fn all_doors() -> Vec<u8> {
    (0..frustum_brick::DOOR_DESIGNS.len() as u8).collect()
}

impl Generator {
    fn validate(&self) -> Result<(), String> {
        if !(1..=64).contains(&self.door_designs.len())
            || self
                .door_designs
                .iter()
                .any(|&i| usize::from(i) >= frustum_brick::DOOR_DESIGNS.len())
        {
            return Err("expected 1–64 valid doorDesigns (0–4)".into());
        }
        Ok(())
    }

    pub fn plan(&self, roll: u64) -> frustum_architecture::Plan {
        frustum_architecture::Plan {
            kind: self.kind,
            palette: self.palette,
            door_design: self.door_designs[(roll % self.door_designs.len() as u64) as usize],
            ..Default::default()
        }
    }
}

/// A single definition. All kinds share one namespace. The version belongs
/// to the definition, independent of the release that contains it.
#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "kind", rename_all = "camelCase", deny_unknown_fields)]
pub enum Asset {
    #[schemars(extend("oneOf" = [{"required":["parts"]}, {"required":["generator"]}, {"required":["blueprint"]}]))]
    Template {
        #[schemars(regex(pattern = "^[a-z][a-z0-9_-]{0,63}$"))]
        id: String,
        #[schemars(range(min = 1, max = u32::MAX))]
        version: u32,
        /// Terrain requirements when this template is used as a building.
        #[serde(default, skip_serializing_if = "BuildingPlacement::is_default")]
        placement: BuildingPlacement,
        /// Read the adjacent `<id>.json.gz` resolved model as the template's source.
        #[serde(
            default,
            deserialize_with = "blueprint::flag",
            serialize_with = "blueprint::write_flag",
            skip_serializing_if = "Option::is_none"
        )]
        #[schemars(with = "bool", extend("const" = true))]
        blueprint: Option<Blueprint>,
        /// Supply exactly one of parts, generator or blueprint.
        #[serde(
            default,
            deserialize_with = "template_parts",
            skip_serializing_if = "Vec::is_empty"
        )]
        #[schemars(length(min = 1, max = MAX_PARTS))]
        parts: Vec<Reference>,
        #[serde(
            default,
            deserialize_with = "template_generator",
            skip_serializing_if = "Option::is_none"
        )]
        #[schemars(with = "Generator")]
        generator: Option<Generator>,
    },
    Biome {
        #[schemars(regex(pattern = "^[a-z][a-z0-9_-]{0,63}$"))]
        id: String,
        #[schemars(range(min = 1, max = u32::MAX))]
        version: u32,
        /// Hexadecimal Brick ID of a studded 8x8 Quad brick.
        #[schemars(regex(pattern = "^0[xX][0-9a-fA-F]{16}$"))]
        ground: String,
        /// Terrain, map and optional water rules.
        #[serde(default)]
        world: Box<BiomeSettings>,
        /// Land road material and routing rules. Omit to block generated roads.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        roads: Option<BiomeRoads>,
        /// Inclusive temperature range in degrees Celsius.
        #[schemars(inner(range(min = -50, max = 50)))]
        temperature: [i16; 2],
        /// Inclusive moisture range in percent.
        #[schemars(inner(range(min = 0, max = 100)))]
        moisture: [u8; 2],
        /// Percentage chance of planting vegetation on each plot.
        #[schemars(range(min = 0, max = 100))]
        density: u8,
        /// Percentage of cells to consider for a repeating building in this biome.
        /// Frustum World also checks slope, water, entrance clearance and edits.
        #[serde(
            default,
            rename = "buildingChance",
            skip_serializing_if = "zero_chance"
        )]
        #[schemars(range(min = 0, max = 100))]
        building_chance: u8,
        /// Percentage per plot for small scenery and per 5×5 cell for large scenery.
        #[serde(default, rename = "sceneryChance", skip_serializing_if = "zero_chance")]
        #[schemars(range(min = 0, max = 100))]
        scenery_chance: u8,
        #[serde(default, deserialize_with = "objects")]
        scenery: Vec<Weighted>,
        #[serde(default, deserialize_with = "objects")]
        vegetation: Vec<Weighted>,
        #[serde(default, deserialize_with = "objects")]
        buildings: Vec<BuildingChoice>,
    },
}

// Missing sources are distinct from an explicitly empty list or null generator.
fn template_parts<'de, D: serde::Deserializer<'de>>(d: D) -> Result<Vec<Reference>, D::Error> {
    let parts = objects(d)?;
    if parts.is_empty() {
        return Err(serde::de::Error::custom("template parts must not be empty"));
    }
    Ok(parts)
}

fn template_generator<'de, D: serde::Deserializer<'de>>(
    d: D,
) -> Result<Option<Generator>, D::Error> {
    Generator::deserialize(d).map(Some)
}

fn zero_chance(chance: &u8) -> bool {
    *chance == 0
}

impl Asset {
    pub fn id(&self) -> &str {
        match self {
            Self::Template { id, .. } | Self::Biome { id, .. } => id,
        }
    }
    pub fn version(&self) -> u32 {
        match self {
            Self::Template { version, .. } | Self::Biome { version, .. } => *version,
        }
    }
    pub fn kind(&self) -> &'static str {
        match self {
            Self::Template { .. } => "template",
            Self::Biome { .. } => "biome",
        }
    }
    fn check(&self) -> Result<(), String> {
        if !valid_id(self.id()) {
            return Err(format!(
                "Invalid asset id {:?}. Use 1–64 lowercase letters, digits, hyphens or underscores, starting with a letter. Avoid device names.",
                self.id()
            ));
        }
        if let Self::Template { placement, .. } = self {
            placement
                .validate()
                .map_err(|why| format!("{}: {why}", self.id()))?;
        }
        if self.version() == 0 {
            return Err(format!("{} needs a positive version", self.id()));
        }
        Ok(())
    }
}

type Assets = BTreeMap<String, Asset>;
type Resolved = BTreeMap<String, Arc<[Placement]>>;

/// Immutable, validated graph of authoring definitions and their expanded placements.
#[derive(Debug, Default)]
pub struct Registry {
    assets: Assets,
    resolved: Resolved,
    biomes: biome::Biomes,
}

impl Registry {
    /// Validate every definition, including templates that reference other templates.
    pub fn new(definitions: impl IntoIterator<Item = Asset>) -> Result<Self, String> {
        let mut assets = Assets::new();
        for asset in definitions {
            asset.check()?;
            if assets.len() >= MAX_ASSETS {
                return Err(format!("Too many assets (limit {MAX_ASSETS})"));
            }
            if let Some(old) = assets.insert(asset.id().to_owned(), asset) {
                return Err(format!("Duplicate asset id {:?}", old.id()));
            }
        }
        let resolved = resolve::resolve(&assets)?;
        let biomes = biome::prepare(&assets, &resolved)?;
        for (id, asset) in &assets {
            if let Asset::Template { placement, .. } = asset {
                placement.check_entrance(id, &biomes)?;
            }
        }
        Ok(Self {
            assets,
            resolved,
            biomes,
        })
    }

    /// Load the working JSON definitions in templates/ and biomes/.
    #[cfg(not(target_arch = "wasm32"))]
    pub fn load(root: impl AsRef<Path>) -> Result<Self, String> {
        store::load(root.as_ref())
    }

    pub fn iter(&self) -> impl ExactSizeIterator<Item = &Asset> {
        self.assets.values()
    }
    pub fn get(&self, id: &str) -> Option<&Asset> {
        self.assets.get(id)
    }

    /// Look up the already expanded parts of a template.
    pub fn resolve(&self, id: &str) -> Result<&[Placement], String> {
        self.resolved
            .get(id)
            .map(AsRef::as_ref)
            .ok_or_else(|| format!("Unknown template {id:?}"))
    }

    /// Sample 1–16 by 1–16 plots. Origin is in world plots, returned positions
    /// are local to the origin. None selects biomes from the climate fields.
    pub fn preview(
        &self,
        biome: Option<&str>,
        seed: u32,
        origin: [i32; 2],
        size: [u8; 2],
    ) -> Result<Vec<Placement>, String> {
        biome::generate(&self.biomes, &self.resolved, biome, seed, origin, size)
    }
}

/// JSON Schema for a single authoring file, also exposed through MCP.
pub fn schema() -> schemars::Schema {
    schemars::schema_for!(Asset)
}
