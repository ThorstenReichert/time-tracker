//! `Db`: the named queries and writes on one connection or transaction (spec R28–R31). No
//! business rules: tt-app's services decide what to read and write. Reads parse into the
//! core's types; writes report a missing row as `StoreError::RowMissing`.

use std::collections::BTreeMap;

use rusqlite::{Connection, OptionalExtension, params};
use tt_core::{
    Abbreviation, Catalog, Client, ClientId, Combo, Counters, Entry, EntryId, Instant, Name,
    Project, ProjectId, RoundingRule, Settings, Task, TaskId, TaskTotal,
};

use crate::rows::{
    self, CLIENT_COLUMNS, ENTRY_COLUMNS, PROJECT_COLUMNS, TASK_COLUMNS, corrupt, id, instant,
    sql_id,
};
use crate::{StoreError, keys};

/// The kinds of item that get an ID from the `counter` table (R31).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum IdKind {
    Client,
    Project,
    Task,
    Entry,
}

impl IdKind {
    const fn counter(self) -> &'static str {
        match self {
            IdKind::Client => "client",
            IdKind::Project => "project",
            IdKind::Task => "task",
            IdKind::Entry => "entry",
        }
    }
}

/// The database as the services and reads see it: a connection inside [`Store::read`] or a
/// transaction inside [`Store::write`].
///
/// [`Store::read`]: crate::Store::read
/// [`Store::write`]: crate::Store::write
pub struct Db<'c> {
    conn: &'c Connection,
}

/// Fails if an update or delete hit no row.
fn expect_one(changed: usize, table: &'static str, id: u64) -> Result<(), StoreError> {
    if changed == 1 {
        Ok(())
    } else {
        Err(StoreError::RowMissing(table, id))
    }
}

/// An abbreviation as stored: its text, or NULL for none (R24).
fn abbr(abbreviation: Option<&Abbreviation>) -> Option<&str> {
    abbreviation.map(Abbreviation::as_str)
}

type EntryParams<'a> = (
    i64,
    i64,
    Option<i64>,
    i64,
    Option<i64>,
    Option<&'a str>,
    i64,
    i64,
);

fn entry_params(entry: &Entry) -> EntryParams<'_> {
    (
        sql_id(entry.id.get()),
        sql_id(entry.project.get()),
        entry.task.map(|t| sql_id(t.get())),
        entry.start.unix_seconds(),
        entry.end.map(|e| e.unix_seconds()),
        entry.note.as_ref().map(|n| n.as_str()),
        entry.created_at.unix_seconds(),
        entry.updated_at.unix_seconds(),
    )
}

impl<'c> Db<'c> {
    pub(crate) fn new(conn: &'c Connection) -> Self {
        Self { conn }
    }

    fn entries(
        &self,
        filter: &str,
        params: impl rusqlite::Params,
    ) -> Result<Vec<Entry>, StoreError> {
        rows::rows(
            self.conn,
            &format!("SELECT {ENTRY_COLUMNS} FROM time_entry {filter}"),
            params,
            rows::entry,
        )
    }

    // ---- Reads ----

    /// Clients, projects, tasks and settings: small, loaded whole for every call.
    pub fn catalog(&self) -> Result<Catalog, StoreError> {
        let conn = self.conn;
        Ok(Catalog::from_parts(
            rows::rows(
                conn,
                &format!("SELECT {CLIENT_COLUMNS} FROM client"),
                [],
                rows::client,
            )?,
            rows::rows(
                conn,
                &format!("SELECT {PROJECT_COLUMNS} FROM project"),
                [],
                rows::project,
            )?,
            rows::rows(
                conn,
                &format!("SELECT {TASK_COLUMNS} FROM task"),
                [],
                rows::task,
            )?,
            rows::settings(conn)?,
        ))
    }

    /// The next IDs (the `counter` table).
    pub fn counters(&self) -> Result<Counters, StoreError> {
        rows::counters(self.conn)
    }

    pub fn settings(&self) -> Result<Settings, StoreError> {
        rows::settings(self.conn)
    }

