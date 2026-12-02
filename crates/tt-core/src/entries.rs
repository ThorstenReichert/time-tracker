//! Time entries: the only part of `State` that grows (OQ-9). `decide` reaches them only
//! through the named queries below, each of which an indexed SQL query could answer, never
//! by iterating all entries.

use std::collections::{BTreeMap, BTreeSet};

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

/// All entries, with the indexes the named queries need. Serialised as the plain list of
/// entries; the indexes are rebuilt on load.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(from = "Vec<Entry>", into = "Vec<Entry>")]
pub struct Entries {
    by_id: BTreeMap<EntryId, Entry>,
    by_start: BTreeSet<(Instant, EntryId)>,
    /// The starts per project, for `start_span` (R2e). A project's set goes when its last
    /// entry does, so there are no empty sets.
    by_project: BTreeMap<ProjectId, BTreeSet<(Instant, EntryId)>>,
    /// The starts per task, for `task_total` (R26). Entries without a task aren't in it. A
    /// task's set goes when its last entry does, so there are no empty sets.
    by_task: BTreeMap<TaskId, BTreeSet<(Instant, EntryId)>>,
    running: Option<EntryId>,
}

/// What a task has been booked so far (R26).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct TaskTotal {
    /// Raw tracked seconds over all its entries; a running entry counts up to `now`.
    pub seconds: i64,
    /// The latest start of its entries, running or ended; `None` if it has none.
    pub last_start: Option<Instant>,
}

impl Entries {
    /// Builds the entries from loaded rows. Run `State::check_invariants` on the result.
    pub fn from_parts(entries: impl IntoIterator<Item = Entry>) -> Self {
        let mut all = Self::default();
        for entry in entries {
            all.insert(entry);
        }
        all
    }

    pub fn get(&self, id: EntryId) -> Option<&Entry> {
        self.by_id.get(&id)
    }

    /// The running entry, if any (R4: at most one).
    pub fn running(&self) -> Option<&Entry> {
        self.running.and_then(|id| self.by_id.get(&id))
    }

    /// Entries whose interval overlaps `[start, end)`, ordered by start. `end: None` means
    /// open-ended, and a running entry counts as open-ended too; with no start or end in the
    /// future (R12), that's the same as "running until now". `except` is left out (the
    /// entry being edited or stopped).
    ///
    /// Uses the start index: because entries never overlap, ordering by start also orders
    /// them by end, so the scan walks back from the last entry starting before `end` and
    /// stops at the first one that ends at or before `start`.
    pub fn overlapping(
        &self,
        start: Instant,
        end: Option<Instant>,
        except: Option<EntryId>,
    ) -> Vec<&Entry> {
        let before_end = match end {
            Some(end) => self.by_start.range(..(end, EntryId::new(0))),
            None => self.by_start.range(..),
        };
        let mut found = Vec::new();
        for (_, id) in before_end.rev() {
            if Some(*id) == except {
                continue;
            }
            let entry = &self.by_id[id];
            if entry.end.is_some_and(|e| e <= start) {
                break;
            }
            found.push(entry);
        }
        found.reverse();
        found
    }

    /// Entries that start in `[from, to)`, ordered by start (the day assignment of R18
    /// step 1 uses the start only).
    pub fn started_between(&self, from: Instant, to: Instant) -> Vec<&Entry> {
        if to <= from {
            return Vec::new();
        }
        self.by_start
            .range((from, EntryId::new(0))..(to, EntryId::new(0)))
            .map(|(_, id)| &self.by_id[id])
            .collect()
    }

    /// The last `n` distinct combos, newest start first (R7 recents).
    pub fn recent_combos(&self, n: usize) -> Vec<Combo> {
        self.recent_combos_where(n, |_| true)
    }

    /// The last `n` distinct combos that `keep` accepts, newest start first. A named query:
    /// SQL could answer it from the start index with a join on `archived_at` (R7, OQ-9).
    pub fn recent_combos_where(&self, n: usize, mut keep: impl FnMut(Combo) -> bool) -> Vec<Combo> {
        let mut seen = BTreeSet::new();
        self.by_start
            .iter()
            .rev()
            .map(|(_, id)| self.by_id[id].combo())
            .filter(|combo| seen.insert(*combo) && keep(*combo))
            .take(n)
            .collect()
    }

    /// The first and the last start of the project's entries, or `None` if it has none
    /// (R2e). A named query: SQL answers it as `MIN/MAX(start_utc) WHERE project_id = ?`
    /// from an index on `(project_id, start_utc)` (OQ-9).
    pub fn start_span(&self, project: ProjectId) -> Option<(Instant, Instant)> {
        let starts = self.by_project.get(&project)?;
        Some((starts.first()?.0, starts.last()?.0))
    }

