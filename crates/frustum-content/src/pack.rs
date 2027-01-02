//! Runtime data contains final placements. No JSON reader, mesh build or
//! recursive template expansion is needed to look up a published template.

use crate::{
    biome, valid_id, Asset, Assets, Placement, Registry, Resolved, Weighted, MAX_ASSETS, MAX_PARTS,
};
use frustum_brick::id::BrickId;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

const MAGIC: &[u8] = b"FRCP\x0F";
pub(crate) const MAX_BYTES: usize = 128 * 1024 * 1024;

// Postcard uses numeric enum tags. Keep this layout separate from the
// internally tagged JSON schema. Bump MAGIC when changing the wire layout.
#[derive(Serialize, Deserialize)]
enum Entry<'a> {
    Template(
        Vec<Placement>,
        Option<crate::Generator>,
        crate::BuildingPlacement,
    ),
    Blueprint(#[serde(borrow)] &'a [u8], crate::BuildingPlacement),
    Biome {
        ground: u64,
        world: Box<crate::BiomeSettings>,
        roads: Option<crate::BiomeRoads>,
        temperature: [i16; 2],
        moisture: [u8; 2],
        density: u8,
        building_chance: u8,
        scenery_chance: u8,
        scenery: Vec<Weighted>,
        vegetation: Vec<Weighted>,
        buildings: Vec<crate::BuildingChoice>,
    },
}

type Entries<'a> = BTreeMap<String, (u32, Entry<'a>)>;

impl Registry {
    /// Compile validated definitions to a deterministic, versioned Postcard pack.
    pub fn compile(&self) -> Result<Vec<u8>, String> {
        let mut entries = Entries::new();
        for asset in self.iter() {
            let id = asset.id();
            let entry = match asset {
                Asset::Template {
                    generator,
                    placement,
                    blueprint,
                    ..
                } => match blueprint {
                    Some(source) => Entry::Blueprint(&source.data, *placement),
                    None => {
                        Entry::Template(self.resolved[id].to_vec(), generator.clone(), *placement)
                    }
                },
                Asset::Biome {
                    ground,
                    world,
                    roads,
                    temperature,
                    moisture,
                    density,
                    building_chance,
                    scenery_chance,
                    scenery,
                    vegetation,
                    buildings,
                    ..
                } => Entry::Biome {
                    world: world.clone(),
                    roads: *roads,
                    ground: ground.parse::<BrickId>().map_err(|e| e.to_string())?.raw(),
                    temperature: *temperature,
                    moisture: *moisture,
                    density: *density,
                    building_chance: *building_chance,
                    scenery_chance: *scenery_chance,
                    scenery: scenery.clone(),
                    vegetation: vegetation.clone(),
                    buildings: buildings.clone(),
                },
            };
            entries.insert(id.to_owned(), (asset.version(), entry));
        }
        let data = postcard::to_allocvec(&entries).map_err(|e| e.to_string())?;
        if data.len() + MAGIC.len() + 4 > MAX_BYTES {
            return Err("Compiled pack exceeds 128 MiB".into());
        }
        let mut bytes = Vec::with_capacity(MAGIC.len() + 4 + data.len());
        bytes.extend(MAGIC);
        bytes.extend(crc32fast::hash(&data).to_le_bytes());
        bytes.extend(data);
        Ok(bytes)
    }
}

/// Identity of one definition pinned in a runtime pack.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Metadata {
    pub kind: &'static str,
    pub version: u32,
}

/// Read-only release for the game or browser. Load once and reuse across chunks.
#[derive(Debug)]
pub struct Pack {
    checksum: u32,
    index: BTreeMap<String, Metadata>,
    resolved: Resolved,
    biomes: biome::Biomes,
    generators: BTreeMap<String, crate::Generator>,
    placements: BTreeMap<String, crate::BuildingPlacement>,
}

