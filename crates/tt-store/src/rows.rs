//! Rows → the core's types. Every value is parsed into its newtype; anything the core can't
//! represent is `StoreError::Corrupt`. The `*_COLUMNS` lists fix the column order each mapper
//! expects, so a query selects them as `SELECT {CLIENT_COLUMNS} FROM client ...`.

use rusqlite::{Connection, Params, Row};
use tt_core::{
    Abbreviation, Client, ClientId, Counters, DecimalSeparator, Entry, EntryId, Instant, Name,
    Note, Project, ProjectId, RoundingDirection, RoundingLevel, RoundingRule, RoundingUnit,
    Settings, Task, TaskId,
};

use crate::{StoreError, keys};

pub(crate) fn corrupt(what: impl Into<String>) -> StoreError {
    StoreError::Corrupt(what.into())
}

pub(crate) fn instant(seconds: i64) -> Result<Instant, StoreError> {
    Instant::from_unix_seconds(seconds).ok_or_else(|| corrupt(format!("instant {seconds}")))
}

pub(crate) fn opt_instant(seconds: Option<i64>) -> Result<Option<Instant>, StoreError> {
    seconds.map(instant).transpose()
}

fn name(text: &str) -> Result<Name, StoreError> {
    Name::parse(text).map_err(|e| corrupt(format!("name {text:?}: {e}")))
}

fn abbreviation(text: Option<String>) -> Result<Option<Abbreviation>, StoreError> {
    text.map(|t| Abbreviation::parse(&t).map_err(|e| corrupt(format!("abbreviation {t:?}: {e}"))))
        .transpose()
}

pub(crate) fn id(raw: i64) -> Result<u64, StoreError> {
    u64::try_from(raw).map_err(|_| corrupt(format!("id {raw}")))
}

/// An ID as SQLite stores it.
pub(crate) fn sql_id(id: u64) -> i64 {
    i64::try_from(id).expect("IDs stay below i64::MAX")
}

/// Runs `sql` and maps every row; the first mapping error ends it.
pub(crate) fn rows<T>(
    conn: &Connection,
    sql: &str,
    params: impl Params,
    map: impl Fn(&Row<'_>) -> Result<T, StoreError>,
) -> Result<Vec<T>, StoreError> {
    let mut stmt = conn.prepare(sql)?;
    let mut rows = stmt.query(params)?;
    let mut out = Vec::new();
    while let Some(row) = rows.next()? {
        out.push(map(row)?);
    }
    Ok(out)
}

pub(crate) const CLIENT_COLUMNS: &str =
    "id, name, round_unit_min, round_direction, round_level, archived_at, created_at, abbreviation";

pub(crate) fn client(r: &Row<'_>) -> Result<Client, StoreError> {
    let unit: u32 = r.get(2)?;
    let direction: String = r.get(3)?;
    let level: String = r.get(4)?;
    Ok(Client {
        id: ClientId::new(id(r.get(0)?)?),
        name: name(&r.get::<_, String>(1)?)?,
        abbreviation: abbreviation(r.get(7)?)?,
        rule: RoundingRule {
            unit: RoundingUnit::from_minutes(unit)
                .ok_or_else(|| corrupt(format!("rounding unit {unit}")))?,
            direction: RoundingDirection::parse(&direction)
                .ok_or_else(|| corrupt(format!("direction {direction:?}")))?,
            level: RoundingLevel::parse(&level)
                .ok_or_else(|| corrupt(format!("level {level:?}")))?,
        },
        archived_at: opt_instant(r.get(5)?)?,
        created_at: instant(r.get(6)?)?,
    })
}

pub(crate) const PROJECT_COLUMNS: &str =
    "id, client_id, name, archived_at, created_at, abbreviation";

pub(crate) fn project(r: &Row<'_>) -> Result<Project, StoreError> {
    Ok(Project {
        id: ProjectId::new(id(r.get(0)?)?),
        client: ClientId::new(id(r.get(1)?)?),
        name: name(&r.get::<_, String>(2)?)?,
        abbreviation: abbreviation(r.get(5)?)?,
        archived_at: opt_instant(r.get(3)?)?,
        created_at: instant(r.get(4)?)?,
    })
}

pub(crate) const TASK_COLUMNS: &str = "id, project_id, name, archived_at, created_at, abbreviation";

pub(crate) fn task(r: &Row<'_>) -> Result<Task, StoreError> {
    Ok(Task {
        id: TaskId::new(id(r.get(0)?)?),
        project: ProjectId::new(id(r.get(1)?)?),
        name: name(&r.get::<_, String>(2)?)?,
        abbreviation: abbreviation(r.get(5)?)?,
        archived_at: opt_instant(r.get(3)?)?,
        created_at: instant(r.get(4)?)?,
    })
}

pub(crate) const ENTRY_COLUMNS: &str =
    "id, project_id, task_id, start_utc, end_utc, note, created_at, updated_at";

pub(crate) fn entry(r: &Row<'_>) -> Result<Entry, StoreError> {
    let note: Option<String> = r.get(5)?;
    let note = match note {
        None => None,
        Some(text) => Some(
            Note::parse(&text)
                .ok()
                .flatten()
                .ok_or_else(|| corrupt(format!("note {text:?}")))?,
        ),
    };
    Ok(Entry {
        id: EntryId::new(id(r.get(0)?)?),
        project: ProjectId::new(id(r.get(1)?)?),
        task: r
            .get::<_, Option<i64>>(2)?
            .map(id)
            .transpose()?
            .map(TaskId::new),
        start: instant(r.get(3)?)?,
        end: opt_instant(r.get(4)?)?,
        note,
        created_at: instant(r.get(6)?)?,
        updated_at: instant(r.get(7)?)?,
    })
}

/// The settings, starting from the defaults; unknown keys (from a newer version) are ignored.
pub(crate) fn settings(conn: &Connection) -> Result<Settings, StoreError> {
    let mut settings = Settings::default();
    for (key, value) in rows(conn, "SELECT key, value FROM setting", [], |r| {
        Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?))
    })? {
        let bad = || corrupt(format!("setting {key} = {value:?}"));
        match key.as_str() {
            keys::HOTKEY => settings.hotkey = Some(value.clone()),
            keys::DECIMAL_SEPARATOR => {
                settings.decimal_separator = DecimalSeparator::parse(&value).ok_or_else(bad)?
            }
            keys::RECENTS_N => settings.recents_n = value.parse().map_err(|_| bad())?,
            keys::BACKUP_DIR => settings.backup_dir = Some(value.clone()),
            keys::BACKUP_KEEP => settings.backup_keep = value.parse().map_err(|_| bad())?,
            _ => {}
        }
    }
    Ok(settings)
}

/// The ID counters; names this version doesn't use (e.g. "favorite") are ignored.
pub(crate) fn counters(conn: &Connection) -> Result<Counters, StoreError> {
    let mut counters = Counters::default();
    for (name, next) in rows(conn, "SELECT name, next_id FROM counter", [], |r| {
        Ok((r.get::<_, String>(0)?, id(r.get(1)?)?))
    })? {
        match name.as_str() {
            "client" => counters.next_client = next,
            "project" => counters.next_project = next,
            "task" => counters.next_task = next,
            "entry" => counters.next_entry = next,
            _ => {}
        }
    }
    Ok(counters)
}
