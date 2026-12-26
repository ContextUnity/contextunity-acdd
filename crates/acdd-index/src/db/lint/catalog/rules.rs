use super::fixtures::builtin_rule;
use crate::db::lint::types::{IndexedNode, LintViolation, RuleSource};
use crate::db::reader::selectors::SymbolSelector;
use crate::db::schema::not_archived_sql;
use crate::models::details::NodeDetailKey;
use crate::models::tags::{EdgeConfidence, EdgeKind};
use acdd_lint::{
    external_symbol_matches_prefix, ArchRuleKind, ArchRuleSpec, ArchitectureConfig, BuiltinRuleId,
    BuiltinRuleKind, EffectiveSetting, LintCategory, LintSeverity, RuleDecl, ZoneSelector,
};
use anyhow::Result;
use rusqlite::Connection;
use serde_json::Value;
use std::borrow::Cow;
use std::collections::{BTreeMap, BTreeSet};

#[derive(Debug, Clone)]
pub(in crate::db::lint) struct LoadedRule {
    pub(in crate::db::lint) rule_id: acdd_core::contracts::ids::RuleId,
    pub(in crate::db::lint) spec: ArchRuleSpec,
    /// Recorded declaration; `None` for rules built without a lint file (location not recorded).
    pub(in crate::db::lint) source: Option<RuleSource>,
}

#[derive(Default)]
pub(in crate::db::lint) struct RuleLoadResult {
    pub(in crate::db::lint) rules: Vec<LoadedRule>,
    pub(in crate::db::lint) violations: Vec<LintViolation>,
    /// Repository rules switched off with `enabled: false`, keyed by id with their declaring source.
    pub(in crate::db::lint) disabled: BTreeMap<String, Option<String>>,
}

/// Canonical validated architecture config and active rules projection.
#[derive(Debug, Clone)]
pub(crate) struct ValidatedArchitectureRules {
    pub(crate) arch: ArchitectureConfig,
    pub(crate) rules: Vec<ArchRuleSpec>,
}

/// Loads the canonical validated architecture configuration and active rules (config + valid non-archived doc rules).
/// Absent lint configuration yields governance-free output: no indexed doc rules, no embedded rules.
pub(crate) fn load_validated_architecture_and_rules(
    conn: &Connection,
    lint: Option<&ArchitectureConfig>,
) -> Result<ValidatedArchitectureRules> {
    let arch = resolve_architecture(lint).into_owned();
    if lint.is_none() {
        return Ok(ValidatedArchitectureRules {
            arch,
            rules: Vec::new(),
        });
    }
    let loaded = load_all_rules(conn, &arch)?;
    let rules = loaded.rules.into_iter().map(|r| r.spec).collect();
    Ok(ValidatedArchitectureRules { arch, rules })
}

/// Caller-supplied lint configuration; absent means the empty configuration, never persisted rules.
pub(crate) fn resolve_architecture(
    lint: Option<&ArchitectureConfig>,
) -> Cow<'_, ArchitectureConfig> {
    lint.map_or_else(|| Cow::Owned(ArchitectureConfig::default()), Cow::Borrowed)
}

