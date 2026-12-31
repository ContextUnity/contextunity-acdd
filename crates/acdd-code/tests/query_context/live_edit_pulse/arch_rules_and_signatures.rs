use super::*;

use acdd_core::contracts::facts::NodeDetailKey as TypedKey;
const TYPED_KEYS: [(TypedKey, &str); 3] = [
    (TypedKey::Bindings, "BINDINGS"),
    (TypedKey::Rebindings, "REBINDINGS"),
    (TypedKey::ParamTypes, "PARAM_TYPES"),
];
/// Findings a typed-key rule must produce: the wildcard caller carries only `param_types`.
fn typed_expected(key_name: &str, caller: &str) -> bool {
    caller == "shadow" || (caller == "wild" && key_name == "PARAM_TYPES")
}

#[test]
fn live_edit_pulse_unborn_head_emits_no_signature_findings() {
    // 1. Fresh git repo with unborn HEAD returns cleanly without signature findings.
    let unborn = Workspace::with_files(&[("src/lib.rs", "pub fn f() -> i32 { 1 }\n")]);
    unborn.run_git(&["init", "-q"]).unwrap();
    let policy = WorkspacePathPolicy::default();
    let unborn_report = evaluate_edit_pulse(
        None,
        &EditPulseRequest {
            workspace_root: unborn.root(),
            paths: &[String::from("src/lib.rs")],
            architecture: None,
            policy: &policy,
            git_baseline: Some("HEAD"),
            adapter: None,
            link_fn: Some(acdd_code::linker::link_compact_with_typed_registry),
        },
    )
    .expect("unborn HEAD repo evaluates cleanly");
    assert!(!unborn_report
        .findings
        .iter()
        .any(|f| f.kind == "signature_changed"));
}

fn arch_signature_workspace() -> Workspace {
    let ws = Workspace::with_files(&[
        (
            "Cargo.toml",
            "[package]\nname = \"sample\"\nversion = \"0.1.0\"\nedition = \"2021\"\n",
        ),
        (
            "src/lib.rs",
            "pub mod core_mod;\npub mod ui_mod;\npub mod allowed;\npub mod store_owner;\npub mod api;\npub mod ext_caller_a;\npub mod ext_caller_b;\n",
        ),
        ("src/allowed.rs", "pub fn ok_dep() -> i32 { 1 }\n"),
        ("src/core_mod.rs", "pub fn pure_val() -> i32 { 42 }\n"),
        ("src/ui_mod.rs", "pub fn render() -> i32 { 1 }\n"),
        (
            "src/store_owner.rs",
            "pub fn save_secret() -> i32 { crate::allowed::ok_dep() }\n",
        ),
        (
            "src/api.rs",
            "pub fn compute(v: i32) -> i32 { v + 1 }\n\n#[cfg(test)]\nmod tests {\n    #[test]\n    fn covers_api_unit() {\n        let _ = super::compute(1);\n    }\n}\n",
        ),
        (
            "src/ext_caller_a.rs",
            "use crate::api::compute;\npub fn call_a() -> i32 { compute(2) }\n",
        ),
        (
            "src/ext_caller_b.rs",
            "pub fn call_b() -> i32 { crate::api::compute(3) }\n",
        ),
        (
            "tests/api_cov.rs",
            "#[test]\nfn covers_api() {\n    let _ = sample::api::compute(1);\n}\n",
        ),
    ]);
    ws.seed_git().unwrap();
    ws.build();
    ws
}

#[test]
fn live_edit_pulse_single_file_arch_rules_in_db_and_ram_modes() {
    let policy = WorkspacePathPolicy::default();
    let ws = arch_signature_workspace();

    ws.write(
        "src/core_mod.rs",
        "pub fn bad_core() {\n    let _ = std::fs::metadata(\"x\");\n}\n",
    );
    ws.write(
        "src/ui_mod.rs",
        "pub fn rogue_ui() -> i32 {\n    let _ = crate::allowed::ok_dep();\n    let _ = crate::store_owner::save_secret();\n    crate::core_mod::pure_val()\n}\n",
    );
    ws.write(
        "src/store_owner.rs",
        "pub fn save_secret() -> i32 {\n    let _ = crate::allowed::ok_dep();\n    std::hint::black_box(1)\n}\n",
    );
    ws.write(
        "src/api.rs",
        "pub fn compute(v: i32, delta: i32) -> i32 { v + delta }\n",
    );
    ws.write(
        "src/new_untracked.rs",
        "pub fn fresh_pub(x: i32) -> i32 { x }\n",
    );

    let mut forbid_ext = rule(
        "ARCH-CORE-PURE-NO-IO",
        LintSeverity::Error,
        ArchRuleKind::ForbidDependency,
        Some(zone_paths(&["src/core_mod.rs"])),
        Some(ZoneSelector {
            external_symbols: vec!["std::fs".into()],
            ..Default::default()
        }),
    );
    let mut allow_only = rule(
        "ALLOW-ONLY",
        LintSeverity::Warn,
        ArchRuleKind::AllowOnlyDependencies,
        Some(zone_paths(&["src/ui_mod.rs"])),
        Some(zone_paths(&["src/allowed.rs"])),
    );
    let mut single_owner = rule(
        "SINGLE-OWNER",
        LintSeverity::Error,
        ArchRuleKind::SingleOwner,
        None,
        Some(ZoneSelector {
            paths: vec!["src/store_owner.rs".into()],
            symbols: vec!["save_secret".into()],
            ..Default::default()
        }),
    );
    single_owner.owner_paths = vec!["src/store_owner.rs".into()];
    let mut ast_rule = rule(
        "NO-BLACK-BOX",
        LintSeverity::Warn,
        ArchRuleKind::AstPattern,
        Some(zone_paths(&["src/**"])),
        None,
    );
    ast_rule.ast_pattern = Some(AstPatternSpec::Pattern("std::hint::black_box($P)".into()));
    forbid_ext.message = Some("no std::fs in pure core".into());
    allow_only.message = Some("ui only depends on allowed".into());
    let arch = ArchitectureConfig {
        rules: vec![forbid_ext, allow_only, single_owner, ast_rule],
        ..Default::default()
    };

    let check_paths = vec![
        "src/core_mod.rs".into(),
        "src/ui_mod.rs".into(),
        "src/store_owner.rs".into(),
        "src/api.rs".into(),
        "src/new_untracked.rs".into(),
    ];

    // DB snapshot mode: all 4 arch rules + signature_changed with external_callers & covering_tests.
    let conn =
        LockedCodeMapSession::open_strict_readonly_snapshot(&ws.db(), ws.root(), None).unwrap();
    let db_report = evaluate_edit_pulse(
        Some(conn.reader()),
        &EditPulseRequest {
            workspace_root: ws.root(),
            paths: &check_paths,
            architecture: Some(&arch),
            policy: &policy,
            git_baseline: Some("HEAD"),
            adapter: None,
            link_fn: Some(acdd_code::linker::link_compact_with_typed_registry),
        },
    )
    .unwrap();
    for rule_id in [
        "ARCH-CORE-PURE-NO-IO",
        "ALLOW-ONLY",
        "SINGLE-OWNER",
        "NO-BLACK-BOX",
    ] {
        assert!(
            db_report
                .findings
                .iter()
                .any(|f| f.kind == "rule" && f.message.contains(rule_id)),
            "expected `{rule_id}` in {:?}",
            db_report.findings
        );
    }
    let sig = db_report
        .findings
        .iter()
        .find(|f| f.kind == "signature_changed" && f.path == "src/api.rs")
        .expect("expected signature_changed for src/api.rs");
    assert!(
        !sig.external_callers.is_empty() && sig.external_callers.len() <= 5,
        "expected external_callers attached: {sig:?}"
    );
    assert!(
        !sig.covering_tests.is_empty() && sig.covering_tests.len() <= 3,
        "expected covering_tests attached: {sig:?}"
    );
    assert!(
        !db_report
            .findings
            .iter()
            .any(|f| f.kind == "signature_changed" && f.path == "src/new_untracked.rs"),
        "untracked new files must not emit signature_changed"
    );

    // Repository rule `enabled: false` is honored by the DB-backed and the RAM-only pulse alike.
    let mut disabled_arch = arch.clone();
    disabled_arch.rules[3].common.enabled = Some(false);
    for reader in [Some(conn.reader()), None] {
        let report = evaluate_edit_pulse(
            reader,
            &EditPulseRequest {
                workspace_root: ws.root(),
                paths: &check_paths,
                architecture: Some(&disabled_arch),
                policy: &policy,
                git_baseline: Some("HEAD"),
                adapter: None,
                link_fn: Some(acdd_code::linker::link_compact_with_typed_registry),
            },
        )
        .unwrap();
        let fired = |id: &str| {
            report
                .findings
                .iter()
                .any(|f| f.kind == "rule" && f.message.contains(id))
        };
        assert!(!fired("NO-BLACK-BOX"), "disabled rule fired: {report:?}");
        assert!(
            fired("SINGLE-OWNER"),
            "enabled rule must still fire: {report:?}"
        );
    }

    // RAM-only fallback (conn: None): single-file rules still run cleanly without SQLite.
    let ram_report = evaluate_edit_pulse(
        None,
        &EditPulseRequest {
            workspace_root: ws.root(),
            paths: &check_paths,
            architecture: Some(&arch),
            policy: &policy,
            git_baseline: Some("HEAD"),
            adapter: None,
            link_fn: Some(acdd_code::linker::link_compact_with_typed_registry),
        },
    )
    .unwrap();
    for rule_id in [
        "ARCH-CORE-PURE-NO-IO",
        "ALLOW-ONLY",
        "SINGLE-OWNER",
        "NO-BLACK-BOX",
    ] {
        assert!(
            ram_report
                .findings
                .iter()
                .any(|f| f.kind == "rule" && f.message.contains(rule_id)),
            "expected RAM-only `{rule_id}` in {:?}",
            ram_report.findings
        );
    }
}

