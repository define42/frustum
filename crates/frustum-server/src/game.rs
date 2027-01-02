//! Single owner of the simulation, edit revision and database. No client clocks
//! or positions are used to advance a player.
use crate::{
    performance,
    store::{Checkpoint, EditBatch, Store},
};
use base64::{engine::general_purpose::STANDARD, Engine};
use frustum_content::Pack;
use frustum_mcp::live_render::{Figure, Snapshot};
use frustum_world::live::{ControllerId, Edit, Inspect, Operation, Walk};
use frustum_world::{
    origin, Changes, Input, Player, State, WaterSimulation, World, WorldAction, WorldBrickId,
    LOCAL_REACH, PLOTS, STUDS,
};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::{collections::BTreeMap, path::Path, sync::Arc, time::Instant};
use tokio::sync::oneshot;

const CAPACITY: usize = 32;
pub const MINE_TICKS: u64 = 15;
// Ten water steps per second, with a shared work limit across all miners.
const WATER_TICKS: u64 = 6;
const WATER_BUDGET: usize = 256;
const MCP_IDLE_TICKS: u64 = 5 * 60 * 60;
// Cover the walking brick scene plus room for the chase camera and the
// previous worker window during a chunk crossing.
const WALK_EDIT_RADIUS: i32 = (LOCAL_REACH + STUDS - 1) / STUDS + 2;

pub enum AdminReply {
    Ready(Value),
    Performance(performance::Snapshot),
    Render(Snapshot),
    Walking(oneshot::Receiver<Value>),
}

struct WalkJob {
    input: Input,
    through: u64,
    done: oneshot::Sender<Value>,
}

fn check_movement(movement: [f64; 2]) -> Result<(), String> {
    if movement.iter().any(|n| !(-1.0..=1.0).contains(n)) {
        return Err("Input axes must be between -1 and 1".into());
    }
    Ok(())
}

// Only browser players have a reconnect token or a persistent checkpoint.
enum Owner {
    Browser(Checkpoint),
    Mcp {
        controller: ControllerId,
        spawn: [f64; 3],
        walk: Option<WalkJob>,
    },
}

impl Owner {
    fn spawn(&self) -> [f64; 3] {
        match self {
            Self::Browser(c) => c.spawn,
            Self::Mcp { spawn, .. } => *spawn,
        }
    }

    fn checkpoint(&self) -> Option<&Checkpoint> {
        match self {
            Self::Browser(c) => Some(c),
            Self::Mcp { .. } => None,
        }
    }
}

#[derive(Deserialize)]
#[serde(tag = "type", rename_all = "camelCase", deny_unknown_fields)]
pub enum Command {
    Join {
        token: Option<String>,
        #[serde(default)]
        reconnect: bool,
    },
    Input {
        // An opaque label for replay, never a request to advance time.
        #[serde(default)]
        seq: u32,
        movement: [f64; 2],
        jump: bool,
        sprint: bool,
    },
    Look {
        yaw: f64,
        pitch: f64,
    },
    MineBrick {
        brick: WorldBrickId,
        point: [f64; 3],
    },
    Mine {
        x: i64,
        y: u32,
        z: i64,
    },
    Door {
        revision: u64,
        #[serde(default)]
        leaf: frustum_world::DoorLeaf,
        #[serde(default)]
        reverse: bool,
    },
    Performance {
        seq: u32,
        stats: Box<performance::Stats>,
    },
    Respawn {},
    View {
        chunk: Option<[i32; 2]>,
        radius: i32,
    },
}

#[derive(Serialize)]
struct Avatar {
    id: u32,
    yaw: f64,
    #[serde(flatten)]
    state: State,
}

struct Guest {
    player: Player,
    owner: Owner,
    yaw: f64,
    look: Option<(f64, f64)>,
    input: Input,
    jump_pending: bool,
    last_input: u64,
    input_seq: u32,
    applied_seq: u32,
    held_ticks: u32,
    door_ready: u64,
    mine_ready: u64,
    view: Option<Region>,
    reports: performance::History,
    dirty: bool,
}

impl Guest {
    fn new(player: Player, owner: Owner, tick: u64) -> Self {
        Self {
            player,
            owner,
            yaw: 0.,
            look: None,
            input: Input::default(),
            jump_pending: false,
            last_input: tick,
            input_seq: 0,
            applied_seq: 0,
            held_ticks: 0,
            door_ready: tick,
            mine_ready: tick,
            view: None,
            reports: performance::History::default(),
            dirty: false,
        }
    }

    fn avatar(&self, id: u32) -> Avatar {
        Avatar {
            id,
            yaw: self.yaw,
            state: self.player.state(),
        }
    }

    // Browser gaze is independent of travel. MCP guests and older clients
    // that do not send a look direction face their last movement.
    fn gaze(&self) -> (f64, f64) {
        self.look.unwrap_or((self.yaw, 0.))
    }

    fn live_state(&self, id: u32, tick: u64, revision: u64) -> Value {
        json!({"playerId":id, "player":self.avatar(id), "tick":tick, "revision":revision})
    }

    fn chunk(&self) -> [i32; 2] {
        let [x, _, z] = self.player.state().position;
        [x, z].map(|n| (n / f64::from(STUDS)).floor() as i32)
    }

    fn repair_flooded_starts(&mut self, world: &World, fallback: [f64; 2]) {
        let flooded =
            |position| world.flow_touches(position) && Player::spawn(world, position).is_err();
        let start = self.owner.spawn();
        if flooded(start) {
            let Ok(dry) = world
                .spawn_player([start[0], start[2]])
                .or_else(|_| world.spawn_player(fallback))
            else {
                return;
            };
            self.player.set_respawn(&dry);
            match &mut self.owner {
                Owner::Browser(c) => {
                    c.spawn = dry.respawn_position();
                    self.dirty = true;
                }
                Owner::Mcp { spawn, .. } => *spawn = dry.respawn_position(),
            }
        }
        if let Owner::Browser(c) = &mut self.owner {
            if flooded(c.position) {
                c.position = c.spawn;
                self.dirty = true;
            }
        }
    }

    fn step(&mut self, world: &World, tick: u64) -> Option<oneshot::Sender<Value>> {
        let input = match &mut self.owner {
            Owner::Browser(_) => {
                if tick - self.last_input >= 60 {
                    self.input = Input::default();
                }
                // Acknowledge only commands the simulation has actually used.
                // Repeating a label does not restart its age.
                if self.applied_seq != self.input_seq {
                    self.applied_seq = self.input_seq;
                    self.held_ticks = 0;
                }
                self.held_ticks = self.held_ticks.saturating_add(1);
                let mut input = self.input;
                input.jump |= std::mem::take(&mut self.jump_pending);
                input
            }
            Owner::Mcp { walk, .. } => {
                walk.take_if(|job| job.done.is_closed());
                if let Some(job) = walk {
                    self.last_input = tick;
                    // A land jump is one press. Swimmers can hold it to rise.
                    let input = job.input;
                    if input.jump && world.water_at(self.player.state().position).is_none() {
                        job.input.jump = false;
                    }
                    input
                } else {
                    Input::default()
                }
            }
        };
        self.player.step(world, input);
        let state = self.player.state();
        let [vx, _, vz] = state.velocity;
        if vx.hypot(vz) > 0.01 {
            self.yaw = (-vx).atan2(-vz);
        }
        match &mut self.owner {
            Owner::Mcp { walk, .. } => walk.take_if(|job| job.through == tick).map(|job| job.done),
            Owner::Browser(checkpoint) => {
                if state.grounded
                    && state.position != checkpoint.position
                    && Player::spawn(world, state.position).is_ok()
                {
                    checkpoint.position = state.position;
                    self.dirty = true;
                }
                None
            }
        }
    }
}

// Kept by one socket so a slow reader can skip any number of water steps.
pub struct SnapshotKey {
    revision: u64,
    edits: Region,
    flow_tick: u64,
    flow: Vec<(i64, u16, i64, u16)>,
}

#[derive(Clone, Copy, PartialEq)]
struct Region {
    center: [i32; 2],
    radius: i32,
}

impl Region {
    fn contains(self, chunk: [i32; 2]) -> bool {
        (0..2).all(|i| (chunk[i] - self.center[i]).abs() <= self.radius)
    }

    // Only overrides travel over the network. The browser has the same
    // generator and pack, so a pristine chunk costs no network bandwidth.
    fn changes(self, world: &World) -> Changes {
        let all = world.changes();
        let first = self.center.map(|c| (c - self.radius).saturating_mul(PLOTS));
        let last = self.center.map(|c| {
            (c + self.radius)
                .saturating_mul(PLOTS)
                .saturating_add(PLOTS - 1)
        });
        let intersects = |plot: [i32; 2], size: [i32; 2]| {
            (0..2).all(|i| plot[i] <= last[i] && plot[i] + (size[i] - 1) >= first[i])
        };
        let margin = world
            .repeating_building_margin()
            .max(frustum_content::MAX_SCENERY_PLOTS - 1);
        let mut surveyed: Vec<_> = world.surveyed_buildings().collect();
        let mut relevant = |plot: [i32; 2], size: [i32; 2]| {
            let end: [i32; 2] = std::array::from_fn(|i| plot[i] + (size[i] - 1));
            // The explorer lists destinations even outside the camera region.
            // One conflicting change per surveyed building suffices to hide
            // it everywhere. An edit in its blend alone doesn't displace it.
            let before = surveyed.len();
            surveyed.retain(|(site, extent)| {
                (0..2).any(|i| end[i] < site[i] || plot[i] >= site[i] + extent[i])
            });
            if before != surveyed.len() || intersects(plot, size) {
                return true;
            }
            // A neighbouring edit can displace the part of a natural site
            // that would otherwise be regenerated inside this region. Clip
            // large saved buildings before checking individual plots.
            let nearby = |i: usize| {
                plot[i].max(first[i].saturating_sub(margin))
                    ..=end[i].min(last[i].saturating_add(margin))
            };
            nearby(1).any(|z| {
                nearby(0).any(|x| {
                    let p = [x, z];
                    world
                        .building_proposal(p)
                        .is_some_and(|(anchor, size)| intersects(anchor, size))
                        || world
                            .scenery_proposal(p)
                            .is_some_and(|s| intersects(s.plot, s.footprint.size))
                })
            })
        };
        // Mining sections are sorted by chunk X, Z and section. Skip distant
        // strips before copying any masks into this player's snapshot.
        let min = self.center[0].saturating_sub(self.radius);
        let max = self.center[0].saturating_add(self.radius);
        let start = all.mined.partition_point(|s| s.chunk[0] < min);
        Changes {
            removed: {
                let left = i64::from(min) * i64::from(STUDS);
                let right = (i64::from(max) + 1) * i64::from(STUDS);
                let start = all.removed.partition_point(|p| p.x < left);
                all.removed[start..]
                    .iter()
                    .take_while(|p| p.x < right)
                    .filter(|p| {
                        p.z.div_euclid(i64::from(STUDS))
                            .abs_diff(i64::from(self.center[1]))
                            <= self.radius as u64
                    })
                    .copied()
                    .collect()
            },
            mined: all.mined[start..]
                .iter()
                .take_while(|s| s.chunk[0] <= max)
                .filter(|s| s.chunk[1].abs_diff(self.center[1]) <= self.radius as u32)
                .cloned()
                .collect(),
            edits: all
                .edits
                .iter()
                .filter(|e| relevant(e.plot, world.placed_size(e.plot)))
                .cloned()
                .collect(),
            buildings: all
                .buildings
                .iter()
                .filter(|b| relevant(b.plot, world.building_size(&b.id).expect("validated lot")))
                .cloned()
                .collect(),
            ..*all
        }
    }
}

