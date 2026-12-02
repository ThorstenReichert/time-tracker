# Project Instructions for AI Agents

This file provides instructions and context for AI coding agents working on this project. It is
the single source: `CLAUDE.md` only imports it (`@AGENTS.md`), so edit this file, not that one.

<!-- BEGIN BEADS INTEGRATION v:1 profile:minimal hash:6cd5cc61 -->
## Beads Issue Tracker

This project uses **bd (beads)** for issue tracking. Run `bd prime` to see full workflow context and commands
(the SessionStart hooks of Claude Code and Codex run it automatically).

### Rules

- Use `bd` for ALL task tracking — do NOT use TodoWrite, TaskCreate, or markdown TODO lists
- Run `bd prime` for detailed command reference and session close protocol
- Use `bd remember` for persistent knowledge — do NOT use MEMORY.md files

**Architecture in one line:** issues live in a local Dolt DB (`.beads/embeddeddolt/`, gitignored). It has no Dolt remote and isn't exported to git, so beads issues and memories exist only on this machine, not on GitHub (see "GitHub remote, local workflow" below).

In a fresh clone the SessionStart hook creates that database empty and without an issue prefix,
so `bd create` fails with "issue_prefix config is missing". The owner sets it up once with
`bd init --reinit-local --prefix ThorSoft_TimeTracker --non-interactive --role maintainer
--skip-agents --skip-hooks` (after `bd export` shows it is empty; the flags keep this file and
the git hooks untouched).

## Session Completion

This protocol applies when ending a Beads implementation workflow. It is subordinate to explicit user, repository, and orchestrator instructions.

1. **File issues for remaining work** - Create beads for anything that needs follow-up
2. **Run quality gates** (if code changed) - Tests, linters, builds
3. **Update issue status** - Close finished work, update in-progress items
4. **Handle git by active profile**: report `git status` and the proposed commit; wait for
   approval unless the current request authorizes the commit. Push only on the owner's
   explicit request (see "GitHub remote, local workflow" below).
5. **Hand off** - Summarize changes, validation, issue status, and any blocked commit

**Critical rules:**
- Explicit user or orchestrator instructions override this Beads block.
- Do not commit without clear authority from the active profile or the current user request.
- If a required commit is blocked, stop and report the exact command and error.
<!-- END BEADS INTEGRATION -->

## Development process: AI-native SDLC

Changes follow the six-stage AI-native SDLC (Plan → Design → Build → Test → Deploy → Maintain),
encoded as repo-local skills in `.claude/skills/`. Start with `ai-sdlc` (overview, artifact chain,
how to tell which stage a change is in). Then use the stage skills: `ai-sdlc-1-intent` (intent.md),
`ai-sdlc-2-spec` (spec.md), `ai-sdlc-3-build` (plan.md + implementation), `ai-sdlc-4-test`,
`ai-sdlc-5-deploy` and `ai-sdlc-6-maintain`. When the user names a stage, load its skill and
follow it.

### GitHub remote, local workflow

`origin` is the public repository https://github.com/ThorstenReichert/time-tracker. The local
default branch tracks `origin/main`. It is `master` in the first clone and `main` in later ones;
below, `<default>` means whichever this clone has (`git branch --show-current` on a clean
checkout). No pull requests: changes are merged locally into `<default>` and pushed to `main`.
Don't propose PRs or record their absence as a gap. Rulesets on `main` require signed commits
and forbid force pushes and deleting `main`. CI: the GitHub Actions
workflow `.github/workflows/check.yml` runs the local gate `pwsh scripts/check.ps1` on every
push to `main`. Its status check is `check`. The local checks stay the feedback loop and CI
is the backstop. Where the stage skills mention a PR, CI or branch protection, use the
equivalents below.
- **Branch.** Start each change from an up-to-date `<default>` (`git pull --ff-only`) on a
  local branch `feat/<slug>`, `fix/<slug>` or `docs/<slug>`. Small docs-only changes may be
  committed on `<default>` directly.
- **Signed commits.** The repository's git config signs every commit (`commit.gpgsign`, GnuPG)
  as `ThorstenReichert@users.noreply.github.com`. Never bypass signing or change that
  identity: `main` rejects a push with an unsigned commit. A fresh clone doesn't have this
  config: check `git config --local --get-regexp 'user|commit|gpg'` before the first commit.
  If it is missing, it needs `user.email` (the address above), `user.signingkey` (the owner's
  key for it), `commit.gpgsign true` and, on Windows, `gpg.program` pointing at Gpg4win's
  `gpg.exe` (Git Bash's own gpg doesn't see the Gpg4win keyring). Ask the owner if the key is
  missing; never commit unsigned or under another identity in the meantime.
