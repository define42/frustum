//! Generate a v1 parts blueprint from the starter pack for the Frustum viewer.
//! Run with: cargo run -p frustum-content --example region -- target/starter.frcp
use frustum_brick::id::BrickId;
use frustum_content::Pack;
use serde_json::json;
use std::{collections::BTreeSet, env, fs};

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let mut args = env::args().skip(1);
    let path = args.next().ok_or("Usage: region PACK.frcp [SEED]")?;
    let seed = args.next().map(|s| s.parse()).transpose()?.unwrap_or(102);
    let library = Pack::from_bytes(&fs::read(path)?)?;
    let region = library.preview(None, seed, [-6, -6], [12, 12])?;

    // Keep all 64 bits intact for JSON clients. The starter library uses the
    // same standard nonmetallic finish as the resolved blueprint format.
    let mut colors = BTreeSet::new();
    let mut parts = Vec::with_capacity(region.len());
    for placement in region {
        let id = BrickId::try_from(placement.brick_id)?;
        colors.insert(id.decode().color);
        parts.push(json!({"brickId":id.to_string(), "at":placement.at}));
    }
    let palette: Vec<_> = colors
        .into_iter()
        .map(|rgb| {
            let color = format!("#{rgb:06X}");
            json!({"name":color, "rgb":color})
        })
        .collect();
    let blueprint = json!({
        "version":1, "name":"Frustum region", "seed":seed,
        "palette":palette, "parts":parts
    });
    serde_json::to_writer_pretty(std::io::stdout().lock(), &blueprint)?;
    Ok(())
}
