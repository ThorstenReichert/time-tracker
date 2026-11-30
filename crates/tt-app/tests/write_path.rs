//! The single write path (plan.md step 6): execute, publish, and recovery from store errors.

mod common;

use std::sync::mpsc;

use common::{API, Scratch, WEB, ctx, raw, setup_catalog};
use tt_app::AppError;
use tt_core::{Command, DomainError, EntryId, Event, TaskChoice};
use tt_store::{MIGRATIONS, Store};

fn start(project: tt_core::ProjectId) -> Command {
    Command::Start {
        project,
        task: TaskChoice::NoTask,
    }
}

fn loaded(scratch: &Scratch) -> tt_core::State {
    let (store, _) = Store::open(&scratch.db(), MIGRATIONS).unwrap();
    store.load().unwrap()
}

#[test]
fn execute_writes_swaps_and_publishes_in_order() {
    let scratch = Scratch::new();
    let app = scratch.open("2026-10-17T08:00");
    let (tx, rx) = mpsc::channel();
    app.subscribe(move |events| tx.send(events.to_vec()).unwrap());
    setup_catalog(&app);

    app.execute(&ctx("2026-10-17T09:00"), start(WEB)).unwrap();
    let events = app.execute(&ctx("2026-10-17T10:22"), start(API)).unwrap();
    assert!(matches!(
        events.as_slice(),
        [Event::EntryStopped { .. }, Event::EntryStarted { .. }]
    ));

    let published: Vec<Vec<Event>> = rx.try_iter().collect();
    assert_eq!(published.len(), 6, "four catalog commands, two starts");
    assert_eq!(published.last().unwrap(), &events);

    let running = app.running(&ctx("2026-10-17T10:30")).unwrap().unwrap();
    assert_eq!(
        (running.combo.label.as_str(), running.duration),
        ("Beta / API", 8 * 60)
    );
    assert_eq!(app.snapshot().unwrap(), loaded(&scratch));
}

#[test]
fn a_rejected_command_writes_and_publishes_nothing() {
    let scratch = Scratch::new();
    let app = scratch.open("2026-10-17T08:00");
    setup_catalog(&app);
    let (tx, rx) = mpsc::channel();
    app.subscribe(move |events| tx.send(events.to_vec()).unwrap());
    let before = app.snapshot().unwrap();

    let err = app
        .execute(&ctx("2026-10-17T09:00"), Command::Stop { at: None })
        .unwrap_err();
    assert!(matches!(err, AppError::Domain(DomainError::NotRunning)));
    // A no-op (same combo) is accepted with no events, and isn't published either.
    app.execute(&ctx("2026-10-17T09:00"), start(WEB)).unwrap();
    let noop = app.execute(&ctx("2026-10-17T09:05"), start(WEB)).unwrap();
    assert!(noop.is_empty());
    assert_eq!(rx.try_iter().count(), 1);
    assert_ne!(app.snapshot().unwrap(), before);
}

#[test]
fn a_store_error_reloads_state_from_the_database() {
    let scratch = Scratch::new();
    let app = scratch.open("2026-10-17T08:00");
    setup_catalog(&app);
    let before = app.snapshot().unwrap();

    // Fault injection: the next insert of an entry fails inside the transaction.
    let conn = raw(&scratch.db());
    conn.execute_batch(
        "CREATE TRIGGER inject BEFORE INSERT ON time_entry
         BEGIN SELECT RAISE(ABORT, 'injected failure'); END;",
    )
    .unwrap();
    let err = app
        .execute(&ctx("2026-10-17T09:00"), start(WEB))
        .unwrap_err();
    assert!(matches!(err, AppError::Store(_)), "{err:?}");
    assert_eq!(
        app.snapshot().unwrap(),
        before,
        "the candidate was discarded"
    );
    assert_eq!(app.status().broken, None);

    conn.execute_batch("DROP TRIGGER inject").unwrap();
    app.execute(&ctx("2026-10-17T09:00"), start(WEB)).unwrap();
    assert_eq!(app.snapshot().unwrap(), loaded(&scratch));
}

#[test]
fn the_database_is_the_authority_after_out_of_band_changes() {
    let scratch = Scratch::new();
    let app = scratch.open("2026-10-17T08:00");
    setup_catalog(&app);
    app.execute(&ctx("2026-10-17T09:00"), start(WEB)).unwrap();

    // The running entry disappears behind the app's back; stopping it can't find the row.
    raw(&scratch.db())
        .execute("DELETE FROM time_entry", [])
        .unwrap();
    let err = app
        .execute(&ctx("2026-10-17T10:00"), Command::Stop { at: None })
        .unwrap_err();
    assert!(matches!(err, AppError::Store(_)), "{err:?}");
    // The reload brought the memory in line with the database.
    assert!(
        app.snapshot()
            .unwrap()
            .entries()
            .get(EntryId::new(1))
            .is_none()
    );
    assert_eq!(app.snapshot().unwrap(), loaded(&scratch));
}

