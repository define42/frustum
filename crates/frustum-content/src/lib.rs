//! Reusable Frustum content. Author JSON with a [Store], resolve the entire
//! reference graph with a [Registry], then ship a precompiled [Pack].
#![forbid(unsafe_code)]

mod biome;
mod door;
mod formation;
mod merge;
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

pub use biome::{Feature, Footprint, Sample, Scenery, MAX_SCENERY_PLOTS};
pub use formation::{Formation, FormationGroup, FormationKind, LakeCave, SurfaceSettings};
pub use merge::{
    join_cells, merge_bricks, merge_chunk_bricks, pack_cells, repack_chunk_bricks, sweep_cells,
};
pub use pack::{Metadata, Pack};
pub use particle::{Particle, ParticleShape, ParticleSource, ParticleTime, ParticleValue};
pub use settings::{
    BiomeSettings, Habitat, HouseStyle, Hydrology, TerrainSmoothing, Underwater, WaterSettings,
    MAX_ELEVATION, MIN_ELEVATION,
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

/// A single definition. All kinds share one namespace. The version belongs
/// to the definition, independent of the release that contains it.
#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "kind", rename_all = "camelCase", deny_unknown_fields)]
pub enum Asset {
    Template {
        #[schemars(regex(pattern = "^[a-z][a-z0-9_-]{0,63}$"))]
        id: String,
        #[schemars(range(min = 1, max = u32::MAX))]
        version: u32,
        #[serde(deserialize_with = "objects")]
        #[schemars(length(min = 1, max = MAX_PARTS))]
        parts: Vec<Reference>,
    },
    Biome {
        #[schemars(regex(pattern = "^[a-z][a-z0-9_-]{0,63}$"))]
        id: String,
        #[schemars(range(min = 1, max = u32::MAX))]
        version: u32,
        /// Hexadecimal Brick ID of a studded 8x8 Quad brick.
        #[schemars(regex(pattern = "^0[xX][0-9a-fA-F]{16}$"))]
        ground: String,
        /// Terrain, map, architecture and optional water rules.
        #[serde(default)]
        world: Box<BiomeSettings>,
        /// Inclusive temperature range in degrees Celsius.
        #[schemars(inner(range(min = -50, max = 50)))]
        temperature: [i16; 2],
        /// Inclusive moisture range in percent.
        #[schemars(inner(range(min = 0, max = 100)))]
        moisture: [u8; 2],
        /// Percentage chance of planting or building on each plot.
        #[schemars(range(min = 0, max = 100))]
        density: u8,
        /// Percentage of chunks to consider for a walk-in house in this biome.
        /// Frustum World also checks slope, water, entrance clearance and edits.
        #[serde(default, rename = "houseChance", skip_serializing_if = "no_houses")]
        #[schemars(range(min = 0, max = 100))]
        house_chance: u8,
        #[serde(default, deserialize_with = "objects")]
        vegetation: Vec<Weighted>,
        #[serde(default, deserialize_with = "objects")]
        buildings: Vec<Weighted>,
    },
}

fn no_houses(chance: &u8) -> bool {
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
        if self.version() == 0 {
            return Err(format!("{} needs a positive version", self.id()));
        }
        Ok(())
    }
}

/// A resolved placement. Keys use slash-separated reference names. Reordering
/// declarations does not change placement identity. The numeric ID is for Rust
/// and Postcard. Use BrickId::to_string for JavaScript/JSON interchange.
#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub struct Placement {
    /// Runtime clockwise quarter-turn about a door hinge. Saved in the building
    /// plan, never in the catalogue, mounting ID or Postcard pack.
    #[serde(skip)]
    pub swing: i8,
    pub key: String,
    pub brick_id: u64,
    pub at: [i32; 3],
}

type Assets = BTreeMap<String, Asset>;
type Resolved = BTreeMap<String, Vec<Placement>>;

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
            .map(Vec::as_slice)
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
