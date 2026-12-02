//! The named queries and writes of `Db` (changes/2026-12-02-simplify-core, plan step 1):
//! R12's half-open boundaries and the running entry, the read inputs, ID counters (R31) and
//! all-or-nothing writes (R29).

use tt_core::testing::{at, berlin};
use tt_core::{
    Client, ClientId, Combo, Entry, EntryId, Instant, Name, Project, ProjectId, RoundingRule, Task,
    TaskId, TaskTotal,
};
use tt_store::{Db, IdKind, MIGRATIONS, Store, StoreError};

const WEB: ProjectId = ProjectId::new(1);
const API: ProjectId = ProjectId::new(2);
const REVIEW: TaskId = TaskId::new(1);
const BUILD: TaskId = TaskId::new(2);

fn t(local: &str) -> Instant {
    at(&berlin(), local)
}

fn name(text: &str) -> Name {
    Name::parse(text).unwrap()
}

/// Acme (1) / Web (1) with tasks Review (1) and Build (2), API (2). IDs are taken from the
/// counters, as the services do.
fn store() -> Store {
    let mut store = Store::open_in_memory(MIGRATIONS).unwrap();
    let now = t("2026-10-17T08:00");
    store
        .write(|db| {
            let client = ClientId::new(db.take_id(IdKind::Client)?);
            db.insert_client(&Client {
                id: client,
                name: name("Acme"),
                abbreviation: None,
                rule: RoundingRule::default(),
                archived_at: None,
                created_at: now,
            })?;
            for project_name in ["Web", "API"] {
                db.insert_project(&Project {
                    id: ProjectId::new(db.take_id(IdKind::Project)?),
                    client,
                    name: name(project_name),
                    abbreviation: None,
                    archived_at: None,
                    created_at: now,
                })?;
            }
            for task_name in ["Review", "Build"] {
                db.insert_task(&Task {
                    id: TaskId::new(db.take_id(IdKind::Task)?),
                    project: WEB,
                    name: name(task_name),
                    abbreviation: None,
                    archived_at: None,
                    created_at: now,
                })?;
            }
            Ok::<_, StoreError>(())
        })
        .unwrap();
    store
}

fn entry(
    id: u64,
    project: ProjectId,
    task: Option<TaskId>,
    start: &str,
    end: Option<&str>,
) -> Entry {
    let start = t(start);
    Entry {
        id: EntryId::new(id),
        project,
        task,
        start,
        end: end.map(t),
        note: None,
        created_at: start,
        updated_at: start,
    }
}

/// Inserts `entries` with the IDs they carry (and moves the entry counter past them).
fn with_entries(store: &mut Store, entries: &[Entry]) {
    store
        .write(|db| {
            for e in entries {
                assert_eq!(
                    db.take_id(IdKind::Entry)?,
                    e.id.get(),
                    "fixture IDs in order"
                );
                db.insert_entry(e)?;
            }
            Ok::<_, StoreError>(())
        })
        .unwrap();
}

