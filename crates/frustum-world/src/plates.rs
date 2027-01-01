//! Native and Wasm surface samples share a terrain finish.
//! Level shoreline cells can share one brick while retaining individual physics heights.
use crate::{terrain, Column, Height};
#[cfg(any(test, target_arch = "wasm32"))]
use crate::{ChunkColumns, World, COAST_BASE, PLOTS};
use frustum_brick::id::BrickId;

#[cfg(any(test, target_arch = "wasm32"))]
impl ChunkColumns<'_> {
    pub(super) fn profiles<'a>(
        &'a self,
        world: &'a World,
    ) -> Result<crate::section::Profiles<'a>, String> {
        crate::section::Profiles::new(
            world,
            self.columns[0].0,
            PLOTS as usize,
            self.columns.iter().map(|(_, c, _)| c),
        )
    }

    #[cfg(test)]
    fn wall_bases(&self, world: &World) -> [Option<i32>; (PLOTS * PLOTS) as usize] {
        self.cached_wall_bases(&self.profiles(world).unwrap())
    }

    /// One absolute bottom in Quads for the plot's detailed and coarse
    /// supports. Water surfaces never count as solid ground.
    pub(super) fn cached_wall_bases(
        &self,
        profiles: &crate::section::Profiles<'_>,
    ) -> [Option<i32>; (PLOTS * PLOTS) as usize] {
        const OVERLAP: i32 = 6; // Quads
        fn floor(col: &Column<'_>) -> Option<i32> {
            // Wet beds use solid stone regardless of the water tint. A dry
            // shore may use the pack's finish on some of its cells.
            if col.surface.water.is_none() {
                let id = BrickId::try_from(col.ground).ok()?.decode();
                if id.opacity != 7 || id.transmission != 0 || id.metalness != 0 || id.emission != 0
                {
                    return None;
                }
            }
            // A shore overrides even a basin. Its shared foundation starts
            // two Quads below this level, including on all-dry terraces.
            Some(
                col.shore
                    .map_or_else(|| col.floor(), |shore| shore.base() + 1),
            )
        }

        std::array::from_fn(|i| {
            let col = &self.columns[i].1;
            let height = floor(col)?;
            let mut low = height;
            for other in profiles.adjacent(i) {
                let adjacent = floor(other?)?;
                // Leave tall cliff faces unchanged. Rescaling those triangles
                // can shift the shading of their visible horizontal joints.
                if col.shore.is_none() && col.basin.is_none() && height - adjacent > OVERLAP {
                    return None;
                }
                low = low.min(adjacent);
            }
            let base = low - OVERLAP;
            (base > COAST_BASE).then_some(base)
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
        design.color = tint(design.color, shade as i8, self.green_tint);
        Ok(BrickId::encode(design).map_err(|e| e.to_string())?.raw())
    }

    /// A single studded 8×8 piece spans the plot. The content pack supplies
    /// the Quad design, including its material and rotation.
    pub(super) fn flat_plate(&self, tone: u64) -> Result<u64, String> {
        if let Some(basin) = self.basin {
            return Ok(basin.bed());
        }
        if self.cap_height() == 1 {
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

    fn test_world() -> World {
        let path =
            std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples/world/content");
        let bytes = Registry::load(path).unwrap().compile().unwrap();
        World::new_with_version(201, Pack::from_bytes(&bytes).unwrap(), 2).unwrap()
    }

    #[test]
    fn terrain_walls_follow_edited_cliffs_across_chunk_edges() {
        let mut world = test_world();
        for plot in [[-1, -1], [-2, -1], [-1, -2], [-1, 0], [0, -1]] {
            world.edit_terrain(plot, 144).unwrap();
        }
        let corner = |world: &World| world.chunk_columns([-1, -1]).unwrap().wall_bases(world)[63];
        assert_eq!(corner(&world), Some(138));
        world.edit_terrain([0, -1], 138).unwrap();
        assert_eq!(corner(&world), Some(132));
        world.edit_terrain([-1, 0], 1).unwrap();
        assert_eq!(corner(&world), None);
        world.edit_terrain([-1, -1], 1).unwrap();
        assert_eq!(corner(&world), Some(-5));

        // Even a shore with a dry plot centre can have submerged cells.
        let mut layout = world.chunk_columns([-1, -1]).unwrap();
        layout.columns[62].1.shore = Some(crate::Shore {
            kind: "river",
            heights: [-1; 16],
            water: 0,
        });
        assert_eq!(layout.wall_bases(&world)[63], Some(-7));
        layout.columns[62].1.shore.as_mut().unwrap().heights[3] = -54;
        assert_eq!(&layout.wall_bases(&world)[62..], &[None, None]);
        for x in [i32::MIN, i32::MAX] {
            let chunk = world.chunk_columns([x.div_euclid(PLOTS), 0]).unwrap();
            assert_eq!(chunk.wall_bases(&world)[x.rem_euclid(PLOTS) as usize], None);
        }
    }

    #[test]
    fn a_spring_edit_can_expose_a_deeper_shore_across_a_chunk_border() {
        let mut world = test_world();
        for plot in [[113, -121], [113, -122], [114, -121], [112, -121]] {
            world.edit_terrain(plot, 1).unwrap();
        }
        let bank = |w: &World| w.chunk_columns([14, -16]).unwrap().wall_bases(w)[57];
        let pool = [113, -120];
        assert_eq!(world.column(pool).unwrap().floor(), -3);
        assert_eq!(bank(&world), Some(-9));
        world.edit_terrain([113, -119], 10).unwrap();
        let shore = world.column(pool).unwrap().shore.unwrap();
        assert_eq!(shore.heights.iter().min(), Some(&-13));
        assert_eq!(bank(&world), None);
        let basin = world.chunk_columns([14, -15]).unwrap().wall_bases(&world)[1];
        assert!(basin.is_some_and(|base| base <= -19));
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
            feature_y: crate::MAX_ELEVATION - 2,
            profile: None,
            building: None,
            blend: None,
            surface: Surface {
                biome: "forest",
                surface_id: None,
                formation: None,
                formation_id: None,
                cave_entrance: None,
                cavity: None,
                cave_water: None,
                lake_level: None,
                elevation: crate::MAX_ELEVATION - 2,
                water: None,
            },
            basin: None,
            shore: None,
            beach: false,
            ground: 0,
            green_tint: true,
            feature: Some(Feature {
                id: "dense",
                offset: [0, 0],
                parts: &parts,
            }),
        };
        assert_eq!(column.count(&[]), 1 + MAX_FEATURE_PARTS);
        assert!(column.count(&[]) * (PLOTS * PLOTS) as usize <= MAX_PARTS);
    }
}
