//! Brick placements shared by procedural architecture and authored templates.
#![forbid(unsafe_code)]

mod door;
mod merge;

use serde::{Deserialize, Serialize};

pub use merge::{
    join_cells, merge_bricks, merge_chunk_bricks, pack_cells, repack_chunk_bricks, sweep_cells,
};

/// A resolved placement. Keys use slash-separated reference names. Reordering
/// declarations does not change placement identity. The numeric ID is for Rust
/// and Postcard. Use BrickId::to_string for JavaScript/JSON interchange.
#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub struct Placement {
    /// Runtime clockwise quarter-turn about a door hinge. Saved in the building
    /// plan, never in the catalogue, mounting ID or Postcard pack.
    #[serde(skip)]
    pub swing: i8,
    pub key: String,
    pub brick_id: u64,
    pub at: [i32; 3],
}
