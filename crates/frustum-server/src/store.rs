//! One authoritative world and private reconnect checkpoints. A world edit and
//! the affected players are written in one SQLite transaction.
use frustum_world::{
    supports_generator, Changes, WorldScales, MAX_BUILDINGS, MAX_EDITS, PLOT_STUDS,
};
use rusqlite::{params, Connection, OpenFlags, OptionalExtension, TransactionBehavior};
use std::{collections::HashSet, fs::OpenOptions, io::ErrorKind, path::Path, time::Duration};

const APP_ID: i32 = i32::from_be_bytes(*b"FRUS");
const LOAD_PLAYER: &str = "SELECT x,y,z,sx,sy,sz FROM players WHERE token=?1";

pub(super) struct Store {
    db: Connection,
    revision: u64,
    world: (u32, u32, u32, WorldScales),
}

struct Replacement<'a> {
    pack: Option<&'a [u8]>,
    clear_offline: bool,
}

const STALE: &str = "Saved world changed since this server loaded it";

// Never serialize or log a checkpoint with the public player state.
#[derive(Clone)]
pub(super) struct Checkpoint {
    pub token: String,
    pub position: [f64; 3],
    pub spawn: [f64; 3],
}

fn valid_token(token: &str) -> bool {
    token.len() == 64 && token.bytes().all(|c| c.is_ascii_hexdigit())
}

impl Checkpoint {
    fn valid(&self) -> bool {
        const EDGE: f64 = -(i32::MIN as f64) * PLOT_STUDS as f64;
        valid_token(&self.token)
            && [self.position, self.spawn]
                .into_iter()
                .flatten()
                .all(|v| (-EDGE..EDGE).contains(&v))
    }
}

fn db_error(e: rusqlite::Error) -> String {
    format!("Game database error: {e}")
}

fn connect(path: &Path) -> Result<Connection, String> {
    if path == Path::new(":memory:") {
        return Connection::open_in_memory().map_err(db_error);
    }
    // The database holds private reconnect tokens. Set permissions at creation
    // and don't let SQLite recreate the file with broader access if it vanishes.
    let mut opts = OpenOptions::new();
    opts.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        opts.mode(0o600);
    }
    if let Err(e) = opts.open(path) {
        if e.kind() != ErrorKind::AlreadyExists {
            return Err(format!("Cannot create game database: {e}"));
        }
    }
    Connection::open_with_flags(
        path,
        OpenFlags::SQLITE_OPEN_READ_WRITE | OpenFlags::SQLITE_OPEN_NO_MUTEX,
    )
    .map_err(db_error)
}

fn identity(c: &Changes) -> (u32, u32, u32, WorldScales) {
    (c.seed, c.generator_version, c.content_checksum, c.scales)
}