enum WorldSource {
    Saved,
    Imported(Changes),
    Pristine(u32),
}

pub struct Game {
    // A render can keep an immutable revision alive while edits commit a new one.
    world: Arc<World>,
    water: WaterSimulation,
    flow_tick: u64,
    bundled_pack: Vec<u8>,
    // Sent once per connection or world change. None selects the bundled pack.
    content_pack: Option<String>,
    last_switch: u64,
    store: Store,
    spawn: [f64; 2],
    tick: u64,
    tick_window: Instant,
    server_tick_hz: Option<f64>,
    revision: u64,
    next_id: u32,
    guests: BTreeMap<u32, Guest>,
    pending: Vec<Checkpoint>,
}

impl Game {
    pub fn open(
        db: &Path,
        bundled_pack: &[u8],
        initial: impl FnOnce() -> Result<Changes, String>,
        spawn: [f64; 2],
    ) -> Result<Self, String> {
        let (mut store, (world, saved_pack, saved_buildings), mut revision) =
            Store::open_checked(db, initial, |changes, saved_pack| {
                let pack = Pack::from_bytes(saved_pack.as_deref().unwrap_or(bundled_pack))?;
                let saved_buildings = changes.buildings.clone();
                let world = World::restore(changes, pack)?;
                world.spawn_player(spawn)?;
                Ok((world, saved_pack, saved_buildings))
            })?;
        if saved_buildings.iter().any(|b| {
            world
                .building_at(b.plot)
                .is_some_and(|restored| restored.plan != b.plan)
        }) {
            // Persist legacy door repairs once, retaining the pinned pack.
            revision = revision.checked_add(1).ok_or("Revision overflow")?;
            store.save(revision, Some(world.changes()), &[])?;
        }
        Ok(Self {
            water: WaterSimulation::new(&world),
            flow_tick: 0,
            world: Arc::new(world),
            bundled_pack: bundled_pack.to_vec(),
            content_pack: saved_pack.map(|bytes| STANDARD.encode(bytes)),
            last_switch: revision,
            store,
            spawn,
            tick: 0,
            tick_window: Instant::now(),
            server_tick_hz: None,
            revision,
            next_id: 1,
            guests: BTreeMap::new(),
            pending: Vec::new(),
        })
    }

    fn spawn_guest(
        world: &World,
        spawn: [f64; 2],
        guests: &BTreeMap<u32, Guest>,
    ) -> Result<Player, String> {
        let start = world.spawn_player(spawn)?;
        let [x, _, z] = start.state().position;
        let free = |p: &Player| {
            let [a, _, b] = p.state().position;
            guests.values().all(|other| {
                let [u, _, v] = other.player.state().position;
                (u - a).hypot(v - b) >= 4.
            })
        };
        if free(&start) {
            return Ok(start);
        }
        // Spread new arrivals around the nearest dry spot, even when the
        // configured spawn is offshore. Players can pass through each other.
        for row in 0..5 {
            for column in [1, -1, 0, 2, -2, 3, -3] {
                let offset = if column == 0 { 0. } else { 2. };
                let near = [x + 6. * f64::from(column), z - 6. * f64::from(row) - offset];
                if let Ok(p) = world.spawn_player(near) {
                    if free(&p) {
                        return Ok(p);
                    }
                }
            }
        }
        Ok(start)
    }

    pub fn join(
        &mut self,
        token: Option<String>,
        reconnect: bool,
    ) -> Result<(u32, String), String> {
        if self.guests.len() >= CAPACITY {
            return Err("Server full".into());
        }
        // Duplicating a tab copies sessionStorage. Never let the second tab
        // take over a connected player or choose its own new credential.
        // Retry an interrupted socket until the old connection times out.
        if !self.pending.is_empty() {
            self.flush()?;
        }
        let connected = |token: &str| {
            self.guests
                .values()
                .filter_map(|g| g.owner.checkpoint())
                .any(|c| c.token == token)
        };
        let saved = match token {
            Some(t) if !connected(&t) => self.store.load(&t)?,
            Some(_) if reconnect => return Err("Waiting for the previous connection".into()),
            _ => None,
        };
        let resumed = saved.as_ref().and_then(|c| {
            // A pre-upgrade checkpoint can be on the street in the path of a
            // closed door. Move just the respawn point if the player walked on.
            let [x, _, z] = c.spawn;
            let spawn = if self.world.door_blocks_respawn(c.spawn) {
                self.world.spawn_player([x, z]).ok()?.state().position
            } else {
                c.spawn
            };
            Player::resume(&*self.world, spawn, c.position)
                .or_else(|_| Player::spawn(&*self.world, spawn))
                .ok()
                .map(|p| (p, spawn))
        });
        let (player, spawn) = match resumed {
            Some(pair) => pair,
            None => {
                let p = Self::spawn_guest(&self.world, self.spawn, &self.guests)?;
                let start = p.state().position;
                (p, start)
            }
        };
        let token = match saved {
            Some(c) => c.token,
            None => crate::secret()?,
        };
        let checkpoint = Checkpoint {
            token: token.clone(),
            position: player.state().position,
            spawn,
        };
        self.store
            .save(self.revision, None, std::slice::from_ref(&checkpoint))?;
        let id = self.add_guest(player, Owner::Browser(checkpoint))?;
        Ok((id, token))
    }

    fn add_guest(&mut self, player: Player, owner: Owner) -> Result<u32, String> {
        let id = self.next_id;
        self.next_id = id.checked_add(1).ok_or("Player IDs exhausted")?;
        self.guests.insert(id, Guest::new(player, owner, self.tick));
        Ok(id)
    }

    pub fn leave(&mut self, id: u32) {
        if let Some(Guest {
            owner: Owner::Browser(checkpoint),
            dirty: true,
            ..
        }) = self.guests.remove(&id)
        {
            self.pending.push(checkpoint);
            if let Err(e) = self.flush() {
                eprintln!("Saving player {id} failed. Will retry. {e}");
            }
        }
    }

    pub fn flush(&mut self) -> Result<(), String> {
        let dirty: Vec<_> = self
            .guests
            .values()
            .filter(|g| g.dirty)
            .filter_map(|g| g.owner.checkpoint().cloned())
            .chain(self.pending.iter().cloned())
            .collect();
        if !dirty.is_empty() {
            self.store.save(self.revision, None, &dirty)?;
            self.pending.clear();
            for guest in self.guests.values_mut() {
                guest.dirty = false;
            }
        }
        Ok(())
    }

    pub fn step(&mut self) -> u64 {
        if self.tick.is_multiple_of(60) {
            let now = Instant::now();
            let seconds = now.duration_since(self.tick_window).as_secs_f64();
            if self.tick > 0 && seconds > 0. {
                self.server_tick_hz = Some((60. / seconds * 10.).round() / 10.);
            }
            self.tick_window = now;
            for guest in self.guests.values_mut() {
                guest.reports.expire(now);
            }
        }
        self.tick += 1;
        if self.tick.is_multiple_of(WATER_TICKS)
            && !self.water.is_idle()
            && self
                .water
                .step(Arc::make_mut(&mut self.world), WATER_BUDGET)
        {
            // Flow is derived from committed excavations. It does not change
            // SQLite, invalidate door actions or advance the edit revision.
            self.flow_tick = self.tick;
            for guest in self.guests.values_mut() {
                guest.repair_flooded_starts(&self.world, self.spawn);
            }
        }
        self.guests.retain(|&id, g| {
            if matches!(g.owner, Owner::Mcp { .. }) && self.tick - g.last_input >= MCP_IDLE_TICKS {
                return false;
            }
            if let Some(done) = g.step(&self.world, self.tick) {
                let _ = done.send(g.live_state(id, self.tick, self.revision));
            }
            true
        });
        if self.tick.is_multiple_of(120) {
            if let Err(e) = self.flush() {
                eprintln!("Checkpoint failed. {e}");
            }
        }
        self.tick
    }

    /// Return private command acknowledgements to the sending socket.
    pub fn play(&mut self, id: u32, cmd: Command) -> Result<Option<Value>, String> {
        let guest = self.guests.get_mut(&id).ok_or("Unknown player")?;
        let Owner::Browser(checkpoint) = &mut guest.owner else {
            return Err("Unknown player".into());
        };
        match cmd {
            Command::Join { .. } => return Err("Already connected".into()),
            Command::Performance { seq, stats } => {
                guest.reports.record(
                    Instant::now(),
                    self.tick,
                    self.revision,
                    guest.player.state().position,
                    *stats,
                )?;
                return Ok(Some(json!({"type":"performanceAck","seq":seq})));
            }
            Command::Input {
                seq,
                movement,
                jump,
                sprint,
            } => {
                check_movement(movement)?;
                guest.input_seq = seq;
                guest.jump_pending |= jump && !guest.input.jump;
                guest.input = Input {
                    movement,
                    jump,
                    sprint,
                };
                guest.last_input = self.tick;
            }
            Command::Look { yaw, pitch } => {
                if !(0.0..=std::f64::consts::PI).contains(&yaw.abs())
                    || !(0.0..=89_f64.to_radians()).contains(&pitch.abs())
                {
                    return Err("Invalid viewing angles".into());
                }
                guest.look = Some((yaw, pitch));
            }
            Command::View { chunk, radius } => {
                if !(1..=7).contains(&radius) {
                    return Err("Invalid view radius".into());
                }
                if let Some(c) = chunk {
                    origin(c)?;
                }
                guest.view = chunk.map(|center| Region { center, radius });
            }
            Command::Respawn {} => {
                guest.player.respawn();
                guest.input = Input::default();
                guest.jump_pending = false;
                checkpoint.position = checkpoint.spawn;
                guest.dirty = true;
            }
            Command::Mine { .. } | Command::MineBrick { .. } => {
                if guest.view.is_some() {
                    return Err("Return to player view before mining".into());
                }
                if self.tick < guest.mine_ready {
                    return Err("Please wait before mining again".into());
                }
                // Throttle invalid attempts too, before sampling any terrain.
                guest.mine_ready = self.tick + MINE_TICKS;
                return self.mine(id, cmd).map(Some);
            }
            Command::Door {
                revision,
                leaf,
                reverse,
            } => {
                let action =
                    self.world
                        .door_action(guest.player.state().position, leaf, reverse)?;
                if self.tick < guest.door_ready {
                    return Err("Please wait before using the door again".into());
                }
                guest.door_ready = self.tick + 12;
                self.edit(revision, vec![WorldAction::Door(action)])?;
            }
        }
        Ok(None)
    }