    /// The all-time total and the last booking of a task (R26). A named query: SQL answers it
    /// as `SUM(COALESCE(end_utc, :now) - start_utc), MAX(start_utc) WHERE task_id = ?` from an
    /// index on `(task_id, start_utc)` (OQ-9).
    pub fn task_total(&self, task: TaskId, now: Instant) -> TaskTotal {
        let Some(starts) = self.by_task.get(&task) else {
            return TaskTotal {
                seconds: 0,
                last_start: None,
            };
        };
        TaskTotal {
            seconds: starts
                .iter()
                .map(|(_, id)| self.by_id[id].duration_until(now))
                .sum(),
            last_start: starts.last().map(|(start, _)| *start),
        }
    }

    /// `start_span` of every project with entries: the input of `read::archive_view`, as
    /// tt-store's `Db::start_spans` gives it.
    pub fn start_spans(&self) -> BTreeMap<ProjectId, (Instant, Instant)> {
        self.by_project
            .keys()
            .filter_map(|p| self.start_span(*p).map(|span| (*p, span)))
            .collect()
    }

    /// `task_total` of every task with entries: the input of `read::task_totals`, as
    /// tt-store's `Db::task_totals` gives it.
    pub fn task_totals(&self, now: Instant) -> BTreeMap<TaskId, TaskTotal> {
        self.by_task
            .keys()
            .map(|t| (*t, self.task_total(*t, now)))
            .collect()
    }

    /// All entries ordered by start. Only for invariant checks, never for `decide`.
    pub(crate) fn all(&self) -> impl Iterator<Item = &Entry> {
        self.by_start.iter().map(|(_, id)| &self.by_id[id])
    }

    /// Whether the indexes agree with the entries (always, unless there's a bug here).
    pub(crate) fn indexes_consistent(&self) -> bool {
        let starts: BTreeSet<_> = self.by_id.values().map(|e| (e.start, e.id)).collect();
        let mut by_project = BTreeMap::<_, BTreeSet<_>>::new();
        let mut by_task = BTreeMap::<_, BTreeSet<_>>::new();
        for e in self.by_id.values() {
            by_project
                .entry(e.project)
                .or_default()
                .insert((e.start, e.id));
            if let Some(task) = e.task {
                by_task.entry(task).or_default().insert((e.start, e.id));
            }
        }
        let running: Vec<_> = self.by_id.values().filter(|e| e.is_running()).collect();
        starts == self.by_start
            && by_project == self.by_project
            && by_task == self.by_task
            && match running.as_slice() {
                [] => self.running.is_none(),
                [one] => self.running == Some(one.id),
                _ => true, // more than one running entry is reported separately
            }
    }

    pub(crate) fn insert(&mut self, entry: Entry) {
        self.by_start.insert((entry.start, entry.id));
        self.by_project
            .entry(entry.project)
            .or_default()
            .insert((entry.start, entry.id));
        if let Some(task) = entry.task {
            self.by_task
                .entry(task)
                .or_default()
                .insert((entry.start, entry.id));
        }
        if entry.is_running() && self.running.is_none() {
            self.running = Some(entry.id);
        }
        if let Some(old) = self.by_id.insert(entry.id, entry) {
            panic!("entry {} inserted twice", old.id);
        }
    }

    pub(crate) fn replace(&mut self, entry: Entry) {
        self.remove(entry.id);
        self.insert(entry);
    }

    pub(crate) fn remove(&mut self, id: EntryId) -> Entry {
        let entry = self.by_id.remove(&id).expect("removed entry exists");
        self.by_start.remove(&(entry.start, id));
        if let Some(starts) = self.by_project.get_mut(&entry.project) {
            starts.remove(&(entry.start, id));
            if starts.is_empty() {
                self.by_project.remove(&entry.project);
            }
        }
        if let Some(task) = entry.task
            && let Some(starts) = self.by_task.get_mut(&task)
        {
            starts.remove(&(entry.start, id));
            if starts.is_empty() {
                self.by_task.remove(&task);
            }
        }
        if self.running == Some(id) {
            self.running = None;
        }
        entry
    }

    pub(crate) fn stop(&mut self, id: EntryId, end: Instant, updated_at: Instant) {
        let entry = self.by_id.get_mut(&id).expect("stopped entry exists");
        entry.end = Some(end);
        entry.updated_at = updated_at;
        if self.running == Some(id) {
            self.running = None;
        }
    }
}

impl From<Vec<Entry>> for Entries {
    fn from(entries: Vec<Entry>) -> Self {
        Self::from_parts(entries)
    }
}

impl From<Entries> for Vec<Entry> {
    fn from(entries: Entries) -> Self {
        entries.by_id.into_values().collect()
    }
}
