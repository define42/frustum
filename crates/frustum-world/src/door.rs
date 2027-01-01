//! Only outward swings can leave the site validated by the building generator.
//! Both directions need clearance from players while a leaf moves.
use crate::{physics::Query, DoorLayout, DoorLeaf, Plan, Structure, World, PLOT_STUDS};
use frustum_brick::{id::BrickId, Shape, DOOR_INSET};
use frustum_content::Placement;
use frustum_physics::{Collider, RADIUS};

const REACH: f64 = 4. - DOOR_INSET;

#[derive(Debug)]
pub(super) struct StreetDoor {
    mount: crate::WorldBrickId,
    leaf: DoorLeaf,
    open_outward: bool,
    sill: i32,
    closed: Collider,
    street: Collider,
    room: Collider,
    pivot: [f64; 2],
}

impl StreetDoor {
    pub fn from_part(
        plan: &Plan,
        part: &Placement,
        plot: [i32; 2],
        elevation: i32,
    ) -> Option<Self> {
        let id = BrickId::try_from(part.brick_id).ok()?.decode();
        if id.shape_type != Shape::Door as u8 {
            return None;
        }
        let left = id.direction == plan.direction;
        let leaf = if plan.entrance_layout() != DoorLayout::Double {
            DoorLeaf::Both
        } else if left {
            DoorLeaf::Left
        } else {
            DoorLeaf::Right
        };
        let [x, y, z] = part.at;
        let [u, v] = plot.map(|p| f64::from(p) * f64::from(PLOT_STUDS));
        let mut pose = part.clone();
        let mut bounds = |swing| {
            pose.swing = swing;
            crate::physics::door_body(&pose, u + f64::from(x), elevation + y, v + f64::from(z))
        };
        let outward = if left { 1 } else { -1 };
        let panel = bounds(outward);
        let closed = bounds(0);
        // The narrow axes of the two perpendicular poses intersect at the hinge.
        let pivot = [0, 2].map(|i| {
            let b = if panel.max[i] - panel.min[i] < 1. {
                panel
            } else {
                closed
            };
            (b.min[i] + b.max[i]) / 2.
        });
        Some(Self {
            mount: crate::WorldBrickId::mounted(plot, elevation, [0; 2], part),
            leaf,
            open_outward: part.swing == outward,
            sill: elevation + y + 1, // The bottom Quad is reserved for the threshold.
            closed,
            street: panel,
            room: bounds(-outward),
            pivot,
        })
    }

    fn relative_mount(&self, plot: [i32; 2], elevation: i32) -> crate::WorldBrickId {
        let mut id = self.mount;
        id.x += i64::from(plot[0]) * 8;
        id.z += i64::from(plot[1]) * 8;
        id.y =
            id.y.checked_add_signed(elevation)
                .expect("valid door elevation");
        id
    }

    fn sweep(&self, panel: Collider) -> Collider {
        Collider::solid(
            std::array::from_fn(|i| panel.min[i].min(self.closed.min[i])),
            std::array::from_fn(|i| panel.max[i].max(self.closed.max[i])),
        )
    }

    fn intersects(&self, s: Collider, c: Collider) -> bool {
        // Face contact (e.g. a level doorstep) is harmless. Clip the query
        // rectangle to the quarter-circle traced by the tip of the leaf.
        if c.water || (0..3).any(|i| c.min[i] >= s.max[i] - 1e-5 || c.max[i] <= s.min[i] + 1e-5) {
            return false;
        }
        let [dx, dz] = std::array::from_fn(|i| {
            let p = self.pivot[i];
            p - p.clamp(c.min[2 * i], c.max[2 * i])
        });
        dx * dx + dz * dz < REACH.powi(2)
    }

