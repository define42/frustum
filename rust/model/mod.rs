//! Model I/O shared by the tree CLI and MCP editor. Keeping this module
//! outside the geometry library lets both callers supply their own Serde dependencies.
pub(crate) mod blueprint;
mod builder;
pub(crate) mod glb;

pub const MAPLE: &str = include_str!("presets/maple.json");
pub const SAPLING: &str = include_str!("presets/sapling.json");
pub const VIEWER: &str = include_str!("viewer.html");
