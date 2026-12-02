//! Given World / when Command / then data-or-error: tracking (R4, R5, R10–R13) and typed
//! local times (OQ-6). The port of tt-core's `decide_tracking.rs` onto the services
//! (changes/2026-12-02-simplify-core, plan step 3).

mod world;

use jiff::civil;
use tt_app::Changes;
use tt_core::testing::{at, berlin, ctx_berlin};
use tt_core::{
    ClientId, Combo, Command, Ctx, DomainError, Entry, EntryId, Instant, ItemRef, Note, ProjectId,
    RoundingRule, Settings, Snapshot, TaskChoice, TaskId,
};
use world::{SnapshotExt, World, run, when};

const WEB: ProjectId = ProjectId::new(1);
const API: ProjectId = ProjectId::new(2);
const REVIEW: TaskId = TaskId::new(1);

fn ctx(local: &str) -> Ctx {
    ctx_berlin(local)
}

fn t(local: &str) -> Instant {
    at(&berlin(), local)
}

fn dt(local: &str) -> civil::DateTime {
    local.parse().unwrap()
}

/// Acme (1) with Web (1) and its task Review (1); Beta (2) with API (2). No entries.
fn catalog() -> World {
    let c = ctx("2026-10-17T08:00");
    run(
        World::empty(),
        &c,
        [
            Command::CreateClient {
                name: "Acme".into(),
                abbreviation: None,
                rule: RoundingRule::default(),
            },
            Command::CreateProject {
                client: ClientId::new(1),
                name: "Web".into(),
                abbreviation: None,
            },
            Command::CreateTask {
                project: WEB,
                name: "Review".into(),
                abbreviation: None,
            },
            Command::CreateClient {
                name: "Beta".into(),
                abbreviation: None,
                rule: RoundingRule::default(),
            },
            Command::CreateProject {
                client: ClientId::new(2),
                name: "API".into(),
                abbreviation: None,
            },
        ],
    )
}

fn start(project: ProjectId, task: TaskChoice) -> Command {
    Command::Start { project, task }
}

fn add(project: ProjectId, start: &str, end: &str) -> Command {
    Command::AddEntry {
        project,
        task: TaskChoice::NoTask,
        start: dt(start),
        end: dt(end),
        note: None,
    }
}

/// The catalog, plus Web running since 09:00 (entry 1).
fn web_running() -> World {
    run(
        catalog(),
        &ctx("2026-10-17T09:00"),
        [start(WEB, TaskChoice::NoTask)],
    )
}

fn running_entry(id: u64, project: ProjectId, task: Option<TaskId>, start: Instant) -> Entry {
    Entry {
        id: EntryId::new(id),
        project,
        task,
        start,
        end: None,
        note: None,
        created_at: start,
        updated_at: start,
    }
}

/// The entry with the highest id: the one a command just added.
fn newest(snapshot: &Snapshot) -> &Entry {
    snapshot.entries.iter().max_by_key(|e| e.id).unwrap()
}

#[test]
fn start_when_idle_creates_a_running_entry_at_now() {
    let (changes, snapshot) = when(
        &catalog(),
        &ctx("2026-10-17T09:00"),
        start(WEB, TaskChoice::Existing(REVIEW)),
    )
    .unwrap();
    let entry = running_entry(1, WEB, Some(REVIEW), t("2026-10-17T09:00"));
    assert_eq!(changes, Changes::ENTRIES);
    assert_eq!(snapshot.entries, std::slice::from_ref(&entry));
    assert_eq!(snapshot.running(), Some(&entry));
}

#[test]
fn switch_stops_then_starts_at_the_same_instant() {
    let now = t("2026-10-17T10:22");
    let (changes, snapshot) = when(
        &web_running(),
        &ctx("2026-10-17T10:22"),
        start(API, TaskChoice::NoTask),
    )
    .unwrap();
    assert_eq!(changes, Changes::ENTRIES);
    let stopped = snapshot.entry(EntryId::new(1)).unwrap();
    assert_eq!(stopped.end, Some(now));
    assert_eq!(stopped.updated_at, now);
    assert_eq!(
        snapshot.entry(EntryId::new(2)),
        Some(&running_entry(2, API, None, now))
    );
    assert_eq!(snapshot.running().map(|e| e.id), Some(EntryId::new(2)));
}

