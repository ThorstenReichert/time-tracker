//! The imperative shell: owns the store behind one lock, executes `Command`s through the
//! services and tells the subscribers what changed. Shared by every driver. The business
//! rules are the pure helpers in `tt_core::rules`; the services here only read, call them and
//! write, all in one transaction per command (spec R29). The driver builds `Ctx`; tt-app
//! never reads the clock or the time zone.

mod check;
mod error;
mod paths;
mod service;
mod startup;

use std::path::PathBuf;
use std::sync::{Mutex, MutexGuard};

use jiff::civil;
use tt_core::read::{
    self, ArchivedClient, ComboRow, EntryRow, NameCheck, Overview, TaskMatches, TaskTotalsClient,
};
use tt_core::{Catalog, ClientId, Command, Ctx, Entry, EntryId, ProjectId, Snapshot};
use tt_store::{Db, DbLock, MIGRATIONS, Migration, Store, StoreError};

pub use error::AppError;
pub use paths::{app_data_dir, default_backup_dir, live_db_path};
pub use service::Changes;

/// Where and how to open the database.
#[derive(Debug, Clone)]
pub struct AppConfig {
    pub db_path: PathBuf,
    /// Overrides the backup folder (otherwise the `backup_dir` setting, else
    /// `<db dir>/backups`). tt-cli sets it, so scratch databases never back up elsewhere.
    pub backup_dir_override: Option<PathBuf>,
    /// The migrations to apply; tests pass extra ones.
    pub migrations: &'static [Migration],
}

impl AppConfig {
    pub fn new(db_path: impl Into<PathBuf>) -> Self {
        Self {
            db_path: db_path.into(),
            backup_dir_override: None,
            migrations: MIGRATIONS,
        }
    }
}

/// Whether the app accepts writes, and anything the user should know about.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AppStatus {
    /// `None` when ready; otherwise why writes are refused.
    pub broken: Option<String>,
    /// Problems that don't stop the app, e.g. a backup that failed.
    pub warnings: Vec<String>,
}

type Subscriber = Box<dyn Fn(&Changes) + Send + Sync>;

enum Inner {
    Ready { store: Store },
    Broken { reason: String },
}

pub struct App {
    inner: Mutex<Inner>,
    warnings: Vec<String>,
    subscribers: Mutex<Vec<Subscriber>>,
    // Held for the lifetime of the app: one process per database file. `None` only for an
    // in-memory database.
    _lock: Option<DbLock>,
}

impl App {
    /// Runs the startup sequence (spec §2): lock → backup if the database exists →
    /// migrations → check the stored data's invariants. Only a lock held by another process
    /// is an error; any later failure gives an app that is [`AppStatus::broken`].
    pub fn open(config: AppConfig, ctx: &Ctx) -> Result<App, AppError> {
        startup::open(config, ctx)
    }

    /// An app on a fresh in-memory database, for tests: no file, no lock, no backup.
    #[cfg(feature = "test-support")]
    pub fn open_in_memory() -> Result<App, AppError> {
        let store = Store::open_in_memory(MIGRATIONS)?;
        Ok(App::new(Inner::Ready { store }, Vec::new(), None))
    }

    fn new(inner: Inner, warnings: Vec<String>, lock: Option<DbLock>) -> App {
        App {
            inner: Mutex::new(inner),
            warnings,
            subscribers: Mutex::new(Vec::new()),
            _lock: lock,
        }
    }

    /// Executes a command through its service, in one write transaction (R29): all of it is
    /// written, or nothing. Then, in debug builds and tests, the stored data is checked
    /// against the invariants (R32); a failure is a bug and panics. Then the subscribers
    /// learn what changed, unless nothing did.
    pub fn execute(&self, ctx: &Ctx, cmd: Command) -> Result<Changes, AppError> {
        let mut inner = self.lock();
        let Inner::Ready { store } = &mut *inner else {
            return Err(self.broken_error(&inner));
        };
        let changes = store.write(|db| service::run(db, ctx, &cmd))?;
        if cfg!(debug_assertions) {
            match store.read(check::check_stored) {
                Ok(()) => {}
                Err(check::CheckError::Invalid(v)) => {
                    panic!("the stored data after {cmd:?} fails the check: {v}")
                }
                Err(check::CheckError::Store(e)) => {
                    panic!("the stored data after {cmd:?} could not be checked: {e}")
                }
            }
        }
        if !changes.is_empty() {
            for subscriber in self.subscribers.lock().expect("subscribers lock").iter() {
                subscriber(&changes);
            }
        }
        Ok(changes)
    }

    /// Registers a callback for what every successful command changed. It is called under
    /// the app lock, in command order, so it must be quick (e.g. send on a channel) and must
    /// not call back into the app.
    pub fn subscribe(&self, subscriber: impl Fn(&Changes) + Send + Sync + 'static) {
        self.subscribers
            .lock()
            .expect("subscribers lock")
            .push(Box::new(subscriber));
    }

    pub fn status(&self) -> AppStatus {
        let broken = match &*self.lock() {
            Inner::Ready { .. } => None,
            Inner::Broken { reason } => Some(reason.clone()),
        };
        AppStatus {
            broken,
            warnings: self.warnings.clone(),
        }
    }

    // Reads take the same lock and run in one read transaction, so they never see a
    // half-applied command.

