# Intent: Replace the Decider core with a simpler design on SQLite
Author: Thorsten Reichert. Status: approved (owner, 2026-12-02). Date: 2026-12-02.
Builds on: [../../intent.md](../../intent.md), [../../spec.md](../../spec.md) (0.8.0).
Revisits: spec.md §2 "Architecture", OQ-3 (event persistence) and OQ-9 (storage seam).

## Problem
The core uses a pure Decider: `decide` turns a command into events, `evolve` applies them to
the whole State held in memory, and tt-store writes the same events to SQLite. We chose it on
2026-10-17 mainly for testability: given/when/then and model-based property tests without
mocks, with the clock and time zone passed in. We also chose it as a Rust learning ground.

Since then it has turned out to cost more than it gives:
- **Feature cost.** Most of the app is CRUD with validation. For that the Decider is mostly
  plumbing. Every new write feature is written several times: a command, the rule, an event,
  the `evolve` step, often a new in-memory index, and the SQL that writes the event. The rules
  themselves (switching, overlaps, archived items, name checks) would be the same without it.
- **Two copies of the truth.** The State in memory and the database must never drift apart.
  Guarding that takes a lot of code that does nothing for the user: a candidate State before
  every commit, a reload after a failed save, a reload-equality test, and invariant checks on
  load.
- **Growth limit.** The whole history lives in memory. That needs a load benchmark as a
  tripwire, a parked migration plan (OQ-9) and coding rules ("never iterate all entries") to
  keep that migration possible. I'd rather not manage a scaling limit at all.

The testability argument no longer needs the Decider. An in-memory SQLite database is fast,
real and needs no fake, and tt-app is already tested against real SQLite. Learning Rust is no
longer a driver for this decision. The new design should be idiomatic Rust anyway.

## Proposed outcome
- The app works with **one copy of the truth: the SQLite database.** Commands read what they
  need from it and write their changes in one transaction. No whole-State copy in memory.
- A **simpler ports-and-adapters style** design. Besides the UI client, SQLite is the only
  external dependency.
- The business rules and the read models (rounding, daily overview, quick-switch matching,
  name checks, archive view, task totals) stay as they are and keep their tests. Only the
  machinery around them goes: events, `evolve`, the in-memory State and its indexes, and the
  drift guards.
- **No visible change.** Same features, same rules, same error messages, same UI, same database
  file. Users can't tell the difference.
- It happens **next**, before R20 (statistics), R21 (billing error) and R22/R23 (backups), so those
  are built on the simpler design and the tests are rewritten once.

Success looks like:
- **Same behaviour:** all tt-cli scenario tests and UI tests pass with unchanged expectations.
  Every requirement covered by today's rule tests still has a test.
  *Amended 2026-12-02 (owner, stage 2):* except where a scenario checks the events a write
  command prints. Without events, tt-cli prints what changed. The switch scenario checks the
  resulting state instead (spec R34).
- **Fewer touch points:** adding a write feature no longer needs an event, an `evolve` step or
  an in-memory index.
- **Less code:** the non-test Rust code shrinks noticeably. The in-memory copy, the reload
  logic, the reload-equality test, the load benchmark and the OQ-9 coding rules are gone.

## Affected users and systems
- **Users:** the people who use the app (each runs their own installation). They see no change.
- **Systems:** the Rust side: tt-core, tt-store, tt-app, tt-cli and the event handling in
  src-tauri. The UI and the Tauri commands it calls stay as they are.
- **Downstream / upstream:** none.
- **Replaced:** the Decider pattern and the whole-State-in-memory design (spec.md §2, OQ-3,
  OQ-9). No data migration intended.

## Constraints
- **No user-visible change:** every requirement R1–R26 and decision OQ-4 to OQ-8 is kept
  unchanged. Error messages and the Tauri command interface the UI uses stay the same.
- **Existing data:** the live database and backups made by 0.8.0 open unchanged. A schema
  migration is allowed only if the design really needs one. It is then forward-only and runs
  after the startup backup, as today.
- **SQLite is the only external dependency** besides the UI client.
- **No mocks or fakes:** tests run against real SQLite (in-memory or a temporary file).
- **Property tests stay:** random command sequences with a simulated clock and time zone,
  with the invariants checked after every step, remain part of the gate.
- **Headless driving stays:** every feature is reachable without the UI (tt-app, tt-cli,
  tests). tt-cli stays a test harness on scratch databases only (OQ-5).
- **Time is passed in:** no business logic reads the system clock or the OS time zone. The
  driver passes them in.
- `pwsh scripts/check.ps1` stays the one gate, locally and in CI.
- Deliberately left open for design: the layering and module split, where the rule checks
  live, whether the store sits behind a trait, how the UI is told about changes without
  events, and how IDs are assigned.

**Out of scope**
- New features, including R20, R21, R22 and R23. They come after this change.
- Any change to the UI, to the Tauri command interface or to the error texts.
- An event log, an audit history or undo.
- A redesign of the database schema beyond what the new design strictly needs.
- Support for other storage backends than SQLite.
- Performance work beyond keeping the app as fast as today in normal use.

## Open questions
- **Store abstraction:** a trait (a "port") or one concrete store? Assumption: concrete. The
  existing rule "no port traits" stands until a second adapter appears.
- **Single input type:** does `Command` stay as the one input type that the UI, tt-cli and the
  property tests all use? Assumption: yes. It keeps headless driving and the test generators.
- **Change notifications:** without events, how do the windows and the tray learn what
  changed? Assumption: the write path returns a coarse summary (entries, catalog, settings).
- **IDs and the counter table:** IDs are never reused today, even after deleting the newest
  entry. Keep the counter table or use SQLite's own mechanism? Assumption: IDs stay never
  reused; the mechanism is for design.
- **Invariant checks at startup:** today the whole State is checked on every load. What
  replaces it? Assumption: the invariants become SQL checks, run at startup and in tests.
- **Version number:** a refactor with no visible change. Is it 0.9.0 or 0.8.1? Assumption: 0.9.0,
  because the internals change a lot.
