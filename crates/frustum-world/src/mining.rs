//! Sparse excavation masks. A word covers one horizontal layer, X fastest.
mod player;
use crate::{
    chunk_of, elevation, origin, Column, Span, World, PLOTS, PLOT_STUDS, SECTION_HEIGHT, SKY_LIMIT,
};
pub use player::{MiningTarget, MINING_REACH};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use std::borrow::Cow;

const FULL: u16 = 4;
const LAYERS: usize = (SECTION_HEIGHT / FULL) as usize;

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct MiningSection {
    pub chunk: [i32; 2],
    pub section: u16,
    /// 24 words, bottom first. Hex keeps all 64 bits through JS clients.
    #[serde(with = "hex")]
    #[schemars(with = "String")]
    mask: [u64; LAYERS],
}

mod hex {
    use super::LAYERS;
    use serde::{de::Error, Deserialize, Deserializer, Serializer};
    use std::fmt::Write;

    pub fn serialize<S: Serializer>(mask: &[u64; LAYERS], s: S) -> Result<S::Ok, S::Error> {
        let mut out = String::with_capacity(16 * LAYERS);
        for word in mask {
            write!(out, "{word:016x}").unwrap();
        }
        s.serialize_str(&out)
    }
    pub fn deserialize<'de, D: Deserializer<'de>>(d: D) -> Result<[u64; LAYERS], D::Error> {
        let s = String::deserialize(d)?;
        if s.len() != 16 * LAYERS || !s.bytes().all(|b| b.is_ascii_hexdigit()) {
            return Err(D::Error::custom("Expected 384 hexadecimal mining digits"));
        }
        let mut words = [0; LAYERS];
        for (i, w) in words.iter_mut().enumerate() {
            *w = u64::from_str_radix(&s[i * 16..][..16], 16).map_err(D::Error::custom)?;
        }
        Ok(words)
    }
}

fn bit([x, z]: [i32; 2]) -> u64 {
    1 << (z.rem_euclid(PLOTS) * PLOTS + x.rem_euclid(PLOTS))
}

fn address(x: i64, y: u32, z: i64) -> Result<([i32; 2], u16, usize), String> {
    let [Ok(x), Ok(z)] = [x, z].map(|v| i32::try_from(v.div_euclid(i64::from(PLOT_STUDS)))) else {
        return Err("Cell outside the signed plot grid".into());
    };
    if y >= u32::from(SKY_LIMIT) {
        return Err("Cell above sky limit".into());
    }
    let y = y as u16;
    Ok((
        [x, z],
        y / SECTION_HEIGHT,
        ((y % SECTION_HEIGHT) / FULL) as usize,
    ))
}

fn cut(section: u16, layer: usize) -> Span {
    let bottom = section * SECTION_HEIGHT + layer as u16 * FULL;
    Span {
        bottom,
        top: bottom.saturating_add(FULL),
    }
}

impl MiningSection {
    /// Storage key of the section containing a world stud and absolute Quad layer.
    pub fn containing(x: i64, y: u32, z: i64) -> Result<([i32; 2], u16), String> {
        let (plot, section, _) = address(x, y, z)?;
        Ok((chunk_of(plot), section))
    }

    /// Compact storage format, one little-endian word per layer, bottom first.
    pub fn to_bytes(&self) -> [u8; LAYERS * 8] {
        let mut bytes = [0; LAYERS * 8];
        for (dst, word) in bytes.as_chunks_mut::<8>().0.iter_mut().zip(self.mask) {
            dst.copy_from_slice(&word.to_le_bytes());
        }
        bytes
    }

    pub fn from_bytes(chunk: [i32; 2], section: u16, bytes: &[u8]) -> Result<Self, String> {
        if bytes.len() != LAYERS * 8 {
            return Err("Expected a 192-byte mining mask".into());
        }
        let mask =
            std::array::from_fn(|i| u64::from_le_bytes(bytes[i * 8..][..8].try_into().unwrap()));
        let value = Self {
            chunk,
            section,
            mask,
        };
        value.validate()?;
        Ok(value)
    }

    /// Check the storage representation independently of the world's content pack.
    pub fn validate(&self) -> Result<(), String> {
        origin(self.chunk)?;
        let bounds = crate::section::bounds(self.section)?;
        let len = (bounds.top - bounds.bottom).div_ceil(FULL) as usize;
        if self.mask == [0; LAYERS] || self.mask[len..].iter().any(|w| *w != 0) {
            return Err("Empty or out-of-range mining section".into());
        }
        Ok(())
    }

    pub fn key(&self) -> ([i32; 2], u16) {
        (self.chunk, self.section)
    }
}

impl World {
    pub(super) fn mining_index(&self, chunk: [i32; 2], section: u16) -> Result<usize, usize> {
        self.changes
            .mined
            .binary_search_by_key(&(chunk, section), MiningSection::key)
    }

