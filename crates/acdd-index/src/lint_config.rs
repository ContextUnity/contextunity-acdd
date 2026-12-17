//! Caller lint configuration type shared by governance-aware queries.

/// Caller lint configuration threaded into governance-aware queries: the `acdd_lint` configuration when the `lint`
/// feature is compiled, otherwise an empty stand-in so non-lint signatures stay uniform and governance-free.
#[cfg(feature = "lint")]
pub type LintConfig = acdd_lint::ArchitectureConfig;
/// Caller lint configuration stand-in of a binary built without the `lint` feature: carries no governance.
#[cfg(not(feature = "lint"))]
#[derive(Debug, Clone, Default)]
pub struct LintConfig;
