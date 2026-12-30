//! Only an outward swing can leave the site validated by the building generator.
//! Cache both the landing position and the arc so a closed door also has a
//! safe approach when the world chooses a respawn point.
use crate::{DoorLayout, DoorLeaf, Structure, World, PLOT_STUDS};
use frustum_brick::{id::BrickId, Shape, DOOR_INSET};
use frustum_content::Placement;
use frustum_physics::Collider;

#[derive(Debug)]
pub(super) struct StreetDoor {
    leaf: DoorLeaf,
    open: bool,
    poses: [Collider; 3],
    sweep: Collider,
    pivot: [f64; 2],
}

impl StreetDoor {
    pub fn from_part(building: &Structure, part: &Placement) -> Option<Self> {
        let id = BrickId::try_from(part.brick_id).ok()?.decode();
        if id.shape_type != Shape::Door as u8 {
            return None;
        }
        let left = id.direction == building.plan.direction;
        let leaf = if building.plan.door_layout != DoorLayout::Double {
            DoorLeaf::Both
        } else if left {
            DoorLeaf::Left
        } else {
            DoorLeaf::Right
        };
        let [x, y, z] = part.at;
        let [u, v] = building.plot.map(|p| f64::from(p) * f64::from(PLOT_STUDS));
        let mut pose = part.clone();
        let mut bounds = |swing| {
            pose.swing = swing;
            crate::physics::body(
                &pose,
                u + f64::from(x),
                building.elevation + y,
                v + f64::from(z),
            )
        };
        let outward = if left { 1 } else { -1 };
        let panel = bounds(outward);
        let closed = bounds(0);
        let sweep = Collider::solid(
            std::array::from_fn(|i| panel.min[i].min(closed.min[i])),
            std::array::from_fn(|i| panel.max[i].max(closed.max[i])),
        );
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
            leaf,
            open: part.swing == outward,
            poses: [closed, panel, bounds(-outward)],
            sweep,
            pivot,
        })
    }

    fn intersects(&self, c: Collider) -> bool {
        // Face contact (e.g. a level doorstep) is harmless. Clip the query
        // rectangle to the quarter-circle traced by the tip of the leaf.
        let s = self.sweep;
        if c.water || (0..3).any(|i| c.min[i] >= s.max[i] - 1e-5 || c.max[i] <= s.min[i] + 1e-5) {
            return false;
        }
        let [dx, dz] = std::array::from_fn(|i| {
            let p = self.pivot[i];
            p - p.clamp(c.min[2 * i], c.max[2 * i])
        });
        dx * dx + dz * dz < (4. - DOOR_INSET).powi(2)
    }
}

impl World {
    fn street_doors(&self) -> impl Iterator<Item = (&str, &StreetDoor)> {
        self.changes.buildings.iter().flat_map(|b| {
            self.lots[&b.plot]
                .doors
                .iter()
                .map(move |d| (b.id.as_str(), d))
        })
    }

    /// Screen permanent spawn points against all three door positions,
    /// even when the current pose leaves the player clear.
    pub fn door_blocks_respawn(&self, position: [f64; 3]) -> bool {
        self.street_doors()
            .any(|(_, d)| d.poses.iter().any(|c| c.blocks_player(position)))
    }

    pub(super) fn blocked_doors(&self) -> impl Iterator<Item = (&str, DoorLeaf)> {
        self.street_doors().filter_map(|(id, door)| {
            if !door.open {
                return None;
            }
            let [x, _, z] = door.sweep.min;
            let [u, _, v] = door.sweep.max;
            let mut blocked = false;
            self.contacts([x, z], [u, v], false, Some(id), &mut |c, _| {
                blocked |= door.intersects(c);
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

    // Ordinary edits remain in place. Stage an edit only when an outward
    // door could cross its boundary, including the reverse placement order.
    pub(super) fn change_site(
        &mut self,
        opening_outward: bool,
        change: impl FnOnce(&mut Self) -> Result<(), String>,
    ) -> Result<(), String> {
        if !opening_outward && !self.street_doors().any(|(_, door)| door.open) {
            return change(self);
        }
        let mut next = self.clone();
        change(&mut next)?;
        next.check_doors()?;
        *self = next;
        Ok(())
    }
}
