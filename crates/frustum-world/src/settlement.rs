//! A save holds one plan per building. The spatial index holds only the pieces
//! in each reserved plot, so rendering and contact queries stay chunk-local.
use crate::building_parts::{partition, BuildingPlot};
use crate::{chunk_of, Edit, World, MAX_EDITS, MAX_FEATURE_PARTS, PLOT_STUDS};
use frustum_architecture::{DoorLayout, Plan};
use frustum_brick::{
    id::{BrickId, Parameters},
    Height, Shape,
};
use frustum_content::{Feature, Placement};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};

pub const MAX_BUILDINGS: usize = 128;

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Structure {
    /// A unique, stable name within this world.
    pub id: String,
    /// Optional pack template. The plan holds the current rotation and door state.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub template: Option<String>,
    /// Northwest plot after rotating the plan.
    pub plot: [i32; 2],
    /// Top of the prepared building site, in Quad layers.
    #[schemars(range(min = -32748, max = 32787))]
    pub elevation: i32,
    pub plan: Plan,
}

/// Select a leaf as seen from outside the building.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "lowercase")]
pub enum DoorLeaf {
    #[default]
    Both,
    Left,
    Right,
}

impl Structure {
    pub(super) fn procedural(&self, pack: &frustum_content::Pack) -> bool {
        self.template
            .as_ref()
            .is_none_or(|name| pack.generator(name).is_some())
    }

    /// A partially open pair offers to open the remaining leaf.
    pub fn door_open(&self, leaf: DoorLeaf) -> bool {
        let left = self.plan.open;
        let right = self.plan.right_door.map_or(left, |r| r.open);
        match leaf {
            DoorLeaf::Both => left && right,
            DoorLeaf::Left => left,
            DoorLeaf::Right => right,
        }
    }

    pub(super) fn set_leaf(
        &mut self,
        leaf: DoorLeaf,
        open: bool,
        outward: Option<bool>,
    ) -> Result<(), String> {
        let p = &mut self.plan;
        if leaf != DoorLeaf::Both && p.entrance_layout() != DoorLayout::Double {
            return Err("Use the whole entrance for a single door".into());
        }
        let mut right = p.right_door.unwrap_or_else(|| p.primary_door());
        if leaf != DoorLeaf::Right {
            p.open = open;
            if let Some(side) = outward {
                p.outward = side;
            }
        }
        if leaf != DoorLeaf::Left {
            right.open = open;
            if let Some(side) = outward {
                right.outward = side;
            }
        }
        p.right_door = (right != p.primary_door()).then_some(right);
        Ok(())
    }
}

#[derive(Debug)]
pub(crate) struct Lot {
    name: String,
    pub elevation: i32,
    pub(super) size: [i32; 2],
    door: [i32; 2],
    pub geometry: BuildingPlot,
    pub(super) doors: Vec<crate::door::StreetDoor>,
}

impl Lot {
    pub(super) fn id(&self) -> &str {
        &self.name["building.".len()..]
    }

    pub fn feature(&self) -> Feature<'_> {
        self.geometry.feature(&self.name)
    }
}

impl World {
    pub(super) fn structure(&self, id: &str) -> Option<&Structure> {
        let buildings = &self.changes.buildings;
        let i = buildings.binary_search_by(|b| b.id.as_str().cmp(id)).ok()?;
        buildings.get(i)
    }

    pub fn building_at(&self, plot: [i32; 2]) -> Option<Structure> {
        if let Some(lot) = self.lots.get(&plot) {
            return self.structure(lot.id()).cloned();
        }
        self.home_at(plot).map(|h| h.structure())
    }

    /// Footprint in plots, accounting for rotation.
    pub fn building_size(&self, id: &str) -> Option<[i32; 2]> {
        if let Some(b) = self.structure(id) {
            return self.lots.get(&b.plot).map(|lot| lot.size);
        }
        self.home_for_id(id).map(|home| home.size())
    }

    /// Reserve all plots, flatten terrain and replace generated vegetation.
    /// Reusing an id moves or edits a building. Commit only after validating
    /// the complete new footprint, including any plots across a chunk edge.
    pub fn place_building(&mut self, building: Structure) -> Result<(), String> {
        let opening_outward = std::iter::once(building.plan.primary_door())
            .chain(building.plan.right_door)
            .any(|d| d.open && d.outward);
        self.change_site(opening_outward, |world| world.install_building(building))
    }