#[test]
fn a_failed_reload_stops_all_writes_and_reads() {
    let scratch = Scratch::new();
    let app = scratch.open("2026-10-17T08:00");
    setup_catalog(&app);
    // The save fails, and so does the reload (a table it reads is gone).
    raw(&scratch.db())
        .execute_batch(
            "CREATE TRIGGER inject BEFORE INSERT ON time_entry
             BEGIN SELECT RAISE(ABORT, 'injected failure'); END;
             ALTER TABLE setting RENAME TO setting_gone;",
        )
        .unwrap();
    let err = app
        .execute(&ctx("2026-10-17T09:00"), start(WEB))
        .unwrap_err();
    assert!(matches!(err, AppError::Store(_)));
    let broken = app.status().broken.expect("broken after a failed reload");
    assert!(broken.contains("reload"), "{broken}");
    assert!(matches!(
        app.execute(&ctx("2026-10-17T09:01"), start(API)),
        Err(AppError::Broken(_))
    ));
    assert!(matches!(app.catalog(), Err(AppError::Broken(_))));
}

#[test]
fn reads_go_through_the_read_models() {
    let scratch = Scratch::new();
    let app = scratch.open("2026-10-17T08:00");
    setup_catalog(&app);
    app.execute(&ctx("2026-10-17T09:00"), start(WEB)).unwrap();
    app.execute(&ctx("2026-10-17T10:22"), start(API)).unwrap();
    app.execute(&ctx("2026-10-17T11:00"), Command::Stop { at: None })
        .unwrap();

    let c = ctx("2026-10-17T12:00");
    let day = "2026-10-17".parse().unwrap();
    let overview = app.daily_overview(&c, day).unwrap();
    let totals: Vec<_> = overview
        .clients
        .iter()
        .map(|b| (b.name.as_str(), b.total.raw))
        .collect();
    assert_eq!(totals, [("Acme", 82 * 60), ("Beta", 38 * 60)]);
    assert_eq!(app.day_entries(&c, day).unwrap().len(), 2);
    let recents: Vec<_> = app
        .recents()
        .unwrap()
        .into_iter()
        .map(|r| r.label)
        .collect();
    assert_eq!(recents, ["Beta / API", "Acme / Web"]);
    assert_eq!(app.quick_switch("acweb").unwrap()[0].label, "Acme / Web");
    assert!(app.task_matches(WEB, "x").unwrap().offer_create.is_some());
}

#[test]
fn an_archived_project_survives_a_reload_and_is_not_bookable() {
    // R2a-R2c (changes/2026-11-05-archive-projects).
    let scratch = Scratch::new();
    let app = scratch.open("2026-10-17T08:00");
    setup_catalog(&app);
    app.execute(&ctx("2026-10-17T09:00"), start(WEB)).unwrap();
    app.execute(&ctx("2026-10-17T10:00"), start(API)).unwrap();
    // Web isn't running any more, so it can be archived; API is.
    assert!(matches!(
        app.execute(
            &ctx("2026-10-17T10:05"),
            Command::ArchiveProject { id: API }
        ),
        Err(AppError::Domain(DomainError::ProjectRunning { .. }))
    ));
    app.execute(
        &ctx("2026-10-17T10:05"),
        Command::ArchiveProject { id: WEB },
    )
    .unwrap();
    drop(app);

    let app = scratch.open("2026-10-17T10:10");
    assert_eq!(app.snapshot().unwrap(), loaded(&scratch));
    assert!(matches!(
        app.execute(&ctx("2026-10-17T10:10"), start(WEB)),
        Err(AppError::Domain(DomainError::Archived { .. }))
    ));
    let labels = |rows: Vec<tt_core::read::ComboRow>| -> Vec<String> {
        rows.into_iter().map(|r| r.label).collect()
    };
    assert_eq!(labels(app.recents().unwrap()), ["Beta / API"]);
    assert!(app.quick_switch("web").unwrap().is_empty());
    // Entries on Web still show.
    let day = "2026-10-17".parse().unwrap();
    assert_eq!(
        app.day_entries(&ctx("2026-10-17T10:10"), day)
            .unwrap()
            .len(),
        2
    );
    assert_eq!(
        app.project_name_check(tt_core::ClientId::new(1), "web", None)
            .unwrap(),
        tt_core::read::NameCheck::Unarchive { item: WEB }
    );
    // The Archive view lists Web with its active period (R2e).
    let archive = app.archive_view(&ctx("2026-10-17T10:10")).unwrap();
    let day = "2026-10-17".parse().unwrap();
    assert_eq!(
        archive,
        [tt_core::read::ArchivedClient {
            client: tt_core::ClientId::new(1),
            archived: false,
            projects: vec![tt_core::read::ArchivedProject {
                project: WEB,
                archived: true,
                period: Some(tt_core::read::ActivePeriod {
                    first: day,
                    last: day
                }),
            }],
        }]
    );
}

