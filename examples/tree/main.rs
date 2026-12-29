//! Generate a brick-built maple and an offline viewer with `cargo run --example tree`.

mod glb;
mod maple;
#[cfg(test)]
mod tests;

use frustum_brick::{Brick, Height, Shape};
use maple::tree;
use std::path::PathBuf;
use std::process::ExitCode;

#[derive(Clone, Debug, PartialEq)]
struct Part {
    brick: Brick,
    // Minimum corner. X and Z count cells, Y counts Quad layers.
    pos: [i32; 3],
    color: usize,
}

const COLOR_COUNT: usize = 17;
type Palette = [(&'static str, u32); COLOR_COUNT];

// Use RGB666 colours so each GLB material matches its Brick Studio ID.
fn palette(season: &str) -> Option<Palette> {
    let leaves = match season {
        "summer" => [0x104935, 0x106145, 0x208249, 0x459a35, 0x75ba35, 0xa2ca41],
        "autumn" => [0x8a2424, 0xba3118, 0xdb4514, 0xef6914, 0xff9610, 0xffc228],
        "spring" => [0xb24969, 0xd7698a, 0xeb829a, 0xffa6b6, 0xffcad2, 0xffe7df],
        _ => return None,
    };
    Some([
        ("Plinth", 0x24313d),
        ("Sandstone", 0xc29a61),
        ("Earth", 0x71452d),
        ("Meadow", 0x719a3d),
        ("Moss", 0x9ab645),
        ("Slate", 0x616d75),
        ("Stone", 0x9ea6a2),
        ("Bark", 0x512d24),
        ("Heartwood", 0x71412d),
        ("Chestnut", 0x965531),
        ("Deep leaves", leaves[0]),
        ("Shaded leaves", leaves[1]),
        ("Leaves", leaves[2]),
        ("Fresh leaves", leaves[3]),
        ("Sunlit leaves", leaves[4]),
        ("Tips", leaves[5]),
        ("Blossom", 0xffca35),
    ])
}

fn main() -> ExitCode {
    if let Err(error) = run() {
        eprintln!("tree: {error}");
        return ExitCode::FAILURE;
    }
    ExitCode::SUCCESS
}

fn run() -> Result<(), Box<dyn std::error::Error>> {
    let mut args = std::env::args().skip(1);
    let mut seed = 42;
    let mut season = "summer".to_string();
    let mut path = PathBuf::from("target/tree.glb");
    let usage = "cargo run --example tree -- [--season summer|autumn|spring] [--seed 42] [--out target/tree.glb]";
    while let Some(flag) = args.next() {
        let value = || format!("Missing value for {flag}");
        match flag.as_str() {
            "--seed" => {
                seed = args
                    .next()
                    .ok_or_else(value)?
                    .parse()
                    .map_err(|_| "Use an integer from 0 to 4294967295 for --seed")?
            }
            "--season" => season = args.next().ok_or_else(value)?,
            "--out" => path = args.next().ok_or_else(value)?.into(),
            "-h" | "--help" => {
                println!("{usage}\nWrites the model and a matching offline HTML viewer.");
                return Ok(());
            }
            _ => return Err(format!("Unknown option {flag}\n{usage}").into()),
        }
    }
    if path.extension().and_then(|s| s.to_str()) != Some("glb") {
        return Err("Use a .glb filename for --out".into());
    }
    let colors = palette(&season).ok_or("Choose summer, autumn or spring for --season")?;
    let parts = tree(seed);
    let (bytes, triangles) = glb::encode(&parts, &colors)?;
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir)?;
    }
    std::fs::write(&path, &bytes)?;
    let html = path.with_extension("html");
    std::fs::write(&html, viewer(&bytes, &season, seed))?;
    println!("Open {} to explore the tree.", html.display());
    println!(
        "Maple · {season} · seed {seed} · {} bricks · {triangles} triangles",
        parts.len()
    );
    println!("Model: {}", path.display());
    Ok(())
}

// Embed the complete GLB so the viewer works directly from the filesystem.
// The download button returns the exact same bytes as the standalone model.
fn viewer(bytes: &[u8], season: &str, seed: u32) -> String {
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
    let mut title = season.to_owned();
    title[..1].make_ascii_uppercase();
    include_str!("viewer.html")
        .replace("SEASON", &title)
        .replace("SEED_VALUE", &seed.to_string())
        .replace("TREE_DATA", &encoded)
}
