# Spec: Time totals per task
Source: [intent.md](intent.md). Amends: [../../spec.md](../../spec.md). Author: Thorsten Reichert.
Status: approved (owner, 2026-11-30). Date: 2026-11-30. Skills applied: none.

This spec adds R26 (task totals in a new Statistics view) and amends §2 "Windows" of the main
spec (the order of the views). R20 (range statistics) and R21 (billing error) are unchanged
and stay deferred. When R20 is built, it goes into the same Statistics view.

## Summary of decisions
| Topic | Decision |
|---|---|
| Place | A new Statistics view, nav entry right after Daily overview (owner) |
| Time span | All time, raw (owner) |
| Which tasks | Active tasks of active projects of active clients, booked or not (owner) |
| Project and client lines | Names only, no totals (owner, 2026-11-30) |
| Projects without tasks | Not shown; nor is a client left with no shown project (owner) |
| Order | Clients and projects by name; tasks by last booking, newest first (owner) |
| Collapsing | Every client and project section starts collapsed on every visit; nothing is remembered (owner) |
| Running entry | Counts up to now; its task is marked "running"; the view reloads once a minute while it runs (owner) |
| How totals are computed | A per-task entry index and a named query `Entries::task_total` (OQ-9) |

---

## 1. Requirements

- **R26 Task totals.** The main window gets a **Statistics** view. Its first section, for now
  its only one, is **Task totals**. tt-cli lists the same content.
  - **What is listed.** Every active task (R2: neither it, nor its project, nor its client is
    archived), grouped by client, then by project. A project is shown only if it has at least
    one active task. A client is shown only if it has at least one shown project. Archived
    clients, projects and tasks don't appear.
  - **The total.** Each task shows the raw sum of the durations of all entries ever booked on
    it, in decimal hours with 2 decimals and the decimal separator setting (R15). A running
    entry counts up to now. A task with no entries shows 0.00. Nothing is rounded (R16).
    Entries booked on a project without a task count toward no row.
  - **Client and project lines** show the name only, no total.
  - **Order.**
    - Clients by name (case-insensitive), then by ID.
    - Projects within a client by name (case-insensitive), then by ID.
    - Tasks within a project:
      1. tasks with entries, by their *last booking*, newest first. The last booking is the
         latest start of an entry on the task, running or ended;
      2. then tasks with no entries;
      3. ties at either level by name (case-insensitive), then by ID.
  - **Collapsing.** Each client section and each project section has a toggle that collapses
    and expands it. When the view opens, every client and project section is collapsed.
    The view doesn't remember toggles across visits.
  - **Running.** The task of the running entry is marked "running". While an entry runs, the
    view reloads its figures once a minute. After any data change it reloads at once.
    Reloading keeps the sections' collapsed or expanded state.
  - **Empty.** If there is nothing to show, the view says "No tasks yet."
  - **Read-only.** The view changes no data and offers no copy buttons.

Amendment to the main spec, §2 "Windows": the views of `main` are, in this order: Today,
Daily overview, Statistics, Clients & projects, Archive, Settings. Billing error (R21) gets its
place when it is built.

### Exclusions (out of scope)
From intent: totals on project or client lines and time booked on a project without a task;
date ranges and filters; charts; copying values; R20 and R21; archiving tasks and a toggle to
show archived items; rounded values per task; aggregation across several installations.
Decided in this spec: remembering collapsed sections; showing the date of the last booking;
showing projects that have no tasks.

---

## 2. Design

### Architecture
No new component. The usual path: a named query and a pure read model in tt-core, a read
method in tt-app, a command in tt-cli, a Tauri command and DTOs in src-tauri, a view in ui.
Dependencies stay `src-tauri, tt-cli → tt-app → tt-store → tt-core`.

