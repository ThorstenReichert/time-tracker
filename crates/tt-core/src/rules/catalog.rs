//! Catalog rules: clients, projects, tasks (R1, R2a, R2g–R2h, R3, R17, R24) and settings.
//! Each function checks one command against the catalog and returns what to write; the
//! caller assigns IDs and writes.

use crate::error::{ItemRef, SettingProblem};
use crate::{
    Abbreviation, Catalog, ClientId, DomainError, Entry, Name, ProjectId, Settings, TaskId,
};

/// A name and an optional abbreviation as typed (R24).
pub type Typed<'a> = (&'a str, Option<&'a str>);

/// A parsed name and abbreviation.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Naming {
    pub name: Name,
    pub abbreviation: Option<Abbreviation>,
}

impl Naming {
    pub fn parse((name, abbreviation): Typed<'_>) -> Result<Self, DomainError> {
        Ok(Self {
            name: Name::parse(name)?,
            abbreviation: Abbreviation::parse_optional(abbreviation)?,
        })
    }
}

/// A new client's naming, free among all clients (R1, R24, OQ-7).
pub fn new_client(catalog: &Catalog, typed: Typed<'_>) -> Result<Naming, DomainError> {
    let naming = Naming::parse(typed)?;
    ensure_free(&naming, |key| {
        catalog.client_called(key).map(|c| ItemRef::Client(c.id))
    })?;
    Ok(naming)
}

/// The client's new naming, or `None` if nothing changes.
pub fn client_update(
    catalog: &Catalog,
    id: ClientId,
    typed: Typed<'_>,
    rule: crate::RoundingRule,
) -> Result<Option<Naming>, DomainError> {
    let client = catalog.client(id).ok_or(DomainError::UnknownClient(id))?;
    let naming = Naming::parse(typed)?;
    ensure_free(&naming, |key| {
        catalog
            .clients()
            .find(|c| c.id != id && c.is_called(key))
            .map(|c| ItemRef::Client(c.id))
    })?;
    let unchanged = client.name == naming.name
        && client.abbreviation == naming.abbreviation
        && client.rule == rule;
    Ok((!unchanged).then_some(naming))
}

/// Whether archiving the client changes anything: `false` if it is archived already.
/// Rejected while the timer runs on one of its projects (R2g).
pub fn archive_client(
    catalog: &Catalog,
    running: Option<&Entry>,
    id: ClientId,
) -> Result<bool, DomainError> {
    let client = catalog.client(id).ok_or(DomainError::UnknownClient(id))?;
    if client.archived_at.is_some() {
        return Ok(false);
    }
    if running.is_some_and(|e| catalog.project(e.project).is_some_and(|p| p.client == id)) {
        return Err(DomainError::ClientRunning { client: id });
    }
    Ok(true)
}

/// Whether unarchiving the client changes anything: `false` if it is active. Archived names
/// keep counting (OQ-7), so it can't clash with another client now.
pub fn unarchive_client(catalog: &Catalog, id: ClientId) -> Result<bool, DomainError> {
    let client = catalog.client(id).ok_or(DomainError::UnknownClient(id))?;
    Ok(client.archived_at.is_some())
}

/// A new project's naming, free within its client. An archived client gets no new projects
/// (R2h).
pub fn new_project(
    catalog: &Catalog,
    client: ClientId,
    typed: Typed<'_>,
) -> Result<Naming, DomainError> {
    let owner = catalog
        .client(client)
        .ok_or(DomainError::UnknownClient(client))?;
    if owner.archived_at.is_some() {
        return Err(DomainError::Archived {
            item: ItemRef::Client(client),
        });
    }
    let naming = Naming::parse(typed)?;
    ensure_free(&naming, |key| {
        catalog
            .project_called(client, key)
            .map(|p| ItemRef::Project(p.id))
    })?;
    Ok(naming)
}

/// The project's new naming, or `None` if nothing changes.
pub fn project_update(
    catalog: &Catalog,
    id: ProjectId,
    typed: Typed<'_>,
) -> Result<Option<Naming>, DomainError> {
    let project = catalog.project(id).ok_or(DomainError::UnknownProject(id))?;
    let naming = Naming::parse(typed)?;
    ensure_free(&naming, |key| {
        catalog
            .projects_of(project.client)
            .find(|p| p.id != id && p.is_called(key))
            .map(|p| ItemRef::Project(p.id))
    })?;
    let unchanged = project.name == naming.name && project.abbreviation == naming.abbreviation;
    Ok((!unchanged).then_some(naming))
}