impl Pack {
    /// Read a pack produced by [Registry::compile]. The checksum detects
    /// accidental corruption. Only load packs from a trusted publisher.
    pub fn from_bytes(bytes: &[u8]) -> Result<Self, String> {
        if bytes.len() > MAX_BYTES {
            return Err("Pack exceeds 128 MiB".into());
        }
        let (checksum, data) = bytes
            .strip_prefix(MAGIC)
            .and_then(|b| b.split_at_checked(4))
            .ok_or("Unsupported or truncated Frustum content pack")?;
        let actual = crc32fast::hash(data);
        if checksum != actual.to_le_bytes() {
            return Err("Content pack checksum mismatch".into());
        }
        let (entries, tail) =
            postcard::take_from_bytes::<Entries>(data).map_err(|e| e.to_string())?;
        if !tail.is_empty() || entries.len() > MAX_ASSETS {
            return Err("Invalid content pack".into());
        }
        let mut index = BTreeMap::new();
        let mut resolved = Resolved::new();
        let mut definitions = Assets::new();
        let mut placements = BTreeMap::new();

        for (id, (version, entry)) in entries {
            if !valid_id(&id) || version == 0 {
                return Err(format!("Invalid pack entry {id:?}"));
            }
            let kind = match &entry {
                Entry::Template(_, _, placement) | Entry::Blueprint(_, placement) => {
                    placement.validate()?;
                    placements.insert(id.clone(), *placement);
                    "template"
                }
                Entry::Biome { .. } => "biome",
            };
            index.insert(id.clone(), Metadata { kind, version });
            let parts = match entry {
                Entry::Blueprint(data, _) => {
                    resolved.insert(id, crate::Blueprint::unpack(data)?);
                    continue;
                }
                Entry::Template(parts, generator, placement) => {
                    if let Some(generator) = generator {
                        generator.validate()?;
                        definitions.insert(
                            id.clone(),
                            Asset::Template {
                                id: id.clone(),
                                version,
                                generator: Some(generator),
                                blueprint: None,
                                placement,
                                parts: Vec::new(),
                            },
                        );
                    }
                    parts
                }
                Entry::Biome {
                    ground,
                    world,
                    roads,
                    building_chance,
                    scenery_chance,
                    scenery,
                    temperature,
                    moisture,
                    density,
                    vegetation,
                    buildings,
                } => {
                    definitions.insert(
                        id.clone(),
                        Asset::Biome {
                            roads,
                            building_chance,
                            scenery_chance,
                            scenery,
                            id,
                            version,
                            world,
                            ground: format!("0x{ground:016X}"),
                            temperature,
                            moisture,
                            density,
                            vegetation,
                            buildings,
                        },
                    );
                    continue;
                }
            };
            if parts.is_empty() || parts.len() > MAX_PARTS {
                return Err(format!("Bad placement count for {id}"));
            }
            if parts.windows(2).any(|pair| pair[0].key >= pair[1].key) {
                return Err(format!("Duplicate or out of order placement key in {id}"));
            }
            for p in &parts {
                if !p.at.iter().all(|v| (-32800..=32800).contains(v)) {
                    return Err(format!("Invalid placement in {id}"));
                }
                BrickId::try_from(p.brick_id)
                    .map_err(|e| e.to_string())?
                    .brick()
                    .map_err(|e| e.to_string())?;
            }
            resolved.insert(id, parts.into());
        }
        let biomes = biome::prepare(&definitions, &resolved)?;
        for (name, placement) in &placements {
            placement.check_entrance(name, &biomes)?;
        }
        let generators = definitions
            .into_iter()
            .filter_map(|(id, asset)| match asset {
                Asset::Template {
                    generator: Some(g), ..
                } => Some((id, g)),
                _ => None,
            })
            .collect();
        Ok(Self {
            checksum: actual,
            generators,
            placements,
            index,
            resolved,
            biomes,
        })
    }

    /// CRC32 of the payload for detecting accidental changes between releases.
    pub fn checksum(&self) -> u32 {
        self.checksum
    }

    /// Biome IDs in stable order with their generation settings.
    pub fn biomes(&self) -> impl Iterator<Item = (&str, &crate::BiomeSettings)> {
        self.biomes.iter()
    }

    pub fn biome(&self, id: &str) -> Option<&crate::BiomeSettings> {
        self.biomes.settings(id)
    }

    pub fn surface(&self, id: &str) -> Option<&crate::SurfaceSettings> {
        self.biomes.surface(id)
    }

    pub fn surfaces(&self) -> impl Iterator<Item = (&str, &crate::SurfaceSettings)> {
        self.biomes.surfaces()
    }

    pub fn map_color(&self, id: &str) -> Option<[u8; 3]> {
        self.biomes.color(id)
    }

    pub fn water_biome(&self) -> Option<(&str, &crate::WaterSettings)> {
        self.biomes.water()
    }

    pub fn variable_regions(&self) -> bool {
        self.biomes.variable_regions
    }

    /// The winning land climate, memoized once per integer climate pair per pack.
    pub fn land_biome(
        &self,
        temperature: i16,
        moisture: u8,
    ) -> Option<(&str, &crate::BiomeSettings)> {
        self.biomes.land(temperature, moisture)
    }

