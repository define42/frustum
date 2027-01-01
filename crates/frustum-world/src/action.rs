//! Typed live edits shared by the authoritative server and its MCP client.
use crate::{Paving, Structure, World};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct DoorAction {
    pub id: String,
    pub open: bool,
    #[serde(default, skip_serializing_if = "is_both")]
    pub leaf: crate::DoorLeaf,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub outward: Option<bool>,
}

fn is_both(leaf: &crate::DoorLeaf) -> bool {
    *leaf == crate::DoorLeaf::Both
}

impl DoorAction {
    pub fn apply(self, world: &mut World) -> Result<Structure, String> {
        world.set_door_leaf(&self.id, self.leaf, self.open, self.outward)
    }
}

#[derive(Clone, Debug, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "kind", rename_all = "camelCase", deny_unknown_fields)]
pub enum WorldAction {
    Door(DoorAction),
    Building {
        building: Structure,
    },
    RemoveBuilding {
        id: String,
    },
    Column {
        plot: [i32; 2],
        column: crate::TerrainColumn,
    },
    Terrain {
        plot: [i32; 2],
        #[schemars(range(min = -32748, max = 32787))]
        elevation: i32,
    },
    Structure {
        plot: [i32; 2],
        template: String,
    },
    Pave {
        from: [i32; 2],
        to: [i32; 2],
        #[schemars(range(min = -32748, max = 32787))]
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
            Self::Door(action) => action.apply(world).map(|_| ()),
            Self::Building { building } => world.place_building(building),
            Self::RemoveBuilding { id } => world.remove_building(&id),
            Self::Column { plot, column } => world.edit_column(plot, column),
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
