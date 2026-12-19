//! Graph hygiene checks: import cycles, dead tails, and weakened test assertions.

mod assertion_stats;
pub(in crate::db::lint) mod baseline_source;
pub(super) mod cycles;
pub(in crate::db::lint) mod dead_tails;
pub(in crate::db::lint) mod parallel_helpers;
pub(in crate::db::lint) mod unresolved_imports;
pub(in crate::db::lint) mod unused_public_api;
pub(super) mod weakened_assertions;
mod weakened_helpers;
