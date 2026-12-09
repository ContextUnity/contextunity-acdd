use super::types::{is_archived_path, IndexedEdge, IndexedNode, LintViolation, RuleSource};
use crate::db::commitments::{read_metadata_optional, MetadataKey};
use crate::models::details::NodeDetailKey;
use acdd_core::lint::{
    external_symbol_matches_prefix, ArchRuleKind, ArchRuleSpec, ArchitectureConfig, LintCategory,
    LintSeverity, ZoneSelector,
};
use anyhow::{Context, Result};
use rusqlite::Connection;
use serde_json::Value;
use std::borrow::Cow;
use std::collections::{BTreeMap, BTreeSet};

#[derive(Debug, Clone)]
pub(super) struct LoadedRule {
    pub(super) spec: ArchRuleSpec,
    pub(super) source: RuleSource,
}

pub(super) struct RuleLoadResult {
    pub(super) rules: Vec<LoadedRule>,
    pub(super) violations: Vec<LintViolation>,
}

/// Canonical validated architecture config and active rules projection.
#[derive(Debug, Clone)]
pub(crate) struct ValidatedArchitectureRules {
    pub(crate) arch: ArchitectureConfig,
    pub(crate) rules: Vec<ArchRuleSpec>,
}

/// Loads the canonical validated architecture configuration and active rules (config + valid non-archived doc rules).
pub(crate) fn load_validated_architecture_and_rules(
    conn: &Connection,
) -> Result<ValidatedArchitectureRules> {
    let arch = resolve_architecture(conn, None)?.into_owned();
    let loaded = load_all_rules(conn, &arch)?;
    let rules = loaded.rules.into_iter().map(|r| r.spec).collect();
    Ok(ValidatedArchitectureRules { arch, rules })
}

pub(super) fn resolve_architecture<'a>(
    conn: &Connection,
    explicit: Option<&'a ArchitectureConfig>,
) -> Result<Cow<'a, ArchitectureConfig>> {
    if let Some(cfg) = explicit {
        return Ok(Cow::Borrowed(cfg));
    }
    if let Some(raw) = read_metadata_optional(conn, MetadataKey::Adapter)? {
        let value: Value = serde_json::from_str(&raw).context("invalid persisted adapter JSON")?;
        if let Some(arch_val) = value.get("architecture").filter(|v| !v.is_null()) {
            let cfg: ArchitectureConfig = serde_json::from_value(arch_val.clone())
                .context("invalid persisted adapter architecture")?;
            cfg.validate()?;
            return Ok(Cow::Owned(cfg));
        }
    }
    Ok(Cow::Owned(ArchitectureConfig::default()))
}

pub(super) fn load_indexed_doc_rules(conn: &Connection) -> Result<Vec<(RuleSource, Value)>> {
    let like_pattern = format!("%{}%", NodeDetailKey::ARCH_RULES);
    let mut stmt = conn.prepare(
        "SELECT p.path, n.details
         FROM nodes n
         JOIN path_dictionary p ON p.path_id = n.path_id
         WHERE n.kind = 'document'
           AND n.details LIKE ?1
           AND p.path NOT LIKE 'archive/%'
           AND p.path NOT LIKE '%/archive/%'
         ORDER BY p.path, n.line, n.id",
    )?;
    let mut rows = stmt.query([like_pattern])?;
    let mut entries = Vec::new();
    while let Some(row) = rows.next()? {
        let path: String = row.get(0)?;
        if is_archived_path(&path) {
            continue;
        }
        let details_raw: String = row.get(1)?;
        let Ok(details) = serde_json::from_str::<Value>(&details_raw) else {
            continue;
        };
        let Some(rules_arr) = details
            .get(NodeDetailKey::ARCH_RULES)
            .and_then(Value::as_array)
        else {
            continue;
        };
        for item in rules_arr {
            let line = item.get("line").and_then(Value::as_u64).unwrap_or(1) as usize;
            let rule_val = item.get("rule").unwrap_or(item).clone();
            entries.push((
                RuleSource {
                    path: path.clone(),
                    line,
                },
                rule_val,
            ));
        }
    }
    Ok(entries)
}

