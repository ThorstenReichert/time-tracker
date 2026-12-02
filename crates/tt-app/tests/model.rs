//! Model-based property tests (plan.md step 3; changes/2026-12-02-simplify-core step 5):
//! random command sequences with a simulated clock in Europe/Berlin around both DST changes,
//! run through `App::execute` on an in-memory database. After every step the stored data
//! passes the invariant check (R32), and accepted commands leave no start or end in the
//! future. The same session run twice gives the same data (determinism).

use std::collections::BTreeMap;

use proptest::prelude::*;
use proptest::strategy::ValueTree;
use proptest::test_runner::TestRunner;
use tt_app::{App, AppError, Changes};
use tt_core::testing::{Step, advance, arb_start_ctx, arb_steps, materialize};
use tt_core::{
    Command, Counters, Ctx, DomainError, EntryCheck, Snapshot, TaskChoice, check_catalog,
};

/// The invariant check on a snapshot, entry by entry in start order. `execute` already runs
/// it on the stored data in tests; this one makes the property explicit. The counters are
/// not in a snapshot, so they are taken as one past the highest ID.
fn check(snapshot: &Snapshot) -> Result<(), String> {
    let c = &snapshot.catalog;
    let next = |ids: &mut dyn Iterator<Item = u64>| ids.max().unwrap_or(0) + 1;
    let counters = Counters {
        next_client: next(&mut c.clients().map(|x| x.id.get())),
        next_project: next(&mut c.projects().map(|x| x.id.get())),
        next_task: next(&mut c.tasks().map(|x| x.id.get())),
        next_entry: next(&mut snapshot.entries.iter().map(|e| e.id.get())),
    };
    check_catalog(c, &counters).map_err(|v| v.to_string())?;
    let mut entries = EntryCheck::new(c, &counters);
    snapshot
        .entries
        .iter()
        .try_for_each(|e| entries.next(e))
        .map_err(|v| v.to_string())
}

/// Runs a session and reports every outcome, with the data before and after, to `observe`.
/// Returns the app at the end, or the first failed check.
fn run_session(
    start: Ctx,
    steps: &[Step],
    mut observe: impl FnMut(&Command, &Result<Changes, DomainError>, &Snapshot, &Snapshot),
) -> Result<(App, Ctx), TestCaseError> {
    let app = App::open_in_memory().unwrap();
    let mut ctx = start;
    for step in steps {
        ctx = advance(&ctx, step.advance_secs);
        let before = app.snapshot().unwrap();
        let cmd = materialize(&step.op, &before, &ctx);
        let outcome = match app.execute(&ctx, cmd.clone()) {
            Ok(changes) => Ok(changes),
            Err(AppError::Domain(e)) => Err(e),
            Err(other) => return Err(TestCaseError::fail(format!("{other} after {cmd:?}"))),
        };
        let after = app.snapshot().unwrap();
        observe(&cmd, &outcome, &before, &after);
        let Ok(changes) = outcome else {
            prop_assert_eq!(&after, &before, "a rejection changes nothing");
            continue;
        };
        if changes.is_empty() {
            prop_assert_eq!(&after, &before, "no changes, but the data changed");
        }
        check(&after).map_err(|v| TestCaseError::fail(format!("{v} after {cmd:?}")))?;

        for entry in &after.entries {
            prop_assert!(entry.start <= ctx.now, "start in the future: {entry:?}");
            prop_assert!(
                entry.end.is_none_or(|e| e <= ctx.now),
                "end in the future: {entry:?}"
            );
        }
        let running = after.entries.iter().find(|e| e.is_running());
        match &cmd {
            Command::Start { project, task } if !changes.is_empty() => {
                let running = running.expect("a timer runs after Start");
                prop_assert_eq!(running.project, *project);
                prop_assert_eq!(running.start, ctx.now);
                if let TaskChoice::Existing(t) = task {
                    prop_assert_eq!(running.task, Some(*t));
                }
            }
            Command::Stop { .. } => prop_assert!(running.is_none()),
            _ => {}
        }
    }
    Ok((app, ctx))
}

