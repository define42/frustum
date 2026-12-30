//! Exposed ground uses the same physical plates in native chunks and Wasm.
//! On a contoured shore each cell has its own top Quad and physics height.
use crate::{terrain, Column};
use frustum_brick::id::BrickId;

pub(super) const LAND_PLATES: usize = 6;

// Each layout covers one plot exactly. Rectangles are [x, z, width, depth]
// in studs. Reflections and quarter turns stagger the joints between plots.
const LAYOUTS: [[[u8; 4]; LAND_PLATES]; 3] = [
    [
        [0, 0, 4, 2],
        [4, 0, 2, 2],
        [6, 0, 2, 6],
        [2, 2, 4, 4],
        [0, 2, 2, 6],
        [2, 6, 6, 2],
    ],
    [
        [0, 0, 6, 2],
        [6, 0, 2, 4],
        [0, 2, 4, 4],
        [4, 2, 2, 6],
        [6, 4, 2, 4],
        [0, 6, 4, 2],
    ],
    [
        [0, 0, 4, 2],
        [4, 0, 4, 2],
        [0, 2, 2, 4],
        [2, 2, 6, 4],
        [0, 6, 4, 2],
        [4, 6, 4, 2],
    ],
];

// One RGB666 increment is about four sRGB units. Shift greens a little
// towards yellow in lighter patches, keeping sand and snow neutral.
fn tint(rgb: u32, amount: i8, green: bool) -> u32 {
    let [_, r, g, b] = rgb.to_be_bytes();
    u32::from_be_bytes([
        0,
        r.saturating_add_signed(if green { 8 * amount } else { 4 * amount }),
        g.saturating_add_signed(4 * amount),
        b.saturating_add_signed(if green { 0 } else { 4 * amount }),
    ])
}

impl Column<'_> {
    pub(super) fn plate_count(&self) -> usize {
        // A custom template near the v1 limit still fits in a worst-case
        // chunk by keeping its original single plate.
        let single = self.feature.is_some_and(|f| {
            f.id.starts_with("building.")
                || f.id.starts_with("paving.")
                || f.parts.len() + (LAND_PLATES - 1) > crate::MAX_FEATURE_PARTS
        });
        if let Some(shore) = &self.shore {
            shore.heights.len()
        } else if single || self.surface.water.is_some() {
            1
        } else {
            LAND_PLATES
        }
    }

    /// A single matching plate for the distant view. The low-frequency tint
    /// is sampled in world plots so it is continuous across chunk borders.
    pub(super) fn ground_tone(&self, seed: u32, [x, z]: [i32; 2]) -> Result<u64, String> {
        if self.surface.water.is_some() || self.plate_count() == 1 {
            return Ok(self.ground);
        }
        let mut design = BrickId::try_from(self.ground)
            .map_err(|e| e.to_string())?
            .decode();
        if let Some(blend) = &self.blend {
            let other = BrickId::try_from(blend.ground)
                .map_err(|e| e.to_string())?
                .decode();
            let a = design.color.to_be_bytes();
            let b = other.color.to_be_bytes();
            let weight = u16::from(blend.weight);
            design.color = u32::from_be_bytes(std::array::from_fn(|i| {
                ((u16::from(a[i]) * (100 - weight) + u16::from(b[i]) * weight + 50) / 100) as u8
            }));
        }
        let shade = terrain::noise(seed, i64::from(x), i64::from(z), 3, 14) / 360;
        let green = matches!(self.surface.biome, "forest" | "grassland");
        design.color = tint(design.color, shade as i8, green);
        Ok(BrickId::encode(design).map_err(|e| e.to_string())?.raw())
    }

    /// Design IDs and minimum plot-local stud coordinates for the top Quad.
    pub(super) fn plates(
        &self,
        seed: u32,
        [x, z]: [i32; 2],
    ) -> Result<Vec<(u64, i32, i32)>, String> {
        if let Some(shore) = &self.shore {
            let dry = if self.surface.water.is_some() {
                None
            } else {
                Some(self.ground_tone(seed, [x, z])?)
            };
            return shore.plates(dry);
        }
        if self.plate_count() == 1 {
            return Ok(vec![(
                self.basin.map_or(self.ground, crate::Basin::bed),
                0,
                0,
            )]);
        }
        let base = BrickId::try_from(self.ground_tone(seed, [x, z])?)
            .map_err(|e| e.to_string())?
            .decode();
        let bits = terrain::hash(seed, i64::from(x), i64::from(z), 15);
        let layout = LAYOUTS[((bits >> 32) % LAYOUTS.len() as u64) as usize];
        let mut plates = Vec::with_capacity(LAND_PLATES);
        for (i, [mut u, mut v, mut w, mut d]) in layout.into_iter().enumerate() {
            if bits & 1 != 0 {
                u = 8 - u - w;
            }
            if bits & 2 != 0 {
                v = 8 - v - d;
            }
            if bits & 4 != 0 {
                std::mem::swap(&mut u, &mut v);
                std::mem::swap(&mut w, &mut d);
            }
            let mut plate = base;
            if plate.direction % 2 == 1 {
                std::mem::swap(&mut w, &mut d);
            }
            plate.studs_x = w;
            plate.studs_z = d;
            // Half the plates keep the patch shade. The rest are one step
            // lighter or darker, independent of the layout and orientation.
            let variation = match (bits >> (8 + 2 * i)) & 3 {
                0 => -1,
                3 => 1,
                _ => 0,
            };
            plate.color = tint(plate.color, variation, false);
            let id = BrickId::encode(plate).map_err(|e| e.to_string())?;
            plates.push((id.raw(), i32::from(u), i32::from(v)));
        }
        Ok(plates)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Surface, MAX_FEATURE_PARTS, MAX_PARTS, PLOTS};
    use frustum_content::{Feature, Placement};

    #[test]
    fn dense_custom_features_still_fit_at_the_v1_limit() {
        let parts = vec![
            Placement {
                key: String::new(),
                brick_id: 0,
                at: [0; 3]
            };
            MAX_FEATURE_PARTS
        ];
        let column = Column {
            blend: None,
            surface: Surface {
                biome: "forest",
                elevation: 143,
                water: None,
            },
            basin: None,
            shore: None,
            beach: false,
            ground: 0,
            feature: Some(Feature {
                id: "dense",
                offset: [0, 0],
                parts: &parts,
            }),
        };
        assert_eq!(column.plate_count(), 1);
        assert!(column.count() * (PLOTS * PLOTS) as usize <= MAX_PARTS);
    }
}
