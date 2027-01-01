#![doc = include_str!("../README.md")]
#![forbid(unsafe_code)]

use serde::{Deserialize, Serialize};

pub const DT: f64 = 1.0 / 60.0;
pub const HEIGHT: f64 = 5.75;
/// The two-stud torso sets the minimum clear passage. Arm poses are visual.
pub const RADIUS: f64 = 1.0;
/// Six Quad layers on land. A swimmer still needs to pull up on high banks.
pub const STEP_HEIGHT: f64 = 2.0;
const BANK_HEIGHT: f64 = 4.0 / 3.0;
pub const WALK_SPEED: f64 = 8.5;
pub const SPRINT_SPEED: f64 = 14.0;
pub const SWIM_SPEED: f64 = 6.0;
/// Feet below the waterline when floating with the head above water.
pub const FLOAT_DEPTH: f64 = 4.0;
pub const JUMP_SPEED: f64 = 19.5;
pub const GRAVITY: f64 = 52.0;

// Above the rounding error of a stud at the edges of Frustum's i32 plot grid.
const EPS: f64 = 0.00001;
const TERMINAL_SPEED: f64 = 65.0;
const GRACE_TICKS: u8 = 5;

/// Axis-aligned closed volume. Supply a separate solid floor below water.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Collider {
    pub min: [f64; 3],
    pub max: [f64; 3],
    pub water: bool,
    /// Only contact with the upper face applies this rate.
    pub damage_per_second: u16,
    /// Even harmless surfaces may be excluded from checkpoints.
    pub blocks_spawn: bool,
    /// Visual height above the supporting surface. Never expands the collision box.
    pub sole_lift: f64,
}

impl Collider {
    pub const fn solid(min: [f64; 3], max: [f64; 3]) -> Self {
        Self {
            min,
            max,
            water: false,
            damage_per_second: 0,
            blocks_spawn: false,
            sole_lift: 0.,
        }
    }

    pub fn water(min: [f64; 3], max: [f64; 3]) -> Self {
        Self {
            water: true,
            ..Self::solid(min, max)
        }
    }

    fn gap(self, point: [f64; 3], axis: usize) -> f64 {
        (self.min[axis] - point[axis])
            .max(point[axis] - self.max[axis])
            .max(0.0)
    }

    fn under(self, p: [f64; 3]) -> bool {
        self.gap(p, 0).powi(2) + self.gap(p, 2).powi(2) < (RADIUS - EPS).powi(2)
    }

    /// Test the standing player cylinder at a foot position against this solid.
    pub fn blocks_player(self, position: [f64; 3]) -> bool {
        self.intersects_height(position[1]) && self.under(position)
    }

    fn intersects_height(self, y: f64) -> bool {
        !self.water && self.max[1] > y + EPS && self.min[1] < y + HEIGHT - EPS
    }
}

/// Direction from the low edge of a ramp to its highest point.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Uphill {
    North,
    East,
    South,
    West,
    /// Two planes rising to one high corner. At each point the surface
    /// follows the lower of the X and Z rises. East is +X and south is +Z.
    Corner {
        east: bool,
        south: bool,
    },
}

#[derive(Clone, Copy, Debug)]
struct Contact {
    bounds: Collider,
    uphill: Option<Uphill>,
}

