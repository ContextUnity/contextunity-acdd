//! Graph hygiene checks: import cycles, dead tails, and the diff-scoped integrity rules.

pub(crate) mod baseline_source;
pub(crate) mod cycles;
pub(crate) mod dead_tails;
pub(crate) mod error_handling;
pub(crate) mod integrity_rules;
pub(crate) mod parallel_helpers;
pub(crate) mod production_paths;
pub(crate) mod revision_scopes;
pub(crate) mod stub_and_equality;
pub(crate) mod test_strength;
pub(crate) mod unresolved_imports;
pub(crate) mod unused_public_api;
