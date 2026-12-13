use super::fixtures::{builtin_rule, fixture_file, multi_fixture, single_fixture};
use crate::db::commitments::{read_metadata_optional, MetadataKey};
use crate::db::lint::types::{
    is_archived_path, IndexedEdge, IndexedNode, LintViolation, RuleSource,
};
use crate::models::details::NodeDetailKey;
use crate::models::tags::{EdgeConfidence, EdgeKind};
use acdd_core::lint::{
    external_symbol_matches_prefix, ArchRuleKind, ArchRuleSpec, ArchitectureConfig, BuiltinRuleId,
    EffectiveSetting, LintCategory, LintSeverity, RuleDecl, RuleExampleFixture, RuleOption,
    ZoneSelector,
};
use anyhow::{Context, Result};
use rusqlite::Connection;
use serde_json::Value;
use std::borrow::Cow;
use std::collections::{BTreeMap, BTreeSet};

#[derive(Debug, Clone)]
pub(in crate::db::lint) struct LoadedRule {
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
pub(crate) fn load_validated_architecture_and_rules(
    conn: &Connection,
) -> Result<ValidatedArchitectureRules> {
    let arch = resolve_architecture(conn, None)?.into_owned();
    let loaded = load_all_rules(conn, &arch)?;
    let rules = loaded.rules.into_iter().map(|r| r.spec).collect();
    Ok(ValidatedArchitectureRules { arch, rules })
}

pub(in crate::db::lint) fn resolve_architecture<'a>(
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

pub(in crate::db::lint) fn load_indexed_doc_rules(
    conn: &Connection,
) -> Result<Vec<(RuleSource, Value)>> {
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
    rule_id: BuiltinRuleId,
    source: RuleSource,
    message: String,
    invariant: Option<String>,
) -> LintViolation {
    LintViolation {
        category: LintCategory::Docs,
        rule_id: rule_id.to_string(),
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
        rule_id: loaded.spec.id.clone(),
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
    });
}

impl RuleLoadResult {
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
        let spec = spec.clone();
        result.push_repository(LoadedRule { spec, source }, seen_ids);
    }
}

/// Enabled repository rules declared in lint configuration (no indexed `acdd-rule` blocks, no embedded rules).
pub(in crate::db::lint) fn enabled_config_rules(arch: &ArchitectureConfig) -> Vec<LoadedRule> {
    let mut out = RuleLoadResult::default();
    push_config_rules(arch, &mut BTreeMap::new(), &mut out);
    out.rules
}

pub(in crate::db::lint) fn load_all_rules(
    conn: &Connection,
    arch: &ArchitectureConfig,
) -> Result<RuleLoadResult> {
    let known_zones = arch.zone_names();
    let mut seen_ids = SeenRuleIds::new();
    let mut out = RuleLoadResult::default();
    push_config_rules(arch, &mut seen_ids, &mut out);

    for (source, rule_val) in load_indexed_doc_rules(conn)? {
        let spec = match serde_json::from_value::<ArchRuleSpec>(rule_val) {
            Ok(spec) => spec,
            Err(err) => {
                out.violations.push(doc_rule_violation(
                    BuiltinRuleId::DocsInvalidArchRule,
                    source,
                    format!("invalid persisted acdd-rule: {err}"),
                    None,
                ));
                continue;
            }
        };
        if let Err(err) = spec.validate(Some(&known_zones)) {
            out.violations.push(doc_rule_violation(
                BuiltinRuleId::DocsInvalidArchRule,
                source,
                format!("invalid acdd-rule '{}': {err}", spec.id),
                spec.invariant().map(str::to_owned),
            ));
            continue;
        }
        if let Some(first_source) = seen_ids.get(&spec.id) {
            out.violations.push(doc_rule_violation(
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
            ));
            continue;
        }
        let source = Some(source);
        out.push_repository(LoadedRule { spec, source }, &mut seen_ids);
    }

    append_embedded_rules(arch, &mut seen_ids, &mut out.rules);

    let mut referenced_zones: BTreeSet<&str> = BTreeSet::new();
    referenced_zones.extend(arch.settings.zone_refs().map(|(_, _, zone)| zone));
    for loaded in &out.rules {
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
            let declared = arch.zone_sources.get(zone);
            out.violations.push(LintViolation {
                category: LintCategory::Docs,
                rule_id: BuiltinRuleId::DocsUnusedArchZone.to_string(),
                severity: LintSeverity::Warn,
                path: declared.map_or(RuleSource::LINT_CONFIG, |s| s.path.as_str()).to_owned(),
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
            });
        }
    }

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
    let mut stmt = conn.prepare("SELECT path, language FROM files ORDER BY path")?;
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
/// `config_rules` with the indexed architecture's zones and settings, indexed `acdd-rule` blocks, and
/// embedded rules (disabled rules excluded), plus explicit built-in `settings:` invariants.
pub fn enforced_invariant_ids(
    conn: &Connection,
    config_rules: &[ArchRuleSpec],
) -> Result<BTreeSet<String>> {
    let mut arch = resolve_architecture(conn, None)?.into_owned();
    arch.rules = config_rules.to_vec();
    let loaded = load_all_rules(conn, &arch)?;
    Ok(enforced_set_from_rules(&arch, &loaded.rules))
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
            seen_ids.insert(spec.id.clone(), source.clone());
            rules.push(LoadedRule { spec, source });
        }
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
/// The baseline spells its path `./app/nested.py` so matching proves eval path normalization.
fn unchanged_callable_fixture(name: &str, score: usize) -> RuleExampleFixture {
    let code = python_callable_with_score(score);
    RuleExampleFixture {
        baseline_files: vec![fixture_file("./app/nested.py", &code)],
        ..single_fixture(name, "app/nested.py", &code)
    }
}

