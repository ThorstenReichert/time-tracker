# Plan: Time totals per task
Source: [spec.md](spec.md), [intent.md](intent.md). Author: Thorsten Reichert (with Claude).
Status: approved (owner, 2026-11-30); released as 0.8.0 on 2026-11-30 (tag `v0.8.0` on merge
`f503894`, see [release-notes.md](../../release-notes.md)). Date: 2026-11-30. Branch:
`feat/task-totals` (deleted).
Scope: all of the spec: R26 and the §2 "Windows" amendment (view order). Deferred: R20, R21
(unchanged, from the main plan).

## Context
The team needs all-time totals per task (intent). The spec (approved 2026-11-30) puts them in a
new Statistics view: active tasks grouped by client and project, clients and projects by name,
tasks by last booking, every section starting collapsed, the running task marked and refreshed
once a minute. The groundwork follows the Archive view (0.5.0) exactly: a per-key index in
`Entries` with a named query (`start_span` → now `task_total`), a pure read model in
`tt-core/src/read/`, `App::archive_view` → `App::task_totals`, tt-cli `archive` →
`task-totals`, src-tauri `get_archive` + `ArchiveClientDto::list` → `get_task_totals` +
`TaskTotalsClientDto::list`, `ArchiveView.vue` → `StatisticsView.vue`.

Git setup in this clone (2026-11-30): the local branch is `main` (tracking `origin/main`), not
`master` as AGENTS.md says. Repo-local config now signs as
`ThorstenReichert@users.noreply.github.com` (key `E974C2AEEB2D0343`, Gpg4win). The branch is
created from and merged into `main`.

