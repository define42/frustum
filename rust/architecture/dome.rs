//! Spin a sampled profile into octants. Each change of radius is a course of
//! sloping bricks whose studded edges exactly match the next course's seats.
use super::Piece;
use crate::{Brick, Height, Shape};

/// Vertical silhouette at the dome's maximum radius.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Profile {
    /// A narrower springing line, outward flare and pointed crown.
    Onion,
    /// The upper half of an ellipsoid, widest at its base.
    Hemisphere,
}

/// Sampling of the horizontal contour and the vertical profile.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Smoothness {
    /// Broad octagonal facets with four principal ribs.
    Standard,
    /// Circular sections with closely spaced facets and additional ribs.
    High,
}

const LIMIT: usize = 16;

/// Widths of one octant, from the +Z axis to the diagonal. Reflecting the
/// octant in X=Z first gives a quadrant, then four turns give the full disk.
struct Ring(Vec<usize>);

impl Ring {
    fn new(radius: f64, detail: Smoothness) -> Self {
        let r = radius.round() as usize;
        let diagonal = (radius * std::f64::consts::FRAC_1_SQRT_2).round().max(2.) as usize;
        let widths = (0..diagonal)
            .map(|x| {
                let width = match detail {
                    Smoothness::Standard => r.min(2 * diagonal - 1 - x),
                    Smoothness::High => {
                        (radius * radius - (x as f64 + 0.5).powi(2)).sqrt().round() as usize
                    }
                };
                if x == 0 {
                    r
                } else {
                    width.max(diagonal)
                }
            })
            .collect();
        Self(widths)
    }

    fn width(&self, z: usize) -> usize {
        self.0
            .get(z)
            .copied()
            .unwrap_or_else(|| self.0.iter().take_while(|&&w| w > z).count())
    }

    fn limit_to(&mut self, larger: &Self) {
        for (a, b) in self.0.iter_mut().zip(&larger.0) {
            *a = (*a).min(*b);
        }
    }
}

// Mix Full and Quad courses, distributing thinner courses along the rise.
// Trading one Full for four Quads adds three samples without changing height.
fn levels(height: usize, radius: usize, detail: Smoothness) -> Vec<usize> {
    let desired = match detail {
        Smoothness::Standard => radius.div_ceil(2),
        Smoothness::High => radius + 2,
    }
    .max(5);
    let mut full = height / 4;
    while full > 0 && height - 3 * full < desired {
        full -= 1;
    }
    let count = height - 3 * full;
    (0..=count)
        .map(|i| i + 3 * ((i * full + count / 2) / count))
        .collect()
}

fn contours(radius: usize, levels: &[usize], profile: Profile, detail: Smoothness) -> Vec<Ring> {
    let last = levels.len() - 1;
    let peak = match profile {
        Profile::Hemisphere => 0,
        Profile::Onion => (last / 3).max(1),
    };
    let mut rings = Vec::with_capacity(last + 1);
    for (i, &y) in levels.iter().enumerate().take(last) {
        let fraction = if i < peak {
            let t = 1. - y as f64 / levels[peak] as f64;
            1. - 0.25 * t * t
        } else {
            let t = (y - levels[peak]) as f64 / (levels[last] - levels[peak]) as f64;
            match profile {
                Profile::Hemisphere => (1. - t * t).sqrt(),
                Profile::Onion => 1. - 0.5 * t * t * (1. + t),
            }
        };
        // Finish on four 2×2 corner slopes with one common 2×2 stud grid.
        let r = if i == last - 1 {
            2.
        } else {
            (radius as f64 * fraction).max(2.)
        };
        rings.push(Ring::new(r, detail));
    }
    rings.push(Ring(vec![1]));

    // Each change in the diagonal is covered by one square convex corner.
    // Flatten only the rows under this patch. Enforce nesting on both flanks
    // of the bulge to prevent a stud from meeting a sloping underside.
    let sizes: Vec<_> = rings.iter().map(|r| r.0.len()).collect();
    for (i, r) in rings.iter_mut().enumerate() {
        let start = *sizes[i.saturating_sub(1)..=(i + 1).min(last)]
            .iter()
            .min()
            .unwrap()
            - 1;
        r.0[start..].fill(sizes[i]);
    }
    for i in (0..peak).rev() {
        let (lo, hi) = rings.split_at_mut(i + 1);
        lo[i].limit_to(&hi[0]);
    }
    for i in peak + 1..=last {
        let (lo, hi) = rings.split_at_mut(i);
        hi[0].limit_to(&lo[i - 1]);
    }
    rings
}

type Opening = [usize; LIMIT];