    /// The running entry, if any (R4).
    pub fn running(&self) -> Result<Option<Entry>, StoreError> {
        Ok(self
            .entries("WHERE end_utc IS NULL ORDER BY start_utc, id LIMIT 1", [])?
            .pop())
    }

    pub fn entry(&self, id: EntryId) -> Result<Option<Entry>, StoreError> {
        Ok(self.entries("WHERE id = ?1", [sql_id(id.get())])?.pop())
    }

    /// The earliest entry (by start) whose interval overlaps `[start, end)`, leaving out
    /// `except` (R12). `end: None` means open-ended, and a running entry is open-ended too.
    /// Intervals are half-open, so sharing a boundary is no overlap.
    pub fn first_overlap(
        &self,
        start: Instant,
        end: Option<Instant>,
        except: Option<EntryId>,
    ) -> Result<Option<Entry>, StoreError> {
        Ok(self
            .entries(
                "WHERE (?2 IS NULL OR start_utc < ?2)
                   AND (end_utc IS NULL OR end_utc > ?1)
                   AND (?3 IS NULL OR id <> ?3)
                 ORDER BY start_utc, id LIMIT 1",
                params![
                    start.unix_seconds(),
                    end.map(Instant::unix_seconds),
                    except.map(|e| sql_id(e.get())),
                ],
            )?
            .pop())
    }

    /// Entries that start in `[from, to)`, ordered by start (R18 step 1 assigns days by
    /// start).
    pub fn started_between(&self, from: Instant, to: Instant) -> Result<Vec<Entry>, StoreError> {
        if to <= from {
            return Ok(Vec::new());
        }
        self.entries(
            "WHERE start_utc >= ?1 AND start_utc < ?2 ORDER BY start_utc, id",
            [from.unix_seconds(), to.unix_seconds()],
        )
    }

    /// Every distinct combo that has entries, by its latest start, newest first (R7). The
    /// read model keeps the active ones.
    pub fn recent_combos(&self) -> Result<Vec<Combo>, StoreError> {
        rows::rows(
            self.conn,
            "SELECT project_id, task_id FROM time_entry
             GROUP BY project_id, task_id
             ORDER BY MAX(start_utc) DESC, MAX(id) DESC",
            [],
            |r| {
                Ok(Combo {
                    project: ProjectId::new(id(r.get(0)?)?),
                    task: r
                        .get::<_, Option<i64>>(1)?
                        .map(id)
                        .transpose()?
                        .map(TaskId::new),
                })
            },
        )
    }

    /// The first and the last start of each project's entries (R2e). Projects without
    /// entries are missing.
    pub fn start_spans(&self) -> Result<BTreeMap<ProjectId, (Instant, Instant)>, StoreError> {
        Ok(rows::rows(
            self.conn,
            "SELECT project_id, MIN(start_utc), MAX(start_utc) FROM time_entry GROUP BY project_id",
            [],
            |r| {
                Ok((
                    ProjectId::new(id(r.get(0)?)?),
                    (instant(r.get(1)?)?, instant(r.get(2)?)?),
                ))
            },
        )?
        .into_iter()
        .collect())
    }

    /// The all-time total and the last booking per task (R26). A running entry counts up to
    /// `now`, and an entry never counts below zero. Tasks without entries are missing. The
    /// SQL sum mirrors `Entry::duration_until`; change both together.
    pub fn task_totals(&self, now: Instant) -> Result<BTreeMap<TaskId, TaskTotal>, StoreError> {
        Ok(rows::rows(
            self.conn,
            "SELECT task_id, SUM(MAX(COALESCE(end_utc, ?1) - start_utc, 0)), MAX(start_utc)
             FROM time_entry WHERE task_id IS NOT NULL GROUP BY task_id",
            [now.unix_seconds()],
            |r| {
                Ok((
                    TaskId::new(id(r.get(0)?)?),
                    TaskTotal {
                        seconds: r.get(1)?,
                        last_start: Some(instant(r.get(2)?)?),
                    },
                ))
            },
        )?
        .into_iter()
        .collect())
    }