#[test]
fn live_edit_pulse_forbid_calls_matches_qualified_and_aliased_calls_in_db_and_ram_modes() {
    let policy = WorkspacePathPolicy::default();
    let alias_ws = Workspace::with_files(&[
        ("src/lib.rs", "pub mod owner;\npub mod caller;\n"),
        ("src/owner.rs", "pub fn target(x: i32) -> i32 { x + 1 }\n"),
        ("src/caller.rs", "pub fn run() -> i32 { 0 }\n"),
    ]);
    alias_ws.build();
    let mut alias_arch = ArchitectureConfig::default();
    let mut forbid_calls = rule(
        "FORBID-OWNER-CALLS",
        LintSeverity::Error,
        ArchRuleKind::ForbidDependency,
        Some(zone_paths(&["src/caller.rs"])),
        Some(zone_paths(&["src/owner.rs"])),
    );
    forbid_calls.edge_kinds = vec![acdd_core::contracts::facts::EdgeKind::Calls];
    alias_arch.rules.push(forbid_calls);

    let alias_conn =
        LockedCodeMapSession::open_strict_readonly_snapshot(&alias_ws.db(), alias_ws.root(), None)
            .unwrap();
    for (label, body) in [
        (
            "qualified",
            "pub fn run() -> i32 { crate::owner::target(2) }\n",
        ),
        (
            "aliased",
            "use crate::owner::target as alias;\npub fn run() -> i32 { alias(2) }\n",
        ),
    ] {
        alias_ws.write("src/caller.rs", body);
        for (mode, conn_opt) in [("db", Some(alias_conn.reader())), ("ram", None)] {
            let rep = evaluate_edit_pulse(
                conn_opt,
                &EditPulseRequest {
                    workspace_root: alias_ws.root(),
                    paths: &[String::from("src/caller.rs")],
                    architecture: Some(&alias_arch),
                    policy: &policy,
                    git_baseline: None,
                    adapter: None,
                    link_fn: Some(acdd_code::linker::link_compact_with_typed_registry),
                },
            )
            .unwrap();
            assert!(
                rep.findings
                    .iter()
                    .any(|f| f.kind == "rule" && f.message.contains("FORBID-OWNER-CALLS")),
                "expected FORBID-OWNER-CALLS for {label} call in {mode} mode: {:?}",
                rep.findings
            );
        }
    }
}