    fn mine(&mut self, id: u32, command: Command) -> Result<Value, String> {
        let next = self.next_revision(self.revision)?;
        let mut batch = EditBatch::default();
        match command {
            Command::Mine { x, y, z } => {
                batch.record(&WorldAction::MineCell { x, y, z }, self.world.changes())?;
            }
            Command::MineBrick { brick, .. } => {
                batch.removed = Some(brick);
            }
            _ => unreachable!(),
        };

        let guest = &self.guests[&id];
        let mut affected = Vec::new();
        let mut players = Vec::new();
        let world = Arc::make_mut(&mut self.world);
        let commit = |candidate: &World, min: [f64; 3], max: [f64; 3]| {
            candidate.spawn_player(self.spawn)?;
            // Use the physical footprint even when the owner plot is elsewhere.
            let radius = frustum_world::PLAYER_RADIUS;
            let near = |p: [f64; 3]| {
                [0, 2]
                    .into_iter()
                    .all(|i| (min[i] - radius..=max[i] + radius).contains(&p[i]))
            };
            for (&other, g) in &self.guests {
                let spawn = g.owner.spawn();
                if near(spawn) && Player::spawn(candidate, spawn).is_err() {
                    return Err("Mining would remove a respawn point".into());
                }
                if let Some(c) = g.owner.checkpoint().filter(|c| near(c.position)) {
                    if Player::spawn(candidate, c.position).is_err() {
                        let mut updated = c.clone();
                        updated.position = spawn;
                        affected.push(other);
                        players.push(updated);
                    }
                }
            }
            self.store
                .save_edits(next, candidate.changes(), &players, batch)
                .map_err(|e| {
                    eprintln!("Saving mining edit failed. {e}");
                    "Could not save mining edit".to_string()
                })
        };
        let reply = match command {
            Command::Mine { x, y, z } => {
                let side = i64::from(frustum_world::PLOT_STUDS);
                let [u, v] = [x, z].map(|p| (p.div_euclid(side) * side) as f64);
                let removed = world.mine_for_player(&guest.player, x, y, z, |candidate| {
                    commit(
                        candidate,
                        [u, 0., v],
                        [u + side as f64, 0., v + side as f64],
                    )
                })?;
                self.water.excavate(world, x, y, z, None);
                json!({"type":"mineAck","x":x,"y":y,"z":z,"removedQuads":removed,"revision":next})
            }
            Command::MineBrick { brick, point } => {
                world.mine_brick_for_player(&guest.player, brick, point, commit)?;
                self.water
                    .excavate(world, brick.x, brick.y, brick.z, Some(brick));
                json!({"type":"mineAck","brick":brick,"revision":next})
            }
            _ => unreachable!(),
        };
        self.finish_checkpoints(affected, players);
        self.revision = next;
        Ok(reply)
    }

    fn finish_checkpoints(&mut self, affected: Vec<u32>, players: Vec<Checkpoint>) {
        for (id, checkpoint) in affected.into_iter().zip(players) {
            let g = self.guests.get_mut(&id).expect("validated guest");
            g.owner = Owner::Browser(checkpoint);
            g.dirty = false;
        }
    }

    fn next_revision(&self, revision: u64) -> Result<u64, String> {
        if revision != self.revision {
            return Err("Stale world revision. Inspect the world again".into());
        }
        revision
            .checked_add(1)
            .ok_or_else(|| "Revision overflow".into())
    }

    fn edit(&mut self, revision: u64, edits: Vec<WorldAction>) -> Result<(), String> {
        let next = self.next_revision(revision)?;
        if !(1..=64).contains(&edits.len()) {
            return Err("Expected 1 to 64 edits".into());
        }
        let mut candidate = (*self.world).clone();
        // A new obstruction or source can disconnect any downstream cells.
        // Stage the reset on the candidate so rejected edits preserve flow.
        let reset_water = edits
            .iter()
            .any(|e| !matches!(e, WorldAction::MineCell { .. } | WorldAction::Door(_)));
        if reset_water {
            candidate.clear_flow();
        }
        let mut openings = Vec::new();
        let mut batch = EditBatch::default();
        for edit in edits {
            batch.record(&edit, self.world.changes())?;
            match edit {
                WorldAction::MineCell { x, y, z } if !reset_water => {
                    if candidate.mine_cell(x, y, z)? != 0 {
                        openings.push((x, y, z, None));
                    }
                }
                WorldAction::Door(action) if !reset_water => {
                    let leaf = action.leaf;
                    let building = action.apply(&mut candidate)?;
                    for id in candidate.door_mounts(&building, leaf) {
                        openings.push((id.x, id.y, id.z, Some(id)));
                    }
                }
                _ => edit.apply(&mut candidate)?,
            }
        }
        self.world.check_door_swings(
            &candidate,
            self.guests.values().map(|g| g.player.state().position),
        )?;
        candidate.spawn_player(self.spawn)?;
        let mut players = Vec::new();
        let mut affected = Vec::new();
        for (&id, g) in &self.guests {
            if !g.player.has_clearance(&candidate)
                || candidate.door_blocks_respawn(g.owner.spawn())
                || Player::spawn(&candidate, g.owner.spawn()).is_err()
            {
                return Err("Edit would block a player or their respawn point".into());
            }
            let Some(checkpoint) = g.owner.checkpoint() else {
                continue;
            };
            let blocked = Player::spawn(&candidate, checkpoint.position).is_err();
            if !blocked && !g.dirty {
                continue;
            }
            let mut checkpoint = checkpoint.clone();
            if blocked {
                checkpoint.position = checkpoint.spawn;
            }
            affected.push(id);
            players.push(checkpoint);
        }
        self.store
            .save_edits(next, candidate.changes(), &players, batch)?;
        if reset_water {
            self.water = WaterSimulation::new(&candidate);
        } else {
            for (x, y, z, brick) in openings {
                self.water.excavate(&candidate, x, y, z, brick);
            }
        }
        self.finish_checkpoints(affected, players);
        self.world = Arc::new(candidate);
        self.revision = next;
        Ok(())
    }

    fn switch_world(
        &mut self,
        revision: u64,
        source: WorldSource,
        encoded: Option<String>,
    ) -> Result<(), String> {
        let next = self.next_revision(revision)?;
        let migrate = encoded.is_some();
        let override_bytes = match encoded {
            Some(data) => Some(
                STANDARD
                    .decode(data)
                    .map_err(|_| "Invalid content pack encoding")?,
            ),
            None => self.store.saved_pack()?,
        }
        .filter(|bytes| *bytes != self.bundled_pack);
        let pack = Pack::from_bytes(override_bytes.as_deref().unwrap_or(&self.bundled_pack))?;
        let clear_offline = !matches!(source, WorldSource::Saved);
        let world = match source {
            WorldSource::Saved => {
                let mut saved = self.store.reload()?;
                // Changing the library is explicit. Never silently reinterpret
                // an imported save or ignore an unexpected database checksum.
                if migrate {
                    if saved.content_checksum != self.world.pack().checksum() {
                        return Err("Saved world content changed. Inspect the world again".into());
                    }
                    saved.content_checksum = pack.checksum();
                }
                World::restore(saved, pack)?
            }
            WorldSource::Imported(changes) => World::restore(changes, pack)?,
            WorldSource::Pristine(seed) => World::configured(seed, pack)?,
        };
        // Validate the default spawn even when no one is connected. Stage
        // all player state before committing so failures leave everyone in place.
        world.spawn_player(self.spawn)?;
        let mut guests = BTreeMap::new();
        let mut checkpoints = Vec::with_capacity(self.guests.len());
        for (&id, old) in &self.guests {
            let player = Self::spawn_guest(&world, self.spawn, &guests)?;
            let position = player.state().position;
            let owner = match &old.owner {
                Owner::Browser(old) => {
                    let checkpoint = Checkpoint {
                        token: old.token.clone(),
                        spawn: position,
                        position,
                    };
                    checkpoints.push(checkpoint.clone());
                    Owner::Browser(checkpoint)
                }
                Owner::Mcp { controller, .. } => Owner::Mcp {
                    controller: *controller,
                    spawn: position,
                    walk: None,
                },
            };
            let mut guest = Guest::new(player, owner, self.tick);
            // A world switch doesn't renew a disconnected editor's idle timer.
            guest.last_input = old.last_input;
            guests.insert(id, guest);
        }
        if !clear_offline {
            checkpoints.extend(self.pending.iter().cloned());
        }
        self.store.replace(
            next,
            world.changes(),
            &checkpoints,
            override_bytes.as_deref(),
            clear_offline,
        )?;
        self.pending.clear();
        self.guests = guests;
        self.water = WaterSimulation::new(&world);
        self.world = Arc::new(world);
        self.content_pack = override_bytes.map(|bytes| STANDARD.encode(bytes));
        self.revision = next;
        self.last_switch = next;
        Ok(())
    }

    fn controlled_guest(&mut self, controller: ControllerId) -> Option<(u32, &mut Guest)> {
        self.guests.iter_mut().find_map(|(&id, g)| {
            matches!(g.owner, Owner::Mcp { controller: c, .. } if c == controller)
                .then_some((id, g))
        })
    }

    fn join_live(&mut self, controller: ControllerId) -> Result<AdminReply, String> {
        let (tick, revision) = (self.tick, self.revision);
        if let Some((id, guest)) = self.controlled_guest(controller) {
            guest.last_input = tick;
            return Ok(AdminReply::Ready(guest.live_state(id, tick, revision)));
        }
        if self.guests.len() >= CAPACITY {
            return Err("Server full".into());
        }
        let player = Self::spawn_guest(&self.world, self.spawn, &self.guests)?;
        let spawn = player.state().position;
        let id = self.add_guest(
            player,
            Owner::Mcp {
                controller,
                spawn,
                walk: None,
            },
        )?;
        Ok(AdminReply::Ready(
            self.guests[&id].live_state(id, tick, revision),
        ))
    }

    fn walk_live(&mut self, controller: ControllerId, input: Walk) -> Result<AdminReply, String> {
        let Walk {
            movement,
            steps,
            jump,
            sprint,
        } = input;
        if !(1..=180).contains(&steps) {
            return Err("Expected 1 to 180 steps".into());
        }
        check_movement(movement)?;
        let tick = self.tick;
        let Some((
            _,
            Guest {
                owner: Owner::Mcp { walk, .. },
                last_input,
                ..
            },
        )) = self.controlled_guest(controller)
        else {
            return Err("Call join_live_world first".into());
        };
        if walk.as_ref().is_some_and(|job| !job.done.is_closed()) {
            return Err("Walk already in progress".into());
        }
        let (done, reply) = oneshot::channel();
        *walk = Some(WalkJob {
            input: Input {
                movement,
                jump,
                sprint,
            },
            through: tick + u64::from(steps),
            done,
        });
        *last_input = tick;
        Ok(AdminReply::Walking(reply))
    }