// Diametral strips are split around the opening in the two interlocking
// courses at the base. The last, unbroken set spans the hollow interior.
fn bind(parts: &mut Vec<Piece>, y: i32, r: &Ring, hole: &Opening) {
    for (z, &gap) in hole.iter().enumerate().take(r.0[0]) {
        let end = r.width(z) as i32;
        for row in [z as i32, -1 - z as i32] {
            let mut beam = |x: i32, w: i32| {
                let brick = Brick {
                    height: Height::Quad,
                    ..Brick::new(w as u8, 1)
                };
                let p = Piece::new([x, y, row], brick);
                parts.push(if y == 0 {
                    p.accent()
                } else if y == 1 {
                    p.turned(1)
                } else {
                    p
                });
            };
            if gap == 0 {
                beam(-end, 2 * end);
            } else {
                let w = end - gap as i32;
                beam(-end, w);
                beam(gap as i32, w);
            }
        }
    }
}

fn course(
    parts: &mut Vec<Piece>,
    y: i32,
    height: Height,
    low: &Ring,
    high: &Ring,
    hole: &Opening,
    detail: Smoothness,
) {
    let (a, b, ramp, corner) = if low.0 < high.0 {
        (
            &low.0,
            &high.0,
            Shape::InvertedSlope,
            Shape::ConvexInvertedSlope,
        )
    } else {
        (&high.0, &low.0, Shape::Slope, Shape::ConvexCorner)
    };
    let mut free = [[false; LIMIT]; LIMIT];
    let mut place =
        |x: usize, z: usize, w: usize, d: usize, shape: Shape, direction: u8, accent: bool| {
            let brick = Brick {
                shape,
                height,
                direction,
                ..Brick::new(w as u8, d as u8)
            };
            let p = Piece::new([x as i32, y, z as i32], brick);
            let p = if accent { p.accent() } else { p };
            parts.extend((0..4).map(|t| p.turned(t)));
        };

    let stop = if a.len() < b.len() {
        a.len() - 1
    } else {
        a.len()
    };
    if stop < a.len() {
        let side = b.len() - stop;
        place(stop, stop, side, side, corner, 2, true);
    }
    // Only the innermost row of a sloped strip seats on the narrow ring.
    // Its outer end reaches the next, wider ring without an unsupported part.
    for i in 0..stop {
        let rib = i == 0 || (detail == Smoothness::High && i % 4 == 0);
        let edge = a[i] - 1;
        let length = b[i] - edge;
        let flat = length == 1;
        if !flat || rib {
            let shape = if flat { Shape::Brick } else { ramp };
            place(i, edge, 1, length, shape, 2, rib);
            if edge > i {
                place(edge, i, 1, length, shape, 1, rib);
            }
        }
        let end = if flat && !rib { edge + 1 } else { edge };
        for j in i.max(hole[i])..end {
            free[i][j] = true;
            free[j][i] = true;
        }
    }
    // Pack the remaining planar region into maximal rectangles.
    for x in 0..b[0] {
        for z in 0..b[0] {
            if !free[x][z] {
                continue;
            }
            let d = free[x][z..].iter().take_while(|&&v| v).count();
            let w = free[x..]
                .iter()
                .take_while(|row| row[z..z + d].iter().all(|&v| v))
                .count();
            place(x, z, w, d, Shape::Brick, 0, false);
            for row in &mut free[x..x + w] {
                row[z..z + d].fill(false);
            }
        }
    }
}

/// Generate a dome centered on X=Z=0, standing at Y=0. The horizontal radius
/// is 3–16 studs. The rise is 8–96 Quad layers, excluding the crest studs.
/// Hollow domes have an open underside and a ring of continuous seats.
pub fn dome(
    radius: u8,
    height: u16,
    profile: Profile,
    smoothness: Smoothness,
    hollow: bool,
) -> Result<Vec<Piece>, String> {
    if !(3..=16).contains(&radius) || !(8..=96).contains(&height) {
        return Err("Use a dome radius of 3–16 studs and height of 8–96 Quad layers".into());
    }
    let levels = levels(usize::from(height) - 3, usize::from(radius), smoothness);
    let rings = contours(usize::from(radius), &levels, profile, smoothness);
    let close = (levels.len() - 1) * 2 / 3;
    let mut hole = [0; LIMIT];
    if hollow {
        // Erode the common disk by one cell so each rib and each end of a
        // cross beam has a load path all the way down to the mounting ring.
        for (z, w) in hole.iter_mut().enumerate() {
            *w = rings[..=close]
                .iter()
                .map(|r| r.width(z + 1))
                .min()
                .unwrap()
                .saturating_sub(1);
        }
    }
    let mut parts = Vec::new();
    bind(&mut parts, 0, &rings[0], &hole);
    bind(&mut parts, 1, &rings[0], &hole);
    let mut y = 2;
    for (i, pair) in levels.windows(2).enumerate() {
        if i == close {
            hole.fill(0);
            bind(&mut parts, y, &rings[i], &hole);
            y += 1;
        }
        let step = pair[1] - pair[0];
        let h = if step == 1 {
            Height::Quad
        } else {
            Height::Full
        };
        course(
            &mut parts,
            y,
            h,
            &rings[i],
            &rings[i + 1],
            &hole,
            smoothness,
        );
        y += step as i32;
    }
    Ok(parts)
}

