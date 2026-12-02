# Spec: Replace the Decider core with a simpler design on SQLite
Source: [intent.md](intent.md). Amends: [../../spec.md](../../spec.md) §2 "Architecture",
"Data model" (IDs, overlap), "Testing approach", and supersedes OQ-3 and OQ-9.
Author: Thorsten Reichert. Status: approved (owner, 2026-12-02). Date: 2026-12-02. Skills applied: none.

This change is a refactor: R1–R26 and OQ-4 to OQ-8 are unchanged. R27–R34 below state the
guarantees of the new design as testable behaviour, so the plan, the tests and the review can
cite them.

## Summary of decisions
| Topic | Decision |
|---|---|
| Source of truth | SQLite only. No State is kept in memory between calls (owner, intent) |
| Where the command rules live | One service function per `Command` in tt-app runs the flow in one transaction; pure helpers stay in tt-core (owner, 2026-12-02) |
| Store abstraction | One concrete `Store`, no port trait (intent assumption, kept) |
| Input type | `Command` stays the single input of the write path (intent assumption, kept) |
| Change notification | `execute` returns a `Changes` set (entries, catalog, settings) instead of events |
| Catalog | Loaded from the database on every call; no cache |
| IDs | The `counter` table stays; the store assigns IDs from it in the same transaction. No migration |
| Invariants | Today's checks in tt-core, fed with the catalog and the entries streamed in start order; at startup and after every command in debug builds and tests (owner, 2026-12-02) |
| tt-cli output | Write commands print `{"changed": [...]}`; `state` prints a snapshot read from the database. The intent's success criterion is amended (owner, 2026-12-02) |
| Performance evidence | No benchmark; the load benchmark goes (owner, 2026-12-02, AC-15) |
| Version | 0.9.0 |

---

## 1. Requirements

### Behaviour kept
- **R27 Same behaviour.** For the same database and the same `Ctx`, every `Command` gives
  the same outcome as in 0.8.0: the same changes to the database, or the same `DomainError`
  with nothing changed. This covers the switch order (stop, then start), the discarded
  zero-length running entry, R12 including the named conflicting entry, OQ-6, R2a–R2k, R1/R24
  uniqueness with archived items counting (OQ-7), inline task creation (R3), and no-ops
  (start on the running combo, archive an archived item, an unchanged edit or update). Every
  read (daily overview, day entries, running entry, recents, quick switch, name checks,
  task matches, archive view, task totals, catalog) returns the same result as in 0.8.0. The
  Tauri commands, their DTOs and the error texts the UI shows don't change.

### Write path
- **R28 One copy of the truth.** No business data is held in memory between two calls. Every
  command and every read sees the committed state of the database. Memory use doesn't grow
  with the number of stored entries, only with what one call reads.
- **R29 Atomic commands.** A command runs in one database transaction: all its writes or none.
  On a rejection (`DomainError`) or a database error, nothing is written, and the next call
  sees the state before the command. A failed write no longer puts the app into the "accepts
  no writes" state. Only a failure at startup does (R32).
- **R30 Changes.** A successful command reports what it changed, as a set of areas:
  `entries`, `catalog` (clients, projects, tasks) and `settings`. A no-op reports an empty set
  and notifies no one. Subscribers get the set of every non-empty command, in command order.
  src-tauri sends `data-changed` for every non-empty set, `timer-changed` when `entries` or
  `catalog` is in it, and registers the hotkey again when `settings` is in it.
- **R31 IDs.** New clients, projects, tasks and entries get their IDs from the `counter`
  table, in the same transaction as their row. IDs are never reused, even after the newest
  item is deleted, and a database from 0.8.0 continues its counters. On a fresh database the
  IDs are the same as in 0.8.0 (1, 2, 3, … per kind).

### Startup and data
- **R32 Invariants.** The invariants of today (`invariants.rs`: R1/R24 uniqueness per parent
  including name against abbreviation, references, the task belongs to its entry's project,
  IDs below their counters, R4 at most one running entry, the running entry on an active
  combo, R12 end after start and no overlaps, valid settings) are checked:
  - at startup in every build, after the migrations. A violation or an unreadable value makes
    the app accept no writes, with the same message as today;
  - after every successful command in debug builds and tests. A violation is a bug and
    panics (crash-only, as today).

  The check reads the entries in start order as a stream and never holds all of them at once.
- **R33 Existing data.** The database schema is unchanged and there is no migration. A
  database written by 0.8.0 (the live one and its backups) opens as it is. The startup order
  stays: lock → backup if the database exists → migrations → invariant check (R32) → drivers.