pub(in crate::db::lint) fn load_indexed_doc_rules(
    conn: &Connection,
) -> Result<Vec<(RuleSource, Value)>> {
    let like_pattern = format!("%{}%", NodeDetailKey::ARCH_RULES);
    let not_archived = not_archived_sql("p.path");
    let mut stmt = conn.prepare(&format!(
        "SELECT p.path, n.details
         FROM nodes n
         JOIN path_dictionary p ON p.path_id = n.path_id
         WHERE n.kind = 'document'
           AND n.details LIKE ?1
           AND {not_archived}
         ORDER BY p.path, n.line, n.id"
    ))?;
    let mut rows = stmt.query([like_pattern])?;
    let mut entries = Vec::new();
    while let Some(row) = rows.next()? {
        let path: String = row.get(0)?;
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
            let line = item
                .get("line")
                .and_then(Value::as_u64)
                .map_or(1, crate::models::json_usize);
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
    rule_id: BuiltinRuleId,
    source: RuleSource,
    message: String,
    invariant: Option<String>,
) -> LintViolation {
    LintViolation {
        category: LintCategory::Docs,
        rule_id: LintViolation::static_rule_id(rule_id.as_str()),
        severity: LintSeverity::Error,
        path: source.path.clone(),
        line: Some(source.line),
        column: None,
        message,
        invariant,
        rule_source: Some(source),
        symbol: None,
        target: None,
        suggestion: None,
        fix: None,
        escalated: false,
        ..Default::default()
    }
}

pub(in crate::db::lint) fn push_arch_violation(
    violations: &mut Vec<LintViolation>,
    loaded: &LoadedRule,
    path: String,
    line: Option<usize>,
    message: String,
    symbol: Option<String>,
    target: Option<String>,
) {
    let full_msg = match &loaded.spec.message {
        Some(custom) if !custom.trim().is_empty() => format!("{custom}: {message}"),
        _ => message,
    };
    violations.push(LintViolation {
        category: LintCategory::Arch,
        rule_id: loaded.rule_id.clone(),
        severity: loaded.spec.severity(),
        path,
        line,
        column: None,
        message: full_msg,
        invariant: loaded.spec.invariant().map(str::to_owned),
        rule_source: loaded.source.clone(),
        symbol,
        target,
        suggestion: None,
        fix: loaded.spec.fix.clone(),
        escalated: false,
        ..Default::default()
    });
}

impl RuleLoadResult {
    fn reject_doc_rule(
        &mut self,
        rule_id: BuiltinRuleId,
        source: RuleSource,
        message: String,
        invariant: Option<String>,
    ) {
        self.violations
            .push(doc_rule_violation(rule_id, source, message, invariant));
    }

    /// Record a repository rule as seen and keep it active, or list it as disabled when `enabled: false`.
    fn push_repository(&mut self, loaded: LoadedRule, seen_ids: &mut SeenRuleIds) {
        seen_ids.insert(loaded.spec.id.clone(), loaded.source.clone());
        if loaded.spec.enabled() {
            self.rules.push(loaded);
        } else {
            let source = loaded.source.as_ref().map(RuleSource::location);
            self.disabled.insert(loaded.spec.id, source);
        }
    }
}

/// Declared rule ids with their recorded declaration (`None`: lint configuration).
type SeenRuleIds = BTreeMap<String, Option<RuleSource>>;

fn push_config_rules(
    arch: &ArchitectureConfig,
    seen_ids: &mut SeenRuleIds,
    result: &mut RuleLoadResult,
) {
    for spec in &arch.rules {
        let source = arch.rule_sources.get(&spec.id).cloned();
        let Ok(rule_id) = acdd_core::contracts::ids::RuleId::new(spec.id.as_str()) else {
            continue;
        };
        let spec = spec.clone();
        result.push_repository(
            LoadedRule {
                rule_id,
                spec,
                source,
            },
            seen_ids,
        );
    }
}

/// Enabled repository rules declared in lint configuration (no indexed `acdd-rule` blocks, no embedded rules).
pub(in crate::db::lint) fn enabled_config_rules(arch: &ArchitectureConfig) -> Vec<LoadedRule> {
    let mut out = RuleLoadResult::default();
    push_config_rules(arch, &mut BTreeMap::new(), &mut out);
    out.rules
}

fn load_validated_doc_rules(
    conn: &Connection,
    known_zones: &BTreeSet<String>,
    seen_ids: &mut SeenRuleIds,
    out: &mut RuleLoadResult,
) -> Result<()> {
    for (source, rule_val) in load_indexed_doc_rules(conn)? {
        let spec = match serde_json::from_value::<ArchRuleSpec>(rule_val) {
            Ok(spec) => spec,
            Err(err) => {
                out.reject_doc_rule(
                    BuiltinRuleId::DocsInvalidArchRule,
                    source,
                    format!("invalid persisted acdd-rule: {err}"),
                    None,
                );
                continue;
            }
        };
        if let Err(err) = spec.validate(Some(known_zones)) {
            out.reject_doc_rule(
                BuiltinRuleId::DocsInvalidArchRule,
                source,
                format!("invalid acdd-rule '{}': {err}", spec.id),
                spec.invariant().map(str::to_owned),
            );
            continue;
        }
        if let Some(first_source) = seen_ids.get(&spec.id) {
            out.reject_doc_rule(
                BuiltinRuleId::DocsDuplicateRuleId,
                source,
                format!(
                    "duplicate arch rule id '{}' (already declared {})",
                    spec.id,
                    first_source.as_ref().map_or_else(
                        || format!("in {}", RuleSource::LINT_CONFIG),
                        |s| format!("at {}", s.location())
                    )
                ),
                spec.invariant().map(str::to_owned),
            );
            continue;
        }
        let rule_id = match acdd_core::contracts::ids::RuleId::new(spec.id.as_str()) {
            Ok(rule_id) => rule_id,
            Err(err) => {
                out.reject_doc_rule(
                    BuiltinRuleId::DocsInvalidArchRule,
                    source,
                    format!("invalid acdd-rule id '{}': {err}", spec.id),
                    spec.invariant().map(str::to_owned),
                );
                continue;
            }
        };
        out.push_repository(
            LoadedRule {
                rule_id,
                spec,
                source: Some(source),
            },
            seen_ids,
        );
    }
    Ok(())
}

fn append_unused_zone_violations(
    arch: &ArchitectureConfig,
    known_zones: &BTreeSet<String>,
    rules: &[LoadedRule],
    violations: &mut Vec<LintViolation>,
) {
    let mut referenced_zones: BTreeSet<&str> =
        arch.settings.zone_refs().map(|(_, _, zone)| zone).collect();
    for loaded in rules {
        referenced_zones.extend(loaded.spec.zones.iter().map(String::as_str));
        if let Some(from) = &loaded.spec.from {
            referenced_zones.extend(from.zones.iter().map(String::as_str));
        }
        if let Some(to) = &loaded.spec.to {
            referenced_zones.extend(to.zones.iter().map(String::as_str));
        }
    }
    for zone in known_zones {
        if referenced_zones.contains(zone.as_str()) {
            continue;
        }
        let declared = arch.zone_sources.get(zone);
        violations.push(LintViolation {
            category: LintCategory::Docs,
            rule_id: LintViolation::static_rule_id(BuiltinRuleId::DocsUnusedArchZone.as_str()),
            severity: LintSeverity::Warn,
            path: declared
                .map_or(RuleSource::LINT_CONFIG, |s| s.path.as_str())
                .to_owned(),
            line: declared.map(|s| s.line),
            column: None,
            message: format!(
                "declared architecture zone '{zone}' is not referenced by any lint configuration rule or indexed acdd-rule block"
            ),
            invariant: None,
            rule_source: None,
            symbol: None,
            target: Some(zone.clone()),
            suggestion: Some(format!(
                "Reference zone '{zone}' in a lint configuration or acdd-rule rule, or remove the unused zone."
            )),
            fix: None,
            escalated: false,
            ..Default::default()
        });
    }
}

pub(in crate::db::lint) fn load_all_rules(
    conn: &Connection,
    arch: &ArchitectureConfig,
) -> Result<RuleLoadResult> {
    let known_zones = arch.zone_names();
    let mut seen_ids = SeenRuleIds::new();
    let mut out = RuleLoadResult::default();
    push_config_rules(arch, &mut seen_ids, &mut out);
    load_validated_doc_rules(conn, &known_zones, &mut seen_ids, &mut out)?;
    append_embedded_rules(arch, &mut seen_ids, &mut out.rules);
    append_unused_zone_violations(arch, &known_zones, &out.rules, &mut out.violations);
    Ok(out)
}

/// Emit validation warnings for any loaded architecture rule whose selectors match zero indexed files.
pub fn collect_unmatched_rule_selector_warnings(
    reader: &crate::db::CodeMapReader,
    arch: &ArchitectureConfig,
) -> Result<Vec<Value>> {
    let conn = reader.conn();
    let loaded = load_all_rules(conn, arch)?;
    let mut files: Vec<(String, Option<String>)> = Vec::new();
    let mut stmt =
        conn.prepare("SELECT path, language FROM files WHERE status = 'indexed' ORDER BY path")?;
    let mut rows = stmt.query([])?;
    while let Some(row) = rows.next()? {
        files.push((row.get(0)?, row.get(1)?));
    }
    let mut warnings = Vec::new();
    for rule in &loaded.rules {
        let unmatched = unmatched_selectors(&rule.spec, &files, &arch.zones);
        if !unmatched.is_empty() {
            let mut warning = serde_json::json!({
                "code": "UNMATCHED_RULE_SELECTOR",
                "rule_id": rule.spec.id,
                "selectors": unmatched,
                "message": format!(
                    "lint rule '{}' selector(s) ({}) matched 0 indexed files",
                    rule.spec.id,
                    unmatched.join(", ")
                ),
            });
            if let Some(source) = &rule.source {
                warning["path"] = serde_json::json!(source.path);
                warning["line"] = serde_json::json!(source.line);
            }
            warnings.push(warning);
        }
    }
    Ok(warnings)
}

/// Labels of the rule's selectors that match none of the indexed `(path, language)` files.
fn unmatched_selectors(
    spec: &ArchRuleSpec,
    files: &[(String, Option<String>)],
    zones: &BTreeMap<String, Vec<String>>,
) -> Vec<&'static str> {
    let mut unmatched = Vec::new();
    for (label, sel) in [("from", spec.from.as_ref()), ("to", spec.to.as_ref())] {
        let Some(sel) = sel.filter(|s| s.has_path_scope() || !s.languages.is_empty()) else {
            continue;
        };
        if !files
            .iter()
            .any(|(p, l)| selector_matches_file(sel, p, zones, l.as_deref()))
        {
            unmatched.push(label);
        }
    }
    let scoped = |zone_ids: &[String], paths: &[String]| ZoneSelector {
        zones: zone_ids.to_vec(),
        paths: paths.to_vec(),
        ..Default::default()
    };
    for (label, sel) in [
        ("zones", scoped(&spec.zones, &[])),
        ("owner_paths", scoped(&[], &spec.owner_paths)),
        ("entrypoints", scoped(&[], &spec.entrypoints)),
    ] {
        let declared = !sel.zones.is_empty() || !sel.paths.is_empty();
        if declared && !files.iter().any(|(p, _)| sel.matches_path(p, zones)) {
            unmatched.push(label);
        }
    }
    unmatched
}

