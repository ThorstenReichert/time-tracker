//! Given / when / then on an in-memory database, for the rule tests ported from tt-core's
//! `decide_*` tests (changes/2026-12-02-simplify-core, plan step 3).
//!
//! A `World` is the list of commands that built it. Every `when` replays them into a fresh
//! in-memory app, so one world can be tried with several commands, as a `State` could.
#![allow(dead_code)] // each test binary uses a different part

use tt_app::{App, AppError, Changes};
use tt_core::{Catalog, Command, Ctx, DomainError, Entry, EntryId, Snapshot};

#[derive(Debug, Clone, Default)]
pub struct World {
    steps: Vec<(Ctx, Command)>,
}

impl World {
    /// No clients, no entries.
    pub fn empty() -> World {
        World::default()
    }

    /// An app holding this world.
    pub fn app(&self) -> App {
        let app = App::open_in_memory().unwrap();
        for (ctx, cmd) in &self.steps {
            if let Err(e) = app.execute_v2(ctx, cmd.clone()) {
                panic!("building the world: {cmd:?} failed: {e}");
            }
        }
        app
    }

    pub fn snapshot(&self) -> Snapshot {
        self.app().snapshot_v2().unwrap()
    }
}

/// The world after `cmds`, all at `ctx`. Every command must succeed.
pub fn run(world: World, ctx: &Ctx, cmds: impl IntoIterator<Item = Command>) -> World {
    let mut world = world;
    world
        .steps
        .extend(cmds.into_iter().map(|cmd| (ctx.clone(), cmd)));
    // Fail here, at the step that breaks, not in a later `when`.
    world.app();
    world
}

/// Executes `cmd` on `world`: what changed and the data afterwards, or the rule that
/// rejected it. A rejected command and an empty `Changes` must leave the data as it was.
pub fn when(world: &World, ctx: &Ctx, cmd: Command) -> Result<(Changes, Snapshot), DomainError> {
    let app = world.app();
    let before = app.snapshot_v2().unwrap();
    match app.execute_v2(ctx, cmd) {
        Ok(changes) => {
            let after = app.snapshot_v2().unwrap();
            if changes.is_empty() {
                assert_eq!(after, before, "no changes, but the data changed");
            } else {
                assert_ne!(after, before, "{changes:?}, but the data didn't change");
            }
            Ok((changes, after))
        }
        Err(AppError::Domain(e)) => {
            assert_eq!(app.snapshot_v2().unwrap(), before, "rejected, but written");
            Err(e)
        }
        Err(other) => panic!("not a rule error: {other}"),
    }
}

/// Lookups on a snapshot, named like the old `State` ones.
pub trait SnapshotExt {
    fn catalog(&self) -> &Catalog;
    fn entry(&self, id: EntryId) -> Option<&Entry>;
    fn running(&self) -> Option<&Entry>;
}

impl SnapshotExt for Snapshot {
    fn catalog(&self) -> &Catalog {
        &self.catalog
    }

    fn entry(&self, id: EntryId) -> Option<&Entry> {
        self.entries.iter().find(|e| e.id == id)
    }

    fn running(&self) -> Option<&Entry> {
        self.entries.iter().find(|e| e.is_running())
    }
}