### Drivers
- **R34 Headless and deterministic.** Every feature stays reachable through tt-app and
  tt-cli. The driver passes `Ctx { now, tz }`, and nothing below the driver reads the clock or
  the OS time zone. tt-cli keeps its commands and arguments, with two output changes:
  - write commands print `{"changed": ["entries", ...]}` (R30) instead of `{"events": [...]}`;
  - `state` prints `{"catalog": {...}, "entries": [...]}` read from the database, with the
    catalog in today's shape without the `counters` field, and the entries ordered by start.

### Exclusions (out of scope)
From intent: new features (R20–R23), changes to the UI, the Tauri command interface or the
error texts, an event log, audit history or undo, a schema redesign, other storage backends,
performance work beyond today's speed in normal use.
Decided in this spec: a catalog cache; new SQL indexes; a port trait; a latency or load
benchmark; changing the startup backup (R22) or the backup folder rules.

---

## 2. Design

### Architecture
Same crates and the same dependency direction: `src-tauri, tt-cli → tt-app → tt-store →
tt-core`. What changes is what each one holds.

```
tt-core   pure, no IO: value types and newtypes (Name, Note, Abbreviation, RoundingRule,
          Settings, Instant, IDs), Catalog (+ its lookups), Entry, Combo, Command, Ctx,
          DomainError, local time conversion (OQ-6), rounding, read models, invariant checks,
          and the pure rule helpers used by the services (below).
          Removed: Event, evolve, State, Entries (+ its indexes), decide, Counters.
tt-store  SQLite adapter: migrations, backup, lock, and repository functions on a
          transaction: load the catalog, the named entry queries, and the writes.
          Removed: apply (Event → SQL) and load of the whole State.
tt-app    the application layer: App (Store behind one Mutex), execute(ctx, cmd) →
          Changes, one service function per Command, the read methods, startup.
          Removed: the in-memory State, the candidate, the reload after a failed write.
tt-cli,   unchanged except for the event types they used (bridge, tt-cli output, R30, R34).
src-tauri
```

**Rule placement (owner, 2026-12-02).** A business rule lives in tt-core (pure) or in a tt-app
service, and never in a driver or the UI. Where a rule only needs values it already has, it
is a pure tt-core function. Where it needs a lookup in the middle (the R12 overlap, the
running entry), the service does the lookup and passes the result to the pure part. The
pure helpers come out of today's `decide/` modules nearly as they are:
`Naming::parse` and `ensure_free` (R1, R24, OQ-7, over the `Catalog`), `resolve_combo`
(R2b, R3, archived combos), `validate_interval` and the typed-stop checks (R12, R11),
`end_running_now` (zero-length discard), `validate_settings`, and the archive and no-op
checks. They return values, not events: a parsed `Naming`, a resolved combo with an optional
new task, `StopOrDiscard`, `Ok(())` or a `DomainError`.

**Write path (R27–R31).** `App::execute(ctx, cmd) -> Result<Changes, AppError>`, under the
lock:
1. begin a transaction (`BEGIN IMMEDIATE`);
2. the service for `cmd` loads the `Catalog` and whatever its rule needs through the named
   queries, calls the pure helpers, and writes through the repository functions. IDs come
   from the counters in the same transaction (R31). Writes keep today's order (stop the
   running entry, then insert the new one; a task created inline before its entry);
3. on `Err`, roll back and return it (R29). On `Ok`, commit;
4. in debug builds and tests, run the invariant check (R32) on the committed database;
5. if `Changes` isn't empty, call the subscribers (R30).

**Reads.** Each read method takes the lock, loads the `Catalog`, runs the named queries it
needs and calls the same pure read model. The read models whose input today is `&Entries`
take the query results as plain values instead:
- `recent_combos(catalog, combos_newest_first, n)`. The store returns the distinct combos by
  latest start, newest first, and the read model keeps the active ones (R6, R7);
- `archive_view(catalog, start_spans, tz)` with `start_spans: BTreeMap<ProjectId, (Instant,
  Instant)>` (R2e);
- `task_totals(catalog, totals, running_task, now)` with `totals: BTreeMap<TaskId,
  TaskTotal>` (R26).

The other read models (overview, day entries, quick switch, name checks, task matches) keep
their signatures.

**Named queries (tt-store).** These are the same set `Entries` answers today, now in SQL:
`running()`, `entry(id)`, `overlapping(start, end, except)` (first conflict by start, R12),
`started_between(from, to)`, `recent_combos()`, `start_spans()`, `task_totals(now)`, and for
R32 `entries_by_start()` as a row iterator. They use the existing indexes (`time_entry_start`,
`one_running`). No new index (AC-15).

