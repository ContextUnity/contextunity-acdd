//! Standalone `.acdd/lint/*.yaml` parsing, per-file validation, and cross-file merging into one `ArchitectureConfig`.

use crate::lint_contract::architecture::ArchitectureConfig;
use crate::lint_contract::positions::{rule_entry_lines, zone_key_lines, RuleLayout, RuleSource};
use crate::lint_contract::rule::ArchRuleSpec;
use crate::lint_contract::settings::{
    parse_settings, removed_key_hint, BuiltinRuleId, RuleOverride, RuleSettings,
};
use acdd_core::config::versions::{SchemaVersionRegistry, SchemaVersionSkew};
use acdd_core::errors::{AcddError, ErrorCode};
use serde::Deserialize;
use serde_yaml::{Mapping, Value};
use std::collections::{BTreeMap, BTreeSet};

#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
struct LintFileConfig {
    #[serde(default)]
    version: Option<u32>,
    #[serde(default)]
    zones: BTreeMap<String, Vec<String>>,
    #[serde(default)]
    rules: Vec<ArchRuleSpec>,
    #[serde(default)]
    settings: BTreeMap<String, Mapping>,
}

struct ParsedLintFile {
    zones: BTreeMap<String, Vec<String>>,
    rules: Vec<ArchRuleSpec>,
    settings: BTreeMap<BuiltinRuleId, RuleOverride>,
}

/// Parse one lint file; removed legacy keys fail closed with their `settings:` migration hint.
fn parse_lint_file(rel_path: &str, yaml: &str) -> Result<ParsedLintFile, AcddError> {
    let mut value: Value = serde_yaml::from_str(yaml).map_err(|err| {
        AcddError::new(
            ErrorCode::WorkflowSchemaInvalid,
            format!("invalid lint file '{rel_path}': {err}"),
        )
    })?;
    if value.is_null() {
        value = Value::Mapping(Mapping::new());
    }
    for key in value
        .as_mapping()
        .into_iter()
        .flat_map(Mapping::keys)
        .filter_map(Value::as_str)
    {
        if let Some(hint) = removed_key_hint(key) {
            return Err(AcddError::new(
                ErrorCode::WorkflowSchemaInvalid,
                format!("lint file '{rel_path}': top-level '{key}' was removed; {hint}"),
            ));
        }
    }
    let raw: LintFileConfig = serde_yaml::from_value(value).map_err(|err| {
        AcddError::new(
            ErrorCode::WorkflowSchemaInvalid,
            format!("invalid lint file '{rel_path}': {err}"),
        )
    })?;
    if let Some(version) = raw.version {
        if version != SchemaVersionRegistry::LINT_ALLOW_SCHEMA_VERSION {
            return Err(SchemaVersionSkew {
                artifact: "lint_file_version",
                found: version.to_string(),
                expected: "1",
            }
            .into_acdd_error());
        }
    }
    Ok(ParsedLintFile {
        zones: raw.zones,
        rules: raw.rules,
        settings: parse_settings(rel_path, raw.settings)?,
    })
}

/// Validate one standalone `.acdd/lint/*.yaml` file's YAML schema, settings, and rule syntax (cross-file zones checked on merge).
pub fn validate_lint_file_yaml(rel_path: &str, yaml: &str) -> Result<(), AcddError> {
    architecture_from_lint_yaml_inner(&[(rel_path, yaml)], false).map(|_| ())
}

/// Declaring `path:line` of the zones and rules of one lint file (entries without a recorded position are omitted).
fn declared_sources(
    rel_path: &str,
    yaml: &str,
    parsed: &ParsedLintFile,
) -> (BTreeMap<String, RuleSource>, BTreeMap<String, RuleSource>) {
    let declared = |line| RuleSource {
        path: rel_path.to_owned(),
        line,
    };
    let zones = zone_key_lines(yaml, 1, parsed.zones.keys())
        .into_iter()
        .map(|(zone, line)| (zone, declared(line)));
    let rule_lines = rule_entry_lines(yaml, 1, parsed.rules.len(), RuleLayout::RulesSection);
    let rules = parsed.rules.iter().zip(rule_lines);
    (
        zones.collect(),
        rules
            .map(|(rule, line)| (rule.id.clone(), declared(line)))
            .collect(),
    )
}

/// Merge `(rel_path, yaml)` lint file sources into one validated architecture: the single production merge path.
pub fn architecture_from_lint_yaml(
    files: &[(&str, &str)],
) -> Result<ArchitectureConfig, AcddError> {
    architecture_from_lint_yaml_inner(files, true)
}

fn architecture_from_lint_yaml_inner(
    files: &[(&str, &str)],
    validate_rule_zones: bool,
) -> Result<ArchitectureConfig, AcddError> {
    let mut merged = ArchitectureConfig::default();
    let mut settings: BTreeMap<BuiltinRuleId, RuleOverride> = BTreeMap::new();
    let mut seen_rule_ids = BTreeSet::new();
    for &(rel_path, yaml) in files {
        let parsed = parse_lint_file(rel_path, yaml)?;
        let (zone_sources, rule_sources) = declared_sources(rel_path, yaml, &parsed);
        merged.zone_sources.extend(zone_sources);
        merged.rule_sources.extend(rule_sources);
        for (zone_name, globs) in parsed.zones {
            if merged.zones.contains_key(&zone_name) {
                return Err(AcddError::new(
                    ErrorCode::WorkflowSchemaInvalid,
                    format!("duplicate architecture zone '{zone_name}' in '{rel_path}'"),
                ));
            }
            merged.zones.insert(zone_name, globs);
        }
        for rule in parsed.rules {
            if !seen_rule_ids.insert(rule.id.clone()) {
                return Err(AcddError::new(
                    ErrorCode::WorkflowSchemaInvalid,
                    format!(
                        "duplicate architecture rule id '{}' in '{rel_path}'",
                        rule.id
                    ),
                ));
            }
            merged.rules.push(rule);
        }
        for (id, over) in parsed.settings {
            if let Some(prev) = settings.get(&id) {
                return Err(AcddError::new(
                    ErrorCode::WorkflowSchemaInvalid,
                    format!(
                    "conflicting settings for '{id}' in '{rel_path}' (already declared in '{}')",
                    prev.source
                ),
                ));
            }
            settings.insert(id, over);
        }
    }
    merged.settings = RuleSettings::from(settings);
    if validate_rule_zones {
        merged.validate()?;
    } else {
        ArchitectureConfig {
            zones: merged.zones.clone(),
            ..ArchitectureConfig::default()
        }
        .validate()?;
        merged.settings.validate()?;
        for rule in &merged.rules {
            rule.validate(None)?;
        }
    }
    Ok(merged)
}