fn read<T>(store: &Store, f: impl FnOnce(&Db<'_>) -> Result<T, StoreError>) -> T {
    store.read(f).unwrap()
}

fn ids(entries: &[Entry]) -> Vec<u64> {
    entries.iter().map(|e| e.id.get()).collect()
}

#[test]
fn the_catalog_and_the_counters_load_from_the_tables() {
    let store = store();
    let catalog = read(&store, |db| db.catalog());
    assert_eq!(catalog.clients().count(), 1);
    assert_eq!(catalog.projects_of(ClientId::new(1)).count(), 2);
    assert_eq!(
        catalog
            .tasks_of(WEB)
            .map(|t| t.name.as_str())
            .collect::<Vec<_>>(),
        ["Review", "Build"]
    );
    let counters = read(&store, |db| db.counters());
    assert_eq!(
        (
            counters.next_client,
            counters.next_project,
            counters.next_task,
            counters.next_entry
        ),
        (2, 3, 3, 1)
    );
}

#[test]
fn first_overlap_uses_half_open_intervals_and_names_the_earliest_conflict() {
    let mut store = store();
    // The later ID starts earlier, so "earliest by start" and "lowest ID" give different
    // answers whenever both entries conflict (R12 names the earliest conflict).
    with_entries(
        &mut store,
        &[
            entry(1, API, None, "2026-10-17T10:00", Some("2026-10-17T11:00")),
            entry(2, WEB, None, "2026-10-17T09:00", Some("2026-10-17T10:00")),
        ],
    );
    let overlap = |start: &str, end: Option<&str>, except: Option<u64>| {
        read(&store, |db| {
            db.first_overlap(t(start), end.map(t), except.map(EntryId::new))
        })
        .map(|e| e.id.get())
    };
    // Sharing a boundary on either side is no overlap.
    assert_eq!(
        overlap("2026-10-17T08:00", Some("2026-10-17T09:00"), None),
        None
    );
    assert_eq!(
        overlap("2026-10-17T11:00", Some("2026-10-17T12:00"), None),
        None
    );
    // Inside one entry.
    assert_eq!(
        overlap("2026-10-17T09:15", Some("2026-10-17T09:45"), None),
        Some(2)
    );
    assert_eq!(
        overlap("2026-10-17T10:15", Some("2026-10-17T10:45"), None),
        Some(1)
    );
    // Across and around both: the earliest conflict by start wins, not the lowest ID.
    assert_eq!(
        overlap("2026-10-17T08:00", Some("2026-10-17T12:00"), None),
        Some(2)
    );
    assert_eq!(
        overlap("2026-10-17T09:59", Some("2026-10-17T10:01"), None),
        Some(2)
    );
    // The entry being edited doesn't conflict with itself.
    assert_eq!(
        overlap("2026-10-17T09:15", Some("2026-10-17T09:45"), Some(2)),
        None
    );
    assert_eq!(
        overlap("2026-10-17T09:15", Some("2026-10-17T10:30"), Some(2)),
        Some(1)
    );
    // Open-ended: everything that ends after the start.
    assert_eq!(overlap("2026-10-17T09:30", None, None), Some(2));
    assert_eq!(overlap("2026-10-17T10:30", None, None), Some(1));
    assert_eq!(overlap("2026-10-17T11:00", None, None), None);
}

#[test]
fn the_running_entry_is_open_ended_for_overlaps() {
    let mut store = store();
    with_entries(&mut store, &[entry(1, WEB, None, "2026-10-17T09:00", None)]);
    let overlap = |start: &str, end: &str| {
        read(&store, |db| db.first_overlap(t(start), Some(t(end)), None)).map(|e| e.id.get())
    };
    assert_eq!(overlap("2026-10-17T12:00", "2026-10-17T13:00"), Some(1));
    assert_eq!(overlap("2026-10-17T08:00", "2026-10-17T09:00"), None);
    assert_eq!(read(&store, |db| db.running()).map(|e| e.id.get()), Some(1));
    assert_eq!(
        read(&store, |db| db.entry(EntryId::new(1))).map(|e| e.end),
        Some(None)
    );
    assert_eq!(read(&store, |db| db.entry(EntryId::new(2))), None);
}

#[test]
fn started_between_takes_the_start_in_a_half_open_range() {
    let mut store = store();
    with_entries(
        &mut store,
        &[
            entry(1, WEB, None, "2026-10-16T23:30", Some("2026-10-17T00:30")),
            entry(2, WEB, None, "2026-10-17T00:30", Some("2026-10-17T01:00")),
            entry(3, API, None, "2026-10-17T23:59", Some("2026-10-18T00:10")),
            entry(4, API, None, "2026-10-18T00:10", None),
        ],
    );
    let between =
        |from: &str, to: &str| ids(&read(&store, |db| db.started_between(t(from), t(to))));
    assert_eq!(between("2026-10-17T00:00", "2026-10-18T00:00"), [2, 3]);
    assert_eq!(between("2026-10-17T00:30", "2026-10-18T00:10"), [2, 3]);
    assert!(between("2026-10-18T00:00", "2026-10-17T00:00").is_empty());
    assert_eq!(ids(&read(&store, |db| db.all_entries())), [1, 2, 3, 4]);
}

#[test]
fn recent_combos_are_distinct_newest_first() {
    let mut store = store();
    with_entries(
        &mut store,
        &[
            entry(
                1,
                WEB,
                Some(REVIEW),
                "2026-10-17T09:00",
                Some("2026-10-17T10:00"),
            ),
            entry(2, API, None, "2026-10-17T10:00", Some("2026-10-17T11:00")),
            entry(3, WEB, None, "2026-10-17T11:00", Some("2026-10-17T12:00")),
            entry(
                4,
                WEB,
                Some(REVIEW),
                "2026-10-17T12:00",
                Some("2026-10-17T13:00"),
            ),
        ],
    );
    let combo = |project, task| Combo { project, task };
    assert_eq!(
        read(&store, |db| db.recent_combos()),
        [combo(WEB, Some(REVIEW)), combo(WEB, None), combo(API, None)]
    );
}

#[test]
fn start_spans_and_task_totals_cover_the_running_entry() {
    let mut store = store();
    with_entries(
        &mut store,
        &[
            entry(
                1,
                WEB,
                Some(REVIEW),
                "2026-10-15T09:00",
                Some("2026-10-15T10:00"),
            ),
            entry(
                2,
                WEB,
                Some(REVIEW),
                "2026-10-16T09:00",
                Some("2026-10-16T09:30"),
            ),
            entry(3, WEB, None, "2026-10-17T09:00", Some("2026-10-17T10:00")),
            entry(4, WEB, Some(REVIEW), "2026-10-17T10:00", None),
        ],
    );
    let spans = read(&store, |db| db.start_spans());
    assert_eq!(spans.len(), 1, "API has no entries");
    assert_eq!(spans[&WEB], (t("2026-10-15T09:00"), t("2026-10-17T10:00")));

    let totals = read(&store, |db| db.task_totals(t("2026-10-17T10:15")));
    assert_eq!(
        totals.get(&REVIEW),
        Some(&TaskTotal {
            seconds: (60 + 30 + 15) * 60,
            last_start: Some(t("2026-10-17T10:00")),
        })
    );
    assert_eq!(
        totals.get(&BUILD),
        None,
        "a task without entries is missing"
    );
    // A clock that went back never makes the running entry count negative.
    let back = read(&store, |db| db.task_totals(t("2026-10-17T09:00")));
    assert_eq!(back[&REVIEW].seconds, 90 * 60);
}

#[test]
fn entries_stream_in_start_order() {
    let mut store = store();
    with_entries(
        &mut store,
        &[
            entry(1, WEB, None, "2026-10-17T11:00", Some("2026-10-17T12:00")),
            entry(2, WEB, None, "2026-10-17T09:00", Some("2026-10-17T10:00")),
            entry(3, API, None, "2026-10-17T10:00", Some("2026-10-17T11:00")),
        ],
    );
    let mut seen = Vec::new();
    store
        .read(|db| {
            db.for_each_entry_by_start(|e| {
                seen.push(e.id.get());
                Ok::<_, StoreError>(())
            })
        })
        .unwrap();
    assert_eq!(seen, [2, 3, 1]);
}

#[test]
fn take_id_continues_the_counter_and_never_reuses_an_id() {
    let mut store = store();
    with_entries(
        &mut store,
        &[
            entry(1, WEB, None, "2026-10-17T09:00", Some("2026-10-17T10:00")),
            entry(2, WEB, None, "2026-10-17T10:00", Some("2026-10-17T11:00")),
        ],
    );
    let next = store
        .write(|db| {
            db.delete_entry(EntryId::new(2))?;
            db.take_id(IdKind::Entry)
        })
        .unwrap();
    assert_eq!(next, 3, "the deleted newest ID is not handed out again");
    assert_eq!(read(&store, |db| db.counters()).next_entry, 4);
}

#[test]
fn updates_and_deletes_of_missing_rows_are_errors() {
    let mut store = store();
    let now = t("2026-10-17T12:00");
    let mut err = |f: &dyn Fn(&Db<'_>) -> Result<(), StoreError>| store.write(f).unwrap_err();
    assert!(matches!(
        err(&|db| db.delete_entry(EntryId::new(42))),
        StoreError::RowMissing("entry", 42)
    ));
    assert!(matches!(
        err(&|db| db.stop_entry(EntryId::new(42), now, now)),
        StoreError::RowMissing("running entry", 42)
    ));
    assert!(matches!(
        err(&|db| db.set_project_archived(ProjectId::new(9), Some(now))),
        StoreError::RowMissing("project", 9)
    ));
    assert!(matches!(
        err(&|db| db.update_task(TaskId::new(9), &name("X"), None)),
        StoreError::RowMissing("task", 9)
    ));
}

#[test]
fn a_failed_write_leaves_nothing_behind() {
    let mut store = store();
    let before = read(&store, |db| db.counters());
    let result: Result<(), StoreError> = store.write(|db| {
        let id = db.take_id(IdKind::Entry)?;
        db.insert_entry(&entry(id, WEB, None, "2026-10-17T09:00", None))?;
        // A second running entry breaks `one_running` (R4): the whole write rolls back.
        let id = db.take_id(IdKind::Entry)?;
        db.insert_entry(&entry(id, API, None, "2026-10-17T10:00", None))
    });
    assert!(matches!(result, Err(StoreError::Sqlite(_))));
    assert!(read(&store, |db| db.all_entries()).is_empty());
    assert_eq!(read(&store, |db| db.counters()), before);
}

#[test]
fn stop_and_update_change_the_row() {
    let mut store = store();
    with_entries(&mut store, &[entry(1, WEB, None, "2026-10-17T09:00", None)]);
    let end = t("2026-10-17T10:00");
    store
        .write(|db| db.stop_entry(EntryId::new(1), end, end))
        .unwrap();
    let stopped = read(&store, |db| db.entry(EntryId::new(1))).unwrap();
    assert_eq!((stopped.end, stopped.updated_at), (Some(end), end));
    assert_eq!(read(&store, |db| db.running()), None);

    let moved = Entry {
        project: API,
        ..entry(1, API, None, "2026-10-17T09:30", Some("2026-10-17T10:30"))
    };
    store.write(|db| db.update_entry(&moved)).unwrap();
    assert_eq!(read(&store, |db| db.entry(EntryId::new(1))), Some(moved));
}