- **The checks:** `pwsh scripts/check.ps1` (through the `gatekeeper` subagent) before every
  merge and every push.
- **Stage 5 review:** fresh-context reviewer subagents against `REVIEW.md`, `spec.md` and
  `plan.md`. Fixes go on the same branch as new commits. Docs-only changes need no reviewer
  subagents.
- **Approval and merge.** The owner gives the explicit "approved to merge", then a local
  `git merge --no-ff` of the branch into `<default>`. The merge commit message serves as the PR
  description: links to intent, spec and plan, the `R<n>` covered, deviations, and the check
  evidence. Then delete the merged branch (`git branch -d`).
- **Publishing.** Push only on the owner's explicit request, never as part of a merge or
  session close, because it is outward-facing: `git push origin <default>:main` (with
  `master` the names differ, so a bare `git push` fails). If CI's `check` turns red, fix it on
  `<default>`
  with a new commit; don't re-run a failed job just to get green. A release tag goes on the
  merge commit: `git tag -a v<x.y.z>`, pushed with `git push origin v<x.y.z>` on the owner's
  request. The release record (release notes, installer SHA-256) follows as a docs commit.
- Never force-push or rewrite pushed history. If `origin/main` has commits that `<default>`
  lacks, `git pull --ff-only` them in.
- The repository is public: commit no secrets, tokens, databases, exports or personal data.

### Beads ↔ SDLC

`plan.md` is the approved design of the work; beads is its live status. They don't overlap:

- **`plan.md` holds no status.** No checkboxes, no "done" marks. Progress lives only in beads,
  so `plan.md` is not a "markdown TODO list" in the sense of the beads rules.
- **Beads come after approval.** Plan mode is read-only, so create no beads while planning. Once
  `plan.md` is approved (stage 3, step 8), create one bead per plan step or slice, with `bd dep`
  dependencies matching the plan's order. Each bead names its plan step and the `R<n>` it covers.
  Then implement through `bd ready` / `bd update --claim` / `bd close`.
- **Deviations update both.** If the work changes scope, order or approach, update `plan.md`
  (with a "Deviations" note) and create, change or close the matching beads together. Changes
  below plan-step level only touch beads.
- Follow-up work found while building goes into beads, not into `plan.md` or code comments.

## Build & Test

Prerequisites (Windows): Rust from `rust-toolchain.toml` (1.96.1, MSVC), VS Build Tools with
the C++ workload, Node 24 + npm, WebView2, and the Tauri CLI
(`cargo install tauri-cli --version "^2.12" --locked`). Run everything from the repo root; run
`npm --prefix ui ci` once after cloning.

**One command, before every commit:** `pwsh scripts/check.ps1`. It runs `cargo fmt --all
--check`, `cargo clippy --workspace --all-targets -- -D warnings`, `cargo test --workspace`,
`npm --prefix ui run typecheck` and `npm --prefix ui test`. It stops at the first failure.
Healthy output ends with:

```
==> ui test
...
ALL CHECKS PASSED
```

