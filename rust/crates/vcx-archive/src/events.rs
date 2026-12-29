//! The lines of the imported traces, `trace_chunks`: each trace in compressed pieces at their offset, `trace_imports`
//! holding the hash of the whole. Builds up to December 2026 stored a row per line in `events`, nine times as large:
//! `pack_rows` turns those into pieces.

#[cfg(test)]
mod tests;

use crate::database::{reader, writer};
use crate::error::{Result, refuse};
use crate::files::{compress, hex, inflated};
use rusqlite::{Connection, OptionalExtension, Transaction, TransactionBehavior, params};
use sha2::{Digest as _, Sha256};
use std::path::Path;
use vcx_config::Json;

/// How many bytes of a trace one piece holds, whole lines only.
pub(crate) const CHUNK_BYTES: usize = 1024 * 1024;
/// How many traces of rows are packed before the archive's lock is let go.
const PACKED_TOGETHER: usize = 200;
const SCHEMA: &str = "
CREATE TABLE IF NOT EXISTS trace_chunks (
    id INTEGER PRIMARY KEY, name TEXT NOT NULL, start INTEGER NOT NULL, payload BLOB NOT NULL,
    UNIQUE(name, start));
CREATE TABLE IF NOT EXISTS trace_imports (
    name TEXT PRIMARY KEY, sha256 TEXT NOT NULL, byte_count INTEGER NOT NULL,
    line_count INTEGER NOT NULL, imported_at INTEGER NOT NULL);
";

/// What a whole trace holds: its hash, its bytes and its lines.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Content {
    pub sha256: String,
    pub bytes: i64,
    pub lines: i64,
}

/// Reads a trace's content out of its bytes, handed over in order.
#[derive(Default)]
pub(crate) struct Reading {
    hash: Sha256,
    bytes: i64,
    newlines: i64,
    unfinished: bool,
}

impl Reading {
    pub fn add(&mut self, bytes: &[u8]) -> Result<()> {
        self.hash.update(bytes);
        self.bytes += i64::try_from(bytes.len())?;
        self.newlines += i64::try_from(bytes.iter().filter(|byte| **byte == b'\n').count())?;
        self.unfinished = bytes.last().map_or(self.unfinished, |last| *last != b'\n');
        Ok(())
    }

    pub fn bytes(&self) -> i64 {
        self.bytes
    }

    pub fn content(self) -> Content {
        Content { sha256: hex(&self.hash.finalize().into()), bytes: self.bytes, lines: self.newlines + i64::from(self.unfinished) }
    }
}

pub(crate) fn prepare(connection: &Connection) -> Result<()> {
    Ok(connection.execute_batch(SCHEMA)?)
}

pub(crate) fn insert(connection: &Connection, name: &str, start: i64, bytes: &[u8]) -> Result<()> {
    connection.prepare("INSERT OR IGNORE INTO trace_chunks(name,start,payload) VALUES(?,?,?)")?.execute(params![name, start, compress(bytes)?])?;
    Ok(())
}

/// What the import of `name` was sealed as; none while it is not.
pub(crate) fn imported(connection: &Connection, name: &str) -> Result<Option<Content>> {
    let mut query = connection.prepare("SELECT sha256,byte_count,line_count FROM trace_imports WHERE name=?")?;
    Ok(query.query_row([name], |row| Ok(Content { sha256: row.get(0)?, bytes: row.get(1)?, lines: row.get(2)? })).optional()?)
}

/// What the pieces of `name` hold, read back from the archive.
pub(crate) fn stored(connection: &Connection, name: &str) -> Result<Content> {
    let mut reading = Reading::default();
    pieces(connection, name, |start, bytes| {
        if start != reading.bytes() {
            return refuse("Archived trace offsets are not contiguous");
        }
        reading.add(bytes)
    })?;
    Ok(reading.content())
}

fn pieces(connection: &Connection, name: &str, mut each: impl FnMut(i64, &[u8]) -> Result<()>) -> Result<()> {
    let mut query = connection.prepare("SELECT start,payload FROM trace_chunks WHERE name=? ORDER BY start")?;
    let mut rows = query.query([name])?;
    while let Some(row) = rows.next()? {
        each(row.get(0)?, &inflated(row.get_ref(1)?.as_blob()?)?)?;
    }
    Ok(())
}