## Decisions made while planning
| Topic | Decision | Rejected alternatives (why) |
|---|---|---|
| Index shape | `by_task: BTreeMap<TaskId, BTreeSet<(Instant, EntryId)>>`, like `by_project` | Caching running sums per task (more state to keep consistent; summing a task's set is cheap) |
| Running flag | From `Entries::running()` (its `task`), not from `task_total` | A third field in `TaskTotal` (the running entry is already a named query) |
| Collapse state | A reactive `Set` of open keys (`c<id>`, `p<id>`) in the component, buttons with `aria-expanded`; rows rendered with `v-if` | `<details>/<summary>` (spec names buttons with `aria-expanded`; harder to assert in happy-dom) |
| Nav order test | Move the `nav` array from `App.vue` into `router.ts` as exported `navigation`; a new `router.test.ts` pins the order | Mounting `App.vue` in a test (pulls in tray events, toasts, the running bar) |
| DTO names | Read model, then catalog for names (two locks), as `get_archive` does; an item missing from the catalog is left out | One combined read (would need a new tt-app method returning names) |
| Benchmark limit | `task_totals` over 100k entries < 50 ms in release (AC-12, AC-14) | Print only (no regression guard) |
| Version | 0.8.0 (new feature) | 0.7.1 |

## Files that change
| Path | New / changed | Purpose | R |
|---|---|---|---|
| `crates/tt-core/src/entries.rs` | changed | `by_task` index in `insert`/`remove`/`indexes_consistent`; `TaskTotal`, `task_total(task, now)` | R26 |
| `crates/tt-core/src/read/task_totals.rs` | new | `task_totals(catalog, entries, now)`, `TaskTotalsClient`, `TaskTotalsProject`, `TaskTotalRow` | R26 |
| `crates/tt-core/src/read.rs`, `lib.rs` | changed | exports (`TaskTotal` from the crate root, like `Entries`) | R26 |
| `crates/tt-core/tests/read_models.rs` | changed | `task_total` and `task_totals` tests | R26 |
| `crates/tt-core/tests/model.rs` | changed | proptest: `task_total` equals a brute-force sum | R26 |
| `crates/tt-app/src/lib.rs` | changed | `App::task_totals(ctx)` | R26 |
| `crates/tt-app/tests/write_path.rs` | changed | totals equal before and after a reload | R26 |
| `crates/tt-app/tests/load_bench.rs` | changed | time `task_totals`, assert < 50 ms | AC-12, AC-14 |
| `crates/tt-cli/src/main.rs`, `tests/scenarios.rs` | changed | `task-totals` command + scenario | R26 |
| `src-tauri/src/dto.rs`, `commands.rs`, `bindings.rs` | changed | DTOs, `get_task_totals`, registration | R26 |
| `ui/src/bindings.ts` | regenerated | `getTaskTotals`, DTO types | R26 |
| `ui/src/views/StatisticsView.vue`, `.test.ts` | new | the view and its tests | R26 |
| `ui/src/router.ts`, `router.test.ts`, `App.vue` | changed / new / changed | `/statistics` route; `navigation` moved to `router.ts`; order test | R26, §2 amendment |
| `Cargo.toml`, `Cargo.lock`, `src-tauri/tauri.conf.json`, `ui/package.json`, `ui/package-lock.json` | changed | version 0.8.0 | — |
| `release-notes.md` | changed | 0.8.0 section | — |

## Order of work
Each step ends with the `gatekeeper` (scoped run first, then the full `pwsh scripts/check.ps1`),
and one signed commit per step on `feat/task-totals`.

0. **Branch.** Commit this plan on `main` (`Docs: plan for task totals (R26)`), then
   `git switch -c feat/task-totals`. Beads: one epic, one bead per step 1–7 with `bd dep` in this order.
1. **Index and named query** (R26)
   - Do: in `entries.rs`, add `by_task` and maintain it in `insert` and `remove` (so `replace`
     too; entries with `task: None` aren't indexed). A task's set goes with its last entry.
     Extend `indexes_consistent`. Add `pub struct TaskTotal { pub seconds: i64, pub last_start:
     Option<Instant> }` and `task_total(task, now) -> TaskTotal`: the sum of `duration_until(now)`
     over the task's set and its last key. Doc comment with the SQL equivalent (spec §2).
   - Tests (`read_models.rs`): `task_total_follows_adds_edits_moves_and_deletes` (also an edit
     moving an entry to another task or to no task), `task_total_counts_the_running_entry`,
     `task_total_of_an_unbooked_task_is_zero`. `model.rs`: a proptest
     `task_total_matches_a_brute_force_sum` over `run_session` results, comparing every task
     against a sum over `Vec::<Entry>::from(entries.clone())`.
   - Proof: `cargo test -p tt-core`, then the load benchmark
     (`cargo test -p tt-app --release -- --ignored load_bench --nocapture`): < 500 ms, < 50 MB.
2. **Read model** (R26)
   - Do: `read/task_totals.rs` per spec §2. Active clients (`archived_at` none) by
     `(name.key(), id)`; their active projects by `(name.key(), id)`; per project, its active
     tasks (`catalog.is_task_active`), each with `task_total` and `running`
     (`entries.running()` has this task). Task order key: `(last_start.is_none(),
     last_start.map(Reverse), name.key(), id)`. Drop projects with no active tasks, then empty
     clients.
   - Tests (`read_models.rs`): filters (archived client, project, task; project without
     tasks; client left empty), a never-booked task at 0, entries without a task ignored, the
     full order including ties and never-booked tasks, a running entry up to `now` and marked,
     an empty catalog → empty list.
   - Proof: `cargo test -p tt-core --test read_models`.
3. **tt-app** (R26)
   - Do: `App::task_totals(&self, ctx) -> Result<Vec<TaskTotalsClient>, AppError>` via
     `self.read`, passing `ctx.now`. Load bench: time `task_totals` after the switch, print it,
     assert < 50 ms in release.
   - Tests: in `write_path.rs`, totals after some bookings equal the totals after reopening the
     database.
   - Proof: `cargo test -p tt-app`; load benchmark in release.
4. **tt-cli** (R26)
   - Do: `Cmd::TaskTotals` (`task-totals`, doc "All-time totals per active task (R26)."),
     `to_json(&app.task_totals(&ctx)?)`.
   - Tests (`scenarios.rs`): two clients out of name order, tasks booked at different times,
     one never booked, one running; check the JSON order, `seconds`, `running`; after archiving
     a project, its tasks are gone.
   - Proof: `cargo test -p tt-cli`.
5. **src-tauri** (R26)
   - Do: `TaskTotalsClientDto { id, name, projects }`, `TaskTotalsProjectDto { id, name, tasks }`,
     `TaskTotalDto { id, name, seconds, running }` (camelCase, `Type`), with
     `TaskTotalsClientDto::list(&totals, &catalog)`. Command `get_task_totals` like
     `get_archive`; register in `bindings.rs`; regenerate `ui/src/bindings.ts`
     (`$env:UPDATE_BINDINGS=1; cargo test -p timetracker-app bindings`).
   - Proof: `cargo test -p timetracker-app` (incl. `bindings_up_to_date`).
6. **UI** (R26, §2 amendment)
   - Do: `router.ts`: route `/statistics` (name `statistics`, title "Statistics") and exported
     `navigation` in the order Today, Daily overview, Statistics, Clients & projects, Archive,
     Settings; `App.vue` uses it. `StatisticsView.vue`: `<h2>Statistics</h2>`, `<h3>Task
     totals</h3>`; loads `getTaskTotals`; client and project toggle buttons (`aria-expanded`,
     accessible name = the section's name), all closed on mount; task rows with name, hours
     (`formatHours` + `decimalMark` from `lib/format.ts`), "running" badge as in
     `OverviewView.vue`; reload on `data-changed` and once a minute while a row runs; load error
     styled like the other views; "No tasks yet." when empty. Tokens only (R25).
   - Tests: `StatisticsView.test.ts` (fake backend as in `ArchiveView.test.ts`): all collapsed
     on mount; expanding a client shows its projects, expanding a project its tasks in the
     backend's order with formatted hours; running badge; `data-changed` reloads and keeps open
     sections open; a failed load; the empty text. `router.test.ts`: navigation order and the
     `/statistics` route.
   - Proof: `npm --prefix ui run typecheck`, `npm --prefix ui test`; then the dev app
     (`cargo tauri dev --config src-tauri/tauri.dev.conf.json`) with made-up names.
7. **Release prep** (Stage 5)
   - Do: version 0.8.0 in all version files; `release-notes.md` 0.8.0 section (no migration;
     0.7.0 reads a 0.8.0 database). Fresh-context reviewer subagents against `REVIEW.md`,
     `spec.md` and this plan; fixes as new commits. Then the owner's "approved to merge" and
     `git merge --no-ff feat/task-totals` into `main`. No push without an explicit request.

## Risks
| Risk | Where | Mitigation / early check |
|---|---|---|
| A missed index update gives a wrong total (e.g. an edit moving an entry between tasks) | step 1 | `indexes_consistent` after every `evolve` in tests and on load; the brute-force proptest; explicit move test |
| Load time / memory of a third index | step 1 | load benchmark right after step 1 (AC-12) |
| Reload once a minute resets the open sections | step 6 | open state keyed by IDs, independent of the data; a test for it |
| Stale `bindings.ts` | step 5 | `bindings_up_to_date` in the gate |
| Name lookup after a concurrent change (two locks) | step 5 | same accepted pattern as `get_archive`; missing items are left out |

Riskiest step: 1, because every total depends on the index being right in every write path.

## Proof (whole change)
- `gatekeeper`: full `pwsh scripts/check.ps1` → `ALL CHECKS PASSED`.
- Load benchmark in release: load + check < 500 ms, < 50 MB, `task_totals` < 50 ms.
- tt-cli `task-totals` on a scratch `--db`.
- Dev app, made-up names: Statistics is after Daily overview; everything starts collapsed;
  expand a client and project; tasks in last-booking order, a never-booked one last at 0.00;
  start a timer and see the badge and the value grow after a minute; archive a project and see
  it disappear.

## Requirement coverage
| R | Steps |
|---|---|
| R26 | 1, 2, 3, 4, 5, 6 |
| §2 "Windows" amendment | 6 |
| AC-12, AC-14 | 1, 3 |
| AC-13 | accepted (spec); checked in the dev app, step 6 |

## Deviations
- Beads: none were created. This machine's beads database was created empty by the session
  hook, without an issue prefix, so `bd create` fails; re-initializing it
  (`bd init --reinit-local --prefix ThorSoft_TimeTracker --skip-agents --skip-hooks`) is left
  to the owner. The steps were tracked by this plan and one commit per step.
- Step 1: the load benchmark gave load + check 85–93 ms and 43–45 MB of process memory (0.5.0
  had 38 MB; limit 50 MB). The third index costs about 5 MB at 100k entries (AC-12).
- Steps 2–5 were checked by their crate's tests and clippy, and the full gate ran after step 6
  (as in the Archive view change). Step 2 needed a follow-up commit for a clippy
  `type_complexity` in the test helper, which the chained command had let through.
- Step 3: `task_totals` takes 7 ms over 100k entries in release (limit 50 ms, AC-14).
- Stage 5 review fixes (2026-11-30), three fresh-context reviewers (tt-core; tt-app, tt-cli,
  src-tauri and release; ui): no Important findings, nine nits, all fixed:
  - tt-core tests: client and task names differ in case (`acme`/`Beta`, `alpha`/`Zulu`), so
    only a case-insensitive order passes; the running project has a second task, so `running`
    is pinned to the task, not the project.
  - tt-cli scenario: by name the order would differ (Analysis before Build, Admin first), so it
    pins the last-booking order and never-booked-last end to end.
  - UI: loads are numbered and a slower earlier answer is dropped (as in OverviewView); tests
    for the project toggle's `aria-expanded`, open sections kept by ID when a project
    disappears, the newest answer winning, and a second visit starting collapsed with a shared
    Pinia. A stray blank line in `App.vue`.
  - Release notes: the Rollback section.
- Step 6: the chevron of the toggles is drawn in CSS (`content: "▸" / ""`), so the button's
  text and accessible name are the section's name alone.
