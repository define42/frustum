//! Runtime data contains final placements. No JSON reader, mesh build or
//! recursive template expansion is needed to look up a published template.

use crate::{
    biome, valid_id, Asset, Assets, Placement, Registry, Resolved, Weighted, MAX_ASSETS, MAX_PARTS,
};
use frustum_brick::id::BrickId;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

const MAGIC: &[u8] = b"FRCP\x01";
const WITH_HOUSES: &[u8] = b"FRCP\x02";
pub(crate) const MAX_BYTES: usize = 128 * 1024 * 1024;

// Postcard uses numeric enum tags. Keep this layout separate from the
// internally tagged JSON schema. Bump MAGIC when changing the wire layout.
#[derive(Serialize, Deserialize)]
enum Entry {
    Brick(u64),
    Template(Vec<Placement>),
    Biome {
        ground: String,
        temperature: [i16; 2],
        moisture: [u8; 2],
        density: u8,
        vegetation: Vec<Weighted>,
        buildings: Vec<Weighted>,
    },
}

type Entries = BTreeMap<String, (u32, Entry)>;

impl Registry {
    /// Compile validated definitions to a deterministic, versioned Postcard pack.
    pub fn compile(&self) -> Result<Vec<u8>, String> {
        let mut houses = BTreeMap::new();
        let entries: Entries = self
            .iter()
            .map(|asset| {
                let id = asset.id();
                let entry = match asset {
                    Asset::Brick { .. } => Entry::Brick(self.resolved[id][0].brick_id),
                    Asset::Template { .. } => Entry::Template(self.resolved[id].clone()),
                    Asset::Biome {
                        ground,
                        temperature,
                        moisture,
                        density,
                        vegetation,
                        buildings,
                        house_chance,
                        ..
                    } => {
                        if *house_chance > 0 {
                            houses.insert(id, *house_chance);
                        }
                        Entry::Biome {
                            ground: ground.clone(),
                            temperature: *temperature,
                            moisture: *moisture,
                            density: *density,
                            vegetation: vegetation.clone(),
                            buildings: buildings.clone(),
                        }
                    }
                };
                (id.to_owned(), (asset.version(), entry))
            })
            .collect();
        // Preserve v1 checksums for libraries without houses. V2 appends a
        // sparse table of biome rules to the original entries.
        let (magic, data) = if houses.is_empty() {
            (MAGIC, postcard::to_allocvec(&entries))
        } else {
            (WITH_HOUSES, postcard::to_allocvec(&(entries, houses)))
        };
        let data = data.map_err(|e| e.to_string())?;
        if data.len() + MAGIC.len() + 4 > MAX_BYTES {
            return Err("Compiled pack exceeds 128 MiB".into());
        }
        let mut bytes = Vec::with_capacity(MAGIC.len() + 4 + data.len());
        bytes.extend(magic);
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
}

impl Pack {
    /// Read a pack produced by [Registry::compile]. The checksum detects
    /// accidental corruption. Only load packs from a trusted publisher.
    pub fn from_bytes(bytes: &[u8]) -> Result<Self, String> {
        if bytes.len() > MAX_BYTES {
            return Err("Pack exceeds 128 MiB".into());
        }
        let has_houses = bytes.starts_with(WITH_HOUSES);
        let (checksum, data) = bytes
            .strip_prefix(if has_houses { WITH_HOUSES } else { MAGIC })
            .and_then(|b| b.split_at_checked(4))
            .ok_or("Unsupported or truncated Frustum content pack")?;
        let actual = crc32fast::hash(data);
        if checksum != actual.to_le_bytes() {
            return Err("Content pack checksum mismatch".into());
        }
        let (entries, tail) =
            postcard::take_from_bytes::<Entries>(data).map_err(|e| e.to_string())?;
        let (mut houses, tail) = if has_houses {
            postcard::take_from_bytes::<BTreeMap<String, u8>>(tail).map_err(|e| e.to_string())?
        } else {
            (BTreeMap::new(), tail)
        };
        if !tail.is_empty() || entries.len() > MAX_ASSETS {
            return Err("Invalid content pack".into());
        }
        let mut index = BTreeMap::new();
        let mut resolved = Resolved::new();
        let mut biomes = Assets::new();
        for (id, (version, entry)) in entries {
            if !valid_id(&id) || version == 0 {
                return Err(format!("Invalid pack entry {id:?}"));
            }
            let kind = match &entry {
                Entry::Brick(_) => "brick",
                Entry::Template(_) => "template",
                Entry::Biome { .. } => "biome",
            };
            index.insert(id.clone(), Metadata { kind, version });
            let parts = match entry {
                Entry::Brick(brick_id) => vec![Placement {
                    swing: 0,
                    key: id.clone(),
                    brick_id,
                    at: [0; 3],
                }],
                Entry::Template(parts) => parts,
                Entry::Biome {
                    ground,
                    temperature,
                    moisture,
                    density,
                    vegetation,
                    buildings,
                } => {
                    biomes.insert(
                        id.clone(),
                        Asset::Biome {
                            house_chance: houses.remove(&id).unwrap_or_default(),
                            id,
                            version,
                            ground,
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
            resolved.insert(id, parts);
        }
        if !houses.is_empty() {
            return Err("Unknown biome in house rules".into());
        }
        let biomes = biome::prepare(&biomes, &resolved, |id| index.get(id).map(|m| m.kind))?;
        Ok(Self {
            checksum: actual,
            index,
            resolved,
            biomes,
        })
    }

    /// CRC32 of the payload for detecting accidental changes between releases.
    pub fn checksum(&self) -> u32 {
        self.checksum
    }

    /// Chance of a house site per chunk, as a percentage. Defaults to zero.
    pub fn house_chance(&self, biome: &str) -> u8 {
        self.biomes.house_chance(biome)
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

    /// Names of all templates that can be selected in this biome.
    pub fn biome_templates(&self, id: &str) -> Result<impl Iterator<Item = &str>, String> {
        self.biomes.templates(id)
    }

    /// Center an explicit template using the same bounds as a biome feature.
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
            .map(Vec::as_slice)
            .ok_or_else(|| format!("Expected a brick or template, got {id:?}"))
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
