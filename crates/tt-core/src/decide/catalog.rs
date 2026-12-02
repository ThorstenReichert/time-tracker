//! Catalog commands as events, over the rules in `rules::catalog`.

use crate::rules::catalog::{self as rules, Naming, Typed};
use crate::{
    Client, ClientId, Ctx, DomainError, Event, Project, ProjectId, RoundingRule, Settings, State,
    Task, TaskId,
};

pub(super) fn create_client(
    state: &State,
    ctx: &Ctx,
    typed: Typed<'_>,
    rule: RoundingRule,
) -> Result<Vec<Event>, DomainError> {
    let Naming { name, abbreviation } = rules::new_client(&state.catalog, typed)?;
    let client = Client {
        id: state.counters.client(),
        name,
        abbreviation,
        rule,
        archived_at: None,
        created_at: ctx.now,
    };
    Ok(vec![Event::ClientCreated { client }])
}

pub(super) fn update_client(
    state: &State,
    id: ClientId,
    typed: Typed<'_>,
    rule: RoundingRule,
) -> Result<Vec<Event>, DomainError> {
    Ok(rules::client_update(&state.catalog, id, typed, rule)?
        .map(|Naming { name, abbreviation }| Event::ClientUpdated {
            id,
            name,
            abbreviation,
            rule,
        })
        .into_iter()
        .collect())
}

pub(super) fn archive_client(
    state: &State,
    ctx: &Ctx,
    id: ClientId,
) -> Result<Vec<Event>, DomainError> {
    let changes = rules::archive_client(&state.catalog, state.entries.running(), id)?;
    // Only the client's flag: its projects keep their own (R2g).
    Ok(changes
        .then_some(Event::ClientArchived { id, at: ctx.now })
        .into_iter()
        .collect())
}

pub(super) fn unarchive_client(state: &State, id: ClientId) -> Result<Vec<Event>, DomainError> {
    let changes = rules::unarchive_client(&state.catalog, id)?;
    Ok(changes
        .then_some(Event::ClientUnarchived { id })
        .into_iter()
        .collect())
}

pub(super) fn create_project(
    state: &State,
    ctx: &Ctx,
    client: ClientId,
    typed: Typed<'_>,
) -> Result<Vec<Event>, DomainError> {
    let Naming { name, abbreviation } = rules::new_project(&state.catalog, client, typed)?;
    let project = Project {
        id: state.counters.project(),
        client,
        name,
        abbreviation,
        archived_at: None,
        created_at: ctx.now,
    };
    Ok(vec![Event::ProjectCreated { project }])
}

pub(super) fn update_project(
    state: &State,
    id: ProjectId,
    typed: Typed<'_>,
) -> Result<Vec<Event>, DomainError> {
    Ok(rules::project_update(&state.catalog, id, typed)?
        .map(|Naming { name, abbreviation }| Event::ProjectUpdated {
            id,
            name,
            abbreviation,
        })
        .into_iter()
        .collect())
}

pub(super) fn archive_project(
    state: &State,
    ctx: &Ctx,
    id: ProjectId,
) -> Result<Vec<Event>, DomainError> {
    let changes = rules::archive_project(&state.catalog, state.entries.running(), id)?;
    Ok(changes
        .then_some(Event::ProjectArchived { id, at: ctx.now })
        .into_iter()
        .collect())
}

pub(super) fn unarchive_project(state: &State, id: ProjectId) -> Result<Vec<Event>, DomainError> {
    let changes = rules::unarchive_project(&state.catalog, id)?;
    Ok(changes
        .then_some(Event::ProjectUnarchived { id })
        .into_iter()
        .collect())
}

pub(super) fn create_task(
    state: &State,
    ctx: &Ctx,
    project: ProjectId,
    typed: Typed<'_>,
) -> Result<Vec<Event>, DomainError> {
    let naming = rules::new_task(&state.catalog, project, typed)?;
    Ok(vec![Event::TaskCreated {
        task: task_row(state, ctx, project, naming),
    }])
}

/// The row of a new task with the next task ID.
pub(super) fn task_row(state: &State, ctx: &Ctx, project: ProjectId, naming: Naming) -> Task {
    Task {
        id: state.counters.task(),
        project,
        name: naming.name,
        abbreviation: naming.abbreviation,
        archived_at: None,
        created_at: ctx.now,
    }
}

pub(super) fn update_task(
    state: &State,
    id: TaskId,
    typed: Typed<'_>,
) -> Result<Vec<Event>, DomainError> {
    Ok(rules::task_update(&state.catalog, id, typed)?
        .map(|Naming { name, abbreviation }| Event::TaskUpdated {
            id,
            name,
            abbreviation,
        })
        .into_iter()
        .collect())
}

pub(super) fn update_settings(settings: &Settings) -> Result<Vec<Event>, DomainError> {
    rules::settings(settings)?;
    Ok(vec![Event::SettingsChanged {
        settings: settings.clone(),
    }])
}
