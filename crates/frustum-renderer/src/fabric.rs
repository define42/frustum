//! Player colours shared by the GPU and CPU renderers.
pub(super) type Rgb = [f32; 3];

// Keep the twelve harbour colours in step with the overhead label swatches.
pub(super) const JACKETS: [u32; 12] = [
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

pub(super) fn rgb(hex: u32) -> Rgb {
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

pub(super) fn fabric(id: u32) -> (Rgb, Rgb) {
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
