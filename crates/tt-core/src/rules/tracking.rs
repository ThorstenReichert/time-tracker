//! Tracking rules: start/stop/switch (R4, R5), entries after the fact and edits (R10, R11),
//! validation (R12) and notes (R13). The caller looks up the running entry and the first
//! overlapping entry (R12) and passes them in, so these functions stay pure.

use super::catalog::{Naming, new_task};
use crate::{Catalog, Combo, DomainError, Entry, Instant, Note, ProjectId, TaskChoice, TaskId};

/// The task part of a checked combo.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ComboTask {
    None,
    Existing(TaskId),
    /// The command creates the task (R3); the caller gives it the next task ID.
    New(Naming),
}

/// A combo checked against the catalog.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ResolvedCombo {
    pub project: ProjectId,
    pub task: ComboTask,
}

impl ResolvedCombo {
    /// The combo, if it doesn't create a task.
    pub fn existing(&self) -> Option<Combo> {
        match self.task {
            ComboTask::None => Some(Combo {
                project: self.project,
                task: None,
            }),
            ComboTask::Existing(task) => Some(Combo {
                project: self.project,
                task: Some(task),
            }),
            ComboTask::New(_) => None,
        }
    }
}

/// Checks the combo of a new or edited entry. It must be active (R2b), unless it is the
/// edited entry's `current` combo: an entry may stay on an archived project. A new task is
/// checked like `CreateTask` without an abbreviation (R3).
pub fn resolve_combo(
    catalog: &Catalog,
    project: ProjectId,
    task: &TaskChoice,
    current: Option<Combo>,
) -> Result<ResolvedCombo, DomainError> {
    catalog
        .project(project)
        .ok_or(DomainError::UnknownProject(project))?;
    let task = match task {
        TaskChoice::NoTask => ComboTask::None,
        TaskChoice::Existing(id) => {
            let task = catalog.task(*id).ok_or(DomainError::UnknownTask(*id))?;
            if task.project != project {
                return Err(DomainError::TaskNotInProject { task: *id, project });
            }
            ComboTask::Existing(*id)
        }
        // `new_task` rejects an inactive project, so the archived check below has nothing to
        // add for a new task.
        TaskChoice::New(name) => ComboTask::New(new_task(catalog, project, (name, None))?),
    };
    let resolved = ResolvedCombo { project, task };
    if let Some(combo) = resolved.existing()
        && current != Some(combo)
        && let Some(item) = catalog.archived_in(project, combo.task)
    {
        return Err(DomainError::Archived { item });
    }
    Ok(resolved)
}

/// Whether `Start` on `resolved` finds that combo already running: then nothing happens.
pub fn is_running_combo(running: &Entry, resolved: &ResolvedCombo) -> bool {
    resolved.existing() == Some(running.combo())
}

/// How the running entry ends at `now`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StopOrDiscard {
    Stop {
        end: Instant,
    },
    /// It started in this very second: discarded instead of saved with zero length
    /// (plan.md "Zero-length running entry").
    Discard,
}

/// Ends the running entry at `now`. A clock that went back is rejected, not adjusted.
pub fn end_running_now(running: &Entry, now: Instant) -> Result<StopOrDiscard, DomainError> {
    if now < running.start {
        return Err(DomainError::EndNotAfterStart);
    }
    if now == running.start {
        return Ok(StopOrDiscard::Discard);
    }
    Ok(StopOrDiscard::Stop { end: now })
}

/// A typed stop time (R11) is never adjusted: it must lie after the start and not in the
/// future.
pub fn typed_stop(running: &Entry, now: Instant, end: Instant) -> Result<(), DomainError> {
    if end > now {
        return Err(DomainError::EndInFuture);
    }
    if end <= running.start {
        return Err(DomainError::EndNotAfterStart);
    }
    Ok(())
}

/// Only the running entry may stay open; giving it an end stops it (R11).
pub fn edit_end(current: &Entry, end: Option<Instant>) -> Result<(), DomainError> {
    if end.is_none() && !current.is_running() {
        return Err(DomainError::EndRequired);
    }
    Ok(())
}

/// R12: no start or end in the future, and the end after the start.
pub fn validate_interval(
    now: Instant,
    start: Instant,
    end: Option<Instant>,
) -> Result<(), DomainError> {
    if start > now {
        return Err(DomainError::StartInFuture);
    }
    if let Some(end) = end {
        if end > now {
            return Err(DomainError::EndInFuture);
        }
        if end <= start {
            return Err(DomainError::EndNotAfterStart);
        }
    }
    Ok(())
}

/// R12: the interval may not overlap another entry. `first_overlap` is the earliest entry
/// (by start) that overlaps it, as the caller looked it up.
pub fn no_overlap(first_overlap: Option<&Entry>) -> Result<(), DomainError> {
    match first_overlap {
        Some(other) => Err(DomainError::Overlap {
            with: other.id,
            start: other.start,
            end: other.end,
        }),
        None => Ok(()),
    }
}

/// R13: a blank note means none.
pub fn parse_note(note: Option<&str>) -> Result<Option<Note>, DomainError> {
    note.map(Note::parse).transpose().map(Option::flatten)
}

/// Whether an edit changes nothing: then nothing is written.
pub fn edit_is_unchanged(
    current: &Entry,
    resolved: &ResolvedCombo,
    (start, end): (Instant, Option<Instant>),
    note: Option<&Note>,
) -> bool {
    resolved.existing() == Some(current.combo())
        && (current.start, current.end) == (start, end)
        && current.note.as_ref() == note
}