    fn hits_player(&self, panel: Collider, position: [f64; 3]) -> bool {
        let sweep = self.sweep(panel);
        if !sweep.blocks_player(position) {
            return false;
        }
        // The square corners of a panel extend slightly beyond the tip arc.
        if self.closed.blocks_player(position) || panel.blocks_player(position) {
            return true;
        }
        // Outside the quadrant the nearest pose is one of those two endpoints.
        // A player standing flush against the door can still push it away.
        let mut distance2 = 0.;
        for (axis, hinge) in [0, 2].into_iter().zip(self.pivot) {
            let delta = position[axis] - hinge;
            let toward = (sweep.min[axis] + sweep.max[axis]) * 0.5 - hinge;
            if delta * toward < 0. {
                return false;
            }
            distance2 += delta * delta;
        }
        distance2 < (REACH + RADIUS).powi(2)
    }

    fn open_panel(&self, building: &Structure) -> Option<Collider> {
        let plan = &building.plan;
        let primary = plan.primary_door();
        let door = if self.leaf == DoorLeaf::Right {
            plan.right_door.unwrap_or(primary)
        } else {
            primary
        };
        door.open
            .then_some(if door.outward { self.street } else { self.room })
    }
}

impl World {
    pub(super) fn has_leaf(&self, b: &Structure, leaf: DoorLeaf) -> bool {
        self.changes.removed.is_empty() || self.door_mounts(b, leaf).next().is_some()
    }