fn parity_fixture() -> (Workspace, ArchitectureConfig) {
    let parity_ws = Workspace::with_files(&[
        ("src/lib.rs", "pub mod owner;\npub mod ext_sel;\npub mod typed;\npub mod raw;\n"),
        (
            "src/raw.rs",
            "pub fn raw_null() {}\npub fn raw_empty_str() {}\npub fn raw_empty_list() {}\npub fn raw_empty_map() {}\npub fn raw_value() {}\n",
        ),
        (
            "src/typed.rs",
            "pub fn sink() {}\npub fn wild(_: i32) { sink(); }\npub fn shadow(x: i32) { let x = x + 1; sink(); let _ = x; }\npub fn plain() { sink(); }\npub fn raw_user() {\n    crate::raw::raw_null();\n    crate::raw::raw_empty_str();\n    crate::raw::raw_empty_list();\n    crate::raw::raw_empty_map();\n    crate::raw::raw_value();\n}\n",
        ),
        ("src/owner.rs", "pub fn target(x: i32) -> i32 { x + 1 }\n"),
        (
            "src/ext_sel.rs",
            "pub fn selected_fn() -> std::io::Result<String> {\n    let _ = crate::owner::target(1);\n    std::fs::read_to_string(\"a\")\n}\npub fn unselected_fn() -> std::io::Result<String> {\n    std::fs::read_to_string(\"b\")\n}\n",
        ),
        (
            "app.py",
            "class Box:\n    count = 0\n    def update(self):\n        self.count = 1\nclass TargetA:\n    def maybe_target(self):\n        return 1\nclass TargetB:\n    def maybe_target(self):\n        return 2\ndef dispatch(obj: TargetA | TargetB):\n    return obj.maybe_target()\nasync def go():\n    return dispatch(None)\n",
        ),
    ]);
    parity_ws.build();
    let mut parity_arch = ArchitectureConfig::default();
    let mut sel_ext_from = zone_paths(&["src/ext_sel.rs"]);
    sel_ext_from.symbols = vec!["selected_fn".into()];
    let sel_ext_to = ZoneSelector {
        external_symbols: vec!["std::fs".into()],
        ..Default::default()
    };
    parity_arch.rules.push(rule(
        "EXT-SELECTED-ONLY",
        LintSeverity::Error,
        ArchRuleKind::ForbidDependency,
        Some(sel_ext_from),
        Some(sel_ext_to),
    ));
    let mut possible_only = rule(
        "POSSIBLE-CONF-ONLY",
        LintSeverity::Error,
        ArchRuleKind::ForbidDependency,
        Some(zone_paths(&["src/ext_sel.rs"])),
        Some(zone_paths(&["src/owner.rs"])),
    );
    possible_only.confidences = vec![acdd_core::contracts::facts::EdgeConfidence::Possible];
    parity_arch.rules.push(possible_only);
    let mut mut_from = zone_paths(&["app.py"]);
    mut_from.symbols = vec!["update".into()];
    let mut mut_to = zone_paths(&["app.py"]);
    mut_to.symbols = vec!["count".into()];
    parity_arch.rules.push(rule(
        "DEFAULT-EDGE-EXCLUDES-MUTATES",
        LintSeverity::Error,
        ArchRuleKind::ForbidDependency,
        Some(mut_from.clone()),
        Some(mut_to.clone()),
    ));
    let mut explicit_mutates = rule(
        "EXPLICIT-MUTATES-ONLY",
        LintSeverity::Error,
        ArchRuleKind::ForbidDependency,
        Some(mut_from),
        Some(mut_to),
    );
    explicit_mutates.edge_kinds = vec![acdd_core::contracts::facts::EdgeKind::Mutates];
    parity_arch.rules.push(explicit_mutates);
    let mut poss_from = zone_paths(&["app.py"]);
    poss_from.symbols = vec!["dispatch".into()];
    let mut poss_to = zone_paths(&["app.py"]);
    poss_to.symbols = vec!["maybe_target".into()];
    parity_arch.rules.push(rule(
        "DEFAULT-ADMITS-POSSIBLE-CALLS",
        LintSeverity::Error,
        ArchRuleKind::ForbidDependency,
        Some(poss_from.clone()),
        Some(poss_to.clone()),
    ));
    let mut exact_excludes_possible = rule(
        "EXACT-EXCLUDES-POSSIBLE-CALLS",
        LintSeverity::Error,
        ArchRuleKind::ForbidDependency,
        Some(poss_from.clone()),
        Some(poss_to.clone()),
    );
    exact_excludes_possible.confidences = vec![acdd_core::contracts::facts::EdgeConfidence::Exact];
    parity_arch.rules.push(exact_excludes_possible);
    let mut explicit_possible_union = rule(
        "EXPLICIT-POSSIBLE-ADMITS-UNION",
        LintSeverity::Error,
        ArchRuleKind::ForbidDependency,
        Some(poss_from),
        Some(poss_to),
    );
    explicit_possible_union.confidences =
        vec![acdd_core::contracts::facts::EdgeConfidence::Possible];
    parity_arch.rules.push(explicit_possible_union);
    parity_arch.rules.push(rule(
        "DEFAULT-ADMITS-EXACT-CALL",
        LintSeverity::Error,
        ArchRuleKind::ForbidDependency,
        Some(zone_paths(&["src/ext_sel.rs"])),
        Some(zone_paths(&["src/owner.rs"])),
    ));
    let mut explicit_exact_call = rule(
        "EXPLICIT-EXACT-ADMITS-CALL",
        LintSeverity::Error,
        ArchRuleKind::ForbidDependency,
        Some(zone_paths(&["src/ext_sel.rs"])),
        Some(zone_paths(&["src/owner.rs"])),
    );
    explicit_exact_call.confidences = vec![acdd_core::contracts::facts::EdgeConfidence::Exact];
    parity_arch.rules.push(explicit_exact_call);
    for (id, kind) in [
        (
            "NODE-KIND-FUNCTION-ADMITS",
            acdd_core::contracts::facts::NodeKind::Function,
        ),
        (
            "NODE-KIND-METHOD-EXCLUDES",
            acdd_core::contracts::facts::NodeKind::Method,
        ),
    ] {
        let mut from = zone_paths(&["app.py"]);
        from.node_kinds = vec![kind];
        let mut to = zone_paths(&["app.py"]);
        to.symbols = vec!["maybe_target".into()];
        parity_arch.rules.push(rule(
            id,
            LintSeverity::Error,
            ArchRuleKind::ForbidDependency,
            Some(from),
            Some(to),
        ));
    }
    // details_keys: a persisted key selects, a key Python never emits matches nothing, on every surface.
    for (id, key) in [
        (
            "DETAILS-KEY-ASYNC-ADMITS",
            acdd_core::contracts::facts::NodeDetailKey::Async,
        ),
        (
            "DETAILS-KEY-IMPL-TRAIT-EXCLUDES",
            acdd_core::contracts::facts::NodeDetailKey::ImplTrait,
        ),
    ] {
        let mut from = zone_paths(&["app.py"]);
        from.details_keys = vec![key];
        let mut to = zone_paths(&["app.py"]);
        to.symbols = vec!["dispatch".into()];
        parity_arch.rules.push(rule(
            id,
            LintSeverity::Error,
            ArchRuleKind::ForbidDependency,
            Some(from),
            Some(to),
        ));
    }
    // Typed semantic keys: a wildcard caller stores only `param_types` (empty bindings/rebindings are absent),
    // a typed shadowing caller stores all three.
    for (key, key_name) in TYPED_KEYS {
        for caller in ["wild", "shadow", "plain"] {
            let mut from = zone_paths(&["src/typed.rs"]);
            from.symbols = vec![caller.into()];
            from.details_keys = vec![key];
            let mut to = zone_paths(&["src/typed.rs"]);
            to.symbols = vec!["sink".into()];
            parity_arch.rules.push(rule(
                &format!("TYPED-{key_name}-{caller}"),
                LintSeverity::Error,
                ArchRuleKind::ForbidDependency,
                Some(from),
                Some(to),
            ));
        }
    }
    (parity_ws, parity_arch)
}

