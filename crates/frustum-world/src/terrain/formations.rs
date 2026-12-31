//! Random-access, seeded terrain profiles. Links inherit their source's grid,
//! orientation and center so sampling a plot never needs adjacent chunks.
use super::{hash, noise, Site, Surface};
use frustum_content::{
    Formation,
    FormationKind::{Channel, Crater},
};

// Tenths of a plot. Local coordinates are bounded by the validated cell size.
fn distance(x: i64, z: i64) -> i64 {
    (100 * (x * x + z * z)).isqrt()
}

pub(super) fn sculpt<'a>(
    site: &Site,
    forms: &'a [Formation],
    plateau: i64,
    shore: i64,
    surface: &mut Surface<&'a str>,
) {
    // Preserve detailed 2×2 shoreline cells.
    if shore < 16 {
        return;
    }
    for root in forms.iter().filter(|f| f.source.is_none()) {
        let spacing = i64::from(root.spacing.unwrap());
        let cell = |p: i64| (p + spacing / 2).div_euclid(spacing);
        let (a, b) = (cell(site.x), cell(site.z));
        let key = hash(site.seed, a, b, if root.kind == Crater { 61 } else { 64 });
        let x = site.x - a * spacing - (key % 5) as i64 + 2;
        let z = site.z - b * spacing - ((key >> 8) % 5) as i64 + 2;
        let (u, v) = match (key >> 16) & 3 {
            0 => (x, z),
            1 => (-z, x),
            2 => (-x, -z),
            _ => (z, -x),
        };
        if u.abs().max(v.abs()) > i64::from(root.extent(forms)) {
            continue;
        }

        let warp = noise(site.seed, site.x, site.z, 4, 62) / 115;
        let height = i64::from(root.rim_height.unwrap_or(0));
        let base = root.base_elevation(plateau);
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
            let r = d * 16 / i64::from(root.radius.unwrap());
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
            basin(root, d, level, &mut y, &mut cover);
        }

        if let Some(c) = forms.iter().find(|f| f.source == Some(root.kind)) {
            let length = i64::from(c.channel_length());
            let width = i64::from(c.width.unwrap());
            let sign = if key & (1 << 20) == 0 { 1 } else { -1 };
            // Move at most one column per row. Repeat the bend on long runs.
            let bend = |t: i64| {
                let t = t.rem_euclid(16);
                sign * ((t - 2).clamp(0, 3) - (t - 6).clamp(0, 5) + (t - 12).clamp(0, 2))
            };
            // A deep crater can sit below the surrounding plateau. Keep the
            // outlet below its source, down to the lowest legal land layer.
            let end = forms.iter().find(|f| f.source == Some(Channel));
            let outlet = (base.min(level) - 2).max(1);
            let end_top = outlet + end.unwrap_or(c).surface_height();
            let drop = (floor - end_top) * (u - 2).clamp(0, length - 3) / (length - 3);
            let descent = (floor - drop - c.surface_height()).max(1);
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
                    &mut y,
                    &mut cover,
                );
            }
            if cover.is_none() && in_run && bank == 0 {
                cover = Some((c, descent));
            }
        }
        surface.elevation = y.min(shore).clamp(1, 144) as i32;
        // A coastline can truncate a formation without tilting a level deck.
        if let Some((form, top)) = cover.filter(|(_, top)| *top <= shore) {
            surface.elevation = top as i32;
            surface.formation = Some(form.kind);
            surface.surface_id = form.surface.as_deref();
            return;
        }
    }
}

fn basin<'a>(
    form: &'a Formation,
    distance: i64,
    level: i64,
    y: &mut i64,
    cover: &mut Option<(&'a Formation, i64)>,
) {
    let edge = distance - i64::from(form.radius.unwrap()) * 10;
    if edge < 21 {
        *y = (*y).clamp(level + 2, level + 3 + (edge - 10).max(0) / 2);
    }
    if edge <= 3 && cover.is_none() {
        *cover = Some((form, level));
    }
}
