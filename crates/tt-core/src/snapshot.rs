use serde::{Deserialize, Serialize};

use crate::{Catalog, Entry};

/// Everything stored, as plain values: the catalog and all entries in start order (spec
/// R34). For tests, the random command generator and the tt-cli `state` command; the app
/// itself never holds it.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Snapshot {
    pub catalog: Catalog,
    pub entries: Vec<Entry>,
}