fn read_world(db: &Connection) -> Result<(Changes, u64), String> {
    let (data, revision): (String, u64) = db
        .query_row(
            "SELECT data, revision FROM world WHERE id=1 AND revision>0",
            [],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .map_err(db_error)?;
    let saved = serde_json::from_str(&data).map_err(|e| format!("Invalid saved world: {e}"))?;
    Ok((saved, revision))
}

// The server supplies World::changes(). Pack-dependent checks belong to
// World::restore when opening a save.
fn encode(c: &Changes) -> Result<String, String> {
    if !supports_generator(c.generator_version)
        || c.edits.len() > MAX_EDITS
        || c.buildings.len() > MAX_BUILDINGS
    {
        return Err("Invalid world save".into());
    }
    serde_json::to_string(c).map_err(|e| e.to_string())
}

impl Store {
    #[cfg(test)]
    fn open(path: &Path, initial: &Changes) -> Result<(Self, Changes, u64), String> {
        Self::open_or_create(path, || Ok(initial.clone()))
    }

    /// Only a new, empty database consumes the supplied initial world.
    pub(super) fn open_or_create(
        path: &Path,
        initial: impl FnOnce() -> Result<Changes, String>,
    ) -> Result<(Self, Changes, u64), String> {
        let mut db = connect(path)?;
        db.busy_timeout(Duration::from_millis(150))
            .map_err(db_error)?;
        let tx = db
            .transaction_with_behavior(TransactionBehavior::Immediate)
            .map_err(db_error)?;
        let (app, version): (i32, i32) = tx.query_row(
            "SELECT application_id, user_version FROM pragma_application_id, pragma_user_version",
            [], |r| Ok((r.get(0)?, r.get(1)?)),
        ).map_err(db_error)?;
        let (changes, revision) = match (app, version) {
            (0, 0) => {
                let occupied: bool = tx
                    .query_row("SELECT EXISTS(SELECT 1 FROM sqlite_schema)", [], |r| {
                        r.get(0)
                    })
                    .map_err(db_error)?;
                if occupied {
                    return Err("Refusing to initialize a nonempty database".into());
                }
                let initial = initial()?;
                let data = encode(&initial)?;
                tx.pragma_update(None, "application_id", APP_ID)
                    .map_err(db_error)?;
                tx.execute_batch(
                    "PRAGMA user_version=1;
                     CREATE TABLE world (
                        id INTEGER PRIMARY KEY CHECK(id=1),
                        revision INTEGER NOT NULL CHECK(revision>0),
                        data TEXT NOT NULL
                     ) STRICT;
                     CREATE TABLE players (
                        token TEXT PRIMARY KEY CHECK(length(token)=64),
                        x REAL NOT NULL, y REAL NOT NULL, z REAL NOT NULL,
                        sx REAL NOT NULL, sy REAL NOT NULL, sz REAL NOT NULL
                     ) STRICT, WITHOUT ROWID;",
                )
                .map_err(db_error)?;
                tx.execute("INSERT INTO world VALUES (1,1,?1)", [data])
                    .map_err(db_error)?;
                (initial, 1)
            }
            (APP_ID, 1) => read_world(&tx)?,
            _ => return Err("Unrecognized game database or unsupported schema version".into()),
        };
        // Check the checkpoint schema before allowing any world updates.
        tx.prepare_cached(LOAD_PLAYER).map_err(db_error)?;
        // Early databases use the bundled pack. Keep optional content in a
        // separate row so everyday edits never rewrite the compiled library.
        tx.execute_batch(
            "CREATE TABLE IF NOT EXISTS world_pack (
                id INTEGER PRIMARY KEY CHECK(id=1),
                data BLOB NOT NULL
            ) STRICT;",
        )
        .map_err(db_error)?;
        tx.commit().map_err(db_error)?;
        let store = Self {
            db,
            revision,
            world: identity(&changes),
        };
        Ok((store, changes, revision))
    }

    pub(super) fn reload(&self) -> Result<Changes, String> {
        let (saved, revision) = read_world(&self.db)?;
        if revision != self.revision {
            return Err(STALE.into());
        }
        Ok(saved)
    }

    pub(super) fn saved_pack(&self) -> Result<Option<Vec<u8>>, String> {
        // A concurrent replacement between loading the save and reading its
        // pack must not pair two different world revisions.
        self.db
            .query_row(
                "SELECT p.data FROM world w LEFT JOIN world_pack p ON w.id=p.id
                 WHERE w.id=1 AND w.revision=?1",
                [self.revision],
                |r| r.get(0),
            )
            .optional()
            .map_err(db_error)?
            .ok_or_else(|| STALE.into())
    }

    pub(super) fn load(&self, token: &str) -> Result<Option<Checkpoint>, String> {
        if !valid_token(token) {
            return Err("Invalid reconnect token".into());
        }
        let player = self
            .db
            .prepare_cached(LOAD_PLAYER)
            .map_err(db_error)?
            .query_row([token], |r| {
                Ok(Checkpoint {
                    token: token.to_owned(),
                    position: [r.get(0)?, r.get(1)?, r.get(2)?],
                    spawn: [r.get(3)?, r.get(4)?, r.get(5)?],
                })
            })
            .optional()
            .map_err(db_error)?;
        if player.as_ref().is_some_and(|p| !p.valid()) {
            return Err("Invalid saved player".into());
        }
        Ok(player)
    }

    /// Checkpointing players alone preserves the current world revision.
    pub(super) fn save(
        &mut self,
        revision: u64,
        changes: Option<&Changes>,
        players: &[Checkpoint],
    ) -> Result<(), String> {
        if changes.is_some_and(|c| identity(c) != self.world) {
            return Err("Cannot replace the saved world".into());
        }
        self.write(revision, changes, players, None)
    }

    /// Only a whole-world replacement may change the seed, scales or content. The
    /// caller validates the candidate against the supplied pack before commit.
    pub(super) fn replace(
        &mut self,
        revision: u64,
        changes: &Changes,
        players: &[Checkpoint],
        pack: Option<&[u8]>,
        clear_offline: bool,
    ) -> Result<(), String> {
        self.write(
            revision,
            Some(changes),
            players,
            Some(Replacement {
                pack,
                clear_offline,
            }),
        )
    }

    fn write(
        &mut self,
        revision: u64,
        changes: Option<&Changes>,
        players: &[Checkpoint],
        replacement: Option<Replacement<'_>>,
    ) -> Result<(), String> {
        if self.revision.checked_add(u64::from(changes.is_some())) != Some(revision) {
            return Err("Unexpected world revision".into());
        }
        let mut tokens = HashSet::new();
        if players
            .iter()
            .any(|p| !p.valid() || !tokens.insert(&p.token))
        {
            return Err("Invalid or duplicate player checkpoint".into());
        }
        let data = changes.map(encode).transpose()?;

        // Reserve the writer before comparing revisions, even for player-only
        // saves, so another process cannot advance the world under this batch.
        let tx = self
            .db
            .transaction_with_behavior(TransactionBehavior::Immediate)
            .map_err(db_error)?;
        let current: u64 = tx
            .query_row("SELECT revision FROM world WHERE id=1", [], |r| r.get(0))
            .map_err(db_error)?;
        if current != self.revision {
            return Err(STALE.into());
        }
        if let Some(data) = data {
            tx.execute(
                "UPDATE world SET revision=?1, data=?2 WHERE id=1",
                params![revision, data],
            )
            .map_err(db_error)?;
        }
        if let Some(replacement) = replacement {
            tx.execute("DELETE FROM world_pack", []).map_err(db_error)?;
            if let Some(pack) = replacement.pack {
                tx.execute("INSERT INTO world_pack (id,data) VALUES (1,?1)", [pack])
                    .map_err(db_error)?;
            }
            if replacement.clear_offline {
                tx.execute("DELETE FROM players", []).map_err(db_error)?;
            }
        }
        if !players.is_empty() {
            let mut upsert = tx
                .prepare_cached(
                    "INSERT INTO players (token,x,y,z,sx,sy,sz) VALUES (?1,?2,?3,?4,?5,?6,?7)
                 ON CONFLICT(token) DO UPDATE SET x=excluded.x,y=excluded.y,z=excluded.z,
                    sx=excluded.sx,sy=excluded.sy,sz=excluded.sz",
                )
                .map_err(db_error)?;
            for p in players {
                let [x, y, z] = p.position;
                let [sx, sy, sz] = p.spawn;
                upsert
                    .execute(params![p.token, x, y, z, sx, sy, sz])
                    .map_err(db_error)?;
            }
        }
        tx.commit().map_err(db_error)?;
        self.revision = revision;
        if let Some(changes) = changes {
            self.world = identity(changes);
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use frustum_world::{Edit, GENERATOR_VERSION};
    use tempfile::tempdir;

    fn world() -> Changes {
        Changes {
            seed: 42,
            generator_version: GENERATOR_VERSION,
            content_checksum: 123,
            scales: Default::default(),
            skip_minas_tirith: false,
            edits: vec![],
            mined: vec![],
            buildings: vec![],
        }
    }

    fn edited() -> Changes {
        Changes {
            edits: vec![Edit {
                column: None,
                plot: [-2, 4],
                elevation: Some(12),
                template: None,
                paving: None,
            }],
            ..world()
        }
    }

    fn player(n: u8) -> Checkpoint {
        Checkpoint {
            token: format!("{n:064x}"),
            position: [n.into(), 7. / 3., -15.75],
            spawn: [4., 1., -8.],
        }
    }

    #[test]
    fn initialization_is_retryable_and_only_runs_for_new_worlds() {
        let dir = tempdir().unwrap();
        let path = dir.path().join("game.db");
        assert!(Store::open_or_create(&path, || Err("missing initial world".into())).is_err());
        drop(Store::open_or_create(&path, || Ok(edited())).unwrap());
        let (_, saved, rev) =
            Store::open_or_create(&path, || panic!("existing database needs no source")).unwrap();
        assert_eq!((saved, rev), (edited(), 1));
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            assert_eq!(path.metadata().unwrap().permissions().mode() & 0o777, 0o600);
        }
    }

    #[test]
    fn a_busy_writer_times_out_without_losing_the_pending_revision() {
        let dir = tempdir().unwrap();
        let path = dir.path().join("game.db");
        let (mut store, _, _) = Store::open(&path, &world()).unwrap();
        let timeout: u32 = store
            .db
            .pragma_query_value(None, "busy_timeout", |r| r.get(0))
            .unwrap();
        assert_eq!(timeout, 150);
        let other = Connection::open(&path).unwrap();
        other.execute_batch("BEGIN IMMEDIATE").unwrap();
        assert!(store.save(2, Some(&edited()), &[]).is_err());
        other.execute_batch("ROLLBACK").unwrap();
        store.save(2, Some(&edited()), &[]).unwrap();
    }

    #[test]
    fn restart_preserves_edits_and_independent_offline_checkpoints() {
        let dir = tempdir().unwrap();
        let path = dir.path().join("game.db");
        let (mut store, initial, revision) = Store::open(&path, &world()).unwrap();
        assert_eq!((initial, revision), (world(), 1));
        store.save(1, None, &[player(1), player(2)]).unwrap();
        let mut moved = player(1);
        moved.position[0] = -9_876_543_210.5;
        store.save(2, Some(&edited()), &[moved.clone()]).unwrap();
        drop(store);

        let other = Changes {
            seed: 73,
            ..world()
        };
        let (mut store, saved, revision) = Store::open(&path, &other).unwrap();
        assert_eq!((saved, revision), (edited(), 2));
        for expected in [moved, player(2)] {
            let got = store.load(&expected.token).unwrap().unwrap();
            assert_eq!(got.position, expected.position);
            assert_eq!(got.spawn, expected.spawn);
        }
        assert!(store.load(&player(3).token).unwrap().is_none());
        assert!(store.save(3, Some(&other), &[]).is_err());
    }

    #[test]
    fn replacement_upgrades_a_legacy_save_and_preserves_the_pack_across_edits() {
        let dir = tempdir().unwrap();
        let path = dir.path().join("game.db");
        let legacy = Changes {
            generator_version: 1,
            ..world()
        };
        let (mut original, _, _) = Store::open(&path, &legacy).unwrap();
        original.save(1, None, &[player(1), player(2)]).unwrap();
        // Simulate a v1 database written before optional packs were supported.
        original.db.execute_batch("DROP TABLE world_pack").unwrap();
        drop(original);

        let (mut store, _, _) = Store::open(&path, &edited()).unwrap();
        assert_eq!(store.reload().unwrap(), legacy);
        assert!(store.save(2, Some(&world()), &[]).is_err());
        assert_eq!(store.saved_pack().unwrap(), None);
        assert!(store.load(&player(2).token).unwrap().is_some());
        let replacement = Changes {
            seed: 777,
            content_checksum: 321,
            scales: serde_json::from_str(r#"{"biomeScale":0.5,"waterScale":0.75}"#).unwrap(),
            ..world()
        };
        let pack = b"example content";
        store
            .replace(2, &replacement, &[player(1)], Some(pack), true)
            .unwrap();
        assert!(store.load(&player(2).token).unwrap().is_none());
        assert!(store.save(3, Some(&world()), &[]).is_err());
        let mut modified = replacement;
        let scales = std::mem::take(&mut modified.scales);
        assert!(store.save(3, Some(&modified), &[]).is_err());
        modified.scales = scales;
        modified.edits = edited().edits;
        store.save(3, Some(&modified), &[]).unwrap();
        drop(store);

        let (mut store, saved, revision) = Store::open(&path, &world()).unwrap();
        assert_eq!((saved, revision), (modified, 3));
        assert_eq!(store.saved_pack().unwrap().unwrap(), pack);
        assert!(store.load(&player(1).token).unwrap().is_some());
        store.replace(4, &world(), &[], None, false).unwrap();
        assert_eq!(store.saved_pack().unwrap(), None);
        assert!(store.load(&player(1).token).unwrap().is_some());
    }

    #[test]
    fn failed_replacement_preserves_pack_world_and_offline_players() {
        let (mut store, _, _) = Store::open(Path::new(":memory:"), &world()).unwrap();
        store
            .replace(2, &edited(), &[player(1)], Some(b"first"), true)
            .unwrap();
        store
            .db
            .execute_batch(
                "CREATE TRIGGER reject BEFORE INSERT ON players
                 BEGIN SELECT RAISE(ABORT,'test failure'); END;",
            )
            .unwrap();
        let replacement = Changes {
            seed: 17,
            ..world()
        };
        assert!(store
            .replace(3, &replacement, &[player(2)], Some(b"second"), true)
            .is_err());
        assert_eq!(store.reload().unwrap(), edited());
        assert_eq!(store.saved_pack().unwrap().unwrap(), b"first");
        assert!(store.load(&player(1).token).unwrap().is_some());
        assert!(store.load(&player(2).token).unwrap().is_none());
        store.save(3, Some(&world()), &[]).unwrap();
    }

    #[test]
    fn stale_writers_cannot_checkpoint_or_replace_a_newer_world() {
        let dir = tempdir().unwrap();
        let path = dir.path().join("game.db");
        let (mut a, _, _) = Store::open(&path, &world()).unwrap();
        let (mut b, _, _) = Store::open(&path, &world()).unwrap();
        a.save(2, Some(&edited()), &[]).unwrap();
        assert!(b.save(1, None, &[player(1)]).is_err());
        assert!(b.save(2, Some(&world()), &[]).is_err());
        assert!(b.reload().is_err());
        assert!(b.saved_pack().is_err());
        assert!(b.replace(2, &world(), &[], Some(b"stale"), true).is_err());
        assert_eq!(a.saved_pack().unwrap(), None);
        assert!(a.save(2, Some(&world()), &[]).is_err());
        assert!(a.save(4, Some(&world()), &[]).is_err());
        assert!(a.load(&player(1).token).unwrap().is_none());
        assert_eq!(Store::open(&path, &world()).unwrap().1, edited());
    }

    #[test]
    fn late_sql_failure_rolls_back_world_players_and_revision() {
        let (mut store, _, _) = Store::open(Path::new(":memory:"), &world()).unwrap();
        store
            .db
            .execute_batch(
                "CREATE TRIGGER reject BEFORE INSERT ON players WHEN NEW.x=2
             BEGIN SELECT RAISE(ABORT,'test failure'); END;",
            )
            .unwrap();
        assert!(store
            .save(2, Some(&edited()), &[player(1), player(2)])
            .is_err());
        assert!(store.load(&player(1).token).unwrap().is_none());
        let data: String = store
            .db
            .query_row("SELECT data FROM world", [], |r| r.get(0))
            .unwrap();
        assert_eq!(serde_json::from_str::<Changes>(&data).unwrap(), world());
        store.save(2, Some(&edited()), &[player(1)]).unwrap();
    }

    #[test]
    fn invalid_checkpoints_are_rejected_before_commit() {
        let (mut store, _, _) = Store::open(Path::new(":memory:"), &world()).unwrap();
        for bad in [
            Checkpoint {
                token: "g".repeat(64),
                ..player(2)
            },
            Checkpoint {
                position: [f64::NAN; 3],
                ..player(2)
            },
            Checkpoint {
                spawn: [f64::INFINITY; 3],
                ..player(2)
            },
            player(1),
        ] {
            assert!(store.save(2, Some(&edited()), &[player(1), bad]).is_err());
        }
        assert!(store.load(&player(1).token).unwrap().is_none());
        store.save(1, None, &[player(1)]).unwrap();
    }

    #[test]
    fn opening_foreign_future_or_damaged_data_never_resets_it() {
        let dir = tempdir().unwrap();
        let path = dir.path().join("game.db");
        let db = Connection::open(&path).unwrap();
        db.execute_batch("CREATE TABLE unrelated (id INTEGER)")
            .unwrap();
        assert!(Store::open(&path, &world()).is_err());
        db.execute_batch("DROP TABLE unrelated").unwrap();
        drop(Store::open(&path, &world()).unwrap());
        db.execute_batch("PRAGMA user_version=9").unwrap();
        assert!(Store::open(&path, &edited()).is_err());
        db.execute_batch("PRAGMA user_version=1; ALTER TABLE players RENAME TO old_players")
            .unwrap();
        assert!(Store::open(&path, &edited()).is_err());
        db.execute_batch(
            "ALTER TABLE old_players RENAME TO players; UPDATE world SET data='damaged'",
        )
        .unwrap();
        assert!(Store::open(&path, &edited()).is_err());
        let data: String = db
            .query_row("SELECT data FROM world", [], |r| r.get(0))
            .unwrap();
        assert_eq!(data, "damaged");
    }
}
