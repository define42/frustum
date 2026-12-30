//! Requests shared by the live multiplayer server and both MCP transports.
use crate::{Changes, WorldAction};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

/// Browser's projection and horizon availability, independent of physics.
#[derive(Clone, Copy, Debug, PartialEq, Deserialize, Serialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct CameraSettings {
    pub vertical_fov: f32,
    pub aspect: f32,
    pub landscape_ready: bool,
}

impl CameraSettings {
    pub fn validate(self) -> Result<(), String> {
        if !(0.1..=3.0).contains(&self.vertical_fov)
            || !(0.1..=10.).contains(&self.aspect)
        {
            return Err("Invalid camera projection".into());
        }
        Ok(())
    }
}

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
    /// Press jump on land or hold to rise when starting in deep water.
    #[serde(default)]
    pub jump: bool,
    /// Sprint on land or dive in deep water.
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

fn width() -> u32 {
    640
}
fn height() -> u32 {
    480
}

#[derive(Clone, Copy, Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct RenderRegion {
    /// Center chunk [x,z]. Each chunk is 64 by 64 studs.
    #[serde(default)]
    pub chunk: [i32; 2],
    /// 0 renders the selected chunk. 1 includes all eight neighbors.
    #[serde(default)]
    #[schemars(range(max = 1))]
    pub radius: u8,
    /// Output pixels, default 640. At most 786432 pixels in total.
    #[serde(default = "width")]
    #[schemars(range(min = 128, max = 1024))]
    pub width: u32,
    /// Output pixels, default 480.
    #[serde(default = "height")]
    #[schemars(range(min = 128, max = 1024))]
    pub height: u32,
}

#[derive(Clone, Copy, Deserialize, Serialize, JsonSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct RenderPlayer {
    /// Connected player ID from inspect_live_world, including an MCP guest.
    #[schemars(range(min = 1))]
    pub player_id: u32,
    /// Output pixels, default 640. At most 786432 pixels in total.
    #[serde(default = "width")]
    #[schemars(range(min = 128, max = 1024))]
    pub width: u32,
    /// Output pixels, default 480.
    #[serde(default = "height")]
    #[schemars(range(min = 128, max = 1024))]
    pub height: u32,
}

#[derive(Clone, Copy, Deserialize, Serialize)]
#[serde(tag = "view", rename_all = "camelCase", deny_unknown_fields)]
pub enum Render {
    Region(RenderRegion),
    Player(RenderPlayer),
}

impl Render {
    pub fn dimensions(self) -> Result<(u32, u32), String> {
        let (w, h) = match self {
            Self::Region(r) => {
                if r.radius > 1 {
                    return Err("Use a chunk radius of 0 or 1".into());
                }
                crate::origin(r.chunk)?;
                for d in [-i32::from(r.radius), i32::from(r.radius)] {
                    crate::origin(r.chunk.map(|v| v + d))?;
                }
                (r.width, r.height)
            }
            Self::Player(p) => {
                if p.player_id == 0 {
                    return Err("playerId must be positive".into());
                }
                (p.width, p.height)
            }
        };
        if !(128..=1024).contains(&w) || !(128..=1024).contains(&h) || w * h > 1024 * 768 {
            return Err("Use 128–1024 pixels per side and at most 786432 pixels total".into());
        }
        Ok((w, h))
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
    Render(Render),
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
