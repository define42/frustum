//! Partition the finished building once. A brick is exported and rendered
//! only by its northwest plot. Every plot it touches can answer local queries.
use crate::{studs, StudCoverage, MAX_FEATURE_PARTS, PLOTS, PLOT_STUDS, STUDS};
use frustum_brick::{architecture::Piece, id::BrickId, Shape};
use frustum_content::{Feature, Footprint, Placement};

/// Bound the work in each plot, including incoming parts. Scenery also
/// records the joints it cannot cut through a shaped piece.
pub(super) fn check_parts(
    bounds: Footprint,
    parts: &[Placement],
    mut shaped: impl FnMut([usize; 2], [usize; 2]),
) -> Result<(), String> {
    let [cols, rows] = bounds.size;
    let mut counts = vec![0; (cols * rows) as usize];
    for part in parts {
        let brick = BrickId::try_from(part.brick_id).unwrap().brick().unwrap();
        let [w, d] = Piece::new(part.at, brick).footprint();
        let x = part.at[0] + bounds.offset[0];
        let z = part.at[2] + bounds.offset[1];
        if x < 0 || z < 0 || x + w > cols * PLOT_STUDS || z + d > rows * PLOT_STUDS {
            return Err(format!("{} lies outside the template footprint", part.key));
        }
        let first = [x, z].map(|s| s / PLOT_STUDS);
        let last = [x + w - 1, z + d - 1].map(|s| s / PLOT_STUDS);
        for j in first[1]..=last[1] {
            for i in first[0]..=last[0] {
                let count = &mut counts[(j * cols + i) as usize];
                *count += 1;
                if *count > MAX_FEATURE_PARTS {
                    return Err("Template exceeds the world feature limit".into());
                }
            }
        }
        if !matches!(brick.shape, Shape::Brick | Shape::Tile) {
            shaped(first.map(|n| n as usize), last.map(|n| n as usize));
        }
    }
    crate::world_brick::check_unique(parts)
}

// Keep short runs intact across plot seams. At a chunk seam, either
// side must be able to close its mesh independently. Use only the local
// phase of the anchor to avoid overflow on the signed plot grid.
fn spans(start: i32, length: i32, phase: i32, limit: i32) -> impl Iterator<Item = (i32, i32)> {
    let end = start + length;
    let mut at = start;
    std::iter::from_fn(move || {
        if at == end {
            return None;
        }
        let from = at;
        at = end
            .min(from + limit)
            .min(from + STUDS - (from + phase) % STUDS);
        Some((from, at - from))
    })
}

/// Split rectangles after rotation. A shaped part keeps its identity and
/// supplies incoming collision geometry to all the plots it overlaps.
pub(super) fn split(
    parts: impl ExactSizeIterator<Item = Placement>,
    anchor: [i32; 2],
    limit: i32,
) -> Result<Vec<Placement>, String> {
    let [ox, oz] = anchor.map(|p| p.rem_euclid(PLOTS) * PLOT_STUDS);
    let mut pieces = Vec::with_capacity(parts.len());
    for part in parts {
        let [x, y, z] = part.at;
        let id = BrickId::try_from(part.brick_id).unwrap();
        let brick = id.brick().unwrap();
        let [w, d] = Piece::new(part.at, brick).footprint();
        let fits = |at: i32, len| len <= limit && at % STUDS + len <= STUDS;
        if fits(x + ox, w) && fits(z + oz, d) {
            pieces.push(part);
            continue;
        }
        if brick.shape == Shape::Door {
            return Err("Building door crosses a chunk edge".into());
        }
        if !matches!(brick.shape, Shape::Brick | Shape::Tile) {
            pieces.push(part);
            continue;
        }
        let mut design = id.decode();
        for (v, depth) in spans(z, d, oz, limit) {
            for (u, width) in spans(x, w, ox, limit) {
                let mut dimensions = [width as u8, depth as u8];
                if design.direction % 2 == 1 {
                    dimensions.swap(0, 1);
                }
                [design.studs_x, design.studs_z] = dimensions;
                pieces.push(Placement {
                    at: [u, y, v],
                    brick_id: BrickId::encode(design).unwrap().raw(),
                    key: format!("{}@{u},{v}", part.key),
                    swing: 0,
                });
            }
        }
    }
    Ok(pieces)
}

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

#[cfg(test)]
mod tests {
    use super::*;
    use frustum_brick::id::Parameters;

    #[test]
    fn off_grid_deck_only_splits_for_length_or_chunk_edges() {
        assert!(spans(4, 16, 0, 8).eq([(4, 8), (12, 8)]));
        assert!(spans(61, 11, 0, 8).eq([(61, 3), (64, 8)]));
        assert!(spans(53, 11, 8, 8).eq([(53, 3), (56, 8)]));
    }

    fn block(at: [i32; 3]) -> Placement {
        Placement {
            at,
            key: "block".into(),
            brick_id: BrickId::encode(Parameters::new(4, 4, 0)).unwrap().raw(),
            swing: 0,
        }
    }

    #[test]
    fn stud_window_can_span_four_contact_tiles() {
        let plots = partition([40, 40], vec![block([30, 0, 30]), block([31, 4, 31])]);
        let owner = &plots[3 * 5 + 3];
        assert_eq!(owner.coverage.parts, [0x0e_0e_0e_00, 0]);
    }

    #[test]
    fn incoming_collision_parts_count_toward_the_feature_limit() {
        let bounds = Footprint {
            size: [9, 1],
            offset: [0; 2],
        };
        let mut parts: Vec<_> = (0..MAX_FEATURE_PARTS)
            .map(|n| block([64, 4 * n as i32, 0]))
            .collect();
        check_parts(bounds, &parts, |_, _| {}).unwrap();
        parts.push(block([62, 0, 0]));
        let error = check_parts(bounds, &parts, |_, _| {}).unwrap_err();
        assert!(error.contains("feature limit"));
    }
}