/// Returns the invariant IDs enforced by the rule set live lint evaluates: the caller's lint-config
/// whole resolved lint configuration (rules, zones, settings), indexed `acdd-rule` blocks, and
/// embedded rules (disabled rules excluded), plus explicit built-in `settings:` invariants.
pub fn enforced_invariant_ids(
    conn: &Connection,
    lint: &ArchitectureConfig,
) -> Result<BTreeSet<String>> {
    let loaded = load_all_rules(conn, lint)?;
    Ok(enforced_set_from_rules(lint, &loaded.rules))
}

/// Invariants enforced by loaded (enabled) rules plus explicit built-in `settings:` invariants:
/// the single derivation of the enforced set shared by live lint, eval, and docs context.
pub(in crate::db::lint) fn enforced_set_from_rules(
    arch: &ArchitectureConfig,
    rules: &[LoadedRule],
) -> BTreeSet<String> {
    let mut ids: BTreeSet<String> = rules
        .iter()
        .filter_map(|r| r.spec.enforced_invariant().map(str::to_owned))
        .collect();
    ids.extend(arch.settings.override_invariants().map(str::to_owned));
    ids
}

fn append_embedded_rules(
    arch: &ArchitectureConfig,
    seen_ids: &mut SeenRuleIds,
    rules: &mut Vec<LoadedRule>,
) {
    for spec in embedded_universal_rules(arch) {
        if !seen_ids.contains_key(&spec.id) && spec.enabled() {
            let source = Some(RuleSource {
                path: "<embedded>".to_owned(),
                line: 1,
            });
            let Ok(rule_id) = acdd_core::contracts::ids::RuleId::new(spec.id.as_str()) else {
                continue;
            };
            seen_ids.insert(spec.id.clone(), source.clone());
            rules.push(LoadedRule {
                rule_id,
                spec,
                source,
            });
        }
    }
}

