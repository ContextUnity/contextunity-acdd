//! Rule example fixture contracts evaluated in memory by `acdd lint eval`.

use acdd_core::errors::{AcddError, ErrorCode};
use acdd_core::path_policy::normalize_rel_path;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use std::collections::BTreeSet;

/// Single virtual file inside a [`RuleExampleFixture`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct RuleExampleFile {
    pub path: String,
    pub code: String,
}

/// Expected fail/pass/skip fixture for evaluating an [`super::ArchRuleSpec`] in memory.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct RuleExampleFixture {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub path: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub code: Option<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub files: Vec<RuleExampleFile>,
    /// Optional in-memory baseline revision of the fixture files used by ratchet rules such as `syntax.cognitive_complexity_exceeded`.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub baseline_files: Vec<RuleExampleFile>,
}

impl RuleExampleFixture {
    /// Resolve either single-file (`path` + `code`) or multi-file (`files`) fixture entries.
    pub fn resolved_files(&self) -> Vec<(&str, &str)> {
        if let (Some(path), Some(code)) = (self.path.as_deref(), self.code.as_deref()) {
            vec![(path, code)]
        } else {
            self.files
                .iter()
                .map(|f| (f.path.as_str(), f.code.as_str()))
                .collect()
        }
    }

    fn validate(&self, ctx: &str) -> Result<(), AcddError> {
        if self.name.as_deref().is_some_and(|n| n.trim().is_empty()) {
            return Err(AcddError::new(
                ErrorCode::WorkflowSchemaInvalid,
                format!("{ctx}.name must not be empty"),
            ));
        }
        let has_single = self.path.is_some() || self.code.is_some();
        let has_multi = !self.files.is_empty();
        if has_single && has_multi {
            return Err(AcddError::new(
                ErrorCode::WorkflowSchemaInvalid,
                format!("{ctx} must specify either (path, code) or files, not both"),
            ));
        }
        if !has_single && !has_multi {
            return Err(AcddError::new(
                ErrorCode::WorkflowSchemaInvalid,
                format!("{ctx} must specify (path, code) or non-empty files"),
            ));
        }
        if has_single && (self.path.is_none() || self.code.is_none()) {
            return Err(AcddError::new(
                ErrorCode::WorkflowSchemaInvalid,
                format!("{ctx} must specify both 'path' and 'code'"),
            ));
        }
        validate_file_list(ctx, self.resolved_files())?;
        let baseline = self
            .baseline_files
            .iter()
            .map(|f| (f.path.as_str(), f.code.as_str()));
        validate_file_list(&format!("{ctx}.baseline_files"), baseline.collect())
    }
}

fn validate_file_list(ctx: &str, files: Vec<(&str, &str)>) -> Result<(), AcddError> {
    let mut seen = BTreeSet::new();
    for (idx, (raw_path, code)) in files.into_iter().enumerate() {
        let Some(norm) = normalize_rel_path(raw_path) else {
            return Err(AcddError::new(
                ErrorCode::WorkflowSchemaInvalid,
                format!("{ctx} file[{idx}] has invalid workspace-relative path '{raw_path}'"),
            ));
        };
        if code.trim().is_empty() {
            return Err(AcddError::new(
                ErrorCode::WorkflowSchemaInvalid,
                format!("{ctx} file[{idx}] ('{norm}') code must not be empty"),
            ));
        }
        if !seen.insert(norm.clone()) {
            return Err(AcddError::new(
                ErrorCode::WorkflowSchemaInvalid,
                format!("{ctx} contains duplicate file path '{norm}'"),
            ));
        }
    }
    Ok(())
}

/// Per-rule fail/pass/skip example fixtures evaluated by `acdd lint eval`.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct RuleExamples {
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub fail: Vec<RuleExampleFixture>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub pass: Vec<RuleExampleFixture>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub skip: Vec<RuleExampleFixture>,
}

impl RuleExamples {
    /// Return `true` when no `fail`, `pass`, or `skip` fixtures are configured.
    pub fn is_empty(&self) -> bool {
        self.fail.is_empty() && self.pass.is_empty() && self.skip.is_empty()
    }

    pub(super) fn validate(&self, ctx: &str) -> Result<(), AcddError> {
        if self.is_empty() {
            return Err(AcddError::new(
                ErrorCode::WorkflowSchemaInvalid,
                format!("{ctx} must contain at least one fail, pass, or skip fixture"),
            ));
        }
        for (bucket, list) in [
            ("fail", &self.fail),
            ("pass", &self.pass),
            ("skip", &self.skip),
        ] {
            for (idx, fixture) in list.iter().enumerate() {
                fixture.validate(&format!("{ctx}.{bucket}[{idx}]"))?;
            }
        }
        Ok(())
    }
}