#[test]
fn live_edit_pulse_persisted_lint_selector_parity_for_edge_kinds_confidences_and_details_keys() {
    let (parity_ws, parity_arch) = parity_fixture();
    let parity_conn = LockedCodeMapSession::open_strict_readonly_snapshot(
        &parity_ws.db(),
        parity_ws.root(),
        None,
    )
    .unwrap();
    let page = crate::options(100);
    let persisted = serde_json::to_value(
        parity_conn
            .reader()
            .run_lint_with_diff(
                &acdd_code::spectrum::lint::LintRequest {
                    target: None,
                    paths: None,
                    categories: Some(&[acdd_code::lint_contract::LintCategory::Arch]),
                    rule_ids: None,
                    minimum_severity: Some(acdd_code::lint_contract::LintSeverity::Warn),
                    architecture: Some(&parity_arch),
                    workspace_root: Some(parity_ws.root()),
                    page: &page,
                },
                None,
            )
            .unwrap(),
    )
    .unwrap();
    let persisted_violations = persisted["items"].as_array().unwrap();
    let persisted_ext: Vec<u64> = persisted_violations
        .iter()
        .filter(|v| v["rule_id"].as_str() == Some("EXT-SELECTED-ONLY"))
        .filter_map(|v| v["line"].as_u64())
        .collect();
    assert_eq!(
        persisted_ext,
        vec![3],
        "persisted lint must flag only selected_fn line 3"
    );
    assert!(
        !persisted_violations
            .iter()
            .any(|v| v["rule_id"].as_str() == Some("POSSIBLE-CONF-ONLY")),
        "exact call must not match explicit confidences=[possible] in persisted lint"
    );
    assert!(
        !persisted_violations
            .iter()
            .any(|v| v["rule_id"].as_str() == Some("DEFAULT-EDGE-EXCLUDES-MUTATES")),
        "default omitted edge_kinds must exclude mutates in persisted lint"
    );
    assert!(
        persisted_violations
            .iter()
            .any(|v| v["rule_id"].as_str() == Some("EXPLICIT-MUTATES-ONLY")),
        "explicit edge_kinds=[mutates] must match mutates edge in persisted lint"
    );
    let persisted_count = |rule_id: &str| {
        persisted_violations
            .iter()
            .filter(|v| v["rule_id"].as_str() == Some(rule_id))
            .count()
    };
    let persisted_target_count = |rule_id: &str, needle: &str| {
        persisted_violations
            .iter()
            .filter(|v| {
                v["rule_id"].as_str() == Some(rule_id)
                    && (v["target"].as_str().is_some_and(|t| t.contains(needle))
                        || v["message"].as_str().is_some_and(|m| m.contains(needle)))
            })
            .count()
    };
    for rule_id in [
        "DEFAULT-ADMITS-POSSIBLE-CALLS",
        "EXPLICIT-POSSIBLE-ADMITS-UNION",
    ] {
        assert_eq!(
            persisted_count(rule_id),
            2,
            "{rule_id} must admit both union possible_calls targets in persisted lint"
        );
        assert_eq!(
            persisted_target_count(rule_id, "TargetA.maybe_target"),
            1,
            "{rule_id} must include TargetA.maybe_target once in persisted lint"
        );
        assert_eq!(
            persisted_target_count(rule_id, "TargetB.maybe_target"),
            1,
            "{rule_id} must include TargetB.maybe_target once in persisted lint"
        );
    }
    assert_eq!(
        persisted_count("EXACT-EXCLUDES-POSSIBLE-CALLS"),
        0,
        "explicit confidences=[exact] must exclude possible_calls in persisted lint"
    );
    assert_eq!(
        persisted_count("DEFAULT-ADMITS-EXACT-CALL"),
        1,
        "default omitted confidences must admit exact call control in persisted lint"
    );
    assert_eq!(
        persisted_count("EXPLICIT-EXACT-ADMITS-CALL"),
        1,
        "explicit confidences=[exact] must admit exact call control in persisted lint"
    );
    assert_eq!(
        (
            persisted_count("NODE-KIND-FUNCTION-ADMITS"),
            persisted_count("NODE-KIND-METHOD-EXCLUDES")
        ),
        (2, 0),
        "node_kinds must select the function caller only in persisted lint"
    );
    assert_eq!(
        (
            persisted_count("DETAILS-KEY-ASYNC-ADMITS"),
            persisted_count("DETAILS-KEY-IMPL-TRAIT-EXCLUDES")
        ),
        (1, 0),
        "details_keys must select only nodes carrying the persisted key"
    );
    for (_, key_name) in TYPED_KEYS {
        for caller in ["wild", "shadow", "plain"] {
            assert_eq!(
                persisted_count(&format!("TYPED-{key_name}-{caller}")) > 0,
                typed_expected(key_name, caller),
                "persisted typed {key_name} on {caller}"
            );
        }
    }
}