#[test]
fn switch_to_a_new_task_creates_it_between_stop_and_start() {
    // The service writes in the order stop → task → entry; the database shows the end state
    // of each part.
    let now = t("2026-10-17T10:00");
    let (changes, snapshot) = when(
        &web_running(),
        &ctx("2026-10-17T10:00"),
        start(WEB, TaskChoice::New("Deploy".into())),
    )
    .unwrap();
    assert_eq!(
        changes,
        Changes {
            entries: true,
            catalog: true,
            settings: false
        }
    );
    assert_eq!(snapshot.entry(EntryId::new(1)).unwrap().end, Some(now));
    let task = snapshot.catalog().task(TaskId::new(2)).unwrap();
    assert_eq!((task.id, task.name.as_str()), (TaskId::new(2), "Deploy"));
    let started = snapshot.running().unwrap();
    assert_eq!(started.id, EntryId::new(2));
    assert_eq!(started.task, Some(TaskId::new(2)));
}

#[test]
fn switching_to_the_running_combo_does_nothing() {
    let (changes, _) = when(
        &web_running(),
        &ctx("2026-10-17T10:00"),
        start(WEB, TaskChoice::NoTask),
    )
    .unwrap();
    assert!(changes.is_empty());
    // A different task on the same project is a different combo.
    let (changes, snapshot) = when(
        &web_running(),
        &ctx("2026-10-17T10:00"),
        start(WEB, TaskChoice::Existing(REVIEW)),
    )
    .unwrap();
    assert_eq!(changes, Changes::ENTRIES);
    assert_eq!(
        snapshot.entry(EntryId::new(1)).unwrap().end,
        Some(t("2026-10-17T10:00"))
    );
    assert_eq!(snapshot.running().map(|e| e.id), Some(EntryId::new(2)));
}

#[test]
fn ending_an_entry_in_the_second_it_started_discards_it() {
    let same_second = ctx("2026-10-17T09:00");
    let (changes, snapshot) =
        when(&web_running(), &same_second, Command::Stop { at: None }).unwrap();
    assert_eq!(changes, Changes::ENTRIES);
    assert!(snapshot.entry(EntryId::new(1)).is_none());

    let (changes, snapshot) =
        when(&web_running(), &same_second, start(API, TaskChoice::NoTask)).unwrap();
    assert_eq!(changes, Changes::ENTRIES);
    assert!(snapshot.entry(EntryId::new(1)).is_none());
    assert_eq!(
        snapshot.running(),
        Some(&running_entry(2, API, None, t("2026-10-17T09:00")))
    );
}

#[test]
fn stop_at_a_typed_past_time_fixes_a_forgotten_stop() {
    let (changes, snapshot) = when(
        &web_running(),
        &ctx("2026-10-17T18:00"),
        Command::Stop {
            at: Some(dt("2026-10-17T12:30")),
        },
    )
    .unwrap();
    assert_eq!(changes, Changes::ENTRIES);
    let stopped = snapshot.entry(EntryId::new(1)).unwrap();
    assert_eq!(stopped.end, Some(t("2026-10-17T12:30")));
    assert_eq!(stopped.updated_at, t("2026-10-17T18:00"));
}

#[test]
fn stop_rejects_bad_times_and_an_idle_timer() {
    let world = web_running();
    let c = ctx("2026-10-17T12:00");
    let stop_at = |local: &str| Command::Stop {
        at: Some(dt(local)),
    };
    assert_eq!(
        when(&world, &c, stop_at("2026-10-17T09:00")).unwrap_err(),
        DomainError::EndNotAfterStart
    );
    assert_eq!(
        when(&world, &c, stop_at("2026-10-17T08:00")).unwrap_err(),
        DomainError::EndNotAfterStart
    );
    assert_eq!(
        when(&world, &c, stop_at("2026-10-17T12:01")).unwrap_err(),
        DomainError::EndInFuture
    );
    assert_eq!(
        when(&catalog(), &c, Command::Stop { at: None }).unwrap_err(),
        DomainError::NotRunning
    );
}

