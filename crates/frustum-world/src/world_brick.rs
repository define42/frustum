//! Identity of a placed brick within one world revision.
use crate::{absolute_y, Chunk, Column, ShoreBrick, PLOT_STUDS, STUDS};
use frustum_brick::{id::BrickId, Shape};
use frustum_content::Placement;
use serde::{Deserialize, Serialize};
use std::collections::HashSet;

// Door placements reserve their first Quad for an optional threshold.
// Address the installed panel at its bottom layer, even without a tile.
// Never apply the transient swing or the renderer's fractional hinge offset.
pub(super) fn local_anchor(part: &Placement) -> Option<[i32; 3]> {
    let [x, y, z] = part.at;
    let door = BrickId::try_from(part.brick_id).ok()?.decode().shape_type == Shape::Door as u8;
    Some([x, y.checked_add(i32::from(door))?, z])
}

/// Minimum mounting corner in world studs (X/Z) and Quads above bedrock (Y).
/// The final design includes rotation. A door's swing leaves its mount unchanged.
/// Compare only the anchor for occupancy, and all four fields for an exact match.
#[derive(
    Clone,
    Copy,
    Debug,
    Eq,
    PartialEq,
    Hash,
    Ord,
    PartialOrd,
    Serialize,
    Deserialize,
    schemars::JsonSchema,
)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct WorldBrickId {
    pub x: i64,
    pub y: u32,
    pub z: i64,
    #[serde(with = "design")]
    #[schemars(with = "String")]
    pub brick_id: u64,
}

// Preserve all 64 bits in browser JSON. Binary formats retain the raw integer.
mod design {
    use super::*;
    use serde::{Deserializer, Serializer};

    pub fn serialize<S: Serializer>(raw: &u64, s: S) -> Result<S::Ok, S::Error> {
        if s.is_human_readable() {
            s.serialize_str(&format!("0x{raw:016X}"))
        } else {
            s.serialize_u64(*raw)
        }
    }

    pub fn deserialize<'de, D: Deserializer<'de>>(d: D) -> Result<u64, D::Error> {
        let id = if d.is_human_readable() {
            String::deserialize(d)?.parse::<BrickId>()
        } else {
            BrickId::try_from(u64::deserialize(d)?)
        };
        id.map(BrickId::raw).map_err(serde::de::Error::custom)
    }
}

impl WorldBrickId {
    pub fn anchor(self) -> (i64, u32, i64) {
        (self.x, self.y, self.z)
    }

    /// Convert an owned entry from World::plot. Invalid designs, out-of-bounds
    /// heights and foreign anchors have no physical address in this plot.
    pub fn from_plot(plot: [i32; 2], part: &Placement) -> Option<Self> {
        Self::from_local(plot, PLOT_STUDS, part)
    }

    /// Convert an owned entry from World::chunk, with the same limits as from_plot.
    pub fn from_chunk(chunk: [i32; 2], part: &Placement) -> Option<Self> {
        Self::from_local(chunk, STUDS, part)
    }

    fn from_local([cx, cz]: [i32; 2], size: i32, part: &Placement) -> Option<Self> {
        let [x, y, z] = local_anchor(part)?;
        if !(0..size).contains(&x) || !(0..size).contains(&z) {
            return None;
        }
        Some(Self {
            x: i64::from(cx) * i64::from(size) + i64::from(x),
            y: absolute_y(y)?.into(),
            z: i64::from(cz) * i64::from(size) + i64::from(z),
            brick_id: part.brick_id,
        })
    }
}

impl Chunk {
    /// One identity per exported part, in exactly the same order.
    pub fn brick_ids(&self) -> impl ExactSizeIterator<Item = WorldBrickId> + '_ {
        self.parts
            .iter()
            .map(|p| WorldBrickId::from_chunk(self.coord, p).expect("validated chunk placement"))
    }

    /// Keep a placement and its identity together when filtering or picking.
    pub fn bricks(&self) -> impl ExactSizeIterator<Item = (&Placement, WorldBrickId)> + '_ {
        self.parts.iter().zip(self.brick_ids())
    }
}