- **Entry index (tt-core, `Entries`).** A fourth index `by_task: BTreeMap<TaskId,
  BTreeSet<(Instant, EntryId)>>`, maintained by `insert`, `remove` and `replace` like
  `by_project` (a task's set goes when its last entry does). `stop` changes no start and so
  leaves it alone. Rebuilt on load and checked by `indexes_consistent`.
- **Named query** `Entries::task_total(task, now) -> TaskTotal`, with
  `TaskTotal { seconds: i64, last_start: Option<Instant> }`. `seconds` is the sum of
  `Entry::duration_until(now)` over the task's entries, `last_start` the last key of its
  set. SQL answers it as
  `SELECT SUM(COALESCE(end_utc, :now) - start_utc), MAX(start_utc) FROM time_entry WHERE task_id = ?`
  from an index on `(task_id, start_utc)`. The prefetch migration (OQ-9) would add that
  index; no migration now.
- **Read model** `read::task_totals(catalog, entries, now) -> Vec<TaskTotalsClient>`. It's
  pure, lives in tt-core, reaches the entries only through `task_total` and
  `Entries::running`, and applies the filters and the whole order of R26, so no rule sits in
  the UI:
  - `TaskTotalsClient { client, projects: Vec<TaskTotalsProject> }`;
  - `TaskTotalsProject { project, tasks: Vec<TaskTotalRow> }`;
  - `TaskTotalRow { task, seconds, last_start: Option<Instant>, running: bool }`.

  It needs no time zone: it assigns no days.
- **tt-app** `task_totals(ctx)` takes the read lock and passes `ctx.now`.
- **tt-cli** `task-totals` prints it as JSON.
- **src-tauri** `get_task_totals` maps it to DTOs with names: client name, project name,
  task name, `seconds`, `running`. `last_start` isn't sent: the order is already applied.
  The TS bindings are regenerated.
- **ui** `StatisticsView.vue` on route `/statistics` (title "Statistics"), nav entry after
  Daily overview, with a "Task totals" heading. The toggles are buttons with `aria-expanded`
  and the section's name as their accessible name. The open sections live in local component
  state only: the view starts collapsed (R26), and a reload doesn't touch them. Reload on
  `data-changed`, and once a minute while a row is `running`, as `OverviewView` does. Values
  go through `formatHours` with `decimalMark` (`ui/src/lib/format.ts`). Colours come from
  PrimeVue tokens and `--brand-text`/`--error-text` (R25).

### Data model
No migration and no schema change. The new index exists in memory only.

### Interfaces
- Tauri command `get_task_totals() -> Vec<TaskTotalsClientDto>` (read-only).
- tt-cli `task-totals` (read-only, `--db` as always).
- No new events. The view uses the existing `data-changed`.

### Security and privacy
Unchanged. Local data only, read-only, no new storage (collapsed state isn't persisted).

### Testing approach
- **tt-core, read model** (given State / when read / then rows): the R26 filters (archived
  client, project or task left out; a project without tasks and a client left empty hidden;
  a never-booked task shown with 0); entries without a task counting toward no row; the whole
  order including ties and never-booked tasks; a running entry counted up to `now` and
  marked running; an empty catalog.
- **tt-core, index:** the model-based property tests already check `indexes_consistent` after
  every step, so the new index is covered once that check includes it. A property test that
  `task_total` equals a brute-force sum over all entries.
- **tt-app / tt-cli:** a scenario through tt-cli `task-totals` on a scratch database.
- **ui:** `StatisticsView.test.ts`: everything starts collapsed; expanding a client and a
  project shows the tasks in the backend's order with formatted hours; the running badge;
  reload on `data-changed` keeps expanded sections open; the empty text. Router and nav
  order: Statistics after Daily overview.
- **Load benchmark** (`crates/tt-app/tests/load_bench.rs`): it still passes with the third
  index (AC-12), and it also times `task_totals` over 100k entries.

---

## 3. Constraint traceability
| Constraint / success criterion (intent.md) | Satisfied by |
|---|---|
| New Statistics view after Daily overview | R26; §2 "Windows" amendment |
| Every active task, grouped by client and project, all-time total | R26 "What is listed", "The total" |
| Never-booked tasks shown with 0 h | R26 "The total", order step 2 |
| Client and project lines: names only | R26 "Client and project lines" |
| Sections collapsible | R26 "Collapsing" |
| Clients alphabetical; tasks by last booking, never-booked last, ties alphabetical | R26 "Order" |
| Last booking = latest start of an entry, running or ended | R26 "Order" step 1; `last_start` |
| Times raw, never rounded (R16) | R26 "The total"; read model has no rounding |
| Read-only | R26 "Read-only"; Interfaces (no command, no event) |
| A running entry counts up to now | R26 "The total", "Running"; `duration_until(now)` |
| Rules in the pure core, one write path, reachable without the UI | read model in tt-core; tt-app method; tt-cli `task-totals` |
| Number format as elsewhere (R15), no copy | R26 "The total", "Read-only" |
| How totals are computed: open for design (OQ-9) | §2 entry index + named query `task_total` |
| Success: find a task's all-time total in a few seconds | R26; AC-13 (collapsed start) |
| Success: client order stable during the day | R26 "Order" (by name) |

## 4. Open questions from intent
| # | Intent question | Resolution |
|---|---|---|
| 1 | Project order within a client | **Answered:** by name, then ID, like clients (R26 "Order") |
| 2 | Collapsed state remembered? Start expanded? | **Answered (owner, 2026-11-30):** starts collapsed on every visit, not remembered (R26 "Collapsing") |

No open questions carried forward.

## 5. Areas of concern
- **AC-12 Load cost and memory of a third index.** `by_task` adds one more set over (almost)
  all entries. *Mitigation:* the load benchmark (100k entries, <500 ms, <50 MB) must still
  pass, and it also times `task_totals`. Owner: Thorsten Reichert.
- **AC-13 Collapsed start costs clicks.** Finding one task takes two clicks (client, then
  project). This works against the "few seconds" success criterion if there are many
  clients. *Accepted* (owner choice, 2026-11-30), because a fully expanded list is longer to
  scan. If it chafes in use, a search field or remembered state is a follow-up intent.
- **AC-14 All-time reads touch every entry of the active tasks.** `task_totals` is not a
  rule in `decide`, so OQ-9's "no rule may need all entries" isn't broken, but it does read
  every booked entry of the active tasks on each reload, including the reload once a minute
  while an entry runs. *Mitigation:* each total is a per-task index range that SQL could
  answer with one grouped query (§2), and the benchmark times it (AC-12). Owner: Thorsten
  Reichert.
