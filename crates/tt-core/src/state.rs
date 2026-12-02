use serde::{Deserialize, Serialize};

use crate::{Catalog, Counters, Entries};

/// The whole world, held in memory and loaded at startup (spec §2). Only `evolve` changes it.
/// Goes with the Decider (changes/2026-12-02-simplify-core, plan step 5).
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct State {
    pub(crate) catalog: Catalog,
    pub(crate) counters: Counters,
    pub(crate) entries: Entries,
}

impl State {
    /// Builds a state from loaded parts. Run [`State::check_invariants`] on the result.
    pub fn from_parts(catalog: Catalog, counters: Counters, entries: Entries) -> Self {
        Self {
            catalog,
            counters,
            entries,
        }
    }

    pub fn catalog(&self) -> &Catalog {
        &self.catalog
    }

    pub fn counters(&self) -> Counters {
        self.counters
    }

    pub fn entries(&self) -> &Entries {
        &self.entries
    }
}
