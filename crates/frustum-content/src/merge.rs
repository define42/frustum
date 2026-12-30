//! Combine complete, compatible placements while keeping plot ownership intact.
use crate::{biome::TILE, Placement};
use frustum_brick::{id::BrickId, Height, Shape};
use std::{cmp::Reverse, collections::BTreeMap};

// One bit per stud in a plot, including the last row of an 8×8 plate.
fn rectangle(x: u8, z: u8, w: u8, d: u8) -> u64 {
    let row = ((1u64 << w) - 1) << x;
    (z..z + d).fold(0, |mask, r| mask | (row << (r * 8)))
}

fn plot_axis(coord: i32, origin: i32) -> (i64, u8) {
    let relative = i64::from(coord) - i64::from(origin);
    let span = i64::from(TILE);
    (relative.div_euclid(span), relative.rem_euclid(span) as u8)
}

struct Piece {
    index: usize,
    x: u8,
    z: u8,
    right: u8,
    back: u8,
    cells: u64,
}

/// Merge adjacent standard bricks or smooth tiles during world generation.
/// `origin` is a plot corner in the same X/Z coordinates as the placements.
/// Keep the northwest part's key and direction, and the order of surviving
/// placements. Use `protected` for moving parts such as individual door leaves.
pub fn merge_bricks(
    parts: &mut Vec<Placement>,
    origin: [i32; 2],
    protected: impl Fn(&Placement) -> bool,
) {
    let mut groups = BTreeMap::new();
    let mut bottoms = BTreeMap::new();
    for (index, part) in parts.iter().enumerate() {
        let Ok(id) = BrickId::try_from(part.brick_id) else {
            continue;
        };
        let mut p = id.decode();
        let Ok(shape) = Shape::try_from(p.shape_type) else {
            continue;
        };
        // Match coveredStuds in client/chunks.mjs. A Full roof has enough
        // material even at its thin end to hide a stud. Quad slopes may not.
        let plain = matches!(shape, Shape::Brick | Shape::Tile);
        let roof = p.height == Height::Full
            && matches!(
                shape,
                Shape::Slope | Shape::InnerCorner | Shape::ConvexCorner | Shape::RidgeTile
            );
        if !plain && !roof {
            continue;
        }
        let [x, y, z] = part.at;
        let (px, u) = plot_axis(x, origin[0]);
        let (pz, v) = plot_axis(z, origin[1]);
        let (mut w, mut d) = (p.studs_x, p.studs_z);
        if p.direction % 2 == 1 {
            std::mem::swap(&mut w, &mut d);
        }
        if u + w > TILE as u8 || v + d > TILE as u8 {
            continue;
        }

        let cells = rectangle(u, v, w, d);
        if p.transmission == 0 && p.opacity == 7 {
            *bottoms.entry((px, y, pz)).or_insert(0u64) |= cells;
        }
        if !plain || protected(part) {
            continue;
        }

        // Normalize only the footprint and rotation. All finish fields,
        // colour, height and shape must match exactly.
        p.studs_x = 1;
        p.studs_z = 1;
        p.direction = 0;
        let design = BrickId::encode(p).unwrap().raw();
        groups
            .entry((px, y, pz, design))
            .or_insert_with(Vec::new)
            .push(Piece {
                index,
                x: u,
                z: v,
                right: u + w,
                back: v + d,
                cells,
            });
    }

    let mut removed = vec![false; parts.len()];
    for ((px, y, pz, design), group) in groups {
        if group.len() < 2 {
            continue;
        }
        let p = BrickId::try_from(design).unwrap().decode();
        let height = if p.height == Height::Full { 4 } else { 1 };
        let cover = if p.shape_type == Shape::Brick as u8 {
            y.checked_add(height)
                .and_then(|top| bottoms.get(&(px, top, pz)))
                .copied()
                .unwrap_or(0)
        } else {
            0
        };
        merge_group(&group, cover, parts, &mut removed);
    }
    let mut flags = removed.into_iter();
    parts.retain(|_| !flags.next().unwrap());
}

fn merge_group(group: &[Piece], cover: u64, parts: &mut [Placement], removed: &mut [bool]) {
    let mut occupied = 0;
    let mut hidden = 0;
    for piece in group {
        if occupied & piece.cells != 0 {
            return;
        }
        occupied |= piece.cells;
        if piece.cells & cover == piece.cells {
            hidden |= piece.cells;
        }
    }

    // A filled rectangle must start and end at existing piece corners.
    // Accept only unions of whole pieces, even for staggered courses. With
    // disjoint inputs there are at most 64 pieces to consider per group.
    let mut choices = Vec::new();
    for a in group {
        for b in group {
            if b.right < a.right || b.back < a.back || b.index == a.index {
                continue;
            }
            let (w, d) = (b.right - a.x, b.back - a.z);
            let area = rectangle(a.x, a.z, w, d);
            // Mixing a fully covered piece with an exposed one would
            // make the close-up renderer draw all the hidden studs again.
            if area & occupied != area
                || (area & hidden != 0 && area & hidden != area)
                || group.iter().any(|p| {
                    let overlap = p.cells & area;
                    overlap != 0 && overlap != p.cells
                })
            {
                continue;
            }
            choices.push((a, w, d, area));
        }
    }
    // Largest first, breaking ties spatially rather than by declaration order.
    choices.sort_unstable_by_key(|&(a, w, d, _)| (Reverse(w * d), a.z, a.x, w));
    for (a, mut w, mut d, area) in choices {
        let index = a.index;
        if area & occupied != area {
            continue;
        }
        let mut p = BrickId::try_from(parts[index].brick_id).unwrap().decode();
        if p.direction % 2 == 1 {
            std::mem::swap(&mut w, &mut d);
        }
        p.studs_x = w;
        p.studs_z = d;
        parts[index].brick_id = BrickId::encode(p).unwrap().raw();
        for piece in group {
            if piece.cells & area != 0 && piece.index != index {
                removed[piece.index] = true;
            }
        }
        occupied &= !area;
    }
}