**Errors.** `AppError` keeps its variants and texts. `Store` now means "the command failed in
the database and nothing was written" (no reload). `Broken` comes only from startup.
`StoreError::RowMissing` stays as a bug signal: a service checks that an item exists before
it writes, so a missing row means the check and the write disagree.

**Concurrency.** One connection behind the `App` mutex, as today. Reads and writes take the
same lock, so a read never sees a half-done command. One process per database file (lock
unchanged).

**Restore (R23, when built).** No longer an exception: with nothing in memory, replacing the
file under the lock and running the startup check (R32) is all it takes.

**AGENTS.md "Architecture Overview"** is rewritten for this design: the Decider, "everything is
an input" (it stays for `Ctx`), "whole world in memory", the OQ-9 prefetch rules and
"no business rules outside tt-core" are replaced by the rule placement above. The main
spec.md §2 gets a note that points to this spec, as the earlier change specs did.

### Data model
No change and no migration (R33). The `counter` table stays the source of IDs (R31). R12
still has no database backstop: the service checks it in the write transaction under the
single-writer lock, and R32 checks it at startup (AC-19).

### Interfaces
- **tt-app:** `execute(&Ctx, Command) -> Result<Changes, AppError>`;
  `subscribe(Fn(&Changes))`; read methods with today's signatures; `snapshot()` returns
  `Snapshot { catalog, entries }` (tests, tt-cli `state`). For tests, an `App` on an in-memory
  database (no lock, no backup) behind the `test-support` feature.
- **tt-store:** `Store::transaction()`, and the repository functions and named queries above
  on a transaction or connection. `apply` and `load` are removed.
- **src-tauri:** Tauri commands and DTOs unchanged. `bridge.rs` maps `Changes` (R30).
- **tt-cli:** output changes of R34. Commands, arguments and exit codes unchanged.

### Security and privacy
Unchanged: local data only, no network, no new storage, no new Tauri capability.

### Testing approach
- **tt-core, pure:** the rounding tests, the newtype tests and the read model tests stay. The
  read model tests that build their world through `decide`/`evolve` (`testing::run`) build
  their inputs by hand or move to tt-app, where they run through `App` on an in-memory
  database. The pure rule helpers get small unit tests where a rule has a branch the service
  tests don't reach.
- **tt-app, rules (given/when/then on in-memory SQLite):** every test in today's
  `decide_catalog.rs` and `decide_tracking.rs` is ported. Given: commands executed on an
  in-memory `App` (or a seeding helper). When: one `execute`. Then: the returned error, or
  `Changes` plus the resulting snapshot. Each R covered today keeps a test (R27). The switch
  test checks the stopped and the started entry in the snapshot.
- **tt-app, model-based property test:** `model.rs` moves to tt-app. It runs the same random
  `Command` sequences with the simulated clock and time zone (Europe/Berlin around both DST
  changes) against an in-memory `App`, with the R32 check after every step and today's
  per-step assertions (no start or end in the future, a Start leaves its combo running, a Stop
  leaves nothing running). The generators in `tt_core::testing` take a `Snapshot` instead of
  a `State`. The "decide is deterministic" assertion goes. Instead, the same sequence run
  twice gives equal snapshots.
- **tt-app, atomicity (R29):** a command that fails in the database (for example through a
  test-only migration that adds a failing trigger) leaves the snapshot unchanged, and the app
  keeps accepting writes.
- **tt-app, startup (R32, R33):** today's startup tests stay. A database with an overlap or a
  name clash written behind the app's back makes it refuse writes. A database written by
  0.8.0 opens: a fixture from the current schema with counters ahead of the last IDs, then a
  create gives the next ID (R31).
- **tt-store:** schema, backup and roundtrip tests stay where they still apply. Each named
  query is tested against a small fixture, including R12's boundary (half-open intervals)
  and the running entry as open-ended.
- **tt-cli:** all scenarios pass with unchanged expectations, except the switch scenario,
  which checks the state instead of the event kinds (intent amendment), and the outputs of
  R34.
- **Removed:** `reload_equality.rs` and `load_bench.rs` (AC-15), and the Event/evolve tests.
- **ui:** unchanged. The UI tests must pass without edits (R27).

---