    /// Calls `f` for every entry in start order, one row at a time, so the caller never holds
    /// all entries (R32).
    pub fn for_each_entry_by_start<E: From<StoreError>>(
        &self,
        mut f: impl FnMut(Entry) -> Result<(), E>,
    ) -> Result<(), E> {
        let mut stmt = self
            .conn
            .prepare(&format!(
                "SELECT {ENTRY_COLUMNS} FROM time_entry ORDER BY start_utc, id"
            ))
            .map_err(StoreError::from)?;
        let mut rows = stmt.query([]).map_err(StoreError::from)?;
        while let Some(row) = rows.next().map_err(StoreError::from)? {
            f(rows::entry(row)?)?;
        }
        Ok(())
    }

    /// All entries in start order (tests and the tt-cli `state` snapshot).
    pub fn all_entries(&self) -> Result<Vec<Entry>, StoreError> {
        self.entries("ORDER BY start_utc, id", [])
    }

    // ---- Writes ----

    /// Hands out the next ID of `kind` and moves its counter on, in the same transaction as
    /// the row that gets it, so an ID is never reused (R31).
    pub fn take_id(&self, kind: IdKind) -> Result<u64, StoreError> {
        let next: Option<i64> = self
            .conn
            .query_row(
                "UPDATE counter SET next_id = next_id + 1 WHERE name = ?1 RETURNING next_id - 1",
                [kind.counter()],
                |r| r.get(0),
            )
            .optional()?;
        id(next.ok_or_else(|| corrupt(format!("counter {} is missing", kind.counter())))?)
    }

