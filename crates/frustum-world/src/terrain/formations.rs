//! Random-access, seeded terrain profiles. Links inherit their source's grid,
//! orientation and center so sampling a plot never needs adjacent chunks.
use super::{hash, noise, Site, Surface};
const MIN: i64 = crate::MIN_ELEVATION as i64;
const MAX: i64 = crate::MAX_ELEVATION as i64;
use frustum_content::{
    Formation, FormationGroup,
    FormationKind::{self, Basin, Crater},
};

pub(super) struct Cell {
    pub local: [i64; 2],
    pub direction: [i64; 2],
    pub offset: [i64; 2],
    pub key: u64,
}

pub(super) fn cell(site: &Site, forms: &[Formation], group: &FormationGroup) -> Option<Cell> {
    let root = &forms[group.root];
    let scale = site.scales.formation_scale;
    let extent = if scale.percent() == 100 {
        group.extent
    } else {
        group.scaled_extent(forms, |n| scale.length(n))
    };
    // Keep the entire footprint inside its cell at every formation scale.
    let spacing = scale.length(root.spacing.unwrap()).max(2 * extent + 5);
    let grid = |p: i64| (p + spacing / 2).div_euclid(spacing);
    // Offset the grids as well as the jitter, so repeated profiles with
    // equal spacing do not all compete for the same few plots.
    let phase = |shift| ((group.salt >> shift) & 0xffffu64) as i64 % spacing;
    let (x, z) = (site.x + phase(16), site.z + phase(32));
    let (a, b) = (grid(x), grid(z));
    // Sample the whole cell on a separate channel so changing the chance
    // preserves the shape, orientation and position of accepted sites.
    if group.chance < 100 && hash(site.seed, a, b, !group.salt) % 100 >= u64::from(group.chance) {
        return None;
    }
    let key = hash(site.seed, a, b, group.salt);
    let x = x - a * spacing - (key % 5) as i64 + 2;
    let z = z - b * spacing - ((key >> 8) % 5) as i64 + 2;
    if x.abs().max(z.abs()) > extent {
        return None;
    }
    let (local, direction) = match (key >> 16) & 3 {
        0 => ([x, z], [1, 0]),
        1 => ([-z, x], [0, -1]),
        2 => ([-x, -z], [-1, 0]),
        _ => ([z, -x], [0, 1]),
    };
    Some(Cell {
        local,
        direction,
        offset: [x, z],
        key,
    })
}

// Tenths of a plot. Local coordinates are bounded by the validated cell size.
fn distance(x: i64, z: i64) -> i64 {
    (100 * (x * x + z * z)).isqrt()
}

