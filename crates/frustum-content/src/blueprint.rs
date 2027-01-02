//! A resolved model can supply the parts of any template. Keep the source
//! file outside the JSON definition and include its geometry in the pack.
use crate::{Placement, MAX_PARTS};
use frustum_brick::{id::BrickId, Shape};
use serde::{Deserialize, Serialize};
use std::sync::{Arc, Mutex};

/// Loaded model source. Cloning a draft shares the immutable geometry.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Blueprint {
    pub(crate) data: Arc<[u8]>,
    pub(crate) parts: Arc<[Placement]>,
    #[cfg(not(target_arch = "wasm32"))]
    pub(crate) source_size: usize,
}

pub(crate) fn flag<'de, D: serde::Deserializer<'de>>(d: D) -> Result<Option<Blueprint>, D::Error> {
    if !bool::deserialize(d)? {
        return Err(serde::de::Error::custom("expected blueprint: true"));
    }
    Ok(Some(Blueprint::default()))
}

pub(crate) fn write_flag<S: serde::Serializer>(
    _: &Option<Blueprint>,
    s: S,
) -> Result<S::Ok, S::Error> {
    s.serialize_bool(true)
}

// Models often contain tens of thousands of repeated designs. Encode each
// design once and derive stable placement keys from numeric instance IDs.
#[derive(Serialize, Deserialize)]
struct Model {
    designs: Vec<u64>,
    parts: Vec<(u64, u32, [i32; 3])>,
}

impl Model {
    fn resolve(self) -> Result<Arc<[Placement]>, String> {
        if self.parts.is_empty()
            || self.parts.len() > MAX_PARTS
            || self.designs.len() > self.parts.len()
        {
            return Err("Invalid blueprint size".into());
        }
        for &raw in &self.designs {
            let shape = BrickId::try_from(raw)
                .map_err(|why| why.to_string())?
                .brick()
                .map_err(|why| why.to_string())?
                .shape;
            if shape == Shape::Minifigure {
                return Err("Remove minifigures from the static blueprint".into());
            }
        }
        let mut out = Vec::with_capacity(self.parts.len());
        for (index, (instance, design, at)) in self.parts.into_iter().enumerate() {
            if instance > 9_007_199_254_740_991 || at.iter().any(|v| v.unsigned_abs() > 32800) {
                return Err("Invalid blueprint placement".into());
            }
            out.push(Placement {
                // Zero encodes an absent instance ID. Keep positional keys
                // distinct when only some parts have editor-assigned IDs.
                key: if instance == 0 {
                    format!("i{index}")
                } else {
                    format!("p{instance}")
                },
                brick_id: *self
                    .designs
                    .get(design as usize)
                    .ok_or("Unknown blueprint design")?,
                at,
                swing: 0,
            });
        }
        out.sort_unstable_by(|a, b| a.key.cmp(&b.key));
        if out.windows(2).any(|p| p[0].key == p[1].key) {
            return Err("Duplicate blueprint instanceId".into());
        }
        Ok(out.into())
    }
}

impl Blueprint {
    pub(crate) fn unpack(data: &[u8]) -> Result<Arc<[Placement]>, String> {
        // Streamed snapshots often reload the same immutable design. Share
        // only an exact byte match and retain at most one decoded model.
        static LAST: Mutex<Option<Blueprint>> = Mutex::new(None);
        let mut last = LAST.lock().expect("blueprint cache");
        if let Some(hit) = last.as_ref().filter(|b| b.data.as_ref() == data) {
            return Ok(hit.parts.clone());
        }
        let (model, tail) = postcard::take_from_bytes::<Model>(data).map_err(|e| e.to_string())?;
        if !tail.is_empty() {
            return Err("Trailing blueprint data".into());
        }
        let parts = model.resolve()?;
        *last = Some(Self {
            data: data.into(),
            parts: parts.clone(),
            ..Default::default()
        });
        Ok(parts)
    }
}

#[cfg(not(target_arch = "wasm32"))]
mod source {
    use super::*;
    use std::{collections::BTreeMap, io::Read};

    #[derive(Deserialize)]
    struct Source {
        version: u32,
        groups: Option<serde::de::IgnoredAny>,
        parts: Vec<Part>,
    }

    #[derive(Deserialize)]
    #[serde(rename_all = "camelCase", deny_unknown_fields)]
    struct Part {
        instance_id: Option<u64>,
        brick_id: String,
        at: [i32; 3],
    }

    impl Blueprint {
        pub(crate) fn read(bytes: &[u8], limit: usize) -> Result<Self, String> {
            // Validate and compress once, even when the editor compares
            // the working tree again before saving or publishing.
            static LAST: Mutex<Option<(Vec<u8>, Blueprint)>> = Mutex::new(None);
            let mut last = LAST.lock().expect("blueprint source cache");
            if let Some((_, hit)) = last
                .as_ref()
                .filter(|(key, b)| key == bytes && b.source_size <= limit)
            {
                return Ok(hit.clone());
            }
            let mut decoded = Vec::new();
            let mut gzip = flate2::bufread::GzDecoder::new(bytes);
            gzip.by_ref()
                .take(limit as u64 + 1)
                .read_to_end(&mut decoded)
                .map_err(|e| e.to_string())?;
            if decoded.len() > limit || !gzip.into_inner().is_empty() {
                return Err("Oversized or trailing blueprint data".into());
            }
            let source: Source = serde_json::from_slice(&decoded).map_err(|e| e.to_string())?;
            if source.version != 1
                || source.groups.is_some()
                || !(1..=MAX_PARTS).contains(&source.parts.len())
            {
                return Err(format!(
                    "Expected version 1 with 1–{MAX_PARTS} resolved parts"
                ));
            }
            let floor = source.parts.iter().map(|p| p.at[1]).min().unwrap();
            let mut palette = BTreeMap::new();
            let mut model = Model {
                designs: Vec::new(),
                parts: Vec::with_capacity(source.parts.len()),
            };
            for part in source.parts {
                if part.instance_id == Some(0) {
                    return Err("Blueprint instanceId must be positive".into());
                }
                let mut at = part.at;
                if at.iter().any(|v| v.unsigned_abs() > 32800) {
                    return Err("Blueprint coordinates must be within ±32800".into());
                }
                at[1] -= floor;
                let id = part
                    .brick_id
                    .parse::<BrickId>()
                    .map_err(|e| e.to_string())?;
                let design = palette.entry(id.raw()).or_insert_with(|| {
                    model.designs.push(id.raw());
                    (model.designs.len() - 1) as u32
                });
                model
                    .parts
                    .push((part.instance_id.unwrap_or(0), *design, at));
            }
            let data = postcard::to_allocvec(&model).map_err(|e| e.to_string())?;
            let result = Self {
                parts: model.resolve()?,
                data: data.into(),
                source_size: decoded.len(),
            };
            *last = Some((bytes.to_vec(), result.clone()));
            Ok(result)
        }
    }
}