#[test]
fn a_clock_that_went_back_is_rejected_not_adjusted() {
    let earlier = ctx("2026-10-17T08:59");
    assert_eq!(
        when(&web_running(), &earlier, start(API, TaskChoice::NoTask)).unwrap_err(),
        DomainError::EndNotAfterStart
    );
    // A finished entry that ends after `now` also blocks a start.
    let world = run(
        catalog(),
        &ctx("2026-10-17T11:00"),
        [add(WEB, "2026-10-17T09:00", "2026-10-17T10:00")],
    );
    assert_eq!(
        when(
            &world,
            &ctx("2026-10-17T09:30"),
            start(API, TaskChoice::NoTask)
        )
        .unwrap_err(),
        DomainError::Overlap {
            with: EntryId::new(1),
            start: t("2026-10-17T09:00"),
            end: Some(t("2026-10-17T10:00"))
        }
    );
}

#[test]
fn add_entry_after_the_fact() {
    let (changes, snapshot) = when(
        &catalog(),
        &ctx("2026-10-17T18:00"),
        Command::AddEntry {
            project: WEB,
            task: TaskChoice::Existing(REVIEW),
            start: dt("2026-10-17T09:00"),
            end: dt("2026-10-17T10:22"),
            note: Some("  standup + review ".into()),
        },
    )
    .unwrap();
    assert_eq!(changes, Changes::ENTRIES);
    assert_eq!(
        snapshot.entries,
        [Entry {
            id: EntryId::new(1),
            project: WEB,
            task: Some(REVIEW),
            start: t("2026-10-17T09:00"),
            end: Some(t("2026-10-17T10:22")),
            note: Note::parse("standup + review").unwrap(),
            created_at: t("2026-10-17T18:00"),
            updated_at: t("2026-10-17T18:00"),
        }]
    );
}

#[test]
fn overlaps_are_rejected_naming_the_entry_and_boundaries_may_touch() {
    let c = ctx("2026-10-17T18:00");
    let world = run(
        catalog(),
        &c,
        [add(WEB, "2026-10-17T09:00", "2026-10-17T10:00")],
    );
    let conflict = DomainError::Overlap {
        with: EntryId::new(1),
        start: t("2026-10-17T09:00"),
        end: Some(t("2026-10-17T10:00")),
    };
    assert_eq!(
        when(&world, &c, add(API, "2026-10-17T09:59", "2026-10-17T11:00")).unwrap_err(),
        conflict
    );
    assert_eq!(
        when(&world, &c, add(API, "2026-10-17T08:00", "2026-10-17T12:00")).unwrap_err(),
        conflict
    );
    assert_eq!(
        when(&world, &c, add(API, "2026-10-17T09:15", "2026-10-17T09:45")).unwrap_err(),
        conflict
    );
    // Half-open intervals: sharing a boundary is fine on both sides.
    assert!(when(&world, &c, add(API, "2026-10-17T10:00", "2026-10-17T11:00")).is_ok());
    assert!(when(&world, &c, add(API, "2026-10-17T08:00", "2026-10-17T09:00")).is_ok());
}

#[test]
fn the_running_entry_counts_until_now_for_overlaps() {
    let world = web_running();
    assert_eq!(
        when(
            &world,
            &ctx("2026-10-17T12:00"),
            add(API, "2026-10-17T11:00", "2026-10-17T11:30")
        )
        .unwrap_err(),
        DomainError::Overlap {
            with: EntryId::new(1),
            start: t("2026-10-17T09:00"),
            end: None
        }
    );
    assert!(
        when(
            &world,
            &ctx("2026-10-17T12:00"),
            add(API, "2026-10-17T08:00", "2026-10-17T09:00")
        )
        .is_ok()
    );
}