fn doc_rule_violation(
    rule_id: &str,
    source: RuleSource,
    message: String,
    invariant: Option<String>,
) -> LintViolation {
    LintViolation {
        category: LintCategory::Docs,
        rule_id: rule_id.to_owned(),
        severity: LintSeverity::Error,
        path: source.path.clone(),
        line: Some(source.line),
        message,
        invariant,
        rule_source: Some(source),
        symbol: None,
        target: None,
        suggestion: None,
        fix: None,
    }
}

pub(super) fn load_all_rules(
    conn: &Connection,
    arch: &ArchitectureConfig,
) -> Result<RuleLoadResult> {
    let known_zones = arch.zone_names();
    let mut seen_ids: BTreeMap<String, RuleSource> = BTreeMap::new();
    let mut rules = Vec::new();
    let mut violations = Vec::new();

    for spec in &arch.rules {
        let source = RuleSource {
            path: "acdd.yaml".to_owned(),
            line: 1,
        };
        seen_ids.insert(spec.id.clone(), source.clone());
        rules.push(LoadedRule {
            spec: spec.clone(),
            source,
        });
    }

    for (source, rule_val) in load_indexed_doc_rules(conn)? {
        let spec = match serde_json::from_value::<ArchRuleSpec>(rule_val) {
            Ok(spec) => spec,
            Err(err) => {
                violations.push(doc_rule_violation(
                    "docs.invalid_arch_rule",
                    source,
                    format!("invalid persisted acdd-rule: {err}"),
                    None,
                ));
                continue;
            }
        };
        if let Err(err) = spec.validate(Some(&known_zones)) {
            violations.push(doc_rule_violation(
                "docs.invalid_arch_rule",
                source,
                format!("invalid acdd-rule '{}': {err}", spec.id),
                rule_invariant_id(&spec),
            ));
            continue;
        }
        if let Some(first_source) = seen_ids.get(&spec.id) {
            violations.push(doc_rule_violation(
                "docs.duplicate_rule_id",
                source,
                format!(
                    "duplicate arch rule id '{}' (already declared at {}:{})",
                    spec.id, first_source.path, first_source.line
                ),
                rule_invariant_id(&spec),
            ));
            continue;
        }
        seen_ids.insert(spec.id.clone(), source.clone());
        rules.push(LoadedRule { spec, source });
    }

    let mut referenced_zones: BTreeSet<&str> = BTreeSet::new();
    for loaded in &rules {
        for zone in &loaded.spec.zones {
            referenced_zones.insert(zone.as_str());
        }
        if let Some(from) = &loaded.spec.from {
            for zone in &from.zones {
                referenced_zones.insert(zone.as_str());
            }
        }
        if let Some(to) = &loaded.spec.to {
            for zone in &to.zones {
                referenced_zones.insert(zone.as_str());
            }
        }
    }
    for zone in &known_zones {
        if !referenced_zones.contains(zone.as_str()) {
            let source = RuleSource {
                path: "acdd.yaml".to_owned(),
                line: 1,
            };
            violations.push(LintViolation {
                category: LintCategory::Docs,
                rule_id: "docs.unused_arch_zone".to_owned(),
                severity: LintSeverity::Warn,
                path: source.path.clone(),
                line: Some(source.line),
                message: format!(
                    "declared architecture zone '{zone}' is not referenced by any rule in acdd.yaml or indexed acdd-rule blocks"
                ),
                invariant: None,
                rule_source: Some(source),
                symbol: None,
                target: Some(zone.clone()),
                suggestion: Some(format!(
                    "Reference zone '{zone}' in an acdd.yaml or acdd-rule rule, or remove the unused zone."
                )),
                fix: None,
            });
        }
    }

    Ok(RuleLoadResult { rules, violations })
}

