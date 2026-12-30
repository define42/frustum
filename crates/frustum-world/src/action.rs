//! Typed live edits shared by the authoritative server and its MCP client.
use crate::{Paving, Structure, World};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "kind", rename_all = "camelCase", deny_unknown_fields)]
pub enum WorldAction {
    Door {
        id: String,
        open: bool,
    },
    Building {
        building: Structure,
    },
    RemoveBuilding {
        id: String,
    },
    Terrain {
        plot: [i32; 2],
        elevation: i32,
    },
    Structure {
        plot: [i32; 2],
        template: String,
    },
    Pave {
        from: [i32; 2],
        to: [i32; 2],
        elevation: i32,
        paving: Paving,
    },
    Regenerate {
        chunk: [i32; 2],
    },
}

impl WorldAction {
    pub fn apply(self, world: &mut World) -> Result<(), String> {
        match self {
            Self::Door { id, open } => world.set_door(&id, open),
            Self::Building { building } => world.place_building(building),
            Self::RemoveBuilding { id } => world.remove_building(&id),
            Self::Terrain { plot, elevation } => world.edit_terrain(plot, elevation),
            Self::Structure { plot, template } => world.place_structure(plot, &template),
            Self::Pave {
                from,
                to,
                elevation,
                paving,
            } => world.pave(from, to, elevation, paving),
            Self::Regenerate { chunk } => world.regenerate_chunk(chunk),
        }
    }
}