#[test]
fn times_in_the_future_or_backwards_are_rejected() {
    let c = ctx("2026-10-17T12:00");
    let world = catalog();
    assert_eq!(
        when(&world, &c, add(WEB, "2026-10-17T12:01", "2026-10-17T13:00")).unwrap_err(),
        DomainError::StartInFuture
    );
    assert_eq!(
        when(&world, &c, add(WEB, "2026-10-17T11:00", "2026-10-17T12:01")).unwrap_err(),
        DomainError::EndInFuture
    );
    assert_eq!(
        when(&world, &c, add(WEB, "2026-10-17T11:00", "2026-10-17T11:00")).unwrap_err(),
        DomainError::EndNotAfterStart
    );
    // Up to now is fine.
    assert!(when(&world, &c, add(WEB, "2026-10-17T11:00", "2026-10-17T12:00")).is_ok());
}

#[test]
fn typed_times_in_the_dst_gap_or_fold_are_rejected() {
    let c = ctx("2026-10-26T12:00");
    let world = catalog();
    assert_eq!(
        when(&world, &c, add(WEB, "2026-03-29T02:30", "2026-03-29T04:00")).unwrap_err(),
        DomainError::NonexistentLocalTime
    );
    assert_eq!(
        when(&world, &c, add(WEB, "2026-10-25T01:00", "2026-10-25T02:30")).unwrap_err(),
        DomainError::AmbiguousLocalTime
    );
    // Right after the changes, the times are unambiguous again.
    assert!(when(&world, &c, add(WEB, "2026-10-25T03:00", "2026-10-25T04:00")).is_ok());
    assert_eq!(
        when(
            &world,
            &c,
            add(WEB, "2026-10-17T09:00:00.5", "2026-10-17T10:00")
        )
        .unwrap_err(),
        DomainError::SubsecondTime
    );
}

#[test]
fn an_entry_across_the_dst_fold_is_measured_in_real_seconds() {
    // 01:30 to 03:30 local on the night the clocks go back is three real hours.
    let (_, snapshot) = when(
        &catalog(),
        &ctx("2026-10-26T12:00"),
        add(WEB, "2026-10-25T01:30", "2026-10-25T03:30"),
    )
    .unwrap();
    let entry = snapshot.entry(EntryId::new(1)).unwrap();
    assert_eq!(entry.duration_until(t("2026-10-26T12:00")), 3 * 3600);
}

#[test]
fn editing_the_running_entry_keeps_it_running() {
    let (changes, snapshot) = when(
        &web_running(),
        &ctx("2026-10-17T11:00"),
        Command::EditEntry {
            id: EntryId::new(1),
            project: API,
            task: TaskChoice::NoTask,
            start: dt("2026-10-17T08:45"),
            end: None,
            note: Some("moved".into()),
        },
    )
    .unwrap();
    assert_eq!(changes, Changes::ENTRIES);
    assert_eq!(snapshot.entries.len(), 1);
    let running = snapshot.running().unwrap();
    assert_eq!(
        (running.id, running.project, running.start),
        (EntryId::new(1), API, t("2026-10-17T08:45"))
    );
    assert_eq!(running.note.as_ref().map(Note::as_str), Some("moved"));
    assert_eq!(running.created_at, t("2026-10-17T09:00"));
    assert_eq!(running.updated_at, t("2026-10-17T11:00"));
}

#[test]
fn editing_the_running_entry_with_an_end_stops_it() {
    let (_, snapshot) = when(
        &web_running(),
        &ctx("2026-10-17T11:00"),
        Command::EditEntry {
            id: EntryId::new(1),
            project: WEB,
            task: TaskChoice::NoTask,
            start: dt("2026-10-17T09:00"),
            end: Some(dt("2026-10-17T10:00")),
            note: None,
        },
    )
    .unwrap();
    assert!(snapshot.running().is_none());
}

