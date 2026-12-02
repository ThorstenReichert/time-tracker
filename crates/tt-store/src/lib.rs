//! SQLite persistence for the time tracker: migrations, the named queries and writes of
//! [`Db`] inside [`Store::read`] and [`Store::write`], and backups. No business rules: the
//! services in tt-app decide; the SQL constraints are only a backstop.

mod apply;
mod backup;
mod db;
mod load;
mod lock;
mod migrate;
mod raw_setting;
mod rows;

use std::path::{Path, PathBuf};

use rusqlite::{Connection, TransactionBehavior};
use thiserror::Error;

pub use backup::{BACKUP_PREFIX, backup_file_name, prune_backups};
pub use db::{Db, IdKind};
pub use lock::DbLock;
pub use migrate::{MIGRATIONS, Migration};
pub use raw_setting::raw_setting;

/// Setting keys in the `setting` table.
pub mod keys {
    pub const HOTKEY: &str = "hotkey";
    pub const DECIMAL_SEPARATOR: &str = "decimal_separator";
    pub const RECENTS_N: &str = "recents_n";
    pub const BACKUP_DIR: &str = "backup_dir";
    pub const BACKUP_KEEP: &str = "backup_keep";
}

#[derive(Debug, Error)]
pub enum StoreError {
    #[error("database error: {0}")]
    Sqlite(#[from] rusqlite::Error),
    #[error("file error: {0}")]
    Io(#[from] std::io::Error),
    #[error("the database {0} is in use by another process")]
    Locked(PathBuf),
    /// The database holds a value the core can't represent.
    #[error("unreadable data: {0}")]
    Corrupt(String),
    /// An update or delete found no row, so the database and the in-memory state differ.
    #[error("{0} {1} is missing in the database")]
    RowMissing(&'static str, u64),
    #[error("the database has migration {0}, which this version doesn't know")]
    UnknownMigration(i64),
}

/// What [`Store::open`] found.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct OpenInfo {
    /// The database file existed before this open.
    pub existed: bool,
    /// Migrations not yet applied.
    pub pending_migrations: usize,
}

/// An open database. One per process and file (see [`DbLock`]).
pub struct Store {
    conn: Connection,
    path: PathBuf,
    migrations: &'static [Migration],
}

impl Store {
    /// Opens (or creates) the database without migrating it, so the caller can take a backup
    /// first (spec §2 "Startup order").
    pub fn open(
        path: &Path,
        migrations: &'static [Migration],
    ) -> Result<(Store, OpenInfo), StoreError> {
        let existed = path.exists();
        let conn = Connection::open(path)?;
        conn.pragma_update(None, "journal_mode", "WAL")?;
        conn.pragma_update(None, "foreign_keys", true)?;
        conn.pragma_update(None, "synchronous", "FULL")?;
        let store = Store {
            conn,
            path: path.to_path_buf(),
            migrations,
        };
        let pending_migrations = store.pending_migrations()?.len();
        Ok((
            store,
            OpenInfo {
                existed,
                pending_migrations,
            },
        ))
    }

    /// A migrated database in memory, for tests: no file, no lock, no backup.
    pub fn open_in_memory(migrations: &'static [Migration]) -> Result<Store, StoreError> {
        let conn = Connection::open_in_memory()?;
        conn.pragma_update(None, "foreign_keys", true)?;
        let mut store = Store {
            conn,
            path: PathBuf::from(":memory:"),
            migrations,
        };
        store.migrate()?;
        Ok(store)
    }

    pub fn path(&self) -> &Path {
        &self.path
    }

    /// Runs `f` on a consistent view of the database: a read transaction that is rolled back
    /// at the end, so nothing `f` does is kept.
    pub fn read<T, E: From<StoreError>>(
        &self,
        f: impl FnOnce(&Db<'_>) -> Result<T, E>,
    ) -> Result<T, E> {
        let tx = self
            .conn
            .unchecked_transaction()
            .map_err(StoreError::from)?;
        f(&Db::new(&tx))
    }

    /// Runs `f` in one write transaction (R29): committed if `f` returns `Ok`, rolled back
    /// if it returns `Err` or the commit fails, so a command writes all or nothing.
    pub fn write<T, E: From<StoreError>>(
        &mut self,
        f: impl FnOnce(&Db<'_>) -> Result<T, E>,
    ) -> Result<T, E> {
        let tx = self
            .conn
            .transaction_with_behavior(TransactionBehavior::Immediate)
            .map_err(StoreError::from)?;
        let out = f(&Db::new(&tx))?;
        tx.commit().map_err(StoreError::from)?;
        Ok(out)
    }
}
