//! Keep the model's shaped parts intact, including roofs reaching into
//! another chunk. Divide only large or chunk-spanning rectangular decks.
use crate::{
    building_parts::{partition, BuildingPlot},
    PLOT_STUDS, STUDS,
};
use frustum_brick::{architecture::Piece, id::BrickId, Shape};
use frustum_content::Placement;

const SIDE: i32 = super::site::SIDE * PLOT_STUDS;

// Leave short runs intact even when they straddle a plot seam. Splitting
// at a chunk edge lets each distant mesh close its own perimeter.
fn spans(start: i32, length: i32) -> impl Iterator<Item = (i32, i32)> {
    let end = start + length;
    let mut at = start;
    std::iter::from_fn(move || {
        if at == end {
            return None;
        }
        let from = at;
        // Use the full eight studs wherever possible. A plot boundary
        // inside the same chunk does not require an extra seam.
        at = end.min(from + PLOT_STUDS).min(from + STUDS - from % STUDS);
        Some((from, at - from))
    })
}

pub(super) fn build() -> Vec<BuildingPlot> {
    compile(super::parts())
}

fn compile(model: impl IntoIterator<Item = ([i32; 3], u64)>) -> Vec<BuildingPlot> {
    let mut parts = Vec::new();
    for ([x, y, z], raw) in model {
        // The lowest foundation plate begins one Quad below model zero.
        let [x, y, z] = [x + SIDE / 2, y + 1, z + SIDE / 2];
        let id = BrickId::try_from(raw).expect("validated landmark ID");
        let brick = id.brick().expect("validated landmark shape");
        let [w, d] = Piece::new([x, y, z], brick).footprint();
        assert!(x >= 0 && z >= 0 && y >= 0 && x + w <= SIDE && z + d <= SIDE);
        let mut place = |at, brick_id| {
            parts.push(Placement {
                key: parts.len().to_string(),
                brick_id,
                at,
                swing: 0,
            });
        };
        let fits = |at: i32, len| len <= PLOT_STUDS && at % STUDS + len <= STUDS;
        if !matches!(brick.shape, Shape::Brick | Shape::Tile) || (fits(x, w) && fits(z, d)) {
            place([x, y, z], raw);
            continue;
        }
        let mut design = id.decode();
        for (u, width) in spans(x, w) {
            for (v, depth) in spans(z, d) {
                let mut size = [width as u8, depth as u8];
                if design.direction % 2 == 1 {
                    size.swap(0, 1);
                }
                [design.studs_x, design.studs_z] = size;
                place([u, y, v], BrickId::encode(design).unwrap().raw());
            }
        }
    }
    partition([SIDE; 2], parts)
}

#[cfg(test)]
mod tests {
    use super::*;
    use frustum_brick::id::Parameters;

    const COLS: i32 = SIDE / PLOT_STUDS;

    #[test]
    fn off_grid_deck_only_splits_for_length_or_chunk_edges() {
        assert!(spans(4, 16).eq([(4, 8), (12, 8)]));
        assert!(spans(61, 11).eq([(61, 3), (64, 8)]));
    }

    #[test]
    fn rotated_deck_splits_at_two_chunk_edges_and_keeps_its_roof() {
        let mut p = Parameters::new(4, 17, 0x123456);
        p.direction = 1;
        let deck = BrickId::encode(p).unwrap().raw();
        p.shape_type = Shape::Slope as u8;
        let roof = BrickId::encode(p).unwrap().raw();
        // The rotated 17×4 deck spans the corner at (256,256).
        let plots = compile([([26, -1, 31], deck), ([26, 3, 31], roof)]);
        let mut area = 0;
        let mut roofs = 0;
        for (index, plot) in plots.iter().enumerate() {
            let i = index as i32;
            for (p, mask) in plot.owned.iter().zip(&plot.coverage.parts) {
                if p.brick_id == roof {
                    roofs += 1;
                    assert_eq!(*mask, 0);
                } else {
                    let brick = BrickId::try_from(p.brick_id).unwrap().brick().unwrap();
                    let [w, d] = Piece::new(p.at, brick).footprint();
                    assert!(w <= PLOT_STUDS && d <= PLOT_STUDS);
                    let x = i % COLS * PLOT_STUDS + p.at[0];
                    let z = i / COLS * PLOT_STUDS + p.at[2];
                    assert!(x % STUDS + w <= STUDS && z % STUDS + d <= STUDS);
                    assert_eq!(*mask, u64::MAX);
                    area += w * d;
                }
            }
        }
        assert_eq!((area, roofs), (17 * 4, 1));
        let next = &plots[(32 * COLS + 32) as usize];
        assert_eq!(next.coverage.ground, 0xff_ffff);
        assert!(next
            .incoming
            .iter()
            .any(|p| p.at == [-6, 4, -1] && p.brick_id == roof));
    }

    #[test]
    fn stud_window_can_span_four_contact_tiles() {
        let id = BrickId::encode(Parameters::new(4, 4, 0)).unwrap().raw();
        let plots = compile([([62, -1, 62], id), ([63, 3, 63], id)]);
        let owner = &plots[(35 * COLS + 35) as usize];
        assert_eq!(owner.coverage.parts, [0x0e_0e_0e_00, 0]);
    }
}
