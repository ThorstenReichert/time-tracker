# Intent: Time totals per task
Author: Thorsten Reichert. Status: approved (owner, 2026-11-30). Date: 2026-11-30.
Builds on: [../../intent.md](../../intent.md), [../../spec.md](../../spec.md) (0.7.0).
Origin: feedback from the team using the app day to day. This comes outside the order of
[../../plan.md](../../plan.md), but it overlaps the planned Statistics (R20).

## Problem
In daily use, the team needs time tracked per task: "how many hours did I spend on task xyz?"
The app can't answer that today. The Daily overview shows one day per project or client.
Statistics (R20) isn't built yet, and even as specified it would only total clients and
projects over a range, not tasks. The only workaround is adding up entries by hand or in the
CSV export.

## Proposed outcome
- A new **Statistics** view in the main window, placed right after the Daily overview in the
  navigation. Its first (and for now only) content is the task totals. R20's range statistics
  are added to the same view later.
- It lists every task of an active project of an active client, grouped by client, then
  project. Each task shows the **total time ever booked on it** (all time, raw, no rounding).
- Tasks that were never booked are listed too, with 0 h.
- Client and project lines show names only, no totals.
- Every client section and every project section can be collapsed and expanded.
- Order:
  - clients alphabetically, so the order doesn't jump around during a day of switching
    between clients;
  - tasks within a project by **last booking, most recent first**. The last booking is the
    latest start of an entry on that task, whether the entry is still running or has ended.
    Never-booked tasks come last. Ties, including among never-booked tasks, are alphabetical.

Success looks like:
- A team member finds the all-time total of a given task in a few seconds, without
  exporting or adding anything up by hand.
- The client order stays the same however I switch during the day.

## Affected users and systems
- **Users:** the team members who use the app. Each one runs their own installation with their
  own data (single user per machine, unchanged).
- **Systems:** the existing app. Main window (new Statistics view), core read models. Storage
  and backup are unchanged.
- **Downstream / upstream:** none. Booking systems stay manual.
- **Replaced:** nothing. No data migration.

## Constraints
- Times are raw, never rounded (R16: rounding only in the Daily overview and the billing
  error).
- Read-only: the view doesn't change any data.
- A running entry counts up to now, as in the other read models.
- The architecture rules of the main spec still apply: the rule lives in the pure core, there
  is one write path, and every feature is reachable without the UI (tt-app/tt-cli, tests).
- Number format as in the rest of the app (decimal hours, 2 decimals, R15). Values are plain
  display, not copy buttons.
- How the all-time totals are computed (OQ-9, entries as input to read models) is
  deliberately left open for design.

## Out of scope
- Totals on project or client lines (inclusive or exclusive), and time booked on a project
  without a task. Only task totals for now.
- Date ranges or filters for the task totals (all time only).
- Charts for the task totals.
- Copying values from the view.
- R20 (range totals per client/project, charts) and R21 (billing error). They stay planned
  separately and come into the same view later.
- Archiving tasks, and a toggle to show archived projects or clients.
- Rounded values per task.
- Team-wide aggregation across several installations.

## Open questions
- **Project order within a client:** not discussed. Assumption: alphabetical, like clients,
  for the same reason (stable during the day).
- **Collapsed state:** does the view remember which sections are collapsed (across visits or
  restarts), and does it start expanded? Assumption: starts fully expanded, remembered while
  the app runs.

Recorded: an earlier draft showed inclusive and exclusive project totals. The owner dropped
them on 2026-11-30 to keep the first step to task totals only.
