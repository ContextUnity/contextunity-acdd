//! Architectural rule primitives and the executable rule specification of `.acdd/lint` and `acdd-rule` entries.

use crate::lint_contract::ast_pattern::AstPatternSpec;
use crate::lint_contract::closed_enums::LintSeverity;
use crate::lint_contract::rule_examples::RuleExamples;
use crate::lint_contract::selector::{
    validate_non_empty_strings, validate_scope_globs, validate_zone_refs, ZoneSelector,
};
use crate::lint_contract::settings::{CommonSettings, RuleDecl};
use acdd_core::contracts::facts::{EdgeConfidence, EdgeKind};
use acdd_core::errors::{AcddError, ErrorCode};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use std::collections::BTreeSet;
use std::fmt;
use std::str::FromStr;

closed_lint_enum! {
    /// Closed set of language-agnostic architectural rule primitives.
    pub enum ArchRuleKind {
        ForbidDependency => "forbid_dependency",
        AllowOnlyDependencies => "allow_only_dependencies",
        SingleOwner => "single_owner",
        TableSingleWriter => "table_single_writer",
        ForbidCycles => "forbid_cycles",
        BoundaryEntry => "boundary_entry",
        MustImplement => "must_implement",
        TypeContract => "type_contract",
        DocIntegrity => "doc_integrity",
        AstPattern => "ast_pattern",
        Builtin => "builtin",
    }
}

/// Executable architectural rule specification parsed from `.acdd/lint/*.yaml` or fenced `acdd-rule` blocks.
///
/// The entry stays flat: `enabled`, `severity`, and `invariant` decode into [`CommonSettings`] through
/// the same decoder as built-in `settings:` entries; every other key is rejected unless declared here.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(remote = "Self", deny_unknown_fields)]
#[schemars(rename = "ArchRuleSpec")]
pub struct ArchRuleSpec {
    pub id: String,
    #[serde(flatten, skip_deserializing)]
    pub common: CommonSettings,
    pub kind: ArchRuleKind,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub from: Option<ZoneSelector>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub to: Option<ZoneSelector>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub owner_paths: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub entrypoints: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub zones: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub depth: Option<usize>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub edge_kinds: Vec<EdgeKind>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub confidences: Vec<EdgeConfidence>,
    /// Optional loop-site predicate for call edges (`true`: inside loop body, `false`: outside loop body).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub in_loop: Option<bool>,
    /// Require nominal-type consistency across same-named parameters in matching callables (`type_contract`).
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub consistent_param_types: bool,
    /// External symbol prefixes that remain forbidden for `from` even though `allow_only_dependencies`
    /// admits the `to` zones (`allow_only_dependencies` only).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub forbid_external_symbols: Vec<String>,
    #[serde(default)]
    pub include_tests: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ast_pattern: Option<AstPatternSpec>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub message: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub fix: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub examples: Option<RuleExamples>,
}

impl Serialize for ArchRuleSpec {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        Self::serialize(self, serializer)
    }
}

impl<'de> Deserialize<'de> for ArchRuleSpec {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let (common, spec) = CommonSettings::decode_entry(deserializer, Self::deserialize)?;
        Ok(Self { common, ..spec })
    }
}

impl ArchRuleSpec {
    /// Invariant this rule names: its trimmed explicit `invariant`, else its id when it is an `INV-*` id.
    pub fn invariant(&self) -> Option<&str> {
        self.common
            .invariant
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .or_else(|| self.id.starts_with("INV-").then_some(self.id.as_str()))
    }

    /// Invariant this rule enforces: the single derivation shared by lint and docs (none when disabled).
    pub fn enforced_invariant(&self) -> Option<&str> {
        self.enabled().then(|| self.invariant()).flatten()
    }

    /// Resolved `enabled` (repository rules are enabled unless the entry disables them).
    pub fn enabled(&self) -> bool {
        self.common.enabled.unwrap_or(true)
    }

    /// Resolved `severity` (repository rules default to an error).
    pub fn severity(&self) -> LintSeverity {
        self.common.severity.unwrap_or_default()
    }