/// Emit validation warnings for any loaded architecture rule whose selectors match zero indexed files.
pub fn collect_unmatched_rule_selector_warnings(
    reader: &crate::db::CodeMapReader,
    arch: &ArchitectureConfig,
) -> Result<Vec<Value>> {
    let conn = reader.conn();
    let loaded = load_all_rules(conn, arch)?;
    let mut files: Vec<(String, Option<String>)> = Vec::new();
    let mut stmt = conn.prepare("SELECT path, language FROM files ORDER BY path")?;
    let mut rows = stmt.query([])?;
    while let Some(row) = rows.next()? {
        files.push((row.get(0)?, row.get(1)?));
    }
    let matches_globs = |globs: &[String]| -> bool {
        let sel = ZoneSelector {
            paths: globs.to_vec(),
            ..Default::default()
        };
        files.iter().any(|(p, _)| sel.matches_path(p, &arch.zones))
    };
    let mut warnings = Vec::new();
    for rule in &loaded.rules {
        let mut unmatched = Vec::new();
        for (label, sel_opt) in [
            ("from", rule.spec.from.as_ref()),
            ("to", rule.spec.to.as_ref()),
        ] {
            if let Some(sel) = sel_opt {
                if (sel.has_path_scope() || !sel.languages.is_empty())
                    && !files
                        .iter()
                        .any(|(p, l)| selector_matches_file(sel, p, &arch.zones, l.as_deref()))
                {
                    unmatched.push(label);
                }
            }
        }
        if !rule.spec.zones.is_empty() {
            let sel = ZoneSelector {
                zones: rule.spec.zones.clone(),
                ..Default::default()
            };
            if !files.iter().any(|(p, _)| sel.matches_path(p, &arch.zones)) {
                unmatched.push("zones");
            }
        }
        for (label, globs) in [
            ("owner_paths", &rule.spec.owner_paths),
            ("entrypoints", &rule.spec.entrypoints),
        ] {
            if !globs.is_empty() && !matches_globs(globs) {
                unmatched.push(label);
            }
        }
        if !unmatched.is_empty() {
            warnings.push(serde_json::json!({
                "code": "UNMATCHED_RULE_SELECTOR",
                "path": rule.source.path,
                "line": rule.source.line,
                "rule_id": rule.spec.id,
                "selectors": unmatched,
                "message": format!(
                    "lint rule '{}' selector(s) ({}) matched 0 indexed files",
                    rule.spec.id,
                    unmatched.join(", ")
                ),
            }));
        }
    }
    Ok(warnings)
}

/// Returns all invariant IDs backed by `acdd.yaml` `architecture.rules`, indexed `acdd-rule` blocks, or `architecture.complexity.invariant`.
pub fn enforced_invariant_ids(
    conn: &Connection,
    config_rules: &[ArchRuleSpec],
) -> Result<BTreeSet<String>> {
    let mut ids = BTreeSet::new();
    for spec in config_rules {
        if let Some(inv) = rule_invariant_id(spec) {
            ids.insert(inv);
        }
    }
    for (_, rule_val) in load_indexed_doc_rules(conn)? {
        if let Ok(spec) = serde_json::from_value::<ArchRuleSpec>(rule_val) {
            if let Some(inv) = rule_invariant_id(&spec) {
                ids.insert(inv);
            }
        }
    }
    let arch = resolve_architecture(conn, None)?;
    if let Some(inv) = arch.complexity.invariant.as_deref() {
        let trimmed = inv.trim();
        if !trimmed.is_empty() {
            ids.insert(trimmed.to_owned());
        }
    }
    if arch.design_depth.enabled {
        if let Some(inv) = arch.design_depth.invariant.as_deref() {
            let trimmed = inv.trim();
            if !trimmed.is_empty() {
                ids.insert(trimmed.to_owned());
            }
        }
    }
    Ok(ids)
}