#[test]
fn editing_a_finished_entry() {
    let c = ctx("2026-10-17T18:00");
    let world = run(
        catalog(),
        &c,
        [
            add(WEB, "2026-10-17T09:00", "2026-10-17T10:00"),
            add(API, "2026-10-17T10:00", "2026-10-17T11:00"),
        ],
    );
    let edit = |start: &str, end: Option<&str>| Command::EditEntry {
        id: EntryId::new(1),
        project: WEB,
        task: TaskChoice::NoTask,
        start: dt(start),
        end: end.map(dt),
        note: None,
    };
    // Moving within its own old interval doesn't conflict with itself.
    assert!(
        when(
            &world,
            &c,
            edit("2026-10-17T09:30", Some("2026-10-17T10:00"))
        )
        .is_ok()
    );
    assert_eq!(
        when(
            &world,
            &c,
            edit("2026-10-17T09:00", Some("2026-10-17T10:30"))
        )
        .unwrap_err(),
        DomainError::Overlap {
            with: EntryId::new(2),
            start: t("2026-10-17T10:00"),
            end: Some(t("2026-10-17T11:00"))
        }
    );
    assert_eq!(
        when(&world, &c, edit("2026-10-17T09:00", None)).unwrap_err(),
        DomainError::EndRequired
    );
    let (changes, _) = when(
        &world,
        &c,
        edit("2026-10-17T09:00", Some("2026-10-17T10:00")),
    )
    .unwrap();
    assert!(changes.is_empty(), "unchanged edit changes nothing");
}

#[test]
fn a_task_must_belong_to_the_entrys_project() {
    assert_eq!(
        when(
            &catalog(),
            &ctx("2026-10-17T09:00"),
            start(API, TaskChoice::Existing(REVIEW))
        )
        .unwrap_err(),
        DomainError::TaskNotInProject {
            task: REVIEW,
            project: API
        }
    );
    assert_eq!(
        when(
            &catalog(),
            &ctx("2026-10-17T09:00"),
            start(ProjectId::new(9), TaskChoice::NoTask)
        )
        .unwrap_err(),
        DomainError::UnknownProject(ProjectId::new(9))
    );
}

#[test]
fn delete_entry_and_ids_are_never_reused() {
    let c = ctx("2026-10-17T18:00");
    let world = run(
        catalog(),
        &c,
        [
            add(WEB, "2026-10-17T09:00", "2026-10-17T10:00"),
            add(WEB, "2026-10-17T10:00", "2026-10-17T11:00"),
            Command::DeleteEntry {
                id: EntryId::new(2),
            },
        ],
    );
    let (_, snapshot) = when(&world, &c, add(WEB, "2026-10-17T12:00", "2026-10-17T13:00")).unwrap();
    assert_eq!(newest(&snapshot).id, EntryId::new(3));
    assert_eq!(
        when(
            &world,
            &c,
            Command::DeleteEntry {
                id: EntryId::new(2)
            }
        )
        .unwrap_err(),
        DomainError::UnknownEntry(EntryId::new(2))
    );
}

#[test]
fn notes_are_optional_and_limited() {
    let c = ctx("2026-10-17T18:00");
    let with_note = |note: String| Command::AddEntry {
        project: WEB,
        task: TaskChoice::NoTask,
        start: dt("2026-10-17T09:00"),
        end: dt("2026-10-17T10:00"),
        note: Some(note),
    };
    let (_, snapshot) = when(&catalog(), &c, with_note("   ".into())).unwrap();
    assert!(snapshot.entry(EntryId::new(1)).unwrap().note.is_none());
    assert_eq!(
        when(&catalog(), &c, with_note("x".repeat(Note::MAX_CHARS + 1))).unwrap_err(),
        DomainError::NoteTooLong {
            max: Note::MAX_CHARS
        }
    );
}

