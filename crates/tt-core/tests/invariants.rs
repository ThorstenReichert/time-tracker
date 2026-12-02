//! The invariant checks on their own (spec R32, changes/2026-12-02-simplify-core): the catalog
//! check, and one test per branch of the streamed entry check.

use tt_core::testing::{at, berlin};
use tt_core::{
    Catalog, Client, ClientId, Counters, Entry, EntryCheck, EntryId, Instant, InvariantViolation,
    Name, Project, ProjectId, RoundingRule, Settings, Task, TaskId, check_catalog,
};

const ACME: ClientId = ClientId::new(1);
const WEB: ProjectId = ProjectId::new(1);
const API: ProjectId = ProjectId::new(2);
const REVIEW: TaskId = TaskId::new(1);
const DESIGN: TaskId = TaskId::new(2);

fn t(local: &str) -> Instant {
    at(&berlin(), local)
}

const COUNTERS: Counters = Counters {
    next_client: 2,
    next_project: 3,
    next_task: 3,
    next_entry: 10,
};

/// Acme (1) / Web (1) with Review (1); API (2) with Design (2). `archived` archives Web.
fn catalog(archived: bool) -> Catalog {
    let now = t("2026-10-17T08:00");
    let name = |s: &str| Name::parse(s).unwrap();
    Catalog::from_parts(
        [Client {
            id: ACME,
            name: name("Acme"),
            abbreviation: None,
            rule: RoundingRule::default(),
            archived_at: None,
            created_at: now,
        }],
        [
            Project {
                id: WEB,
                client: ACME,
                name: name("Web"),
                abbreviation: None,
                archived_at: archived.then_some(now),
                created_at: now,
            },
            Project {
                id: API,
                client: ACME,
                name: name("API"),
                abbreviation: None,
                archived_at: None,
                created_at: now,
            },
        ],
        [
            Task {
                id: REVIEW,
                project: WEB,
                name: name("Review"),
                abbreviation: None,
                archived_at: None,
                created_at: now,
            },
            Task {
                id: DESIGN,
                project: API,
                name: name("Design"),
                abbreviation: None,
                archived_at: None,
                created_at: now,
            },
        ],
        Settings::default(),
    )
}

fn entry(
    id: u64,
    project: ProjectId,
    task: Option<TaskId>,
    start: &str,
    end: Option<&str>,
) -> Entry {
    Entry {
        id: EntryId::new(id),
        project,
        task,
        start: t(start),
        end: end.map(t),
        note: None,
        created_at: t(start),
        updated_at: t(start),
    }
}

/// Streams `entries` (already in start order) through the check.
fn check(catalog: &Catalog, entries: &[Entry]) -> Result<(), InvariantViolation> {
    check_catalog(catalog, &COUNTERS)?;
    let mut check = EntryCheck::new(catalog, &COUNTERS);
    entries.iter().try_for_each(|e| check.next(e))
}

fn violation(catalog: &Catalog, entries: &[Entry]) -> String {
    check(catalog, entries).unwrap_err().0
}

#[test]
fn valid_entries_pass_and_boundaries_may_touch() {
    let entries = [
        entry(
            1,
            WEB,
            Some(REVIEW),
            "2026-10-17T09:00",
            Some("2026-10-17T10:00"),
        ),
        entry(2, API, None, "2026-10-17T10:00", Some("2026-10-17T11:00")),
        entry(3, API, Some(DESIGN), "2026-10-17T11:00", None),
    ];
    check(&catalog(false), &entries).unwrap();
}

#[test]
fn two_running_entries_are_reported() {
    let entries = [
        entry(1, WEB, None, "2026-10-17T09:00", None),
        entry(2, API, None, "2026-10-17T10:00", None),
    ];
    assert_eq!(violation(&catalog(false), &entries), "2 running entries");
}

#[test]
fn an_entry_after_the_running_one_is_reported() {
    let entries = [
        entry(1, WEB, None, "2026-10-17T09:00", None),
        entry(2, API, None, "2026-10-17T10:00", Some("2026-10-17T11:00")),
    ];
    assert_eq!(
        violation(&catalog(false), &entries),
        "entry 2 starts after the running entry 1"
    );
}

#[test]
fn overlapping_entries_are_reported() {
    let entries = [
        entry(1, WEB, None, "2026-10-17T09:00", Some("2026-10-17T10:00")),
        entry(2, API, None, "2026-10-17T09:59", Some("2026-10-17T11:00")),
    ];
    assert_eq!(
        violation(&catalog(false), &entries),
        "entries 1 and 2 overlap"
    );
}

