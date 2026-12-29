//! Moves a state folder's trace files into its archive. A trace is set aside under a name nothing writes to, imported
//! whole, and removed only once its stored bytes hash to what was read and nothing has it open.

#[cfg(test)]
mod tests;

use crate::database::{FILE, lock_file, writer};
use crate::error::{Error, Result, refuse};
use crate::events::{self, CHUNK_BYTES, Content, Reading};
use crate::files::modified_ns;
use crate::handles::trace_is_open;
use crate::paths::{exists, is_dir, resolve, validate_ancestors};
use crate::probe::{Step, reach};
use rusqlite::{Transaction, TransactionBehavior, params};
use std::fs::{self, File, TryLockError};
use std::io::{BufRead, BufReader, ErrorKind};
use std::os::unix::fs::MetadataExt;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

const LOCK: &str = ".trace-migration.lock";
const TRACES: [&str; 2] = ["trace.jsonl.1", "trace.jsonl"];
const PENDING: (&str, &str) = (".trace-migration-", ".jsonl");
const NANOSECONDS: i64 = 1_000_000_000;

#[derive(Debug, Default, PartialEq)]
pub(crate) struct Migration {
    pub migrated: usize,
    pub pending: usize,
    pub errors: usize,
}

#[derive(Debug, PartialEq)]
struct Fingerprint {
    device: u64,
    inode: u64,
    size: u64,
    modified_ns: i64,
    changed_ns: i64,
}

impl Fingerprint {
    fn of(path: &Path) -> Result<Self> {
        let metadata = fs::symlink_metadata(path)?;
        if !metadata.is_file() {
            return refuse("Trace source is not a regular file");
        }
        let changed_ns = metadata.ctime() * NANOSECONDS + metadata.ctime_nsec();
        Ok(Self { device: metadata.dev(), inode: metadata.ino(), size: metadata.size(), modified_ns: modified_ns(&metadata), changed_ns })
    }
}

pub(crate) fn migrate(state: &Path) -> Result<Migration> {
    let state = validate_ancestors(&resolve(state)?)?;
    let mut result = Migration::default();
    if !is_dir(&state)? {
        return Ok(result);
    }
    let lock = lock_file(&state.join(LOCK))?;
    match lock.try_lock() {
        Err(TryLockError::WouldBlock) => return Ok(result),
        locked => locked?,
    }
    quarantine(&state)?;
    for path in pending(&state)? {
        match migrate_file(&state, &path) {
            Ok(true) => result.migrated += 1,
            Ok(false) => {}
            Err(_) => result.errors += 1,
        }
    }
    result.pending = pending(&state)?.len();
    if result.errors == 0 && exists(&state.join(FILE))? {
        result.errors += events::pack_rows(&state)?;
    }
    Ok(result)
}

/// Sets the traces aside: a session that starts a new one never writes into the file being imported.
fn quarantine(state: &Path) -> Result<()> {
    for name in TRACES {
        let path = state.join(name);
        match fs::symlink_metadata(&path) {
            Err(error) if error.kind() == ErrorKind::NotFound => continue,
            metadata => drop(metadata?),
        }
        Fingerprint::of(&path)?;
        fs::rename(&path, state.join(format!("{}{}{}", PENDING.0, uuid::Uuid::new_v4().simple(), PENDING.1)))?;
    }
    Ok(())
}

fn pending(state: &Path) -> Result<Vec<PathBuf>> {
    let mut found = Vec::new();
    for entry in fs::read_dir(state)? {
        let entry = entry?;
        let name = entry.file_name();
        if name.to_string_lossy().strip_prefix(PENDING.0).is_some_and(|rest| rest.ends_with(PENDING.1)) {
            found.push(entry.path());
        }
    }
    found.sort();
    Ok(found)
}

fn is_open(path: &Path) -> Result<bool> {
    reach(Step::CheckingHandles(path))?;
    trace_is_open(path)
}

/// Whether the trace is in the archive and gone from the disk; one a process still has open waits for the next run.
fn migrate_file(state: &Path, path: &Path) -> Result<bool> {
    if is_open(path)? {
        return Ok(false);
    }
    let sealed = Fingerprint::of(path)?;
    let name = path.file_name().and_then(|name| name.to_str()).ok_or_else(|| Error::new("The trace name is not Unicode text"))?;
    let content = import(state, path, name, &sealed)?;
    if is_open(path)? || Fingerprint::of(path)? != sealed {
        return refuse("Sealed trace source is still in use");
    }
    seal(state, name, &content)?;
    reach(Step::Committed)?;
    if Fingerprint::of(path)? != sealed || is_open(path)? {
        return Ok(false);
    }
    fs::remove_file(path)?;
    Ok(true)
}

/// Stores every line at its offset, over nothing an earlier run left unfinished. The archive's lock is let go between
/// two pieces: a conversation may be waiting to close.
fn import(state: &Path, path: &Path, name: &str, sealed: &Fingerprint) -> Result<Content> {
    let database = writer(state)?;
    events::prepare(&database)?;
    database.execute("DELETE FROM trace_chunks WHERE name=?1 AND NOT EXISTS (SELECT 1 FROM trace_imports WHERE name=?1)", [name])?;
    drop(database);
    let (mut source, mut reading, mut piece) = (BufReader::new(File::open(path)?), Reading::default(), Vec::new());
    loop {
        let read = source.read_until(b'\n', &mut piece)?;
        if piece.len() >= CHUNK_BYTES || (read == 0 && !piece.is_empty()) {
            events::insert(&*writer(state)?, name, reading.bytes(), &piece)?;
            reading.add(&piece)?;
            piece.clear();
        }
        if read == 0 {
            break;
        }
    }
    if Fingerprint::of(path)? != *sealed {
        return refuse("Sealed trace source changed");
    }
    Ok(reading.content())
}

/// Marks the trace as imported, once its stored lines are exactly the file's.
fn seal(state: &Path, name: &str, content: &Content) -> Result<()> {
    let database = writer(state)?;
    events::prepare(&database)?;
    let transaction = Transaction::new_unchecked(&database, TransactionBehavior::Immediate)?;
    let prior = events::imported(&transaction, name)?;
    if prior.is_some_and(|prior| prior != *content) {
        return refuse("Sealed trace source changed after commit");
    }
    if events::stored(&transaction, name)? != *content {
        return refuse("Archived trace bytes do not match the sealed source");
    }
    let now = i64::try_from(SystemTime::now().duration_since(UNIX_EPOCH)?.as_nanos())?;
    transaction.execute("INSERT OR IGNORE INTO trace_imports VALUES(?,?,?,?,?)", params![name, content.sha256, content.bytes, content.lines, now])?;
    Ok(transaction.commit()?)
}
