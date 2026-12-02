//! The invariant check over the stored data (spec R32): the catalog against its counters,
//! then every entry in start order, one row at a time, so the check never holds all entries.

use tt_core::{EntryCheck, InvariantViolation, check_catalog};
use tt_store::{Db, StoreError};

/// Why the stored data didn't pass the check.
#[derive(Debug)]
pub(crate) enum CheckError {
    /// The data couldn't be read.
    Store(StoreError),
    /// The data breaks an invariant.
    Invalid(InvariantViolation),
}

impl std::fmt::Display for CheckError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            CheckError::Store(e) => write!(f, "{e}"),
            CheckError::Invalid(v) => write!(f, "{v}"),
        }
    }
}

impl From<StoreError> for CheckError {
    fn from(e: StoreError) -> Self {
        CheckError::Store(e)
    }
}

pub(crate) fn check_stored(db: &Db<'_>) -> Result<(), CheckError> {
    let catalog = db.catalog()?;
    let counters = db.counters()?;
    check_catalog(&catalog, &counters).map_err(CheckError::Invalid)?;
    let mut check = EntryCheck::new(&catalog, &counters);
    db.for_each_entry_by_start(|entry| check.next(&entry).map_err(CheckError::Invalid))
}