#[cfg(test)]
mod tests {
    use super::*;

    // Trace the upper connector at each world cell through every course.
    fn check(radius: u8, height: u16, profile: Profile, detail: Smoothness, hollow: bool) {
        let parts = dome(radius, height, profile, detail, hollow).unwrap();
        let mut tops = [[(0, false); 32]; 32];
        let r = i32::from(radius);
        let mut extent = 0;
        let mut base_center = false;
        for piece in parts {
            let b = piece.brick;
            let [x, y, z] = piece.at;
            let [w, d] = piece.footprint();
            extent = extent.max(x + w).max(z + d).max(-x).max(-z);
            let mut seat = y == 0;
            for dx in 0..w {
                for dz in 0..d {
                    let edges = [dz == d - 1, dx == 0, dz == 0, dx == w - 1];
                    let rear = edges[b.direction as usize];
                    let side = edges[(b.direction as usize + 3) % 4];
                    let (stud, pocket) = match b.shape {
                        Shape::Brick => (true, true),
                        Shape::Slope => (rear, true),
                        Shape::InvertedSlope => (true, rear),
                        Shape::ConvexCorner => (rear && side, true),
                        Shape::ConvexInvertedSlope => (true, rear && side),
                        _ => panic!("unexpected dome shape"),
                    };
                    let column = &mut tops[(x + dx + 16) as usize][(z + dz + 16) as usize];
                    assert!(column.0 <= y, "body overlap at {piece:?}");
                    if column.0 == y && column.1 {
                        assert!(pocket, "stud interference at {piece:?}");
                        seat = true;
                    }
                    *column = (y + if b.height == Height::Full { 4 } else { 1 }, stud);
                    base_center |= y == 0 && x + dx == 0 && z + dz == 0;
                }
            }
            assert!(
                seat,
                "unsupported {piece:?}, radius={radius}, height={height}"
            );
        }
        assert_eq!(extent, r);
        assert_eq!(base_center, !hollow);
        assert_eq!(tops[16][16], (i32::from(height), true));
    }

    #[test]
    fn supported_shells_and_solid_domes() {
        for (r, h) in [(3, 8), (3, 47), (7, 23), (12, 56), (16, 8), (16, 96)] {
            for profile in [Profile::Onion, Profile::Hemisphere] {
                for detail in [Smoothness::Standard, Smoothness::High] {
                    check(r, h, profile, detail, true);
                    check(r, h, profile, detail, false);
                }
            }
        }
        for (r, h) in [(2, 56), (17, 56), (12, 7), (12, 97)] {
            assert!(dome(r, h, Profile::Onion, Smoothness::High, true).is_err());
        }
    }

    #[test]
    fn onion_flares_before_tapering() {
        let make = |p| dome(12, 56, p, Smoothness::High, true).unwrap();
        let onion = make(Profile::Onion);
        for shape in [
            Shape::Slope,
            Shape::InvertedSlope,
            Shape::ConvexCorner,
            Shape::ConvexInvertedSlope,
        ] {
            assert!(onion.iter().any(|p| p.brick.shape == shape));
        }
        let base = |parts: &[Piece]| {
            parts
                .iter()
                .filter(|p| p.at[1] == 0)
                .map(|p| p.at[0])
                .min()
                .unwrap()
        };
        assert_eq!(base(&onion), -9);
        let round = make(Profile::Hemisphere);
        assert_eq!(base(&round), -12);
        assert!(round.iter().all(|p| !matches!(
            p.brick.shape,
            Shape::InvertedSlope | Shape::ConvexInvertedSlope
        )));
    }

    #[test]
    #[ignore = "exhaustive"]
    fn all_domes() {
        for r in 3..=16 {
            for h in 8..=96 {
                for profile in [Profile::Onion, Profile::Hemisphere] {
                    for detail in [Smoothness::Standard, Smoothness::High] {
                        check(r, h, profile, detail, true);
                        check(r, h, profile, detail, false);
                    }
                }
            }
        }
    }
}