    /// Resolve installed leaves at their fixed mounts after a door action.
    /// A restored natural house can lose its explicit lot when it closes.
    pub fn door_mounts(
        &self,
        b: &Structure,
        leaf: DoorLeaf,
    ) -> impl Iterator<Item = crate::WorldBrickId> + '_ {
        let (doors, home) = if let Some(lot) = self.lots.get(&b.plot) {
            (lot.doors.as_slice(), None)
        } else {
            let home = self.home_at(b.plot);
            (home.map(|h| h.leaves()).unwrap_or_default(), home)
        };
        doors
            .iter()
            .filter(move |d| leaf == DoorLeaf::Both || d.leaf == leaf || d.leaf == DoorLeaf::Both)
            .map(move |d| home.map_or(d.mount, |h| d.relative_mount(h.plot, h.elevation)))
            .filter(|id| !self.is_removed(*id))
    }

    fn street_doors(&self) -> impl Iterator<Item = (&str, &StreetDoor)> {
        self.changes.buildings.iter().flat_map(|b| {
            self.lots[&b.plot]
                .doors
                .iter()
                .filter(|d| !self.is_removed(d.mount))
                .map(move |d| (b.id.as_str(), d))
        })
    }

    fn door_at_spawn(
        &self,
        position: [f64; 3],
        blocks: impl Fn(&StreetDoor, [f64; 3]) -> bool,
    ) -> bool {
        if self.street_doors().any(|(_, d)| blocks(d, position)) {
            return true;
        }
        // A natural house and its approach fit entirely within one chunk.
        // The shared design stores the same leaves relative to its site.
        let [x, y, z] = position;
        let chunk = [x, z].map(|n| (n / f64::from(crate::STUDS)).floor() as i32);
        let Some(home) = self.home_in(chunk, None) else {
            return false;
        };
        let [u, v] = home.plot.map(|p| f64::from(p) * f64::from(PLOT_STUDS));
        let local = [x - u, y - f64::from(home.elevation) / 3., z - v];
        home.leaves().iter().any(|d| {
            !self.is_removed(d.relative_mount(home.plot, home.elevation)) && blocks(d, local)
        })
    }

    /// Screen permanent spawn points against all three door positions,
    /// even when the current pose leaves the player clear.
    pub fn door_blocks_respawn(&self, position: [f64; 3]) -> bool {
        self.door_at_spawn(position, |d, p| {
            [d.closed, d.street, d.room]
                .iter()
                .any(|c| c.blocks_player(p))
        })
    }

    // Choose new starts where the player can operate the door immediately.
    // Existing checkpoints may lie in a clear part of the arc after an edit.
    pub(super) fn door_sweeps_spawn(&self, position: [f64; 3]) -> bool {
        self.door_at_spawn(position, |d, p| {
            d.hits_player(d.room, p) || d.hits_player(d.street, p)
        })
    }

    /// Check moving leaves between two world revisions. Only current bodies
    /// occupy the arc. A dormant respawn point only needs clear landing poses.
    pub fn check_door_swings(
        &self,
        next: &World,
        players: impl Iterator<Item = [f64; 3]> + Clone,
    ) -> Result<(), String> {
        // A generated house gains an indexed plan on its first edit and
        // loses it again on returning to its original pose. Use either index.
        let changed = self
            .changes
            .buildings
            .iter()
            .map(|b| (self, b, next))
            .chain(
                next.changes
                    .buildings
                    .iter()
                    .filter(|b| self.structure(&b.id).is_none())
                    .map(|b| (next, b, self)),
            );
        for (world, building, other) in changed {
            let lot = &world.lots[&building.plot];
            if other
                .lots
                .get(&building.plot)
                .is_some_and(|l| std::sync::Arc::ptr_eq(lot, l))
            {
                continue;
            }
            let Some(peer) = other.building_at(building.plot) else {
                continue;
            };
            if peer.id != building.id
                || peer.plot != building.plot
                || peer.elevation != building.elevation
                || peer.plan.kind != building.plan.kind
                || peer.plan.direction != building.plan.direction
                || peer.plan.entrance_layout() != building.plan.entrance_layout()
            {
                continue;
            }
            for door in &lot.doors {
                if world.is_removed(door.mount) {
                    continue;
                }
                let sides = [door.open_panel(building), door.open_panel(&peer)];
                if sides[0] == sides[1] {
                    continue;
                }
                // Reversing an open leaf sweeps both halves via closed.
                for panel in sides.into_iter().flatten() {
                    if players.clone().any(|p| door.hits_player(panel, p)) {
                        return Err("A player is in the door's swing path".into());
                    }
                }
            }
        }
        Ok(())
    }

    pub(super) fn blocked_doors(&self) -> impl Iterator<Item = (&str, DoorLeaf)> {
        self.street_doors().filter_map(|(id, door)| {
            if !door.open_outward {
                return None;
            }
            let sweep = door.sweep(door.street);
            let [x, _, z] = sweep.min;
            let [u, _, v] = sweep.max;
            let mut blocked = false;
            let sill = door.sill;
            self.contacts([x, z], [u, v], Query::Door { id, sill }, &mut |c, _| {
                blocked |= door.intersects(sweep, c);
            });
            blocked.then_some((id, door.leaf))
        })
    }

    pub(super) fn check_doors(&self) -> Result<(), String> {
        if let Some((id, _)) = self.blocked_doors().next() {
            return Err(format!(
                "Outward swing blocked at {id}. Close the door or open it inward."
            ));
        }
        Ok(())
    }

    pub(super) fn change_site(
        &mut self,
        opening_outward: bool,
        change: impl FnOnce(&mut Self) -> Result<(), String>,
    ) -> Result<(), String> {
        self.shore_cache = Default::default();
        // A changed site can also displace generated scenery on neighbouring
        // plots. Check that the excavation masks still match the resulting base.
        if self.changes.mined.is_empty() {
            return self.change_with_door_check(opening_outward, change);
        }
        let mut next = self.clone();
        change(&mut next)?;
        next.check_mining()?;
        next.check_doors()?;
        *self = next;
        Ok(())
    }

    pub(super) fn change_with_door_check(
        &mut self,
        opening_outward: bool,
        change: impl FnOnce(&mut Self) -> Result<(), String>,
    ) -> Result<(), String> {
        if !opening_outward && !self.street_doors().any(|(_, door)| door.open_outward) {
            return change(self);
        }
        let mut next = self.clone();
        change(&mut next)?;
        next.check_doors()?;
        *self = next;
        Ok(())
    }
}
