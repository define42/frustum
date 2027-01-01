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
const CELLS: usize = (SECTION_HEIGHT / FULL) as usize;
// One plot has at most one unfinished surface cell, with up to three plates.
const LAYERS: usize = CELLS + 3;

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct MiningSection {
    pub chunk: [i32; 2],
    pub section: u16,
    /// 24 aligned cells followed by three surface plates, bottom first. Hex keeps all 64 bits through JS clients.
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
            return Err(D::Error::custom("Expected 432 hexadecimal mining digits"));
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

// Use the original surface even when earlier cuts have lowered it.
fn cut(section: u16, layer: usize, top: u16) -> Option<Span> {
    let cap = top - top % FULL;
    if layer < CELLS {
        let bottom = section * SECTION_HEIGHT + layer as u16 * FULL;
        return (bottom < cap).then(|| Span {
            bottom,
            top: bottom + FULL,
        });
    }
    let bottom = cap + (layer - CELLS) as u16;
    (bottom < top && bottom / SECTION_HEIGHT == section).then(|| Span {
        bottom,
        top: bottom + 1,
    })
}

struct Cell {
    plot: [i32; 2],
    section: u16,
    layer: usize,
    range: Span,
}

impl MiningSection {
    /// Storage key of the section containing a world stud and absolute Quad layer.
    pub fn containing(x: i64, y: u32, z: i64) -> Result<([i32; 2], u16), String> {
        let (plot, section, _) = address(x, y, z)?;
        Ok((chunk_of(plot), section))
    }

    /// Consume one plot/course on a private copy during water recovery.
    /// The three plate masks share a band. Their height is relative to the
    /// original cap, so resolve that plot only when we reach these masks.
    #[cfg(not(target_arch = "wasm32"))]
    pub(super) fn take_excavation(&mut self, world: &World) -> Option<(i64, u32, i64)> {
        let layer = self.mask.iter().position(|&bits| bits != 0)?;
        let i = self.mask[layer].trailing_zeros() as i32;
        let [x, z] = origin(self.chunk).expect("validated mining section");
        let plot = [x + i % PLOTS, z + i / PLOTS];
        let y = if layer < CELLS {
            self.mask[layer] &= self.mask[layer] - 1;
            self.section * SECTION_HEIGHT + layer as u16 * FULL
        } else {
            for mask in &mut self.mask[CELLS..] {
                *mask &= !(1 << i);
            }
            let col = world.base_column(plot).expect("validated mining plot");
            let top = col.mining_base().top;
            top / FULL * FULL
        };
        let [x, z] = plot.map(|p| i64::from(p) * i64::from(PLOT_STUDS));
        Some((x, u32::from(y), z))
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
            return Err("Expected a 216-byte mining mask".into());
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
        if self.mask == [0; LAYERS] || self.mask[len..CELLS].iter().any(|w| *w != 0) {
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

    fn cell(&self, x: i64, y: u32, z: i64) -> Result<Option<Cell>, String> {
        let (plot, section, mut layer) = address(x, y, z)?;
        let top = self.base_column(plot)?.mining_base().top;
        if y >= u32::from(top) {
            return Ok(None);
        }
        if y as u16 >= top - top % FULL {
            layer = CELLS + (y as u16 % FULL) as usize;
        }
        Ok(cut(section, layer, top).map(|range| Cell {
            plot,
            section,
            layer,
            range,
        }))
    }

    fn mined_layers(&self, plot: [i32; 2]) -> impl Iterator<Item = (u16, usize)> + '_ {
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
                    .map(move |(i, _)| (s.section, i))
            })
    }

    pub(super) fn has_mining(&self, plot: [i32; 2]) -> bool {
        self.mined_layers(plot).next().is_some()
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
                let top = col.mining_base().top;
                for (j, w) in s.mask.iter().enumerate() {
                    if w & bit(plot) == 0 {
                        continue;
                    }
                    let range = cut(s.section, j, top).ok_or("Invalid mining layer for surface")?;
                    if mineable(&col, range) == 0 {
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
        let Some(Cell {
            plot,
            section,
            layer,
            ..
        }) = self.cell(x, y, z)?
        else {
            return Ok(false);
        };
        Ok(self
            .mining_index(chunk_of(plot), section)
            .is_ok_and(|i| self.changes.mined[i].mask[layer] & bit(plot) != 0))
    }

    /// Remove one 8×8 surface plate or the solid layers in an aligned Full brick. Returns
    /// the number of Quads removed, including zero on a repeated request.
    pub fn mine_cell(&mut self, x: i64, y: u32, z: i64) -> Result<u16, String> {
        let Some(cell) = self.cell(x, y, z)? else {
            return Ok(0);
        };
        self.commit_mining(cell, |_| Ok(()))
    }

    fn commit_mining(
        &mut self,
        Cell {
            plot,
            section,
            layer,
            range,
        }: Cell,
        commit: impl FnOnce(&Self) -> Result<(), String>,
    ) -> Result<u16, String> {
        let chunk = chunk_of(plot);
        let index = self.mining_index(chunk, section);
        if index.is_ok_and(|i| self.changes.mined[i].mask[layer] & bit(plot) != 0) {
            return Ok(0);
        }
        let count = mineable(&self.base_column(plot)?, range);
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
        self.invalidate_shore(chunk);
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
        let Some(Cell {
            plot,
            section,
            layer,
            ..
        }) = self.cell(x, y, z)?
        else {
            return Ok(false);
        };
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
        self.invalidate_shore(chunk_of(plot));
        let sections = &mut self.changes.mined;
        sections[i].mask[layer] &= !bit(plot);
        if sections[i].mask == [0; LAYERS] {
            sections.remove(i);
        }
    }

    pub(super) fn apply_mining(&self, plot: [i32; 2], col: &mut Column<'_>) {
        let mut cuts = self.mined_layers(plot).peekable();
        if cuts.peek().is_none() {
            return;
        }
        let mut profile = col.mining_base().into_owned();
        let top = profile.top;
        profile
            .cavities
            .extend(cuts.filter_map(|(section, layer)| cut(section, layer, top)));
        profile.merge_cuts();
        if col.shore.is_some() {
            // Packed pieces remain mounted above the original foundation.
            // Combine the same lower cut with each individual shore stack
            // before applying any per-brick removals from the upper courses.
            col.shore_profiles = Some(std::sync::Arc::new(std::array::from_fn(|i| {
                let mut cell = col
                    .terrain_at([(i % 4) as i32 * 2, (i / 4) as i32 * 2])
                    .into_owned();
                cell.cavities.clone_from(&profile.cavities);
                if profile.top < top {
                    cell.cavities.push(Span {
                        bottom: profile.top,
                        top,
                    });
                }
                cell
            })));
        } else if profile.top != top && col.basin.is_none() {
            col.surface.elevation = elevation(profile.top);
        }
        col.profile = Some(Cow::Owned(profile));
    }
}

impl crate::TerrainColumn {
    // Removed courses can arrive in any anchor order. Preserve overhangs
    // and lower the surface only for gaps open to the sky.
    pub(super) fn merge_cuts(&mut self) {
        let top = self.top;
        let gaps = &mut self.cavities;
        gaps.sort_unstable_by_key(|s| s.bottom);
        gaps.dedup_by(|next, prev| {
            if next.bottom > prev.top {
                return false;
            }
            prev.top = prev.top.max(next.top);
            true
        });
        if let Some(open) = gaps.pop_if(|s| s.top == top) {
            self.top = open.bottom;
        }
    }
}

fn mineable(col: &Column<'_>, range: Span) -> u16 {
    let profile = col.mining_base();
    (range.bottom..range.top)
        .filter(|&y| profile.is_solid(y))
        .count() as u16
}

impl Column<'_> {
    // The foundation ends where the packed courses begin, independent
    // of which 2×2 sample the player is standing on or targeting.
    fn mining_base(&self) -> Cow<'_, crate::TerrainColumn> {
        if let Some(shore) = self.shore {
            Cow::Owned(crate::TerrainColumn::flat(
                crate::absolute_y(shore.base()).unwrap(),
            ))
        } else {
            self.terrain_at([0, 0])
        }
    }
}