## 3. Constraint traceability
| Constraint / success criterion (intent.md) | Satisfied by |
|---|---|
| No user-visible change; R1–R26, OQ-4–OQ-8, error texts, Tauri commands unchanged | R27; §2 Interfaces (src-tauri unchanged); UI tests unchanged |
| Existing data opens unchanged; migration only if needed, after the backup | R33; §2 Data model (no migration) |
| SQLite is the only external dependency besides the UI client | §2 Architecture (tt-store the one adapter) |
| No mocks or fakes | §2 Testing approach (in-memory SQLite everywhere) |
| Property tests stay | §2 Testing approach "model-based property test"; R32 after every step |
| Headless driving stays; tt-cli stays a scratch-DB harness (OQ-5) | R34; §2 Interfaces |
| Time is passed in | R34; `Ctx` unchanged |
| `check.ps1` stays the one gate | §2 Testing approach (no new gate; files removed and moved only) |
| Left open: layering, rule placement, trait, notifications, IDs | Summary; §2 Architecture; R30; R31 |
| One copy of the truth | R28, R29 |
| Ports-and-adapters style, SQLite only | §2 Architecture |
| Rules and read models stay with their tests | R27; §2 "Rule placement", "Reads"; Testing approach |
| Do it before R20–R23 | Exclusions; plan order (stage 3) |
| Success: same behaviour (tt-cli and UI tests unchanged, amended for the event output) | R27, R34; Testing approach; intent amendment |
| Success: fewer touch points (no event, `evolve`, in-memory index) | §2 Architecture "Removed"; write path |
| Success: less code; drift guards, load benchmark and OQ-9 rules gone | §2 Architecture "Removed"; Testing approach "Removed"; AGENTS.md rewrite |

## 4. Open questions from intent
| # | Intent question | Resolution |
|---|---|---|
| 1 | Store abstraction: trait or concrete? | **Answered:** concrete `Store`, no port trait (§2 Architecture) |
| 2 | Does `Command` stay the single input type? | **Answered:** yes (§2 write path, R34) |
| 3 | How are windows and tray told about changes? | **Answered:** the `Changes` set (R30) |
| 4 | IDs and the counter table | **Answered:** the counter table stays; IDs never reused (R31) |
| 5 | Invariant checks at startup | **Answered (owner, 2026-12-02):** today's checks over streamed entries, at startup and after every command in debug builds and tests (R32) |
| 6 | Version number | **Answered:** 0.9.0 (Summary) |

Decision record for the main spec: **OQ-10 Core architecture (2026-12-02).** It supersedes
OQ-3 (no events, so nothing to persist) and OQ-9 (no State in memory, so no storage seam and
no migration trigger). Options considered: keep the Decider (rejected: duplicated write
logic, two copies of the truth, a growth limit); a pure `decide` over a per-command read set
(rejected: its change plan is an Event type again); a port trait with services in tt-core
(rejected: a trait without a second adapter, and a test dependency cycle with tt-store);
services in tt-app with pure helpers in tt-core (chosen).

No open questions carried forward.

## 5. Areas of concern
Owner of all items: Thorsten Reichert.

- **AC-15 Speed without evidence.** Every read now runs SQL and loads the catalog, including
  quick switch on each keystroke, and there is no benchmark in the gate. *Accepted* (owner,
  2026-12-02): single user, the catalog is a few hundred rows, and the queries use the
  existing start and running indexes. Check by hand in the dev app against a copy of the
  live database before the merge. If something is slow in use, a follow-up intent adds
  indexes (a migration) or a benchmark.
- **AC-16 The rules aren't all pure any more.** Part of each rule now runs in a tt-app service
  and is tested with SQLite, and a rule can slip into a driver or the UI more easily.
  *Mitigation:* the rule placement in AGENTS.md and a matching check in REVIEW.md. The pure
  helpers keep the value logic (parsing, intervals, uniqueness, combos) testable without IO.
- **AC-17 Gate time of the property test.** 256 cases × up to 200 steps against SQLite, with
  a full invariant scan after each step, is slower than the in-memory version. *Mitigation:*
  measure it in stage 3. If it adds more than about a minute to the gate, lower the case count
  and record it in plan.md. The intent doesn't make gate time a success criterion.
- **AC-18 Behaviour drift in a large refactor.** The rules move from `decide` into services,
  and a small difference (a no-op, the order of checks, which error comes first) could change
  an outcome. *Mitigation:* port the rule tests with their expectations unchanged before
  the old code is deleted, and keep the tt-cli scenarios and UI tests unedited (R27). Then
  review against this spec in stage 5.
- **AC-19 R12 has no database backstop.** That is unchanged from today, but the in-memory
  check of every write is gone. *Accepted:* the service checks it in the write transaction
  under the single-writer lock, R32 checks it after every command in tests and at startup,
  and the property test generates overlaps.
- **AC-20 More `timer-changed` refreshes.** `catalog` in `Changes` now also covers create
  and archive, which didn't send `timer-changed` before. The windows and the tray refresh a
  little more often, with no visible difference. *Accepted*, to keep the summary coarse.
