//! Requests shared by the live multiplayer server and both MCP transports.
use crate::{Changes, WorldAction};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

#[derive(Deserialize, Serialize, JsonSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Inspect {
    /// Include plots and a brick count for this signed [chunkX,chunkZ].
    #[serde(skip_serializing_if = "Option::is_none")]
    pub chunk: Option<[i32; 2]>,
    /// Include the server's saved world changes.
    #[serde(default)]
    pub include_changes: bool,
}

#[derive(Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Edit {
    /// Current server revision from inspect_live_world.
    pub revision: u64,
    /// Ordered live world edits. Coordinates are plots, elevations are Quad layers.
    #[schemars(length(min = 1, max = 64))]
    pub edits: Vec<WorldAction>,
}

#[derive(Deserialize, Serialize)]
#[serde(tag = "op", rename_all = "camelCase", deny_unknown_fields)]
pub enum Operation {
    Inspect(Inspect),
    Edit(Edit),
    /// Only reload may migrate the existing save to another content checksum.
    /// A supplied pack is a base64-encoded compiled library, never a server path.
    Reload {
        revision: u64,
        pack: Option<String>,
    },
    Replace {
        revision: u64,
        changes: Changes,
        pack: Option<String>,
    },
    Reset {
        revision: u64,
        seed: u32,
        pack: Option<String>,
    },
}
