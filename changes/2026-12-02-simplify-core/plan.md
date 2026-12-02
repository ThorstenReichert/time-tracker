# Plan: Replace the Decider core with a simpler design on SQLite
Source: [spec.md](spec.md), [intent.md](intent.md). Author: Thorsten Reichert (with Claude).
Status: approved (owner, 2026-12-02). Approved by: Thorsten Reichert (owner). Date: 2026-12-02. Branch: `feat/simplify-core` (from `master`).
Scope: all of the spec: R27–R34, OQ-10, AC-15–AC-20. Nothing deferred.

## Context
The intent (`6c902b3`) and the spec (`e4821d8`) are approved. The Decider (`decide` → `Event` →
`evolve` over an in-memory `State`, then `Store::apply` writes the same events) goes. SQLite
becomes the only copy of the truth:
- One service function per `Command` in tt-app runs read → check → write in one transaction.
- The pure rule helpers stay in tt-core.
- `execute` returns a `Changes` set instead of events.
- The `counter` table stays, so there is no migration.
- The invariant check is fed with entries streamed in start order, at startup and after
  every command in debug builds and tests.

Behaviour doesn't change for users (R27). The main risk is drift in a large refactor (AC-18).
So the plan is a **strangler**: the new path is built next to the old one. The rule tests
are ported to the new path while the old tests still pass on `decide`, and the old code is
deleted only in the last code step.

Inventory, from exploring the code:
- 196 tests. 62 `decide_*` tests assert on Events, State or `DomainError`. All 41 tests in
  `read_models.rs` build their world with `testing::run` (decide/evolve).
- Three proptests use `materialize(&Op, &State, &Ctx)`: `model.rs`, `reload_equality.rs` and
  `roundtrip.rs`.
- tt-store's `schema.rs`, `roundtrip.rs` and `backup.rs` feed hand-built Events to
  `Store::apply`.
- `write_path.rs` compares `snapshot()` with `Store::load()`.
- tt-cli prints `{"events": …}` for writes and the serialised `State` for `state`.
- src-tauri `bridge.rs` classifies Events. `lib.rs` subscribes with `Vec<Event>`.
- `invariants.rs` is `impl State` and imports `decide::validate_settings`.

