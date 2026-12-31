//! Docs-subsystem gating of the lint `docs` category shared by the CLI, MCP, and gate check.

use acdd_code::lint_contract::LintCategory;
use acdd_core::errors::{AcddError, ErrorCode};
use acdd_core::subsystems::{SubsystemId, SubsystemRegistry};
use anyhow::Result;
use serde_json::{json, Value};

/// Requested lint categories with `docs` removed when the `docs` subsystem is disabled.
pub(crate) struct GatedCategories {
    /// Categories to evaluate (`None` keeps the engine default).
    pub(crate) categories: Option<Vec<LintCategory>>,
    /// Whether the documentation category was dropped and must be reported as skipped.
    pub(crate) docs_skipped: bool,
}

impl GatedCategories {
    /// Resolve `requested` against the enabled subsystems; fail closed when only `docs` was requested.
    pub(crate) fn resolve(
        modules: &SubsystemRegistry,
        requested: Option<&[LintCategory]>,
    ) -> Result<Self> {
        let requested = requested.filter(|cats| !cats.is_empty());
        let docs_enabled = modules.is_subsystem_enabled(SubsystemId::Docs);
        let (categories, docs_skipped) = LintCategory::gate_docs(requested, docs_enabled);
        if categories.as_ref().is_some_and(Vec::is_empty) {
            return Err(AcddError::new(
                ErrorCode::FeatureDisabled,
                "FEATURE_DISABLED: lint category 'docs' requires enabled 'docs' subsystem",
            )
            .into());
        }
        Ok(Self {
            categories,
            docs_skipped,
        })
    }

    /// Record the skipped documentation category on a lint report or rule catalog.
    pub(crate) fn annotate(&self, report: &mut Value) {
        if self.docs_skipped {
            report["skipped_categories"] = json!([{
                "category": LintCategory::Docs.as_str(),
                "reason": "FEATURE_DISABLED: subsystem 'docs' is disabled",
            }]);
        }
    }
}