    pub(super) fn install_building(&mut self, building: Structure) -> Result<(), String> {
        let id = &building.id;
        if id.is_empty()
            || id.len() > 64
            || !id
                .bytes()
                .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || matches!(c, b'-' | b'_'))
        {
            return Err(
                "Building id must contain 1–64 lowercase letters, digits, hyphens or underscores"
                    .into(),
            );
        }
        if crate::absolute_y(building.elevation).is_none() {
            return Err("Site elevation outside bedrock and sky boundaries".into());
        }
        if self
            .initial_home(id)
            .is_some_and(|home| home.plot != building.plot)
        {
            return Err("Use a new id to move a generated building away from its site".into());
        }
        let index = self.changes.buildings.binary_search_by(|b| b.id.cmp(id));
        if index.is_err() && self.changes.buildings.len() >= MAX_BUILDINGS {
            return Err(format!("Limit is {MAX_BUILDINGS} buildings"));
        }
        let design = crate::template_building::model(
            &self.pack,
            building.template.as_deref(),
            &building.plan,
            building.plot,
        )?;
        if !crate::fits_height(&design.parts, building.elevation) {
            return Err("Building crosses bedrock or sky limit".into());
        }
        let size = design.size.map(|v| v / PLOT_STUDS);
        // Index the mount positions once, including entrances split over
        // two plots. The northwest lot owns the index for this building.
        let mut doors = design
            .parts
            .iter()
            .filter_map(|p| {
                crate::door::StreetDoor::from_part(
                    &building.plan,
                    p,
                    building.plot,
                    building.elevation,
                )
            })
            .collect();
        let mut lots = BTreeMap::new();
        for (i, geometry) in partition(design.size, design.parts).into_iter().enumerate() {
            let i = i as i32;
            let [Some(x), Some(z)] = [
                building.plot[0].checked_add(i % size[0]),
                building.plot[1].checked_add(i / size[0]),
            ] else {
                return Err("Building outside the signed plot grid".into());
            };
            let coord = [x, z];
            if self.landmark_reserved(coord)
                || self.placed.contains_key(&coord)
                || self.edit(coord).is_some()
                || (self.has_sparse_formations && self.generated_surface(coord).sparse())
                || self.lots.get(&coord).is_some_and(|lot| lot.id() != id)
            {
                return Err(format!("Plot {coord:?} is already occupied"));
            }
            if geometry.owned.len() > MAX_FEATURE_PARTS {
                return Err("Too many building parts per plot".into());
            }
            lots.insert(
                coord,
                Lot {
                    name: format!("building.{id}"),
                    elevation: building.elevation,
                    size,
                    door: design.door,
                    geometry,
                    doors: std::mem::take(&mut doors),
                },
            );
        }
        match index {
            Ok(i) => {
                self.lots.retain(|_, lot| lot.id() != id);
                self.changes.buildings[i] = building;
            }
            Err(i) => self.changes.buildings.insert(i, building),
        }
        self.lots
            .extend(lots.into_iter().map(|(coord, lot)| (coord, lot.into())));
        Ok(())
    }

    fn drop_plan(&mut self, id: &str) -> bool {
        let Ok(i) = self
            .changes
            .buildings
            .binary_search_by(|b| b.id.as_str().cmp(id))
        else {
            return false;
        };
        self.shore_cache = Default::default();
        self.changes.buildings.remove(i);
        self.lots.retain(|_, lot| lot.id() != id);
        true
    }

    pub fn remove_building(&mut self, id: &str) -> Result<(), String> {
        let mut next = self.clone();
        if !next.drop_plan(id) && self.home_by_id(id).is_none() {
            return Err(format!("Unknown building {id}"));
        }
        // A single saved plot edit suppresses the natural site, including
        // after removing a building that had a saved door state.
        if let Some(home) = next.home_by_id(id) {
            let y = crate::terrain::sample(next.generator, home.plot, &next.pack).elevation;
            next.edit_terrain(home.plot, y)?;
        }
        next.check_mining()?;
        next.check_doors()?;
        *self = next;
        Ok(())
    }

    pub fn set_door(&mut self, id: &str, open: bool) -> Result<(), String> {
        self.set_door_leaf(id, DoorLeaf::Both, open, None)
            .map(|_| ())
    }

    /// Keep door direction, finish, tile and design independent of the swing.
    pub fn set_door_leaf(
        &mut self,
        id: &str,
        leaf: DoorLeaf,
        open: bool,
        outward: Option<bool>,
    ) -> Result<Structure, String> {
        let mut building = self
            .structure(id)
            .cloned()
            .or_else(|| self.home_by_id(id))
            .ok_or_else(|| format!("Unknown building {id}"))?;
        if !self.has_leaf(&building, leaf) {
            return Err("Door has been removed".into());
        }
        building.set_leaf(leaf, open, outward)?;
        if self.initial_home(id).as_ref() == Some(&building) {
            self.drop_plan(id);
        } else {
            self.place_building(building.clone())?;
        }
        Ok(building)
    }

    /// Use the same proximity, side and hinge rules offline and on the server.
    /// Push away from the player, or pull towards them when reverse is set.
    pub fn door_action(
        &self,
        position: [f64; 3],
        leaf: DoorLeaf,
        reverse: bool,
    ) -> Result<crate::DoorAction, String> {
        let (b, [dx, dz]) = self
            .nearest_entrance(position)
            .ok_or("Move closer to a door")?;
        let leaf = if leaf == DoorLeaf::Both && !self.has_leaf(&b, DoorLeaf::Left) {
            DoorLeaf::Right
        } else if leaf == DoorLeaf::Both && !self.has_leaf(&b, DoorLeaf::Right) {
            DoorLeaf::Left
        } else {
            leaf
        };
        if !self.has_leaf(&b, leaf) {
            return Err("Door has been removed".into());
        }
        let open = !b.door_open(leaf);
        // When the pair is half open, only operate the closed leaf. Its
        // neighbour may already be open in the opposite direction.
        let leaf = match (
            leaf,
            b.door_open(DoorLeaf::Left),
            b.door_open(DoorLeaf::Right),
        ) {
            (DoorLeaf::Both, true, false) => DoorLeaf::Right,
            (DoorLeaf::Both, false, true) => DoorLeaf::Left,
            _ => leaf,
        };
        let [x, _, z] = position;
        let [u, v] = b.plot.map(|p| f64::from(p) * f64::from(PLOT_STUDS));
        let [nx, nz] = [[0., 1.], [-1., 0.], [0., -1.], [1., 0.]][usize::from(b.plan.direction)];
        // Building.door denotes the exterior edge. The panel is half a stud back.
        let inside = (x - u - f64::from(dx)) * nx + (z - v - f64::from(dz)) * nz < -0.5;
        Ok(crate::DoorAction {
            id: b.id,
            open,
            leaf,
            outward: Some(open && (inside != reverse)),
        })
    }

    pub fn use_door(&mut self, player: &crate::Player) -> Result<Structure, String> {
        self.use_door_leaf(player, DoorLeaf::Both, false)
    }

    pub fn use_door_leaf(
        &mut self,
        player: &crate::Player,
        leaf: DoorLeaf,
        reverse: bool,
    ) -> Result<Structure, String> {
        let action = self.door_action(player.state().position, leaf, reverse)?;
        let mut next = self.clone();
        let building = action.apply(&mut next)?;
        self.check_door_swings(&next, std::iter::once(player.state().position))?;
        if !player.has_clearance(&next) {
            return Err("Step clear of the doorway".into());
        }
        *self = next;
        Ok(building)
    }

    /// Nearest entrance within reach of a player on the lower floor.
    pub fn nearby_door(&self, position: [f64; 3]) -> Option<Structure> {
        self.nearest_entrance(position)
            .map(|(building, _)| building)
    }

    fn nearest_entrance(&self, [x, y, z]: [f64; 3]) -> Option<(Structure, [i32; 2])> {
        // Inside a building, don't operate a neighbour's door through a wall.
        let side = f64::from(PLOT_STUDS);
        let plot = [x, z].map(|n| (n / side).floor() as i32);
        let home = self.nearby_home(plot);
        let natural = home.map(|h| (h.structure(), h.door()));
        let inside = self.lots.get(&plot).map(|lot| lot.id()).or_else(|| {
            natural
                .as_ref()
                .filter(|_| home.is_some_and(|h| h.contains(plot)))
                .map(|(b, _)| b.id.as_str())
        });
        let candidates = self
            .changes
            .buildings
            .iter()
            .map(|b| (b, self.lots[&b.plot].door))
            .chain(natural.iter().map(|(b, door)| (b, *door)));
        let mut found = None;
        let mut closest = 6.5_f64.powi(2);
        for (b, [dx, dz]) in candidates {
            if inside.is_some_and(|id| id != b.id) {
                continue;
            }
            if (y - f64::from(b.elevation) / 3.).abs() > 3. {
                continue;
            }
            let distance = (x - f64::from(b.plot[0]) * side - f64::from(dx)).powi(2)
                + (z - f64::from(b.plot[1]) * side - f64::from(dz)).powi(2);
            if distance < closest && self.has_leaf(b, DoorLeaf::Both) {
                closest = distance;
                found = Some((b, [dx, dz]));
            }
        }
        found.map(|(b, at)| (b.clone(), at))
    }

    pub(crate) fn clear_sites(&mut self, chunk: [i32; 2]) {
        let ids: BTreeSet<_> = self
            .lots
            .iter()
            .filter(|(p, _)| chunk_of(**p) == chunk)
            .map(|(_, lot)| lot.id().to_owned())
            .collect();
        self.lots.retain(|_, lot| !ids.contains(lot.id()));
        self.changes.buildings.retain(|b| !ids.contains(&b.id));
    }

    /// Lay a level inclusive strip. Repeated calls can join or cross at corners.
    pub fn pave(
        &mut self,
        from: [i32; 2],
        to: [i32; 2],
        elevation: i32,
        paving: Paving,
    ) -> Result<(), String> {
        if from[0] != to[0] && from[1] != to[1] {
            return Err("Pave along one axis at a time".into());
        }
        let [a, b] = [from.min(to), from.max(to)];
        let length = a[0].abs_diff(b[0]).max(a[1].abs_diff(b[1]));
        if length >= MAX_EDITS as u32 {
            return Err("Street too long".into());
        }
        let mut edits = Vec::new();
        let mut count = self.changes.edits.len();
        for z in a[1]..=b[1] {
            for x in a[0]..=b[0] {
                let edit = Edit {
                    column: None,
                    plot: [x, z],
                    elevation: Some(elevation),
                    template: None,
                    paving: Some(paving),
                };
                self.check_edit(&edit)?;
                count += usize::from(self.edit(edit.plot).is_none());
                edits.push(edit);
            }
        }
        if count > MAX_EDITS {
            return Err("Street exceeds plot edit limit".into());
        }
        self.change_site(false, |world| {
            for edit in edits {
                world.replace(edit)?;
            }
            Ok(())
        })
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "lowercase")]
pub enum Paving {
    Road,
    Path,
    Square,
}