pub(super) fn rule_invariant_id(spec: &ArchRuleSpec) -> Option<String> {
    spec.invariant
        .clone()
        .or_else(|| spec.id.starts_with("INV-").then(|| spec.id.clone()))
}

pub(crate) fn selector_matches_file(
    selector: &ZoneSelector,
    path: &str,
    zones: &BTreeMap<String, Vec<String>>,
    file_lang: Option<&str>,
) -> bool {
    if selector.is_excluded(path) {
        return false;
    }
    if !selector.languages.is_empty()
        && !file_lang.is_some_and(|lang| {
            selector
                .languages
                .iter()
                .any(|allowed| allowed.eq_ignore_ascii_case(lang))
        })
    {
        return false;
    }
    if selector.has_path_scope() {
        return selector.matches_path(path, zones);
    }
    true
}

pub(super) fn selector_has_internal_criteria(selector: &ZoneSelector) -> bool {
    selector.has_path_scope()
        || !selector.symbols.is_empty()
        || !selector.decorators.is_empty()
        || !selector.languages.is_empty()
}

pub(super) fn selector_matches_node(
    selector: &ZoneSelector,
    node: &IndexedNode,
    zones: &BTreeMap<String, Vec<String>>,
    file_lang: Option<&str>,
) -> bool {
    if !selector_has_internal_criteria(selector) {
        return false;
    }
    let effective_lang = if node.language.is_empty() {
        file_lang
    } else {
        Some(node.language.as_str())
    };
    if !selector_matches_file(selector, &node.path, zones, effective_lang) {
        return false;
    }
    if !selector.symbols.is_empty() && !node_matches_symbols(node, &selector.symbols) {
        return false;
    }
    if !selector.decorators.is_empty() && !node_matches_decorators(node, &selector.decorators) {
        return false;
    }
    true
}

pub(super) fn node_matches_symbols(node: &IndexedNode, symbols: &[String]) -> bool {
    symbols.iter().any(|sym| {
        node.name == *sym
            || node.qualname == *sym
            || node.id == *sym
            || external_symbol_matches_prefix(&node.qualname, sym)
            || node.qualname.ends_with(&format!(".{sym}"))
    })
}

fn strip_decorator(raw: &str) -> &str {
    raw.trim()
        .trim_start_matches('@')
        .trim_start_matches("#[")
        .trim_end_matches(']')
}

fn node_matches_decorators(node: &IndexedNode, decorators: &[String]) -> bool {
    node.decorators.iter().any(|raw| {
        let stripped = strip_decorator(raw);
        decorators.iter().any(|wanted| {
            let clean = strip_decorator(wanted);
            raw == wanted || stripped == clean || external_symbol_matches_prefix(stripped, clean)
        })
    })
}

pub(super) fn edge_kind_and_confidence_match_rule(
    kind: &str,
    confidence: &str,
    rule: &ArchRuleSpec,
) -> bool {
    let kind_ok = if rule.edge_kinds.is_empty() {
        match rule.kind {
            ArchRuleKind::ForbidCycles => matches!(kind, "calls" | "imports"),
            ArchRuleKind::MustImplement => {
                matches!(kind, "implements" | "inherits" | "bases" | "extends")
            }
            _ => matches!(
                kind,
                "imports"
                    | "calls"
                    | "possible_calls"
                    | "references"
                    | "inherits"
                    | "implements"
                    | "bases"
                    | "overrides"
                    | "extends"
            ),
        }
    } else {
        rule.edge_kinds.iter().any(|k| k.as_str() == kind)
    };
    if !kind_ok {
        return false;
    }
    if rule.confidences.is_empty() {
        matches!(confidence, "exact" | "inferred")
            || (kind == "possible_calls" && confidence == "possible")
    } else {
        rule.confidences.iter().any(|c| c.as_str() == confidence)
    }
}

pub(super) fn edge_matches_rule(edge: &IndexedEdge, rule: &ArchRuleSpec) -> bool {
    edge_kind_and_confidence_match_rule(&edge.kind, &edge.confidence, rule)
}
