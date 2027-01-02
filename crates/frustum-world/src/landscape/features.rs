//! Low-cost silhouettes for the background. Y is in Quad layers.
use super::Mesh;
use crate::{Kind, World, PLOTS, PLOT_STUDS};
use frustum_architecture::HouseRoof;
use frustum_brick::id::BrickId;
use frustum_content::Feature;

// Use the envelope of the visible bricks touching this plot. Retain the
// bottom of overhead beams so a large arch keeps its opening at a distance.
pub(super) fn scenery(
    mesh: &mut Mesh,
    geometry: &crate::building_parts::BuildingPlot,
    plot: [i32; 2],
    y: i32,
) {
    let [u, v] = plot.map(|n| n.rem_euclid(PLOTS) * PLOT_STUDS);
    let mut min = [PLOT_STUDS, i32::MAX, PLOT_STUDS];
    let mut max = [0; 3];
    let mut paint = (0, 0);
    for p in geometry.owned.iter().chain(&geometry.incoming) {
        let id = BrickId::try_from(p.brick_id).unwrap();
        let finish = id.decode();
        if finish.opacity == 0 {
            continue;
        }
        let brick = id.brick().unwrap();
        let [w, d] = frustum_brick::architecture::Piece::new(p.at, brick).footprint();
        for (i, n) in [w, brick.height_layers(), d].into_iter().enumerate() {
            min[i] = min[i].min(p.at[i]);
            max[i] = max[i].max(p.at[i] + n);
        }
        if w * d > paint.0 {
            paint = (w * d, finish.color);
        }
    }
    let top = (y + max[1]).min(crate::MAX_ELEVATION);
    if paint.0 > 0 && y + min[1] < top {
        mesh.block(
            [u + min[0].max(0), y + min[1], v + min[2].max(0)],
            [u + max[0].min(PLOT_STUDS), top, v + max[2].min(PLOT_STUDS)],
            paint.1,
        );
    }
}

pub(super) fn tree(mesh: &mut Mesh, feature: Feature<'_>, [x, y, z]: [i32; 3], step: i32) {
    if !feature.id.starts_with("tall-") {
        return;
    }
    // Read the template's height and dominant leaf paint without constructing
    // any brick geometry. The widest sprays preserve snow and autumn colours.
    let design = |id| BrickId::try_from(id).expect("validated pack").decode();
    let parts = feature.parts;
    let Some(tip) = parts.iter().max_by_key(|p| p.at[1]) else {
        return;
    };
    let height = (tip.at[1] + 4).clamp(12, 108);
    let leaf = parts
        .iter()
        .filter(|p| p.at[1] >= height / 3)
        .map(|p| design(p.brick_id))
        .max_by_key(|p| u16::from(p.studs_x) * u16::from(p.studs_z))
        .unwrap_or_else(|| design(tip.brick_id));
    let conifer = feature.id.ends_with("fir") || feature.id.ends_with("pine");
    let level = |percent| y + height * percent / 100;
    let peak = design(tip.brick_id).color;
    if step == 1 {
        let trunk = parts.iter().min_by_key(|p| p.at[1]).unwrap();
        mesh.block(
            [x - 1, y, z - 1],
            [x + 1, level(50), z + 1],
            design(trunk.brick_id).color,
        );
    }
    let mut crown = |r: i32, base, mid, top, color| {
        let shoulder = level(mid);
        let ring = [
            [x - r, shoulder, z - r],
            [x - r, shoulder, z + r],
            [x + r, shoulder, z + r],
            [x + r, shoulder, z - r],
        ];
        for i in 0..4 {
            let a = ring[i];
            let b = ring[(i + 1) % 4];
            mesh.triangle(a, b, [x, level(top), z], color);
            mesh.triangle(b, a, [x, level(base), z], leaf.color);
        }
    };
    if step > 1 {
        // A broad crown stands for a group of trees on coarser grids.
        crown(
            2 + 2 * step,
            0,
            if conifer { 40 } else { 65 },
            100,
            leaf.color,
        );
    } else if conifer {
        // Keep the tiered silhouette and the contrasting cap of a snow fir.
        crown(4, 33, 45, 63, leaf.color);
        crown(3, 52, 65, 83, leaf.color);
        crown(2, 73, 84, 100, peak);
    } else {
        crown(4, 35, 67, 86, leaf.color);
        crown(3, 72, 81, 100, peak);
    }
}

// A wide building supplies plot-sized roofs directly to the terrain
// mesher. Keep the same outline across near and distant chunk groups.
fn wide(size: [i32; 2]) -> bool {
    size.into_iter().any(|n| n > PLOTS / 2)
}

pub(super) fn has_skyline(world: &World, chunk: [i32; 2]) -> bool {
    let saved = world.changes().buildings.iter().any(|b| {
        let size = world.lots[&b.plot].size;
        if !wide(size) {
            return false;
        }
        let start = crate::chunk_of(b.plot);
        let end = crate::chunk_of(std::array::from_fn(|i| b.plot[i] + (size[i] - 1)));
        (0..2).all(|i| (start[i]..=end[i]).contains(&chunk[i]))
    });
    saved || world.has_wide_home(chunk)
}

pub(super) fn roof(world: &World, p: [i32; 2]) -> Option<(i32, u32)> {
    let (g, y, size) = if let Some(lot) = world.lots.get(&p) {
        (&lot.geometry, lot.elevation, lot.size)
    } else {
        let h = world.home_at(p)?;
        (h.geometry(p), h.elevation, h.size())
    };
    if !wide(size) {
        return None;
    }
    g.owned
        .iter()
        .chain(&g.incoming)
        .filter_map(|part| {
            let id = BrickId::try_from(part.brick_id).unwrap();
            let finish = id.decode();
            (finish.opacity != 0).then(|| {
                (
                    y + part.at[1] + id.brick().unwrap().height_layers(),
                    finish.color,
                )
            })
        })
        .max_by_key(|&(h, _)| h)
}