    pub fn admin(&mut self, op: Operation) -> Result<AdminReply, String> {
        let mut result = json!({});
        match op {
            Operation::Render(request) => {
                request.dimensions()?;
                // This is the entire simulation-thread cost. Take one Arc and
                // copy at most CAPACITY poses, without refreshing any guest.
                return Ok(AdminReply::Render(Snapshot {
                    request,
                    world: self.world.clone(),
                    tick: self.tick,
                    revision: self.revision,
                    players: self
                        .guests
                        .iter()
                        .map(|(&id, g)| Figure {
                            id,
                            state: g.player.state(),
                            yaw: g.yaw,
                            gaze: g.gaze(),
                        })
                        .collect(),
                }));
            }
            Operation::Performance(args) => {
                args.validate()?;
                let now = Instant::now();
                let players = self
                    .guests
                    .iter()
                    .filter(|(id, guest)| {
                        matches!(guest.owner, Owner::Browser(_))
                            && args.player_id.is_none_or(|wanted| wanted == **id)
                    })
                    .map(|(&id, guest)| guest.reports.recent(id, args.samples, now))
                    .collect();
                return Ok(AdminReply::Performance(performance::Snapshot {
                    tick: self.tick,
                    revision: self.revision,
                    server_tick_hz: self.server_tick_hz,
                    players,
                }));
            }
            Operation::Join { controller } => return self.join_live(controller),
            Operation::Walk { controller, input } => return self.walk_live(controller, input),
            Operation::Leave { controller } => {
                let id = self.controlled_guest(controller).map(|(id, _)| id);
                if let Some(id) = id {
                    self.guests.remove(&id);
                }
                return Ok(AdminReply::Ready(
                    json!({"left":id.is_some(),"tick":self.tick,"revision":self.revision}),
                ));
            }
            Operation::Inspect(Inspect {
                chunk,
                section,
                include_changes,
            }) => {
                if let Some(coord) = chunk {
                    let chunk = self.world.chunk(coord)?;
                    result["chunk"] =
                        json!({"coord":coord,"plots":chunk.plots,"brickCount":chunk.parts.len()});
                }
                if let Some(section) = section {
                    let coord = chunk.ok_or("Section inspection requires a chunk")?;
                    result["section"] = json!(self.world.terrain_section(coord, section)?);
                }
                if include_changes {
                    result["changes"] = json!(self.world.changes());
                }
            }
            Operation::Edit(Edit { revision, edits }) => {
                result["applied"] = json!(edits.len());
                self.edit(revision, edits)?;
            }
            Operation::Reload { revision, pack } => {
                self.switch_world(revision, WorldSource::Saved, pack)?;
            }
            Operation::Replace {
                revision,
                changes,
                pack,
            } => {
                self.switch_world(revision, WorldSource::Imported(changes), pack)?;
            }
            Operation::Reset {
                revision,
                seed,
                pack,
            } => {
                self.switch_world(revision, WorldSource::Pristine(seed), pack)?;
            }
        }
        result["revision"] = json!(self.revision);
        result["tick"] = json!(self.tick);
        result["seed"] = json!(self.world.seed());
        result["generatorVersion"] = json!(self.world.changes().generator_version);
        let scales = self.world.changes().scales;
        result["biomeScale"] = json!(scales.biome_scale);
        result["waterScale"] = json!(scales.water_scale);
        result["formationScale"] = json!(scales.formation_scale);
        result["roads"] = json!(scales.roads);
        result["contentChecksum"] = json!(self.world.pack().checksum());
        result["buildingCount"] = json!(self.world.changes().buildings.len());
        result["editCount"] = json!(self.world.changes().edits.len());
        result["players"] = json!(self
            .guests
            .iter()
            .map(|(&id, g)| g.avatar(id))
            .collect::<Vec<_>>());
        Ok(AdminReply::Ready(result))
    }

