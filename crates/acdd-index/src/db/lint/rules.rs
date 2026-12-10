use super::types::{is_archived_path, IndexedEdge, IndexedNode, LintViolation, RuleSource};
use crate::db::commitments::{read_metadata_optional, MetadataKey};
use crate::models::details::NodeDetailKey;
use acdd_core::lint::{
    external_symbol_matches_prefix, ArchRuleKind, ArchRuleSpec, ArchitectureConfig, LintCategory,
    LintSeverity, RuleExampleFile, RuleExampleFixture, RuleExamples, ZoneSelector,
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

fn push_config_rules(
    arch: &ArchitectureConfig,
    seen_ids: &mut BTreeMap<String, RuleSource>,
    rules: &mut Vec<LoadedRule>,
) {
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
}

pub(super) fn load_all_rules(
    conn: &Connection,
    arch: &ArchitectureConfig,
) -> Result<RuleLoadResult> {
    let known_zones = arch.zone_names();
    let mut seen_ids: BTreeMap<String, RuleSource> = BTreeMap::new();
    let mut rules = Vec::new();
    let mut violations = Vec::new();

    push_config_rules(arch, &mut seen_ids, &mut rules);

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

    append_embedded_rules(arch, &mut seen_ids, &mut rules);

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

fn append_embedded_rules(
    arch: &ArchitectureConfig,
    seen_ids: &mut BTreeMap<String, RuleSource>,
    rules: &mut Vec<LoadedRule>,
) {
    for spec in embedded_universal_rules(arch) {
        if !seen_ids.contains_key(&spec.id) && arch.is_builtin_rule_enabled(&spec.id) {
            let source = RuleSource {
                path: "<embedded>".to_owned(),
                line: 1,
            };
            seen_ids.insert(spec.id.clone(), source.clone());
            rules.push(LoadedRule { spec, source });
        }
    }
}

fn fixture_file(path: &str, code: &str) -> RuleExampleFile {
    RuleExampleFile {
        path: path.to_owned(),
        code: code.to_owned(),
    }
}

fn multi_fixture(name: &str, files: Vec<RuleExampleFile>) -> RuleExampleFixture {
    RuleExampleFixture {
        name: Some(name.to_owned()),
        files,
        ..Default::default()
    }
}

fn single_fixture(name: &str, path: &str, code: &str) -> RuleExampleFixture {
    RuleExampleFixture {
        name: Some(name.to_owned()),
        path: Some(path.to_owned()),
        code: Some(code.to_owned()),
        ..Default::default()
    }
}

/// Python callable of cognitive complexity exactly `score`: a nested `if` chain plus flat `if`s.
fn python_callable_with_score(score: usize) -> String {
    let depth = (0..).take_while(|k| (k + 1) * (k + 2) / 2 <= score).count();
    let mut code = String::from("def complex_fn(items):\n    total = 0\n");
    code.push_str(&"    if items:\n        total += 1\n".repeat(score - depth * (depth + 1) / 2));
    for i in 0..depth {
        code.push_str(&format!("{}if items:\n", "    ".repeat(i + 1)));
    }
    code.push_str(&format!(
        "{}total += 1\n    return total\n",
        "    ".repeat(depth + 1)
    ));
    code
}

/// Unchanged-callable fixture: the same code as current file and in-memory baseline revision.
fn unchanged_callable_fixture(name: &str, score: usize) -> RuleExampleFixture {
    let code = python_callable_with_score(score);
    RuleExampleFixture {
        baseline_files: vec![fixture_file("app/nested.py", &code)],
        ..single_fixture(name, "app/nested.py", &code)
    }
}

fn builtin_rule(
    id: &str,
    severity: LintSeverity,
    invariant: &str,
    message: &str,
    fix: &str,
    [fail, pass, skip]: [Vec<RuleExampleFixture>; 3],
) -> ArchRuleSpec {
    ArchRuleSpec {
        id: id.to_owned(),
        invariant: Some(invariant.to_owned()),
        severity,
        kind: ArchRuleKind::Builtin,
        from: None,
        to: None,
        owner_paths: Vec::new(),
        entrypoints: Vec::new(),
        zones: Vec::new(),
        depth: None,
        edge_kinds: Vec::new(),
        confidences: Vec::new(),
        include_tests: false,
        ast_pattern: None,
        message: Some(message.to_owned()),
        fix: Some(fix.to_owned()),
        examples: Some(RuleExamples { fail, pass, skip }),
    }
}

pub(crate) fn embedded_universal_rules(arch: &ArchitectureConfig) -> Vec<ArchRuleSpec> {
    let dd_sev = arch.design_depth.severity;
    let dd_inv = arch
        .design_depth
        .invariant
        .as_deref()
        .unwrap_or("INV-DESIGN-DEPTH-LINTS");
    let pack_inv = "INV-BUILTIN-RULE-PACK";
    let cc_inv = arch.complexity.invariant.as_deref().unwrap_or(pack_inv);

    let shallow_fail_mod: String = (0..8)
        .map(|i| format!("def api_{i}():\n    return {i}\n"))
        .collect();
    let shallow_calls: String = (0..8).map(|i| format!("    t += api_{i}()\n")).collect();
    let shallow_imports: String = (0..8)
        .map(|i| format!("api_{i}"))
        .collect::<Vec<_>>()
        .join(", ");
    let shallow_caller = format!("from app.shallow import {shallow_imports}\ndef use_all():\n    t = 0\n{shallow_calls}    return t\n");
    let wide_fail: Vec<_> = (0..16)
        .map(|i| fixture_file(&format!("wide/f_{i:02}.py"), "def f():\n    return 1\n"))
        .collect();
    let wide_skip: Vec<_> = (0..16)
        .map(|i| fixture_file(&format!("wide_docs/doc_{i:02}.md"), "# Note\n"))
        .collect();
    let deep_nest = python_callable_with_score(28);
    let (mut cc_fail, mut cc_pass) = (
        vec![single_fixture(
            "deeply_nested_fn",
            "app/nested.py",
            &deep_nest,
        )],
        vec![single_fixture(
            "simple_fn",
            "app/simple.py",
            "def simple(x):\n    return x + 1\n",
        )],
    );
    if let Some(ceiling) = arch.complexity.max_cognitive_complexity_ceiling {
        let limit = arch.complexity.effective_cognitive_limit();
        cc_fail.push(unchanged_callable_fixture(
            "ceiling_overrides_baseline",
            ceiling + 1,
        ));
        if ceiling > limit {
            cc_pass.push(unchanged_callable_fixture(
                "within_band_unchanged",
                limit + 1,
            ));
        }
    }

    vec![
        builtin_rule(
            super::design_depth::RULE_TANGLE, dd_sev, dd_inv,
            "Cross-module dependency cycle or oversized intra-module SCC detected.",
            "Break circular module dependencies or extract shared abstractions into a lower layer.",
            [vec![multi_fixture("cross_module_cycle", vec![
                fixture_file("app/a.py", "from app.b import ping_b\ndef ping_a():\n    return ping_b()\n"),
                fixture_file("app/b.py", "from app.a import ping_a\ndef ping_b():\n    return ping_a()\n"),
            ])],
            vec![multi_fixture("acyclic_modules", vec![
                fixture_file("app/a.py", "from app.b import helper\ndef entry():\n    return helper()\n"),
                fixture_file("app/b.py", "def helper():\n    return 1\n"),
            ])],
            vec![multi_fixture("test_cycle_ignored", vec![
                fixture_file("tests/test_a.py", "from tests.test_b import tb\ndef ta():\n    return tb()\n"),
                fixture_file("tests/test_b.py", "from tests.test_a import ta\ndef tb():\n    return ta()\n"),
            ])]],
        ),
        builtin_rule(
            super::design_depth::RULE_SHALLOW_MODULE, dd_sev, dd_inv,
            "Module exposes many externally called functions relative to hidden helpers.",
            "Deepen the module behind a narrower facade or merge pass-through helpers.",
            [vec![multi_fixture("many_external_fns", vec![
                fixture_file("app/shallow.py", &shallow_fail_mod),
                fixture_file("app/consumer.py", &shallow_caller),
            ])],
            vec![multi_fixture("deep_module", vec![
                fixture_file("app/deep.py", "def entry():\n    return _h1() + _h2()\ndef _h1():\n    return 1\ndef _h2():\n    return 2\n"),
                fixture_file("app/caller.py", "from app.deep import entry\ndef run():\n    return entry()\n"),
            ])],
            vec![single_fixture("stub_file_excluded", "app/stubs.pyi", &shallow_fail_mod)]],
        ),
        builtin_rule(
            super::design_depth::RULE_WIDE_DIRECTORY, dd_sev, dd_inv,
            "Directory contains too many non-generated, non-stub source entries.",
            "Group related files into cohesive subdirectories.",
            [vec![multi_fixture("sixteen_source_files", wide_fail)],
            vec![single_fixture("two_files", "app/one.py", "def one():\n    return 1\n")],
            vec![multi_fixture("non_source_docs_excluded", wide_skip)]],
        ),
        builtin_rule(
            super::design_depth::RULE_FIELD_LEAK, dd_sev, dd_inv,
            "Type field is mutated directly from outside its owning type.",
            "Encapsulate field mutations inside methods on the owning type.",
            [Vec::new(),
            vec![single_fixture("own_method_mutation", "app/account.py", "class Account:\n    balance = 0\n    def deposit(self, n):\n        self.balance += n\n")],
            vec![single_fixture("test_mutation_ignored", "tests/test_account.py", "def test_acc(acc):\n    acc.balance = 10\n")]],
        ),
        builtin_rule(
            super::design_depth::RULE_PASS_THROUGH, dd_sev, pack_inv,
            "Production callable forwards parameters in a single delegation call without adding logic.",
            "Inline the pass-through wrapper into callers or deepen it with meaningful domain logic.",
            [vec![single_fixture("single_call_wrapper", "app/wrap.py", "def inner(x):\n    return x + 1\ndef wrapper(x):\n    return inner(x)\n")],
            vec![single_fixture("cohesive_orchestrator", "app/work.py", "def a(x):\n    return x + 1\ndef b(x):\n    return x * 2\ndef combine(x):\n    return a(x) + b(x)\n")],
            vec![single_fixture("test_wrapper_ignored", "tests/test_wrap.py", "def inner(x):\n    return x\ndef test_wrapper(x):\n    return inner(x)\n")]],
        ),
        builtin_rule(
            super::design_depth::RULE_TEST_ONLY_PARAM, dd_sev, pack_inv,
            "Production callable parameter is only ever passed from test callers.",
            "Remove the test-only parameter or inject the test seam through an explicit production dependency/trait.",
            [vec![multi_fixture("test_only_kwarg", vec![
                fixture_file("app/calc.py", "def compute(x, test_hook=None):\n    return x + 1\ndef prod():\n    return compute(1)\n"),
                fixture_file("tests/test_calc.py", "from app.calc import compute\ndef test_compute():\n    return compute(1, test_hook=lambda: 0)\n"),
            ])],
            vec![multi_fixture("shared_prod_and_test_kwarg", vec![
                fixture_file("app/calc.py", "def compute(x, hook=None):\n    return x + 1\ndef prod():\n    return compute(1, hook=lambda: 1)\n"),
                fixture_file("tests/test_calc.py", "from app.calc import compute\ndef test_compute():\n    return compute(1, hook=lambda: 0)\n"),
            ])],
            vec![single_fixture("test_helper_ignored", "tests/test_helper.py", "def helper(x, flag=False):\n    return x\n")]],
        ),
        builtin_rule(
            super::syntax::RULE_COGNITIVE_COMPLEXITY, arch.complexity.severity, cc_inv,
            "Production callable cognitive complexity exceeds the configured ratchet limit.",
            "Decompose deeply nested control flow into cohesive domain helpers.",
            [cc_fail,
            cc_pass,
            vec![single_fixture("test_nested_ignored", "tests/test_nested.py", &deep_nest)]],
        ),
    ]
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
    pub source: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub selectors: Option<Value>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub description: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub fix: Option<String>,
}

/// Canonical rule catalog payload.
#[derive(Debug, Clone, serde::Serialize)]
pub struct RuleCatalog {
    pub mode: &'static str,
    pub total: usize,
    pub repository_count: usize,
    pub embedded_count: usize,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub disabled_rules: Vec<String>,
    pub rules: Vec<RuleCatalogEntry>,
}

fn spec_category(spec: &ArchRuleSpec) -> LintCategory {
    match spec.kind {
        ArchRuleKind::DocIntegrity => LintCategory::Docs,
        ArchRuleKind::Builtin if spec.id.starts_with("syntax.") => LintCategory::Syntax,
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
    (!map.is_empty()).then_some(Value::Object(map))
}

fn entry_from_loaded_rule(loaded: &LoadedRule) -> RuleCatalogEntry {
    let is_embedded = loaded.source.path == "<embedded>";
    RuleCatalogEntry {
        id: loaded.spec.id.clone(),
        origin: if is_embedded {
            "embedded"
        } else {
            "repository"
        },
        category: spec_category(&loaded.spec),
        kind: loaded.spec.kind.as_str().to_owned(),
        severity: loaded.spec.severity,
        invariant: rule_invariant_id(&loaded.spec),
        source: if is_embedded {
            "<embedded>".to_owned()
        } else {
            format!("{}:{}", loaded.source.path, loaded.source.line)
        },
        selectors: spec_selectors_value(&loaded.spec),
        description: loaded.spec.message.clone(),
        fix: loaded.spec.fix.clone(),
    }
}

fn is_engine_rule_enabled(arch: &ArchitectureConfig, id: &str) -> bool {
    if !arch.is_builtin_rule_enabled(id) {
        return false;
    }
    match id {
        "syntax.file_prod_lines_exceeded" => arch.complexity.max_file_prod_lines.is_some(),
        "dead_tails.unused_public_api" => arch.unused_public_api,
        _ => true,
    }
}

fn builtin_engine_entries(
    arch: &ArchitectureConfig,
    seen_ids: &BTreeSet<String>,
    disabled: &mut Vec<String>,
) -> Vec<RuleCatalogEntry> {
    let cx_sev = arch.complexity.severity;
    let cx_inv = arch.complexity.invariant.as_deref();
    type BuiltinEngineSpec<'a> = (
        &'static str,
        LintCategory,
        &'static str,
        LintSeverity,
        Option<&'a str>,
        &'static str,
        &'static str,
    );
    let specs: [BuiltinEngineSpec<'_>; 12] = [
        ("syntax.parse", LintCategory::Syntax, "builtin_syntax", LintSeverity::Error, None,
         "Tree-sitter parse error in admitted source file.",
         "Fix the syntax error at the reported line and column."),
        ("syntax.fact_budget_exceeded", LintCategory::Syntax, "builtin_syntax", cx_sev, cx_inv,
         "Callable exceeds ValueFlow extraction fact budget.",
         "Split the oversized function into smaller cohesive helpers."),
        ("syntax.intra_crate_type_homonym", LintCategory::Syntax, "builtin_syntax", cx_sev, cx_inv,
         "Duplicate nominal type name within the same crate/module scope.",
         "Rename or consolidate duplicate type definitions."),
        ("syntax.file_prod_lines_exceeded", LintCategory::Syntax, "builtin_syntax", cx_sev, cx_inv,
         "File exceeds configured production line ratchet.",
         "Split the file along domain seams."),
        ("syntax.weakened_assertion", LintCategory::Syntax, "builtin_diff", LintSeverity::Warn, Some("INV-DIFF-SCOPED-LINT"),
         "Changed test file removed, relaxed, or skipped assertions vs diff baseline.",
         "Restore removed/relaxed assertions or remove added skip/ignore markers."),
        ("duplicates.ast_clone", LintCategory::Duplicates, "builtin_duplicates", LintSeverity::Warn, Some("INV-NO-DEAD-CODE-SHIMS"),
         "Asymmetric AST statement clone detected across symbols or files.",
         "Extract a shared canonical helper or parameterize the differences."),
        ("duplicates.reuse_hint", LintCategory::Duplicates, "builtin_duplicates", LintSeverity::Warn, None,
         "Cross-package semantic duplicate reuse hint in diff scope.",
         "Reuse the existing canonical owner instead of reimplementing."),
        ("dead_tails.unreachable", LintCategory::DeadTails, "builtin_graph", LintSeverity::Warn, Some("INV-NO-DEAD-CODE-SHIMS"),
         "Production callable is unreachable from entrypoints, exports, framework subclass_entrypoints, or planned_seams.",
         "Remove the unreachable callable or wire it from a live entrypoint, export, or status: planned spec."),
        ("dead_tails.phantom_tested", LintCategory::DeadTails, "builtin_graph", LintSeverity::Warn, Some("INV-NO-DEAD-CODE-SHIMS"),
         "Production callable is reachable only from tests.",
         "Remove the test-only production callable or connect it to a production caller."),
        ("dead_tails.dangling_call", LintCategory::DeadTails, "builtin_graph", LintSeverity::Error, Some("INV-NO-DEAD-CODE-SHIMS"),
         "Unresolved internal reference or call.",
         "Fix the unresolved internal reference or declare the missing target."),
        ("dead_tails.unused_public_api", LintCategory::DeadTails, "builtin_graph", LintSeverity::Error, Some("INV-NO-DEAD-CODE-SHIMS"),
         "Unused or test-only public export or item.",
         "Remove or narrow visibility of the unused public item, or defer it via planned_seams."),
        ("cycles.scc", LintCategory::Cycles, "builtin_cycles", LintSeverity::Warn, None,
         "Strongly connected call or import cycle across modules.",
         "Break the dependency cycle by inverting or extracting a shared leaf module."),
    ];
    let mut out = Vec::new();
    for (id, category, kind, severity, inv, desc, fix) in specs {
        if seen_ids.contains(id) {
            continue;
        }
        if !is_engine_rule_enabled(arch, id) {
            disabled.push(id.to_owned());
            continue;
        }
        out.push(RuleCatalogEntry {
            id: id.to_owned(),
            origin: "embedded",
            category,
            kind: kind.to_owned(),
            severity,
            invariant: inv.map(str::to_owned),
            source: "<embedded>".to_owned(),
            selectors: None,
            description: Some(desc.to_owned()),
            fix: Some(fix.to_owned()),
        });
    }
    out
}

pub(crate) fn build_rule_catalog_from_loaded(
    arch: &ArchitectureConfig,
    loaded: Vec<LoadedRule>,
) -> RuleCatalog {
    let mut seen_ids: BTreeSet<String> = loaded.iter().map(|r| r.spec.id.clone()).collect();
    let mut disabled_rules: Vec<String> = embedded_universal_rules(arch)
        .into_iter()
        .filter(|spec| !seen_ids.contains(&spec.id) && !arch.is_builtin_rule_enabled(&spec.id))
        .map(|spec| spec.id)
        .collect();
    let mut entries: Vec<RuleCatalogEntry> = loaded.iter().map(entry_from_loaded_rule).collect();
    let engine_entries = builtin_engine_entries(arch, &seen_ids, &mut disabled_rules);
    for e in &engine_entries {
        seen_ids.insert(e.id.clone());
    }
    entries.extend(engine_entries);
    entries.sort_by(|a, b| a.id.cmp(&b.id));
    disabled_rules.sort();
    disabled_rules.dedup();
    finalize_catalog(entries, disabled_rules)
}

fn finalize_catalog(rules: Vec<RuleCatalogEntry>, disabled_rules: Vec<String>) -> RuleCatalog {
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

pub(super) fn load_rules_without_db(
    arch: &ArchitectureConfig,
    doc_rules: Vec<LoadedRule>,
) -> RuleCatalog {
    let mut seen_ids = BTreeMap::new();
    let mut rules = Vec::new();
    push_config_rules(arch, &mut seen_ids, &mut rules);
    for loaded in doc_rules {
        if !seen_ids.contains_key(&loaded.spec.id) {
            seen_ids.insert(loaded.spec.id.clone(), loaded.source.clone());
            rules.push(loaded);
        }
    }
    append_embedded_rules(arch, &mut seen_ids, &mut rules);
    build_rule_catalog_from_loaded(arch, rules)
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
    let resolved_arch: Cow<'_, ArchitectureConfig> = match (conn, explicit_arch) {
        (_, Some(cfg)) => Cow::Borrowed(cfg),
        (Some(c), None) => resolve_architecture(c, None)?,
        (None, None) => Cow::Owned(ArchitectureConfig::default()),
    };
    let catalog = match conn {
        Some(c) => {
            let loaded = load_all_rules(c, resolved_arch.as_ref())?.rules;
            build_rule_catalog_from_loaded(resolved_arch.as_ref(), loaded)
        }
        None => load_rules_without_db(resolved_arch.as_ref(), Vec::new()),
    };
    let filtered = catalog
        .rules
        .into_iter()
        .filter(|entry| {
            categories.is_none_or(|cats| cats.is_empty() || cats.contains(&entry.category))
                && rule_ids.is_none_or(|ids| {
                    ids.is_empty()
                        || ids.iter().any(|id| {
                            id == &entry.id || entry.invariant.as_deref() == Some(id.as_str())
                        })
                })
                && minimum_severity.is_none_or(|min| entry.severity.meets_threshold(min))
        })
        .collect();
    Ok(finalize_catalog(filtered, catalog.disabled_rules))
}
