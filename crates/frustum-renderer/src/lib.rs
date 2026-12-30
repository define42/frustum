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
#[cfg(any(target_arch = "wasm32", feature = "headless"))]
mod pipeline;
#[cfg(any(test, target_arch = "wasm32"))]
mod scene;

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
    fn shaders_validate() {
        let module = naga::front::wgsl::parse_str(include_str!("world.wgsl")).unwrap();
        naga::valid::Validator::new(
            naga::valid::ValidationFlags::all(),
            naga::valid::Capabilities::empty(),
        )
        .validate(&module)
        .unwrap();
    }
}
