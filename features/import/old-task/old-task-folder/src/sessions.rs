//! Reading old Task's `timer.sqlite`.
//!
//! The table is `timer_work_sessions` (old Task's `timer/src/migrations.rs`).
//! Old Task stored its ids as 16-byte blobs and its times as RFC 3339 text
//! (SeaORM on SQLite); this reads those, and text ids and whole-second
//! integer times too, so a database written another way still reads. A
//! column that is not there (`invoice_id` came in a later migration) reads as
//! empty.
//!
//! The file is opened read-only and immutable. An immutable open ignores a
//! `-wal` file, so a non-empty one is an error: its changes would be silently
//! missing.

use std::{
    collections::{BTreeMap, BTreeSet},
    fmt::Write as _,
    path::Path,
};

use old_task::{Area, Missing, OldOrg, Session, Unreadable};
use rusqlite::{Connection, OpenFlags, types::Value};
use time::Instant;

use crate::FolderError;

type Row = BTreeMap<String, Value>;

fn sqlite(why: &rusqlite::Error) -> FolderError {
    FolderError::Sqlite(why.to_string())
}

/// `file:` URI for a path, with everything but plain characters escaped.
fn uri(path: &Path) -> String {
    let mut text = String::from("file:");
    for byte in path.to_string_lossy().bytes() {
        if byte.is_ascii_alphanumeric() || matches!(byte, b'/' | b'-' | b'_' | b'.' | b'~') {
            text.push(char::from(byte));
        } else {
            let _ = write!(text, "%{byte:02X}"); // writing to a String cannot fail
        }
    }
    text.push_str("?mode=ro&immutable=1");
    text
}

pub(crate) fn read(database: &Path, org: &mut OldOrg) -> Result<(), FolderError> {
    let mut wal = database.as_os_str().to_owned();
    wal.push("-wal");
    let wal = Path::new(&wal);
    if std::fs::metadata(wal).is_ok_and(|meta| meta.len() > 0) {
        return Err(FolderError::UncheckpointedWal(wal.to_path_buf()));
    }
    let connection = Connection::open_with_flags(uri(database), OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_URI)
        .map_err(|why| sqlite(&why))?;
    if !has_table(&connection, "timer_work_sessions")? {
        org.missing.push(Missing::SessionsTable);
        return Ok(());
    }
    let tags = tags(&connection)?;
    for row in rows(&connection, "timer_work_sessions")? {
        let id = text(row.get("id"));
        match session(&row, &id, &tags) {
            Ok(session) => org.sessions.push(session),
            Err(why) => org.unreadable.push(Unreadable {
                area: Area::Timer,
                path: id,
                why,
            }),
        }
    }
    org.sessions.sort_by(|a, b| (a.start, &a.id).cmp(&(b.start, &b.id)));
    Ok(())
}

fn session(row: &Row, id: &str, tags: &BTreeMap<String, BTreeSet<String>>) -> Result<Session, String> {
    let start = instant(row.get("start_time")).ok_or_else(|| format!("start_time is not a time: {:?}", row.get("start_time")))?;
    let end = match row.get("end_time") {
        None | Some(Value::Null) => None,
        other => Some(instant(other).ok_or_else(|| format!("end_time is not a time: {other:?}"))?),
    };
    Ok(Session {
        id: id.to_string(),
        user_id: text(row.get("user_id")),
        project_id: Some(text(row.get("project_id"))).filter(|id| !id.is_empty()),
        description: text(row.get("description")),
        start,
        end,
        billable: matches!(row.get("billable"), Some(Value::Integer(flag)) if *flag != 0),
        rate_cents: match row.get("rate_cents") {
            Some(Value::Integer(cents)) => *cents,
            _ => 0,
        },
        currency: text(row.get("currency")),
        task_note_path: text(row.get("task_note_path")),
        invoice_id: Some(text(row.get("invoice_id"))).filter(|id| !id.is_empty()),
        tags: tags.get(id).map(|names| names.iter().cloned().collect()).unwrap_or_default(),
    })
}

fn has_table(connection: &Connection, name: &str) -> Result<bool, FolderError> {
    connection
        .query_row(
            "SELECT count(*) FROM sqlite_master WHERE type = 'table' AND name = ?1",
            [name],
            |row| row.get::<_, i64>(0),
        )
        .map(|count| count > 0)
        .map_err(|why| sqlite(&why))
}

/// Every row of a table, by column name. A table name is only ever one of ours.
fn rows(connection: &Connection, table: &str) -> Result<Vec<Row>, FolderError> {
    let mut statement = connection.prepare(&format!("SELECT * FROM {table}")).map_err(|why| sqlite(&why))?;
    let names: Vec<String> = statement.column_names().iter().map(ToString::to_string).collect();
    let rows = statement
        .query_map([], |row| {
            names
                .iter()
                .enumerate()
                .map(|(at, name)| Ok((name.clone(), row.get::<_, Value>(at)?)))
                .collect::<Result<Row, _>>()
        })
        .map_err(|why| sqlite(&why))?;
    rows.collect::<Result<Vec<_>, _>>().map_err(|why| sqlite(&why))
}

/// Session id to the names of its tags.
fn tags(connection: &Connection) -> Result<BTreeMap<String, BTreeSet<String>>, FolderError> {
    let mut found: BTreeMap<String, BTreeSet<String>> = BTreeMap::new();
    if !(has_table(connection, "timer_tags")? && has_table(connection, "timer_work_session_tags")?) {
        return Ok(found);
    }
    let names: BTreeMap<String, String> = rows(connection, "timer_tags")?
        .iter()
        .map(|row| (text(row.get("id")), text(row.get("name"))))
        .collect();
    for row in rows(connection, "timer_work_session_tags")? {
        if let Some(name) = names.get(&text(row.get("tag_id"))) {
            found.entry(text(row.get("work_session_id"))).or_default().insert(name.clone());
        }
    }
    Ok(found)
}

/// A UUID written as 16 bytes, or text, or a number, as the text it means.
fn text(value: Option<&Value>) -> String {
    match value {
        Some(Value::Text(text)) => text.trim().to_string(),
        Some(Value::Integer(number)) => number.to_string(),
        Some(Value::Blob(bytes)) if bytes.len() == 16 => {
            let hex: String = bytes.iter().map(|byte| format!("{byte:02x}")).collect();
            format!("{}-{}-{}-{}-{}", &hex[..8], &hex[8..12], &hex[12..16], &hex[16..20], &hex[20..])
        }
        Some(Value::Blob(bytes)) => String::from_utf8_lossy(bytes).trim().to_string(),
        _ => String::new(),
    }
}

/// RFC 3339 text, or whole seconds (milliseconds when too big for seconds).
fn instant(value: Option<&Value>) -> Option<Instant> {
    match value? {
        Value::Text(text) => Instant::parse_rfc3339(text).ok(),
        Value::Integer(number) if number.abs() >= 100_000_000_000 => Some(Instant(number.div_euclid(1000))),
        Value::Integer(number) => Some(Instant(*number)),
        _ => None,
    }
}
