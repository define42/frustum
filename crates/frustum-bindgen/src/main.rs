//! Keep the packaging tool version in Cargo.lock alongside the renderer.
use std::{env, error::Error};

fn main() -> Result<(), Box<dyn Error>> {
    let args: Vec<_> = env::args_os().collect();
    let [_, input, dir] = args.as_slice() else {
        return Err("Usage: frustum-bindgen input.wasm output-directory".into());
    };
    wasm_bindgen_cli_support::Bindgen::new()
        .input_path(input)
        .out_name("renderer")
        .no_modules(true)?
        .typescript(false)
        .generate(dir)?;
    Ok(())
}