impl Contact {
    // Sample the highest point reached by the circular footprint on a solid
    // ramp. The front rim reaches the landing as its collider comes into reach.
    // Use the rounded cross-section at either side, just like a wall sweep.
    fn at(self, p: [f64; 3]) -> Collider {
        let mut c = self.bounds;
        if let Some(uphill) = self.uphill {
            let run = |axis: usize, positive: bool| {
                if positive {
                    p[axis] - c.min[axis]
                } else {
                    c.max[axis] - p[axis]
                }
            };
            let length = |axis: usize| c.max[axis] - c.min[axis];
            let rise = |axis, distance| {
                let gap = c.gap(p, 2 - axis);
                let reach = (RADIUS * RADIUS - gap * gap).max(0.).sqrt();
                (distance + reach) / length(axis)
            };
            let fraction = match uphill {
                Uphill::East | Uphill::West => rise(0, run(0, uphill == Uphill::East)),
                Uphill::South | Uphill::North => rise(2, run(2, uphill == Uphill::South)),
                Uphill::Corner { east, south } => {
                    let (x, z) = (run(0, east), run(2, south));
                    let (w, d) = (length(0), length(2));
                    // A rim point furthest along one axis is optimal if it
                    // still lies on that face. Otherwise the highest point
                    // lies where the circle meets the shared diagonal.
                    let fx = rise(0, x);
                    let fz = rise(2, z);
                    if fx * d <= z {
                        fx
                    } else if fz * w <= x {
                        fz
                    } else {
                        // Solve |t * (w, d) - (x, z)|² = radius² for the larger t.
                        let len2 = w * w + d * d;
                        let disc = RADIUS * RADIUS * len2 - (x * d - z * w).powi(2);
                        (x * w + z * d + disc.max(0.).sqrt()) / len2
                    }
                }
            };
            c.max[1] = c.min[1] + fraction.clamp(0., 1.) * (c.max[1] - c.min[1]);
        }
        c
    }
}

/// Supply every collider intersecting an inclusive horizontal query rectangle.
/// The controller performs the precise contact tests, including vertical bounds.
pub trait Scene {
    /// Lower respawn boundary and highest permitted head position, in studs.
    fn vertical_limits(&self) -> [f64; 2] {
        [-64., f64::INFINITY]
    }

    fn visit(&self, min: [f64; 2], max: [f64; 2], emit: &mut dyn FnMut(Collider));

    /// Player contacts default to the exact scene boxes. A scene may replace
    /// stair treads by a single solid ramp reaching the top of the landing.
    /// Keep the original boxes in `visit` for line of sight and camera queries.
    fn visit_player(
        &self,
        min: [f64; 2],
        max: [f64; 2],
        emit: &mut dyn FnMut(Collider, Option<Uphill>),
    ) {
        self.visit(min, max, &mut |c| emit(c, None));
    }

    /// Horizontal flow in studs per second. Still water is the default.
    fn current(&self, _xz: [f64; 2]) -> [f64; 2] {
        [0.; 2]
    }
}

impl Scene for [Collider] {
    fn visit(&self, _: [f64; 2], _: [f64; 2], emit: &mut dyn FnMut(Collider)) {
        for &c in self {
            emit(c);
        }
    }
}

/// World-space X and Z input. A vector shorter than one permits analog walking.
/// On foot, release jump between jumps. While swimming, hold jump to rise
/// more quickly or sprint to dive. Release both to float.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Input {
    pub movement: [f64; 2],
    pub jump: bool,
    pub sprint: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct State {
    pub position: [f64; 3],
    pub velocity: [f64; 3],
    pub grounded: bool,
    /// Add to position Y only when drawing the figure. Zero while airborne.
    #[serde(rename = "soleLift")]
    pub sole_lift: f64,
    /// Accumulated horizontal travel in studs, excluding respawn teleports.
    pub distance: f64,
    pub respawns: u32,
    pub health: u8,
    /// Effective contact rate at the feet. Zero in midair.
    #[serde(rename = "damagePerSecond")]
    pub damage_per_second: u16,
}

/// Private to the owning browser. The public avatar state alone cannot
/// reconstruct a held jump, a buffered tap or the grace period off a ledge.
#[derive(Clone, Copy, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ControllerState {
    damage_remainder: u8,
    heal_in: u8,
    start: [f64; 3],
    start_lift: f64,
    jump_held: bool,
    jump_buffer: u8,
    grace: u8,
}

#[derive(Clone, Debug)]
pub struct Player {
    damage_remainder: u8,
    heal_in: u8,
    state: State,
    start: [f64; 3],
    start_lift: f64,
    jump_held: bool,
    jump_buffer: u8,
    grace: u8,
    nearby: Vec<Contact>,
}

