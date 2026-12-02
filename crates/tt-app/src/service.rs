//! One service per `Command` (spec R27, R29): each runs inside one write transaction, reads
//! what its rule needs through the named queries of `Db`, checks it with the pure helpers in
//! `tt_core::rules`, takes IDs from the counters (R31) and writes. The checks run in the same
//! order as they always did, so the same error comes first; nothing is written until all of
//! them pass. A service returns which parts of the data it changed (R30).

mod catalog;
mod tracking;

use tt_core::{Command, Ctx};
use tt_store::Db;

use crate::AppError;

/// Which parts of the data a command changed (R30). Empty when it changed nothing.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct Changes {
    /// Time entries: added, stopped, edited or deleted.
    pub entries: bool,
    /// Clients, projects or tasks: created, renamed, archived or unarchived.
    pub catalog: bool,
    /// The settings.
    pub settings: bool,
}

impl Changes {
    pub const ENTRIES: Changes = Changes {
        entries: true,
        catalog: false,
        settings: false,
    };
    pub const CATALOG: Changes = Changes {
        entries: false,
        catalog: true,
        settings: false,
    };
    pub const SETTINGS: Changes = Changes {
        entries: false,
        catalog: false,
        settings: true,
    };

    pub fn is_empty(&self) -> bool {
        *self == Changes::default()
    }

    /// The names of the changed parts, in a fixed order: `entries`, `catalog`, `settings`.
    pub fn names(&self) -> Vec<&'static str> {
        [
            (self.entries, "entries"),
            (self.catalog, "catalog"),
            (self.settings, "settings"),
        ]
        .into_iter()
        .filter_map(|(changed, name)| changed.then_some(name))
        .collect()
    }

    fn when(self, changed: bool) -> Changes {
        if changed { self } else { Changes::default() }
    }
}

/// Runs the service for `cmd` on `db`, inside the caller's write transaction.
pub(crate) fn run(db: &Db<'_>, ctx: &Ctx, cmd: &Command) -> Result<Changes, AppError> {
    match cmd {
        Command::CreateClient {
            name,
            abbreviation,
            rule,
        } => catalog::create_client(db, ctx, (name, abbreviation.as_deref()), *rule),
        Command::UpdateClient {
            id,
            name,
            abbreviation,
            rule,
        } => catalog::update_client(db, *id, (name, abbreviation.as_deref()), *rule),
        Command::ArchiveClient { id } => catalog::archive_client(db, ctx, *id),
        Command::UnarchiveClient { id } => catalog::unarchive_client(db, *id),
        Command::CreateProject {
            client,
            name,
            abbreviation,
        } => catalog::create_project(db, ctx, *client, (name, abbreviation.as_deref())),
        Command::UpdateProject {
            id,
            name,
            abbreviation,
        } => catalog::update_project(db, *id, (name, abbreviation.as_deref())),
        Command::ArchiveProject { id } => catalog::archive_project(db, ctx, *id),
        Command::UnarchiveProject { id } => catalog::unarchive_project(db, *id),
        Command::CreateTask {
            project,
            name,
            abbreviation,
        } => catalog::create_task(db, ctx, *project, (name, abbreviation.as_deref())),
        Command::UpdateTask {
            id,
            name,
            abbreviation,
        } => catalog::update_task(db, *id, (name, abbreviation.as_deref())),
        Command::UpdateSettings { settings } => catalog::update_settings(db, settings),
        Command::Start { project, task } => tracking::start(db, ctx, *project, task),
        Command::Stop { at } => tracking::stop(db, ctx, *at),
        Command::AddEntry {
            project,
            task,
            start,
            end,
            note,
        } => tracking::add_entry(db, ctx, *project, task, (*start, *end), note.as_deref()),
        Command::EditEntry {
            id,
            project,
            task,
            start,
            end,
            note,
        } => tracking::edit_entry(
            db,
            ctx,
            tracking::Edit {
                id: *id,
                project: *project,
                task,
                start: *start,
                end: *end,
                note: note.as_deref(),
            },
        ),
        Command::DeleteEntry { id } => tracking::delete_entry(db, *id),
    }
}
