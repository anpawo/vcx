//! A conversation's rows: its whole record, compressed, and the names it is found by.

use crate::error::{Error, Result};
use crate::files::{compress, inflated};
use crate::sources::{identity, list, text};
use rusqlite::{Connection, OptionalExtension, params};
use std::collections::BTreeSet;
use std::time::{SystemTime, UNIX_EPOCH};
use uuid::Uuid;
use vcx_config::Json;

const SUMMARY: [&str; 5] = ["title", "preview", "fleetContext", "hasRows", "threadId"];
pub(crate) const SEALED: &str = "sealed";
pub(crate) const ARCHIVED: &str = "archived";
pub(crate) const MATERIALIZED: &str = "materialized";

pub(crate) fn now_ms() -> i64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |now| i64::try_from(now.as_millis()).unwrap_or(i64::MAX))
}

pub(crate) fn load(connection: &Connection, key: Uuid) -> Result<Option<Json>> {
    let record: Option<Vec<u8>> = connection.query_row("SELECT record FROM conversations WHERE id=?", [key.as_bytes()], |row| row.get(0)).optional()?;
    record.map(|record| Json::loads(&inflated(&record)?).map_err(Error::new)).transpose()
}

pub(crate) fn status(connection: &Connection, key: Uuid) -> Result<Option<String>> {
    Ok(connection.query_row("SELECT status FROM conversations WHERE id=?", [key.as_bytes()], |row| row.get(0)).optional()?)
}

pub(crate) fn set_status(connection: &Connection, key: Uuid, status: &str) -> Result<()> {
    connection.execute("UPDATE conversations SET status=? WHERE id=?", params![status, key.as_bytes()])?;
    Ok(())
}

/// Stores a record as a new sealed generation, its files not yet captured.
pub(crate) fn seal(connection: &Connection, key: Uuid, record: &Json) -> Result<()> {
    connection.execute(
        "INSERT INTO conversations (id,record,updated_at,native_thread,status,recent_summary) VALUES (?,?,?,?,?,?) ON CONFLICT(id) DO UPDATE SET record=excluded.record,updated_at=excluded.updated_at,native_thread=excluded.native_thread,status=excluded.status,recent_summary=excluded.recent_summary",
        params![key.as_bytes(), compress(record.dumps().as_bytes())?, now_ms(), text(record, "threadId")?, SEALED, summary(record).dumps()],
    )?;
    Ok(())
}

pub(crate) fn replace(connection: &Connection, key: Uuid, record: &Json) -> Result<()> {
    connection.execute(
        "UPDATE conversations SET record=?,updated_at=?,recent_summary=? WHERE id=?",
        params![compress(record.dumps().as_bytes())?, now_ms(), summary(record).dumps(), key.as_bytes()],
    )?;
    Ok(())
}

/// What the list of recent conversations shows, kept apart so it inflates no record.
fn summary(record: &Json) -> Json {
    let supplied = record.get("recentSummary").filter(|summary| matches!(summary, Json::Object(_)));
    let mut summary = Json::Object(Vec::new());
    if let Some(supplied) = supplied {
        for key in SUMMARY {
            if let Some(value) = supplied.get(key) {
                summary.set(key, value.clone());
            }
        }
        return summary;
    }
    let or_empty = |key: &str| record.get(key).cloned().unwrap_or_else(|| Json::from(""));
    Json::from([("title", or_empty("title")), ("fleetContext", or_empty("fleetContext")), ("hasRows", Json::from(record.get("rows").is_some_and(Json::truthy))), ("threadId", or_empty("threadId"))])
}

/// Every name the conversation is found by: its own id, and each native thread with and without its provider.
pub(crate) fn save_aliases(connection: &Connection, key: Uuid, record: &Json) -> Result<()> {
    let mut aliases = BTreeSet::from([key.to_string()]);
    for source in list(record, "nativeSources")? {
        let identity = identity(source)?;
        aliases.insert(format!("{}:{}", identity.provider.name(), identity.thread));
        aliases.insert(identity.thread);
    }
    for alias in aliases {
        connection.execute("INSERT OR IGNORE INTO aliases VALUES (?,?)", params![alias, key.as_bytes()])?;
    }
    Ok(())
}