proptest! {
    #![proptest_config(ProptestConfig { cases: 256, ..ProptestConfig::default() })]

    #[test]
    fn invariants_hold_after_every_step(start in arb_start_ctx(), steps in arb_steps(200)) {
        run_session(start, &steps, |_, _, _, _| {})?;
    }

    /// R26: the stored totals per task are what a scan over all entries gives.
    #[test]
    fn task_total_matches_a_brute_force_sum(start in arb_start_ctx(), steps in arb_steps(200)) {
        let (app, ctx) = run_session(start, &steps, |_, _, _, _| {})?;
        let snapshot = app.snapshot().unwrap();
        // The running entry counts up to `now`, the clock after the last step.
        let now = ctx.now;
        for client in app.task_totals(&ctx).unwrap() {
            for project in client.projects {
                for row in project.tasks {
                    let booked: Vec<_> = snapshot
                        .entries
                        .iter()
                        .filter(|e| e.task == Some(row.task))
                        .collect();
                    prop_assert_eq!(
                        row.seconds,
                        booked.iter().map(|e| e.duration_until(now)).sum::<i64>()
                    );
                    prop_assert_eq!(row.last_start, booked.iter().map(|e| e.start).max());
                    prop_assert_eq!(row.running, booked.iter().any(|e| e.is_running()));
                }
            }
        }
    }

    /// Same session, same data: nothing but the commands and the clock decides the outcome.
    #[test]
    fn the_same_session_twice_gives_the_same_data(
        start in arb_start_ctx(),
        steps in arb_steps(100),
    ) {
        let (first, _) = run_session(start.clone(), &steps, |_, _, _, _| {})?;
        let (second, _) = run_session(start, &steps, |_, _, _, _| {})?;
        prop_assert_eq!(first.snapshot().unwrap(), second.snapshot().unwrap());
    }
}

/// Guards the property test against a generator that only produces rejections: across a
/// fixed set of sessions, every kind of command is accepted and every interesting rejection
/// happens at least once.
#[test]
fn generator_reaches_the_interesting_cases() {
    let mut runner = TestRunner::deterministic();
    let strategy = (arb_start_ctx(), arb_steps(200));
    let mut seen: BTreeMap<String, usize> = BTreeMap::new();
    for _ in 0..64 {
        let (start, steps) = strategy.new_tree(&mut runner).unwrap().current();
        run_session(start, &steps, |cmd, outcome, before, after| {
            let kind = match outcome {
                Ok(changes) if changes.is_empty() => "no-op".to_owned(),
                Ok(_) => match (cmd, before.entries.iter().find(|e| e.is_running())) {
                    // The running entry ended where the new one starts: a switch (R5).
                    (Command::Start { .. }, Some(was)) => {
                        match after.entries.iter().find(|e| e.id == was.id) {
                            Some(_) => "switch".into(),
                            // It started in this very second, so it was discarded.
                            None => "zero-length discard".into(),
                        }
                    }
                    _ => format!("ok {}", command_name(cmd)),
                },
                Err(e) => format!("err {}", error_name(e)),
            };
            *seen.entry(kind).or_default() += 1;
        })
        .unwrap();
    }
    for expected in [
        "ok CreateClient",
        "ok CreateProject",
        "ok CreateTask",
        "ok Start",
        "switch",
        "zero-length discard",
        "ok Stop",
        "ok AddEntry",
        "ok EditEntry",
        "ok DeleteEntry",
        "no-op",
        "err Overlap",
        "err DuplicateName",
        "err DuplicateAbbreviation",
        "ok UpdateTask",
        "err NonexistentLocalTime",
        "err AmbiguousLocalTime",
        "err StartInFuture",
        "err EndNotAfterStart",
        "err TaskNotInProject",
        "ok ArchiveProject",
        "ok UnarchiveProject",
        "err Archived",
        "err ProjectRunning",
        "ok ArchiveClient",
        "ok UnarchiveClient",
        "err ClientRunning",
    ] {
        assert!(
            seen.contains_key(expected),
            "never saw {expected:?}: {seen:#?}"
        );
    }
}

fn command_name(cmd: &Command) -> &'static str {
    match cmd {
        Command::CreateClient { .. } => "CreateClient",
        Command::UpdateClient { .. } => "UpdateClient",
        Command::ArchiveClient { .. } => "ArchiveClient",
        Command::UnarchiveClient { .. } => "UnarchiveClient",
        Command::CreateProject { .. } => "CreateProject",
        Command::UpdateProject { .. } => "UpdateProject",
        Command::ArchiveProject { .. } => "ArchiveProject",
        Command::UnarchiveProject { .. } => "UnarchiveProject",
        Command::CreateTask { .. } => "CreateTask",
        Command::UpdateTask { .. } => "UpdateTask",
        Command::UpdateSettings { .. } => "UpdateSettings",
        Command::Start { .. } => "Start",
        Command::Stop { .. } => "Stop",
        Command::AddEntry { .. } => "AddEntry",
        Command::EditEntry { .. } => "EditEntry",
        Command::DeleteEntry { .. } => "DeleteEntry",
    }
}

fn error_name(e: &DomainError) -> String {
    let debug = format!("{e:?}");
    debug
        .split(|c: char| !c.is_alphanumeric())
        .next()
        .unwrap_or_default()
        .to_owned()
}
