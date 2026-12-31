//! Request, report, and skipped-rule DTOs shared across the lint engine and runner cache.

use super::LintViolation;
use crate::lint_contract::{ArchitectureConfig, LintCategory, LintSeverity, ScoreAxisId};
use acdd_core::contracts::ids::RuleId;
use acdd_core::response::QueryOptions;
use anyhow::Result;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::path::Path;

/// Request parameters for [`crate::spectrum::lint::run_lint_with_diff`].
pub struct LintRequest<'a> {
    pub target: Option<&'a str>,
    pub paths: Option<&'a [String]>,
    pub categories: Option<&'a [LintCategory]>,
    pub rule_ids: Option<&'a [String]>,
    pub minimum_severity: Option<LintSeverity>,
    pub architecture: Option<&'a ArchitectureConfig>,
    pub workspace_root: Option<&'a Path>,
    pub page: &'a QueryOptions,
}

/// Typed, generation-stamped lint result evaluated once and paged by [`LintReport::page`].
///
/// Violations are scoped, filtered, and sorted but not yet allow-filtered, so the allow baseline
/// stays live per page and `--write-allow` can list every finding.
#[derive(Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct LintReport {
    pub(crate) categories: Vec<LintCategory>,
    pub(crate) rules_evaluated: usize,
    /// Score axes of the repository rules actively evaluated in this run (excludes disabled rules).
    #[serde(default)]
    pub(crate) evaluated_axes: Vec<ScoreAxisId>,
    pub(crate) violations: Vec<LintViolation>,
    pub(crate) reuse_hints: Vec<String>,
    /// Enabled diff-scoped rules that could not compare against a baseline revision, with why.
    #[serde(default)]
    pub(crate) skipped_rules: Vec<SkippedRule>,
    /// Rules that ran but encountered undetermined sites (partial coverage), with why.
    #[serde(default)]
    pub(crate) partial_rules: Vec<SkippedRule>,
    pub(crate) generation: String,
}

/// A diff-scoped rule that did not run, and why.
#[derive(Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct SkippedRule {
    pub(crate) rule_id: RuleId,
    pub(crate) reason: String,
}

impl LintReport {
    /// Every violation as its serialized JSON object, before the allow baseline applies.
    pub fn violations_json(&self) -> Result<Vec<Value>> {
        Ok(self
            .violations
            .iter()
            .map(serde_json::to_value)
            .collect::<std::result::Result<_, _>>()?)
    }

    pub(crate) fn categories_cover(&self, requested: &[LintCategory]) -> bool {
        requested.iter().all(|cat| self.categories.contains(cat))
    }
}