    pub fn insert_client(&self, client: &Client) -> Result<(), StoreError> {
        self.conn.execute(
            "INSERT INTO client (id, name, round_unit_min, round_direction, round_level,
                                 archived_at, created_at, abbreviation)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)",
            params![
                sql_id(client.id.get()),
                client.name.as_str(),
                client.rule.unit.minutes(),
                client.rule.direction.as_str(),
                client.rule.level.as_str(),
                client.archived_at.map(Instant::unix_seconds),
                client.created_at.unix_seconds(),
                abbr(client.abbreviation.as_ref()),
            ],
        )?;
        Ok(())
    }

    pub fn update_client(
        &self,
        id: ClientId,
        name: &Name,
        abbreviation: Option<&Abbreviation>,
        rule: RoundingRule,
    ) -> Result<(), StoreError> {
        let changed = self.conn.execute(
            "UPDATE client SET name = ?2, round_unit_min = ?3, round_direction = ?4,
                               round_level = ?5, abbreviation = ?6
             WHERE id = ?1",
            params![
                sql_id(id.get()),
                name.as_str(),
                rule.unit.minutes(),
                rule.direction.as_str(),
                rule.level.as_str(),
                abbr(abbreviation),
            ],
        )?;
        expect_one(changed, "client", id.get())
    }

    /// Sets (`Some`) or clears (`None`) the client's `archived_at` (R2g).
    pub fn set_client_archived(&self, id: ClientId, at: Option<Instant>) -> Result<(), StoreError> {
        let changed = self.conn.execute(
            "UPDATE client SET archived_at = ?2 WHERE id = ?1",
            params![sql_id(id.get()), at.map(Instant::unix_seconds)],
        )?;
        expect_one(changed, "client", id.get())
    }

    pub fn insert_project(&self, project: &Project) -> Result<(), StoreError> {
        self.conn.execute(
            "INSERT INTO project (id, client_id, name, abbreviation, archived_at, created_at)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
            params![
                sql_id(project.id.get()),
                sql_id(project.client.get()),
                project.name.as_str(),
                abbr(project.abbreviation.as_ref()),
                project.archived_at.map(Instant::unix_seconds),
                project.created_at.unix_seconds(),
            ],
        )?;
        Ok(())
    }

    pub fn update_project(
        &self,
        id: ProjectId,
        name: &Name,
        abbreviation: Option<&Abbreviation>,
    ) -> Result<(), StoreError> {
        let changed = self.conn.execute(
            "UPDATE project SET name = ?2, abbreviation = ?3 WHERE id = ?1",
            params![sql_id(id.get()), name.as_str(), abbr(abbreviation)],
        )?;
        expect_one(changed, "project", id.get())
    }

    /// Sets (`Some`) or clears (`None`) the project's `archived_at` (R2a).
    pub fn set_project_archived(
        &self,
        id: ProjectId,
        at: Option<Instant>,
    ) -> Result<(), StoreError> {
        let changed = self.conn.execute(
            "UPDATE project SET archived_at = ?2 WHERE id = ?1",
            params![sql_id(id.get()), at.map(Instant::unix_seconds)],
        )?;
        expect_one(changed, "project", id.get())
    }

    pub fn insert_task(&self, task: &Task) -> Result<(), StoreError> {
        self.conn.execute(
            "INSERT INTO task (id, project_id, name, abbreviation, archived_at, created_at)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
            params![
                sql_id(task.id.get()),
                sql_id(task.project.get()),
                task.name.as_str(),
                abbr(task.abbreviation.as_ref()),
                task.archived_at.map(Instant::unix_seconds),
                task.created_at.unix_seconds(),
            ],
        )?;
        Ok(())
    }

    pub fn update_task(
        &self,
        id: TaskId,
        name: &Name,
        abbreviation: Option<&Abbreviation>,
    ) -> Result<(), StoreError> {
        let changed = self.conn.execute(
            "UPDATE task SET name = ?2, abbreviation = ?3 WHERE id = ?1",
            params![sql_id(id.get()), name.as_str(), abbr(abbreviation)],
        )?;
        expect_one(changed, "task", id.get())
    }

    /// Rewrites the settings table as a whole.
    pub fn write_settings(&self, settings: &Settings) -> Result<(), StoreError> {
        self.conn.execute("DELETE FROM setting", [])?;
        let mut insert = self
            .conn
            .prepare("INSERT INTO setting (key, value) VALUES (?1, ?2)")?;
        if let Some(hotkey) = &settings.hotkey {
            insert.execute(params![keys::HOTKEY, hotkey])?;
        }
        insert.execute(params![
            keys::DECIMAL_SEPARATOR,
            settings.decimal_separator.as_str()
        ])?;
        insert.execute(params![keys::RECENTS_N, settings.recents_n.to_string()])?;
        if let Some(dir) = &settings.backup_dir {
            insert.execute(params![keys::BACKUP_DIR, dir])?;
        }
        insert.execute(params![keys::BACKUP_KEEP, settings.backup_keep.to_string()])?;
        Ok(())
    }

    /// Inserts a running or a finished entry.
    pub fn insert_entry(&self, entry: &Entry) -> Result<(), StoreError> {
        self.conn.execute(
            "INSERT INTO time_entry (id, project_id, task_id, start_utc, end_utc, note,
                                     created_at, updated_at)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)",
            entry_params(entry),
        )?;
        Ok(())
    }

    /// Gives the running entry `id` its end.
    pub fn stop_entry(
        &self,
        id: EntryId,
        end: Instant,
        updated_at: Instant,
    ) -> Result<(), StoreError> {
        let changed = self.conn.execute(
            "UPDATE time_entry SET end_utc = ?2, updated_at = ?3
             WHERE id = ?1 AND end_utc IS NULL",
            params![
                sql_id(id.get()),
                end.unix_seconds(),
                updated_at.unix_seconds()
            ],
        )?;
        expect_one(changed, "running entry", id.get())
    }

    /// Replaces an entry's combo, times, note and timestamps.
    pub fn update_entry(&self, entry: &Entry) -> Result<(), StoreError> {
        let changed = self.conn.execute(
            "UPDATE time_entry SET project_id = ?2, task_id = ?3, start_utc = ?4, end_utc = ?5,
                                   note = ?6, created_at = ?7, updated_at = ?8
             WHERE id = ?1",
            entry_params(entry),
        )?;
        expect_one(changed, "entry", entry.id.get())
    }

    pub fn delete_entry(&self, id: EntryId) -> Result<(), StoreError> {
        let changed = self
            .conn
            .execute("DELETE FROM time_entry WHERE id = ?1", [sql_id(id.get())])?;
        expect_one(changed, "entry", id.get())
    }
}