## Decisions made while planning
| Topic | Decision | Rejected alternatives (why) |
|---|---|---|
| Migration strategy | Strangler: new store layer, rule helpers and services next to `decide`. Port the tests and get both green, switch `App` over, then delete | Big bang (no point where old and new expectations run side by side, AC-18) |
| Store API | `Store::read(|db| …)` and `Store::write(|db| …)`. `write` wraps an IMMEDIATE transaction, commits on `Ok` and rolls back on `Err`; its error type `E: From<StoreError>`. `Db<'_>` borrows the connection and holds every named query and write | Free functions on `rusqlite::Transaction` (leaks rusqlite into tt-app); a trait (spec: no port trait) |
| IDs | `Db::take_id(IdKind) -> u64` reads `counter.next_id` and bumps it in the same transaction. The service builds the full row (`Client`, `Entry`, …) with that ID and inserts it | `INTEGER PRIMARY KEY` without counters (reuses the ID of a deleted newest row, breaks R31) |
| `Counters` | Leaves `Catalog`, but the plain value type stays in tt-core as the invariant check's input (IDs below their counters). Refines the spec's "Removed: Counters" | Losing the "IDs below counters" invariant |
| Streamed invariants | `EntryCheck::new(&Catalog, &Counters)`, then `.next(&Entry) -> Result<(), InvariantViolation>` per entry in start order, then `.finish()`. `check_catalog(&Catalog, &Counters)` is separate. The store drives the stream with `Db::for_each_entry_by_start` | Collecting all entries first (breaks R28/R32 "never all at once") |
| Rule helpers | New `tt-core/src/rules/{mod,catalog,tracking}.rs` taken from `decide/`. They return values (`Naming`, `ResolvedCombo` with `ComboTask::{None, Existing(id), New(Naming)}`, `StopOrDiscard`, `Ok(())`/`DomainError`). Until step 5 `decide` calls them, so the old tests prove them | Rewriting the rules inside the services (no proof of equal behaviour) |
| New tasks in a combo | `resolve_combo` doesn't assign IDs. The service takes the task ID after all checks pass, inserts the task, then the entry. That is today's write order: stop, task, start | IDs inside the helper (needs counters in tt-core again) |
| Read model inputs | `recent_combos(catalog, combos_newest_first, n)`, `archive_view(catalog, &start_spans, tz)`, `task_totals(catalog, &totals, running_task, now)`. Store queries: distinct combos by `MAX(start_utc) DESC` (starts are unique because entries don't overlap), `GROUP BY project_id` spans, `GROUP BY task_id` totals | Keeping `Entries` as a cache (a second copy, R28) |
| Overlap query | `SELECT … WHERE id IS NOT :except AND (:end IS NULL OR start_utc < :end) AND (end_utc IS NULL OR end_utc > :start) ORDER BY start_utc LIMIT 1`: the first conflict by start, a running entry is open-ended. Same result as `Entries::overlapping(..).first()` | — |
| `Changes` | `#[derive(Default, Clone, Copy, PartialEq, Eq)] pub struct Changes { pub entries: bool, pub catalog: bool, pub settings: bool }` in tt-app, with `is_empty()`. Serialised as a list (`["entries","catalog"]`) for tt-cli | An enum per command (more than the bridge needs) |
| Read failures | New `AppError::Read(StoreError)`, "reading failed: {0}", mapped to the existing `ErrorKind::Store` in src-tauri. Reads can now fail in the database. Today's texts stay. Refines the spec's "AppError keeps its variants" | Reusing `AppError::Store` ("Saving failed …" would be wrong for a read) |
| Test DB | `Store::open_in_memory(migrations)` (always available), `App::open_in_memory(&Ctx)` behind a new tt-app feature `test-support` (no lock, no backup). tt-app's dev-dependency on itself enables it, as tt-core does | Temp files for every test (slower, needs cleanup) |
| Snapshot | `tt_core::Snapshot { pub catalog: Catalog, pub entries: Vec<Entry> }` (serde, entries by start). `App::snapshot()` builds it. The `testing` generators (`materialize`) take `&Snapshot` | A Snapshot type in tt-app (the generators in tt-core couldn't use it) |
| Where moved tests live | Rule, read-model and model tests that need a populated world move to tt-app (`tests/rules_catalog.rs`, `rules_tracking.rs`, `read_models.rs`, `model.rs`). tt-core can't dev-depend on tt-app (cycle). Pure tests stay in tt-core | — |
| Version | 0.9.0 (spec) | 0.8.1 |

## Files that change
| Path | New / changed / deleted | Purpose | R |
|---|---|---|---|
| `crates/tt-store/src/db.rs` | new | `Db`: named queries (`catalog`, `counters`, `settings`, `running`, `entry`, `first_overlap`, `started_between`, `recent_combos`, `start_spans`, `task_totals`, `for_each_entry_by_start`, `all_entries`) and writes (`take_id`, `insert_client/project/task`, `update_client/project/task`, `set_client_archived`, `set_project_archived`, `write_settings`, `insert_entry`, `stop_entry`, `update_entry`, `delete_entry`) | R28, R29, R31 |
| `crates/tt-store/src/rows.rs` | new | row → core type parsing (`corrupt`, `instant`, `name`, `abbreviation`, `id`, client/project/task/entry rows) moved out of `load.rs` | R28 |
| `crates/tt-store/src/lib.rs` | changed | `Store::read`, `Store::write`, `Store::open_in_memory`; module docs | R29 |
| `crates/tt-store/src/apply.rs`, `load.rs` | deleted (step 5) | Event → SQL, whole-State load | — |
| `crates/tt-store/tests/db.rs` | new | each query and write against fixtures; rollback; `RowMissing` | R28, R29, R31 |
| `crates/tt-store/tests/schema.rs`, `backup.rs`, `roundtrip.rs` | changed (step 5) | backstops through `Db` writes / raw SQL instead of `apply`; roundtrip keeps settings and archive round trips, drops the evolve proptest | R33 |
| `crates/tt-core/src/rules/{mod,catalog,tracking}.rs` | new | pure rule helpers from `decide/` | R27 |
| `crates/tt-core/src/invariants.rs` | changed | `check_catalog(&Catalog,&Counters)`, `EntryCheck` (streamed); `validate_settings` moves to `rules` | R32 |
| `crates/tt-core/src/catalog.rs` | changed | `Counters` out of `Catalog` (`from_parts` without it; `counters()` goes) | R31, R34 |
| `crates/tt-core/src/snapshot.rs` | new | `Snapshot` | R34 |
| `crates/tt-core/src/read/{combo,archive,task_totals}.rs` | changed | inputs as plain values (Decisions) | R27, R28 |
| `crates/tt-core/src/testing.rs` | changed | `materialize(&Op, &Snapshot, &Ctx)`; `given/when/run` go (step 5) | R27 |
| `crates/tt-core/src/{decide.rs,decide/,event.rs,evolve.rs,state.rs}`, `entries.rs` (all but `Entry`, `Combo`, `TaskTotal`) | deleted (step 5) | the Decider | — |
| `crates/tt-core/tests/{decide_catalog,decide_tracking,model,read_models}.rs` | deleted (step 5), after their ports pass | — | — |
| `crates/tt-core/tests/invariants.rs` | new | the hand-built invariant tests (5 HB tests), now on `check_catalog`/`EntryCheck` | R32 |
| `crates/tt-app/src/service/{mod,catalog,tracking}.rs` | new | one function per `Command`, returns `Changes` | R27, R29–R31 |
| `crates/tt-app/src/lib.rs`, `startup.rs`, `error.rs` | changed | `Inner::Ready { store }`, `execute` via `Store::write` → `Changes`, debug invariant check, `subscribe(Fn(&Changes))`, reads via `Store::read`, `snapshot() -> Snapshot`, `open_in_memory`, `AppError::Read`; startup check streamed | R28–R30, R32, R33 |
| `crates/tt-app/Cargo.toml` | changed | feature `test-support`; self dev-dep; drop `memory-stats` (step 5) | — |
| `crates/tt-app/tests/{rules_catalog,rules_tracking,read_models,model}.rs` | new | ported tests (same names and expectations) | R27, R32, R34 |
| `crates/tt-app/tests/write_path.rs`, `startup.rs` | changed | `Changes`, no `snapshot == load`; atomicity (R29); 0.8.0 fixture (R31, R33) | R29–R33 |
| `crates/tt-app/tests/{reload_equality,load_bench}.rs` | deleted (step 5) | drift guard, benchmark (AC-15) | — |
| `crates/tt-cli/src/main.rs`, `tests/scenarios.rs` | changed | `{"changed": …}`, `state` = `Snapshot`; switch scenario checks state | R34 |
| `src-tauri/src/{lib,bridge,errors}.rs` | changed | `Changes` channel and mapping; `AppError::Read` | R30 |
| `AGENTS.md`, `REVIEW.md`, `spec.md` | changed | architecture overview, compliance pass, §2 note + OQ-10 (OQ-3, OQ-9 superseded) | OQ-10, AC-16 |
| `crates/*/Cargo.toml` descriptions, version files (`Cargo.toml`, `Cargo.lock`, `src-tauri/tauri.conf.json`, `ui/package.json`, `ui/package-lock.json`), `release-notes.md` | changed | 0.9.0 | — |

## Order of work
Each step ends with the `gatekeeper` (scoped run, then the full `pwsh scripts/check.ps1`) and
one signed commit on `feat/simplify-core`. Every commit keeps the whole workspace green.

0. **Plan and branch.** Copy this plan to `changes/2026-12-02-simplify-core/plan.md` with
   `Status: approved`. Commit it on `master` (`Docs: plan for simplifying the core`), then
   `git switch -c feat/simplify-core`. Beads: one epic, one bead per step 1–7 with `bd dep`
   in order, each naming its step and R. Update bead `zw5`: drop its `reload_equality` item and
   move "a test per `check_entries` branch" to `EntryCheck`.

1. **Store layer next to `apply`/`load`** (R28, R29, R31)
   - Do: `rows.rs` (parsing moved from `load.rs`; `load.rs` uses it), `db.rs` with the queries
     and writes from the Files table, and the SQL taken from `apply.rs`: `expect_one` →
     `RowMissing`, settings written as a whole. Add `Store::read`, `Store::write` (IMMEDIATE,
     rollback on `Err`) and `Store::open_in_memory` (same pragmas apart from WAL, then
     `migrate`).
   - Tests (`tests/db.rs`):
     - `first_overlap`: half-open boundaries on both sides, the running entry as open-ended,
       `except`, the earliest conflict wins.
     - `started_between`: the range ends.
     - `recent_combos`: distinct, newest first.
     - `start_spans` and `task_totals`: the running entry up to `now`, a task without entries
       missing from the map.
     - `for_each_entry_by_start`: start order.
     - `take_id`: continues a counter and isn't reused after a delete.
     - `delete_entry(42)` → `RowMissing("entry", 42)`.
     - a `write` closure that fails after an insert leaves nothing.
   - Proof: `cargo test -p tt-store` → all `ok`.

2. **Pure helpers, streamed invariants, read inputs, Snapshot** (R27, R32, R34)
   - Do: move the rule logic of `decide/catalog.rs` and `decide/tracking.rs` into
     `rules/`:
     - `Naming::parse`, `ensure_free`, the update no-op checks, the archive/unarchive
       preconditions given the running entry, `validate_settings`;
     - `resolve_combo` (returns `ResolvedCombo`), `to_instant` use, `validate_interval`,
       typed-stop checks, `end_running_now` → `StopOrDiscard`, `parse_note`.

     `decide` keeps its signature and builds Events from the helpers' values and IDs from
     `Counters`. Move `Counters` out of `Catalog`, and keep it in `State` for now.
     `State::check_invariants` calls `check_catalog` + `EntryCheck` over `Entries::all()`.
     Change the three read model signatures. `App` feeds them from `Entries` for now. Add
     `Snapshot`.
   - Tests: all existing tt-core tests stay green. Only `read_models.rs` call sites and the
     `Counters` literals change, not the expectations. New `tests/invariants.rs` with the HB
     tests moved over, plus one test per `EntryCheck` branch (zw5 item).
   - Proof: `cargo test -p tt-core`; then the full gate.

3. **Services and ported rule tests, App still on decide** (R27, R29, R31)
   - Do: `service/` with one function per `Command`, run inside `Store::write`. Each one
     loads the `Catalog` (`db.catalog()`), runs the queries its rule needs, calls the
     `rules` helpers **in the same order as `decide`** (so the same error comes first),
     takes IDs, writes in today's order (stop → task → entry), and returns `Changes`.
     `App::open_in_memory` and `App::execute_v2` (test-support only, private name) run the
     services on the same `Store`. The public `execute` still uses `decide`.
   - Tests: port `decide_catalog.rs` → `tt-app/tests/rules_catalog.rs` and
     `decide_tracking.rs` → `rules_tracking.rs`, with the same test names and expectations,
     as given/when/then on `open_in_memory`:
     - Event assertions become snapshot assertions. `EntryStopped{1,now,now}` → entry 1
       has `end == updated_at == now`; `EntryStarted{entry}` → the snapshot holds exactly
       that `Entry`.
     - An empty event list becomes `Changes::default()` with the snapshot unchanged.
     - Errors are compared as `AppError::Domain(e)`.
     - The `State` serde tests become `Snapshot` serde round trips.

     The old tests in tt-core still run on `decide`, so both sides are pinned at once.
   - Proof: `cargo test -p tt-app --test rules_catalog --test rules_tracking` and
     `cargo test -p tt-core`; then the full gate.

4. **Switch App and the drivers over** (R28–R30, R32–R34)
   - Do: `Inner::Ready { store }`. `execute`:
     1. `store.write(|db| service(db, ctx, cmd))`;
     2. in debug builds, the streamed check via `Store::read`, panicking on a violation;
     3. publish if not empty.

     Remove the candidate and reload logic. Reads go through `Store::read`: catalog plus the
     needed queries, then the same read models. `snapshot()` returns `Snapshot`. Startup
     replaces `load` + `check_invariants` with the streamed check and keeps its messages
     ("loading: …" for `Corrupt`, "the database holds invalid data: …"). Add `AppError::Read`.
     - src-tauri: the `mpsc` channel carries `Changes`. In `bridge.rs`, `data-changed`
       always; `timer-changed` if `entries || catalog`; `hotkey::reregister` if `settings`;
       `tray::nudge`. `errors.rs` maps `Read`.
     - tt-cli: `{"changed": changes}`; `state` → `to_json(&app.snapshot()?)`.
   - Tests:
     - `write_path.rs`:
       - `execute_writes_and_publishes_in_order`: `Changes` per command; the subscriber
         gets the same sets.
       - `a_rejected_command_writes_and_publishes_nothing`: unchanged in substance.
       - `a_store_error_writes_nothing_and_keeps_accepting_writes` (R29), replacing the
         reload test.
       - `out_of_band_changes_are_seen_at_once`: an out-of-band delete, then Stop gives
         `NotRunning`.
       - `a_broken_table_fails_reads_and_writes_without_breaking_the_app`: replaces the
         failed-reload test; gives `AppError::Store` / `AppError::Read`, `status().broken`
         is `None`.
       - The reopen tests drop `snapshot == load` and keep their read assertions.
     - `startup.rs`: `invalid_data_on_load_accepts_no_writes` stays. New
       `a_name_clash_written_behind_the_apps_back_accepts_no_writes`. New
       `a_0_8_0_database_opens_and_continues_its_ids` (R31, R33): a fixture written with
       0.8.0's schema and counters ahead of the last IDs (deleted newest rows); the next
       create gets the counter value.
     - tt-cli `scenarios.rs`: the switch scenario checks `state` (entry 1 ends at 10:22,
       entry 2 runs from 10:22) and the `changed` output. Nothing else changes.
     - `cargo test -p timetracker-app` (errors tests, `bindings_up_to_date` with no binding
       change).
   - Proof: the full gate. The UI tests pass unedited (R27).

5. **Model and read-model tests on SQLite, then delete the Decider** (R27, R28, R32)
   - Do:
     - Port `tt-core/tests/model.rs` to `tt-app/tests/model.rs`:
       - `run_session` on `open_in_memory`: `materialize(&op, &app.snapshot()?, &ctx)` →
         `execute`, with the explicit streamed check and today's per-step assertions.
       - `generator_reaches_the_interesting_cases` classifies by the snapshot before and
         after: "switch" = Start with a running entry that ends at `now` while a new one
         runs; "zero-length discard" = the running entry vanished; "no-op" = empty
         `Changes`.
       - `task_total_matches_a_brute_force_sum` compares `app.task_totals` rows with a sum
         over the snapshot.
       - New: the same sequence run twice gives equal snapshots.
     - Port `read_models.rs` to `tt-app/tests/read_models.rs`, with the same names and
       expectations:
       - World built by executing the same commands on `open_in_memory`.
       - Pure read functions called with `app.catalog()` and the snapshot's entries, or
         through the App read methods for recents, archive view and task totals.
       - The `Entries::start_span` / `task_total` / `recent_combos` tests become App-level
         read tests.

       `day_bounds_follow_dst` stays in tt-core.
     - Then delete:
       - `decide.rs`, `decide/`, `event.rs`, `evolve.rs`, `state.rs`, `Entries`;
       - `given`/`when`/`run`, the four old tt-core test files;
       - `apply.rs`, `load.rs`, `reload_equality.rs`, `load_bench.rs`, `memory-stats`,
         `execute_v2` (the services are now `execute`).
     - Port `schema.rs`, `backup.rs` and `roundtrip.rs` to `Db` writes / raw SQL.
     - Update the crate descriptions and module docs. Measure the gate time of `model.rs`
       (AC-17): if it adds more than about a minute, lower `cases` and record it under
       Deviations.
   - Proof: `rg -n "evolve|Event\b|decide\(|State\b|Entries\b" crates src-tauri/src` shows
     no code hits (docs only where intended); full gate → `ALL CHECKS PASSED`.

6. **Docs and version** (OQ-10, AC-16)
   - Do:
     - AGENTS.md "Architecture Overview": the tt-core / tt-store / tt-app roles; the rule
       placement ("rules in tt-core helpers or tt-app services, never in drivers or UI");
       the write path (transaction, `Changes`); invariants; testing seams (in-memory
       SQLite). Remove the Decider, "whole world in memory" and the OQ-9 rules.
     - REVIEW.md compliance pass to match.
     - `spec.md`: a header note, a §2 pointer to this change's spec, OQ-10 in §4, and OQ-3
       and OQ-9 marked superseded.
     - 0.9.0 in all version files; a `release-notes.md` 0.9.0 section (internal change, no
       migration, 0.8.0 opens a 0.9.0 database).
     - `bd remember --key arch-functional-core-decider` with the new architecture.
   - Proof: full gate (`version.rs` keeps the version files equal).

7. **Manual check and stage 5**
   - Do:
     - Copy the live database to a scratch folder. Run
       `$env:TT_DB='<copy>'; cargo tauri dev --config src-tauri/tauri.dev.conf.json`.
     - Check: quick switch while typing, start/switch/stop by hotkey, an overlapping edit
       rejected, archive/unarchive, the daily overview and the task totals the same as in
       the installed 0.8.0 on the same data. Speed by feel (AC-15).
     - Fresh-context reviewer subagents against `REVIEW.md`, `spec.md` and this plan (by
       area: tt-core + tt-store; tt-app + drivers; tests). Fixes as new commits.
     - Then the owner's "approved to merge" and `git merge --no-ff`. No push without an
       explicit request.

## Risks
| Risk | Where | Mitigation / early check |
|---|---|---|
| A service checks in a different order than `decide`, so another error comes first | step 3 | helpers shared with `decide` (step 2); ported tests with unchanged expectations run while `decide` still passes its own; the model test generates mixed failures |
| A store query differs from the `Entries` query (overlap boundaries, tie order, running entry) | step 1 | `db.rs` tests for each boundary; the step 3/5 ports and the model test compare outcomes end to end |
| A write is missing from `Changes`, so the UI or tray goes stale | step 4 | each service sets its flags in one place; `write_path.rs` checks the set per command type; manual check step 7 |
| Debug-build invariant scan after every command slows `cargo tauri dev` on large data | step 4 | it is a single indexed scan; owner's data is small; release builds skip it |
| Property-test gate time (AC-17) | step 5 | measure; lower `cases` if needed, recorded |
| Rules slip into drivers after the change (AC-16) | step 6 | AGENTS.md and REVIEW.md rule placement |

Riskiest step: 3, because the rules are re-sequenced around database lookups there. It is
de-risked because `decide` and the services share the helpers and both test suites run at
once.

## Proof (whole change)
- `gatekeeper`: full `pwsh scripts/check.ps1` → `ALL CHECKS PASSED`.
- Every test name of the old `decide_catalog.rs`, `decide_tracking.rs`, `read_models.rs` and
  `model.rs` exists in the tt-app ports (a name diff in the step 5 commit message).
- tt-cli scenarios: only the switch scenario's event assertion changed.
- UI tests and `ui/src/bindings.ts` untouched (`git diff master -- ui/` empty except
  version files).
- Manual dev-app check on a copy of the live database (step 7).

## Requirement coverage
| R / item | Step(s) |
|---|---|
| R27 Same behaviour | 2, 3, 4, 5, 7 |
| R28 One copy of the truth | 1, 4, 5 |
| R29 Atomic commands | 1, 3, 4 |
| R30 Changes | 3, 4 |
| R31 IDs | 1, 3, 4 |
| R32 Invariants | 2, 4, 5 |
| R33 Existing data | 4 |
| R34 Headless, tt-cli output | 2, 4 |
| OQ-10, AGENTS.md/REVIEW.md | 6 |
| AC-15 | 7 (manual) |
| AC-16 | 6 |
| AC-17 | 5 |
| AC-18 | 2, 3, 5 |
| AC-19 | 1, 4, 5 |
| AC-20 | 4 |

## Deviations
- Step 2: the five hand-built invariant tests stay in their files until step 5, where the
  `State` they build goes away; they then move to `tt-core/tests/invariants.rs`. Step 2 adds
  that file with one test per `EntryCheck` branch and the catalog counter check.
- Step 2: `EntryCheck` has no `finish()`. Every violation, including "more than one running
  entry", is found at the entry that causes it, so there is nothing left to check at the end.
- Step 2: `read::task_totals(catalog, &totals, running_task)` takes no `now`. The totals come
  in already computed up to `now` (`Db::task_totals(now)`), so the read model doesn't need it.
- Step 3: `App::open_in_memory()` takes no `Ctx` (no backup, nothing depends on the time).
  Next to `execute_v2` there is a test-support `snapshot_v2()` that reads the `Snapshot` from
  the database; step 4 makes it `snapshot()`. `execute_v2` reloads `State` after each write so
  the old reads stay current until step 4.
- Step 3: the ported tests run on a `World` (`tests/world/mod.rs`): the commands that built
  it, replayed into a fresh in-memory app for each `when`, so one world can be tried with
  several commands as a `State` could. Errors come back as the `DomainError` inside
  `AppError::Domain`. The three tests that only hand-build an invalid `State`
  (`loaded_data_that_breaks_an_invariant_is_detected`,
  `loaded_data_with_a_name_clashing_with_an_abbreviation_is_detected`,
  `a_running_entry_on_an_archived_project_breaks_the_invariants`) aren't ported; they move to
  `tt-core/tests/invariants.rs` in step 5. Counter assertions became "the next create gets
  this ID". The `check_invariants()` line after the serde round trip has no counterpart:
  `execute_v2` checks the stored data after every command.
- Step 4: `tt-app/tests/reload_equality.rs` goes in step 4, not step 5. It compared the
  in-memory `State` with a reload from disk, and from step 4 on there is no in-memory copy
  to compare. `load_bench.rs` stays until step 5 (it still builds its data with `apply`).
- Step 4: `ui/src/bindings.ts` changes by one comment. The doc comment of
  `ErrorKind::Store` said "the app reloaded its data from the database", which is no longer
  true; it now says "The database failed; nothing was changed." No type changes, and no UI
  code changes.
- Step 4: in `write_path.rs`, the tests that reopen the database keep their names
  (`…_survives_a_reload_…`, `task_totals_are_the_same_after_a_reload`): they reopen the
  file, which is still worth testing. Only their `snapshot == load` lines are gone.
- Step 5: of the 106 test names in the old `decide_catalog.rs`, `decide_tracking.rs`,
  `read_models.rs` and `model.rs`, 105 exist again: in tt-app's `rules_catalog.rs` (32),
  `rules_tracking.rs` (27), `read_models.rs` (38) and `model.rs` (3 of 4 plus the new
  determinism test), and in tt-core's `invariants.rs` (the 3 hand-built invariant tests) and
  `read_models.rs` (`day_bounds_follow_dst` and `archived_items_are_not_offered`, which need
  no stored data: the latter's catalog has an archived task, which no command writes).
  `start_span_counts_the_running_entry` has no port: no public read shows the start span of
  a running project (it can't be archived, so the archive view never lists it). The store
  query behind it is tested with a running entry in `tt-store/tests/db.rs`.
- Step 5: the ported `start_span_follows_adds_edits_moves_and_deletes` reads the span through
  the archive view, so it compares local days instead of instants. Every start in that test
  is on a different day, so it checks the same steps. Recents with an explicit `n` now set
  `recents_n` first, because `App::recents` reads it from the settings.
- Step 5: tt-store's `schema.rs` keeps its tests on `Db` writes. Two are renamed because
  their old names spoke of events: `an_empty_database_loads_as_the_empty_state` →
  `an_empty_database_reads_as_empty`, `a_failing_event_rolls_back_the_whole_batch` →
  `a_failing_write_rolls_back_the_whole_transaction`, and
  `a_switch_applies_in_order_stop_then_start` → `a_switch_writes_in_order_stop_then_start`.
  `roundtrip.rs` drops its proptest, as planned; tt-app's model test covers random sessions.
- Step 5 (AC-17): tt-app's `model.rs` runs in about 9 s in a debug build; the tt-core version
  it replaces took about 4 s. `cases` stays at 256.
- Step 5, measured against `master` (the intent's "less code"): code lines without comments
  and blank lines in tt-core + tt-store + tt-app went from 4126 to 4104 (tt-core 3144 → 2502,
  tt-store 685 → 859, tt-app 297 → 743). So the line count is about even. What shrank is
  the number of places a change touches: a command is now one service plus its rule helper,
  with no `Event` variant, `evolve` arm or `apply` arm, and no second copy of the data to
  keep equal.
- Steps 3–4, files: the services live in `crates/tt-app/src/service.rs` (dispatch) with
  `service/catalog.rs` and `service/tracking.rs`, not in `service/mod.rs`. The streamed check
  over the stored data (`check_catalog` + `EntryCheck` fed by `for_each_entry_by_start`)
  is its own module, `crates/tt-app/src/check.rs`, shared by startup and the debug check
  in `execute`. Neither file was in the Files table.
- Step 7 (stage 5 review), fixes on the branch: the `Db::first_overlap` test now gives the
  later ID the earlier start, so it fails if the query stops ordering by start; a startup test
  covers an unreadable value in the middle of the entries (R32, `loading: …`); the debug check
  in `execute` panics with "could not be checked" for a store error and "fails the check"
  for a violation; `AppError::Read` shows as "Reading failed: …"; `bridge.rs` has a unit test
  for which `Changes` touch the timer; the tt-cli switch scenario pins 10:22.