#[test]
fn an_archived_client_survives_a_reload_and_is_not_bookable() {
    // R2g-R2j (changes/2026-11-05-archive-clients).
    let acme = tt_core::ClientId::new(1);
    let scratch = Scratch::new();
    let app = scratch.open("2026-10-17T08:00");
    setup_catalog(&app);
    app.execute(&ctx("2026-10-17T09:00"), start(WEB)).unwrap();
    // The timer runs on Web, so Acme can't be archived; nothing is written.
    let before = loaded(&scratch);
    assert!(matches!(
        app.execute(
            &ctx("2026-10-17T09:30"),
            Command::ArchiveClient { id: acme }
        ),
        Err(AppError::Domain(DomainError::ClientRunning { .. }))
    ));
    assert_eq!(loaded(&scratch), before);
    app.execute(&ctx("2026-10-17T10:00"), start(API)).unwrap();
    app.execute(
        &ctx("2026-10-17T10:05"),
        Command::ArchiveClient { id: acme },
    )
    .unwrap();
    drop(app);

    let app = scratch.open("2026-10-17T10:10");
    assert_eq!(app.snapshot().unwrap(), loaded(&scratch));
    assert!(matches!(
        app.execute(&ctx("2026-10-17T10:10"), start(WEB)),
        Err(AppError::Domain(DomainError::Archived {
            item: tt_core::ItemRef::Client(_)
        }))
    ));
    assert!(app.quick_switch("web").unwrap().is_empty());
    // Its entries still count in the daily overview (R2g).
    let day = "2026-10-17".parse().unwrap();
    let overview = app.daily_overview(&ctx("2026-10-17T10:10"), day).unwrap();
    assert!(overview.clients.iter().any(|b| b.name.as_str() == "Acme"));
    assert_eq!(
        app.client_name_check("acme", None).unwrap(),
        tt_core::read::NameCheck::Unarchive { item: acme }
    );
    // The Archive view lists Acme with Web, which isn't archived itself (R2j).
    let archive = app.archive_view(&ctx("2026-10-17T10:10")).unwrap();
    assert_eq!(archive.len(), 1);
    assert!(archive[0].archived);
    assert_eq!(archive[0].projects.len(), 1);
    assert!(!archive[0].projects[0].archived);

    app.execute(
        &ctx("2026-10-17T10:15"),
        Command::UnarchiveClient { id: acme },
    )
    .unwrap();
    assert!(
        app.archive_view(&ctx("2026-10-17T10:15"))
            .unwrap()
            .is_empty()
    );
    assert!(!app.quick_switch("web").unwrap().is_empty());
}

#[test]
fn task_totals_are_the_same_after_a_reload() {
    // R26 (changes/2026-11-30-task-totals).
    let scratch = Scratch::new();
    let app = scratch.open("2026-10-17T08:00");
    setup_catalog(&app);
    app.execute(
        &ctx("2026-10-17T08:00"),
        Command::CreateTask {
            project: WEB,
            name: "Review".into(),
            abbreviation: None,
        },
    )
    .unwrap();
    let review = TaskChoice::Existing(tt_core::TaskId::new(1));
    let start_task = |at: &str| {
        app.execute(
            &ctx(at),
            Command::Start {
                project: WEB,
                task: review.clone(),
            },
        )
        .unwrap();
    };
    start_task("2026-10-17T09:00");
    app.execute(&ctx("2026-10-17T10:00"), start(API)).unwrap();
    start_task("2026-10-17T10:30");
    let now = ctx("2026-10-17T11:00");
    let before = app.task_totals(&now).unwrap();
    // Review: 09:00-10:00 and the running entry since 10:30.
    assert_eq!(before[0].projects[0].tasks[0].seconds, 90 * 60);
    assert!(before[0].projects[0].tasks[0].running);
    drop(app);

    let app = scratch.open("2026-10-17T11:00");
    assert_eq!(app.task_totals(&now).unwrap(), before);
}