fn names(connection: &Connection, query: &str) -> Result<Vec<String>> {
    Ok(connection.prepare(query)?.query_map([], |row| row.get(0))?.collect::<rusqlite::Result<_>>()?)
}

/// The archived lines that contain `text`, oldest trace first.
pub(crate) fn find(state: &Path, text: &str) -> Result<Json> {
    let mut found = Vec::new();
    if let Some(database) = reader(state)?.filter(|database| has_table(database, "trace_chunks").unwrap_or(false)) {
        for name in names(&database, "SELECT name FROM trace_imports ORDER BY imported_at")? {
            pieces(&database, &name, |_, bytes| {
                let lines = String::from_utf8_lossy(bytes);
                if lines.contains(text) {
                    found.extend(lines.lines().filter(|line| line.contains(text)).map(Json::from));
                }
                Ok(())
            })?;
        }
    }
    Ok(Json::from([("events", Json::from(found))]))
}

fn has_table(connection: &Connection, name: &str) -> Result<bool> {
    Ok(connection.query_row("SELECT EXISTS(SELECT 1 FROM sqlite_master WHERE type='table' AND name=?)", [name], |row| row.get(0))?)
}

/// Packs the rows of an older build, each trace once its pieces hash to what it was imported as; answers how many
/// traces could not be. Rows of a trace not sealed yet are left: its file is still on the disk.
pub(crate) fn pack_rows(state: &Path) -> Result<usize> {
    let database = writer(state)?;
    if !has_table(&database, "events")? {
        return Ok(0);
    }
    prepare(&database)?;
    let sealed = names(&database, "SELECT name FROM trace_imports WHERE name IN (SELECT legacy_file FROM events) ORDER BY imported_at")?;
    drop(database);
    let mut failed = 0;
    for together in sealed.chunks(PACKED_TOGETHER) {
        let database = writer(state)?;
        let transaction = Transaction::new_unchecked(&database, TransactionBehavior::Immediate)?;
        for name in together {
            failed += usize::from(!pack(&transaction, name)?);
        }
        transaction.commit()?;
    }
    let database = writer(state)?;
    if !database.query_row("SELECT EXISTS(SELECT 1 FROM events)", [], |row| row.get::<_, bool>(0))? {
        database.execute_batch("DROP TABLE events")?;
    }
    Ok(failed)
}

/// Whether the trace's rows are now pieces; they stay as they were when the pieces would not hold the same bytes.
fn pack(connection: &Connection, name: &str) -> Result<bool> {
    connection.execute_batch("SAVEPOINT pack")?;
    let packed = replace_rows(connection, name);
    connection.execute_batch(if packed.is_ok() { "RELEASE pack" } else { "ROLLBACK TO pack; RELEASE pack" })?;
    Ok(packed.is_ok())
}

fn replace_rows(connection: &Connection, name: &str) -> Result<()> {
    let mut query = connection.prepare("SELECT legacy_offset,payload FROM events WHERE legacy_file=? ORDER BY legacy_offset")?;
    let mut rows = query.query([name])?;
    let (mut start, mut piece) = (0, Vec::new());
    while let Some(row) = rows.next()? {
        if row.get::<_, i64>(0)? != start + i64::try_from(piece.len())? {
            return refuse("Archived trace offsets are not contiguous");
        }
        piece.extend_from_slice(row.get_ref(1)?.as_blob()?);
        if piece.len() >= CHUNK_BYTES {
            insert(connection, name, start, &piece)?;
            start += i64::try_from(piece.len())?;
            piece.clear();
        }
    }
    if !piece.is_empty() {
        insert(connection, name, start, &piece)?;
    }
    if imported(connection, name)? != Some(stored(connection, name)?) {
        return refuse("Packed trace bytes do not match the sealed source");
    }
    connection.prepare("DELETE FROM events WHERE legacy_file=?")?.execute([name])?;
    Ok(())
}
