//! Partition the finished building once. A brick is exported and rendered
//! only by its northwest plot. Every plot it touches can answer local queries.
use crate::{studs, StudCoverage, PLOT_STUDS};
use frustum_brick::{architecture::Piece, id::BrickId};
use frustum_content::{Feature, Placement};

#[derive(Debug, Default)]
pub(super) struct BuildingPlot {
    pub owned: Vec<Placement>,
    pub coverage: StudCoverage,
    // These are full bounds in this plot's coordinates, with a negative
    // offset on at least one axis. They never enter the exported part list.
    pub incoming: Vec<Placement>,
}

impl BuildingPlot {
    pub fn feature<'a>(&'a self, id: &'a str) -> Feature<'a> {
        Feature {
            id,
            parts: &self.owned,
            offset: [0; 2],
        }
    }

    pub fn matches(&self, feature: &Feature<'_>) -> bool {
        feature.offset == [0; 2] && std::ptr::eq(self.owned.as_slice(), feature.parts)
    }
}

/// Row-major in plots. The design has already been rotated and checked
/// against the world chunk grid. No absolute stud coordinates are needed.
pub(super) fn partition(size: [i32; 2], parts: Vec<Placement>) -> Vec<BuildingPlot> {
    let [cols, rows] = size.map(|n| n / PLOT_STUDS);
    let mut plots: Vec<_> = (0..rows * cols).map(|_| BuildingPlot::default()).collect();
    let (caps, hidden) = studs::contact_masks(&parts, [0; 2], size);
    for (i, plot) in plots.iter_mut().enumerate() {
        let i = i as i32;
        plot.coverage.ground = caps.window(i % cols * PLOT_STUDS, 0, i / cols * PLOT_STUDS);
    }
    for (mut p, mask) in parts.into_iter().zip(hidden) {
        let [x, _, z] = p.at;
        let brick = BrickId::try_from(p.brick_id).unwrap().brick().unwrap();
        let [w, d] = Piece::new(p.at, brick).footprint();
        let (u, v) = (x / PLOT_STUDS, z / PLOT_STUDS);
        for j in v..=(z + d - 1) / PLOT_STUDS {
            for i in u..=(x + w - 1) / PLOT_STUDS {
                if (i, j) != (u, v) {
                    let mut copy = p.clone();
                    copy.at[0] -= i * PLOT_STUDS;
                    copy.at[2] -= j * PLOT_STUDS;
                    plots[(j * cols + i) as usize].incoming.push(copy);
                }
            }
        }
        let owner = &mut plots[(v * cols + u) as usize];
        p.at[0] %= PLOT_STUDS;
        p.at[2] %= PLOT_STUDS;
        owner.owned.push(p);
        owner.coverage.parts.push(mask);
    }
    plots
}
