//! The invariants the data must hold (R1, R2a, R4, R12, R24). The catalog is checked whole;
//! the entries are checked one at a time in start order ([`EntryCheck`]), so a caller can
//! stream them from the database and never hold all of them (spec R32).

use std::collections::BTreeSet;

use crate::rules::validate_settings;
use crate::{Abbreviation, Catalog, Counters, Entry, EntryId, InvariantViolation, Name, State};

impl State {
    pub fn check_invariants(&self) -> Result<(), InvariantViolation> {
        check_catalog(&self.catalog, &self.counters)?;
        if !self.entries.indexes_consistent() {
            return violation("entry indexes disagree with the entries");
        }
        let mut check = EntryCheck::new(&self.catalog, &self.counters);
        self.entries.all().try_for_each(|entry| check.next(entry))
    }
}

fn violation(message: impl Into<String>) -> Result<(), InvariantViolation> {
    Err(InvariantViolation(message.into()))
}

/// The catalog's invariants: references, IDs below their counters (IDs are never reused),
/// unique names and abbreviations per parent (R1, R24), valid settings.
pub fn check_catalog(c: &Catalog, counters: &Counters) -> Result<(), InvariantViolation> {
    for (id, client) in &c.clients {
        if *id != client.id {
            return violation(format!("client stored under {id} has id {}", client.id));
        }
        if client.id.get() >= counters.next_client {
            return violation(format!("client {id} is not below the client counter"));
        }
    }
    for (id, project) in &c.projects {
        if *id != project.id {
            return violation(format!("project stored under {id} has id {}", project.id));
        }
        if project.id.get() >= counters.next_project {
            return violation(format!("project {id} is not below the project counter"));
        }
        if c.client(project.client).is_none() {
            return violation(format!(
                "project {id} refers to missing client {}",
                project.client
            ));
        }
    }
    for (id, task) in &c.tasks {
        if *id != task.id {
            return violation(format!("task stored under {id} has id {}", task.id));
        }
        if task.id.get() >= counters.next_task {
            return violation(format!("task {id} is not below the task counter"));
        }
        if c.project(task.project).is_none() {
            return violation(format!(
                "task {id} refers to missing project {}",
                task.project
            ));
        }
    }

    // Names and abbreviations share one namespace per parent, ignoring case (R1, R24). An
    // item's own name and abbreviation may be equal.
    let mut seen = BTreeSet::new();
    for client in c.clients() {
        for key in keys(&client.name, client.abbreviation.as_ref()) {
            if !seen.insert(key) {
                return violation(format!("duplicate client name or abbreviation {key:?}"));
            }
        }
    }
    let mut seen = BTreeSet::new();
    for project in c.projects() {
        for key in keys(&project.name, project.abbreviation.as_ref()) {
            if !seen.insert((project.client, key)) {
                return violation(format!(
                    "duplicate project name or abbreviation {key:?} in client {}",
                    project.client
                ));
            }
        }
    }
    let mut seen = BTreeSet::new();
    for task in c.tasks() {
        for key in keys(&task.name, task.abbreviation.as_ref()) {
            if !seen.insert((task.project, key)) {
                return violation(format!(
                    "duplicate task name or abbreviation {key:?} in project {}",
                    task.project
                ));
            }
        }
    }

    if let Err(problem) = validate_settings(&c.settings) {
        return violation(format!("settings: {problem}"));
    }
    Ok(())
}

/// Checks the entries one by one, in start order (then ID), against the catalog: references,
/// the task belongs to the entry's project, IDs below the entry counter, R12 (end after start,
/// no overlaps), R4 (at most one running entry) and R2a/R2g (the running entry is on an active
/// combo). Feed every entry to [`EntryCheck::next`]; each rule is checked as soon as the entry
/// that breaks it arrives.
pub struct EntryCheck<'a> {
    catalog: &'a Catalog,
    counters: &'a Counters,
    /// The previous entry's ID and end.
    previous: Option<(EntryId, Option<crate::Instant>)>,
    running: usize,
}

impl<'a> EntryCheck<'a> {
    pub fn new(catalog: &'a Catalog, counters: &'a Counters) -> Self {
        Self {
            catalog,
            counters,
            previous: None,
            running: 0,
        }
    }

    pub fn next(&mut self, entry: &Entry) -> Result<(), InvariantViolation> {
        let c = self.catalog;
        let id = entry.id;
        if entry.is_running() {
            self.running += 1;
            // R4: at most one running entry.
            if self.running > 1 {
                return violation(format!("{} running entries", self.running));
            }
            // R2a, R2g: the running entry's combo is active (archiving its project or client
            // is rejected).
            if let Some(item) = c.archived_in(entry.project, entry.task) {
                return violation(format!("the running entry {id} is on archived {item}"));
            }
        }
        if id.get() >= self.counters.next_entry {
            return violation(format!("entry {id} is not below the entry counter"));
        }
        if c.project(entry.project).is_none() {
            return violation(format!(
                "entry {id} refers to missing project {}",
                entry.project
            ));
        }
        if let Some(task) = entry.task {
            match c.task(task) {
                None => return violation(format!("entry {id} refers to missing task {task}")),
                Some(t) if t.project != entry.project => {
                    return violation(format!(
                        "entry {id}: task {task} belongs to project {}, not {}",
                        t.project, entry.project
                    ));
                }
                Some(_) => {}
            }
        }
        // R12: the end is after the start.
        if entry.end.is_some_and(|end| end <= entry.start) {
            return violation(format!("entry {id} doesn't end after its start"));
        }
        // R12: no overlaps. Ordered by start, each entry must end (a running one never does)
        // at or before the next one starts.
        if let Some((prev, prev_end)) = self.previous {
            match prev_end {
                None => {
                    return violation(format!("entry {id} starts after the running entry {prev}"));
                }
                Some(end) if end > entry.start => {
                    return violation(format!("entries {prev} and {id} overlap"));
                }
                Some(_) => {}
            }
        }
        self.previous = Some((id, entry.end));
        Ok(())
    }
}

/// The keys an item is called by: its name, and its abbreviation if that differs.
fn keys<'a>(name: &'a Name, abbreviation: Option<&'a Abbreviation>) -> Vec<&'a str> {
    let mut keys = vec![name.key()];
    if let Some(a) = abbreviation.filter(|a| a.key() != name.key()) {
        keys.push(a.key());
    }
    keys
}
