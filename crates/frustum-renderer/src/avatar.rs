//! One neutral type-42 mesh and thirteen poses shared by the crowd.
#[repr(C)]
#[derive(Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
pub struct Vertex {
    pub position: [f32; 3],
    pub normal: [f32; 3],
    pub color: [f32; 3],
}

type Rgb = [f32; 3];

// Keep the twelve harbour colours in step with the overhead label swatches.
const JACKETS: [u32; 12] = [
    0xff4734, 0x2592ff, 0x53ce76, 0xb271ff, 0xffbd20, 0x17c6c5, 0xff519c, 0x6a68ff, 0xb3da36,
    0xff792f, 0xd252db, 0x76d6ff,
];

fn linear(c: f32) -> f32 {
    if c <= 0.04045 {
        c / 12.92
    } else {
        ((c + 0.055) / 1.055).powf(2.4)
    }
}

fn rgb(hex: u32) -> Rgb {
    let [_, r, g, b] = hex.to_be_bytes();
    [r, g, b].map(|c| linear(f32::from(c) / 255.))
}

fn hsl(h: f32, s: f32, l: f32) -> Rgb {
    let a = s * l.min(1. - l);
    [0., 8., 4.].map(|n| {
        let k = (n + 12. * h).rem_euclid(12.);
        l - a * (k - 3.).min(9. - k).clamp(-1., 1.)
    })
}

fn fabric(id: u32) -> (Rgb, Rgb) {
    if id == 1 {
        return (rgb(JACKETS[0]), rgb(0xff9827));
    }
    let jacket = match JACKETS.get(id.wrapping_sub(1) as usize) {
        Some(&hex) => rgb(hex),
        None => hsl((f64::from(id) * 0.618034).fract() as f32, 0.83, 0.55).map(linear),
    };
    // Offset the sleeve in linear HSL, preserving the original two-tone design.
    let [r, g, b] = jacket;
    let hi = r.max(g).max(b);
    let lo = r.min(g).min(b);
    let d = hi - lo;
    let h = if hi == r {
        (g - b) / d
    } else if hi == g {
        2. + (b - r) / d
    } else {
        4. + (r - g) / d
    };
    let l = (hi + lo) * 0.5;
    let s = d / (1. - (2. * l - 1.).abs());
    let sleeve = hsl(h / 6. + 0.04, (s - 0.12).max(0.), (l + 0.13).min(1.));
    (jacket, sleeve)
}

/// The vertex shader replaces the two fabric dyes. All other colours are
/// already linear and need no per-player adjustment.
pub fn neutral(data: &[f32]) -> Vec<Vertex> {
    let (jacket, sleeve) = fabric(1);
    data.as_chunks::<9>()
        .0
        .iter()
        .map(|&[x, y, z, nx, ny, nz, r, g, b]| {
            let color = [r, g, b];
            let matches = |dye: Rgb| (0..3).all(|i| (color[i] - dye[i]).abs() < 1e-5);
            let color = if matches(jacket) {
                [-1.; 3]
            } else if matches(sleeve) {
                [-2.; 3]
            } else {
                color
            };
            Vertex {
                position: [x, y, z],
                normal: [nx, ny, nz],
                color,
            }
        })
        .collect()
}

// The shader fetches two adjacent RGBA texels per vertex. A single upload
// for each pose serves every visible minifigure for the whole session.
pub const WIDTH: usize = 512;
pub const POSES: usize = 13;

pub fn texels(data: &[f32]) -> Vec<[f32; 4]> {
    let mut out = Vec::new();
    for &[x, y, z, nx, ny, nz, ..] in data.as_chunks::<9>().0 {
        out.push([x, y, z, 0.]);
        out.push([nx, ny, nz, 0.]);
    }
    out.resize(out.len().next_multiple_of(WIDTH), [0.; 4]);
    out
}

/// Up to two step poses, two jump poses and one glance can overlap.
/// The neutral pose supplies the remainder. Send only these weights and
/// transforms each frame, regardless of the mesh's vertex count.
#[repr(C)]
#[derive(Clone, Copy, bytemuck::Zeroable, bytemuck::Pod)]
pub struct Player {
    pub transform: [f32; 4],
    pub jacket: Rgb,
    pub sleeve: Rgb,
    pub rows: [f32; 4],
    pub weights: [f32; 4],
    pub fifth: [f32; 2],
}

impl Player {
    pub fn new(id: u32, transform: [f32; 4], weights: &[f32], rows_per_pose: u32) -> Self {
        let (jacket, sleeve) = fabric(id);
        let mut player = Self {
            transform,
            jacket,
            sleeve,
            rows: [0.; 4],
            weights: [0.; 4],
            fifth: [0.; 2],
        };
        for (i, (pose, &weight)) in weights
            .iter()
            .take(POSES)
            .enumerate()
            .filter(|&(_, &w)| w > 0. && w <= 1.)
            .enumerate()
        {
            let row = (pose as u32 * rows_per_pose) as f32;
            if i == 4 {
                player.fifth = [row, weight];
                break;
            }
            player.rows[i] = row;
            player.weights[i] = weight;
        }
        player
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn players_share_pose_data_but_keep_their_own_transforms_and_uniforms() {
        let data: Vec<f32> = [JACKETS[0], 0xff9827, 0xf3b080]
            .into_iter()
            .flat_map(|hex| {
                let [r, g, b] = rgb(hex);
                [1., 2., 3., 0., 0., 1., r, g, b]
            })
            .collect();
        let base = neutral(&data);
        assert_eq!(base[0].color, [-1.; 3]);
        assert_eq!(base[1].color, [-2.; 3]);
        assert_eq!(base[2].color, rgb(0xf3b080));
        let pose = texels(&data);
        assert_eq!(pose.len(), WIDTH);
        assert_eq!(pose[4], [1., 2., 3., 0.]);
        assert_eq!(pose[5], [0., 0., 1., 0.]);
        let player = Player::new(2, [1., 2., 3., 4.], &[], 1);
        assert_eq!(player.transform, [1., 2., 3., 4.]);
        assert_eq!(player.jacket, rgb(JACKETS[1]));
        assert_ne!(player.sleeve, rgb(0xff9827));
        assert_eq!(player.weights, [0.; 4]);
    }

    #[test]
    fn packs_every_active_pose_across_walk_jump_and_glance() {
        let mut weights = [0.; 13];
        for i in [0, 7, 9, 10, 12] {
            weights[i] = 0.125;
        }
        let player = Player::new(1, [0.; 4], &weights, 48);
        assert_eq!(player.rows, [0., 336., 432., 480.]);
        assert_eq!(player.weights, [0.125; 4]);
        assert_eq!(player.fifth, [576., 0.125]);
        assert_eq!(size_of::<Player>(), 80);
    }
}
