//! Tracking commands as events, over the rules in `rules::tracking`.

use jiff::civil;

use super::catalog::task_row;
use crate::rules::tracking::{
    self as rules, ComboTask, ResolvedCombo, StopOrDiscard, end_running_now,
};
use crate::{
    Combo, Ctx, DomainError, Entry, EntryId, Event, Instant, ProjectId, State, TaskChoice,
    to_instant,
};

pub(super) fn start(
    state: &State,
    ctx: &Ctx,
    project: ProjectId,
    task: &TaskChoice,
) -> Result<Vec<Event>, DomainError> {
    let resolved = rules::resolve_combo(&state.catalog, project, task, None)?;
    let now = ctx.now;
    let mut events = Vec::new();

    let running = state.entries.running();
    if let Some(running) = running {
        if rules::is_running_combo(running, &resolved) {
            return Ok(events); // already running on this combo: nothing to do
        }
        events.push(end_event(running, end_running_now(running, now)?));
    }

    // The new entry runs from `now`; nothing else may still be open at or after `now`.
    rules::no_overlap(first_overlap(state, now, None, running.map(|r| r.id)))?;

    let combo = combo_with_task(state, ctx, resolved, &mut events);
    events.push(Event::EntryStarted {
        entry: Entry {
            id: state.counters.entry(),
            project: combo.project,
            task: combo.task,
            start: now,
            end: None,
            note: None,
            created_at: now,
            updated_at: now,
        },
    });
    Ok(events)
}

pub(super) fn stop(
    state: &State,
    ctx: &Ctx,
    at: Option<civil::DateTime>,
) -> Result<Vec<Event>, DomainError> {
    let running = state.entries.running().ok_or(DomainError::NotRunning)?;
    match at {
        None => Ok(vec![end_event(running, end_running_now(running, ctx.now)?)]),
        Some(local) => {
            let end = to_instant(&ctx.tz, local)?;
            rules::typed_stop(running, ctx.now, end)?;
            Ok(vec![Event::EntryStopped {
                id: running.id,
                end,
                updated_at: ctx.now,
            }])
        }
    }
}

pub(super) fn add_entry(
    state: &State,
    ctx: &Ctx,
    project: ProjectId,
    task: &TaskChoice,
    (start, end): (civil::DateTime, civil::DateTime),
    note: Option<&str>,
) -> Result<Vec<Event>, DomainError> {
    let resolved = rules::resolve_combo(&state.catalog, project, task, None)?;
    let (start, end) = (to_instant(&ctx.tz, start)?, to_instant(&ctx.tz, end)?);
    rules::validate_interval(ctx.now, start, Some(end))?;
    let note = rules::parse_note(note)?;
    rules::no_overlap(first_overlap(state, start, Some(end), None))?;

    let mut events = Vec::new();
    let combo = combo_with_task(state, ctx, resolved, &mut events);
    events.push(Event::EntryAdded {
        entry: Entry {
            id: state.counters.entry(),
            project: combo.project,
            task: combo.task,
            start,
            end: Some(end),
            note,
            created_at: ctx.now,
            updated_at: ctx.now,
        },
    });
    Ok(events)
}

pub(super) struct Edit<'a> {
    pub id: EntryId,
    pub project: ProjectId,
    pub task: &'a TaskChoice,
    pub start: civil::DateTime,
    pub end: Option<civil::DateTime>,
    pub note: Option<&'a str>,
}

pub(super) fn edit_entry(
    state: &State,
    ctx: &Ctx,
    edit: Edit<'_>,
) -> Result<Vec<Event>, DomainError> {
    let current = state
        .entries
        .get(edit.id)
        .ok_or(DomainError::UnknownEntry(edit.id))?;
    let resolved = rules::resolve_combo(
        &state.catalog,
        edit.project,
        edit.task,
        Some(current.combo()),
    )?;
    let start = to_instant(&ctx.tz, edit.start)?;
    let end = edit.end.map(|e| to_instant(&ctx.tz, e)).transpose()?;
    rules::edit_end(current, end)?;
    rules::validate_interval(ctx.now, start, end)?;
    let note = rules::parse_note(edit.note)?;
    rules::no_overlap(first_overlap(state, start, end, Some(edit.id)))?;

    if rules::edit_is_unchanged(current, &resolved, (start, end), note.as_ref()) {
        return Ok(vec![]);
    }
    let mut events = Vec::new();
    let combo = combo_with_task(state, ctx, resolved, &mut events);
    events.push(Event::EntryUpdated {
        entry: Entry {
            id: edit.id,
            project: combo.project,
            task: combo.task,
            start,
            end,
            note,
            created_at: current.created_at,
            updated_at: ctx.now,
        },
    });
    Ok(events)
}

pub(super) fn delete_entry(state: &State, id: EntryId) -> Result<Vec<Event>, DomainError> {
    state.entries.get(id).ok_or(DomainError::UnknownEntry(id))?;
    Ok(vec![Event::EntryDeleted { id }])
}

/// The event that ends the running entry.
fn end_event(running: &Entry, how: StopOrDiscard) -> Event {
    match how {
        StopOrDiscard::Stop { end } => Event::EntryStopped {
            id: running.id,
            end,
            updated_at: end,
        },
        StopOrDiscard::Discard => Event::EntryDeleted { id: running.id },
    }
}

/// The combo to book, creating its task first if the command asks for a new one (R3).
fn combo_with_task(
    state: &State,
    ctx: &Ctx,
    resolved: ResolvedCombo,
    events: &mut Vec<Event>,
) -> Combo {
    let task = match resolved.task {
        ComboTask::None => None,
        ComboTask::Existing(id) => Some(id),
        ComboTask::New(naming) => {
            let task = task_row(state, ctx, resolved.project, naming);
            let id = task.id;
            events.push(Event::TaskCreated { task });
            Some(id)
        }
    };
    Combo {
        project: resolved.project,
        task,
    }
}

/// The earliest entry overlapping `[start, end)`, leaving out `except` (R12).
fn first_overlap(
    state: &State,
    start: Instant,
    end: Option<Instant>,
    except: Option<EntryId>,
) -> Option<&Entry> {
    state
        .entries
        .overlapping(start, end, except)
        .first()
        .copied()
}
