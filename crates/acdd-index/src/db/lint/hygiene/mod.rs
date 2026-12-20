//! Graph hygiene checks: import cycles, dead tails, and the diff-scoped integrity rules.

pub(in crate::db::lint) mod baseline_source;
pub(super) mod cycles;
pub(in crate::db::lint) mod dead_tails;
pub(in crate::db::lint) mod error_handling;
pub(in crate::db::lint) mod integrity_rules;
pub(in crate::db::lint) mod parallel_helpers;
pub(in crate::db::lint) mod production_paths;
pub(in crate::db::lint) mod revision_scopes;
pub(in crate::db::lint) mod stub_and_equality;
pub(in crate::db::lint) mod test_strength;
pub(in crate::db::lint) mod unresolved_imports;
pub(in crate::db::lint) mod unused_public_api;