#[test]
fn live_edit_pulse_blank_typed_details_are_absent_on_persisted_lint_and_sqlite_live() {
    let (parity_ws, _) = parity_fixture();
    let policy = WorkspacePathPolicy::default();
    let page = crate::options(100);
    // Stored blank typed values (null, "", [], {}) are absent and a populated control is present, on persisted lint
    // and on the SQLite-live pulse reading the unmodified tracked `src/raw.rs` nodes. Real extractors cannot emit
    // these raw values, so they are written to a copy of the index that the strict snapshot never sees.
    let raw_db = parity_ws.root().join(".acdd/raw-details.sqlite");
    fs::copy(parity_ws.db(), &raw_db).unwrap();
    let raw_conn = Connection::open(&raw_db).unwrap();
    let populated = r#"{"bindings":["v"],"rebindings":["v"],"param_types":{"x":"u32"}}"#;
    let mut raw_arch = ArchitectureConfig::default();
    for (name, blank) in [
        ("raw_null", "null"),
        ("raw_empty_str", "\"\""),
        ("raw_empty_list", "[]"),
        ("raw_empty_map", "{}"),
        ("raw_value", ""),
    ] {
        let details = if blank.is_empty() {
            populated.to_owned()
        } else {
            format!(r#"{{"bindings":{blank},"rebindings":{blank},"param_types":{blank}}}"#)
        };
        raw_conn
            .execute(
                "UPDATE nodes SET details=?1 WHERE name=?2",
                [details.as_str(), name],
            )
            .unwrap();
        for (key, key_name) in TYPED_KEYS {
            let mut from = zone_paths(&["src/typed.rs"]);
            from.symbols = vec!["raw_user".into()];
            let mut to = zone_paths(&["src/raw.rs"]);
            to.symbols = vec![name.into()];
            to.details_keys = vec![key];
            raw_arch.rules.push(rule(
                &format!("RAW-{key_name}-{name}"),
                LintSeverity::Error,
                ArchRuleKind::ForbidDependency,
                Some(from),
                Some(to),
            ));
        }
    }
    drop(raw_conn);
    let raw_reader =
        acdd_code::reader::codemap::CodeMapReader::open_raw_confined_readonly(&raw_db).unwrap();
    let raw_lint = serde_json::to_value(
        raw_reader
            .run_lint_with_diff(
                &acdd_code::spectrum::lint::LintRequest {
                    target: None,
                    paths: None,
                    categories: Some(&[acdd_code::lint_contract::LintCategory::Arch]),
                    rule_ids: None,
                    minimum_severity: Some(acdd_code::lint_contract::LintSeverity::Warn),
                    architecture: Some(&raw_arch),
                    workspace_root: Some(parity_ws.root()),
                    page: &page,
                },
                None,
            )
            .unwrap(),
    )
    .unwrap();
    let raw_live = evaluate_edit_pulse(
        Some(&raw_reader),
        &EditPulseRequest {
            workspace_root: parity_ws.root(),
            paths: &[String::from("src/typed.rs")],
            architecture: Some(&raw_arch),
            policy: &policy,
            git_baseline: None,
            adapter: None,
            link_fn: Some(acdd_code::linker::link_compact_with_typed_registry),
        },
    )
    .unwrap();
    let persisted_raw: Vec<&str> = raw_lint["items"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(|v| v["rule_id"].as_str())
        .filter(|id| id.starts_with("RAW-"))
        .collect();
    for (_, key_name) in TYPED_KEYS {
        for name in [
            "raw_null",
            "raw_empty_str",
            "raw_empty_list",
            "raw_empty_map",
            "raw_value",
        ] {
            let id = format!("RAW-{key_name}-{name}");
            let expected = name == "raw_value";
            assert_eq!(
                persisted_raw.contains(&id.as_str()),
                expected,
                "persisted {id}"
            );
            let live = raw_live.findings.iter().any(|f| f.message.contains(&id));
            assert_eq!(live, expected, "sqlite-live {id}: {:?}", raw_live.findings);
        }
    }
}

#[test]
fn live_edit_pulse_live_selector_parity_matches_persisted_lint_in_db_and_ram_modes() {
    let (parity_ws, parity_arch) = parity_fixture();
    let policy = WorkspacePathPolicy::default();
    let parity_conn = LockedCodeMapSession::open_strict_readonly_snapshot(
        &parity_ws.db(),
        parity_ws.root(),
        None,
    )
    .unwrap();
    for (mode, conn_opt) in [("db", Some(parity_conn.reader())), ("ram", None)] {
        let rep = evaluate_edit_pulse(
            conn_opt,
            &EditPulseRequest {
                workspace_root: parity_ws.root(),
                paths: &[
                    String::from("src/ext_sel.rs"),
                    String::from("app.py"),
                    String::from("src/typed.rs"),
                ],
                architecture: Some(&parity_arch),
                policy: &policy,
                git_baseline: None,
                adapter: None,
                link_fn: Some(acdd_code::linker::link_compact_with_typed_registry),
            },
        )
        .unwrap();
        let live_ext: Vec<usize> = rep
            .findings
            .iter()
            .filter(|f| f.message.contains("EXT-SELECTED-ONLY"))
            .map(|f| f.line)
            .collect();
        assert_eq!(
            live_ext,
            vec![3],
            "{mode} live pulse must match persisted lint (only selected_fn line 3): {:?}",
            rep.findings
        );
        let live_count = |id: &str| {
            rep.findings
                .iter()
                .filter(|f| f.message.contains(id))
                .count()
        };
        assert!(
            live_count("NODE-KIND-FUNCTION-ADMITS") > 0
                && live_count("NODE-KIND-METHOD-EXCLUDES") == 0,
            "{mode} live pulse must apply node_kinds like persisted lint: {:?}",
            rep.findings
        );
        assert!(
            live_count("DETAILS-KEY-ASYNC-ADMITS") > 0
                && live_count("DETAILS-KEY-IMPL-TRAIT-EXCLUDES") == 0,
            "{mode} live pulse must apply details_keys like persisted lint: {:?}",
            rep.findings
        );
        for (_, key_name) in TYPED_KEYS {
            for caller in ["wild", "shadow", "plain"] {
                assert_eq!(
                    live_count(&format!("TYPED-{key_name}-{caller}")) > 0,
                    typed_expected(key_name, caller),
                    "{mode} live pulse typed {key_name} on {caller}: {:?}",
                    rep.findings
                );
            }
        }
        assert!(
            !rep.findings
                .iter()
                .any(|f| f.message.contains("POSSIBLE-CONF-ONLY")),
            "{mode} live pulse must respect explicit confidences=[possible]: {:?}",
            rep.findings
        );
        assert!(
            !rep.findings
                .iter()
                .any(|f| f.message.contains("DEFAULT-EDGE-EXCLUDES-MUTATES")),
            "{mode} live pulse must exclude mutates when edge_kinds is omitted: {:?}",
            rep.findings
        );
        assert!(
            rep.findings
                .iter()
                .any(|f| f.message.contains("EXPLICIT-MUTATES-ONLY")),
            "{mode} live pulse must match mutates when edge_kinds=[mutates]: {:?}",
            rep.findings
        );
        let live_count = |rule_id: &str| {
            rep.findings
                .iter()
                .filter(|f| f.message.contains(rule_id))
                .count()
        };
        let live_target_count = |rule_id: &str, needle: &str| {
            rep.findings
                .iter()
                .filter(|f| f.message.contains(rule_id) && f.message.contains(needle))
                .count()
        };
        for rule_id in [
            "DEFAULT-ADMITS-POSSIBLE-CALLS",
            "EXPLICIT-POSSIBLE-ADMITS-UNION",
        ] {
            assert_eq!(
                live_count(rule_id),
                2,
                "{mode} live pulse {rule_id} must admit both union possible_calls targets: {:?}",
                rep.findings
            );
            assert_eq!(
                live_target_count(rule_id, "TargetA.maybe_target"),
                1,
                "{mode} live pulse {rule_id} must include TargetA.maybe_target once: {:?}",
                rep.findings
            );
            assert_eq!(
                live_target_count(rule_id, "TargetB.maybe_target"),
                1,
                "{mode} live pulse {rule_id} must include TargetB.maybe_target once: {:?}",
                rep.findings
            );
        }
        assert_eq!(
            live_count("EXACT-EXCLUDES-POSSIBLE-CALLS"),
            0,
            "{mode} live pulse must exclude possible_calls when confidences=[exact]: {:?}",
            rep.findings
        );
        assert_eq!(
            live_count("DEFAULT-ADMITS-EXACT-CALL"),
            1,
            "{mode} live pulse must admit exact call control under default confidences: {:?}",
            rep.findings
        );
        assert_eq!(
            live_count("EXPLICIT-EXACT-ADMITS-CALL"),
            1,
            "{mode} live pulse must admit exact call control under confidences=[exact]: {:?}",
            rep.findings
        );
    }
}

#[test]
fn live_edit_pulse_shifted_public_signature_keeps_callers_and_covering_tests() {
    let policy = WorkspacePathPolicy::default();
    let ws = arch_signature_workspace();
    // F2: shifting a modified public declaration (`compute`) below a newly added #[cfg(test)]
    // module covering its baseline line must preserve signature_changed at its new line with
    // external_callers and covering_tests.
    ws.write(
        "src/api.rs",
        "#[cfg(test)]\nmod shifted_tests {\n    #[test]\n    fn dummy() { assert_eq!(1, 1); }\n}\npub fn compute(x: i32, _shifted: bool) -> i32 { x + 1 }\n",
    );
    let f2_conn =
        LockedCodeMapSession::open_strict_readonly_snapshot(&ws.db(), ws.root(), None).unwrap();
    let f2_report = evaluate_edit_pulse(
        Some(f2_conn.reader()),
        &EditPulseRequest {
            workspace_root: ws.root(),
            paths: &[String::from("src/api.rs")],
            architecture: None,
            policy: &policy,
            git_baseline: Some("HEAD"),
            adapter: None,
            link_fn: Some(acdd_code::linker::link_compact_with_typed_registry),
        },
    )
    .unwrap();
    let shifted_sig = f2_report
        .findings
        .iter()
        .find(|f| f.kind == "signature_changed" && f.path == "src/api.rs")
        .expect("shifted public signature must still emit signature_changed");
    assert!(
        shifted_sig.message.contains("compute") && shifted_sig.line >= 6,
        "expected shifted `compute` at new line >= 6, got: {shifted_sig:?}"
    );
    assert!(
        !shifted_sig.external_callers.is_empty(),
        "shifted signature must retain external_callers: {shifted_sig:?}"
    );
    assert!(
        !shifted_sig.covering_tests.is_empty(),
        "shifted signature must retain covering_tests: {shifted_sig:?}"
    );
}

#[test]
fn live_edit_pulse_markdown_links_anchors_claims_and_broken_doc_edges() {
    let ws = Workspace::with_files(&[
        ("README.md", "# Project\n\n## Overview\nDetails.\n"),
        (
            "src/lib.rs",
            "pub mod governed;\npub fn existing_sym() -> i32 { 1 }\n",
        ),
        ("src/governed.rs", "pub fn governed_api() -> i32 { 7 }\n"),
        (
            "docs/arch.md",
            "# Architecture\n\nGoverns [`governed_api`](../src/governed.rs).\n\n## INV-GOV-1\nRule for [`governed_api`](../src/governed.rs).\n",
        ),
        (
            "docs/guide.md",
            "# Guide\n\nSee [valid](../README.md#overview) and [`existing_sym`](../src/lib.rs#L2-L2) and [web](https://example.com).\n",
        ),
    ]);
    ws.build();

    // Edit docs/guide.md with broken anchor, missing local anchor, and broken symbol claim;
    // simultaneously rename governed_api in src/governed.rs without touching docs/arch.md.
    ws.write(
        "docs/guide.md",
        "# Guide\n\n\
         Valid [readme](../README.md#overview) and [`existing_sym`](../src/lib.rs#L2-L2) and [ext](https://example.com).\n\
         Broken [anchor](../README.md#no-such-anchor).\n\
         Broken [local](#missing).\n\
         Broken [`missing_sym`](../src/lib.rs).\n",
    );
    ws.write(
        "src/governed.rs",
        "pub fn governed_api_renamed() -> i32 { 7 }\n",
    );

    let conn =
        LockedCodeMapSession::open_strict_readonly_snapshot(&ws.db(), ws.root(), None).unwrap();
    let policy = WorkspacePathPolicy::default();
    let report = evaluate_edit_pulse(
        Some(conn.reader()),
        &EditPulseRequest {
            workspace_root: ws.root(),
            paths: &[
                String::from("docs/guide.md"),
                String::from("src/governed.rs"),
            ],
            architecture: None,
            policy: &policy,
            git_baseline: None,
            adapter: None,
            link_fn: Some(acdd_code::linker::link_compact_with_typed_registry),
        },
    )
    .unwrap();

    let doc_msgs: Vec<&str> = report
        .findings
        .iter()
        .filter(|f| f.kind == "doc_link")
        .map(|f| f.message.as_str())
        .collect();
    assert!(
        doc_msgs.iter().any(|m| m.contains("no-such-anchor")),
        "expected broken external doc anchor in {doc_msgs:?}"
    );
    assert!(
        doc_msgs.iter().any(|m| m.contains("#missing")),
        "expected broken local anchor in {doc_msgs:?}"
    );
    assert!(
        doc_msgs.iter().any(|m| m.contains("missing_sym")),
        "expected broken symbol claim in {doc_msgs:?}"
    );
    assert!(
        !doc_msgs.iter().any(|m| m.contains("existing_sym")
            || m.contains("#overview")
            || m.contains("example.com")),
        "valid doc references falsely flagged: {doc_msgs:?}"
    );
    assert!(
        report.findings.iter().any(|f| {
            f.kind == "doc_link"
                && f.path == "src/governed.rs"
                && f.message.contains("governed_api")
                && f.message.contains("docs/arch.md")
        }),
        "expected broken incoming documents/governs edge finding on rename: {:?}",
        report.findings
    );

    // Verify dropped Workspace removes its temp root even after PermissionGuard cleanup.
    let dropped_root = {
        let tmp = Workspace::with_files(&[("src/a.rs", "pub fn a() {}\n")]);
        tmp.root().to_path_buf()
    };
    assert!(
        !dropped_root.exists(),
        "dropped Workspace left behind temp dir: {}",
        dropped_root.display()
    );
}

#[test]
fn live_edit_ast_pattern_combinators_and_node_scope_match_persisted_semantics_and_degrade_non_strict(
) {
    use acdd_code::lint_contract::lint_file::architecture_from_lint_yaml;

    let ws = Workspace::new();
    ws.write("acdd.yaml", "roots: [.]\n");
    ws.write(
        "src/m.rs",
        "fn target() {\n    foo(); bar();\n    foo(bar());\n}\nfn other() {\n    foo();\n}\n#[cfg(test)]\nmod tests {\n    fn target() {\n        foo();\n    }\n}\n",
    );
    ws.write("src/big.rs", &"fn big() { bar(); }\n".repeat(70));
    let yaml = "rules:
  - id: SCOPED
    kind: ast_pattern
    from: { paths: [\"src/m.rs\"], languages: [rust], symbols: [target] }
    ast_pattern: { any_of: ['foo($$$)', 'bar($$$)'], not: 'bar($$$)' }
  - id: BAD-LEAF
    kind: ast_pattern
    from: { paths: [\"src/m.rs\"], languages: [rust] }
    ast_pattern: { any_of: ['foo($$$)', '((('] }
  - id: LIMITED
    kind: ast_pattern
    from: { paths: [\"src/big.rs\"], languages: [rust] }
    ast_pattern: { pattern: 'foo($$$)', not: 'bar($$$)' }
";
    let arch = architecture_from_lint_yaml(&[("t.yaml", yaml)]).unwrap();
    let report = evaluate_edit_pulse(
        None,
        &EditPulseRequest {
            workspace_root: ws.root(),
            paths: &[String::from("src/m.rs"), String::from("src/big.rs")],
            architecture: Some(&arch),
            policy: &WorkspacePathPolicy::default(),
            git_baseline: None,
            adapter: None,
            link_fn: Some(acdd_code::linker::link_compact_with_typed_registry),
        },
    )
    .expect("non-strict live pulse degrades instead of failing on match limits");
    let mut hits: Vec<(usize, &str)> = report
        .findings
        .iter()
        .filter(|f| f.kind == "rule" && f.message.contains("[SCOPED]"))
        .map(|f| (f.line, f.message.rsplit('`').nth(1).unwrap()))
        .collect();
    hits.sort();
    assert_eq!(
        hits,
        [(2, "foo()"), (3, "foo(bar())")],
        "{:?}",
        report.findings
    );
}

#[cfg(feature = "lang-typescript")]
#[test]
fn live_edit_ast_pattern_compile_failures_isolate_to_the_rule_and_grammar_pair() {
    use acdd_code::lint_contract::lint_file::architecture_from_lint_yaml;

    let ws = Workspace::new();
    ws.write("acdd.yaml", "roots: [.]\n");
    ws.write("src/a.ts", "foo(1);\n");
    ws.write("src/b.tsx", "foo(1);\n");
    let yaml = "rules:
  - id: TS-BAD
    kind: ast_pattern
    from: { paths: [\"src/*\"], languages: [typescript] }
    ast_pattern: { any_of: ['foo($$$)', '<Foo>bar'] }
  - id: TS-OK
    kind: ast_pattern
    from: { paths: [\"src/*\"], languages: [typescript] }
    ast_pattern: 'foo($$$)'
";
    let arch = architecture_from_lint_yaml(&[("t.yaml", yaml)]).unwrap();
    let report = evaluate_edit_pulse(
        None,
        &EditPulseRequest {
            workspace_root: ws.root(),
            paths: &[String::from("src/a.ts"), String::from("src/b.tsx")],
            architecture: Some(&arch),
            policy: &WorkspacePathPolicy::default(),
            git_baseline: None,
            adapter: None,
            link_fn: Some(acdd_code::linker::link_compact_with_typed_registry),
        },
    )
    .expect("a grammar-specific compile failure must not abort the pulse");
    let hit = |rule: &str, path: &str| {
        report
            .findings
            .iter()
            .any(|f| f.path == path && f.message.contains(&format!("[{rule}]")))
    };
    assert!(
        hit("TS-OK", "src/a.ts") && hit("TS-OK", "src/b.tsx"),
        "{:?}",
        report.findings
    );
    assert!(
        hit("TS-BAD", "src/a.ts") && !hit("TS-BAD", "src/b.tsx"),
        "{:?}",
        report.findings
    );
}

/// Edit pulse and the host signature-scope check share this one diff: overloads stay distinct
/// and test-only callables (span or file role) never count as public surface.
#[cfg(all(feature = "lang-java", feature = "lang-rust"))]
#[test]
fn public_signature_diff_keeps_overloads_and_skips_test_surface() {
    use acdd_code::store::symbols::changed_public_signatures;
    let java = |first: &str, last: &str| {
        format!("public class A {{\n    public void run({first}) {{}}\n    public void run({last}) {{}}\n}}\n")
    };
    let rust = |arg: &str| {
        format!("pub fn api({arg}) {{}}\n#[cfg(test)]\nmod tests {{\n    pub fn helper({arg}) {{}}\n}}\n")
    };
    for (path, language, base, live, expected) in [
        (
            "A.java",
            "java",
            java("int a", "String s"),
            java("int a", "String s"),
            vec![],
        ),
        (
            "A.java",
            "java",
            java("int a", "String s"),
            java("long a", "String s"),
            vec![("A.A.run", 2)],
        ),
        (
            "A.java",
            "java",
            java("int a", "String s"),
            java("int a", "char s"),
            vec![("A.A.run", 3)],
        ),
        (
            "A.java",
            "java",
            java("int a", "CharSequence s"),
            java("long a", "String s"),
            vec![("A.A.run", 2), ("A.A.run", 3)],
        ),
        // The replacement moves onto the removed overload's former line: both keep a line.
        (
            "A.java",
            "java",
            java("int a", "CharSequence s"),
            "public class A {\n\n    public void run(long a) {}\n}\n".to_owned(),
            vec![("A.A.run", 2), ("A.A.run", 3)],
        ),
        (
            "src/lib.rs",
            "rust",
            rust("a: u8"),
            rust("a: u16"),
            vec![("src.lib.api", 1)],
        ),
        (
            "tests/api.rs",
            "rust",
            rust("a: u8"),
            rust("a: u16"),
            vec![],
        ),
    ] {
        let base_typed = acdd_code::ast::extract_typed(path, language, &base).unwrap();
        let live_typed = acdd_code::ast::extract_typed(path, language, &live).unwrap();
        let changed: Vec<_> = changed_public_signatures(&base_typed, &live_typed)
            .into_iter()
            .map(|(node, line)| (node.qualname.as_str(), line))
            .collect();
        assert_eq!(changed, expected, "{path}: {live}");
    }
}

#[test]
fn live_signature_diff_follows_configured_file_roles() {
    let encoder = "src/protocol/test/encoder.rs";
    let control = "src/protocol/core/control.rs";
    let source = |ty: &str| format!("pub fn encode(a: {ty}) -> {ty} {{ a }}\n");
    let ws = Workspace::with_files(&[
        (
            "acdd.yaml",
            &format!("roots: [src]\nfile_roles:\n  production: [{encoder}]\n  test: [{control}]\n"),
        ),
        (encoder, &source("u8")),
        (control, &source("u8")),
    ]);
    ws.run_git(&["init", "-q"]).unwrap();
    ws.run_git(&["add", "."]).unwrap();
    ws.commit_git("baseline", None).unwrap();
    ws.write(encoder, &source("u16"));
    ws.write(control, &source("u16"));
    let adapter = acdd_core::config::load_checkout_adapter(ws.root()).unwrap();
    let policy = WorkspacePathPolicy::default();
    let report = evaluate_edit_pulse(
        None,
        &EditPulseRequest {
            workspace_root: ws.root(),
            paths: &[encoder.to_owned(), control.to_owned()],
            architecture: None,
            policy: &policy,
            git_baseline: Some("HEAD"),
            adapter: Some(&adapter),
            link_fn: Some(acdd_code::linker::link_compact_with_typed_registry),
        },
    )
    .unwrap();
    let changed: Vec<&str> = report
        .findings
        .iter()
        .filter(|f| f.kind == "signature_changed")
        .map(|f| f.path.as_str())
        .collect();
    assert_eq!(
        changed,
        [encoder],
        "configured production path is signature-checked, configured test path is not: {:?}",
        report.findings
    );
}

#[cfg(feature = "lang-python")]
#[test]
fn live_edit_pulse_external_findings_keep_import_modules_and_skip_workspace_absent_methods() {
    let policy = WorkspacePathPolicy::default();
    let ws = Workspace::with_files(&[("pkg/mod.py", "def idle():\n    return 1\n")]);
    ws.seed_git().unwrap();
    ws.build();
    ws.write(
        "pkg/mod.py",
        "import requests\n\ndef idle(value):\n    requests.get('x')\n    value.run()\n",
    );
    let forbid = |id: &str, symbol: &str| {
        rule(
            id,
            LintSeverity::Error,
            ArchRuleKind::ForbidDependency,
            Some(zone_paths(&["pkg/mod.py"])),
            Some(ZoneSelector {
                external_symbols: vec![symbol.into()],
                ..Default::default()
            }),
        )
    };
    let arch = ArchitectureConfig {
        rules: vec![
            forbid("NO-REQUESTS", "requests"),
            forbid("NO-RUN", "value.run"),
        ],
        ..Default::default()
    };
    let conn =
        LockedCodeMapSession::open_strict_readonly_snapshot(&ws.db(), ws.root(), None).unwrap();
    let report = evaluate_edit_pulse(
        Some(conn.reader()),
        &EditPulseRequest {
            workspace_root: ws.root(),
            paths: &["pkg/mod.py".into()],
            architecture: Some(&arch),
            policy: &policy,
            git_baseline: Some("HEAD"),
            adapter: None,
            link_fn: Some(acdd_code::linker::link_compact_with_typed_registry),
        },
    )
    .unwrap();
    let fired = |id: &str| {
        report
            .findings
            .iter()
            .any(|f| f.kind == "rule" && f.message.contains(id))
    };
    assert!(fired("NO-REQUESTS"), "{:?}", report.findings);
    assert!(!fired("NO-RUN"), "{:?}", report.findings);
}

#[test]
fn live_edit_pulse_perf_no_io_in_loop_matches_persisted_lint_per_language() {
    let rows: [(&str, &str, &str, bool, bool); 10] = [
        ("rust_direct", "src/lib.rs", "pub fn bad(ps: &[&str]) {\n    for p in ps {\n        let _ = std::fs::read_to_string(p);\n    }\n}\n", true, false),
        ("rust_transitive", "src/lib.rs", "fn one(p: &str) -> String {\n    std::fs::read_to_string(p).unwrap_or_default()\n}\nfn two(p: &str) -> String {\n    one(p)\n}\npub fn bad(ps: &[&str]) {\n    for p in ps {\n        let _ = two(p);\n    }\n}\n", true, false),
        ("rust_beyond_hop_limit", "src/lib.rs", "fn h1(p: &str) -> String {\n    std::fs::read_to_string(p).unwrap_or_default()\n}\nfn h2(p: &str) -> String {\n    h1(p)\n}\nfn h3(p: &str) -> String {\n    h2(p)\n}\npub fn good(ps: &[&str]) {\n    for p in ps {\n        let _ = h3(p);\n    }\n}\n", false, false),
        ("rust_outside_loop", "src/lib.rs", "pub fn good(p: &str) {\n    let _ = std::fs::read_to_string(p);\n}\n", false, false),
        ("python_subprocess", "app/loader.py", "import subprocess\n\ndef bad(cmds):\n    out = []\n    for c in cmds:\n        out.append(subprocess.run(c))\n    return out\n", true, false),
        ("ts_fs", "app/loader.ts", "import fs from \"fs\";\nexport function bad(ps: string[]): string[] {\n    const out: string[] = [];\n    for (const p of ps) {\n        out.push(fs.readFileSync(p, \"utf8\"));\n    }\n    return out;\n}\n", true, false),
        ("rust_fs_write", "src/lib.rs", "pub fn bad(ps: &[&str]) {\n    for p in ps {\n        let _ = std::fs::write(p, \"x\");\n    }\n}\n", true, false),
        ("rust_open_options", "src/lib.rs", "use std::fs::OpenOptions;\npub fn bad(ps: &[&str], opts: &OpenOptions) {\n    for p in ps {\n        let _ = OpenOptions::open(&opts, p);\n    }\n}\n", true, false),
        ("rust_command_new_imported", "src/lib.rs", "use std::process::Command;\npub fn bad(cmds: &[&str]) {\n    for c in cmds {\n        let _ = Command::new(c);\n    }\n}\n", true, false),
        ("rust_two_calls_same_line_in_loop", "src/lib.rs", "pub fn unknown(a: &str, b: &str) {\n    for _ in 0..2 {\n        let _ = (std::fs::write(a, \"x\"), std::fs::write(b, \"y\"));\n    }\n}\n", true, false),
    ];
    let policy = WorkspacePathPolicy::default();
    for (name, path, code, flagged, partial) in rows {
        let ws = Workspace::with_files(&[(path, "")]);
        ws.write(path, code);
        ws.seed_git().unwrap();
        ws.build();
        let session =
            LockedCodeMapSession::open_strict_readonly_snapshot(&ws.db(), ws.root(), None).unwrap();
        let live = evaluate_edit_pulse(
            Some(session.reader()),
            &EditPulseRequest {
                workspace_root: ws.root(),
                paths: &[path.into()],
                architecture: None,
                policy: &policy,
                git_baseline: None,
                adapter: None,
                link_fn: Some(acdd_code::linker::link_compact_with_typed_registry),
            },
        )
        .unwrap();
        let live_lines: Vec<usize> = (live.findings.iter())
            .filter(|f| f.kind == "rule" && f.message.contains("perf.no_io_in_loop"))
            .map(|f| f.line)
            .collect();
        let page =
            QueryOptions::resolve(&ResponsePolicy::default(), Some(100), 0, None, None).unwrap();
        let persisted = serde_json::to_value(
            session
                .reader()
                .run_lint_with_diff(
                    &LintRequest {
                        target: None,
                        paths: None,
                        categories: Some(LintCategory::ALL),
                        rule_ids: Some(&["perf.no_io_in_loop".to_owned()]),
                        minimum_severity: Some(LintSeverity::Warn),
                        architecture: None,
                        workspace_root: Some(ws.root()),
                        page: &page,
                    },
                    None,
                )
                .unwrap(),
        )
        .unwrap();
        let persisted_lines: Vec<usize> = persisted["items"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|i| usize::try_from(i["line"].as_u64()?).ok())
            .collect();
        assert_eq!(
            live_lines.is_empty(),
            !flagged,
            "{name}: live {:?}",
            live.findings
        );
        assert_eq!(
            persisted.to_string().contains("partial coverage"),
            partial,
            "{name}: persisted lint partial-coverage note: {persisted}"
        );
        assert_eq!(
            live_lines, persisted_lines,
            "{name}: live pulse must match persisted lint"
        );
    }
}
