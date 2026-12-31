//! Loaded lint configuration merged from `.acdd/lint/*.yaml`, and its structural validation.

use crate::lint_contract::positions::RuleSource;
use crate::lint_contract::rule::ArchRuleSpec;
use crate::lint_contract::selector::validate_scope_globs;
use crate::lint_contract::settings::RuleSettings;
use acdd_core::errors::{AcddError, ErrorCode};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};

/// Loaded lint configuration merged from `.acdd/lint/*.yaml` (configured via `lint_dirs:`).
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ArchitectureConfig {
    /// Named architectural zones mapped to workspace-relative path globs.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub zones: BTreeMap<String, Vec<String>>,
    /// Static architectural rules declared in `.acdd/lint/*.yaml`.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub rules: Vec<ArchRuleSpec>,
    /// Built-in rule overrides from `settings:` keyed by built-in rule id.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub settings: RuleSettings,
    /// Declaring file and line of each repository rule, keyed by rule id.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub rule_sources: BTreeMap<String, RuleSource>,
    /// Declaring file and line of each zone, keyed by zone name.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub zone_sources: BTreeMap<String, RuleSource>,
}

impl ArchitectureConfig {
    /// Return `true` when no zones, rules, or settings overrides are configured.
    pub fn is_empty(&self) -> bool {
        self.zones.is_empty() && self.rules.is_empty() && self.settings.is_empty()
    }

    /// Return the deterministic set of declared zone names.
    pub fn zone_names(&self) -> BTreeSet<String> {
        self.zones.keys().cloned().collect()
    }

    /// Validate all declared zones, glob patterns, settings overrides, rule ID uniqueness, and zone references.
    pub fn validate(&self) -> Result<(), AcddError> {
        self.settings.validate()?;
        for (zone_name, globs) in &self.zones {
            if zone_name.trim().is_empty() {
                return Err(AcddError::new(
                    ErrorCode::WorkflowSchemaInvalid,
                    "architecture.zones name must not be empty",
                ));
            }
            if globs.is_empty() {
                return Err(AcddError::new(
                    ErrorCode::WorkflowSchemaInvalid,
                    format!(
                        "architecture.zones.{zone_name} must contain at least one glob pattern"
                    ),
                ));
            }
            validate_scope_globs(globs, &format!("architecture.zones.{zone_name}"))?;
        }
        let known_zones = self.zone_names();
        self.settings.validate_zones(&known_zones)?;
        let mut seen_ids = BTreeSet::new();
        for rule in &self.rules {
            if !seen_ids.insert(rule.id.as_str()) {
                return Err(AcddError::new(
                    ErrorCode::WorkflowSchemaInvalid,
                    format!("duplicate architecture.rules id '{}'", rule.id),
                ));
            }
            rule.validate(Some(&known_zones))?;
        }
        Ok(())
    }
}

/// Split an external symbol into non-empty segments on `::`, `.`, `/`, `\`, and `:` boundaries.
pub fn normalize_external_symbol_segments(symbol: &str) -> Vec<&str> {
    symbol
        .trim()
        .split([':', '.', '/', '\\'])
        .filter(|seg| !seg.is_empty())
        .collect()
}

/// Return `true` when `symbol` matches `prefix` on normalized `::`, `.`, `/`, `\`, and `:` segment boundaries.
pub fn external_symbol_matches_prefix(symbol: &str, prefix: &str) -> bool {
    let pre = normalize_external_symbol_segments(prefix);
    if pre.is_empty() {
        return false;
    }
    let sym = normalize_external_symbol_segments(symbol);
    sym.len() >= pre.len() && sym[..pre.len()] == pre[..]
}
