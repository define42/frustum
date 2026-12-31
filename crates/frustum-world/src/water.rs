//! The fluid is separate from the physical plate supporting the reef.
//! All heights here are Quad layers relative to the surface at zero.
use crate::{terrain, World};
use frustum_brick::{
    architecture::Piece,
    id::{BrickId, Parameters},
    Height,
};
use frustum_content::{Feature, Placement};
use std::sync::LazyLock;

/// Render and inspect the same water column used by the controller.
#[derive(Clone, Copy, Debug, Eq, PartialEq, serde::Serialize)]
pub struct Basin {
    /// Distance from the surface down to the bed in Quad layers.
    pub depth: i32,
    /// Offset to the spring on a neighbouring bank [dx, height in Quads, dz].
    pub spring: Option<[i32; 3]>,
}

impl World {
    pub(super) fn basin(&self, plot: [i32; 2], kind: &str) -> Basin {
        let depth = terrain::water_profile(self.generator, plot, kind).depth;
        let spring = if kind == "river" {
            self.spring(plot)
        } else {
            None
        };
        Basin { depth, spring }
    }

    fn spring(&self, [x, z]: [i32; 2]) -> Option<[i32; 3]> {
        let [dx, dz] = terrain::waterfall(self.generator, [x, z])?;
        let source = [x.checked_add(dx)?, z.checked_add(dz)?];
        // Don't pour water out of a newly built wall or an edited bank.
        if self.landmark_reserved(source)
            || self.edit(source).is_some()
            || self.lots.contains_key(&source)
            || self.home_at(source).is_some()
        {
            return None;
        }
        let bank = terrain::sample(self.generator, source, &self.pack);
        if let Some(feature) = self.ground(source, bank).ok()?.feature {
            // The three-stud spring enters from the river-facing edge of
            // the bank. Its centred width touches stud cells 2 through 5.
            let [(left, right), (front, back)] = [dx, dz].map(|dir| match dir {
                1 => (0, 3),
                -1 => (5, 8),
                _ => (2, 6),
            });
            let [ox, oz] = feature.offset;
            for part in feature.parts.iter().filter(|p| p.at[1] == 0) {
                let brick = BrickId::try_from(part.brick_id).ok()?.brick().ok()?;
                let [w, d] = Piece::new(part.at, brick).footprint();
                let (u, v) = (ox + part.at[0], oz + part.at[2]);
                if u < right && u + w > left && v < back && v + d > front {
                    return None;
                }
            }
        }
        (bank.elevation >= 6).then_some([dx, bank.elevation, dz])
    }
}

impl Basin {
    pub(super) fn bed(self) -> u64 {
        brick(8, 8, bed_color(self.depth), Height::Quad)
    }
}

// Interpolate the sand, gravel and blue stone in sRGB before the brick
// encoder quantises to RGB666. The same depth always has the same paint.
fn bed_color(depth: i32) -> u32 {
    let d = depth.clamp(0, crate::MAX_WATER_DEPTH);
    let (near, a, far, b): (i32, u32, i32, u32) = match d {
        0..=4 => (0, 0xf3da9f, 4, 0xdec186),
        5..=12 => (4, 0xdec186, 12, 0xbba676),
        13..=26 => (12, 0xbba676, 26, 0x818983),
        _ => (26, 0x818983, crate::MAX_WATER_DEPTH, 0x425976),
    };
    let (a, b) = (a.to_be_bytes(), b.to_be_bytes());
    u32::from_be_bytes(std::array::from_fn(|i| {
        let sum = i32::from(a[i]) * (far - d) + i32::from(b[i]) * (d - near);
        ((sum + (far - near) / 2) / (far - near)) as u8
    }))
}

/// Fine terrain on an unoccupied plot. This replaces the flat ground and
/// water volume locally, leaving the coarse biome and save data unchanged.
#[derive(Clone, Copy, Debug, Eq, PartialEq, serde::Serialize)]
pub struct Shore {
    /// Water on this bank or shelf, even for a nominally dry plot.
    pub kind: &'static str,
    /// Ground tops in Quads, in four rows of four 2×2 stud cells. Negative
    /// entries hold water up to sea level. Positive entries are dry.
    pub heights: [i32; 16],
    /// Packed sRGB water color from the content pack before tinting.
    pub water: u32,
}