impl Player {
    /// Start on a dry floor with clearance for the entire standing body.
    pub fn spawn(scene: &(impl Scene + ?Sized), position: [f64; 3]) -> Result<Self, String> {
        if !position.into_iter().all(f64::is_finite) {
            return Err("Spawn coordinates must be finite".into());
        }
        let [x, y, z] = position;
        let mut supported = false;
        let mut sole_lift = 0_f64;
        let mut blocked = y + HEIGHT > scene.vertical_limits()[1];
        scene.visit_player(
            [x - RADIUS, z - RADIUS],
            [x + RADIUS, z + RADIUS],
            &mut |bounds, uphill| {
                let c = Contact { bounds, uphill }.at(position);
                if !c.under(position) {
                    return;
                }
                let centered = c.gap(position, 0) <= EPS && c.gap(position, 2) <= EPS;
                if !c.water && (y - c.max[1]).abs() <= EPS {
                    blocked |= c.blocks_spawn || c.damage_per_second > 0;
                    supported |= centered;
                    sole_lift = sole_lift.max(c.sole_lift);
                }
                blocked |= c.intersects_height(y)
                    || (c.water && centered && c.min[1] <= y + HEIGHT && y <= c.max[1] + EPS);
            },
        );
        if blocked || !supported {
            return Err("Player needs a dry surface and standing clearance".into());
        }
        Ok(Self {
            state: State {
                position,
                velocity: [0.; 3],
                grounded: true,
                sole_lift,
                distance: 0.,
                respawns: 0,
                health: 100,
                damage_per_second: 0,
            },
            damage_remainder: 0,
            heal_in: 0,
            start: position,
            start_lift: sole_lift,
            jump_held: false,
            jump_buffer: 0,
            grace: GRACE_TICKS,
            nearby: Vec::new(),
        })
    }

    /// Resume at a saved dry checkpoint while retaining the original respawn
    /// location. Revalidate both against the current scene after offline edits.
    pub fn resume(
        scene: &(impl Scene + ?Sized),
        start: [f64; 3],
        position: [f64; 3],
    ) -> Result<Self, String> {
        let spawn = Self::spawn(scene, start)?;
        let mut player = Self::spawn(scene, position)?;
        player.start = start;
        player.start_lift = spawn.state.sole_lift;
        Ok(player)
    }

    pub fn state(&self) -> State {
        self.state
    }

    pub fn respawn_position(&self) -> [f64; 3] {
        self.start
    }

    /// Adopt another validated dry start without moving the player, healing
    /// damage, or disturbing a jump or swim in progress.
    pub fn set_respawn(&mut self, spawn: &Self) {
        self.start = spawn.start;
        self.start_lift = spawn.start_lift;
    }

    pub fn controller_state(&self) -> ControllerState {
        ControllerState {
            damage_remainder: self.damage_remainder,
            heal_in: self.heal_in,
            start: self.start,
            start_lift: self.start_lift,
            jump_held: self.jump_held,
            jump_buffer: self.jump_buffer,
            grace: self.grace,
        }
    }

    /// Continue a server simulation locally, including airborne and wet states.
    /// The authoritative server never accepts these values from a client.
    pub fn from_snapshot(state: State, controller: ControllerState) -> Self {
        Self {
            state,
            damage_remainder: controller.damage_remainder,
            heal_in: controller.heal_in,
            start: controller.start,
            start_lift: controller.start_lift,
            jump_held: controller.jump_held,
            jump_buffer: controller.jump_buffer,
            grace: controller.grace,
            nearby: Vec::new(),
        }
    }

