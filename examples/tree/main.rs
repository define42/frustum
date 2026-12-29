//! Generate the default maple or load another JSON blueprint with --input.

mod blueprint;
mod builder;
mod glb;
#[cfg(test)]
mod tests;

use blueprint::Model;
use std::fs;
use std::path::PathBuf;
use std::process::ExitCode;

const MAPLE: &str = include_str!("maple.json");

fn main() -> ExitCode {
    if let Err(error) = run() {
        eprintln!("tree: {error}");
        return ExitCode::FAILURE;
    }
    ExitCode::SUCCESS
}

fn run() -> Result<(), Box<dyn std::error::Error>> {
    let mut args = std::env::args().skip(1);
    let mut seed = None;
    let mut season = None;
    let mut input = None;
    let mut parts = false;
    let mut path = PathBuf::from("target/tree.glb");
    let usage = "cargo run --example tree -- [--input model.json] [--parts] [--season summer|autumn|spring] [--seed 42] [--out target/tree.glb]";
    while let Some(flag) = args.next() {
        let value = || format!("Missing value for {flag}");
        match flag.as_str() {
            "--seed" => {
                seed = Some(
                    args.next()
                        .ok_or_else(value)?
                        .parse()
                        .map_err(|_| "Use an integer from 0 to 4294967295 for --seed")?,
                )
            }
            "--season" => season = Some(args.next().ok_or_else(value)?),
            "--input" => input = Some(PathBuf::from(args.next().ok_or_else(value)?)),
            "--parts" => parts = true,
            "--out" => path = args.next().ok_or_else(value)?.into(),
            "-h" | "--help" => {
                println!("{usage}\nWrites the model and an offline HTML viewer. Add --parts to save the resolved .parts.json file.");
                return Ok(());
            }
            _ => return Err(format!("Unknown option {flag}\n{usage}").into()),
        }
    }
    if path.extension().and_then(|s| s.to_str()) != Some("glb") {
        return Err("Use a .glb filename for --out".into());
    }
    let html = path.with_extension("html");
    let list = path.with_extension("parts.json");
    let source = if let Some(file) = input {
        let canonical = file
            .canonicalize()
            .map_err(|e| format!("{}: {e}", file.display()))?;
        for output in [&path, &html].into_iter().chain(parts.then_some(&list)) {
            if output.canonicalize().is_ok_and(|p| p == canonical) {
                return Err("choose a different --out path to avoid replacing the input".into());
            }
        }
        Some(fs::read_to_string(file)?)
    } else {
        None
    };
    let model = Model::from_json(source.as_deref().unwrap_or(MAPLE), seed, season)?;
    let (bytes, triangles) = glb::encode(&model.parts, &model.palette)?;
    let mut title = model.name.clone();
    if let Some(season) = &model.season {
        title = format!("{season} {title}");
        title[..1].make_ascii_uppercase();
    }
    if let Some(dir) = path.parent() {
        fs::create_dir_all(dir)?;
    }
    fs::write(&path, &bytes)?;
    fs::write(&html, viewer(&bytes, &title, model.seed))?;
    println!("Open {} to explore the model.", html.display());
    println!(
        "{title} · seed {} · {} bricks · {triangles} triangles",
        model.seed,
        model.parts.len()
    );
    println!("Model: {}", path.display());
    if parts {
        fs::write(&list, model.resolved_json()?)?;
        println!("Parts: {}", list.display());
    }
    Ok(())
}

// Embed the complete GLB so the viewer works directly from the filesystem.
// The download button returns the exact same bytes as the standalone model.
fn viewer(bytes: &[u8], title: &str, seed: u32) -> String {
    const ALPHABET: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut encoded = String::with_capacity(bytes.len().div_ceil(3) * 4);
    for chunk in bytes.chunks(3) {
        let mut word = [0; 4];
        word[1..=chunk.len()].copy_from_slice(chunk);
        let value = u32::from_be_bytes(word);
        for i in 0..4 {
            encoded.push(if i > chunk.len() {
                '='
            } else {
                ALPHABET[((value >> (18 - 6 * i)) & 63) as usize] as char
            });
        }
    }
    let escaped = title
        .replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;");
    include_str!("viewer.html")
        .replace("SEED_VALUE", &seed.to_string())
        .replace("TREE_DATA", &encoded)
        .replace("MODEL_TITLE", &escaped)
}
