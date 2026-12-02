//! Tracking services: start/stop/switch, entries after the fact, edits and deletes, over
//! `tt_core::rules::tracking`. Writes happen in the order stop → task → entry, so the
//! database's uniqueness checks (per statement) never see two running entries.

use jiff::civil;
use tt_core::rules::tracking::{self as rules, ComboTask, ResolvedCombo, StopOrDiscard};
use tt_core::{Combo, Ctx, DomainError, Entry, EntryId, ProjectId, TaskChoice, to_instant};
use tt_store::{Db, IdKind};

use super::Changes;
use super::catalog::insert_task;
use crate::AppError;

pub(super) fn start(
    db: &Db<'_>,
    ctx: &Ctx,
    project: ProjectId,
    task: &TaskChoice,
) -> Result<Changes, AppError> {
    let resolved = rules::resolve_combo(&db.catalog()?, project, task, None)?;
    let now = ctx.now;

    let running = db.running()?;
    let mut ending = None;
    if let Some(running) = &running {
        if rules::is_running_combo(running, &resolved) {
            return Ok(Changes::default()); // already running on this combo: nothing to do
        }
        ending = Some((running.id, rules::end_running_now(running, now)?));
    }
    // The new entry runs from `now`; nothing else may still be open at or after `now`.
    let except = running.as_ref().map(|r| r.id);
    rules::no_overlap(db.first_overlap(now, None, except)?.as_ref())?;

    if let Some((id, how)) = ending {
        end_running(db, id, how)?;
    }
    let (combo, task_created) = combo_with_task(db, ctx, resolved)?;
    db.insert_entry(&Entry {
        id: EntryId::new(db.take_id(IdKind::Entry)?),
        project: combo.project,
        task: combo.task,
        start: now,
        end: None,
        note: None,
        created_at: now,
        updated_at: now,
    })?;
    Ok(entries_changed(task_created))
}

pub(super) fn stop(
    db: &Db<'_>,
    ctx: &Ctx,
    at: Option<civil::DateTime>,
) -> Result<Changes, AppError> {
    let running = db.running()?.ok_or(DomainError::NotRunning)?;
    match at {
        None => end_running(db, running.id, rules::end_running_now(&running, ctx.now)?)?,
        Some(local) => {
            let end = to_instant(&ctx.tz, local)?;
            rules::typed_stop(&running, ctx.now, end)?;
            db.stop_entry(running.id, end, ctx.now)?;
        }
    }
    Ok(Changes::ENTRIES)
}

pub(super) fn add_entry(
    db: &Db<'_>,
    ctx: &Ctx,
    project: ProjectId,
    task: &TaskChoice,
    (start, end): (civil::DateTime, civil::DateTime),
    note: Option<&str>,
) -> Result<Changes, AppError> {
    let resolved = rules::resolve_combo(&db.catalog()?, project, task, None)?;
    let (start, end) = (to_instant(&ctx.tz, start)?, to_instant(&ctx.tz, end)?);
    rules::validate_interval(ctx.now, start, Some(end))?;
    let note = rules::parse_note(note)?;
    rules::no_overlap(db.first_overlap(start, Some(end), None)?.as_ref())?;

    let (combo, task_created) = combo_with_task(db, ctx, resolved)?;
    db.insert_entry(&Entry {
        id: EntryId::new(db.take_id(IdKind::Entry)?),
        project: combo.project,
        task: combo.task,
        start,
        end: Some(end),
        note,
        created_at: ctx.now,
        updated_at: ctx.now,
    })?;
    Ok(entries_changed(task_created))
}

pub(super) struct Edit<'a> {
    pub id: EntryId,
    pub project: ProjectId,
    pub task: &'a TaskChoice,
    pub start: civil::DateTime,
    pub end: Option<civil::DateTime>,
    pub note: Option<&'a str>,
}

pub(super) fn edit_entry(db: &Db<'_>, ctx: &Ctx, edit: Edit<'_>) -> Result<Changes, AppError> {
    let current = db
        .entry(edit.id)?
        .ok_or(DomainError::UnknownEntry(edit.id))?;
    let resolved = rules::resolve_combo(
        &db.catalog()?,
        edit.project,
        edit.task,
        Some(current.combo()),
    )?;
    let start = to_instant(&ctx.tz, edit.start)?;
    let end = edit.end.map(|e| to_instant(&ctx.tz, e)).transpose()?;
    rules::edit_end(&current, end)?;
    rules::validate_interval(ctx.now, start, end)?;
    let note = rules::parse_note(edit.note)?;
    rules::no_overlap(db.first_overlap(start, end, Some(edit.id))?.as_ref())?;

    if rules::edit_is_unchanged(&current, &resolved, (start, end), note.as_ref()) {
        return Ok(Changes::default());
    }
    let (combo, task_created) = combo_with_task(db, ctx, resolved)?;
    db.update_entry(&Entry {
        id: edit.id,
        project: combo.project,
        task: combo.task,
        start,
        end,
        note,
        created_at: current.created_at,
        updated_at: ctx.now,
    })?;
    Ok(entries_changed(task_created))
}

pub(super) fn delete_entry(db: &Db<'_>, id: EntryId) -> Result<Changes, AppError> {
    db.entry(id)?.ok_or(DomainError::UnknownEntry(id))?;
    db.delete_entry(id)?;
    Ok(Changes::ENTRIES)
}

/// Ends the running entry: stopped at `end`, or discarded if it started this very second.
fn end_running(db: &Db<'_>, id: EntryId, how: StopOrDiscard) -> Result<(), AppError> {
    match how {
        StopOrDiscard::Stop { end } => db.stop_entry(id, end, end)?,
        StopOrDiscard::Discard => db.delete_entry(id)?,
    }
    Ok(())
}

/// The combo to book, creating its task first if the command asks for a new one (R3).
/// Also says whether it created one.
fn combo_with_task(
    db: &Db<'_>,
    ctx: &Ctx,
    resolved: ResolvedCombo,
) -> Result<(Combo, bool), AppError> {
    let (task, created) = match resolved.task {
        ComboTask::None => (None, false),
        ComboTask::Existing(id) => (Some(id), false),
        ComboTask::New(naming) => (Some(insert_task(db, ctx, resolved.project, naming)?), true),
    };
    let combo = Combo {
        project: resolved.project,
        task,
    };
    Ok((combo, created))
}

fn entries_changed(task_created: bool) -> Changes {
    Changes {
        catalog: task_created,
        ..Changes::ENTRIES
    }
}