    fn cuts(&self, plot: [i32; 2]) -> impl Iterator<Item = Span> + '_ {
        let chunk = chunk_of(plot);
        let mask = bit(plot);
        let sections = &self.changes.mined;
        let start = sections.partition_point(|s| s.chunk < chunk);
        sections[start..]
            .iter()
            .take_while(move |s| s.chunk == chunk)
            .flat_map(move |s| {
                s.mask
                    .iter()
                    .enumerate()
                    .filter(move |&(_, w)| w & mask != 0)
                    .map(move |(i, _)| cut(s.section, i))
            })
    }

    pub(super) fn has_mining(&self, plot: [i32; 2]) -> bool {
        self.cuts(plot).next().is_some()
    }

    pub(super) fn load_mining(&mut self, mut sections: Vec<MiningSection>) -> Result<(), String> {
        sections.sort_unstable_by_key(MiningSection::key);
        self.changes.mined = sections;
        self.check_mining()
    }

    pub(super) fn check_mining(&self) -> Result<(), String> {
        let mut previous = None;
        for s in &self.changes.mined {
            let [x, z] = origin(s.chunk)?;
            s.validate()?;
            if previous == Some(s.key()) {
                return Err("Duplicate mining section".into());
            }
            previous = Some(s.key());
            let mut used = s.mask.iter().fold(0, |a, b| a | b);
            while used != 0 {
                let i = used.trailing_zeros() as i32;
                let plot = [x + i % PLOTS, z + i / PLOTS];
                let col = self.base_column(plot)?;
                for (j, w) in s.mask.iter().enumerate() {
                    if w & bit(plot) != 0 && mineable(&col, cut(s.section, j))? == 0 {
                        return Err("Mining mask targets empty terrain".into());
                    }
                }
                used &= used - 1;
            }
        }
        Ok(())
    }

    /// X/Z are signed world studs. Y identifies a Quad layer above bedrock.
    pub fn is_mined(&self, x: i64, y: u32, z: i64) -> Result<bool, String> {
        let (plot, section, layer) = address(x, y, z)?;
        Ok(self
            .mining_index(chunk_of(plot), section)
            .is_ok_and(|i| self.changes.mined[i].mask[layer] & bit(plot) != 0))
    }

    /// Remove only the solid layers in the containing 8×4×8 cell. Returns
    /// the number of Quads removed, including zero on a repeated request.
    pub fn mine_cell(&mut self, x: i64, y: u32, z: i64) -> Result<u16, String> {
        let (plot, section, layer) = address(x, y, z)?;
        self.commit_mining(plot, section, layer, |_| Ok(()))
    }

    fn commit_mining(
        &mut self,
        plot: [i32; 2],
        section: u16,
        layer: usize,
        commit: impl FnOnce(&Self) -> Result<(), String>,
    ) -> Result<u16, String> {
        let chunk = chunk_of(plot);
        let index = self.mining_index(chunk, section);
        if index.is_ok_and(|i| self.changes.mined[i].mask[layer] & bit(plot) != 0) {
            return Ok(0);
        }
        let count = mineable(&self.base_column(plot)?, cut(section, layer))?;
        if count == 0 {
            return Ok(0);
        }
        let sections = &mut self.changes.mined;
        let i = index.unwrap_or_else(|i| {
            sections.insert(
                i,
                MiningSection {
                    chunk,
                    section,
                    mask: [0; LAYERS],
                },
            );
            i
        });
        sections[i].mask[layer] |= bit(plot);
        // A cut changes one previously clear bit. Undo it directly if the
        // new surface blocks a door or the authoritative commit fails.
        if let Err(e) = self.check_doors().and_then(|_| commit(self)) {
            self.clear_mining_bit(i, plot, layer);
            return Err(e);
        }
        Ok(count)
    }

    /// Undo excavation without filling pre-existing air or water.
    pub fn restore_cell(&mut self, x: i64, y: u32, z: i64) -> Result<bool, String> {
        let (plot, section, layer) = address(x, y, z)?;
        let Ok(i) = self.mining_index(chunk_of(plot), section) else {
            return Ok(false);
        };
        if self.changes.mined[i].mask[layer] & bit(plot) == 0 {
            return Ok(false);
        }
        self.change_with_door_check(false, |world| {
            world.clear_mining_bit(i, plot, layer);
            Ok(())
        })?;
        Ok(true)
    }

    fn clear_mining_bit(&mut self, i: usize, plot: [i32; 2], layer: usize) {
        let sections = &mut self.changes.mined;
        sections[i].mask[layer] &= !bit(plot);
        if sections[i].mask == [0; LAYERS] {
            sections.remove(i);
        }
    }

    pub(super) fn apply_mining(&self, plot: [i32; 2], col: &mut Column<'_>) {
        let mut cuts = self.cuts(plot).peekable();
        if cuts.peek().is_none() {
            return;
        }
        let mut profile = col.terrain_at([0, 0]).into_owned();
        let top = profile.top;
        let gaps = &mut profile.cavities;
        gaps.extend(cuts.map(|s| Span {
            bottom: s.bottom,
            top: s.top.min(top),
        }));
        gaps.sort_unstable_by_key(|s| s.bottom);
        gaps.dedup_by(|next, prev| {
            if next.bottom > prev.top {
                return false;
            }
            prev.top = prev.top.max(next.top);
            true
        });
        if let Some(open) = gaps.pop_if(|s| s.top == top) {
            profile.top = open.bottom;
            col.surface.elevation = elevation(profile.top);
        }
        col.profile = Some(Cow::Owned(profile));
    }
}

fn mineable(col: &Column<'_>, range: Span) -> Result<u16, String> {
    if col.shore.is_some() {
        return Err("Cannot mine a subdivided shoreline".into());
    }
    let profile = col.terrain_at([0, 0]);
    if range.bottom < profile.top
        && range.top >= profile.top
        && (col.feature.is_some()
            || col.building.is_some()
            || col.surface.water.is_some()
            || col.surface.surface_id.is_some())
    {
        return Err("Mining would remove surface support".into());
    }
    Ok((range.bottom..range.top)
        .filter(|&y| profile.is_solid(y))
        .count() as u16)
}