/// Embedded rule pack: the rules implemented in code with options, without fixtures (examples are built at the eval seam).
pub(crate) fn embedded_universal_rules(arch: &ArchitectureConfig) -> Vec<ArchRuleSpec> {
    BuiltinRuleId::ALL
        .iter()
        .filter(|id| id.decl().kind == BuiltinRuleKind::Builtin)
        .map(|&id| builtin_rule(arch, id))
        .collect()
}

pub(crate) fn selector_matches_file(
    selector: &ZoneSelector,
    path: &str,
    zones: &BTreeMap<String, Vec<String>>,
    file_lang: Option<&str>,
) -> bool {
    !selector.is_excluded(path)
        && selector_admits_language(selector, file_lang)
        && (!selector.has_path_scope() || selector.matches_path(path, zones))
}

/// The `languages` criterion of [`selector_matches_file`]: unconstrained, or the file language is listed.
pub(in crate::db::lint) fn selector_admits_language(
    selector: &ZoneSelector,
    file_lang: Option<&str>,
) -> bool {
    selector.languages.is_empty()
        || file_lang.is_some_and(|lang| {
            selector
                .languages
                .iter()
                .any(|allowed| allowed.eq_ignore_ascii_case(lang))
        })
}

pub(in crate::db::lint) fn selector_has_internal_criteria(selector: &ZoneSelector) -> bool {
    selector.has_path_scope()
        || !selector.symbols.is_empty()
        || !selector.decorators.is_empty()
        || !selector.languages.is_empty()
        || selector.has_node_fact_predicates()
}