    /// True if the current body and its respawn point remain free of solids
    /// after a change such as opening a door. This also works in midair.
    pub fn has_clearance(&self, scene: &(impl Scene + ?Sized)) -> bool {
        let sky = scene.vertical_limits()[1];
        [self.state.position, self.start]
            .into_iter()
            .all(|position| {
                let [x, y, z] = position;
                if y + HEIGHT > sky {
                    return false;
                }
                let mut clear = true;
                scene.visit_player(
                    [x - RADIUS, z - RADIUS],
                    [x + RADIUS, z + RADIUS],
                    &mut |bounds, uphill| {
                        let c = Contact { bounds, uphill }.at(position);
                        if c.blocks_player(position) {
                            clear = false;
                        }
                    },
                );
                clear
            })
    }

    /// Return to the original dry start without adding to walking distance.
    pub fn respawn(&mut self) {
        self.state.health = 100;
        self.state.damage_per_second = 0;
        self.damage_remainder = 0;
        self.heal_in = 0;
        self.state.position = self.start;
        self.state.sole_lift = self.start_lift;
        self.state.velocity = [0.; 3];
        self.state.grounded = true;
        self.state.respawns = self.state.respawns.saturating_add(1);
        self.grace = GRACE_TICKS;
        self.jump_buffer = 0;
    }

