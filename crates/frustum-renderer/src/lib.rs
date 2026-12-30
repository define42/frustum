//! Browser renderer for Frustum's streamed, chunk-relative world.
#![forbid(unsafe_code)]

#[cfg(any(test, target_arch = "wasm32"))]
mod avatar;
#[cfg(any(test, target_arch = "wasm32"))]
mod bevel;
#[cfg(target_arch = "wasm32")]
mod gpu;
#[cfg(any(test, target_arch = "wasm32"))]
mod page;
#[cfg(target_arch = "wasm32")]
mod pipeline;
#[cfg(any(test, target_arch = "wasm32"))]
mod scene;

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
