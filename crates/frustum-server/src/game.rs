//! Single owner of the simulation, edit revision and database. No client clocks
//! or positions are used to advance a player.
use crate::store::{Checkpoint, Store};
use base64::{engine::general_purpose::STANDARD, Engine};
use frustum_content::Pack;
use frustum_world::live::{Edit, Inspect, Operation};
use frustum_world::{chunk_of, origin, Changes, Input, Player, State, World, WorldAction, STUDS};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::{collections::BTreeMap, path::Path};

const CAPACITY: usize = 32;

#[derive(Deserialize)]
#[serde(tag = "type", rename_all = "camelCase", deny_unknown_fields)]
pub enum Command {
    Join {
        token: Option<String>,
        #[serde(default)]
        reconnect: bool,
    },
    Input {
        movement: [f64; 2],
        jump: bool,
        sprint: bool,
    },
    Door {
        revision: u64,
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
    checkpoint: Checkpoint,
    yaw: f64,
    input: Input,
    jump_pending: bool,
    last_input: u64,
    door_ready: u64,
    view: Option<Region>,
    dirty: bool,
}

impl Guest {
    fn new(player: Player, checkpoint: Checkpoint, tick: u64) -> Self {
        Self {
            player,
            checkpoint,
            yaw: 0.,
            input: Input::default(),
            jump_pending: false,
            last_input: tick,
            door_ready: tick,
            view: None,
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

    fn chunk(&self) -> [i32; 2] {
        let [x, _, z] = self.player.state().position;
        [x, z].map(|n| (n / f64::from(STUDS)).floor() as i32)
    }

    fn step(&mut self, world: &World, tick: u64) {
        if tick - self.last_input >= 60 {
            self.input = Input::default();
        }
        let mut input = self.input;
        input.jump |= std::mem::take(&mut self.jump_pending);
        self.player.step(world, input);
        let state = self.player.state();
        let [vx, _, vz] = state.velocity;
        if vx.hypot(vz) > 0.01 {
            self.yaw = (-vx).atan2(-vz);
        }
        if state.grounded
            && state.position != self.checkpoint.position
            && Player::spawn(world, state.position).is_ok()
        {
            self.checkpoint.position = state.position;
            self.dirty = true;
        }
    }
}

#[derive(Clone, Copy, PartialEq)]
pub struct Region {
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
        let mut changes = world.changes().clone();
        changes.edits.retain(|e| self.contains(chunk_of(e.plot)));
        changes.buildings.retain(|b| {
            let size = world.building_size(&b.id).expect("validated lot");
            let first = chunk_of(b.plot);
            let last = chunk_of(std::array::from_fn(|i| b.plot[i] + (size[i] - 1)));
            (0..2).all(|i| {
                first[i] <= self.center[i] + self.radius && last[i] >= self.center[i] - self.radius
            })
        });
        changes
    }
}

enum WorldSource {
    Saved,
    Imported(Changes),
    Pristine(u32),
}

pub struct Game {
    world: World,
    bundled_pack: Vec<u8>,
    // Sent once per connection or world change. None selects the bundled pack.
    content_pack: Option<String>,
    last_switch: u64,
    store: Store,
    spawn: [f64; 2],
    tick: u64,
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
        let (store, changes, revision) = Store::open_or_create(db, initial)?;
        let saved_pack = store.saved_pack()?;
        let pack = Pack::from_bytes(saved_pack.as_deref().unwrap_or(bundled_pack))?;
        let world = World::restore(changes, pack)?;
        world.spawn_player(spawn)?;
        Ok(Self {
            world,
            bundled_pack: bundled_pack.to_vec(),
            content_pack: saved_pack.map(|bytes| STANDARD.encode(bytes)),
            last_switch: revision,
            store,
            spawn,
            tick: 0,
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
        let saved = match token {
            Some(t) if !self.guests.values().any(|g| g.checkpoint.token == t) => {
                self.store.load(&t)?
            }
            Some(_) if reconnect => return Err("Waiting for the previous connection".into()),
            _ => None,
        };
        let resumed = saved.as_ref().and_then(|c| {
            Player::resume(&self.world, c.spawn, c.position)
                .or_else(|_| Player::spawn(&self.world, c.spawn))
                .ok()
                .map(|p| (p, c.spawn))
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
        let id = self.next_id;
        self.next_id = id.checked_add(1).ok_or("Player IDs exhausted")?;
        self.guests
            .insert(id, Guest::new(player, checkpoint, self.tick));
        Ok((id, token))
    }

    pub fn leave(&mut self, id: u32) {
        if let Some(guest) = self.guests.remove(&id) {
            if guest.dirty {
                self.pending.push(guest.checkpoint);
                if let Err(e) = self.flush() {
                    eprintln!("Saving player {id} failed. Will retry. {e}");
                }
            }
        }
    }

    pub fn flush(&mut self) -> Result<(), String> {
        let dirty: Vec<_> = self
            .guests
            .values()
            .filter(|g| g.dirty)
            .map(|g| g.checkpoint.clone())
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
        self.tick += 1;
        for g in self.guests.values_mut() {
            g.step(&self.world, self.tick);
        }
        if self.tick.is_multiple_of(120) {
            if let Err(e) = self.flush() {
                eprintln!("Checkpoint failed. {e}");
            }
        }
        self.tick
    }

    pub fn play(&mut self, id: u32, cmd: Command) -> Result<(), String> {
        let guest = self.guests.get_mut(&id).ok_or("Unknown player")?;
        match cmd {
            Command::Join { .. } => return Err("Already connected".into()),
            Command::Input {
                movement,
                jump,
                sprint,
            } => {
                if movement.iter().any(|n| !(-1.0..=1.0).contains(n)) {
                    return Err("Input axes must be between -1 and 1".into());
                }
                guest.jump_pending |= jump && !guest.input.jump;
                guest.input = Input {
                    movement,
                    jump,
                    sprint,
                };
                guest.last_input = self.tick;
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
                guest.checkpoint.position = guest.checkpoint.spawn;
                guest.dirty = true;
            }
            Command::Door { revision } => {
                let b = self
                    .world
                    .nearby_door(guest.player.state().position)
                    .ok_or("Move closer to a door")?;
                if self.tick < guest.door_ready {
                    return Err("Please wait before using the door again".into());
                }
                guest.door_ready = self.tick + 12;
                let action = WorldAction::Door {
                    id: b.id.clone(),
                    open: !b.plan.open,
                };
                self.edit(revision, vec![action])?;
            }
        }
        Ok(())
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
        let mut candidate = self.world.clone();
        for edit in edits {
            edit.apply(&mut candidate)?;
        }
        candidate.spawn_player(self.spawn)?;
        let mut players = Vec::new();
        for g in self.guests.values() {
            if !g.player.has_clearance(&candidate)
                || Player::spawn(&candidate, g.checkpoint.spawn).is_err()
            {
                return Err("Edit would block a player or their respawn point".into());
            }
            let mut checkpoint = g.checkpoint.clone();
            if Player::spawn(&candidate, checkpoint.position).is_err() {
                checkpoint.position = checkpoint.spawn;
            }
            players.push(checkpoint);
        }
        self.store.save(next, Some(candidate.changes()), &players)?;
        for (g, checkpoint) in self.guests.values_mut().zip(players) {
            g.checkpoint = checkpoint;
            g.dirty = false;
        }
        self.world = candidate;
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
            WorldSource::Pristine(seed) => World::new(seed, pack)?,
        };
        // Validate the default spawn even when no one is connected. Stage
        // all player state before committing so failures leave everyone in place.
        world.spawn_player(self.spawn)?;
        let mut guests = BTreeMap::new();
        let mut checkpoints = Vec::with_capacity(self.guests.len());
        for (&id, old) in &self.guests {
            let player = Self::spawn_guest(&world, self.spawn, &guests)?;
            let position = player.state().position;
            let checkpoint = Checkpoint {
                token: old.checkpoint.token.clone(),
                spawn: position,
                position,
            };
            guests.insert(id, Guest::new(player, checkpoint.clone(), self.tick));
            checkpoints.push(checkpoint);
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
        self.world = world;
        self.content_pack = override_bytes.map(|bytes| STANDARD.encode(bytes));
        self.revision = next;
        self.last_switch = next;
        Ok(())
    }

    pub fn admin(&mut self, op: Operation) -> Result<Value, String> {
        let mut result = json!({});
        match op {
            Operation::Inspect(Inspect {
                chunk,
                include_changes,
            }) => {
                if let Some(coord) = chunk {
                    let chunk = self.world.chunk(coord)?;
                    result["chunk"] =
                        json!({"coord":coord,"plots":chunk.plots,"brickCount":chunk.parts.len()});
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
        result["contentChecksum"] = json!(self.world.pack().checksum());
        result["buildingCount"] = json!(self.world.changes().buildings.len());
        result["editCount"] = json!(self.world.changes().edits.len());
        result["players"] = json!(self
            .guests
            .iter()
            .map(|(&id, g)| g.avatar(id))
            .collect::<Vec<_>>());
        Ok(result)
    }

    pub fn snapshot(&self, id: u32, previous: Option<(u64, Region)>) -> (String, (u64, Region)) {
        let g = &self.guests[&id];
        let region = g.view.unwrap_or(Region {
            center: g.chunk(),
            radius: 2,
        });
        let key = (self.revision, region);
        let players: Vec<_> = self
            .guests
            .iter()
            .filter(|(other, p)| **other == id || region.contains(p.chunk()))
            .map(|(&id, p)| p.avatar(id))
            .collect();
        let mut result = json!({"type":"snapshot","tick":self.tick,"online":self.guests.len(),
            "revision":self.revision,"center":region.center,"radius":region.radius,"players":players});
        if previous != Some(key) {
            result["changes"] = json!(region.changes(&self.world));
            // A slow socket can skip the switch frame and see a later edit.
            if previous.is_none_or(|(revision, _)| revision < self.last_switch) {
                result["contentPack"] = json!(self.content_pack);
            }
        }
        (result.to_string(), key)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use frustum_content::{Pack, Registry};
    use frustum_world::Paving;

    fn game() -> Game {
        let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples/world/content");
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
        assert_eq!(region.1.center, [0, 0]);
        assert!(!start.contains(&i32::MIN.to_string()));
        game.play(
            id,
            Command::Input {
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
        assert_eq!(next.1.center, [-1, 0]);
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
        game.world.edit_terrain([9, 9], 40).unwrap();
        assert_ne!(game.world.changes(), &saved);
        game.admin(Operation::Reload {
            revision: 1,
            pack: None,
        })
        .unwrap();
        assert_eq!(game.world.changes(), &saved);
        assert_eq!(game.guests[&id].checkpoint.token, token);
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