    /// Advance exactly one tick. Keep the scene stable between spawn and
    /// subsequent steps. Re-spawn after changing the geometry under a player.
    pub fn step(&mut self, scene: &(impl Scene + ?Sized), input: Input) {
        let s = &mut self.state;
        let before = s.position;
        let [x, y, z] = before;
        let extent = RADIUS + SPRINT_SPEED * DT + EPS;
        self.nearby.clear();
        scene.visit_player(
            [x - extent, z - extent],
            [x + extent, z + extent],
            &mut |bounds, uphill| self.nearby.push(Contact { bounds, uphill }),
        );

        let water = immersion(&self.nearby, before);
        let swimming = water.as_ref().is_some_and(|w| w.deep);
        if swimming {
            // A swimmer resting on the bottom cannot jump off it like land.
            self.grace = 0;
            self.jump_buffer = 0;
        } else if input.jump && !self.jump_held {
            self.jump_buffer = GRACE_TICKS;
        }
        self.jump_held = input.jump;
        if s.grounded && !swimming {
            self.grace = GRACE_TICKS;
        }
        if self.grace > 0 && self.jump_buffer > 0 {
            self.grace = 0;
            self.jump_buffer = 0;
            s.grounded = false;
            s.velocity[1] = JUMP_SPEED;
        }
        self.grace = self.grace.saturating_sub(1);
        self.jump_buffer = self.jump_buffer.saturating_sub(1);

        let [mx, mz] = input
            .movement
            .map(|n| if n.is_finite() { n.clamp(-1., 1.) } else { 0. });
        let speed = if water.is_some() {
            SWIM_SPEED
        } else if input.sprint {
            SPRINT_SPEED
        } else {
            WALK_SPEED
        };
        let scale = speed / (mx * mx + mz * mz).sqrt().max(1.);
        let accel = if swimming {
            36.
        } else if s.grounded {
            82.
        } else {
            28.
        };
        let [cx, cz] = if swimming {
            // Bound drift so even downstream travel fits the query extent.
            scene.current([x, z]).map(|v| {
                if v.is_finite() {
                    v.clamp(-SWIM_SPEED, SWIM_SPEED)
                } else {
                    0.
                }
            })
        } else {
            [0.; 2]
        };
        // Approach the requested velocity along a line in the horizontal
        // plane. Accelerating axes independently can overspeed in a turn.
        let dx = mx * scale + cx - s.velocity[0];
        let dz = mz * scale + cz - s.velocity[2];
        let factor = (accel * DT / (dx * dx + dz * dz).sqrt().max(EPS)).min(1.);
        // A step reaches one brick above water. Holding jump also lets a
        // swimmer pull onto a bank as high as a normal jump (ten layers).
        let step_height = if water.is_some() {
            BANK_HEIGHT
        } else {
            STEP_HEIGHT
        };
        let [lower, upper] = scene.vertical_limits();
        let highest_sole = upper - HEIGHT;
        let surface = water.filter(|w| w.surface - y <= FLOAT_DEPTH + 0.25);
        for (axis, change, intent) in [(0, dx, mx), (2, dz, mz)] {
            let v = &mut s.velocity[axis];
            *v += change * factor;
            let delta = *v * DT;
            if delta == 0. {
                continue;
            }
            // Keep the lift budget relative to the beginning of the tick.
            // Only climb toward the input, never just from current drift.
            let mut max_y = if s.grounded { y + step_height } else { y };
            if let Some(w) = &surface {
                if intent * delta > 0. {
                    max_y = w.surface + if input.jump { 10. / 3. } else { BANK_HEIGHT };
                }
            }
            // The grounded branch accepts a completed step before the vertical
            // sweep. Reserve headroom for both dry steps and climbing a bank.
            let moved = horizontal(
                &self.nearby,
                &mut s.position,
                axis,
                delta,
                max_y.min(highest_sole),
            );
            if (moved - delta).abs() > EPS {
                *v = 0.;
            }
        }
        let [nx, _, nz] = s.position;
        s.distance += ((nx - x).powi(2) + (nz - z).powi(2)).sqrt();

        let sole = s.position[1];
        if sole > y + EPS && surface.is_some_and(|w| sole >= w.surface) {
            // Pulling onto the bank spends any jump from the shallows.
            s.velocity[1] = 0.;
        }
        let water = immersion(&self.nearby, s.position);
        if let Some(w) = water.filter(|w| w.deep) {
            // Drag damps the impact of a fall and smoothly arrests ascent
            // at the waterline. The same floor/ceiling sweep applies below.
            let target = if input.sprint && !input.jump {
                -SWIM_SPEED
            } else {
                let rise = if input.jump { SWIM_SPEED } else { 3. };
                ((w.surface - FLOAT_DEPTH - sole) * 4.).clamp(-SWIM_SPEED, rise)
            };
            s.velocity[1] += (target - s.velocity[1]) * 0.25;
            s.velocity[1] = s.velocity[1].max(-2. * SWIM_SPEED);
        } else {
            s.velocity[1] = (s.velocity[1] - GRAVITY * DT).max(-TERMINAL_SPEED);
        }
        let target = sole + s.velocity[1] * DT;
        let mut rate = 0;
        let mut floor = f64::NEG_INFINITY;
        let mut sole_lift = 0_f64;
        let mut ceiling = highest_sole;
        for contact in &self.nearby {
            let c = contact.at(s.position);
            if c.water || !c.under(s.position) {
                continue;
            }
            if c.max[1] <= sole + EPS {
                // A higher deck hides the one below. At a flush seam keep
                // the boots clear of both surfaces until the footprint leaves.
                if c.max[1] > floor {
                    floor = c.max[1];
                    rate = c.damage_per_second;
                    sole_lift = c.sole_lift;
                } else if c.max[1] == floor {
                    rate = rate.max(c.damage_per_second);
                    sole_lift = sole_lift.max(c.sole_lift);
                }
            } else if c.min[1] >= sole + HEIGHT - EPS {
                ceiling = ceiling.min(c.min[1] - HEIGHT);
            }
        }
        // Sweep from the current sole to the proposed height. Follow small
        // down-steps while walking, but preserve ballistic motion off ledges.
        s.grounded = s.velocity[1] <= 0.
            && (target <= floor + EPS || (s.grounded && sole - floor <= step_height + EPS));
        s.sole_lift = if s.grounded { sole_lift } else { 0. };
        if s.grounded {
            s.position[1] = floor;
            s.velocity[1] = 0.;
        } else if target >= ceiling {
            s.position[1] = ceiling;
            s.velocity[1] = 0.;
        } else {
            s.position[1] = target;
        }
        // Resolve only the highest contact. A bridge shields the player and
        // overlapping tiles never multiply damage. Timers run at 60 Hz on
        // both the authoritative server and the predicting client.
        s.damage_per_second = if s.grounded { rate } else { 0 };
        if s.damage_per_second > 0 {
            // Carry fractional HP across ticks and prediction snapshots. Brief
            // jumps cannot reset the accumulator on low-rate surfaces.
            let units = u32::from(self.damage_remainder) + u32::from(rate);
            self.damage_remainder = (units % 60) as u8;
            s.health = s.health.saturating_sub((units / 60).min(100) as u8);
            self.heal_in = 120;
        } else if self.heal_in > 0 {
            self.heal_in -= 1;
            if self.heal_in == 0 {
                self.damage_remainder = 0;
                if s.health < 100 {
                    s.health += 1;
                }
                if s.health < 100 {
                    self.heal_in = 6;
                }
            }
        }
        if s.health == 0 || (s.position[1] < lower && immersion(&self.nearby, s.position).is_none())
        {
            self.respawn();
        }
    }
}

