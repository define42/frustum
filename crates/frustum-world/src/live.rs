//! Requests shared by the live multiplayer server and both MCP transports.
use crate::{Changes, WorldAction};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

/// Private to one MCP editor. Never accept this from a public tool argument.
pub type ControllerId = [u8; 16];

#[derive(Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Walk {
    /// World-space [x,z] axes, each from -1 to 1. East is +X and north is -Z.
    #[serde(default)]
    #[schemars(inner(range(min = -1, max = 1)))]
    pub movement: [f64; 2],
    /// Hold the input for this many live server ticks at 60 Hz. Defaults to one second.
    #[serde(default = "default_steps")]
    #[schemars(range(min = 1, max = 180))]
    pub steps: u16,
    /// Press jump when starting this move.
    #[serde(default)]
    pub jump: bool,
    /// Sprint while moving.
    #[serde(default)]
    pub sprint: bool,
}

fn default_steps() -> u16 {
    60
}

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
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Performance {
    /// Limit results to this connected browser's player ID. Omit for all browsers.
    #[serde(skip_serializing_if = "Option::is_none")]
    #[schemars(range(min = 1))]
    pub player_id: Option<u32>,
    /// Most recent reports per player, newest first. Defaults to one.
    #[serde(default = "latest")]
    #[schemars(range(min = 1, max = 15))]
    pub samples: u8,
}

fn latest() -> u8 {
    1
}

impl Performance {
    pub const MAX_SAMPLES: u8 = 15;

    pub fn validate(&self) -> Result<(), String> {
        if self.player_id == Some(0) {
            return Err("playerId must be positive".into());
        }
        if !(1..=Self::MAX_SAMPLES).contains(&self.samples) {
            return Err(format!("Use 1–{} samples per player", Self::MAX_SAMPLES));
        }
        Ok(())
    }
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
    Performance(Performance),
    Edit(Edit),
    Join {
        controller: ControllerId,
    },
    Walk {
        controller: ControllerId,
        input: Walk,
    },
    Leave {
        controller: ControllerId,
    },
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

impl Operation {
    /// Only whole-world operations can carry a content pack or saved world.
    pub fn is_transfer(&self) -> bool {
        matches!(
            self,
            Self::Reload { .. } | Self::Replace { .. } | Self::Reset { .. }
        )
    }
}
