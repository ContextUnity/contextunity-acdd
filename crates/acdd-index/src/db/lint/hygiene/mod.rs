//! Graph hygiene checks: import cycles, dead tails, and weakened test assertions.

pub(in crate::db::lint) mod baseline_source;
pub(super) mod cycles;
pub(in crate::db::lint) mod dead_tails;
pub(in crate::db::lint) mod unused_public_api;
pub(super) mod weakened_assertions;