/// Whether archiving the project changes anything: `false` if it is archived already. The
/// running entry's project can't be archived (R2a).
pub fn archive_project(
    catalog: &Catalog,
    running: Option<&Entry>,
    id: ProjectId,
) -> Result<bool, DomainError> {
    let project = catalog.project(id).ok_or(DomainError::UnknownProject(id))?;
    if project.archived_at.is_some() {
        return Ok(false);
    }
    if running.is_some_and(|e| e.project == id) {
        return Err(DomainError::ProjectRunning { project: id });
    }
    Ok(true)
}

/// Whether unarchiving the project changes anything: `false` if it is active (R2a, R2c).
pub fn unarchive_project(catalog: &Catalog, id: ProjectId) -> Result<bool, DomainError> {
    let project = catalog.project(id).ok_or(DomainError::UnknownProject(id))?;
    Ok(project.archived_at.is_some())
}

/// A new task's naming, free within its project. An inactive project gets no new tasks
/// (R2b). Also used when an entry command creates its task on the fly (R3).
pub fn new_task(
    catalog: &Catalog,
    project: ProjectId,
    typed: Typed<'_>,
) -> Result<Naming, DomainError> {
    catalog
        .project(project)
        .ok_or(DomainError::UnknownProject(project))?;
    if let Some(item) = catalog.archived_in(project, None) {
        return Err(DomainError::Archived { item });
    }
    let naming = Naming::parse(typed)?;
    ensure_free(&naming, |key| {
        catalog
            .task_called(project, key)
            .map(|t| ItemRef::Task(t.id))
    })?;
    Ok(naming)
}

/// The task's new naming, or `None` if nothing changes.
pub fn task_update(
    catalog: &Catalog,
    id: TaskId,
    typed: Typed<'_>,
) -> Result<Option<Naming>, DomainError> {
    let task = catalog.task(id).ok_or(DomainError::UnknownTask(id))?;
    let naming = Naming::parse(typed)?;
    ensure_free(&naming, |key| {
        catalog
            .tasks_of(task.project)
            .find(|t| t.id != id && t.is_called(key))
            .map(|t| ItemRef::Task(t.id))
    })?;
    let unchanged = task.name == naming.name && task.abbreviation == naming.abbreviation;
    Ok((!unchanged).then_some(naming))
}

/// Checks the settings as a whole.
pub fn settings(settings: &Settings) -> Result<(), DomainError> {
    validate_settings(settings).map_err(DomainError::InvalidSetting)
}

pub(crate) fn validate_settings(settings: &Settings) -> Result<(), SettingProblem> {
    if settings
        .hotkey
        .as_deref()
        .is_some_and(|h| h.trim().is_empty())
    {
        return Err(SettingProblem::EmptyHotkey);
    }
    if settings
        .backup_dir
        .as_deref()
        .is_some_and(|d| d.trim().is_empty())
    {
        return Err(SettingProblem::EmptyBackupDir);
    }
    // A relative folder would depend on the process's working directory, which differs
    // between a Start menu launch and autostart (R22).
    if settings
        .backup_dir
        .as_deref()
        .is_some_and(|d| !std::path::Path::new(d).is_absolute())
    {
        return Err(SettingProblem::RelativeBackupDir);
    }
    if !(1..=Settings::RECENTS_N_MAX).contains(&settings.recents_n) {
        return Err(SettingProblem::RecentsOutOfRange {
            max: Settings::RECENTS_N_MAX,
        });
    }
    if !(1..=Settings::BACKUP_KEEP_MAX).contains(&settings.backup_keep) {
        return Err(SettingProblem::BackupKeepOutOfRange {
            max: Settings::BACKUP_KEEP_MAX,
        });
    }
    Ok(())
}

// Uniqueness (R1, R24): names and abbreviations share one namespace per parent, ignoring
// case, archived items included (OQ-7). `sibling_called` finds another item of the same parent
// whose name or abbreviation has the key; the item being updated is not its own sibling, so it
// may keep its name in any case, or use its name as its abbreviation.
fn ensure_free(
    naming: &Naming,
    sibling_called: impl Fn(&str) -> Option<ItemRef>,
) -> Result<(), DomainError> {
    if let Some(existing) = sibling_called(naming.name.key()) {
        return Err(DomainError::DuplicateName { existing });
    }
    if let Some(existing) = naming
        .abbreviation
        .as_ref()
        .and_then(|a| sibling_called(a.key()))
    {
        return Err(DomainError::DuplicateAbbreviation { existing });
    }
    Ok(())
}