#[test]
fn an_end_not_after_the_start_is_reported() {
    let entries = [entry(
        1,
        WEB,
        None,
        "2026-10-17T09:00",
        Some("2026-10-17T09:00"),
    )];
    assert_eq!(
        violation(&catalog(false), &entries),
        "entry 1 doesn't end after its start"
    );
}

#[test]
fn a_task_of_another_project_is_reported() {
    let entries = [entry(
        1,
        WEB,
        Some(DESIGN),
        "2026-10-17T09:00",
        Some("2026-10-17T10:00"),
    )];
    assert_eq!(
        violation(&catalog(false), &entries),
        "entry 1: task 2 belongs to project 2, not 1"
    );
}

#[test]
fn missing_projects_and_tasks_are_reported() {
    let missing_project = [entry(1, ProjectId::new(9), None, "2026-10-17T09:00", None)];
    assert_eq!(
        violation(&catalog(false), &missing_project),
        "entry 1 refers to missing project 9"
    );
    let missing_task = [entry(
        1,
        WEB,
        Some(TaskId::new(9)),
        "2026-10-17T09:00",
        None,
    )];
    assert_eq!(
        violation(&catalog(false), &missing_task),
        "entry 1 refers to missing task 9"
    );
}

#[test]
fn an_id_not_below_the_counter_is_reported() {
    let entries = [entry(10, WEB, None, "2026-10-17T09:00", None)];
    assert_eq!(
        violation(&catalog(false), &entries),
        "entry 10 is not below the entry counter"
    );
}

#[test]
fn a_running_entry_on_an_archived_project_is_reported() {
    let entries = [
        entry(1, WEB, None, "2026-10-17T08:00", Some("2026-10-17T09:00")),
        entry(2, WEB, None, "2026-10-17T09:00", None),
    ];
    // A finished entry on an archived project is fine; the running one isn't.
    assert_eq!(
        violation(&catalog(true), &entries),
        "the running entry 2 is on archived project 1"
    );
}

#[test]
fn the_catalog_check_finds_a_counter_behind_an_id() {
    let c = catalog(false);
    check_catalog(&c, &COUNTERS).unwrap();
    let behind = Counters {
        next_task: 2,
        ..COUNTERS
    };
    assert_eq!(
        check_catalog(&c, &behind).unwrap_err().0,
        "task 2 is not below the task counter"
    );
}

// The hand-built tests from the old decide_catalog.rs and decide_tracking.rs: data the rules
// never write, as a hand-edited database could hold it (changes/2026-12-02-simplify-core).

fn client(id: u64, name: &str, abbreviation: Option<&str>) -> Client {
    Client {
        id: ClientId::new(id),
        name: Name::parse(name).unwrap(),
        abbreviation: abbreviation.map(|a| tt_core::Abbreviation::parse(a).unwrap()),
        rule: RoundingRule::default(),
        archived_at: None,
        created_at: t("2026-10-17T09:00"),
    }
}

fn clients_only(clients: impl IntoIterator<Item = Client>) -> Catalog {
    Catalog::from_parts(clients, [], [], Settings::default())
}

#[test]
fn loaded_data_that_breaks_an_invariant_is_detected() {
    let counters = Counters {
        next_client: 3,
        ..Counters::default()
    };
    let dup = clients_only([client(1, "Acme", None), client(2, "ACME", None)]);
    assert!(check_catalog(&dup, &counters).is_err());

    // A counter that isn't ahead of the IDs would reuse an ID.
    let behind = clients_only([client(1, "Acme", None)]);
    assert!(check_catalog(&behind, &Counters::default()).is_err());
}

#[test]
fn loaded_data_with_a_name_clashing_with_an_abbreviation_is_detected() {
    let counters = Counters {
        next_client: 3,
        ..Counters::default()
    };
    let valid = |clients: [Client; 2]| check_catalog(&clients_only(clients), &counters).is_ok();
    assert!(valid([
        client(1, "Acme", Some("ACME")),
        client(2, "Beta", Some("B"))
    ]));
    assert!(valid([
        client(1, "Acme", Some("B")),
        client(2, "Beta", None)
    ]));
    assert!(!valid([
        client(1, "Acme", Some("beta")),
        client(2, "Beta", None)
    ]));
    assert!(!valid([
        client(1, "Acme", Some("X")),
        client(2, "Beta", Some("x"))
    ]));
}

#[test]
fn a_running_entry_on_an_archived_project_breaks_the_invariants() {
    // The rules never write it (archiving the running project is rejected); a hand-edited
    // database would load read-only (AC-9).
    let entries = [entry(1, WEB, None, "2026-10-17T09:00", None)];
    let violation = violation(&catalog(true), &entries);
    assert!(violation.contains("archived project 1"), "{violation}");
}
