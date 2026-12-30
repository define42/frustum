//! Requests shared by the live multiplayer server and both MCP transports.
use crate::WorldAction;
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
#[serde(tag = "op", rename_all = "camelCase")]
pub enum Operation {
    Inspect(Inspect),
    Edit(Edit),
}
