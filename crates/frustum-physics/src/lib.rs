#![doc = include_str!("../README.md")]
#![forbid(unsafe_code)]

use serde::Serialize;

pub const DT: f64 = 1.0 / 60.0;
pub const HEIGHT: f64 = 5.75;
pub const RADIUS: f64 = 1.5;
pub const STEP_HEIGHT: f64 = 4.0 / 3.0;
pub const WALK_SPEED: f64 = 8.5;
pub const SPRINT_SPEED: f64 = 14.0;
pub const JUMP_SPEED: f64 = 19.5;
pub const GRAVITY: f64 = 52.0;

// Above the rounding error of a stud at the edges of Frustum's i32 plot grid.
const EPS: f64 = 0.00001;
const TERMINAL_SPEED: f64 = 65.0;
const GRACE_TICKS: u8 = 5;

/// Axis-aligned closed volume. A water volume triggers a return to the
/// player's original spawn when the feet reach its surface.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Collider {
    pub min: [f64; 3],
    pub max: [f64; 3],
    pub water: bool,
}

impl Collider {
    pub fn solid(min: [f64; 3], max: [f64; 3]) -> Self {
        Self {
            min,
            max,
            water: false,
        }
    }

    pub fn water(min: [f64; 3], max: [f64; 3]) -> Self {
        Self {
            min,
            max,
            water: true,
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

    fn intersects_height(self, y: f64) -> bool {
        !self.water && self.max[1] > y + EPS && self.min[1] < y + HEIGHT - EPS
    }
}

/// Supply every collider intersecting an inclusive horizontal query rectangle.
/// The controller performs the precise contact tests, including vertical bounds.
pub trait Scene {
    fn visit(&self, min: [f64; 2], max: [f64; 2], emit: &mut dyn FnMut(Collider));
}

impl Scene for [Collider] {
    fn visit(&self, _: [f64; 2], _: [f64; 2], emit: &mut dyn FnMut(Collider)) {
        for &c in self {
            emit(c);
        }
    }
}

/// World-space X and Z input. A vector shorter than one permits analog walking.
/// Jump is edge-triggered and must be released between jumps.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Input {
    pub movement: [f64; 2],
    pub jump: bool,
    pub sprint: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize)]
pub struct State {
    pub position: [f64; 3],
    pub velocity: [f64; 3],
    pub grounded: bool,
    /// Accumulated horizontal travel in studs, excluding respawn teleports.
    pub distance: f64,
    pub respawns: u32,
}

#[derive(Clone, Debug)]
pub struct Player {
    state: State,
    start: [f64; 3],
    jump_held: bool,
    jump_buffer: u8,
    grace: u8,
    nearby: Vec<Collider>,
}

