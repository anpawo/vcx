use super::*;
use crate::tests::Fixture;
use crate::traces::{Migration, migrate};
use std::fs;

const OLD_ROWS: &str = "CREATE TABLE events (
    id INTEGER PRIMARY KEY, time TEXT, session TEXT, thread TEXT, type TEXT,
    payload BLOB NOT NULL, legacy_file TEXT, legacy_offset INTEGER,
    UNIQUE(legacy_file, legacy_offset));";

/// An archive in which an older build stored `lines` a row each, sealed as `content`.
fn rows_of_an_older_build(lines: &[&[u8]], content: &Content) -> Fixture {
    let fixture = Fixture::new();
    let database = writer(&fixture.state).unwrap();
    prepare(&database).unwrap();
    database.execute_batch(OLD_ROWS).unwrap();
    let mut offset = 0;
    for line in lines {
        database.execute("INSERT INTO events(type,payload,legacy_file,legacy_offset) VALUES('legacy',?,'old',?)", params![line, offset]).unwrap();
        offset += i64::try_from(line.len()).unwrap();
    }
    database.execute("INSERT INTO trace_imports VALUES('old',?,?,?,1)", params![content.sha256, content.bytes, content.lines]).unwrap();
    drop(database);
    fixture
}

fn content(bytes: &[u8]) -> Content {
    let mut reading = Reading::default();
    reading.add(bytes).unwrap();
    reading.content()
}

fn kept_rows(fixture: &Fixture) -> i64 {
    fixture.database().query_row("SELECT count(*) FROM events", [], |row| row.get(0)).unwrap()
}

#[test]
fn rows_of_an_older_build_become_pieces_of_the_same_bytes() {
    let long = [&vec![b'x'; CHUNK_BYTES][..], b"\n"].concat();
    let lines = [&long[..], b"not \xff text\n", b"unfinished"];
    let whole = content(&lines.concat());
    let fixture = rows_of_an_older_build(&lines, &whole);

    let result = migrate(&fixture.state).unwrap();

    let database = fixture.database();
    assert_eq!(result, Migration::default());
    assert_eq!((stored(&database, "old").unwrap(), whole.lines), (whole, 3));
    assert!(!has_table(&database, "events").unwrap());
}

#[test]
fn rows_that_do_not_match_their_import_are_left_as_they_were() {
    let fixture = rows_of_an_older_build(&[b"damaged\n"], &content(b"original\n"));

    let result = migrate(&fixture.state).unwrap();

    assert_eq!((result.errors, kept_rows(&fixture)), (1, 1));
    assert_eq!(stored(&fixture.database(), "old").unwrap(), content(b""));
}

#[test]
fn rows_of_a_trace_not_sealed_yet_are_left() {
    let fixture = rows_of_an_older_build(&[b"line\n"], &content(b"line\n"));
    fixture.database().execute("DELETE FROM trace_imports", []).unwrap();

    let result = migrate(&fixture.state).unwrap();

    assert_eq!((result.errors, kept_rows(&fixture)), (0, 1));
}

#[test]
fn a_search_returns_each_archived_line_with_the_text_oldest_first() {
    let fixture = rows_of_an_older_build(&[b"{\"a\":\"older match\"}\n", b"{\"a\":\"other\"}\n"], &content(b"{\"a\":\"older match\"}\n{\"a\":\"other\"}\n"));
    fs::write(fixture.state.join("trace.jsonl"), "{\"a\":\"newer match\"}\n").unwrap();
    migrate(&fixture.state).unwrap();

    let found = find(&fixture.state, "match").unwrap();

    assert_eq!(found.dumps(), Json::from([("events", Json::from(vec![Json::from("{\"a\":\"older match\"}"), Json::from("{\"a\":\"newer match\"}")]))]).dumps());
}

#[test]
fn a_search_before_any_trace_was_archived_finds_nothing() {
    let fixture = Fixture::new();
    drop(crate::database::archive(&fixture.state).unwrap());

    let found = find(&fixture.state, "match").unwrap();

    assert_eq!(found.get("events").and_then(Json::as_array).map(<[Json]>::len), Some(0));
}
