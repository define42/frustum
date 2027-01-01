//! Browser and optional headless renderers for Frustum's chunk-relative world.
#![forbid(unsafe_code)]

#[cfg(any(test, target_arch = "wasm32", feature = "headless"))]
#[cfg_attr(not(any(test, target_arch = "wasm32")), allow(dead_code))]
mod fabric;

#[cfg(any(test, target_arch = "wasm32"))]
mod avatar;
#[cfg(any(test, target_arch = "wasm32"))]
mod bevel;
#[cfg(any(test, target_arch = "wasm32", feature = "headless"))]
mod clouds;
#[cfg(any(test, target_arch = "wasm32"))]
mod gait;
#[cfg(target_arch = "wasm32")]
mod gpu;
#[cfg(all(feature = "headless", not(target_arch = "wasm32")))]
pub mod headless;
#[cfg(any(test, target_arch = "wasm32", feature = "headless"))]
mod lighting;
#[cfg(any(test, target_arch = "wasm32"))]
mod page;
#[cfg(any(test, target_arch = "wasm32"))]
mod particles;
#[cfg(any(target_arch = "wasm32", feature = "headless"))]
mod pipeline;
#[cfg(any(test, target_arch = "wasm32"))]
mod scene;

// Build the optional diagnostic module only when a player requests it.
#[cfg(any(test, target_arch = "wasm32"))]
fn mesh_shader() -> String {
    [include_str!("world.wgsl"), include_str!("mesh_view.wgsl")].concat()
}

/// Store the 17 finish bits from Parameters::material_bits in one exact f32.
/// Bit 17 requests procedural plate studs. Ordinary plastic uses -104..=0.
pub fn packed_material(bits: u32) -> f32 {
    -(128. + bits as f32)
}

/// Only opacity 7 with transmission 0 can write opaque depth and cast shadows.
pub fn is_transparent(material: f32) -> bool {
    material <= -128. && (((-material - 128.) as u32 >> 11) & 63) != (7 << 3)
}

/// Pack the remaining thickness and finish in the opaque instance material.
/// Each plastic code is between -104 and 0, so it fits within a 128-wide
/// interval. The vertex shader unpacks this once per vertex in world.wgsl.
#[cfg(any(test, target_arch = "wasm32", feature = "headless"))]
fn stack_material(layers: f32, finish: f32) -> f32 {
    8. + 128. * layers - finish
}

/// Leave two chunks between the skyline and the far clip plane.
#[cfg(any(test, target_arch = "wasm32", feature = "headless"))]
const HORIZON: f32 = 4096.;

#[cfg(test)]
mod tests {
    #[test]
    fn finish_codes_fit_without_rounding_or_confusing_solid_and_blended_draws() {
        for bits in 0..1 << 20 {
            let material = super::packed_material(bits);
            assert_eq!((-material - 128.) as u32, bits);
            let opacity = (bits >> 14) & 7;
            let transmission = (bits >> 11) & 7;
            assert_eq!(
                super::is_transparent(material),
                opacity != 7 || transmission != 0
            );
        }
        for material in [
            -103.16,
            -1.25,
            0.,
            1.,
            3.,
            7.,
            8.,
            super::stack_material(24., -1.25),
        ] {
            assert!(!super::is_transparent(material));
        }
    }

    #[test]
    fn shader_tables_match_the_id() {
        use frustum_brick::id::{IOR_VALUES, ROUGHNESS_VALUES};
        let shader = include_str!("world.wgsl");
        for (start, expected) in [
            (
                "const ROUGHNESS = array<f32,16>(",
                ROUGHNESS_VALUES.as_slice(),
            ),
            ("const IOR = array<f32,8>(", IOR_VALUES.as_slice()),
        ] {
            let (_, tail) = shader.split_once(start).unwrap();
            let (values, _) = tail.split_once(')').unwrap();
            let table: Vec<f32> = values
                .split(',')
                .map(|v| v.trim().parse().unwrap())
                .collect();
            assert_eq!(table, expected);
        }
    }

    #[test]
    fn shaders_validate() {
        let module = naga::front::wgsl::parse_str(&super::mesh_shader()).unwrap();
        naga::valid::Validator::new(
            naga::valid::ValidationFlags::all(),
            naga::valid::Capabilities::empty(),
        )
        .validate(&module)
        .unwrap();
    }
}
