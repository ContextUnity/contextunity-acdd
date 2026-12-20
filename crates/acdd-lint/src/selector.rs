//! Language-agnostic lint selector: schema, matching of paths, and validation.

use acdd_core::contracts::facts::{
    EntrypointCategory, NodeDetailKey, NodeKind, TestRole, Visibility,
};
use acdd_core::errors::{AcddError, ErrorCode};
use acdd_core::path_policy::{glob_matches, is_valid_scope_glob, normalize_rel_path};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};

/// Persisted type-fact patterns keyed by fact slot (`field`, `parameter`, `return_type`).
/// Unknown keys fail closed at deserialize time listing the valid keys.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct TypePatterns {
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub field: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub parameter: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub return_type: Vec<String>,
    /// Container type names whose generic arguments are skipped when matching scalar patterns
    /// (e.g. lookup maps whose keys/values should not trigger scalar ID checks).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub skip_containers: Vec<String>,
}

impl TypePatterns {
    /// Return `true` when no type patterns are configured in any slot.
    pub fn is_empty(&self) -> bool {
        self.field.is_empty() && self.parameter.is_empty() && self.return_type.is_empty()
    }

    /// Validate that no pattern string is empty.
    pub fn validate(&self, ctx: &str) -> Result<(), AcddError> {
        validate_non_empty_strings(&self.field, &format!("{ctx}.field"))?;
        validate_non_empty_strings(&self.parameter, &format!("{ctx}.parameter"))?;
        validate_non_empty_strings(&self.return_type, &format!("{ctx}.return_type"))?;
        validate_non_empty_strings(&self.skip_containers, &format!("{ctx}.skip_containers"))?;
        Ok(())
    }

    /// Match a single `pattern` against a rendered `type_text` on identifier-segment boundaries (or glob when `*`/`?` is present).
    pub fn matches_text(pattern: &str, type_text: &str) -> bool {
        let pat = pattern.trim();
        let ty = type_text.trim();
        if pat.is_empty() || ty.is_empty() {
            return false;
        }
        if pat == ty {
            return true;
        }
        if pat.contains('*') || pat.contains('?') {
            return glob_matches(pat, ty);
        }
        if pat.contains("::") || pat.contains('.') {
            return ty.match_indices(pat).any(|(start, _)| {
                let end = start + pat.len();
                let before_ok = ty[..start]
                    .chars()
                    .next_back()
                    .is_none_or(|c| !(c.is_alphanumeric() || c == '_'));
                let after_ok = ty[end..]
                    .chars()
                    .next()
                    .is_none_or(|c| !(c.is_alphanumeric() || c == '_'));
                before_ok && after_ok
            });
        }
        ty.split(|c: char| !(c.is_alphanumeric() || c == '_'))
            .any(|seg| seg == pat)
    }
}

/// Language-agnostic selector matching zones, path globs, symbols, external prefixes, decorators, or languages.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ZoneSelector {
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub zones: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub paths: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub exclude_paths: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub symbols: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub external_symbols: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub decorators: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub languages: Vec<String>,
    /// Node kinds; typed, so an unknown name fails closed listing the valid kinds.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub node_kinds: Vec<NodeKind>,
    /// Exported or not exported; an absent extractor flag resolves through the language default.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub visibility: Vec<Visibility>,
    /// Test roles; nodes whose language emits no role never match.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub test_roles: Vec<TestRole>,
    /// Effective entrypoint categories; nodes that are not entrypoints never match.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub entrypoint_categories: Vec<EntrypointCategory>,
    /// Persisted details keys; a node matches when it carries any listed key. Unknown keys fail closed.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub details_keys: Vec<NodeDetailKey>,
    /// Type-pattern predicates over persisted `field`, `parameter`, and `return_type` facts.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub type_patterns: Option<TypePatterns>,
}

impl ZoneSelector {
    /// Return `true` when no positive selector criteria are configured.
    pub fn is_empty(&self) -> bool {
        self.zones.is_empty()
            && self.paths.is_empty()
            && self.symbols.is_empty()
            && self.external_symbols.is_empty()
            && self.decorators.is_empty()
            && self.languages.is_empty()
            && !self.has_node_fact_predicates()
    }

    /// Return `true` when matching needs the node itself: symbols, decorators, or node-fact predicates.
    pub fn has_node_scope(&self) -> bool {
        !self.symbols.is_empty() || !self.decorators.is_empty() || self.has_node_fact_predicates()
    }

    /// Return `true` when the selector constrains node kind, visibility, test role, entrypoint category, details key, or type patterns.
    pub fn has_node_fact_predicates(&self) -> bool {
        !(self.node_kinds.is_empty()
            && self.visibility.is_empty()
            && self.test_roles.is_empty()
            && self.entrypoint_categories.is_empty()
            && self.details_keys.is_empty()
            && self
                .type_patterns
                .as_ref()
                .is_none_or(TypePatterns::is_empty))
    }