impl Shore {
    pub(super) fn cells(&self) -> impl Iterator<Item = [i32; 3]> + '_ {
        self.heights.iter().enumerate().map(|(i, &h)| {
            let i = i as i32;
            [2 * (i % 4), h, 2 * (i / 4)]
        })
    }

    /// The half-open cell owning a point, including at negative plot edges.
    pub fn height_at(&self, xz: [f64; 2]) -> i32 {
        let [x, z] = xz.map(|v| ((v / 2.).floor() as i64).rem_euclid(4) as usize);
        self.heights[4 * z + x]
    }

    // The dry cells share one paint and depth fixes the wet bed color,
    // so cells with equal tops always share the same finish.
    // At each unused cell, take the largest level rectangle starting there.
    // Each extra row can only narrow it. Ties keep the wider footprint.
    pub(super) fn rectangles(&self) -> impl Iterator<Item = (usize, [u8; 2])> + '_ {
        let mut used = [false; 16];
        (0..16).filter_map(move |i| {
            if used[i] {
                return None;
            }
            let mut width = 4 - i % 4;
            let mut best = [1, 1];
            for (row, start) in (i..16).step_by(4).enumerate() {
                width = (0..width)
                    .take_while(|&x| !used[start + x] && self.heights[start + x] == self.heights[i])
                    .count();
                if width == 0 {
                    break;
                }
                let depth = row + 1;
                if width * depth > best[0] * best[1] {
                    best = [width, depth];
                }
            }
            for row in 0..best[1] {
                let start = i + 4 * row;
                used[start..start + best[0]].fill(true);
            }
            Some((i, best.map(|n| (2 * n) as u8)))
        })
    }

    pub(super) fn dry_design(land: Option<u64>) -> Result<Parameters, String> {
        Ok(if let Some(id) = land {
            BrickId::try_from(id).map_err(|e| e.to_string())?.decode()
        } else {
            Parameters::new(8, 8, bed_color(0))
        })
    }

    pub(super) fn cell_design(dry: Parameters, top: i32) -> Parameters {
        if top > 0 {
            Parameters {
                studs_x: 2,
                studs_z: 2,
                ..dry
            }
        } else {
            Parameters::new(2, 2, bed_color(-top))
        }
    }

    // Level rectangles are compact sampling regions for picking, water and
    // the minimap. Physical bricks are packed independently in shore_layers.
    pub(super) fn plates(&self, land: Option<u64>) -> Result<Vec<(u64, i32, i32)>, String> {
        let dry = Self::dry_design(land)?;
        let base = self.base();
        self.rectangles()
            .map(|(i, [w, d])| {
                let top = self.heights[i];
                let mut cap = Self::cell_design(dry, top);
                [cap.studs_x, cap.studs_z] = if cap.direction % 2 == 0 {
                    [w, d]
                } else {
                    [d, w]
                };
                cap.height = if super::cap_layers(top - base) == 4 {
                    Height::Full
                } else {
                    Height::Quad
                };
                let id = BrickId::encode(cap).map_err(|e| e.to_string())?.raw();
                let i = i as i32;
                Ok((id, 2 * (i % 4), 2 * (i / 4)))
            })
            .collect()
    }

    /// Top of the shared 8×8 support in Quad layers. All shoreline stacks
    /// start here, at least one layer below the lowest exposed surface.
    pub fn base(&self) -> i32 {
        self.heights.iter().copied().min().unwrap().min(1) - 1
    }

    /// Brick beneath the packed shoreline stacks.
    pub fn support(&self) -> u64 {
        brick(8, 8, bed_color(-self.base()), Height::Quad)
    }

    pub(super) fn append(
        &self,
        prefix: &str,
        [u, v]: [i32; 2],
        layers: &[crate::ShoreBrick],
        out: &mut Vec<Placement>,
    ) {
        out.push(Placement {
            swing: 0,
            key: format!("{prefix}/ground"),
            at: [u, self.base() - 1, v],
            brick_id: self.support(),
        });
        for brick in layers {
            let [dx, y, dz] = brick.at;
            let cell = 4 * (dz / 2) + dx / 2;
            out.push(Placement {
                swing: 0,
                key: format!("{prefix}/shore/{cell}/{y}"),
                at: [u + dx, y, v + dz],
                brick_id: brick.brick_id,
            });
        }
    }
}

fn brick(w: u8, d: u8, color: u32, height: Height) -> u64 {
    let mut design = Parameters::new(w, d, color);
    design.height = height;
    BrickId::encode(design)
        .expect("fixed aquatic brick design")
        .raw()
}

fn part(at: [i32; 3], size: [u8; 2], color: u32, height: Height) -> Placement {
    let [x, y, z] = at;
    Placement {
        swing: 0,
        key: format!("piece-{x}-{y}-{z}"),
        at,
        brick_id: brick(size[0], size[1], color, height),
    }
}