    pub fn snapshot(&self, id: u32, previous: Option<SnapshotKey>) -> (String, SnapshotKey) {
        let g = &self.guests[&id];
        let region = g.view.unwrap_or(Region {
            center: g.chunk(),
            radius: 2,
        });
        // Key sparse changes by their own extent. Switching to an explorer
        // centered on the player can leave the player region unchanged.
        let edits = g.view.unwrap_or(Region {
            radius: WALK_EDIT_RADIUS,
            ..region
        });
        let refresh = previous
            .as_ref()
            .is_none_or(|key| key.revision != self.revision || key.edits != edits);
        let players: Vec<_> = self
            .guests
            .iter()
            .filter(|(other, p)| **other == id || region.contains(p.chunk()))
            // Peers animate the legs from velocity and the head from yaw.
            .map(|(&id, p)| Avatar {
                yaw: p.gaze().0,
                ..p.avatar(id)
            })
            .collect();
        let mut result = json!({"type":"snapshot","tick":self.tick,"online":self.guests.len(),
            "revision":self.revision,"center":region.center,"radius":region.radius,"players":players});
        // Explorer edits can omit the floor under the player. Resume local
        // simulation only once this snapshot carries the walking region.
        if g.view.is_none() {
            result["prediction"] = json!({
                "seq":g.applied_seq, "held":g.held_ticks, "controller":g.player.controller_state(),
            });
        }
        if refresh {
            result["changes"] = json!(edits.changes(&self.world));
            // A slow socket can skip the switch frame and see a later edit.
            if previous
                .as_ref()
                .is_none_or(|key| key.revision < self.last_switch)
            {
                result["contentPack"] = json!(self.content_pack);
            }
        }
        let spans = || self.world.flow_in_region(edits.center, edits.radius);
        let flow = match previous {
            // Skip updates caused only by water outside this player's region.
            Some(key)
                if !refresh
                    && (key.flow_tick == self.flow_tick
                        || spans().eq(key.flow.iter().copied())) =>
            {
                key.flow
            }
            _ => {
                // Send an explicit empty array when the last local flow drains.
                let spans: Vec<_> = spans().collect();
                result["flow"] = json!(spans);
                spans
            }
        };
        let key = SnapshotKey {
            revision: self.revision,
            edits,
            flow_tick: self.flow_tick,
            flow,
        };
        (result.to_string(), key)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use frustum_content::{Pack, Registry};
    use frustum_world::{chunk_of, Paving};
    use tokio::sync::oneshot::error::TryRecvError;

    fn game() -> Game {
        let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../content");
        let bytes = Registry::load(path).unwrap().compile().unwrap();
        let pack = || Pack::from_bytes(&bytes).unwrap();
        let mut world = World::new(17427, pack()).unwrap();
        world.pave([-2, 0], [2, 0], 9, Paving::Road).unwrap();
        Game::open(
            Path::new(":memory:"),
            &bytes,
            || Ok(world.changes().clone()),
            [4., 4.],
        )
        .unwrap()
    }

    #[test]
    fn movement_acknowledges_only_simulated_input_and_never_accepts_client_time() {
        let mut game = game();
        let (id, _) = game.join(None, false).unwrap();
        let input = |seq| Command::Input {
            seq,
            movement: [1., 0.],
            jump: false,
            sprint: false,
        };
        let prediction = |g: &Game| {
            let frame: Value = serde_json::from_str(&g.snapshot(id, None).0).unwrap();
            let ack = &frame["prediction"];
            (ack["seq"].as_u64().unwrap(), ack["held"].as_u64().unwrap())
        };
        game.play(id, input(100)).unwrap();
        game.play(id, input(200)).unwrap();
        assert_eq!(prediction(&game), (0, 0));
        assert_eq!(game.guests[&id].player.state().distance, 0.);
        game.step();
        assert_eq!(prediction(&game), (200, 1));
        game.play(id, input(200)).unwrap();
        game.step();
        assert_eq!(prediction(&game), (200, 2));
        game.play(id, input(u32::MAX)).unwrap();
        assert_eq!(prediction(&game), (200, 2));
        game.step();
        assert_eq!(prediction(&game), (u32::MAX as u64, 1));
        assert!(game.guests[&id].player.state().distance < 0.2);
        let fake = json!({"type":"input","seq":5,"movement":[1.,0.],
            "jump":false,"sprint":false,"held":120});
        assert!(serde_json::from_value::<Command>(fake).is_err());

        game.play(
            id,
            Command::View {
                chunk: Some([100, 100]),
                radius: 2,
            },
        )
        .unwrap();
        let (explorer, key) = game.snapshot(id, None);
        let explorer: Value = serde_json::from_str(&explorer).unwrap();
        assert!(explorer.get("prediction").is_none());
        game.play(
            id,
            Command::View {
                chunk: None,
                radius: 2,
            },
        )
        .unwrap();
        let walking: Value = serde_json::from_str(&game.snapshot(id, Some(key)).0).unwrap();
        assert!(walking.get("changes").is_some());
        assert!(walking.get("prediction").is_some());
    }

    #[test]
    fn mismatched_save_never_rewrites_the_database() {
        let dir = tempfile::tempdir().unwrap();
        let db = dir.path().join("game.sqlite");
        let current = game();
        let mut old = current.world.changes().clone();
        old.content_checksum ^= 1;
        let checkpoint = Checkpoint {
            token: "1".repeat(64),
            position: [1., 2., 3.],
            spawn: [4., 5., 6.],
        };
        let (mut store, _, _) = Store::open_or_create(&db, || Ok(old.clone())).unwrap();
        store
            .save(1, None, std::slice::from_ref(&checkpoint))
            .unwrap();
        drop(store);
        let err = Game::open(
            &db,
            &current.bundled_pack,
            || panic!("existing save"),
            [4., 4.],
        )
        .err()
        .unwrap();
        assert!(err.contains("different content pack"));
        let (store, saved, revision) =
            Store::open_or_create(&db, || panic!("existing save")).unwrap();
        assert_eq!(revision, 1);
        assert_eq!(saved, old);
        assert_eq!(
            store.load(&checkpoint.token).unwrap().unwrap().position,
            checkpoint.position
        );
    }

    fn walk(controller: ControllerId, steps: u16) -> Operation {
        Operation::Walk {
            controller,
            input: Walk {
                movement: [1., 0.],
                steps,
                jump: false,
                sprint: false,
            },
        }
    }

    fn start_walk(
        game: &mut Game,
        controller: ControllerId,
        steps: u16,
    ) -> oneshot::Receiver<Value> {
        match game.admin(walk(controller, steps)).unwrap() {
            AdminReply::Walking(reply) => reply,
            _ => panic!("walk completed before the server stepped"),
        }
    }

    #[test]
    fn render_snapshot_keeps_one_revision_and_pose_after_the_game_advances() {
        use frustum_world::live::{Render, RenderPlayer};

        let mut game = game();
        let (id, _) = game.join(None, false).unwrap();
        let controller = [8; 16];
        game.join_live(controller).unwrap();
        let (guest, _) = game.controlled_guest(controller).unwrap();
        game.play(
            id,
            Command::Look {
                yaw: 1.,
                pitch: 0.2,
            },
        )
        .unwrap();
        game.step();
        let (revision, tick) = (game.revision, game.tick);
        let changes = game.world.changes().clone();
        let state = game.guests[&id].player.state();
        let request = Render::Player(RenderPlayer {
            player_id: id,
            width: 320,
            height: 240,
        });
        let AdminReply::Render(snapshot) = game.admin(Operation::Render(request)).unwrap() else {
            panic!("expected a render snapshot");
        };
        assert!(Arc::ptr_eq(&snapshot.world, &game.world));
        assert_eq!((game.revision, game.tick), (revision, tick));
        assert_eq!(game.guests[&id].player.state(), state);
        assert_eq!(game.guests[&id].gaze(), (1., 0.2));
        assert_eq!(game.guests[&guest].last_input, 0);

        // Simulate the worker still holding the snapshot as players move,
        // disconnect, and an edit and a reload replace the current world.
        let mut walk = start_walk(&mut game, controller, 10);
        for _ in 0..10 {
            game.step();
        }
        assert!(walk.try_recv().is_ok());
        assert!(game.guests[&guest].player.state().distance > 0.);
        game.leave(id);
        game.edit(
            revision,
            vec![WorldAction::Terrain {
                plot: [10, 10],
                elevation: 45,
            }],
        )
        .unwrap();
        game.admin(Operation::Reload {
            revision: revision + 1,
            pack: None,
        })
        .unwrap();
        assert_ne!(game.world.changes(), &changes);
        assert_eq!(snapshot.world.changes(), &changes);
        assert_eq!((snapshot.revision, snapshot.tick), (revision, tick));
        assert_eq!(snapshot.players.len(), 2);
        let viewer = snapshot.players.iter().find(|p| p.id == id).unwrap();
        assert_eq!(viewer.state, state);
        assert_eq!(viewer.gaze, (1., 0.2));
        let other = snapshot.players.iter().find(|p| p.id == guest).unwrap();
        assert_eq!(other.state.distance, 0.);
        assert_eq!(other.yaw, 0.);
    }

    #[test]
    fn browser_gaze_is_bounded_and_independent_of_physics_and_avatar_heading() {
        let mut game = game();
        let (id, _) = game.join(None, false).unwrap();
        assert_eq!(game.guests[&id].gaze(), (0., 0.));
        game.step();
        let guest = &game.guests[&id];
        let (state, last_input) = (guest.player.state(), guest.last_input);
        let command = json!({"type":"look","yaw":1.5,"pitch":-0.25});
        game.play(id, serde_json::from_value(command).unwrap())
            .unwrap();
        for (yaw, pitch) in [(3.2, 0.), (0., -1.6), (f64::NAN, 0.), (0., f64::INFINITY)] {
            assert!(game.play(id, Command::Look { yaw, pitch }).is_err());
        }
        let spoof = json!({"type":"look","yaw":0,"pitch":0,"position":[0,1,2]});
        assert!(serde_json::from_value::<Command>(spoof).is_err());
        let guest = &game.guests[&id];
        assert_eq!(guest.player.state(), state);
        assert_eq!(guest.last_input, last_input);
        assert_eq!(guest.yaw, 0.);
        let (snapshot, _) = game.snapshot(id, None);
        let snapshot: Value = serde_json::from_str(&snapshot).unwrap();
        assert_eq!(snapshot["players"][0]["yaw"], 1.5);
        // A still camera sends no heartbeat, even after movement input expires.
        for _ in 0..65 {
            game.step();
        }
        assert_eq!(game.guests[&id].gaze(), (1.5, -0.25));
    }

    #[test]
    fn live_walk_holds_real_input_for_exactly_the_requested_ticks() {
        let mut game = game();
        let controller = [1; 16];
        game.admin(Operation::Join { controller }).unwrap();
        let (id, guest) = game.controlled_guest(controller).unwrap();
        let mut expected = guest.player.clone();
        let mut reply = start_walk(&mut game, controller, 90);
        assert!(game.admin(walk(controller, 1)).is_err());
        assert!(game.admin(walk([2; 16], 1)).is_err());
        assert!(game.play(id, Command::Respawn {}).is_err());
        assert_eq!(game.tick, 0);
        for _ in 0..90 {
            assert_eq!(reply.try_recv(), Err(TryRecvError::Empty));
            expected.step(
                &*game.world,
                Input {
                    movement: [1., 0.],
                    ..Input::default()
                },
            );
            game.step();
        }
        let result = reply.try_recv().unwrap();
        assert_eq!(result["tick"], 90);
        assert_eq!(
            result["player"]["position"],
            json!(expected.state().position)
        );
        assert!(expected.state().distance > 10.);
        for _ in 0..10 {
            expected.step(&*game.world, Input::default());
            game.step();
        }
        assert_eq!(game.guests[&id].player.state(), expected.state());
        let (yaw, pitch) = game.guests[&id].gaze();
        assert!((yaw + std::f64::consts::FRAC_PI_2).abs() < 1e-6);
        assert_eq!(pitch, 0.);
        assert_eq!(game.revision, 1);
    }

    #[test]
    fn live_guest_stops_after_cancel_and_only_expires_when_idle() {
        let mut game = game();
        let controller = [3; 16];
        game.join_live(controller).unwrap();
        let (id, _) = game.controlled_guest(controller).unwrap();
        let (browser, token) = game.join(None, false).unwrap();
        drop(start_walk(&mut game, controller, 180));
        game.step();
        assert_eq!(game.guests[&id].player.state().distance, 0.);
        game.tick = MCP_IDLE_TICKS;
        game.join_live(controller).unwrap();
        game.step();
        assert!(game.guests.contains_key(&id));
        game.tick = MCP_IDLE_TICKS * 2 - 1;
        game.admin(Operation::Reload {
            revision: 1,
            pack: None,
        })
        .unwrap();
        game.step();
        assert!(!game.guests.contains_key(&id));
        assert_eq!(
            game.guests[&browser].owner.checkpoint().unwrap().token,
            token
        );
        assert!(game.pending.is_empty());
    }

    #[test]
    fn successful_world_switch_and_leave_interrupt_the_walk() {
        let mut game = game();
        let controller = [4; 16];
        game.join_live(controller).unwrap();
        let (id, _) = game.controlled_guest(controller).unwrap();
        let mut reply = start_walk(&mut game, controller, 60);
        assert!(game
            .admin(Operation::Reload {
                revision: 1,
                pack: Some("!".into())
            })
            .is_err());
        game.step();
        assert_eq!(reply.try_recv(), Err(TryRecvError::Empty));
        assert!(game.guests[&id].player.state().distance > 0.);
        game.admin(Operation::Reload {
            revision: 1,
            pack: None,
        })
        .unwrap();
        assert_eq!(reply.try_recv(), Err(TryRecvError::Closed));
        assert_eq!(game.controlled_guest(controller).unwrap().0, id);
        assert_eq!(game.guests[&id].player.state().distance, 0.);
        let mut reply = start_walk(&mut game, controller, 60);
        game.admin(Operation::Leave { controller }).unwrap();
        assert_eq!(reply.try_recv(), Err(TryRecvError::Closed));
        assert!(game.guests.is_empty());
    }

    #[test]
    fn opening_the_server_repairs_a_blocked_legacy_door_only_once() {
        use frustum_world::{DoorLayout, Plan, Structure};
        let dir = tempfile::tempdir().unwrap();
        let db = dir.path().join("doors.sqlite");
        let current = game();
        let mut old = current.world.changes().clone();
        for (id, z) in [("front", 1), ("back", 4)] {
            old.buildings.push(Structure {
                template: None,
                id: id.into(),
                plot: [0, z],
                elevation: 9,
                plan: Plan {
                    door_layout: DoorLayout::Double,
                    outward: z == 1,
                    ..Default::default()
                },
            });
        }
        let open = || Game::open(&db, &current.bundled_pack, || Ok(old.clone()), [4., 4.]).unwrap();
        for _ in 0..2 {
            let game = open();
            assert_eq!(game.revision, 2);
            assert!(!game.world.building_at([0, 1]).unwrap().plan.open);
            assert!(game.world.building_at([0, 4]).unwrap().plan.open);
            assert_eq!(&game.store.reload().unwrap(), game.world.changes());
        }
    }

    #[test]
    fn reconnect_moves_a_legacy_respawn_out_of_the_door_but_keeps_progress() {
        use frustum_world::{DoorLeaf, Plan, Structure};
        let mut game = game();
        game.edit(
            1,
            vec![
                WorldAction::Terrain {
                    plot: [1, 4],
                    elevation: 9,
                },
                WorldAction::Building {
                    building: Structure {
                        template: None,
                        id: "home".into(),
                        plot: [0, 1],
                        elevation: 9,
                        plan: Plan {
                            open: false,
                            ..Default::default()
                        },
                    },
                },
            ],
        )
        .unwrap();
        let checkpoint = Checkpoint {
            token: "2".repeat(64),
            position: [12.5, 3., 34.],
            spawn: [10.15, 3., 34.],
        };
        let neighbor = Checkpoint {
            token: "3".repeat(64),
            position: [12.5, 3., 36.],
            spawn: checkpoint.position,
        };
        game.store
            .save(2, None, &[checkpoint.clone(), neighbor.clone()])
            .unwrap();
        let (id, token) = game.join(Some(checkpoint.token), true).unwrap();
        let saved = game.store.load(&token).unwrap().unwrap();
        assert_eq!(saved.position, checkpoint.position);
        assert_ne!(saved.spawn, checkpoint.spawn);
        let (other, _) = game.join(Some(neighbor.token), true).unwrap();
        let pull = || Command::Door {
            revision: 2,
            leaf: DoorLeaf::Both,
            reverse: true,
        };
        // The resumed player is between the poses. Neither guest can pull
        // the door through them, even though the final panel would fit.
        for guest in [id, other] {
            assert!(game.play(guest, pull()).unwrap_err().contains("swing"));
            assert_eq!(game.revision, 2);
            assert!(!game.world.building_at([0, 1]).unwrap().plan.open);
            assert_eq!(&game.store.reload().unwrap(), game.world.changes());
        }
        game.play(
            id,
            Command::Input {
                seq: 1,
                movement: [0., 1.],
                jump: false,
                sprint: false,
            },
        )
        .unwrap();
        for _ in 0..16 {
            game.step();
        }
        // The neighbor's saved start in the arc is safe in every resting pose.
        game.play(other, pull()).unwrap();
        assert!(game.world.building_at([0, 1]).unwrap().plan.outward);
        assert!(game.water.is_idle(), "a dry door must not seed new water");
        game.play(id, Command::Respawn {}).unwrap();
        assert_eq!(game.guests[&id].player.state().position, saved.spawn);
    }

    fn mining_game() -> Game {
        let mut game = game();
        game.edit(
            1,
            [[0, 0], [1, 0], [0, 1], [1, 1], [-1, 0]]
                .into_iter()
                .map(|plot| WorldAction::Terrain {
                    plot,
                    elevation: 19,
                })
                .collect(),
        )
        .unwrap();
        game
    }

    fn mine(x: i64, y: u32, z: i64) -> Command {
        Command::Mine { x, y, z }
    }

    // The target plot [0,1] separates a standing pool in the east from
    // the spawn to the north. Keep other routes closed with dry ground.
    fn riverside_game() -> Game {
        let mut game = mining_game();
        let mut edits: Vec<_> = [[-1, 1], [0, 2], [1, 2], [2, 1], [0, -1]]
            .into_iter()
            .map(|plot| WorldAction::Terrain {
                plot,
                elevation: 19,
            })
            .collect();
        let mut column = frustum_world::TerrainColumn::flat(32760);
        column.water.push(frustum_world::Span {
            bottom: 32760,
            top: 32767,
        });
        edits.push(WorldAction::Column {
            plot: [1, 1],
            column,
        });
        game.edit(game.revision, edits).unwrap();
        game
    }

    fn settle_water(game: &mut Game) {
        for _ in 0..120 * WATER_TICKS {
            if game.water.is_idle() {
                return;
            }
            game.step();
        }
        panic!("small enclosed pool did not settle");
    }

    #[test]
    fn mining_flow_is_regional_and_survives_skipped_frames_without_a_new_edit_revision() {
        let mut game = riverside_game();
        let (miner, _) = game.join(None, false).unwrap();
        let (observer, _) = game.join(None, false).unwrap();
        game.play(
            observer,
            Command::View {
                chunk: Some([10, 10]),
                radius: 2,
            },
        )
        .unwrap();
        assert!(serde_json::from_value::<Command>(json!({
            "type":"mine","x":7,"y":32766,"z":9,"flow":[[6,32766,8,32767]]
        }))
        .is_err());
        game.play(miner, mine(7, 32766, 9)).unwrap();
        let revision = game.revision;
        let (initial, key) = game.snapshot(miner, None);
        let initial: Value = serde_json::from_str(&initial).unwrap();
        assert_eq!(initial["flow"], json!([]));
        let (_, far_key) = game.snapshot(observer, None);
        for _ in 1..WATER_TICKS {
            game.step();
        }
        assert!(game.world.flow_in_region([0, 0], 2).next().is_none());
        settle_water(&mut game);
        let (wet, key) = game.snapshot(miner, Some(key));
        let wet: Value = serde_json::from_str(&wet).unwrap();
        assert!(wet["flow"]
            .as_array()
            .unwrap()
            .contains(&json!([6, 32766, 8, 32767])));
        assert_eq!(wet["revision"], revision);
        assert!(wet.get("changes").is_none());
        assert_eq!(game.store.reload().unwrap(), *game.world.changes());
        let (stable, _) = game.snapshot(miner, Some(key));
        assert!(serde_json::from_str::<Value>(&stable)
            .unwrap()
            .get("flow")
            .is_none());
        let (far, far_key) = game.snapshot(observer, Some(far_key));
        assert!(serde_json::from_str::<Value>(&far)
            .unwrap()
            .get("flow")
            .is_none());
        game.play(
            observer,
            Command::View {
                chunk: None,
                radius: 2,
            },
        )
        .unwrap();
        let (near, _) = game.snapshot(observer, Some(far_key));
        assert_eq!(
            serde_json::from_str::<Value>(&near).unwrap()["flow"],
            wet["flow"]
        );
    }

    #[test]
    fn committed_cuts_rebuild_flow_on_restart_and_restored_ground_drains_it() {
        let seed = riverside_game();
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("river.db");
        let open = || {
            Game::open(
                &path,
                &seed.bundled_pack,
                || Ok(seed.world.changes().clone()),
                [4., 4.],
            )
            .unwrap()
        };
        let mut game = open();
        let cuts = [32766, 32765, 32764, 32763];
        game.edit(
            1,
            cuts.into_iter()
                .map(|y| WorldAction::MineCell { x: 7, y, z: 9 })
                .collect(),
        )
        .unwrap();
        settle_water(&mut game);
        let flow = |game: &Game| game.world.flow_in_region([0, 0], 2).collect::<Vec<_>>();
        let wet = flow(&game);
        assert!(wet.iter().any(|&(_, bottom, _, _)| bottom == 32760));
        drop(game);
        let mut game = open();
        settle_water(&mut game);
        assert_eq!(flow(&game), wet);
        assert_eq!(game.revision, 2);
        let (id, _) = game.join(None, false).unwrap();
        let (_, key) = game.snapshot(id, None);
        // A rejected edit must preserve the live flow and its queue.
        assert!(game
            .edit(
                2,
                vec![WorldAction::Terrain {
                    plot: [0, 1],
                    elevation: 19
                }]
            )
            .is_err());
        assert_eq!(flow(&game), wet);
        game.edit(
            2,
            cuts.into_iter()
                .map(|y| WorldAction::RestoreCell { x: 7, y, z: 9 })
                .collect(),
        )
        .unwrap();
        settle_water(&mut game);
        let (dry, _) = game.snapshot(id, Some(key));
        let dry: Value = serde_json::from_str(&dry).unwrap();
        assert_eq!(dry["revision"], 3);
        assert_eq!(dry["flow"], json!([]));
        assert!(game.store.reload().unwrap().mined.is_empty());
    }

    #[test]
    fn rising_water_rehomes_a_flooded_checkpoint_without_respawning_the_walker() {
        let mut game = riverside_game();
        game.edit(
            game.revision,
            vec![WorldAction::Terrain {
                plot: [0, 0],
                elevation: 18,
            }],
        )
        .unwrap();
        let (id, token) = game.join(None, false).unwrap();
        let original = game.guests[&id].owner.spawn();
        game.edit(
            game.revision,
            vec![WorldAction::MineCell {
                x: 7,
                y: 32766,
                z: 9,
            }],
        )
        .unwrap();
        settle_water(&mut game);
        assert!(game.world.flow_touches(original));
        let guest = &game.guests[&id];
        let dry = guest.owner.spawn();
        assert_ne!(dry, original);
        assert_eq!(guest.player.respawn_position(), dry);
        assert_eq!(guest.player.state().respawns, 0);
        assert_eq!(guest.player.state().position, original);
        Player::spawn(&*game.world, dry).unwrap();
        game.flush().unwrap();
        let saved = game.store.load(&token).unwrap().unwrap();
        assert_eq!(saved.spawn, dry);
        assert_eq!(saved.position, dry);
        game.play(id, Command::Respawn {}).unwrap();
        assert_eq!(game.guests[&id].player.state().position, dry);
    }

    #[test]
    fn racing_brick_requests_preserve_the_design_and_share_the_terrain_cooldown() {
        let mut game = game();
        let (a, _) = game.join(None, false).unwrap();
        let (b, _) = game.join(None, false).unwrap();
        let previous = game.snapshot(b, None).1;
        let feet = game.guests[&a].player.state().position;
        let t = game
            .world
            .mining_target(
                feet,
                [
                    feet[0],
                    feet[1] + frustum_world::camera::EYE_HEIGHT,
                    feet[2],
                ],
                [-7., -4.65, 0.2],
                feet,
            )
            .unwrap();
        let brick = t.brick.unwrap();
        let point = t.point.unwrap();
        let cmd = || {
            serde_json::from_value::<Command>(
                json!({"type":"mineBrick","brick":brick,"point":point}),
            )
            .unwrap()
        };
        let reply = game.play(a, cmd()).unwrap().unwrap();
        assert_eq!(reply, json!({"type":"mineAck","brick":brick,"revision":2}));
        assert!(game.play(b, cmd()).is_err());
        assert!(game
            .play(a, mine(7, 32766, 9))
            .unwrap_err()
            .contains("wait"));
        assert_eq!(game.revision, 2);
        assert_eq!(game.store.reload().unwrap(), *game.world.changes());
        let snapshot: Value = serde_json::from_str(&game.snapshot(b, Some(previous)).0).unwrap();
        assert_eq!(snapshot["changes"]["removed"], json!([brick]));
        assert!(Region {
            center: [40, 40],
            radius: 2
        }
        .changes(&game.world)
        .removed
        .is_empty());
        game.edit(
            2,
            vec![WorldAction::Regenerate {
                chunk: chunk_of([brick.x.div_euclid(8) as i32, brick.z.div_euclid(8) as i32]),
            }],
        )
        .unwrap();
        assert!(game.store.reload().unwrap().removed.is_empty());
    }

    #[test]
    fn players_racing_for_one_cell_get_one_commit_and_no_client_revision() {
        let mut game = mining_game();
        let (a, _) = game.join(None, false).unwrap();
        let (b, _) = game.join(None, false).unwrap();
        let previous = game.snapshot(b, None).1;
        let old = game.world.clone();
        let reply = game.play(a, mine(7, 32766, 9)).unwrap().unwrap();
        assert_eq!(
            reply,
            json!({"type":"mineAck","x":7,"y":32766,"z":9,"removedQuads":1,"revision":3})
        );
        assert_eq!(old.terrain_at([7, 9]).unwrap().top, 32767);
        assert_eq!(game.world.terrain_at([7, 9]).unwrap().top, 32766);
        assert!(game
            .play(b, mine(6, 32766, 9))
            .unwrap_err()
            .contains("empty"));
        assert!(game
            .play(a, mine(-1, 32766, 4))
            .unwrap_err()
            .contains("wait"));
        assert_eq!(game.revision, 3);
        assert_eq!(game.store.reload().unwrap(), *game.world.changes());
        let snapshot: Value = serde_json::from_str(&game.snapshot(b, Some(previous)).0).unwrap();
        assert_eq!(snapshot["revision"], 3);
        assert_eq!(snapshot["changes"]["mined"].as_array().unwrap().len(), 1);
        for _ in 0..MINE_TICKS {
            game.step();
        }
        assert_eq!(
            game.play(a, mine(-1, 32766, 4)).unwrap().unwrap()["revision"],
            4
        );
    }

    #[test]
    fn mining_rejects_spoofing_remote_views_invalid_targets_and_spawn_damage() {
        let mut game = mining_game();
        let (id, _) = game.join(None, false).unwrap();
        let before = game.world.changes().clone();
        for field in [
            "position",
            "playerId",
            "revision",
            "removedQuads",
            "restore",
        ] {
            let mut msg = json!({"type":"mine","x":4,"y":32766,"z":9});
            msg[field] = 1.into();
            assert!(serde_json::from_value::<Command>(msg).is_err());
        }
        assert!(
            serde_json::from_value::<Command>(json!({"type":"mine","x":0,"y":-1,"z":0})).is_err()
        );
        assert!(
            serde_json::from_value::<Command>(json!({"type":"restoreCell","x":0,"y":1,"z":0}))
                .is_err()
        );
        assert!(game.play(id + 1, mine(4, 32766, 9)).is_err());
        game.play(
            id,
            Command::View {
                chunk: Some([0, 0]),
                radius: 1,
            },
        )
        .unwrap();
        assert!(game
            .play(id, mine(4, 32766, 9))
            .unwrap_err()
            .contains("view"));
        game.play(
            id,
            Command::View {
                chunk: None,
                radius: 1,
            },
        )
        .unwrap();
        for (command, error) in [
            (mine(4, 32766, 4), "respawn"),
            (mine(4, 32763, 4), "obstructed"),
            (mine(4, 32767, 9), "empty"),
            (mine(17, 32766, 4), "reach"),
            (mine(4, 0, 9), "reach"),
            (mine(4, u32::MAX, 9), "sky"),
            (mine(i64::MAX, 32766, 9), "grid"),
        ] {
            assert!(
                game.play(id, command).unwrap_err().contains(error),
                "{error}"
            );
            for _ in 0..MINE_TICKS {
                game.step();
            }
        }
        assert_eq!(game.revision, 2);
        assert_eq!(game.world.changes(), &before);
        assert_eq!(game.store.reload().unwrap(), before);
    }

    #[test]
    fn player_mines_tree_support_without_moving_the_tree_after_reload() {
        let mut game = mining_game();
        game.edit(
            2,
            vec![WorldAction::Structure {
                plot: [-1, 0],
                template: "tall-pine".into(),
            }],
        )
        .unwrap();
        let (id, _) = game.join(None, false).unwrap();
        let before = game.world.plot([-1, 0]).unwrap();
        let reply = game.play(id, mine(-1, 32766, 4)).unwrap().unwrap();
        assert_eq!(reply["removedQuads"], 1);
        assert_eq!(game.revision, 4);
        game.admin(Operation::Reload {
            revision: 4,
            pack: None,
        })
        .unwrap();
        let after = game.world.plot([-1, 0]).unwrap();
        assert_eq!(after.surface.elevation, 18);
        assert_eq!(&after.parts[1..], &before.parts[1..]);
    }

    #[test]
    fn mining_a_walked_to_plot_repairs_the_checkpoint_and_allows_falling() {
        let mut game = mining_game();
        let (id, token) = game.join(None, false).unwrap();
        let spawn = game.guests[&id].owner.spawn();
        game.play(
            id,
            Command::Input {
                seq: 1,
                movement: [0., 1.],
                jump: false,
                sprint: false,
            },
        )
        .unwrap();
        for _ in 0..55 {
            game.step();
        }
        game.play(
            id,
            Command::Input {
                seq: 2,
                movement: [0., 0.],
                jump: false,
                sprint: false,
            },
        )
        .unwrap();
        game.flush().unwrap();
        let position = game.store.load(&token).unwrap().unwrap().position;
        assert!(position[2] > 10.);
        game.play(id, mine(4, 32766, 11)).unwrap();
        assert_eq!(game.store.load(&token).unwrap().unwrap().position, spawn);
        assert_eq!(game.guests[&id].owner.checkpoint().unwrap().position, spawn);
        for _ in 0..30 {
            game.step();
        }
        let landed = game.guests[&id].player.state();
        assert!(landed.grounded);
        assert!((landed.position[1] - position[1] + 1. / 3.).abs() < 1e-6);
    }

    #[test]
    fn failed_player_mining_rolls_back_sql_and_the_in_memory_mask() {
        let source = mining_game();
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("mine.db");
        let mut game = Game::open(
            &path,
            &source.bundled_pack,
            || Ok(source.world.changes().clone()),
            [4., 4.],
        )
        .unwrap();
        let (id, _) = game.join(None, false).unwrap();
        game.play(id, mine(4, 32766, 9)).unwrap();
        for _ in 0..MINE_TICKS {
            game.step();
        }
        let before = game.world.changes().clone();
        let db = rusqlite::Connection::open(&path).unwrap();
        db.execute_batch(
            "CREATE TRIGGER reject BEFORE UPDATE ON mining_sections
            BEGIN SELECT RAISE(ABORT,'private database error'); END;",
        )
        .unwrap();
        assert_eq!(
            game.play(id, mine(4, 32765, 11)).unwrap_err(),
            "Could not save mining edit"
        );
        assert_eq!(game.world.changes(), &before);
        assert_eq!(game.store.reload().unwrap(), before);
        assert_eq!(game.revision, 2);
        db.execute_batch("DROP TRIGGER reject").unwrap();
        for _ in 0..MINE_TICKS {
            game.step();
        }
        assert_eq!(
            game.play(id, mine(4, 32765, 11)).unwrap().unwrap()["removedQuads"],
            1
        );
        assert_eq!(game.revision, 3);
    }

    #[test]
    fn mining_only_batches_skip_base_and_clean_players_across_restart() {
        let source = game();
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("mines.db");
        let open = || {
            Game::open(
                &path,
                &source.bundled_pack,
                || Ok(source.world.changes().clone()),
                [4., 4.],
            )
            .unwrap()
        };
        let mut game = open();
        game.join(None, false).unwrap();
        let db = rusqlite::Connection::open(&path).unwrap();
        db.execute_batch(
            "CREATE TRIGGER reject_base BEFORE UPDATE ON world
            BEGIN SELECT RAISE(ABORT,'rewrote base'); END;
            CREATE TRIGGER reject_player BEFORE INSERT ON players
            BEGIN SELECT RAISE(ABORT,'rewrote clean checkpoint'); END;",
        )
        .unwrap();
        let mine = |x, y| WorldAction::MineCell { x, y, z: 0 };
        game.edit(1, vec![mine(-1, 95), mine(0, 95), mine(0, 96)])
            .unwrap();
        game.edit(2, vec![mine(0, 100), mine(0, 104), mine(0, 104)])
            .unwrap();
        let revisions = || {
            db.prepare("SELECT revision FROM mining_sections ORDER BY chunk_x,section_y")
                .unwrap()
                .query_map([], |r| r.get::<_, u64>(0))
                .unwrap()
                .collect::<Result<Vec<_>, _>>()
                .unwrap()
        };
        assert_eq!(revisions(), [1, 1, 2]);
        drop(game);
        let mut game = open();
        assert_eq!(game.revision, 3);
        assert!(game.world.is_mined(-1, 95, 0).unwrap());
        assert!(game.world.is_mined(0, 107, 0).unwrap());
        db.execute_batch("DROP TRIGGER reject_base").unwrap();
        game.edit(
            3,
            vec![mine(0, 196), WorldAction::Regenerate { chunk: [0, 0] }],
        )
        .unwrap();
        assert_eq!(revisions(), [1]);
        assert_eq!(game.store.reload().unwrap(), *game.world.changes());
        game.edit(4, vec![WorldAction::RestoreCell { x: -1, y: 95, z: 0 }])
            .unwrap();
        assert!(revisions().is_empty());
        drop(game);
        assert!(open().world.changes().mined.is_empty());
    }

    #[test]
    fn mining_survives_reload_and_streams_only_local_sections() {
        let mut game = game();
        game.edit(
            1,
            vec![
                WorldAction::Terrain {
                    plot: [0, 1],
                    elevation: 19,
                },
                WorldAction::MineCell {
                    x: 0,
                    y: 32766,
                    z: 8,
                },
                WorldAction::MineCell { x: 0, y: 100, z: 8 },
            ],
        )
        .unwrap();
        game.admin(Operation::Reload {
            revision: 2,
            pack: None,
        })
        .unwrap();
        assert_eq!(game.world.terrain_at([0, 8]).unwrap().top, 32766);
        assert!(game.world.is_mined(7, 103, 15).unwrap());
        let local = Region {
            center: [0, 0],
            radius: 0,
        };
        assert_eq!(local.changes(&game.world).mined.len(), 2);
        let remote = Region {
            center: [1, 0],
            radius: 0,
        };
        assert!(remote.changes(&game.world).mined.is_empty());
        game.edit(
            game.revision,
            vec![WorldAction::RestoreCell {
                x: 7,
                y: 32766,
                z: 8,
            }],
        )
        .unwrap();
        assert_eq!(game.world.terrain_at([0, 8]).unwrap().top, 32767);
        assert!(game.world.is_mined(0, 100, 8).unwrap());
    }

    #[test]
    fn section_edit_persists_and_a_failed_batch_preserves_the_revision() {
        let mut game = game();
        let cut = WorldAction::Section(frustum_world::SectionEdit {
            chunk: [0, 0],
            section: 300,
            min: [0, 0, 8],
            max: [16, 18, 16],
            fill: frustum_world::TerrainFill::Air,
        });
        let mut edits = vec![];
        for x in 0..2 {
            edits.push(WorldAction::Terrain {
                plot: [x, 1],
                elevation: 20,
            });
        }
        edits.push(cut);
        game.edit(1, edits).unwrap();
        assert_eq!(game.revision, 2);
        let saved = game.world.changes().clone();
        let blocked = WorldAction::Section(frustum_world::SectionEdit {
            chunk: [0, 0],
            section: 300,
            min: [0, 0, 0],
            max: [8, 18, 8],
            fill: frustum_world::TerrainFill::Air,
        });
        assert!(game.edit(2, vec![blocked]).is_err());
        assert_eq!(game.revision, 2);
        assert_eq!(game.world.changes(), &saved);
        game.admin(Operation::Reload {
            revision: 2,
            pack: None,
        })
        .unwrap();
        for x in [0, 8] {
            let terrain = game.world.terrain_at([x, 8]).unwrap();
            assert_eq!(terrain.clearance(28800), Some((28800, Some(28818))));
        }
    }

    #[test]
    fn edits_protect_live_spawns_and_keep_browser_checkpoints_in_order() {
        let mut game = game();
        let (first, a) = game.join(None, false).unwrap();
        let controller = [5; 16];
        game.join_live(controller).unwrap();
        let (guest, player) = game.controlled_guest(controller).unwrap();
        let [x, _, z] = player.owner.spawn();
        let plot = [x, z].map(|n| (n / f64::from(frustum_world::PLOT_STUDS)).floor() as i32);
        let (last, b) = game.join(None, false).unwrap();
        let raise = |plot| {
            vec![WorldAction::Terrain {
                plot,
                elevation: 40,
            }]
        };
        assert!(game.edit(1, raise(plot)).is_err());
        game.edit(1, raise([100, 100])).unwrap();
        assert_eq!(game.guests[&first].owner.checkpoint().unwrap().token, a);
        assert_eq!(game.guests[&last].owner.checkpoint().unwrap().token, b);
        assert_eq!(game.controlled_guest(controller).unwrap().0, guest);
    }

    #[test]
    fn a_remote_anchor_or_edit_can_change_the_visible_end_of_an_arch() {
        let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../content");
        let bytes = Registry::load(path).unwrap().compile().unwrap();
        let pack = || Pack::from_bytes(&bytes).unwrap();
        let mut world = World::new(80, pack()).unwrap();
        let view = Region {
            center: [-1, 3],
            radius: 0,
        };
        let anchor = [-10, 23];
        let tip = [-8, 24];
        assert!(world.scenery_at(tip).is_some());
        world.edit_terrain(anchor, 60).unwrap();
        let hidden = World::restore(view.changes(&world), pack()).unwrap();
        assert!(hidden.scenery_at(tip).is_none());
        world.place_structure(anchor, "glacier-arch").unwrap();
        let shown = World::restore(view.changes(&world), pack()).unwrap();
        assert_eq!(shown.scenery_at(tip).unwrap().plot, anchor);
        assert_eq!(shown.plot(tip).unwrap(), world.plot(tip).unwrap());
        assert_eq!(shown.sample(tip).elevation, 60);
    }

    #[test]
    fn an_edit_outside_the_streamed_region_suppresses_the_entire_building() {
        let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../content");
        let bytes = Registry::load(path).unwrap().compile().unwrap();
        let pack = || Pack::from_bytes(&bytes).unwrap();
        let mut world = World::new(80, pack()).unwrap();
        let visible = [-48, 42];
        let outside = [-49, 42];
        let view = Region {
            center: chunk_of(visible),
            radius: 0,
        };
        assert!(!view.contains(chunk_of(outside)));
        let building = world.building_at(visible).unwrap();
        assert_eq!(world.building_at(outside), Some(building.clone()));
        world.set_door(&building.id, false).unwrap();
        let restored = World::restore(view.changes(&world), pack()).unwrap();
        assert!(!restored.building_at(visible).unwrap().plan.open);
        world.set_door(&building.id, true).unwrap();
        world.edit_terrain(outside, 20).unwrap();
        let hidden = World::restore(view.changes(&world), pack()).unwrap();
        assert!(hidden.building_at(visible).is_none());
        assert_eq!(hidden.plot(visible).unwrap(), world.plot(visible).unwrap());
    }

    fn wide_building_pack(choice: Value) -> Vec<u8> {
        let assets: Vec<frustum_content::Asset> = serde_json::from_value(json!([
            {"kind":"biome","id":"plain","version":1,"ground":"0x1730000159D3B4E7",
             "temperature":[-50,50],"moisture":[0,100],"density":0,
             "world":{"roughness":0,"elevationOffset":12},
             "buildingChance":100,"buildings":[choice]},
            {"kind":"biome","id":"sea","version":1,"ground":"0x17300000C8F3B4E7",
             "temperature":[-50,50],"moisture":[0,100],"density":0,
             "world":{"water":{"beachBiome":"plain","reclaimedLand":"plain",
                 "terrain":{"oceans":false,"lakes":false,"riverWidth":0}}}},
            {"kind":"template","id":"hall","version":1,
             "placement":{"blendRadius":3,"maxElevationDifference":48},
             "parts":[
                {"key":"west","brickId":"0x1730000159D3B4E7","at":[0,0,0]},
                {"key":"east","brickId":"0x1730000159D3B4E7","at":[88,0,0]}
             ]}
        ]))
        .unwrap();
        Registry::new(assets).unwrap().compile().unwrap()
    }

    #[test]
    fn an_edit_at_the_far_end_of_a_repeating_building_hides_its_visible_blend() {
        let bytes = wide_building_pack(json!({"template":"hall","weight":1}));
        let pack = || Pack::from_bytes(&bytes).unwrap();
        let mut world = World::new(80, pack()).unwrap();
        let building = (24..48)
            .find_map(|z| (24..48).find_map(|x| world.building_at([x, z])))
            .unwrap();
        let size = world.building_size(&building.id).unwrap();
        let long = usize::from(size[1] > size[0]);
        let mut far = building.plot;
        far[long] += size[long] - 1;
        let mut blend = building.plot;
        blend[long] -= 3;
        let view = Region {
            center: chunk_of(blend),
            radius: 0,
        };
        assert!(!view.contains(chunk_of(far)));
        world.edit_terrain(far, 32).unwrap();
        world.edit_terrain([0, 0], 24).unwrap();
        let changes = view.changes(&world);
        assert_eq!(changes.edits.len(), 1);
        assert_eq!(changes.edits[0].plot, far);
        let hidden = World::restore(changes, pack()).unwrap();
        assert!(hidden.building_at(building.plot).is_none());
        assert_eq!(hidden.plot(blend).unwrap(), world.plot(blend).unwrap());
    }

    #[test]
    fn only_one_distant_change_is_needed_to_suppress_an_explorer_destination() {
        let bytes = wide_building_pack(json!({"template":"hall","maxInstances":1}));
        let pack = || Pack::from_bytes(&bytes).unwrap();
        let mut world = World::new(80, pack()).unwrap();
        let (plot, size) = world.surveyed_buildings().next().unwrap();
        let view = Region {
            center: [0; 2],
            radius: 0,
        };
        assert!(!view.contains(chunk_of(plot)));
        world.edit_terrain([plot[0] - 1, plot[1]], 24).unwrap();
        assert_eq!(world.building_destinations().len(), 1);
        assert!(view.changes(&world).edits.is_empty());
        world.edit_terrain(plot, 30).unwrap();
        world
            .edit_terrain([plot[0] + size[0] - 1, plot[1]], 32)
            .unwrap();
        let changes = view.changes(&world);
        assert_eq!(changes.edits.len(), 1);
        assert_eq!(changes.edits[0].plot, plot);
        let hidden = World::restore(changes, pack()).unwrap();
        assert!(hidden.building_destinations().is_empty());
    }

    #[test]
    fn walking_streams_distant_edits_but_only_nearby_players() {
        use frustum_world::{Structure, PLOTS, PLOT_STUDS};

        let mut game = game();
        let (id, _) = game.join(None, false).unwrap();
        let nearby = json!(game.world.changes());
        assert_eq!(WALK_EDIT_RADIUS, 8);
        let end = (WALK_EDIT_RADIUS + 1) * PLOTS;
        let world = Arc::make_mut(&mut game.world);
        world.edit_terrain([end - 1, 0], 40).unwrap();
        world.edit_terrain([end, 0], 41).unwrap();
        // The western house starts outside the window but crosses into it.
        // Its eastern counterpart lies completely outside.
        for (name, x) in [("west", -WALK_EDIT_RADIUS * PLOTS - 1), ("east", end)] {
            world
                .place_building(Structure {
                    template: None,
                    id: name.into(),
                    plot: [x, 2],
                    elevation: 22,
                    plan: Default::default(),
                })
                .unwrap();
        }
        game.spawn = [f64::from((end - 1) * PLOT_STUDS) + 4., 4.];
        let (other, _) = game.join(None, false).unwrap();
        assert_eq!(game.guests[&other].chunk(), [WALK_EDIT_RADIUS, 0]);

        let (message, key) = game.snapshot(id, None);
        let start: Value = serde_json::from_str(&message).unwrap();
        assert_eq!(start["radius"], 2);
        assert_eq!(start["online"], 2);
        assert_eq!(start["players"].as_array().unwrap().len(), 1);
        let changes: Changes = serde_json::from_value(start["changes"].clone()).unwrap();
        assert!(changes.edits.iter().any(|e| e.plot == [end - 1, 0]));
        assert!(!changes.edits.iter().any(|e| e.plot == [end, 0]));
        assert_eq!(changes.buildings.len(), 1);
        assert_eq!(changes.buildings[0].id, "west");

        // The wire center and player radius stay the same in both modes.
        let mut previous = key;
        for chunk in [Some([0, 0]), None] {
            game.play(id, Command::View { chunk, radius: 2 }).unwrap();
            let (message, next) = game.snapshot(id, Some(previous));
            let view: Value = serde_json::from_str(&message).unwrap();
            assert_eq!(view["center"], start["center"]);
            assert_eq!(view["radius"], start["radius"]);
            assert_eq!(view["players"], start["players"]);
            if chunk.is_some() {
                assert_eq!(view["changes"], nearby);
            } else {
                assert_eq!(view["changes"], start["changes"]);
            }
            previous = next;
        }
    }

    #[test]
    fn surface_damage_is_authoritative_and_only_saves_safe_checkpoints() {
        let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../content");
        let bytes = Registry::load(path).unwrap().compile().unwrap();
        let world = World::new(17427, Pack::from_bytes(&bytes).unwrap()).unwrap();
        let mut game = Game::open(
            Path::new(":memory:"),
            &bytes,
            || Ok(world.changes().clone()),
            [92., -60.],
        )
        .unwrap();
        let (id, _) = game.join(None, false).unwrap();
        let start = game.guests[&id].player.state();
        game.play(
            id,
            Command::Input {
                seq: 1,
                movement: [0., -1.],
                sprint: true,
                jump: false,
            },
        )
        .unwrap();
        for _ in 0..35 {
            game.step();
        }
        let guest = &game.guests[&id];
        let hot = guest.player.state();
        assert!(hot.damage_per_second == 60 && hot.health < 100, "{hot:?}");
        let dry = guest.owner.checkpoint().unwrap().position;
        assert!(Player::spawn(&world, dry).is_ok());
        game.play(
            id,
            Command::Input {
                seq: 2,
                movement: [0., 0.],
                sprint: false,
                jump: false,
            },
        )
        .unwrap();
        for _ in 0..hot.health {
            game.step();
        }
        let safe = game.guests[&id].player.state();
        assert_eq!(safe.position, start.position);
        assert_eq!(
            (safe.respawns, safe.health, safe.damage_per_second),
            (1, 100, 0)
        );
    }

    #[test]
    fn diving_does_not_replace_the_last_dry_checkpoint() {
        let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../content");
        let bytes = Registry::load(path).unwrap().compile().unwrap();
        // The reef south of this spawn belongs to the original seed 42 map.
        let world = World::new_with_version(42, Pack::from_bytes(&bytes).unwrap(), 1).unwrap();
        let mut game = Game::open(
            Path::new(":memory:"),
            &bytes,
            || Ok(world.changes().clone()),
            [28., -60.],
        )
        .unwrap();
        let (id, token) = game.join(None, false).unwrap();
        for (movement, sprint, ticks) in [([0., 1.], false, 375), ([0., 0.], true, 120)] {
            for tick in 0..ticks {
                if tick % 30 == 0 {
                    game.play(
                        id,
                        Command::Input {
                            seq: 0,
                            movement,
                            sprint,
                            jump: false,
                        },
                    )
                    .unwrap();
                }
                game.step();
            }
        }
        let diver = &game.guests[&id];
        let state = diver.player.state();
        assert!(state.grounded && state.position[1] < -4.65, "{state:?}");
        assert_eq!(state.respawns, 0);
        let dry = diver.owner.checkpoint().unwrap().position;
        assert!(dry[1] > 0.);
        game.leave(id);
        let (next, _) = game.join(Some(token), true).unwrap();
        assert_eq!(game.guests[&next].player.state().position, dry);
    }

    #[test]
    fn crossing_zero_moves_the_stream_and_preserves_a_far_edit() {
        let mut game = game();
        let (id, _) = game.join(None, false).unwrap();
        let far = [i32::MIN, i32::MAX];
        game.edit(
            1,
            vec![WorldAction::Terrain {
                plot: far,
                elevation: 40,
            }],
        )
        .unwrap();
        let (start, region) = game.snapshot(id, None);
        assert_eq!(region.edits.center, [0, 0]);
        assert!(!start.contains(&i32::MIN.to_string()));
        game.play(
            id,
            Command::Input {
                seq: 0,
                movement: [-1., 0.],
                jump: false,
                sprint: true,
            },
        )
        .unwrap();
        for _ in 0..40 {
            game.step();
        }
        let (moved, next) = game.snapshot(id, Some(region));
        assert_eq!(next.edits.center, [-1, 0]);
        assert!(moved.contains("changes"));
        game.play(
            id,
            Command::View {
                chunk: Some(chunk_of(far)),
                radius: 2,
            },
        )
        .unwrap();
        let (view, _) = game.snapshot(id, Some(next));
        let snapshot: Value = serde_json::from_str(&view).unwrap();
        assert_eq!(
            snapshot["changes"]["edits"],
            json!([{"plot":far,"elevation":40}])
        );
        assert_eq!(game.guests[&id].chunk(), [-1, 0]);
    }

    #[test]
    fn reload_reads_the_save_and_refreshes_even_if_a_frame_was_skipped() {
        let mut game = game();
        let (id, token) = game.join(None, false).unwrap();
        let (_, before) = game.snapshot(id, None);
        let saved = game.world.changes().clone();
        // Simulate an in-memory difference to distinguish reloading from
        // simply sending another snapshot of the current simulation.
        Arc::make_mut(&mut game.world)
            .edit_terrain([9, 9], 40)
            .unwrap();
        assert_ne!(game.world.changes(), &saved);
        game.admin(Operation::Reload {
            revision: 1,
            pack: None,
        })
        .unwrap();
        assert_eq!(game.world.changes(), &saved);
        assert_eq!(game.guests[&id].owner.checkpoint().unwrap().token, token);
        game.edit(
            2,
            vec![WorldAction::Terrain {
                plot: [10, 10],
                elevation: 45,
            }],
        )
        .unwrap();
        let (message, after) = game.snapshot(id, Some(before));
        let snapshot: Value = serde_json::from_str(&message).unwrap();
        assert_eq!(snapshot["revision"], 3);
        assert_eq!(snapshot.get("contentPack"), Some(&Value::Null));
        assert!(snapshot.get("changes").is_some());
        let (message, _) = game.snapshot(id, Some(after));
        let snapshot: Value = serde_json::from_str(&message).unwrap();
        assert!(snapshot.get("contentPack").is_none());
    }

    #[test]
    fn failed_switch_preserves_players_camera_checkpoints_and_revision() {
        let mut game = game();
        let (id, token) = game.join(None, false).unwrap();
        game.play(
            id,
            Command::View {
                chunk: Some([-12, 14]),
                radius: 3,
            },
        )
        .unwrap();
        let before = game.snapshot(id, None).0;
        let saved = game.store.reload().unwrap();
        for pack in ["!".to_string(), STANDARD.encode(b"broken pack")] {
            assert!(game
                .admin(Operation::Reset {
                    revision: 1,
                    seed: 33,
                    pack: Some(pack)
                })
                .is_err());
            assert_eq!(game.snapshot(id, None).0, before);
            assert_eq!(game.store.reload().unwrap(), saved);
            assert!(game.store.load(&token).unwrap().is_some());
        }
    }

    #[test]
    fn duplicate_tab_is_independent_and_reconnect_waits_for_release() {
        let mut game = game();
        let (id, token) = game.join(None, false).unwrap();
        let (_, other) = game.join(Some(token.clone()), false).unwrap();
        assert_ne!(other, token);
        assert!(game.join(Some(token.clone()), true).is_err());
        game.leave(id);
        assert_eq!(game.join(Some(token.clone()), true).unwrap().1, token);
    }
}
