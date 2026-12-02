//! Time entries and what they are booked on. They live in the database only; the rules and
//! read models get the ones they need from its named queries (changes/2026-12-02-simplify-core).

use serde::{Deserialize, Serialize};

use crate::{EntryId, Instant, Note, ProjectId, TaskId};

/// A tracked interval `[start, end)` (half-open, so a switch shares a boundary without
/// overlapping). `end` is `None` while the entry is running.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Entry {
    pub id: EntryId,
    pub project: ProjectId,
    pub task: Option<TaskId>,
    pub start: Instant,
    pub end: Option<Instant>,
    pub note: Option<Note>,
    pub created_at: Instant,
    pub updated_at: Instant,
}

impl Entry {
    pub fn combo(&self) -> Combo {
        Combo {
            project: self.project,
            task: self.task,
        }
    }

    pub fn is_running(&self) -> bool {
        self.end.is_none()
    }

    /// Tracked seconds; a running entry counts up to `now` (R14).
    pub fn duration_until(&self, now: Instant) -> i64 {
        self.end.unwrap_or(now).seconds_since(self.start).max(0)
    }
}

/// What an entry is booked on: a project and optionally one of its tasks.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub struct Combo {
    pub project: ProjectId,
    pub task: Option<TaskId>,
}

/// What a task has been booked so far (R26).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct TaskTotal {
    /// Raw tracked seconds over all its entries; a running entry counts up to `now`.
    pub seconds: i64,
    /// The latest start of its entries, running or ended; `None` if it has none.
    pub last_start: Option<Instant>,
}
