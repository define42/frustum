//! Compile the editable model once. Clients only need a table of Brick IDs,
//! eight bytes per placement and the skyline, even for an 85,000-piece city.
#[allow(dead_code)]
#[path = "src/grid.rs"]
mod grid;
use flate2::read::GzDecoder;
use frustum_brick::{architecture::Piece, id::BrickId, Shape};
use grid::{PLOTS, PLOT_STUDS};
use serde::Deserialize;
use std::{collections::BTreeMap, env, fs, io::Read, path::PathBuf};

#[derive(Deserialize)]
struct Model {
    version: u32,
    parts: Vec<Part>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Part {
    at: [i16; 3],
    brick_id: String,
}

fn main() {
    const SOURCE: &str = "../../examples/world/landmarks/minas-tirith.json.gz";
    println!("cargo:rerun-if-changed={SOURCE}");
    let out = PathBuf::from(env::var_os("OUT_DIR").unwrap());
    let mut json = Vec::new();
    GzDecoder::new(fs::File::open(SOURCE).unwrap())
        .read_to_end(&mut json)
        .unwrap();
    let model: Model = serde_json::from_slice(&json).expect("Minas Tirith blueprint");
    assert_eq!(model.version, 1);
    let mut palette = BTreeMap::new();
    let mut ids = Vec::new();
    let mut parts = Vec::new();
    // A row-major 7-chunk square. Keep distant sampling independent of
    // building the detailed collision index and contact masks.
    const SIDE: i32 = 7 * PLOTS;
    const WIDTH: i32 = SIDE * PLOT_STUDS;
    let mut roofs = vec![(0u16, 0u32); (SIDE * SIDE) as usize];
    for Part { at, brick_id } in model.parts {
        let id: BrickId = brick_id.parse().expect("Invalid landmark design ID");
        let index = palette.entry(id.raw()).or_insert_with(|| {
            let i = u16::try_from(ids.len() / 8).unwrap();
            ids.extend(id.raw().to_le_bytes());
            i
        });
        parts.extend(at.into_iter().flat_map(i16::to_le_bytes));
        parts.extend(index.to_le_bytes());
        let brick = id.brick().unwrap();
        assert_ne!(brick.shape, Shape::Minifigure, "Remove the demo visitor");
        let at = at.map(i32::from);
        let [w, d] = Piece::new(at, brick).footprint();
        let [x, y, z] = [at[0] + WIDTH / 2, at[1] + 1, at[2] + WIDTH / 2];
        let top = y + brick.height_layers();
        assert!(x >= 0 && z >= 0 && x + w <= WIDTH && z + d <= WIDTH);
        assert!(y >= 0 && top <= i32::from(i16::MAX) - grid::COMPACT_ELEVATION);
        for j in z / PLOT_STUDS..=(z + d - 1) / PLOT_STUDS {
            for i in x / PLOT_STUDS..=(x + w - 1) / PLOT_STUDS {
                let roof = &mut roofs[(j * SIDE + i) as usize];
                if top > i32::from(roof.0) {
                    *roof = (top as u16, id.decode().color);
                }
            }
        }
    }
    let roofs: Vec<_> = roofs
        .into_iter()
        .flat_map(|(y, rgb)| y.to_le_bytes().into_iter().chain(rgb.to_le_bytes()))
        .collect();
    fs::write(out.join("roofs.bin"), roofs).unwrap();
    fs::write(out.join("designs.bin"), ids).unwrap();
    fs::write(out.join("parts.bin"), parts).unwrap();
}
