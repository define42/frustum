//! SQLite representation of the sparse excavation layer. Keep the revision
//! counter separate from the potentially large base save, even on disk.
use super::{db_error, Changes, MiningSection};
use rusqlite::{params, Connection};

pub(super) type Key = ([i32; 2], u16);

pub(super) const SCHEMA: &str = "
    CREATE TABLE world_revision (
        id INTEGER PRIMARY KEY CHECK(id=1),
        revision INTEGER NOT NULL CHECK(revision>0)
    ) STRICT;
    CREATE TABLE mining_sections (
        chunk_x INTEGER NOT NULL CHECK(chunk_x BETWEEN -268435456 AND 268435455),
        chunk_z INTEGER NOT NULL CHECK(chunk_z BETWEEN -268435456 AND 268435455),
        section_y INTEGER NOT NULL CHECK(section_y BETWEEN 0 AND 682),
        revision INTEGER NOT NULL CHECK(revision>0),
        mask BLOB NOT NULL CHECK(length(mask)=192),
        PRIMARY KEY(chunk_x,chunk_z,section_y)
    ) STRICT, WITHOUT ROWID;
    CREATE TABLE removed_bricks (
        chunk_x INTEGER NOT NULL, chunk_z INTEGER NOT NULL, section_y INTEGER NOT NULL,
        x INTEGER NOT NULL, y INTEGER NOT NULL, z INTEGER NOT NULL, design INTEGER NOT NULL,
        PRIMARY KEY(chunk_x,chunk_z,section_y,x,y,z,design)
    ) STRICT, WITHOUT ROWID;";

/// Inclusive chunk bounds. The primary key also gives the order expected
/// by World and permits an indexed lookup for a single chunk or strip.
pub(super) fn load(
    db: &Connection,
    min: [i32; 2],
    max: [i32; 2],
) -> Result<Vec<MiningSection>, String> {
    let mut stmt = db
        .prepare_cached(
            "SELECT chunk_x,chunk_z,section_y,mask,revision FROM mining_sections
         WHERE chunk_x BETWEEN ?1 AND ?2 AND chunk_z BETWEEN ?3 AND ?4
         ORDER BY chunk_x,chunk_z,section_y",
        )
        .map_err(db_error)?;
    let mut rows = stmt
        .query(params![min[0], max[0], min[1], max[1]])
        .map_err(db_error)?;
    let mut sections = Vec::new();
    while let Some(row) = rows.next().map_err(db_error)? {
        let x = row.get(0).map_err(db_error)?;
        let z = row.get(1).map_err(db_error)?;
        let section = row.get(2).map_err(db_error)?;
        let bytes = row
            .get_ref(3)
            .map_err(db_error)?
            .as_blob()
            .map_err(|_| "Expected a mining BLOB")?;
        let revision: u64 = row.get(4).map_err(db_error)?;
        if revision == 0 {
            return Err("Invalid mining revision".into());
        }
        sections.push(MiningSection::from_bytes([x, z], section, bytes)?);
    }
    Ok(sections)
}

pub(super) fn insert_all(db: &Connection, sections: &[MiningSection]) -> Result<(), String> {
    let mut insert = db
        .prepare_cached(
            "INSERT INTO mining_sections
        (chunk_x,chunk_z,section_y,revision,mask) VALUES (?1,?2,?3,1,?4)",
        )
        .map_err(db_error)?;
    for s in sections {
        s.validate()?;
        insert
            .execute(params![
                s.chunk[0],
                s.chunk[1],
                s.section,
                s.to_bytes().as_slice()
            ])
            .map_err(db_error)?;
    }
    Ok(())
}

fn find(changes: &Changes, key: Key) -> Option<&MiningSection> {
    changes
        .mined
        .binary_search_by_key(&key, MiningSection::key)
        .ok()
        .map(|i| &changes.mined[i])
}

pub(super) fn update(db: &Connection, key: Key, changes: &Changes) -> Result<(), String> {
    let ([x, z], y) = key;
    if let Some(s) = find(changes, key) {
        s.validate()?;
        db.prepare_cached(
            "INSERT INTO mining_sections
            (chunk_x,chunk_z,section_y,revision,mask) VALUES (?1,?2,?3,1,?4)
            ON CONFLICT(chunk_x,chunk_z,section_y) DO UPDATE
            SET mask=excluded.mask, revision=mining_sections.revision+1
            WHERE mining_sections.mask != excluded.mask",
        )
        .map_err(db_error)?
        .execute(params![x, z, y, s.to_bytes().as_slice()])
        .map_err(db_error)?;
    } else {
        db.prepare_cached(
            "DELETE FROM mining_sections WHERE chunk_x=?1 AND chunk_z=?2 AND section_y=?3",
        )
        .map_err(db_error)?
        .execute(params![x, z, y])
        .map_err(db_error)?;
    }
    Ok(())
}

/// Reconcile a full save without resetting the revisions on unchanged sections.
/// Normal edits use the recorded keys and never take this path.
pub(super) fn reconcile(db: &Connection, changes: &Changes) -> Result<(), String> {
    let existing = load(db, [i32::MIN; 2], [i32::MAX; 2])?;
    if existing == changes.mined {
        return Ok(());
    }
    for old in existing {
        if find(changes, old.key()).is_none() {
            update(db, old.key(), changes)?;
        }
    }
    for s in &changes.mined {
        update(db, s.key(), changes)?;
    }
    Ok(())
}