pub(super) fn check_unique(parts: &[Placement]) -> Result<(), String> {
    let mut anchors = HashSet::with_capacity(parts.len());
    for part in parts {
        let at = local_anchor(part).ok_or("Invalid template brick")?;
        if !anchors.insert(at) {
            return Err(format!("{}: duplicate brick anchor {at:?}", part.key));
        }
    }
    Ok(())
}

impl Column<'_> {
    // Every plot owns a disjoint horizontal rectangle, including for pieces
    // extending into other plots. Checking local anchors suffices across chunks.
    pub(super) fn check_anchors(
        &self,
        plot: [i32; 2],
        layers: &[ShoreBrick],
    ) -> Result<(), String> {
        let count = self.count(layers);
        let mut anchors = HashSet::new();
        let mut check = |at @ [x, y, z]: [i32; 3]| {
            if !(0..PLOT_STUDS).contains(&x)
                || !(0..PLOT_STUDS).contains(&z)
                || absolute_y(y).is_none()
            {
                return Err(format!("Plot {plot:?}: invalid brick anchor {at:?}"));
            }
            if count > 1 && !anchors.insert(at) {
                return Err(format!("Plot {plot:?}: duplicate brick anchor {at:?}"));
            }
            Ok(())
        };
        if let Some(shore) = self.shore {
            let top = self.shore_top(shore);
            if top > crate::MIN_ELEVATION {
                check([0, top - 1, 0])?;
            }
            for layer in layers {
                check(layer.at)?;
            }
        } else {
            if let Some(bottom) = self.cap_bottom() {
                check([0, bottom, 0])?;
            }
            if let Some(feature) = self.feature {
                let [ox, oz] = feature.offset;
                for part in feature.parts {
                    let [x, y, z] = local_anchor(part).ok_or("Invalid world brick")?;
                    check([ox + x, self.feature_y + y, oz + z])?;
                }
            }
        }
        Ok(())
    }
}

impl WorldBrickId {
    // Also accepts incoming fragments with a negative local anchor.
    pub(super) fn mounted(plot: [i32; 2], floor: i32, offset: [i32; 2], part: &Placement) -> Self {
        Self::try_mounted(plot, floor, offset, part).expect("validated placement")
    }

    fn try_mounted(plot: [i32; 2], floor: i32, offset: [i32; 2], part: &Placement) -> Option<Self> {
        let [x, y, z] = local_anchor(part)?;
        let [u, v] = plot.map(|p| i64::from(p) * i64::from(PLOT_STUDS));
        Some(Self {
            x: u + i64::from(offset[0]) + i64::from(x),
            y: absolute_y(y.checked_add(floor)?)?.into(),
            z: v + i64::from(offset[1]) + i64::from(z),
            brick_id: part.brick_id,
        })
    }

    pub(super) fn at(plot: [i32; 2], [x, y, z]: [i32; 3], brick_id: u64) -> Self {
        Self {
            x: i64::from(plot[0]) * i64::from(PLOT_STUDS) + i64::from(x),
            y: absolute_y(y).expect("valid layer").into(),
            z: i64::from(plot[1]) * i64::from(PLOT_STUDS) + i64::from(z),
            brick_id,
        }
    }
}

impl crate::World {
    pub fn is_removed(&self, id: WorldBrickId) -> bool {
        self.changes.removed.binary_search(&id).is_ok()
    }

    pub(super) fn removed_in(&self, coord: [i32; 2], size: i32) -> bool {
        let [x, z] = coord.map(|n| i64::from(n) * i64::from(size));
        let list = &self.changes.removed;
        let start = list.partition_point(|p| p.x < x);
        list[start..]
            .iter()
            .take_while(|p| p.x < x + i64::from(size))
            .any(|p| (z..z + i64::from(size)).contains(&p.z))
    }

    /// Test a generated feature placement using its plot origin, mounting
    /// height in sea-relative Quads and feature offset in studs.
    pub fn missing_part(
        &self,
        plot: [i32; 2],
        floor: i32,
        offset: [i32; 2],
        part: &Placement,
    ) -> bool {
        !self.changes.removed.is_empty()
            && WorldBrickId::try_mounted(plot, floor, offset, part)
                .is_some_and(|id| self.is_removed(id))
    }
}