pub(super) fn sculpt<'a>(
    site: &Site,
    forms: &'a [Formation],
    groups: &[FormationGroup],
    plateau: i64,
    shore: i64,
    surface: &mut Surface<&'a str>,
    center_height: impl Fn(i64, i64) -> i64,
) {
    // Preserve detailed 2×2 shoreline cells.
    if shore < 16 {
        return;
    }
    let scale = site.scales.formation_scale;
    for group in groups {
        let root = &forms[group.root];
        // The entire cave footprint is surveyed before altering any column.
        if matches!(root.kind, FormationKind::Cave | FormationKind::Lake) {
            continue;
        }
        let Some(Cell {
            local: [u, v],
            offset: [x, z],
            key,
            ..
        }) = cell(site, forms, group)
        else {
            continue;
        };
        if root.kind == FormationKind::DryBasin {
            let radius = scale.length(root.radius.unwrap()).max(3) * 10;
            let distance = distance(u, v);
            if distance < radius {
                let ground = i64::from(surface.elevation);
                let depth = i64::from(root.depth.unwrap());
                let bank = radius * 2 / 3;
                let cut = (ground + depth) * (radius - distance).min(bank) / bank;
                apply(surface, root, ground - cut);
                return;
            }
            continue;
        }

        if !matches!(root.kind, Crater | Basin) {
            let ground = i64::from(surface.elevation);
            if let Some(y) = profile(root, u, v, key, ground, scale, || center_height(x, z)) {
                // Fade the relief into the coast. Well inland the full rise
                // is available even on hills already at the shoreline cap.
                let relief = (y - ground) * (shore - 15).min(16) / 16;
                let top = (ground + relief).clamp(MIN, MAX - root.surface_height());
                if top != ground {
                    apply(surface, root, top);
                    return;
                }
            }
            continue;
        }
        let warp = noise(site.seed, site.x, site.z, 4, 62) / 115;
        let height = i64::from(root.rim_height.unwrap_or(0));
        let base = plateau.min(MAX - height.max(root.surface_height()));
        // Work in exposed heights for the inner wall and connected channel.
        // Only the supporting terrain is stored in Surface.elevation.
        let depth = root.depth.map_or((height + 1) / 2, i64::from);
        let floor = if root.kind == Crater {
            base + height - depth
        } else {
            base + root.surface_height()
        };
        let level = floor - root.surface_height();
        let mut y = i64::from(surface.elevation);
        let mut cover = None;
        let d = distance(u, v) + warp;
        if root.kind == Crater {
            // Scale the profile with the outer radius. The crest lies 3/8 of
            // the way out and the outer quarter blends into the natural relief.
            let r = d * 16 / scale.length(root.radius.unwrap());
            if r < 160 {
                let rim = if r <= 60 {
                    floor + (r - 24).clamp(0, 36) * depth / 36
                } else {
                    base + (160 - r) * height / 100
                };
                let blend = (160 - r).clamp(0, 40);
                y = (y * (40 - blend) + rim * blend) / 40;
            }
            if r <= 25 {
                cover = Some((root, level));
            }
        } else {
            basin(root, d, level, scale, &mut y, &mut cover);
        }

        if let Some(c) = group.channel.map(|i| &forms[i]) {
            let length = scale.length(c.channel_length()).max(5);
            let width = scale.length(c.width.unwrap());
            let sign = if key & (1 << 20) == 0 { 1 } else { -1 };
            // Move at most one column per row. Repeat the bend on long runs.
            let bend = |t: i64| {
                let t = t.rem_euclid(16);
                sign * ((t - 2).clamp(0, 3) - (t - 6).clamp(0, 5) + (t - 12).clamp(0, 2))
            };
            // A deep crater can sit below the surrounding plateau. Keep the
            // outlet below its source, down to the lowest legal land layer.
            let end = group.outlet.map(|i| &forms[i]);
            let outlet = (base.min(level) - 2).max(MIN);
            let end_top = outlet + end.unwrap_or(c).surface_height();
            let drop = (floor - end_top) * (u - 2).clamp(0, length - 3) / (length - 3);
            let descent = (floor - drop - c.surface_height()).max(MIN);
            // Measure the distance outside the deck. Even widths are offset
            // by half a plot to keep the specified number of columns.
            let left = bend(u) - width / 2;
            let bank = (left - v).max(v - (left + width - 1)).max(0);
            let in_run = (0..=length).contains(&u);
            if in_run && bank <= 2 {
                y = y.clamp(descent + 2, descent + 3 + (bank - 1).max(0) * 4);
            }
            if let Some(b) = end {
                basin(
                    b,
                    distance(u - length, v - bend(length)) + warp,
                    outlet,
                    scale,
                    &mut y,
                    &mut cover,
                );
            }
            if cover.is_none() && in_run && bank == 0 {
                cover = Some((c, descent));
            }
        }
        // A boosted summit can already exceed the shoreline cap. Constrain
        // new rises without cutting the terrain outside the basin or banks.
        let ceiling = if shore >= 32 {
            MAX
        } else {
            shore.max(i64::from(surface.elevation))
        };
        surface.elevation = y.clamp(MIN, ceiling) as i32;
        // A coastline can truncate a formation without tilting a level deck.
        if let Some((form, top)) = cover.filter(|(_, top)| *top <= ceiling) {
            apply(surface, form, top);
            return;
        }
    }
}

