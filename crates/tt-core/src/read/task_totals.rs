//! Task totals (R26): every active task with its all-time raw total, grouped by client and
//! project.

use std::cmp::Reverse;
use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

use crate::{Catalog, ClientId, Instant, ProjectId, TaskId, TaskTotal};

/// A client of the task totals with its shown projects, in the R26 order.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TaskTotalsClient {
    pub client: ClientId,
    pub projects: Vec<TaskTotalsProject>,
}

/// A project with its active tasks, in the R26 order. Never empty.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TaskTotalsProject {
    pub project: ProjectId,
    pub tasks: Vec<TaskTotalRow>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct TaskTotalRow {
    pub task: TaskId,
    /// Raw seconds over all its entries; the running entry counts up to `now`.
    pub seconds: i64,
    /// The latest start of its entries; `None` if it was never booked.
    pub last_start: Option<Instant>,
    /// The running entry is booked on this task.
    pub running: bool,
}

/// The task totals (R26). Active clients by name, then ID; their active projects by name, then
/// ID; per project its active tasks, booked ones by last booking (newest first), then the
/// never-booked ones, ties by name, then ID. Names compare case-insensitively. A project without
/// active tasks is left out, and so is a client left without projects. `totals` holds each
/// booked task's total (a running entry counted up to now) and last start; a task without
/// entries is missing from it. `running` is the task of the running entry.
pub fn task_totals(
    catalog: &Catalog,
    totals: &BTreeMap<TaskId, TaskTotal>,
    running: Option<TaskId>,
) -> Vec<TaskTotalsClient> {
    let mut clients: Vec<_> = catalog
        .clients()
        .filter(|c| c.archived_at.is_none())
        .filter_map(|client| {
            let mut projects: Vec<_> = catalog
                .projects_of(client.id)
                .filter(|p| catalog.is_project_active(p.id))
                .filter_map(|project| {
                    let mut tasks: Vec<_> = catalog
                        .tasks_of(project.id)
                        .filter(|t| catalog.is_task_active(t.id))
                        .map(|t| {
                            let total = totals.get(&t.id).copied().unwrap_or(TaskTotal {
                                seconds: 0,
                                last_start: None,
                            });
                            (
                                t,
                                TaskTotalRow {
                                    task: t.id,
                                    seconds: total.seconds,
                                    last_start: total.last_start,
                                    running: running == Some(t.id),
                                },
                            )
                        })
                        .collect();
                    if tasks.is_empty() {
                        return None;
                    }
                    // `false < true`: booked tasks come first.
                    tasks.sort_by_cached_key(|(t, row)| {
                        (
                            row.last_start.is_none(),
                            row.last_start.map(Reverse),
                            t.name.key().to_owned(),
                            t.id,
                        )
                    });
                    Some((
                        project,
                        TaskTotalsProject {
                            project: project.id,
                            tasks: tasks.into_iter().map(|(_, row)| row).collect(),
                        },
                    ))
                })
                .collect();
            if projects.is_empty() {
                return None;
            }
            projects.sort_by(|(a, _), (b, _)| (a.name.key(), a.id).cmp(&(b.name.key(), b.id)));
            Some((
                client,
                TaskTotalsClient {
                    client: client.id,
                    projects: projects.into_iter().map(|(_, p)| p).collect(),
                },
            ))
        })
        .collect();
    clients.sort_by(|(a, _), (b, _)| (a.name.key(), a.id).cmp(&(b.name.key(), b.id)));
    clients.into_iter().map(|(_, c)| c).collect()
}