impl Paving {
    /// Share the three brick patterns between every plot and every world.
    pub(crate) fn feature(self) -> Feature<'static> {
        use std::sync::OnceLock;
        static TILES: [OnceLock<Vec<Placement>>; 3] = [const { OnceLock::new() }; 3];
        let (id, colors) = match self {
            Self::Road => ("paving.road", [0x778698, 0x8493a3, 0x718493, 0x8c9daa]),
            Self::Path => ("paving.path", [0xe3bf8c, 0xefd3a7, 0xe9ca96, 0xf5dfb9]),
            Self::Square => ("paving.square", [0xc99575, 0xd8ae8a, 0xe8c5a1, 0xd9a583]),
        };
        let parts = TILES[self as usize].get_or_init(|| {
            let mut pieces = Vec::new();
            for row in 0..4 {
                let mut x = 0;
                for &width in if row % 2 == 0 {
                    &[4, 4][..]
                } else {
                    &[2, 4, 2][..]
                } {
                    let mut p = Parameters::new(width, 2, colors[(pieces.len() + row) % 4]);
                    p.shape_type = Shape::Tile as u8;
                    p.height = Height::Quad;
                    pieces.push(Placement {
                        swing: 0,
                        key: format!("paver-{}-{x}", row),
                        at: [x, 0, row as i32 * 2],
                        brick_id: BrickId::encode(p).unwrap().raw(),
                    });
                    x += i32::from(width);
                }
            }
            pieces
        });
        Feature {
            id,
            parts,
            offset: [0, 0],
        }
    }
}