impl Player {
    /// Start on a dry floor with clearance for the entire standing body.
    pub fn spawn(scene: &(impl Scene + ?Sized), position: [f64; 3]) -> Result<Self, String> {
        if !position.into_iter().all(f64::is_finite) {
            return Err("Spawn coordinates must be finite".into());
        }
        let [x, y, z] = position;
        let mut supported = false;
        let mut blocked = false;
        scene.visit(
            [x - RADIUS, z - RADIUS],
            [x + RADIUS, z + RADIUS],
            &mut |c| {
                if !c.under(position) {
                    return;
                }
                let centered = c.gap(position, 0) <= EPS && c.gap(position, 2) <= EPS;
                supported |= !c.water && centered && (y - c.max[1]).abs() <= EPS;
                blocked |= c.intersects_height(y) || (c.water && centered && y <= c.max[1] + EPS);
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
                distance: 0.,
                respawns: 0,
            },
            start: position,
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
        Self::spawn(scene, start)?;
        let mut player = Self::spawn(scene, position)?;
        player.start = start;
        Ok(player)
    }

    pub fn state(&self) -> State {
        self.state
    }

    /// True if the current body and its respawn point remain free of solids
    /// after a change such as opening a door. This also works in midair.
    pub fn has_clearance(&self, scene: &(impl Scene + ?Sized)) -> bool {
        [self.state.position, self.start]
            .into_iter()
            .all(|position| {
                let [x, y, z] = position;
                let mut clear = true;
                scene.visit(
                    [x - RADIUS, z - RADIUS],
                    [x + RADIUS, z + RADIUS],
                    &mut |c| {
                        if c.intersects_height(y) && c.under(position) {
                            clear = false;
                        }
                    },
                );
                clear
            })
    }

    /// Return to the original dry start without adding to walking distance.
    pub fn respawn(&mut self) {
        self.state.position = self.start;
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
        scene.visit(
            [x - extent, z - extent],
            [x + extent, z + extent],
            &mut |c| self.nearby.push(c),
        );

        if input.jump && !self.jump_held {
            self.jump_buffer = GRACE_TICKS;
        }
        self.jump_held = input.jump;
        if s.grounded {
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
        let speed = if input.sprint {
            SPRINT_SPEED
        } else {
            WALK_SPEED
        };
        let scale = speed / (mx * mx + mz * mz).sqrt().max(1.);
        let accel = if s.grounded { 82. } else { 28. };
        // Approach the requested velocity along a line in the horizontal
        // plane. Accelerating axes independently can overspeed in a turn.
        let dx = mx * scale - s.velocity[0];
        let dz = mz * scale - s.velocity[2];
        let factor = (accel * DT / (dx * dx + dz * dz).sqrt().max(EPS)).min(1.);
        for (axis, change) in [(0, dx), (2, dz)] {
            let v = &mut s.velocity[axis];
            *v += change * factor;
            let delta = *v * DT;
            if delta == 0. {
                continue;
            }
            // Keep the lift budget relative to the beginning of the tick.
            let moved = horizontal(
                &self.nearby,
                &mut s.position,
                axis,
                delta,
                if s.grounded { y + STEP_HEIGHT } else { y },
            );
            if (moved - delta).abs() > EPS {
                *v = 0.;
            }
        }
        let [nx, _, nz] = s.position;
        s.distance += ((nx - x).powi(2) + (nz - z).powi(2)).sqrt();

        s.velocity[1] = (s.velocity[1] - GRAVITY * DT).max(-TERMINAL_SPEED);
        let sole = s.position[1];
        let target = sole + s.velocity[1] * DT;
        let mut floor = f64::NEG_INFINITY;
        let mut ceiling = f64::INFINITY;
        let mut water = f64::NEG_INFINITY;
        for &c in &self.nearby {
            if !c.under(s.position) {
                continue;
            }
            if c.water {
                if c.gap(s.position, 0) == 0. && c.gap(s.position, 2) == 0. {
                    water = water.max(c.max[1]);
                }
            } else if c.max[1] <= sole + EPS {
                floor = floor.max(c.max[1]);
            } else if c.min[1] >= sole + HEIGHT - EPS {
                ceiling = ceiling.min(c.min[1] - HEIGHT);
            }
        }
        // Sweep from the current sole to the proposed height. Follow small
        // down-steps while walking, but preserve ballistic motion off ledges.
        s.grounded = s.velocity[1] <= 0.
            && (target <= floor + EPS || (s.grounded && sole - floor <= STEP_HEIGHT + EPS));
        if s.grounded {
            s.position[1] = floor;
            s.velocity[1] = 0.;
        } else if target >= ceiling {
            s.position[1] = ceiling;
            s.velocity[1] = 0.;
        } else {
            s.position[1] = target;
        }
        if s.position[1] <= water + EPS || s.position[1] < -64. {
            self.respawn();
        }
    }
}

// Sweep a cylinder along one axis. Expanding each rectangle by the radius
// gives a rounded corner whose cross section depends on the other axis.
// Resolving X and Z separately keeps tangential motion along walls.
fn sweep(scene: &[Collider], p: [f64; 3], axis: usize, delta: f64) -> f64 {
    let mut allowed = delta;
    for &c in scene {
        if !c.intersects_height(p[1]) {
            continue;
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

fn horizontal(scene: &[Collider], pos: &mut [f64; 3], axis: usize, delta: f64, max_y: f64) -> f64 {
    let flat = sweep(scene, *pos, axis, delta);
    if max_y > pos[1] && (flat - delta).abs() > EPS {
        let mut target = *pos;
        target[axis] += delta;
        let mut raised = pos[1];
        for &c in scene {
            if !c.water && c.under(target) && c.max[1] <= max_y + EPS {
                raised = raised.max(c.max[1]);
            }
        }
        let mut up = *pos;
        up[1] = raised;
        // A step must clear the ceiling both over the approach and over the tread.
        if raised > pos[1] + EPS
            && !scene
                .iter()
                .any(|c| c.intersects_height(raised) && c.under(*pos))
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
