//! A repeating cloud tile shared by sky and surface lighting.
pub(super) const SIZE: u32 = 512;

fn index(x: i32, z: i32) -> usize {
    let wrap = |v: i32| v.rem_euclid(SIZE as i32) as usize;
    wrap(z) * SIZE as usize + wrap(x)
}

// Accumulate overlapping elliptical puffs. The density and its slope both
// reach zero at the rim. Wrap every contribution, including across corners.
fn puff(field: &mut [f32], x: f32, z: f32, rx: f32, rz: f32, strength: f32) {
    let x_range = (x - rx).ceil() as i32..=(x + rx).floor() as i32;
    let (sx, sz) = (rx.recip(), rz.recip());
    for j in (z - rz).ceil() as i32..=(z + rz).floor() as i32 {
        let dz = (j as f32 - z) * sz;
        for i in x_range.clone() {
            let dx = (i as f32 - x) * sx;
            let h = (1. - dz * dz - dx * dx).max(0.);
            field[index(i, j)] += strength * h * h;
        }
    }
}

fn smooth(t: f32) -> f32 {
    let t = t.clamp(0., 1.);
    t * t * (3. - 2. * t)
}

/// Bake once at startup. Each RGBA8 texel holds coverage, rim brightness
/// and the X and Z components of an upward normal remapped to [0, 1].
pub(super) fn generate() -> Vec<u8> {
    // A fixed xorshift32 sequence keeps the sky independent of world edits.
    let mut state = 0x7125_fe80_u32;
    let mut random = || {
        state ^= state << 13;
        state ^= state >> 17;
        state ^= state << 5;
        (state >> 8) as f32 / 16_777_216.
    };
    let mut field = vec![0.; (SIZE * SIZE) as usize];
    // Double the frequency and reduce the weight from banks to wisps.
    for (count, radius, strength) in [
        (42, 75., 1.),
        (150, 39., 0.7),
        (600, 19., 0.44),
        (2400, 9., 0.28),
        (9000, 4.5, 0.18),
    ] {
        for _ in 0..count {
            let x = random() * SIZE as f32;
            let z = random() * SIZE as f32;
            let rz = radius * (0.66 + 0.66 * random());
            let rx = rz * (1. + 0.4 * random());
            puff(&mut field, x, z, rx, rz, strength);
        }
    }

    let mut tile = Vec::with_capacity(field.len() * 4);
    for z in 0..SIZE as i32 {
        for x in 0..SIZE as i32 {
            let d = field[index(x, z)];
            let coverage = smooth((d - 2.52) / 0.85);
            let rim = 1. - smooth((d - 2.61) / 1.49);
            // A wider stencil shades the billows without exaggerating fine wisps.
            let nx = field[index(x - 4, z)] - field[index(x + 4, z)];
            let nz = field[index(x, z - 4)] - field[index(x, z + 4)];
            let scale = 0.5 / (0.31 + nx * nx + nz * nz).sqrt();
            let rgba = [coverage, rim, 0.5 + nx * scale, 0.5 + nz * scale];
            tile.extend(rgba.map(|v| (v * 255. + 0.5) as u8));
        }
    }
    tile
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn puffs_wrap_across_both_seams() {
        let n = SIZE as usize;
        let mut field = vec![0.; n * n];
        puff(&mut field, 0., 0., 4., 3., 1.);
        assert!(field[n + 1] > 0.);
        assert_eq!(field[1], field[n - 1]);
        assert_eq!(field[n], field[(n - 1) * n]);
        assert_eq!(field[n + 1], field[n * n - 1]);
    }

    #[test]
    fn tile_has_repeatable_coverage_clearings_and_bright_edges() {
        let tile = generate();
        assert!(tile == generate());
        let n = (SIZE * SIZE) as usize;
        assert_eq!(tile.len(), 4 * n);
        let mut total = 0;
        let mut clear = 0;
        let mut cores = 0;
        for &[coverage, rim, bx, bz] in tile.as_chunks::<4>().0 {
            total += usize::from(coverage);
            clear += usize::from(coverage == 0);
            cores += usize::from(coverage == 255 && rim < 20);
            if (1..128).contains(&coverage) {
                assert!(rim > 200);
            }
            let [x, z] = [bx, bz].map(|b| f32::from(b) / 127.5 - 1.);
            assert!(x * x + z * z <= 1.);
        }
        let mean = total as f32 / (255 * n) as f32;
        assert!((0.35..0.45).contains(&mean));
        assert!(clear > n / 3 && cores > n / 10);
    }
}