// The seed chooses where each formation grows. Parts stay relative to the
// bed so even reefs at different depths share one template in the viewer.
pub(super) fn reef(seed: u32, plot: [i32; 2], kind: &str, depth: i32) -> Option<Feature<'static>> {
    use Height::{Full, Quad};
    static CORAL: LazyLock<Vec<Placement>> = LazyLock::new(|| {
        vec![
            part([2, 0, 3], [4, 2], 0xcc4a43, Quad),
            part([2, 1, 3], [1, 1], 0xf06055, Full),
            part([5, 1, 4], [1, 1], 0xf89155, Full),
            part([3, 1, 3], [2, 2], 0xe15d57, Quad),
            part([3, 2, 4], [1, 1], 0xff9868, Quad),
            part([4, 2, 3], [1, 1], 0xf8906a, Quad),
            part([4, 3, 3], [1, 1], 0xffb185, Quad),
        ]
    });
    static KELP: LazyLock<Vec<Placement>> = LazyLock::new(|| {
        vec![
            part([3, 0, 3], [1, 1], 0x156c52, Full),
            part([2, 4, 3], [2, 1], 0x48a251, Quad),
            part([3, 5, 3], [1, 1], 0x2d9455, Full),
            part([3, 9, 3], [2, 1], 0x68b846, Quad),
            part([4, 10, 3], [1, 1], 0x9aca59, Quad),
            part([5, 0, 5], [1, 1], 0x248351, Full),
            part([5, 4, 4], [1, 2], 0x56a552, Quad),
            part([5, 5, 4], [1, 1], 0x8dbf45, Quad),
        ]
    });
    static ROCKS: LazyLock<Vec<Placement>> = LazyLock::new(|| {
        vec![
            part([2, 0, 3], [3, 2], 0x6e7477, Full),
            part([5, 0, 2], [2, 2], 0x909394, Quad),
            part([5, 1, 3], [2, 1], 0x85878a, Quad),
            part([1, 0, 5], [2, 1], 0xb0a899, Quad),
        ]
    });
    let (id, parts) = match terrain::underwater(seed, plot, kind, depth)? {
        "coral" => ("reef.coral", &CORAL),
        "kelp" => ("reef.kelp", &KELP),
        "rocks" => ("reef.rocks", &ROCKS),
        _ => return None,
    };
    Some(Feature {
        id,
        parts,
        offset: [0, 0],
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use Height::{Full, Quad};

    fn shore(heights: [i32; 16]) -> Shore {
        Shore {
            kind: "lake",
            heights,
            water: 0x318ece,
        }
    }

    #[test]
    fn level_rectangles_preserve_rotated_land_finish_and_bed_colors() {
        let bank = shore([5, 5, 5, -2, 1, 1, 2, -2, 1, 1, 2, -2, -1, -1, -1, -1]);
        let mut land = Parameters::new(8, 8, 0x68a13c);
        land.height = Quad;
        land.direction = 3;
        land.roughness = 2;
        let id = BrickId::encode(land).unwrap().raw();
        let dry = |studs_x, studs_z, height| {
            BrickId::encode(Parameters {
                studs_x,
                studs_z,
                height,
                ..land
            })
            .unwrap()
            .raw()
        };
        // The quarter turn makes the local 2×6 design span 6 studs in X.
        assert_eq!(bank.base(), -3);
        assert_eq!(
            bank.plates(Some(id)).unwrap(),
            [
                (dry(2, 6, Full), 0, 0),
                (brick(2, 6, bed_color(2), Quad), 6, 0),
                (dry(4, 4, Full), 0, 2),
                (dry(4, 2, Quad), 4, 2),
                (brick(8, 2, bed_color(1), Quad), 0, 6),
            ]
        );
        assert_eq!(bank.cells().count(), 16);
    }

    #[test]
    fn largest_level_rectangle_can_be_narrower_than_the_first_row() {
        let bank = shore([1, 1, 1, 1, 1, 1, 1, -3, 1, 1, 1, -3, 1, 1, 1, -3]);
        assert_eq!(
            bank.rectangles().collect::<Vec<_>>(),
            [(0, [6, 8]), (3, [2, 2]), (7, [2, 6])]
        );
        let island = shore([4; 16]);
        assert_eq!(island.base(), 0);
        assert_eq!(
            island.plates(None).unwrap(),
            [(brick(8, 8, bed_color(0), Full), 0, 0)]
        );
    }

    #[test]
    fn merged_layers_align_above_the_support_and_keep_unique_keys() {
        let bank = shore([-1, -1, 9, 9, -1, -1, 9, 9, 2, 2, 2, 2, 2, 2, 2, 2]);
        let mut builder = crate::shore_layers::Builder::default();
        builder.add([1, 2], bank, None).unwrap();
        let layers = builder.finish([0, 0]);
        let mut parts = Vec::new();
        bank.append("p", [8, 16], layers.owned([1, 2]), &mut parts);
        let mut courses: Vec<_> = parts
            .iter()
            .map(|part| {
                let b = BrickId::try_from(part.brick_id).unwrap().brick().unwrap();
                (part.at, Piece::new(part.at, b).footprint(), b.height)
            })
            .collect();
        courses.sort_by_key(|&(at, _, _)| at);
        assert_eq!(
            courses,
            [
                ([8, -3, 16], [8, 8], Quad),
                ([8, -2, 16], [4, 4], Quad),
                ([8, -2, 20], [8, 4], Full),
                ([12, -2, 16], [4, 4], Full),
                ([12, 2, 16], [4, 4], Full),
                ([12, 6, 16], [4, 4], Quad),
                ([12, 7, 16], [4, 4], Quad),
                ([12, 8, 16], [4, 4], Quad),
            ]
        );
        assert_eq!(parts[0].key, "p/ground");
        assert_eq!(parts.last().unwrap().key, "p/shore/2/8");
    }
}
