//! Catalog services: clients, projects, tasks and settings, over `tt_core::rules::catalog`.

use tt_core::rules::catalog::{self as rules, Naming, Typed};
use tt_core::{Client, ClientId, Ctx, Project, ProjectId, RoundingRule, Settings, Task, TaskId};
use tt_store::{Db, IdKind};

use super::Changes;
use crate::AppError;

pub(super) fn create_client(
    db: &Db<'_>,
    ctx: &Ctx,
    typed: Typed<'_>,
    rule: RoundingRule,
) -> Result<Changes, AppError> {
    let Naming { name, abbreviation } = rules::new_client(&db.catalog()?, typed)?;
    db.insert_client(&Client {
        id: ClientId::new(db.take_id(IdKind::Client)?),
        name,
        abbreviation,
        rule,
        archived_at: None,
        created_at: ctx.now,
    })?;
    Ok(Changes::CATALOG)
}

pub(super) fn update_client(
    db: &Db<'_>,
    id: ClientId,
    typed: Typed<'_>,
    rule: RoundingRule,
) -> Result<Changes, AppError> {
    let Some(naming) = rules::client_update(&db.catalog()?, id, typed, rule)? else {
        return Ok(Changes::default());
    };
    db.update_client(id, &naming.name, naming.abbreviation.as_ref(), rule)?;
    Ok(Changes::CATALOG)
}

pub(super) fn archive_client(db: &Db<'_>, ctx: &Ctx, id: ClientId) -> Result<Changes, AppError> {
    let changes = rules::archive_client(&db.catalog()?, db.running()?.as_ref(), id)?;
    if changes {
        // Only the client's flag: its projects keep their own (R2g).
        db.set_client_archived(id, Some(ctx.now))?;
    }
    Ok(Changes::CATALOG.when(changes))
}

pub(super) fn unarchive_client(db: &Db<'_>, id: ClientId) -> Result<Changes, AppError> {
    let changes = rules::unarchive_client(&db.catalog()?, id)?;
    if changes {
        db.set_client_archived(id, None)?;
    }
    Ok(Changes::CATALOG.when(changes))
}

pub(super) fn create_project(
    db: &Db<'_>,
    ctx: &Ctx,
    client: ClientId,
    typed: Typed<'_>,
) -> Result<Changes, AppError> {
    let Naming { name, abbreviation } = rules::new_project(&db.catalog()?, client, typed)?;
    db.insert_project(&Project {
        id: ProjectId::new(db.take_id(IdKind::Project)?),
        client,
        name,
        abbreviation,
        archived_at: None,
        created_at: ctx.now,
    })?;
    Ok(Changes::CATALOG)
}

pub(super) fn update_project(
    db: &Db<'_>,
    id: ProjectId,
    typed: Typed<'_>,
) -> Result<Changes, AppError> {
    let Some(naming) = rules::project_update(&db.catalog()?, id, typed)? else {
        return Ok(Changes::default());
    };
    db.update_project(id, &naming.name, naming.abbreviation.as_ref())?;
    Ok(Changes::CATALOG)
}

pub(super) fn archive_project(db: &Db<'_>, ctx: &Ctx, id: ProjectId) -> Result<Changes, AppError> {
    let changes = rules::archive_project(&db.catalog()?, db.running()?.as_ref(), id)?;
    if changes {
        db.set_project_archived(id, Some(ctx.now))?;
    }
    Ok(Changes::CATALOG.when(changes))
}

pub(super) fn unarchive_project(db: &Db<'_>, id: ProjectId) -> Result<Changes, AppError> {
    let changes = rules::unarchive_project(&db.catalog()?, id)?;
    if changes {
        db.set_project_archived(id, None)?;
    }
    Ok(Changes::CATALOG.when(changes))
}

pub(super) fn create_task(
    db: &Db<'_>,
    ctx: &Ctx,
    project: ProjectId,
    typed: Typed<'_>,
) -> Result<Changes, AppError> {
    let naming = rules::new_task(&db.catalog()?, project, typed)?;
    insert_task(db, ctx, project, naming)?;
    Ok(Changes::CATALOG)
}

/// Inserts a new task with the next task ID; also used when an entry command creates its
/// task on the fly (R3).
pub(super) fn insert_task(
    db: &Db<'_>,
    ctx: &Ctx,
    project: ProjectId,
    naming: Naming,
) -> Result<TaskId, AppError> {
    let id = TaskId::new(db.take_id(IdKind::Task)?);
    db.insert_task(&Task {
        id,
        project,
        name: naming.name,
        abbreviation: naming.abbreviation,
        archived_at: None,
        created_at: ctx.now,
    })?;
    Ok(id)
}

pub(super) fn update_task(db: &Db<'_>, id: TaskId, typed: Typed<'_>) -> Result<Changes, AppError> {
    let Some(naming) = rules::task_update(&db.catalog()?, id, typed)? else {
        return Ok(Changes::default());
    };
    db.update_task(id, &naming.name, naming.abbreviation.as_ref())?;
    Ok(Changes::CATALOG)
}

pub(super) fn update_settings(db: &Db<'_>, settings: &Settings) -> Result<Changes, AppError> {
    rules::settings(settings)?;
    db.write_settings(settings)?;
    Ok(Changes::SETTINGS)
}