    pub fn catalog(&self) -> Result<Catalog, AppError> {
        self.read(|db| db.catalog())
    }

    /// Everything stored (tests and the tt-cli `state` command).
    pub fn snapshot(&self) -> Result<Snapshot, AppError> {
        self.read(|db| {
            Ok(Snapshot {
                catalog: db.catalog()?,
                entries: db.all_entries()?,
            })
        })
    }

    /// The running entry with its names; its duration counts up to `ctx.now`.
    pub fn running(&self, ctx: &Ctx) -> Result<Option<EntryRow>, AppError> {
        self.read(|db| match db.running()? {
            Some(e) => Ok(read::entry_row(&db.catalog()?, &e, ctx.now)),
            None => Ok(None),
        })
    }

    /// One entry with its names, e.g. the one an overlap error names.
    pub fn entry(&self, ctx: &Ctx, id: EntryId) -> Result<Option<EntryRow>, AppError> {
        self.read(|db| match db.entry(id)? {
            Some(e) => Ok(read::entry_row(&db.catalog()?, &e, ctx.now)),
            None => Ok(None),
        })
    }

    pub fn daily_overview(&self, ctx: &Ctx, date: civil::Date) -> Result<Overview, AppError> {
        let (from, to) = read::day_bounds(date, &ctx.tz)?;
        self.read(|db| {
            let entries = db.started_between(from, to)?;
            let entries: Vec<&Entry> = entries.iter().collect();
            let catalog = db.catalog()?;
            Ok(read::daily_overview(
                &catalog, &entries, ctx.now, &ctx.tz, date,
            ))
        })
    }

    pub fn day_entries(&self, ctx: &Ctx, date: civil::Date) -> Result<Vec<EntryRow>, AppError> {
        let (from, to) = read::day_bounds(date, &ctx.tz)?;
        self.read(|db| {
            let entries = db.started_between(from, to)?;
            let entries: Vec<&Entry> = entries.iter().collect();
            let catalog = db.catalog()?;
            Ok(read::day_entries(
                &catalog, &entries, ctx.now, &ctx.tz, date,
            ))
        })
    }

    pub fn recents(&self) -> Result<Vec<ComboRow>, AppError> {
        self.read(|db| {
            let catalog = db.catalog()?;
            let n = catalog.settings().recents_n as usize;
            Ok(read::recents(&catalog, &db.recent_combos()?, n))
        })
    }

    pub fn quick_switch(&self, query: &str) -> Result<Vec<ComboRow>, AppError> {
        self.read(|db| {
            let catalog = db.catalog()?;
            let recents =
                read::recent_combos(&catalog, &db.recent_combos()?, read::QUICK_SWITCH_RECENCY);
            Ok(read::quick_switch(&catalog, &recents, query))
        })
    }

    /// The New project dialog's check while typing (R2c).
    pub fn project_name_check(
        &self,
        client: ClientId,
        name: &str,
        abbreviation: Option<&str>,
    ) -> Result<NameCheck<ProjectId>, AppError> {
        self.read(|db| {
            let catalog = db.catalog()?;
            Ok(read::project_name_check(
                &catalog,
                client,
                name,
                abbreviation,
            ))
        })
    }

    /// The New client dialog's check while typing (R2i).
    pub fn client_name_check(
        &self,
        name: &str,
        abbreviation: Option<&str>,
    ) -> Result<NameCheck<ClientId>, AppError> {
        self.read(|db| Ok(read::client_name_check(&db.catalog()?, name, abbreviation)))
    }

    /// The Archive view: archived clients and archived projects by client, with the projects'
    /// active periods (R2e, R2j).
    pub fn archive_view(&self, ctx: &Ctx) -> Result<Vec<ArchivedClient>, AppError> {
        self.read(|db| {
            let catalog = db.catalog()?;
            Ok(read::archive_view(&catalog, &db.start_spans()?, &ctx.tz))
        })
    }

    /// All-time totals per active task (R26). A running entry counts up to `ctx.now`.
    pub fn task_totals(&self, ctx: &Ctx) -> Result<Vec<TaskTotalsClient>, AppError> {
        self.read(|db| {
            let catalog = db.catalog()?;
            let running_task = db.running()?.and_then(|e| e.task);
            Ok(read::task_totals(
                &catalog,
                &db.task_totals(ctx.now)?,
                running_task,
            ))
        })
    }

    pub fn task_matches(&self, project: ProjectId, text: &str) -> Result<TaskMatches, AppError> {
        self.read(|db| Ok(read::task_matches(&db.catalog()?, project, text)))
    }

    /// Runs `f` on a read transaction; a database error is an [`AppError::Read`].
    fn read<T>(&self, f: impl FnOnce(&Db<'_>) -> Result<T, StoreError>) -> Result<T, AppError> {
        let inner = self.lock();
        match &*inner {
            Inner::Ready { store } => store.read(f).map_err(AppError::Read),
            Inner::Broken { .. } => Err(self.broken_error(&inner)),
        }
    }

    fn lock(&self) -> MutexGuard<'_, Inner> {
        // With panic = "abort" a panic never unwinds, so the lock can't be poisoned.
        self.inner.lock().expect("app lock")
    }

    fn broken_error(&self, inner: &Inner) -> AppError {
        match inner {
            Inner::Broken { reason } => AppError::Broken(reason.clone()),
            Inner::Ready { .. } => unreachable!("only called when broken"),
        }
    }
}
