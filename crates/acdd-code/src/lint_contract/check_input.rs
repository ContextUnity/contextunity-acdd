//! Input schema of the `lint.lint` gate check (delegates to canonical `acdd_core` owner).

#[cfg(any(test, feature = "test-support"))]
use acdd_core::contracts::schema::SchemaDef;

/// Canonical `SchemaDef` for the `lint.lint` gate check input parameters.
#[cfg(any(test, feature = "test-support"))]
pub fn lint_check_input_schema() -> SchemaDef {
    acdd_core::ports::lint_check_input_schema()
}
