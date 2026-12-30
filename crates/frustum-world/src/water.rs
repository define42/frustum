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
        let depth = terrain::water_profile(self.seed(), plot, kind).depth;
        let spring = if kind == "river" {
            self.spring(plot)
        } else {
            None
        };
        Basin { depth, spring }
    }

    fn spring(&self, [x, z]: [i32; 2]) -> Option<[i32; 3]> {
        let [dx, dz] = terrain::waterfall(self.seed(), [x, z])?;
        let source = [x.checked_add(dx)?, z.checked_add(dz)?];
        // Don't pour water out of a newly built wall or an edited bank.
        if self.edit(source).is_some()
            || self.lots.contains_key(&source)
            || self.home_at(source).is_some()
        {
            return None;
        }
        let bank = terrain::sample(self.seed(), source, &self.pack);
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
        // Pale sand in the shallows, darker gravel down in the channel.
        let color = match self.depth {
            0..=3 => 0xe9cc8a,
            4..=12 => 0xc3b27e,
            13..=26 => 0x918b73,
            _ => 0x656e72,
        };
        brick(8, 8, color, Height::Quad)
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