#[test]
fn recent_combos_are_distinct_newest_first() {
    let c = ctx("2026-10-17T18:00");
    let world = run(
        catalog(),
        &c,
        [
            add(WEB, "2026-10-17T09:00", "2026-10-17T10:00"),
            add(API, "2026-10-17T10:00", "2026-10-17T11:00"),
            add(WEB, "2026-10-17T11:00", "2026-10-17T12:00"),
        ],
    );
    let combo = |project| Combo {
        project,
        task: None,
    };
    let recents = |world: &World| -> Vec<Combo> {
        let app = world.app();
        app.recents()
            .unwrap()
            .into_iter()
            .map(|r| r.combo)
            .collect()
    };
    // The default limit (recents_n = 8) leaves room for both.
    assert_eq!(recents(&world), [combo(WEB), combo(API)]);
    let settings = Settings {
        recents_n: 1,
        ..world.snapshot().catalog().settings().clone()
    };
    let one = run(world, &c, [Command::UpdateSettings { settings }]);
    assert_eq!(recents(&one), [combo(WEB)]);
}

#[test]
fn state_with_entries_round_trips_through_serde() {
    let world = run(
        web_running(),
        &ctx("2026-10-17T10:00"),
        [start(API, TaskChoice::NoTask)],
    );
    let snapshot = world.snapshot();
    let json = serde_json::to_string(&snapshot).unwrap();
    let back: Snapshot = serde_json::from_str(&json).unwrap();
    assert_eq!(back, snapshot);
    assert_eq!(back.running().map(|e| e.id), Some(EntryId::new(2)));
}

// R2b: no booking onto an inactive project (changes/2026-11-05-archive-projects).

fn archive(world: World, project: ProjectId, local: &str) -> World {
    run(
        world,
        &ctx(local),
        [Command::ArchiveProject { id: project }],
    )
}

const WEB_ARCHIVED: DomainError = DomainError::Archived {
    item: ItemRef::Project(WEB),
};

#[test]
fn starting_or_switching_onto_an_archived_project_is_rejected() {
    let world = archive(catalog(), WEB, "2026-10-17T08:30");
    let c = ctx("2026-10-17T09:00");
    for task in [
        TaskChoice::NoTask,
        TaskChoice::Existing(REVIEW),
        TaskChoice::New("Docs".into()),
    ] {
        assert_eq!(
            when(&world, &c, start(WEB, task)).unwrap_err(),
            WEB_ARCHIVED
        );
    }
    // A switch away from a running active project, too.
    let running_api = run(world, &c, [start(API, TaskChoice::NoTask)]);
    assert_eq!(
        when(
            &running_api,
            &ctx("2026-10-17T09:30"),
            start(WEB, TaskChoice::NoTask)
        )
        .unwrap_err(),
        WEB_ARCHIVED
    );
}

#[test]
fn adding_an_entry_on_an_archived_project_is_rejected() {
    let world = archive(catalog(), WEB, "2026-10-17T08:30");
    assert_eq!(
        when(
            &world,
            &ctx("2026-10-17T12:00"),
            add(WEB, "2026-10-17T09:00", "2026-10-17T10:00")
        )
        .unwrap_err(),
        WEB_ARCHIVED
    );
}

fn edit_to(id: u64, project: ProjectId, task: TaskChoice, start: &str, end: &str) -> Command {
    Command::EditEntry {
        id: EntryId::new(id),
        project,
        task,
        start: dt(start),
        end: Some(dt(end)),
        note: Some("fixed".into()),
    }
}

/// Entry 1 on Web/Review, entry 2 on API, then Web is archived.
fn entries_then_web_archived(c: &Ctx) -> World {
    run(
        catalog(),
        c,
        [
            Command::AddEntry {
                project: WEB,
                task: TaskChoice::Existing(REVIEW),
                start: dt("2026-10-17T09:00"),
                end: dt("2026-10-17T10:00"),
                note: None,
            },
            add(API, "2026-10-17T10:00", "2026-10-17T11:00"),
            Command::ArchiveProject { id: WEB },
        ],
    )
}