**In Claude Code, the `gatekeeper` subagent runs the checks** (`.claude/agents/gatekeeper.md`,
on Haiku). Delegate to it after each meaningful step and before every commit, instead of
running the checks in the main context. Give it a scope for a subset (for example "`cargo
test -p tt-core --test read_models`"), or none for the whole gate. Paste its report as the
evidence. It never edits, fixes or commits anything, and it doesn't re-run a failure to get
green. Fixing stays with the main session. Other agents run `pwsh scripts/check.ps1`
themselves.

**CI** (`.github/workflows/check.yml`, job `check`) runs the same `pwsh scripts/check.ps1` on
`windows-latest` after `npm --prefix ui ci`, from a clean checkout. It needs no secrets and no
`ui/dist`, because debug builds don't embed the frontend. Change the gate in `check.ps1`, not in
the workflow, so local runs and CI stay the same. The actions are pinned to commit SHAs.

| Task | Command | Healthy result |
|---|---|---|
| Rust tests, one crate | `cargo test -p tt-core` (or `tt-store`, `tt-app`, `tt-cli`, `timetracker-app`) | `test result: ok. N passed; 0 failed` for every test binary |
| Regenerate TS bindings | PowerShell: `$env:UPDATE_BINDINGS=1; cargo test -p timetracker-app bindings`; Bash: `UPDATE_BINDINGS=1 cargo test -p timetracker-app bindings` | rewrites `ui/src/bindings.ts`; commit it. A stale file fails `bindings_up_to_date` |
| Run the app (dev) | `cargo tauri dev --config src-tauri/tauri.dev.conf.json` | the window "ThorSoft TimeTracker" of the `target\debug` process (product name "ThorSoft TimeTracker (dev)"); hotkey `Ctrl+Alt+Shift+Space`; runs next to the installed app |
| Installer | `cargo tauri build` | `Finished 1 bundle at: ...\target\release\bundle\nsis\ThorSoft TimeTracker_<version>_x64-setup.exe` |

Gotchas:
- Always pass `--config src-tauri/tauri.dev.conf.json` to `cargo tauri dev`. Without it the
  dev build has the installed app's identity: single-instance forwards to the installed app,
  and the dev build exits.
- `src-tauri/build.rs` links `windows-app-manifest.xml` into every target. Without it,
  `cargo test -p timetracker-app` fails with `STATUS_ENTRYPOINT_NOT_FOUND`.
- Release and dev profiles use `panic = "abort"` (crash-only, plan.md). Tests still unwind.
- `tt-cli` needs `--db <scratch path>` and must never be pointed at the live database.

## Architecture Overview

Single-user Windows tray app: Rust (Tauri 2) + Vue 3/TS + SQLite. Full design in `spec.md` §2,
as amended by `changes/2026-12-02-simplify-core/spec.md`; `R<n>` refers to their requirements.
Style: a pure core of rules and read models, and an application layer that runs one service
per command in one SQLite transaction. SQLite is the only copy of the data. Goal: the app can
be driven equally by the UI, the hotkey and automated tests. The decisions behind this design
are recorded as OQ-4 to OQ-8 and OQ-10 in `spec.md` §4 (OQ-10 supersedes OQ-3 and OQ-9);
check them before changing the code they affect.

### Layout and dependency direction

```
crates/tt-core   pure domain: types, Command, the business rules as pure helpers (rules/),
                 invariant checks, rounding, read models (incl. quick-switch matching)
crates/tt-store  SQLite: migrations, the named queries and writes of `Db`, `Store::read` and
                 `Store::write` (one transaction), backup, lock
crates/tt-app    the single write path: one service per Command (service/), App with the
                 Store behind one lock, reads, startup
crates/tt-cli    headless driver for scenario tests, on scratch databases only
src-tauri/       GUI driver: Tauri commands, tray, global hotkey, autostart, clipboard,
                 UI DTO types (specta)
ui/              Vue 3 + TS; calls Tauri commands only, never touches the DB
```

Dependencies point inward only: `src-tauri, tt-cli → tt-app → tt-store → tt-core`.
`tt-core` depends on no IO crate (no Tauri, no rusqlite, no `std::fs`/`std::net`).
No port traits: tests use an in-memory or temporary SQLite database, not fakes.

### Rule placement (owner, 2026-12-02)

A business rule lives in tt-core or in a tt-app service, **never in a driver or the UI**.
- If a rule only needs values it already has, it is a pure function in `tt_core::rules`
  (`catalog.rs`: names and abbreviations, archive and no-op checks, settings; `tracking.rs`:
  combos, typed times, interval and overlap checks, notes) or in `tt_core::read`.
- If a rule needs a lookup in the middle (the running entry, the first overlapping entry),
  the service does the lookup through `Db` and passes the result to the pure helper.
- The services only sequence: read → check with the helpers → take IDs → write. A new
  business-rule `if` goes into a helper, not into the service.

### tt-core: pure and deterministic

- **Everything is an input.** `Ctx { now, tz }` is built by the driver. Rules use `tz` only to
  convert typed local times (R10, R11) to UTC; an ambiguous or nonexistent time is rejected
  (OQ-6). Forbidden in tt-core: reading the system clock or OS time zone, randomness, env
  vars, file/network IO, threads, global mutable state. Use `BTreeMap` for stable
  serialisation. Same inputs → identical outputs.
- **Plain values at the boundary.** `Command`, `Catalog`, `Entry`, `Snapshot` are plain
  `serde` data. UI DTOs live in src-tauri, never in tt-core.
- **Invariants** (R1, R2, R4, R12, R24): `check_catalog(&Catalog, &Counters)`, then
  `EntryCheck::next` for every entry in start order, so the caller can stream the entries
  from the database and never hold all of them (R32). The SQLite constraints are a backstop.
- **Reads are pure functions** over the `Catalog` and what the named queries return (the
  day's entries, the booked combos newest first, start spans, task totals), plus `now`, `tz`
  and the date or query: daily overview, statistics, billing error, quick-switch matching. A
  running entry counts up to `now`. They are never stored. No read model or rule may need
  all entries at once.
- **Faux-O style.** Newtypes with validating constructors (parse, don't validate). Make illegal
  states unrepresentable (e.g. a rounding unit can only be a divisor of 60). Methods return new
  values. Mutation never leaks out of a function.

### tt-store: the SQLite adapter

- `Store::write(|db| …)` runs one `BEGIN IMMEDIATE` transaction: committed if the closure
  returns `Ok`, rolled back otherwise (R29). `Store::read(|db| …)` runs on a read transaction
  that is rolled back.
- `Db` holds every named query (`catalog`, `counters`, `settings`, `running`, `entry`,
  `first_overlap`, `started_between`, `recent_combos`, `start_spans`, `task_totals`,
  `for_each_entry_by_start`, `all_entries`) and every write. No business rules in it.
- IDs come from the `counter` table with `take_id`, in the same transaction as the row, so an
  ID is never reused, even after the newest row was deleted (R31).
- A write that finds no row is `StoreError::RowMissing`: the services check that an item exists
  before they write, so it means the row went away behind the app's back.

### tt-app: the write path

- `execute(Ctx, Command) -> Result<Changes, AppError>`. The driver builds `Ctx`; tt-app never
  reads the clock or time zone. Under one lock: `store.write(|db| service(db, ctx, cmd))` →
  in debug builds and tests, the streamed invariant check on the stored data (a violation
  panics: it is a bug) → if `Changes { entries, catalog, settings }` isn't empty, call the
  subscribers. A store error rolls the whole command back and returns `AppError::Store`; the
  app keeps accepting writes. Reads take the same lock and fail as `AppError::Read`.
- Write order inside a service: stop the running entry, then insert a new task, then the new
  entry (uniqueness is checked per statement). All checks run before the first write.
- **Restore (R23, when built):** under the same lock, back up the current database, replace
  the file from the chosen backup and run the startup check.
- **Startup order:** take the exclusive lock → backup if a database exists → migrations →
  streamed invariant check → start the drivers. The backup must come before migrations. If
  the check fails, the app shows why and accepts no writes (`AppError::Broken`).
- One process per database file (exclusive lock). `tt-cli` requires `--db <path>` and never
  opens the live database.

### Drivers

`src-tauri` and `tt-cli` only translate input → `Command` and result → output. Every feature
must be reachable without the UI (through `tt-app`, and so from tests and `tt-cli`).
Quick-switch matching is a tt-core read model, not UI code. src-tauri turns `Changes` into UI
events: `data-changed` always, `timer-changed` on entries or catalog, the hotkey re-registered
on settings. tt-cli prints `{"changed": [...]}` for writes and the `Snapshot` for `state`.

### UI

UI look (R25): follows Windows light/dark. The PrimeVue theme is `ThorSoftPreset` in
`ui/src/lib/brand.ts` (Aura with the logo colours as `primary`, `night` navy surfaces in dark).
Components use PrimeVue tokens or `--brand-text`/`--error-text` (`style.css`), not hex literals
or fixed steps like `--p-primary-800`, which vanish in one mode. The quick-switch popup has no
PrimeVue and mirrors the theme in its CSS (pinned by `brand.test.ts`). The logo is
`BrandLogo.vue`, with `thorsoft-logo-dark.svg` derived from the original (also pinned).

### Testing seams (details: stage 4)

- tt-core: pure tests of the rule helpers' inputs and outputs, rounding (with property tests),
  the invariant checks (`tests/invariants.rs`, one test per branch) and the read models that
  need no stored data.
- tt-app: given / when / then on an in-memory database (`App::open_in_memory`, feature
  `test-support`): `tests/world/mod.rs` replays a world's commands into a fresh app per
  `when`, and the rule tests (`rules_catalog.rs`, `rules_tracking.rs`) assert on the
  `Changes` and the `Snapshot` after a command, or on the `DomainError`. Model-based property
  tests (`model.rs`): random Command sequences from `tt_core::testing` with a simulated clock
  and time zone, the invariants checked after every step, and the same session run twice
  giving the same data. `read_models.rs`, `write_path.rs` and `startup.rs` run on a temporary
  file where reopening matters.
- tt-store: the named queries and writes, the backstop constraints, migrations and backups
  against a temporary database.
- tt-cli: end-to-end scenario scripts against a temporary DB.
- ui: component tests (Vitest, `@vue/test-utils`, happy-dom) next to each component, as
  `<Name>.test.ts`. The backend is faked with Tauri's `mockIPC` through `ui/src/test/backend.ts`
  (handlers per command, recorded calls, faked events); `test/mount.ts` mounts with PrimeVue
  and Pinia; `test/page.ts` finds dialogs and AutoComplete suggestions. Pure UI logic goes in
  `ui/src/lib/` with plain unit tests. No browser or native-shell tests yet (owner, 2026-10-18).