    /// Return `true` when every configured node-fact predicate lists the node's fact.
    pub fn matches_node_facts(
        &self,
        kind: &str,
        visibility: Visibility,
        test_role: Option<TestRole>,
        entrypoint: Option<EntrypointCategory>,
        details_keys: &[NodeDetailKey],
    ) -> bool {
        (self.node_kinds.is_empty() || self.node_kinds.iter().any(|k| k.as_str() == kind))
            && (self.visibility.is_empty() || self.visibility.contains(&visibility))
            && (self.test_roles.is_empty()
                || test_role.is_some_and(|r| self.test_roles.contains(&r)))
            && (self.entrypoint_categories.is_empty()
                || entrypoint.is_some_and(|c| self.entrypoint_categories.contains(&c)))
            && (self.details_keys.is_empty()
                || self.details_keys.iter().any(|k| details_keys.contains(k)))
    }

    /// Return `true` when this selector constrains files via `zones` or `paths`.
    pub fn has_path_scope(&self) -> bool {
        !self.zones.is_empty() || !self.paths.is_empty()
    }

    /// Return `true` when `rel_path` is invalid or matches any glob in `exclude_paths`.
    pub fn is_excluded(&self, rel_path: &str) -> bool {
        let Some(norm) = normalize_rel_path(rel_path) else {
            return true;
        };
        self.exclude_paths
            .iter()
            .any(|pat| glob_matches(pat, &norm))
    }

    /// Return `true` when `rel_path` matches a `paths` or referenced `zones` glob and is not excluded.
    pub fn matches_path(&self, rel_path: &str, zones: &BTreeMap<String, Vec<String>>) -> bool {
        let Some(norm) = normalize_rel_path(rel_path) else {
            return false;
        };
        if self
            .exclude_paths
            .iter()
            .any(|pat| glob_matches(pat, &norm))
        {
            return false;
        }
        if self.paths.iter().any(|pat| glob_matches(pat, &norm)) {
            return true;
        }
        self.zones.iter().any(|zone_name| {
            zones
                .get(zone_name)
                .is_some_and(|globs| globs.iter().any(|pat| glob_matches(pat, &norm)))
        })
    }

    /// Validate all selector fields, glob syntax, and optional zone references against `known_zones`.
    pub fn validate(
        &self,
        known_zones: Option<&BTreeSet<String>>,
        ctx: &str,
    ) -> Result<(), AcddError> {
        if self.is_empty() {
            return Err(AcddError::new(
                ErrorCode::WorkflowSchemaInvalid,
                format!("{ctx} selector must not be empty"),
            ));
        }
        validate_zone_refs(&self.zones, known_zones, &format!("{ctx}.zones"))?;
        validate_scope_globs(&self.paths, &format!("{ctx}.paths"))?;
        validate_scope_globs(&self.exclude_paths, &format!("{ctx}.exclude_paths"))?;
        validate_non_empty_strings(&self.symbols, &format!("{ctx}.symbols"))?;
        validate_non_empty_strings(&self.external_symbols, &format!("{ctx}.external_symbols"))?;
        validate_non_empty_strings(&self.decorators, &format!("{ctx}.decorators"))?;
        validate_non_empty_strings(&self.languages, &format!("{ctx}.languages"))?;
        if let Some(tp) = &self.type_patterns {
            tp.validate(&format!("{ctx}.type_patterns"))?;
        }
        Ok(())
    }
}

pub(super) fn validate_non_empty_strings(items: &[String], ctx: &str) -> Result<(), AcddError> {
    for item in items {
        if item.trim().is_empty() {
            return Err(AcddError::new(
                ErrorCode::WorkflowSchemaInvalid,
                format!("{ctx} entries must not be empty"),
            ));
        }
    }
    Ok(())
}

pub(super) fn validate_scope_globs(globs: &[String], ctx: &str) -> Result<(), AcddError> {
    for glob in globs {
        if !is_valid_scope_glob(glob) {
            return Err(AcddError::new(
                ErrorCode::WorkflowSchemaInvalid,
                format!("{ctx} contains invalid workspace-relative glob '{glob}'"),
            ));
        }
    }
    Ok(())
}

pub(super) fn validate_zone_refs(
    zones: &[String],
    known_zones: Option<&BTreeSet<String>>,
    ctx: &str,
) -> Result<(), AcddError> {
    for zone in zones {
        if zone.trim().is_empty() {
            return Err(AcddError::new(
                ErrorCode::WorkflowSchemaInvalid,
                format!("{ctx} entries must not be empty"),
            ));
        }
        if known_zones.is_some_and(|known| !known.contains(zone)) {
            return Err(AcddError::new(
                ErrorCode::WorkflowSchemaInvalid,
                format!("{ctx} references unknown zone '{zone}'"),
            ));
        }
    }
    Ok(())
}