pub(in crate::db::lint) fn selector_matches_node(
    selector: &ZoneSelector,
    node: &IndexedNode,
    zones: &BTreeMap<String, Vec<String>>,
    file_lang: Option<&str>,
) -> bool {
    node_matches_selector(selector, node, file_lang, |path, lang| {
        selector_matches_file(selector, path, zones, lang)
    })
}

/// [`selector_matches_node`] with the file-level match (`path`, effective language) supplied by the caller, so a
/// per-rule compiled matcher can answer it.
pub(in crate::db::lint) fn node_matches_selector(
    selector: &ZoneSelector,
    node: &IndexedNode,
    file_lang: Option<&str>,
    matches_file: impl FnOnce(&str, Option<&str>) -> bool,
) -> bool {
    if !selector_has_internal_criteria(selector) {
        return false;
    }
    let effective_lang = if node.language.is_empty() {
        file_lang
    } else {
        Some(node.language.as_str())
    };
    if !matches_file(&node.path, effective_lang) {
        return false;
    }
    if !selector.symbols.is_empty() && !node_matches_symbols(node, &selector.symbols) {
        return false;
    }
    if !selector.decorators.is_empty() && !node_matches_decorators(node, &selector.decorators) {
        return false;
    }
    selector.matches_node_facts(
        &node.kind,
        node.visibility(),
        node.test_role,
        node.entrypoint,
        &node.details_keys,
    )
}

pub(in crate::db::lint) fn node_matches_symbols(node: &IndexedNode, symbols: &[String]) -> bool {
    symbols.iter().any(|sym| {
        if sym.contains('*') || sym.contains('?') {
            return acdd_core::path_policy::glob_matches(sym, &node.name)
                || acdd_core::path_policy::glob_matches(sym, &node.qualname);
        }
        node.id == *sym
            || external_symbol_matches_prefix(&node.qualname, sym)
            || SymbolSelector::new(sym).matches(&node.name, &node.qualname)
    })
}

fn node_matches_decorators(node: &IndexedNode, decorators: &[String]) -> bool {
    let profile = crate::languages::by_id(node.language.as_str());
    node.decorators.iter().any(|raw| {
        let stripped = profile.map_or_else(|| raw.trim(), |p| p.normalize_decorator(raw));
        decorators.iter().any(|wanted| {
            let clean = profile.map_or_else(|| wanted.trim(), |p| p.normalize_decorator(wanted));
            raw == wanted || stripped == clean || external_symbol_matches_prefix(stripped, clean)
        })
    })
}

pub(in crate::db::lint) fn is_default_edge_confidence(
    kind: EdgeKind,
    confidence: EdgeConfidence,
) -> bool {
    matches!(confidence, EdgeConfidence::Exact | EdgeConfidence::Inferred)
        || (kind == EdgeKind::PossibleCalls && confidence == EdgeConfidence::Possible)
}

