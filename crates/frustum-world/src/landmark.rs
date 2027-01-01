//! Minas Tirith is a deterministic landmark shared by the server, local
//! generator and region workers. Keep all geometry out of saves and snapshots.
mod geometry;
mod site;

use crate::{building_parts::BuildingPlot, World, PLOTS};
pub(super) use site::Site;
use site::SIDE;
use std::sync::LazyLock;

// Uppercase IDs cannot collide with user building IDs. The prefix tells the
// viewer each plot owns a unique list of pieces, even within a single chunk.
pub(super) const FEATURE: &str = "building.Minas-Tirith";
static PLOTS_BY_SITE: LazyLock<Vec<BuildingPlot>> = LazyLock::new(geometry::build);

pub(super) fn select(
    generator: crate::terrain::Generator,
    pack: &frustum_content::Pack,
) -> Option<Site> {
    if !generator.regional {
        return None;
    }
    site::find(generator, pack)
}

fn parts() -> impl Iterator<Item = ([i32; 3], u64)> {
    let ids = include_bytes!(concat!(env!("OUT_DIR"), "/designs.bin"))
        .as_chunks::<8>()
        .0;
    let parts = include_bytes!(concat!(env!("OUT_DIR"), "/parts.bin"))
        .as_chunks::<8>()
        .0;
    parts.iter().map(|record| {
        let [x, y, z, design] = record.as_chunks::<2>().0.try_into().unwrap();
        let at = [x, y, z].map(|n| i32::from(i16::from_le_bytes(n)));
        (
            at,
            u64::from_le_bytes(ids[usize::from(u16::from_le_bytes(design))]),
        )
    })
}

const ROOFS: &[u8; (SIDE * SIDE * 6) as usize] =
    include_bytes!(concat!(env!("OUT_DIR"), "/roofs.bin"));

fn roof(index: usize) -> (i32, u32) {
    let [a, b, r, g, blue, _] = ROOFS.as_chunks::<6>().0[index];
    (
        i32::from(u16::from_le_bytes([a, b])),
        u32::from_le_bytes([r, g, blue, 0]),
    )
}

// Grade only the occupied footprint and a narrow apron. Retain the natural
// hills in the unused corners and blend back to them over three plots.
static GRADE: LazyLock<Vec<i32>> = LazyLock::new(|| {
    let mut weights = vec![0; (SIDE * SIDE) as usize];
    for z in 0..SIDE {
        for x in 0..SIDE {
            let entrance = z >= SIDE - 3 && (x - site::APPROACH_X).abs() <= 1;
            if !entrance && roof((z * SIDE + x) as usize).0 == 0 {
                continue;
            }
            for j in (z - 3).max(0)..=(z + 3).min(SIDE - 1) {
                for i in (x - 3).max(0)..=(x + 3).min(SIDE - 1) {
                    let weight = &mut weights[(j * SIDE + i) as usize];
                    *weight = (*weight).max(4 - (x - i).abs().max((z - j).abs()));
                }
            }
        }
    }
    weights
});

impl Site {
    pub(super) fn index(self, [x, z]: [i32; 2]) -> Option<usize> {
        let [u, v] = self.origin;
        if !(u..u + SIDE).contains(&x) || !(v..v + SIDE).contains(&z) {
            return None;
        }
        Some(((z - v) * SIDE + x - u) as usize)
    }

    pub(super) fn grade(self, plot: [i32; 2], natural: i32) -> i32 {
        let Some(i) = self.index(plot) else {
            return natural;
        };
        natural + (self.elevation - natural) * GRADE[i] / 4
    }
}

impl World {
    /// Clear ground south of the Great Gate, in world plot coordinates.
    pub fn minas_tirith_approach(&self) -> Option<[i32; 2]> {
        let [x, z] = self.landmark?.origin;
        Some([x + site::APPROACH_X, z + SIDE - 2])
    }

    pub(super) fn landmark_chunk(&self, chunk: [i32; 2]) -> bool {
        self.landmark.is_some_and(|s| {
            let start = crate::chunk_of(s.origin);
            (0..2).all(|i| (start[i]..start[i] + SIDE / PLOTS).contains(&chunk[i]))
        })
    }

    pub(super) fn landmark_roof(&self, plot: [i32; 2]) -> Option<(i32, u32)> {
        let site = self.landmark?;
        let (height, color) = roof(site.index(plot)?);
        (height > 0).then_some((site.elevation + height, color))
    }

    pub(super) fn landmark_reserved(&self, plot: [i32; 2]) -> bool {
        self.landmark
            .and_then(|s| s.index(plot))
            .is_some_and(|i| GRADE[i] > 0)
    }

    pub(super) fn landmark_geometry(&self, plot: [i32; 2]) -> Option<&'static BuildingPlot> {
        let index = self.landmark?.index(plot)?;
        (roof(index).0 > 0).then(|| &PLOTS_BY_SITE[index])
    }

    // When importing a pre-landmark world, existing player work wins.
    // Send the decision even to regions which omit the conflicting edit.
    pub(super) fn restore_landmark(&mut self, site: Option<Site>, skipped: bool) {
        self.landmark = site;
        let conflict = self.landmark.is_some()
            && (self.lots.keys().any(|&p| self.landmark_reserved(p))
                || self.placed.keys().any(|&p| self.landmark_reserved(p))
                || self
                    .changes
                    .edits
                    .iter()
                    .any(|e| self.landmark_reserved(e.plot)));
        self.changes.skip_minas_tirith = skipped || conflict;
        if self.changes.skip_minas_tirith {
            self.landmark = None;
        }
    }
}

pub(super) fn cached_geometry() -> impl Iterator<Item = &'static BuildingPlot> {
    LazyLock::get(&PLOTS_BY_SITE).into_iter().flatten()
}

#[cfg(all(test, not(target_arch = "wasm32")))]
mod tests;
