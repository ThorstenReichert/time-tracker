//! The business rules of the commands, as pure functions over values the caller looked up
//! (changes/2026-12-02-simplify-core, spec §2 "Rule placement"). They return what to write or
//! a `DomainError`; they never assign IDs and never write.

pub mod catalog;
pub mod tracking;

pub(crate) use catalog::validate_settings;
pub use catalog::{Naming, Typed};
pub use tracking::{ComboTask, ResolvedCombo, StopOrDiscard};