    /// Chance of a building site per 8×8 plot cell, as a percentage. Defaults to zero.
    pub fn building_chance(&self, biome: &str) -> u8 {
        self.biomes.building_chance(biome)
    }

    /// Choose a building by cumulative weight in stable template ID order.
    pub fn building(&self, biome: &str, roll: u64) -> Option<&str> {
        self.biomes.building(biome, roll)
    }

    pub fn building_templates(&self) -> impl Iterator<Item = &str> {
        self.biomes.building_templates()
    }

    /// Building templates eligible for an uncapped cell draw.
    pub fn repeating_building_templates(&self) -> impl Iterator<Item = &str> {
        self.biomes.repeating_building_templates()
    }

    /// Biome, template and maximum count for each independent site survey.
    pub fn limited_buildings(&self) -> impl Iterator<Item = (&str, &str, u16)> {
        self.biomes.limited_buildings()
    }

    pub fn placement(&self, id: &str) -> crate::BuildingPlacement {
        self.placements.get(id).copied().unwrap_or_default()
    }

    pub fn generator(&self, id: &str) -> Option<&crate::Generator> {
        self.generators.get(id)
    }

    /// Select a loaded candidate by climate using the same scoring as preview.
    /// Clamp to -50..50 °C and 0..100% moisture. Ties use the lowest asset ID.
    pub fn closest_biome<'a>(
        &self,
        candidates: &[&'a str],
        temperature: i16,
        moisture: u8,
    ) -> Option<&'a str> {
        self.biomes.closest(candidates, temperature, moisture)
    }

    /// Sample a single biome plot without allocating placement keys or cloning parts.
    pub fn sample_plot(
        &self,
        biome: &str,
        seed: u32,
        coord: [i32; 2],
    ) -> Result<crate::Sample<'_>, String> {
        self.biomes.sample_plot(&self.resolved, biome, seed, coord)
    }

    /// Pre-resolved root, channel and outlet indices for this biome.
    pub fn formation_groups(&self, id: &str) -> &[crate::FormationGroup] {
        self.biomes.groups(id)
    }

    /// Names of all templates that can be selected in this biome.
    pub fn biome_templates(&self, id: &str) -> Result<impl Iterator<Item = &str>, String> {
        self.biomes.templates(id)
    }

    /// A large template's candidate site. Small features remain independent.
    pub fn scenery_at(&self, biome: &str, seed: u32, plot: [i32; 2]) -> Option<crate::Scenery<'_>> {
        self.biomes.scenery_at(biome, seed, plot, 100)
    }

    /// Scale only the placement grid of arch formations. All template
    /// footprints and ordinary weighted scenery stay in world units.
    pub fn scenery_at_scale(
        &self,
        biome: &str,
        seed: u32,
        plot: [i32; 2],
        percent: u16,
    ) -> Option<crate::Scenery<'_>> {
        self.biomes
            .scenery_at(biome, seed, plot, percent.clamp(50, 200))
    }

    pub fn footprint(&self, id: &str) -> Result<crate::Footprint, String> {
        if let Some(bounds) = self.biomes.footprints.get(id) {
            return Ok(*bounds);
        }
        biome::footprint(self.resolve(id)?)
    }

    /// Center an explicit single-plot template. Use footprint for larger sites.
    pub fn feature<'a>(&'a self, id: &str) -> Result<crate::Feature<'a>, String> {
        let (id, _) = self
            .index
            .get_key_value(id)
            .filter(|(_, info)| info.kind == "template")
            .ok_or_else(|| format!("Unknown template {id:?}"))?;
        let parts = self.resolve(id)?;
        Ok(crate::Feature {
            id,
            parts,
            offset: biome::center(parts)?,
        })
    }

    /// Iterate over asset IDs with their pinned source versions.
    pub fn index(&self) -> &BTreeMap<String, Metadata> {
        &self.index
    }

    pub fn resolve(&self, id: &str) -> Result<&[Placement], String> {
        self.resolved
            .get(id)
            .map(AsRef::as_ref)
            .ok_or_else(|| format!("Unknown template {id:?}"))
    }

    /// Share a resolved template with caches that outlive a pack snapshot.
    pub fn shared_parts(&self, id: &str) -> Result<std::sync::Arc<[Placement]>, String> {
        self.resolved
            .get(id)
            .cloned()
            .ok_or_else(|| format!("Unknown template {id:?}"))
    }

    /// Same deterministic sampling as [Registry::preview].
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
