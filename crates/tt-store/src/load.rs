//! Loads the whole `State` (spec §2 "Whole world in memory"). The caller runs
//! `State::check_invariants` on the result. Goes with the Decider (changes/2026-12-02-simplify-core).

use tt_core::{Catalog, Entries, State};

use crate::rows::{
    self, CLIENT_COLUMNS, ENTRY_COLUMNS, PROJECT_COLUMNS, TASK_COLUMNS, client, entry, project,
    task,
};
use crate::{Store, StoreError};

impl Store {
    pub fn load(&self) -> Result<State, StoreError> {
        let conn = &self.conn;
        let catalog = Catalog::from_parts(
            rows::rows(
                conn,
                &format!("SELECT {CLIENT_COLUMNS} FROM client"),
                [],
                client,
            )?,
            rows::rows(
                conn,
                &format!("SELECT {PROJECT_COLUMNS} FROM project"),
                [],
                project,
            )?,
            rows::rows(conn, &format!("SELECT {TASK_COLUMNS} FROM task"), [], task)?,
            rows::settings(conn)?,
        );
        let entries = rows::rows(
            conn,
            &format!("SELECT {ENTRY_COLUMNS} FROM time_entry"),
            [],
            entry,
        )?;
        Ok(State::from_parts(
            catalog,
            rows::counters(conn)?,
            Entries::from_parts(entries),
        ))
    }
}
