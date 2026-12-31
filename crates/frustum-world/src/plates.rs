//! Native and Wasm surface samples share a terrain finish.
//! Level shoreline cells can share one brick while retaining individual physics heights.
use crate::{cap_layers, terrain, Column, Height};
#[cfg(any(test, target_arch = "wasm32"))]
use crate::{ChunkColumns, World, PLOTS};
use frustum_brick::id::BrickId;

#[cfg(any(test, target_arch = "wasm32"))]
impl ChunkColumns<'_> {
    /// Keep two studs below the lowest adjacent surface, even when plots
    /// switch cap detail independently. Omit the hint to keep full depth.
    pub(super) fn wall_depths(&self, world: &World) -> [Option<u8>; (PLOTS * PLOTS) as usize] {
        const COUNT: usize = (PLOTS * PLOTS) as usize;
        const OVERLAP: i32 = 6; // Quads
        fn top(col: &Column<'_>) -> Option<i32> {
            if col.shore.is_some() || col.basin.is_some() || col.surface.water.is_some() {
                return None;
            }
            let id = BrickId::try_from(col.ground).ok()?.decode();
            (id.opacity == 7 && id.transmission == 0 && id.metalness == 0 && id.emission == 0)
                .then_some(col.surface.elevation)
        }

        let heights: [_; COUNT] = std::array::from_fn(|i| top(&self.columns[i].1));
        std::array::from_fn(|i| {
            let height = heights[i]?;
            let mut low = height;
            let [x, z] = self.columns[i].0;
            let [u, v] = [x, z].map(|p| p.rem_euclid(PLOTS));
            for [dx, dz] in [[-1, 0], [1, 0], [0, -1], [0, 1]] {
                let adjacent = if (0..PLOTS).contains(&(u + dx)) && (0..PLOTS).contains(&(v + dz)) {
                    heights[((v + dz) * PLOTS + u + dx) as usize]?
                } else {
                    // Resolve border plots using the same edits and shore rules
                    // even when that chunk hasn't been streamed yet.
                    let plot = [x.checked_add(dx)?, z.checked_add(dz)?];
                    top(&world.column(plot).ok()?)?
                };
                // Leave tall cliff faces unchanged. Rescaling those triangles
                // can shift the shading of their visible horizontal joints.
                if height - adjacent > OVERLAP {
                    return None;
                }
                low = low.min(adjacent);
            }
            Some((height - low + OVERLAP) as u8)
        })
    }
}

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
    /// The near plate and distant landscape share a single terrain tint.
    /// Sample it in world plots so it is continuous across chunk borders.
    pub(super) fn ground_tone(&self, seed: u32, [x, z]: [i32; 2]) -> Result<u64, String> {
        // Preserve the pack paint for water, foundations and paving.
        if self.surface.water.is_some()
            || self
                .feature
                .is_some_and(|f| f.id.starts_with("building.") || f.id.starts_with("paving."))
        {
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

    /// A single studded 8×8 piece spans the plot. The content pack supplies
    /// the Quad design, including its material and rotation.
    pub(super) fn flat_plate(&self, tone: u64) -> Result<u64, String> {
        if let Some(basin) = self.basin {
            return Ok(basin.bed());
        }
        if cap_layers(self.surface.elevation + 1) == 1 {
            return Ok(tone);
        }
        let mut cap = BrickId::try_from(tone).map_err(|e| e.to_string())?.decode();
        cap.height = Height::Full;
        Ok(BrickId::encode(cap).map_err(|e| e.to_string())?.raw())
    }

    /// Design IDs and minimum plot-local stud coordinates for exposed bricks.
    pub(super) fn plates(&self, tone: u64) -> Result<Vec<(u64, i32, i32)>, String> {
        if let Some(shore) = &self.shore {
            return shore.plates(self.surface.water.is_none().then_some(tone));
        }
        Ok(vec![(self.flat_plate(tone)?, 0, 0)])
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Surface, MAX_FEATURE_PARTS, MAX_PARTS};
    use frustum_content::{Feature, Pack, Placement, Registry};

    #[test]
    fn terrain_walls_follow_edited_cliffs_across_chunk_edges() {
        let path =
            std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples/world/content");
        let bytes = Registry::load(path).unwrap().compile().unwrap();
        let mut world = World::new_with_version(201, Pack::from_bytes(&bytes).unwrap(), 2).unwrap();
        for plot in [[-1, -1], [-2, -1], [-1, -2], [-1, 0], [0, -1]] {
            world.edit_terrain(plot, 144).unwrap();
        }
        let corner = |world: &World| world.chunk_columns([-1, -1]).unwrap().wall_depths(world)[63];
        assert_eq!(corner(&world), Some(6));
        world.edit_terrain([0, -1], 138).unwrap();
        assert_eq!(corner(&world), Some(12));
        world.edit_terrain([-1, 0], 1).unwrap();
        assert_eq!(corner(&world), None);
        world.edit_terrain([-1, -1], 1).unwrap();
        assert_eq!(corner(&world), Some(6));

        // Even a shore with a dry plot centre can have submerged cells.
        let mut layout = world.chunk_columns([-1, -1]).unwrap();
        layout.columns[62].1.shore = Some(crate::Shore {
            kind: "river",
            heights: [-1; 16],
            water: 0,
        });
        assert_eq!(&layout.wall_depths(&world)[62..], &[None, None]);
        for x in [i32::MIN, i32::MAX] {
            let chunk = world.chunk_columns([x.div_euclid(PLOTS), 0]).unwrap();
            assert_eq!(
                chunk.wall_depths(&world)[x.rem_euclid(PLOTS) as usize],
                None
            );
        }
    }

    #[test]
    fn dense_custom_features_fit_at_the_maximum_stack_size() {
        let parts = vec![
            Placement {
                swing: 0,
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
                elevation: 142,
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
        assert_eq!(column.count(&[]), 35 + 3 + MAX_FEATURE_PARTS);
        assert!(column.count(&[]) * (PLOTS * PLOTS) as usize <= MAX_PARTS);
    }
}