pub(in crate::db::lint) fn edge_kind_and_confidence_match_rule(
    kind: EdgeKind,
    confidence: EdgeConfidence,
    rule: &ArchRuleSpec,
) -> bool {
    let kind_ok = if rule.edge_kinds.is_empty() {
        match rule.kind {
            ArchRuleKind::ForbidCycles => matches!(kind, EdgeKind::Calls | EdgeKind::Imports),
            ArchRuleKind::TableSingleWriter => kind == EdgeKind::MutatesTable,
            ArchRuleKind::MustImplement => matches!(
                kind,
                EdgeKind::Implements | EdgeKind::Inherits | EdgeKind::Bases | EdgeKind::Extends
            ),
            _ => matches!(
                kind,
                EdgeKind::Imports
                    | EdgeKind::Calls
                    | EdgeKind::PossibleCalls
                    | EdgeKind::References
                    | EdgeKind::Inherits
                    | EdgeKind::Implements
                    | EdgeKind::Bases
                    | EdgeKind::Overrides
                    | EdgeKind::Extends
            ),
        }
    } else {
        rule.edge_kinds.contains(&kind)
    };
    if !kind_ok {
        return false;
    }
    if rule.confidences.is_empty() {
        is_default_edge_confidence(kind, confidence)
    } else {
        rule.confidences.contains(&confidence)
    }
}

/// Canonical rule catalog entry exposed across CLI, MCP, guide, docs check, and website.
#[derive(Debug, Clone, serde::Serialize)]
pub struct RuleCatalogEntry {
    pub id: String,
    pub origin: &'static str,
    pub category: LintCategory,
    pub kind: String,
    pub severity: LintSeverity,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub invariant: Option<String>,
    /// Declaring `path:line` (`<embedded>` for built-ins); absent for `.acdd/lint` rules until recorded.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub source: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub selectors: Option<Value>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub description: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub fix: Option<String>,
    /// Effective built-in settings with override sources (empty for repository rules).
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub settings: Vec<EffectiveSetting>,
}

/// Canonical rule catalog payload.
#[derive(Debug, Clone, serde::Serialize)]
pub struct RuleCatalog {
    pub mode: &'static str,
    pub total: usize,
    pub repository_count: usize,
    pub embedded_count: usize,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub disabled_rules: Vec<DisabledRule>,
    pub rules: Vec<RuleCatalogEntry>,
}

/// A rule that is switched off, with the declaration that disabled it (rules off by default have none).
#[derive(Debug, Clone, serde::Serialize)]
pub struct DisabledRule {
    pub id: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub source: Option<String>,
}

fn spec_category(spec: &ArchRuleSpec) -> LintCategory {
    match spec.kind {
        ArchRuleKind::DocIntegrity => LintCategory::Docs,
        ArchRuleKind::Builtin => {
            RuleDecl::find(&spec.id).map_or(LintCategory::Arch, |d| d.category)
        }
        _ => LintCategory::Arch,
    }
}

fn spec_selectors_value(spec: &ArchRuleSpec) -> Option<Value> {
    let mut map = serde_json::Map::new();
    if !spec.zones.is_empty() {
        map.insert("zones".into(), serde_json::json!(spec.zones));
    }
    if let Some(from) = &spec.from {
        map.insert("from".into(), serde_json::json!(from));
    }
    if let Some(to) = &spec.to {
        map.insert("to".into(), serde_json::json!(to));
    }
    if let Some(pat) = &spec.ast_pattern {
        map.insert("ast_pattern".into(), serde_json::json!(pat));
    }
    if spec.include_tests {
        map.insert("include_tests".into(), serde_json::json!(true));
    }
    if let Some(in_loop) = spec.in_loop {
        map.insert("in_loop".into(), serde_json::json!(in_loop));
    }
    if spec.consistent_param_types {
        map.insert("consistent_param_types".into(), serde_json::json!(true));
    }
    (!map.is_empty()).then_some(Value::Object(map))
}

fn entry_from_loaded_rule(arch: &ArchitectureConfig, loaded: &LoadedRule) -> RuleCatalogEntry {
    let is_embedded = loaded
        .source
        .as_ref()
        .is_some_and(|s| s.path == "<embedded>");
    RuleCatalogEntry {
        id: loaded.spec.id.clone(),
        origin: if is_embedded {
            "embedded"
        } else {
            "repository"
        },
        category: spec_category(&loaded.spec),
        kind: loaded.spec.kind.as_str().to_owned(),
        severity: loaded.spec.severity(),
        invariant: loaded.spec.invariant().map(str::to_owned),
        source: if is_embedded {
            Some("<embedded>".to_owned())
        } else {
            loaded.source.as_ref().map(RuleSource::location)
        },
        selectors: spec_selectors_value(&loaded.spec),
        description: loaded.spec.message.as_deref().map(|message| {
            if is_embedded {
                super::language_support::describe(&loaded.spec.id, message)
            } else {
                message.to_owned()
            }
        }),
        fix: loaded.spec.fix.clone(),
        settings: loaded
            .spec
            .id
            .parse::<BuiltinRuleId>()
            .ok()
            .filter(|_| is_embedded)
            .map_or_else(Vec::new, |id| arch.settings.rule(id).effective()),
    }
}