    /// Validate rule fields, selector non-emptiness, glob syntax, and optional zone references.
    pub fn validate(&self, known_zones: Option<&BTreeSet<String>>) -> Result<(), AcddError> {
        RuleDecl::validate_repository_rule_id(&self.id)?;
        let rule_ctx = format!("rule '{}'", self.id);
        self.common.validate(&rule_ctx)?;
        for (field, opt) in [("message", &self.message), ("fix", &self.fix)] {
            if opt.as_deref().is_some_and(|v| v.trim().is_empty()) {
                return Err(AcddError::new(
                    ErrorCode::WorkflowSchemaInvalid,
                    format!("{rule_ctx}.{field} must not be empty when specified"),
                ));
            }
        }
        if let Some(examples) = &self.examples {
            examples.validate(&format!("{rule_ctx}.examples"))?;
        }
        if let Some(from) = &self.from {
            from.validate(known_zones, &format!("{rule_ctx}.from"))?;
        }
        if let Some(to) = &self.to {
            to.validate(known_zones, &format!("{rule_ctx}.to"))?;
        }
        validate_scope_globs(&self.owner_paths, &format!("{rule_ctx}.owner_paths"))?;
        validate_scope_globs(&self.entrypoints, &format!("{rule_ctx}.entrypoints"))?;
        validate_zone_refs(&self.zones, known_zones, &format!("{rule_ctx}.zones"))?;
        if self.depth == Some(0) {
            return Err(AcddError::new(
                ErrorCode::WorkflowSchemaInvalid,
                format!("{rule_ctx}.depth must be at least 1"),
            ));
        }
        self.validate_kind_fields(&rule_ctx)
    }

    fn validate_kind_fields(&self, rule_ctx: &str) -> Result<(), AcddError> {
        if !self.forbid_external_symbols.is_empty() {
            if self.kind != ArchRuleKind::AllowOnlyDependencies {
                return Err(AcddError::new(
                    ErrorCode::WorkflowSchemaInvalid,
                    format!("{rule_ctx}.forbid_external_symbols is only valid on allow_only_dependencies"),
                ));
            }
            validate_non_empty_strings(
                &self.forbid_external_symbols,
                &format!("{rule_ctx}.forbid_external_symbols"),
            )?;
        }
        match self.kind {
            ArchRuleKind::ForbidDependency
            | ArchRuleKind::AllowOnlyDependencies
            | ArchRuleKind::MustImplement => {
                if self.from.is_none() || self.to.is_none() {
                    return Err(AcddError::new(
                        ErrorCode::WorkflowSchemaInvalid,
                        format!(
                            "{rule_ctx} ({}) requires both 'from' and 'to' selectors",
                            self.kind
                        ),
                    ));
                }
            }
            ArchRuleKind::SingleOwner | ArchRuleKind::TableSingleWriter => {
                if self.owner_paths.is_empty() || self.to.is_none() {
                    return Err(AcddError::new(
                        ErrorCode::WorkflowSchemaInvalid,
                        format!(
                            "{rule_ctx} ({}) requires non-empty 'owner_paths' and 'to' selector",
                            self.kind
                        ),
                    ));
                }
            }
            ArchRuleKind::TypeContract => {
                let has_tp = self
                    .from
                    .as_ref()
                    .and_then(|f| f.type_patterns.as_ref())
                    .is_some_and(|tp| !tp.is_empty());
                if self.from.is_none() || (!has_tp && !self.consistent_param_types) {
                    return Err(AcddError::new(
                        ErrorCode::WorkflowSchemaInvalid,
                        format!(
                            "{rule_ctx} (type_contract) requires 'from' selector with non-empty 'type_patterns' or 'consistent_param_types: true'"
                        ),
                    ));
                }
            }
            ArchRuleKind::BoundaryEntry => {
                if self.to.is_none() || self.entrypoints.is_empty() {
                    return Err(AcddError::new(ErrorCode::WorkflowSchemaInvalid, format!("{rule_ctx} (boundary_entry) requires 'to' selector and non-empty 'entrypoints'")));
                }
            }
            ArchRuleKind::AstPattern => {
                let (Some(_), Some(pattern)) = (&self.from, &self.ast_pattern) else {
                    return Err(AcddError::new(ErrorCode::WorkflowSchemaInvalid, format!("{rule_ctx} (ast_pattern) requires 'from' selector and non-empty 'ast_pattern'")));
                };
                pattern.validate(&format!("{rule_ctx}.ast_pattern"))?;
            }
            ArchRuleKind::ForbidCycles | ArchRuleKind::DocIntegrity | ArchRuleKind::Builtin => {}
        }
        Ok(())
    }
}