struct Immersion {
    surface: f64,
    deep: bool,
}

// Match floor-based plot lookup at shared edges, regardless of collider order.
// The bed and waterline themselves still count as immersed.
fn immersion(scene: &[Contact], p: [f64; 3]) -> Option<Immersion> {
    scene
        .iter()
        .map(|c| c.bounds)
        .find(|c| {
            c.water
                && (c.min[0]..c.max[0]).contains(&p[0])
                && (c.min[2]..c.max[2]).contains(&p[2])
                && c.gap(p, 1) <= EPS
        })
        .map(|c| Immersion {
            surface: c.max[1],
            deep: c.max[1] - c.min[1] > FLOAT_DEPTH + EPS,
        })
}

// Sweep a cylinder along one axis. Expanding each rectangle by the radius
// gives a rounded corner whose cross section depends on the other axis.
// Resolving X and Z separately keeps tangential motion along walls.
fn sweep(scene: &[Contact], p: [f64; 3], axis: usize, delta: f64) -> f64 {
    let mut allowed = delta;
    let mut target = p;
    target[axis] += delta;
    for contact in scene {
        let c = contact.at(target);
        if !c.intersects_height(p[1]) {
            continue;
        }
        // While already on a flight the next rise lies inside its bounds.
        // Route it through the same step-up and headroom checks as a box.
        if contact.uphill.is_some() && c.under(p) && c.under(target) {
            return 0.;
        }
        let gap = c.gap(p, 2 - axis);
        if gap >= RADIUS - EPS {
            continue;
        }
        let radius = (RADIUS * RADIUS - gap * gap).sqrt();
        let near = c.min[axis] - radius - p[axis];
        let far = c.max[axis] + radius - p[axis];
        if delta > 0. && p[axis] <= c.min[axis] {
            allowed = allowed.min(near.max(0.));
        } else if delta < 0. && p[axis] >= c.max[axis] {
            allowed = allowed.max(far.min(0.));
        }
    }
    allowed
}

fn horizontal(scene: &[Contact], pos: &mut [f64; 3], axis: usize, delta: f64, max_y: f64) -> f64 {
    let flat = sweep(scene, *pos, axis, delta);
    if max_y > pos[1] && (flat - delta).abs() > EPS {
        let mut target = *pos;
        target[axis] += delta;
        let mut raised = pos[1];
        for contact in scene {
            let c = contact.at(target);
            if !c.water && c.under(target) && c.max[1] <= max_y + EPS {
                raised = raised.max(c.max[1]);
            }
        }
        let mut up = *pos;
        up[1] = raised;
        // A climb can lift the feet higher than the head started. Check
        // the whole ascent for thin ceilings, then sweep across the tread.
        if raised > pos[1] + EPS
            && !scene.iter().any(|contact| {
                let c = contact.at(*pos);
                !c.water
                    && c.min[1] < raised + HEIGHT - EPS
                    && c.max[1] > pos[1] + EPS
                    && c.under(*pos)
            })
            && sweep(scene, up, axis, delta) == delta
        {
            pos[1] = raised;
            pos[axis] += delta;
            return delta;
        }
    }
    pos[axis] += flat;
    flat
}