pub(crate) fn build_rule_catalog_from_loaded(
    arch: &ArchitectureConfig,
    loaded: Vec<LoadedRule>,
    mut disabled: BTreeMap<String, Option<String>>,
) -> RuleCatalog {
    let seen_ids: BTreeSet<String> = loaded.iter().map(|r| r.spec.id.clone()).collect();
    for &id in BuiltinRuleId::ALL
        .iter()
        .filter(|id| !seen_ids.contains(id.as_str()))
    {
        let rule = arch.settings.rule(id);
        if !rule.enabled() {
            disabled.insert(id.to_string(), rule.enabled_source().map(str::to_owned));
        }
    }
    let mut entries: Vec<RuleCatalogEntry> = loaded
        .iter()
        .map(|rule| entry_from_loaded_rule(arch, rule))
        .collect();
    entries.extend(super::engine_catalog::builtin_engine_entries(
        arch, &seen_ids,
    ));
    entries.sort_by(|a, b| a.id.cmp(&b.id));
    let disabled = disabled
        .into_iter()
        .map(|(id, source)| DisabledRule { id, source })
        .collect();
    finalize_catalog(entries, disabled)
}

fn finalize_catalog(
    rules: Vec<RuleCatalogEntry>,
    disabled_rules: Vec<DisabledRule>,
) -> RuleCatalog {
    let repository_count = rules.iter().filter(|r| r.origin == "repository").count();
    let embedded_count = rules.len().saturating_sub(repository_count);
    RuleCatalog {
        mode: "rule_catalog",
        total: rules.len(),
        repository_count,
        embedded_count,
        disabled_rules,
        rules,
    }
}

pub(in crate::db::lint) fn load_rules_without_db(
    arch: &ArchitectureConfig,
    doc_rules: Vec<LoadedRule>,
) -> RuleCatalog {
    let mut seen_ids = BTreeMap::new();
    let mut out = RuleLoadResult::default();
    push_config_rules(arch, &mut seen_ids, &mut out);
    for loaded in doc_rules {
        if !seen_ids.contains_key(&loaded.spec.id) {
            out.push_repository(loaded, &mut seen_ids);
        }
    }
    append_embedded_rules(arch, &mut seen_ids, &mut out.rules);
    build_rule_catalog_from_loaded(arch, out.rules, out.disabled)
}

/// Build the canonical rule catalog over repository and embedded rules with optional filters.
pub fn rule_catalog(
    reader: Option<&crate::db::CodeMapReader>,
    explicit_arch: Option<&ArchitectureConfig>,
    categories: Option<&[LintCategory]>,
    rule_ids: Option<&[String]>,
    minimum_severity: Option<LintSeverity>,
) -> Result<RuleCatalog> {
    let conn = reader.map(|r| r.conn());
    let resolved_arch = resolve_architecture(explicit_arch);
    let catalog = match conn {
        Some(c) => {
            let loaded = load_all_rules(c, resolved_arch.as_ref())?;
            build_rule_catalog_from_loaded(resolved_arch.as_ref(), loaded.rules, loaded.disabled)
        }
        None => load_rules_without_db(resolved_arch.as_ref(), Vec::new()),
    };
    let filtered = catalog
        .rules
        .into_iter()
        .filter(|entry| {
            categories.is_none_or(|cats| cats.is_empty() || cats.contains(&entry.category))
                && rule_ids.is_none_or(|ids| ids.is_empty() || ids.contains(&entry.id))
                && minimum_severity.is_none_or(|min| entry.severity.meets_threshold(min))
        })
        .collect();
    Ok(finalize_catalog(filtered, catalog.disabled_rules))
}