fn basin<'a>(
    form: &'a Formation,
    distance: i64,
    level: i64,
    scale: crate::Scale,
    y: &mut i64,
    cover: &mut Option<(&'a Formation, i64)>,
) {
    let edge = distance - scale.length(form.radius.unwrap()) * 10;
    if edge < 21 {
        *y = (*y).clamp(level + 2, level + 3 + (edge - 10).max(0) / 2);
    }
    if edge <= 3 && cover.is_none() {
        *cover = Some((form, level));
    }
}

fn apply<'a>(s: &mut Surface<&'a str>, form: &'a Formation, top: i64) {
    s.elevation = top.clamp(MIN, MAX - form.surface_height()) as i32;
    s.formation = Some(form.kind);
    s.formation_id = Some(form.id());
    s.surface_id = form.surface.as_deref();
}

// Evaluate a single profile in its local, rotated frame. Integer arithmetic
// gives the same plot heights on the server and in the browser. The returned
// level is the supporting terrain, with any surface deck placed on top.
fn profile(
    f: &Formation,
    u: i64,
    v: i64,
    key: u64,
    ground: i64,
    scale: crate::Scale,
    center: impl FnOnce() -> i64,
) -> Option<i64> {
    use FormationKind::*;
    let height = i64::from(f.height.unwrap_or(0));
    if matches!(f.kind, Mesa | Terrace) {
        // Octagonal contours keep the top level and make distinct ledges.
        let (x, z) = (u.abs(), v.abs());
        let r = scale
            .length(f.radius.unwrap())
            .max(i64::from(f.steps.unwrap_or(1)))
            * 10;
        let d = 10 * x.max(z) + 4 * x.min(z);
        if d >= r {
            return None;
        }
        let rise = if f.kind == Mesa {
            // Flat inner two thirds, steep flanks at the rim.
            height * (3 * (r - d)).min(r) / r
        } else {
            let steps = i64::from(f.steps.unwrap());
            height * (steps - d * steps / r) / steps
        };
        let level = center().clamp(MIN, MAX - height) + rise;
        return Some(level.max(ground));
    }

    let length = scale.length(f.length.unwrap()).max(5);
    let width = scale.length(f.width.unwrap());
    let row = u + length / 2;
    if !(0..length).contains(&row) {
        return None;
    }
    // Quarter-wave bends move at most one column per plot, keeping narrow
    // ravines connected. Dune horns curve in the same direction at both ends.
    let phase = (row + (key >> 24) as i64).rem_euclid(12);
    let wave = 3 - (phase - 6).abs();
    let bend = match f.kind {
        Canyon | Ravine => wave,
        Dune => 12 * u * u / (length * length),
        Cliff | Ridge => wave / 2,
        _ => unreachable!("validated linear profile"),
    };
    let col = v - bend + width / 2;
    if !(0..width).contains(&col) {
        return None;
    }
    // Ratios in thousandths. Both central samples reach full height on
    // even widths. Taper along the axis so the ends merge into the bank.
    let edge = (col + 1).min(width - col);
    let cross = 1000 * edge / ((width + 1) / 2);
    let taper = (1000 * (row + 1).min(length - row) / (length / 4)).min(1000);
    let depth = i64::from(f.depth.unwrap_or(0));
    let delta = match f.kind {
        Canyon => -depth * (2 * cross).min(1000),
        Ravine => -depth * cross,
        // A sheer face on one side and a long ramp on the other.
        Cliff => height * 1000 * (col + 1) / width,
        // The slip face is shorter and steeper than the windward slope.
        Dune => {
            let peak = 2 * width / 3;
            height
                * if col <= peak {
                    1000 * (col + 1) / (peak + 1)
                } else {
                    1000 * (width - col) / (width - peak)
                }
        }
        Ridge => height * cross * (100 - 6 * wave.abs()) / 100,
        _ => unreachable!("validated linear profile"),
    };
    let relief = (delta.abs() * taper + 500_000) / 1_000_000;
    Some(ground + delta.signum() * relief.max(1))
}