pub(crate) fn embedded_universal_rules(arch: &ArchitectureConfig) -> Vec<ArchRuleSpec> {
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
    let cognitive = arch
        .settings
        .rule(BuiltinRuleId::SyntaxCognitiveComplexityExceeded);
    if let (Some(ceiling), Some(limit)) = (
        cognitive.count(RuleOption::MaxCognitiveComplexityCeiling),
        cognitive.count(RuleOption::MaxCognitiveComplexity),
    ) {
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

    let mut rules = vec![
        builtin_rule(
            arch, BuiltinRuleId::DesignDepthTangle,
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
            arch, BuiltinRuleId::DesignDepthShallowModule,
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
            arch, BuiltinRuleId::DesignDepthWideDirectory,
            [vec![multi_fixture("sixteen_source_files", wide_fail)],
            vec![single_fixture("two_files", "app/one.py", "def one():\n    return 1\n")],
            vec![multi_fixture("non_source_docs_excluded", wide_skip)]],
        ),
        builtin_rule(
            arch, BuiltinRuleId::DesignDepthFieldLeak,
            [vec![single_fixture("external_python_write", "app/account.py", "class Account:\n    balance = 0\ndef reset(a: Account):\n    a.balance = 0\n"),
                  single_fixture("external_rust_write", "app/account.rs", "pub struct Account { pub balance: i64 }\npub fn reset(a: &mut Account) { a.balance = 0; }\n")],
            vec![single_fixture("own_method_mutation", "app/account.py", "class Account:\n    balance = 0\n    def deposit(self, n):\n        self.balance += n\n")],
            vec![single_fixture("test_mutation_ignored", "tests/test_account.py", "def test_acc(acc):\n    acc.balance = 10\n")]],
        ),
        builtin_rule(
            arch, BuiltinRuleId::DesignDepthPassThrough,
            [vec![single_fixture("single_call_wrapper", "app/wrap.py", "def inner(x):\n    return x + 1\ndef wrapper(x):\n    return inner(x)\n"),
                  single_fixture("rust_pub_crate_lifetime_wrapper", "src/wrap.rs", "fn inner(s: &str, n: usize) -> usize {\n    s.len() + n\n}\npub(crate) fn wrapper(s: &'_ str, n: usize) -> usize {\n    inner(s, n)\n}\n"),
                  single_fixture("rust_pub_lifetime_wrapper", "src/wrap2.rs", "fn inner(s: &str, n: usize) -> usize {\n    s.len() + n\n}\npub fn wrapper(s: &'_ str, n: usize) -> usize {\n    inner(s, n)\n}\n"),
                  single_fixture("python_quoted_defaults_and_forward_ref", "app/wrap3.py", "def inner(x, mode, sep, a):\n    return x\ndef wrapper(x: 'List[int]', mode='r+', sep='\\'', a='a b'):\n    return inner(x, mode, sep, a)\n"),
                  single_fixture("ts_quoted_default", "app/wrap.ts", "function inner(a: string, b: string) {\n    return a + b;\n}\nfunction wrapper(a: string, b: string = 'a-b') {\n    return inner(a, b);\n}\n"),
                  single_fixture("ts_quoted_generic_arg", "app/wrap4.ts", "function inner(p: string) {\n    return p;\n}\nfunction wrapper(p: Omit<P, 'aria-label'>) {\n    return inner(p);\n}\n"),
                  single_fixture("python_untyped_params", "app/wrap6.py", "def inner(a, b):\n    return a + b\ndef wrap(a, b):\n    return inner(a, b)\n"),
                  single_fixture("python_concat_default_with_space", "app/wrap7.py", "def inner(x, sep):\n    return x\ndef wrapper(x, sep='a' + 'b c'):\n    return inner(x, sep)\n"),
                  single_fixture("ts_untyped_params", "app/wrap6.ts", "function inner(a, b) {\n    return a + b;\n}\nfunction wrap(a, b) {\n    return inner(a, b);\n}\n"),
                  single_fixture("ts_space_quoted_generic_arg", "app/wrap7.ts", "function inner(k: string) {\n    return k;\n}\nfunction wrapper<K>(k: Extract<K, 'x y'>) {\n    return inner(k);\n}\n"),
                  single_fixture("ts_quoted_record_key", "app/wrap5.ts", "function inner(r: string) {\n    return r;\n}\nfunction wrapper(r: Record<'a-b', number>) {\n    return inner(r);\n}\n"),
                  single_fixture("js_destructured_param_wrapper", "app/wrapobj.js", "function inner(a, b) {\n    return a + b;\n}\nexport function wrapObj({ a }) {\n    return inner(a, 1);\n}\n"),
                  single_fixture("js_bare_arrow_wrapper", "app/wraparrow.js", "function inner(v) {\n    return v + 1;\n}\nexport const wrap = x => inner(x);\n")],
            vec![single_fixture("cohesive_orchestrator", "app/work.py", "def a(x):\n    return x + 1\ndef b(x):\n    return x * 2\ndef combine(x):\n    return a(x) + b(x)\n"),
            single_fixture("rust_typed_self_receiver_only", "src/typed_self.rs", "use std::sync::Arc;\npub struct Svc;\nimpl Svc {\n    fn inner(&self) -> usize {\n        1\n    }\n    pub fn run(self: Arc<Self>) -> usize {\n        self.inner()\n    }\n}\n")],
            vec![single_fixture("test_wrapper_ignored", "tests/test_wrap.py", "def inner(x):\n    return x\ndef test_wrapper(x):\n    return inner(x)\n")]],
        ),
        builtin_rule(
            arch, BuiltinRuleId::DesignDepthTestOnlyParam,
            [vec![multi_fixture("test_only_kwarg", vec![
                fixture_file("app/calc.py", "def compute(x, test_hook=None):\n    return x + 1\ndef prod():\n    return compute(1)\n"),
                fixture_file("tests/test_calc.py", "from app.calc import compute\ndef test_compute():\n    return compute(1, test_hook=lambda: 0)\n"),
            ]),
            multi_fixture("test_only_kwarg_after_quoted_default", vec![
                fixture_file("app/calc.py", "def compute(x, mode='r+', hook=None):\n    return x + 1\ndef prod():\n    return compute(1)\n"),
                fixture_file("tests/test_calc.py", "from app.calc import compute\ndef test_compute():\n    return compute(1, hook=lambda: 0)\n"),
            ]),
            multi_fixture("test_only_kwarg_after_escaped_quote", vec![
                fixture_file("app/calc.py", "def compute(x, mode='r', hook=None):\n    return x + 1\ndef prod():\n    return compute(1)\n"),
                fixture_file("tests/test_calc.py", "from app.calc import compute\ndef test_compute():\n    return compute(1, mode='a\\'b', hook=lambda: 0)\n"),
            ])],
            vec![multi_fixture("shared_prod_and_test_kwarg", vec![
                fixture_file("app/calc.py", "def compute(x, hook=None):\n    return x + 1\ndef prod():\n    return compute(1, hook=lambda: 1)\n"),
                fixture_file("tests/test_calc.py", "from app.calc import compute\ndef test_compute():\n    return compute(1, hook=lambda: 0)\n"),
            ]),
            multi_fixture("pub_super_visibility_is_not_a_parameter", vec![
                fixture_file("src/rule.rs", "pub struct Rule;\nimpl Rule {\n    pub(super) fn validate(&self) -> bool {\n        true\n    }\n}\npub fn run(r: &Rule) -> bool {\n    r.validate()\n}\n"),
                fixture_file("tests/rule_test.rs", "use crate::Rule;\nfn check(r: &Rule) -> bool {\n    Rule::validate(r)\n}\n"),
            ])],
            vec![single_fixture("test_helper_ignored", "tests/test_helper.py", "def helper(x, flag=False):\n    return x\n")]],
        ),
        builtin_rule(
            arch, BuiltinRuleId::SyntaxCognitiveComplexityExceeded,
            [cc_fail,
            cc_pass,
            vec![single_fixture("test_nested_ignored", "tests/test_nested.py", &deep_nest)]],
        ),
    ];
    rules.extend(crate::db::lint::heuristics::heuristic_rules(arch));
    rules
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

pub(in crate::db::lint) fn edge_kind_and_confidence_match_rule(
    kind: EdgeKind,
    confidence: EdgeConfidence,
    rule: &ArchRuleSpec,
) -> bool {
    let kind_ok = if rule.edge_kinds.is_empty() {
        match rule.kind {
            ArchRuleKind::ForbidCycles => matches!(kind, EdgeKind::Calls | EdgeKind::Imports),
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
        matches!(confidence, EdgeConfidence::Exact | EdgeConfidence::Inferred)
            || (kind == EdgeKind::PossibleCalls && confidence == EdgeConfidence::Possible)
    } else {
        rule.confidences.contains(&confidence)
    }
}

pub(in crate::db::lint) fn edge_matches_rule(edge: &IndexedEdge, rule: &ArchRuleSpec) -> bool {
    edge_kind_and_confidence_match_rule(edge.kind, edge.confidence, rule)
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
        description: loaded.spec.message.clone(),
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
    let resolved_arch: Cow<'_, ArchitectureConfig> = match (conn, explicit_arch) {
        (_, Some(cfg)) => Cow::Borrowed(cfg),
        (Some(c), None) => resolve_architecture(c, None)?,
        (None, None) => Cow::Owned(ArchitectureConfig::default()),
    };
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