#[test]
fn entries_on_an_archived_project_can_be_fixed_moved_away_or_deleted() {
    let c = ctx("2026-10-17T12:00");
    let world = entries_then_web_archived(&c);
    // The same combo with new times and a note.
    let fixed = edit_to(
        1,
        WEB,
        TaskChoice::Existing(REVIEW),
        "2026-10-17T08:45",
        "2026-10-17T09:50",
    );
    let (changes, snapshot) = when(&world, &c, fixed).unwrap();
    assert_eq!(changes, Changes::ENTRIES);
    assert_eq!(
        snapshot.entry(EntryId::new(1)),
        Some(&Entry {
            id: EntryId::new(1),
            project: WEB,
            task: Some(REVIEW),
            start: t("2026-10-17T08:45"),
            end: Some(t("2026-10-17T09:50")),
            note: Note::parse("fixed").unwrap(),
            created_at: t("2026-10-17T12:00"),
            updated_at: t("2026-10-17T12:00"),
        })
    );
    // Moved away to an active project.
    let moved = edit_to(
        1,
        API,
        TaskChoice::NoTask,
        "2026-10-17T09:00",
        "2026-10-17T10:00",
    );
    assert!(when(&world, &c, moved).is_ok());
    // Deleted.
    assert!(
        when(
            &world,
            &c,
            Command::DeleteEntry {
                id: EntryId::new(1)
            }
        )
        .is_ok()
    );
}

#[test]
fn moving_an_entry_onto_an_archived_project_is_rejected() {
    let c = ctx("2026-10-17T12:00");
    let world = entries_then_web_archived(&c);
    // From API onto archived Web.
    let onto = edit_to(
        2,
        WEB,
        TaskChoice::NoTask,
        "2026-10-17T10:00",
        "2026-10-17T11:00",
    );
    assert_eq!(when(&world, &c, onto).unwrap_err(), WEB_ARCHIVED);
    // Another combo within archived Web (dropping the task, or a new task) is a new booking.
    let no_task = edit_to(
        1,
        WEB,
        TaskChoice::NoTask,
        "2026-10-17T09:00",
        "2026-10-17T10:00",
    );
    assert_eq!(when(&world, &c, no_task).unwrap_err(), WEB_ARCHIVED);
    let new_task = edit_to(
        1,
        WEB,
        TaskChoice::New("Docs".into()),
        "2026-10-17T09:00",
        "2026-10-17T10:00",
    );
    assert_eq!(when(&world, &c, new_task).unwrap_err(), WEB_ARCHIVED);
}

#[test]
fn an_archived_client_makes_its_projects_unbookable() {
    // R2g, R2h (changes/2026-11-05-archive-clients): the client comes first in the error.
    let c = ctx("2026-10-17T12:00");
    let world = run(
        catalog(),
        &c,
        [
            Command::AddEntry {
                project: WEB,
                task: TaskChoice::Existing(REVIEW),
                start: dt("2026-10-17T09:00"),
                end: dt("2026-10-17T10:00"),
                note: None,
            },
            add(API, "2026-10-17T10:00", "2026-10-17T11:00"),
            Command::ArchiveProject { id: WEB },
            Command::ArchiveClient {
                id: ClientId::new(1),
            },
        ],
    );
    let acme_archived = DomainError::Archived {
        item: ItemRef::Client(ClientId::new(1)),
    };
    assert_eq!(
        when(&world, &c, start(WEB, TaskChoice::NoTask)).unwrap_err(),
        acme_archived
    );
    assert_eq!(
        when(&world, &c, add(WEB, "2026-10-17T07:00", "2026-10-17T08:00")).unwrap_err(),
        acme_archived
    );
    // Moving the API entry onto Web is a new booking.
    let onto = edit_to(
        2,
        WEB,
        TaskChoice::NoTask,
        "2026-10-17T10:00",
        "2026-10-17T11:00",
    );
    assert_eq!(when(&world, &c, onto).unwrap_err(), acme_archived);
    // The Web entry keeps its combo with new times, or moves away to an active project.
    let fixed = edit_to(
        1,
        WEB,
        TaskChoice::Existing(REVIEW),
        "2026-10-17T08:45",
        "2026-10-17T09:50",
    );
    assert!(when(&world, &c, fixed).is_ok());
    let moved = edit_to(
        1,
        API,
        TaskChoice::NoTask,
        "2026-10-17T09:00",
        "2026-10-17T10:00",
    );
    assert!(when(&world, &c, moved).is_ok());
}
