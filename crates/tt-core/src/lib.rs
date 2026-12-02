//! Functional core of the time tracker: domain types, the business rules as pure functions
//! (`rules`), the invariants, rounding and the read models. Pure and deterministic: no IO, no
//! clock, no time-zone lookup. Everything non-deterministic comes in through [`Ctx`], and
//! whatever the rules need from the database the caller looks up and passes in
//! (changes/2026-12-02-simplify-core).

mod abbreviation;
mod catalog;
mod command;
mod ctx;
mod entries;
mod error;
mod ids;
mod instant;
mod invariants;
mod localtime;
mod name;
mod note;
pub mod read;
pub mod rounding;
pub mod rules;
mod snapshot;

#[cfg(feature = "test-support")]
pub mod testing;

pub use abbreviation::Abbreviation;
pub use catalog::{Catalog, Client, Counters, DecimalSeparator, Project, Settings, Task};
pub use command::{Command, TaskChoice};
pub use ctx::Ctx;
pub use entries::{Combo, Entry, TaskTotal};
pub use error::{DomainError, InvariantViolation, ItemRef, NameProblem, SettingProblem};
pub use ids::{ClientId, EntryId, ProjectId, TaskId};
pub use instant::Instant;
pub use invariants::{EntryCheck, check_catalog};
pub use localtime::{to_instant, to_local};
pub use name::Name;
pub use note::Note;
pub use rounding::{RoundingDirection, RoundingLevel, RoundingRule, RoundingUnit};
pub use snapshot::Snapshot;
