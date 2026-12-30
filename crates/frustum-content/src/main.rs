//! Check content or prepare a browser/game pack without running MCP.
#[cfg(not(target_arch = "wasm32"))]
fn run() -> Result<(), String> {
    use frustum_content::Registry;
    use std::{env, fs, io::Write};
    let args: Vec<_> = env::args().skip(1).collect();
    let usage = "Usage: frustum-content schema | check DIR | compile DIR NEW_FILE.frcp";
    match args.as_slice() {
        [cmd] if cmd == "schema" => {
            println!(
                "{}",
                serde_json::to_string_pretty(&frustum_content::schema())
                    .map_err(|e| e.to_string())?
            );
        }
        [cmd] if cmd == "--help" || cmd == "-h" => println!("{usage}"),
        [cmd, root] if cmd == "check" => {
            let library = Registry::load(root)?;
            println!("Validated {} assets", library.iter().len());
        }
        [cmd, root, file] if cmd == "compile" => {
            let library = Registry::load(root)?;
            let bytes = library.compile()?;
            let mut out = fs::File::create_new(file).map_err(|e| format!("{file}: {e}"))?;
            out.write_all(&bytes).map_err(|e| format!("{file}: {e}"))?;
            println!(
                "Compiled {} assets into {file} ({} bytes)",
                library.iter().len(),
                bytes.len()
            );
        }
        _ => return Err(usage.into()),
    }
    Ok(())
}

#[cfg(not(target_arch = "wasm32"))]
fn main() {
    if let Err(message) = run() {
        eprintln!("{message}");
        std::process::exit(1)
    }
}

#[cfg(target_arch = "wasm32")]
fn main() {}