pub(super) fn buildings(mesh: &mut Mesh, world: &World, chunk: [i32; 2], heights: &[[i32; 8]; 8]) {
    let [ox, oz] = crate::origin(chunk).expect("validated chunk");
    let homes: Vec<_> = world.homes_in_chunk(chunk).map(|h| h.structure()).collect();
    for b in homes.iter().chain(&world.changes().buildings) {
        // Cull distant saves before converting plot offsets to stud units.
        let x = b.plot[0].saturating_sub(ox);
        let z = b.plot[1].saturating_sub(oz);
        let [w, d] = world.building_size(&b.id).expect("registered building");
        if wide([w, d]) || !(1 - w..PLOTS).contains(&x) || !(1 - d..PLOTS).contains(&z) {
            continue;
        }
        let (x0, x1) = (x.max(0), (x + w).min(PLOTS));
        let (z0, z1) = (z.max(0), (z + d).min(PLOTS));
        if x1 <= x0 || z1 <= z0 {
            continue;
        }
        if !b.procedural(world.pack()) {
            for z in z0..z1 {
                for x in x0..x1 {
                    let p = [ox + x, oz + z];
                    if let Some(g) = world
                        .lots
                        .get(&p)
                        .map(|lot| &lot.geometry)
                        .or_else(|| world.home_at(p).map(|h| h.geometry(p)))
                    {
                        scenery(mesh, g, p, b.elevation);
                    }
                }
            }
            continue;
        }
        // Keep the roof at its real elevation even if the coarse terrain
        // sampled a valley nearby. Extend the walls down to touch the ground.
        let mut bottom = b.elevation;
        for row in &heights[z0 as usize..z1 as usize] {
            for &h in &row[x0 as usize..x1 as usize] {
                bottom = bottom.min(h);
            }
        }
        let [x0, z0, x1, z1] = [x0, z0, x1, z1].map(|p| p * PLOT_STUDS);
        let [wall, _, roof, _] = b.plan.colors();
        let eave = b.elevation
            + match b.plan.kind {
                Kind::House => 52,
                Kind::Shop => 28,
                Kind::Tower => 60,
            };
        mesh.block([x0, bottom, z0], [x1, eave, z1], wall);
        if b.plan.kind != Kind::House {
            mesh.block([x0, eave, z0], [x1, eave + 8, z1], roof);
            continue;
        }

        // Use the full footprint for the peak, even across a chunk boundary.
        let center = [x, z].map(|p| p * PLOT_STUDS + 12);
        let turn = match b.plan.house_roof() {
            HouseRoof::Hip => {
                hip(mesh, [x0, z0, x1, z1], center, eave, roof);
                continue;
            }
            HouseRoof::Gable => b.plan.direction % 2 == 1,
            HouseRoof::Crosswise => b.plan.direction % 2 == 0,
        };
        // Clip the two slopes independently.
        let (left, right, front, back, ridge) = if turn {
            (z0, z1, -x1, -x0, center[1])
        } else {
            (x0, x1, z0, z1, center[0])
        };
        let point = |u, h, v: i32| if turn { [-v, h, u] } else { [u, h, v] };
        let height = |u: i32| eave + 24 - 2 * (u - ridge).abs();
        let split = ridge.clamp(left, right);
        for (a, b) in [(left, split), (split, right)] {
            if a == b {
                continue;
            }
            let top = |u, v| point(u, height(u), v);
            mesh.quad(
                top(a, front),
                top(a, back),
                top(b, back),
                top(b, front),
                roof,
            );
            for (u, v, end) in [(a, b, front), (b, a, back)] {
                let base = point(u, eave, end);
                if height(u) > eave {
                    mesh.triangle(base, top(u, end), top(v, end), wall);
                }
                if height(v) > eave {
                    mesh.triangle(base, top(v, end), point(v, eave, end), wall);
                }
            }
        }
    }
}

// A whole house needs just four triangles. For houses split across chunks,
// the hip lines run exactly along the diagonals of the four corner plots.
fn hip(mesh: &mut Mesh, [x0, z0, x1, z1]: [i32; 4], [cx, cz]: [i32; 2], eave: i32, roof: u32) {
    let span = if x1 - x0 == 24 && z1 - z0 == 24 {
        24
    } else {
        PLOT_STUDS
    };
    let top = |x: i32, z: i32| [x, eave + 24 - 2 * (x - cx).abs().max((z - cz).abs()), z];
    for z in (z0..z1).step_by(span as usize) {
        for x in (x0..x1).step_by(span as usize) {
            let corners = [
                top(x, z),
                top(x, z + span),
                top(x + span, z + span),
                top(x + span, z),
            ];
            if (x..x + span).contains(&cx) && (z..z + span).contains(&cz) {
                for i in 0..4 {
                    mesh.triangle(corners[i], corners[(i + 1) % 4], top(cx, cz), roof);
                }
            } else {
                let [a, b, c, d] = corners;
                // Each corner folds along its higher diagonal. Split into
                // separate triangles so each slope gets its own normal.
                let [a, b, c, d] = if a[1] + c[1] < b[1] + d[1] {
                    [b, c, d, a]
                } else {
                    corners
                };
                mesh.triangle(a, b, c, roof);
                mesh.triangle(a, c, d, roof);
            }
        }
    }
}
