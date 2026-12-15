use super::*;
use acdd_index::db::reader::SelectorError;

#[test]
fn scoped_selector_resolves_matching_symbol() {
    let conn = search_and_paging::search_workspace().open();
    let result = reader::inspect_paged_with_path(
        &conn,
        "admit",
        Some("pkg/service.py"),
        false,
        &options(10),
    )
    .unwrap();
    assert_eq!(result["node"]["name"], "admit");
}

#[test]
fn selector_colon_scoped_suffix_and_one_hop_imports() {
    let workspace = Workspace::new();
    workspace.write(
        "src/engine.rs",
        "pub struct Engine;\nimpl Engine {\n    pub fn run(&self) -> usize { 1 }\n}\npub struct OtherEngine;\nimpl OtherEngine {\n    pub fn run(&self) -> usize { 2 }\n}\n",
    );
    workspace.write(
        "pkg/provider.py",
        "def helper():\n    return 42\n\ndef local_wins():\n    return 'provider'\n",
    );
    workspace.write(
        "pkg/barrel.py",
        "from pkg.provider import helper\n\ndef _private_sibling():\n    return 0\n",
    );
    workspace.write("pkg/barrel_consumer.py", "from pkg.barrel import helper\n");
    workspace.write(
        "pkg/consumer.py",
        "from pkg.provider import helper, local_wins\n\ndef local_wins():\n    return 'consumer'\n",
    );
    workspace.write("pkg/dup_a.py", "def clash():\n    return 'a'\n");
    workspace.write("pkg/dup_b.py", "def clash():\n    return 'b'\n");
    workspace.write(
        "pkg/ambig.py",
        "from pkg.dup_a import clash as clash_a\nfrom pkg.dup_b import clash as clash_b\n",
    );
    workspace.build();
    let conn = workspace.open();

    // Table-driven positive resolution matrix: Type::method, scoped suffix, path-qualified, 1-hop import & barrel re-export, local precedence
    for (selector, path, expected_path, expected_name) in [
        ("Engine::run", None, "src/engine.rs", "run"),
        ("Engine::run", Some("src/engine.rs"), "src/engine.rs", "run"),
        ("Engine.run", Some("src/engine.rs"), "src/engine.rs", "run"),
        ("src/engine.rs:Engine::run", None, "src/engine.rs", "run"),
        ("src/engine.rs::Engine::run", None, "src/engine.rs", "run"),
        (
            "helper",
            Some("pkg/consumer.py"),
            "pkg/provider.py",
            "helper",
        ),
        ("helper", Some("pkg/barrel.py"), "pkg/provider.py", "helper"),
        (
            "helper",
            Some("pkg/barrel_consumer.py"),
            "pkg/provider.py",
            "helper",
        ),
        (
            "local_wins",
            Some("pkg/consumer.py"),
            "pkg/consumer.py",
            "local_wins",
        ),
    ] {
        let inspected = reader::inspect_paged_with_path(&conn, selector, path, false, &options(10))
            .unwrap_or_else(|err| panic!("selector={selector:?} path={path:?} failed: {err}"));
        assert_eq!(
            inspected["node"]["path"], expected_path,
            "selector={selector:?} path={path:?}"
        );
        assert_eq!(
            inspected["node"]["name"], expected_name,
            "selector={selector:?} path={path:?}"
        );
    }

    for (selector, path) in [
        ("ngine::run", "src/engine.rs"),
        ("_private_sibling", "pkg/barrel_consumer.py"),
        ("local_wins", "pkg/barrel.py"),
    ] {
        let error =
            reader::inspect_paged_with_path(&conn, selector, Some(path), false, &options(10))
                .unwrap_err();
        assert!(
            matches!(
                error.downcast_ref::<SelectorError>(),
                Some(SelectorError::NotFound { .. })
            ),
            "unexpected result for {selector} in {path}: {error}"
        );
    }

    // 1-hop imported/re-exported ambiguity must fail closed with SelectorError::Ambiguous
    let ambig_err =
        reader::inspect_paged_with_path(&conn, "clash", Some("pkg/ambig.py"), false, &options(10))
            .unwrap_err();
    let Some(SelectorError::Ambiguous { candidates, .. }) =
        ambig_err.downcast_ref::<SelectorError>()
    else {
        panic!("expected SelectorError::Ambiguous for 1-hop clash, got: {ambig_err}");
    };
    let candidate_paths: std::collections::BTreeSet<&str> =
        candidates.iter().map(|c| c.path.as_str()).collect();
    assert_eq!(
        candidate_paths,
        ["pkg/dup_a.py", "pkg/dup_b.py"].into_iter().collect()
    );
}

#[test]
fn design_depth_lints_matrix() {
    use acdd_core::config::load_adapter;
    use acdd_core::errors::ErrorCode;
    use acdd_core::lint::{ArchitectureConfig, LintAllowEntry, LintAllowFile, LintCategory};
    use acdd_index::db::lint::{allow, enforced_invariant_ids, run_lint_with_diff, LintRequest};

    // 1. Clean fixture: acyclic modules, deep module, <= 15 source files + non-source docs, test-only cycles.
    let clean = Workspace::new();
    clean.write(
        "pkg/deep.py",
        "def public_entry():\n    return _h1() + _h2()\n\ndef _h1():\n    return 1\n\ndef _h2():\n    return 2\n",
    );
    clean.write(
        "pkg/caller.py",
        "from pkg.deep import public_entry\n\ndef run():\n    return public_entry()\n",
    );
    for i in 0..13 {
        clean.write(format!("pkg/extra_{i:02}.py"), "def ok():\n    return 1\n");
    }
    for i in 0..5 {
        clean.write(format!("pkg/note_{i:02}.md"), "# Doc\n");
    }
    clean.write(
        "tests/test_cycle.py",
        "def t1():\n    return t2()\n\ndef t2():\n    return t1()\n",
    );
    clean.build();
    let clean_conn = clean.open();
    let clean_res = run_lint_with_diff(
        &clean_conn,
        &LintRequest {
            target: None,
            paths: None,
            categories: Some(&[LintCategory::Arch]),
            rule_ids: None,
            minimum_severity: None,
            architecture: Some(&ArchitectureConfig::default()),
            workspace_root: Some(clean.root()),
            page: &options(50),
        },
        None,
    )
    .unwrap();
    let clean_items = clean_res["items"].as_array().unwrap();
    assert!(
        !clean_items.iter().any(|v| v["rule_id"]
            .as_str()
            .unwrap_or("")
            .starts_with("arch.design_depth.")),
        "clean fixture should have 0 design-depth findings, got: {clean_items:?}"
    );

    // 2. Positive + boundary fixture: tangle (cross-module & intra-module > threshold),
    //    shallow_module (> 7 shown, hidden <= shown), wide_directory (16 source entries),
    //    and field_leak (own method ignored vs cross-type mutates fired).
    let ws = Workspace::new();
    // Cross-module tangle: mod_a <-> mod_b
    ws.write(
        "app/mod_a.py",
        "from app.mod_b import ping_b\n\ndef ping_a():\n    return ping_b()\n",
    );
    ws.write(
        "app/mod_b.py",
        "from app.mod_a import ping_a\n\ndef ping_b():\n    return ping_a()\n",
    );
    // Intra-module small 2-cycle (should NOT trigger default tangle_max_members=7)
    ws.write(
        "app/small_rec.py",
        "def r1():\n    return r2()\n\ndef r2():\n    return r1()\n",
    );
    // Intra-module peer ring above the member limit stays a tangle: no dispatcher hides it
    let ring: String = (0..8)
        .map(|i| format!("def p{i}():\n    return p{}()\n\n", (i + 1) % 8))
        .collect();
    ws.write("app/peer_ring.py", &ring);
    // Shallow module: 8 externally called functions, 0 hidden
    let mut shallow_src = String::new();
    let mut caller_imports = Vec::new();
    let mut caller_body = String::new();
    for i in 0..8 {
        shallow_src.push_str(&format!("def api_{i}():\n    return {i}\n\n"));
        caller_imports.push(format!("api_{i}"));
        caller_body.push_str(&format!("    total += api_{i}()\n"));
    }
    ws.write("app/shallow.py", &shallow_src);
    // Two caller modules: a module called from one module only is a sole-caller split.
    let shallow_caller = format!(
        "from app.shallow import {}\n\ndef use_all():\n    total = 0\n{caller_body}    return total\n",
        caller_imports.join(", ")
    );
    ws.write("app/consumer.py", &shallow_caller);
    ws.write("app/report.py", &shallow_caller);
    // Type API: 8 externally called methods of a class declared in the same file are type
    // surface, not module behavior, so the file must not be reported as shallow.
    let mut type_src = String::from("class Api:\n");
    let mut type_calls = String::new();
    for i in 0..8 {
        type_src.push_str(&format!("    def op_{i}(self):\n        return {i}\n\n"));
        type_calls.push_str(&format!("    total += api.op_{i}()\n"));
    }
    ws.write("app/type_api.py", &type_src);
    let type_caller = format!(
        "from app.type_api import Api\n\ndef use_type(api: Api):\n    total = 0\n{type_calls}    return total\n"
    );
    ws.write("app/type_consumer.py", &type_caller);
    ws.write("app/type_report.py", &type_caller);
    // Wide directory: 16 source files in wide/ (plus 3 markdown files ignored)
    for i in 0..16 {
        ws.write(format!("wide/f_{i:02}.py"), "def f():\n    return 1\n");
    }
    for i in 0..3 {
        ws.write(format!("wide/doc_{i}.md"), "# ignored\n");
    }
    // Field leak fixture: struct + own method + external caller
    ws.write(
        "app/account.py",
        "class Account:\n    balance = 0\n    def deposit(self, n):\n        self.balance += n\n\ndef external_corrupt(acc):\n    acc.balance = -1\n",
    );
    ws.build();
    let conn = ws.open();
    let arch_cfg = acdd_core::config::lint_file::architecture_from_lint_yaml(&[(
        "t.yaml",
        "settings:\n  arch.design_depth.tangle:\n    invariant: INV-DESIGN-DEPTH-LINTS\n",
    )])
    .unwrap();
    let res = run_lint_with_diff(
        &conn,
        &LintRequest {
            target: None,
            paths: None,
            categories: Some(&[LintCategory::Arch]),
            rule_ids: None,
            minimum_severity: None,
            architecture: Some(&arch_cfg),
            workspace_root: Some(ws.root()),
            page: &options(50),
        },
        None,
    )
    .unwrap();
    let items = res["items"].as_array().unwrap();
    let rule_ids: BTreeSet<&str> = items.iter().filter_map(|v| v["rule_id"].as_str()).collect();
    assert!(
        rule_ids.contains("arch.design_depth.tangle"),
        "missing tangle: {items:?}"
    );
    let shallow_paths: BTreeSet<&str> = items
        .iter()
        .filter(|v| v["rule_id"] == "arch.design_depth.shallow_module")
        .filter_map(|v| v["path"].as_str())
        .collect();
    assert!(
        shallow_paths.contains("app/shallow.py"),
        "missing shallow_module for free-function facade: {items:?}"
    );
    assert!(
        !shallow_paths.contains("app/type_api.py"),
        "same-file type methods must not count as shown behavior: {items:?}"
    );
    assert!(
        rule_ids.contains("arch.design_depth.wide_directory"),
        "missing wide_directory: {items:?}"
    );
    assert!(
        !items.iter().any(|v| {
            v["rule_id"] == "arch.design_depth.tangle" && v["path"] == "app/small_rec.py"
        }),
        "2-symbol intra-module cycle should not trigger tangle: {items:?}"
    );
    assert!(
        items.iter().any(|v| {
            v["rule_id"] == "arch.design_depth.tangle" && v["path"] == "app/peer_ring.py"
        }),
        "8-function peer ring must stay a tangle: {items:?}"
    );
    assert!(
        !items
            .iter()
            .any(|v| v["rule_id"] == "arch.design_depth.field_leak"),
        "own-method / class-init mutates must not trigger field_leak: {items:?}"
    );

    // 3. Disablement by exact id + threshold override + allow-baseline suppression.
    let disabled_cfg = acdd_core::config::lint_file::architecture_from_lint_yaml(&[(
        "t.yaml",
        "settings:\n  arch.design_depth.tangle:\n    enabled: false\n  arch.design_depth.shallow_module:\n    enabled: false\n  arch.design_depth.wide_directory:\n    max_entries: 16\n  arch.design_depth.field_leak:\n    enabled: false\n",
    )])
    .unwrap();
    let disabled_res = run_lint_with_diff(
        &conn,
        &LintRequest {
            target: None,
            paths: None,
            categories: Some(&[LintCategory::Arch]),
            rule_ids: None,
            minimum_severity: None,
            architecture: Some(&disabled_cfg),
            workspace_root: Some(ws.root()),
            page: &options(50),
        },
        None,
    )
    .unwrap();
    assert_eq!(disabled_res["items"].as_array().unwrap().len(), 0);

    // Allow baseline suppresses accepted findings
    let allow_entries: Vec<LintAllowEntry> = items
        .iter()
        .map(|v| {
            LintAllowEntry::from_parts(
                v["rule_id"].as_str().unwrap(),
                v["path"].as_str().unwrap(),
                v["symbol"].as_str(),
                v["target"].as_str(),
            )
        })
        .collect();
    let allow_yaml = LintAllowFile::from_entries(allow_entries)
        .to_yaml()
        .unwrap();
    ws.write(".acdd/lint/allow.yaml", &allow_yaml);
    let baselined_res = run_lint_with_diff(
        &conn,
        &LintRequest {
            target: None,
            paths: None,
            categories: Some(&[LintCategory::Arch]),
            rule_ids: None,
            minimum_severity: None,
            architecture: Some(&arch_cfg),
            workspace_root: Some(ws.root()),
            page: &options(50),
        },
        None,
    )
    .unwrap();
    assert_eq!(baselined_res["items"].as_array().unwrap().len(), 0);

    // 4. Config loader: valid design_depth, invalid threshold (0), and conflict fail-closed.
    ws.write("acdd.yaml", "preset: index\nlint_dirs:\n  - .acdd/lint\n");
    ws.write(
        ".acdd/lint/design_depth.yaml",
        "settings:\n  arch.design_depth.tangle:\n    max_members: 5\n    invariant: INV-DESIGN-DEPTH-LINTS\n",
    );
    let loaded = load_adapter(ws.root(), None).unwrap();
    assert_eq!(
        loaded
            .architecture
            .settings
            .rule(acdd_core::lint::BuiltinRuleId::DesignDepthTangle)
            .limit(acdd_core::lint::RuleOption::MaxMembers),
        5
    );
    assert!(allow::load_allow_file(ws.root(), None).unwrap().is_some());

    // Invalid threshold fails closed
    ws.write(
        ".acdd/lint/design_depth.yaml",
        "settings:\n  arch.design_depth.tangle:\n    max_members: 0\n",
    );
    let zero_err = load_adapter(ws.root(), None).unwrap_err();
    assert_eq!(zero_err.code, ErrorCode::WorkflowSchemaInvalid);

    // Conflicting design_depth across two files fails closed
    ws.write(
        ".acdd/lint/design_depth.yaml",
        "settings:\n  arch.design_depth.tangle:\n    max_members: 5\n",
    );
    ws.write(
        ".acdd/lint/other.yaml",
        "settings:\n  arch.design_depth.tangle:\n    max_members: 6\n",
    );
    let conflict_err = load_adapter(ws.root(), None).unwrap_err();
    assert_eq!(conflict_err.code, ErrorCode::WorkflowSchemaInvalid);

    // Empty invariant binding fails closed through the same settings validation.
    let empty_inv = acdd_core::config::lint_file::architecture_from_lint_yaml(&[(
        "t.yaml",
        "settings:\n  arch.design_depth.tangle:\n    invariant: \"   \"\n",
    )]);
    assert_eq!(
        empty_inv.unwrap_err().code,
        ErrorCode::WorkflowSchemaInvalid
    );
    enforced_invariant_ids(&conn, &[]).unwrap();
    drop(conn);

    // 5. Unconditional field_leak seam check: inject cross-type mutates edge into a writable handle
    //    and assert external caller fires at line 7 while own method (line 4) and class init (line 2) stay ignored.
    let rw_conn = rusqlite::Connection::open(ws.db_path()).unwrap();
    let node_hash_by_name = |name: &str, kind: &str| -> i64 {
        rw_conn
            .query_row(
                "SELECT n.node_hash
                 FROM nodes n
                 JOIN path_dictionary p ON p.path_id = n.path_id
                 WHERE p.path = 'app/account.py' AND n.name = ?1 AND n.kind = ?2",
                [name, kind],
                |r| r.get(0),
            )
            .unwrap_or_else(|e| panic!("missing {kind} '{name}' in app/account.py: {e}"))
    };
    let ch = node_hash_by_name("external_corrupt", "function");
    let oh = node_hash_by_name("deposit", "method");
    let fh = node_hash_by_name("balance", "field");
    let mutates_path_id: i64 = rw_conn
        .query_row(
            "SELECT path_id FROM path_dictionary WHERE path = 'app/account.py'",
            [],
            |r| r.get(0),
        )
        .unwrap();
    let conf_id: i64 = rw_conn
        .query_row(
            "SELECT evidence_id FROM coverage_evidence LIMIT 1",
            [],
            |r| r.get(0),
        )
        .unwrap();
    rw_conn
        .execute(
            "INSERT OR IGNORE INTO edges (src_hash, dst_hash, kind, path_id, line, confidence_id, evidence_id, occurrence_count)
             VALUES (?1, ?2, 'mutates', ?3, 7, ?4, ?4, 1), (?5, ?2, 'mutates', ?3, 4, ?4, ?4, 1)",
            rusqlite::params![ch, fh, mutates_path_id, conf_id, oh],
        )
        .unwrap();
    let mutates_count: i64 = rw_conn
        .query_row(
            "SELECT COUNT(*) FROM edges WHERE dst_hash = ?1 AND kind = 'mutates' AND src_hash IN (?2, ?3)",
            rusqlite::params![fh, ch, oh],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(mutates_count, 2);
    let leak_res = run_lint_with_diff(
        &rw_conn,
        &LintRequest {
            target: None,
            paths: None,
            categories: Some(&[LintCategory::Arch]),
            rule_ids: Some(&["arch.design_depth.field_leak".to_owned()]),
            minimum_severity: None,
            architecture: Some(&arch_cfg),
            workspace_root: Some(ws.root()),
            page: &options(50),
        },
        None,
    )
    .unwrap();
    let leaks = leak_res["items"].as_array().unwrap();
    assert_eq!(
        leaks.len(),
        1,
        "expected only external caller field_leak: {leaks:?}"
    );
    assert_eq!(leaks[0]["line"], 7);
}

#[test]
fn builtin_universal_rule_pack_matrix() {
    use acdd_core::config::load_adapter;
    use acdd_core::lint::{ArchitectureConfig, LintCategory};
    use acdd_index::db::lint::{eval_rules, run_lint_with_diff, LintRequest, RuleEvalRequest};

    // 1. Workspace without .acdd/lint: embedded pass_through, test_only_param, and
    //    cognitive_complexity_exceeded run with defaults, while generated/stub files
    //    are excluded from wide_directory and shallow_module.
    let ws = Workspace::new();
    ws.write(
        "app/service.py",
        "def inner(x):\n    return x + 1\n\n\
         def wrapper(x):\n    return inner(x)\n\n\
         def compute(x, test_hook=None):\n    return x * 2\n\n\
         def shared(x, hook=None):\n    return x + 3\n\n\
         def prod_caller():\n    return compute(1) + shared(2, hook=lambda: 0)\n",
    );
    ws.write(
        "tests/test_service.py",
        "from app.service import compute, shared\n\n\
         def test_compute():\n    return compute(1, test_hook=lambda: 9)\n\n\
         def test_shared():\n    return shared(2, hook=lambda: 1)\n",
    );
    // Generated directory (16 generated files -> excluded from wide_directory)
    for i in 0..16 {
        ws.write(
            format!("generated/g_{i:02}.py"),
            "# @generated DO NOT EDIT\ndef g():\n    return 1\n",
        );
    }
    // Stub file with 8 declarations -> excluded from shallow_module & wide_directory
    let mut stub_src = String::new();
    for i in 0..8 {
        stub_src.push_str(&format!("def stub_{i}() -> int: ...\n"));
    }
    ws.write("app/stubs.pyi", &stub_src);
    ws.build();
    let conn = ws.open();

    let default_res = run_lint_with_diff(
        &conn,
        &LintRequest {
            target: None,
            paths: None,
            categories: Some(&[LintCategory::Arch, LintCategory::Syntax]),
            rule_ids: None,
            minimum_severity: None,
            architecture: None,
            workspace_root: Some(ws.root()),
            page: &options(50),
        },
        None,
    )
    .unwrap();
    let items = default_res["items"].as_array().unwrap();
    let rule_ids: Vec<&str> = items.iter().filter_map(|v| v["rule_id"].as_str()).collect();
    assert!(
        rule_ids.contains(&"arch.design_depth.pass_through"),
        "expected pass_through without .acdd/lint: {items:?}"
    );
    assert!(
        rule_ids.contains(&"arch.design_depth.test_only_param"),
        "expected test_only_param without .acdd/lint: {items:?}"
    );
    assert!(
        items
            .iter()
            .filter(|v| v["rule_id"] == "arch.design_depth.pass_through")
            .all(|v| v["invariant"] == "INV-BUILTIN-RULE-PACK"),
        "universal pack rules carry the pack invariant: {items:?}"
    );
    // shared's `hook` is passed in both prod and tests -> must NOT be flagged
    assert!(
        !items.iter().any(|v| {
            v["rule_id"] == "arch.design_depth.test_only_param" && v["target"] == "hook"
        }),
        "shared parameter passed in prod+test must not be flagged: {items:?}"
    );
    // Generated dir & stub file must not trigger wide_directory or shallow_module
    assert!(
        !rule_ids.contains(&"arch.design_depth.wide_directory"),
        "generated/stub files must be excluded from wide_directory: {items:?}"
    );
    assert!(
        !rule_ids.contains(&"arch.design_depth.shallow_module"),
        "stub file must be excluded from shallow_module: {items:?}"
    );

    // 1b. Zero-config: every emitted design-depth finding carries the invariant `--list-rules` shows.
    let inv_ws = Workspace::new();
    for i in 0..16 {
        inv_ws.write(format!("wide/f_{i:02}.py"), "def f():\n    return 1\n");
    }
    let api: String = (0..8)
        .map(|i| format!("def api_{i}():\n    return {i}\n"))
        .collect();
    let calls: String = (0..8).map(|i| format!("    t += api_{i}()\n")).collect();
    let names = (0..8)
        .map(|i| format!("api_{i}"))
        .collect::<Vec<_>>()
        .join(", ");
    inv_ws.write("app/shallow.py", &api);
    let shallow_caller = format!(
        "from app.shallow import {names}\ndef use_all():\n    t = 0\n{calls}    return t\n"
    );
    inv_ws.write("app/consumer.py", &shallow_caller);
    inv_ws.write("app/report.py", &shallow_caller);
    inv_ws.write(
        "app/ta.py",
        "from app.tb import pong\ndef ping():\n    return pong()\n",
    );
    inv_ws.write(
        "app/tb.py",
        "from app.ta import ping\ndef pong():\n    return ping()\n",
    );
    inv_ws.write(
        "app/account.py",
        "class Account:\n    balance = 0\ndef reset(a: Account):\n    a.balance = 0\n",
    );
    inv_ws.write(
        "app/wrap.py",
        "def inner(x):\n    return x + 1\ndef wrapper(x):\n    return inner(x)\n\
         def compute(x, test_hook=None):\n    return x\ndef prod():\n    return compute(1)\n",
    );
    inv_ws.write(
        "tests/test_wrap.py",
        "from app.wrap import compute\ndef test_c():\n    return compute(1, test_hook=lambda: 0)\n",
    );
    inv_ws.build();
    let inv_conn = inv_ws.open();
    let inv_res = run_lint_with_diff(
        &inv_conn,
        &LintRequest {
            target: None,
            paths: None,
            categories: Some(&[LintCategory::Arch]),
            rule_ids: None,
            minimum_severity: None,
            architecture: None,
            workspace_root: Some(inv_ws.root()),
            page: &options(100),
        },
        None,
    )
    .unwrap();
    let catalog = acdd_index::db::lint::rule_catalog(None, None, None, None, None).unwrap();
    let inv_items = inv_res["items"].as_array().unwrap();
    for rule in [
        "field_leak",
        "tangle",
        "shallow_module",
        "wide_directory",
        "pass_through",
        "test_only_param",
    ] {
        let id = format!("arch.design_depth.{rule}");
        let want = catalog
            .rules
            .iter()
            .find(|r| r.id == id)
            .and_then(|r| r.invariant.clone())
            .expect("catalog invariant");
        let hits: Vec<_> = inv_items.iter().filter(|v| v["rule_id"] == id).collect();
        assert!(!hits.is_empty(), "{id} must emit: {inv_items:?}");
        assert!(
            hits.iter().all(|v| v["invariant"] == want.as_str()),
            "{id} emitted invariant must equal catalog {want}: {hits:?}"
        );
    }

    // 2. Disabling one embedded rule id in .acdd/lint silences it while others stay active.
    ws.write("acdd.yaml", "preset: index\nlint_dirs:\n  - .acdd/lint\n");
    ws.write(
        ".acdd/lint/rules.yaml",
        "settings:\n  arch.design_depth.pass_through:\n    enabled: false\n",
    );
    let loaded = load_adapter(ws.root(), None).unwrap();
    let disabled_res = run_lint_with_diff(
        &conn,
        &LintRequest {
            target: None,
            paths: None,
            categories: Some(&[LintCategory::Arch, LintCategory::Syntax]),
            rule_ids: None,
            minimum_severity: None,
            architecture: Some(&loaded.architecture),
            workspace_root: Some(ws.root()),
            page: &options(50),
        },
        None,
    )
    .unwrap();
    let disabled_ids: Vec<&str> = disabled_res["items"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(|v| v["rule_id"].as_str())
        .collect();
    assert!(
        !disabled_ids.contains(&"arch.design_depth.pass_through"),
        "disabled embedded rule must be silent: {disabled_ids:?}"
    );
    assert!(
        disabled_ids.contains(&"arch.design_depth.test_only_param"),
        "other embedded rules must remain active: {disabled_ids:?}"
    );

    // 3. Per-function cognitive complexity Git-baseline ratchet:
    //    unchanged over-limit function in HEAD does not fail; increased complexity reports.
    let git_ws = Workspace::new();
    let mut nested_v1 = String::from("def heavy(items):\n    total = 0\n");
    for i in 0..7 {
        let indent = "    ".repeat(i + 1);
        nested_v1.push_str(&format!("{indent}if items:\n"));
    }
    nested_v1.push_str(&format!(
        "{}total += 1\n    return total\n",
        "    ".repeat(8)
    ));
    git_ws.write("app/heavy.py", &nested_v1);
    let run_git = |args: &[&str]| {
        let out = acdd_core::git::git_command(git_ws.root(), args).unwrap();
        assert!(
            out.status.success(),
            "git {args:?} failed: {}",
            String::from_utf8_lossy(&out.stderr)
        );
    };
    run_git(&["init"]);
    run_git(&["config", "user.email", "test@example.com"]);
    run_git(&["config", "user.name", "Test"]);
    run_git(&["config", "commit.gpgsign", "false"]);
    run_git(&["add", "app/heavy.py"]);
    run_git(&["commit", "-m", "baseline"]);
    git_ws.build();
    let git_conn = git_ws.open();
    let unchanged_res = run_lint_with_diff(
        &git_conn,
        &LintRequest {
            target: None,
            paths: None,
            categories: Some(&[LintCategory::Syntax]),
            rule_ids: None,
            minimum_severity: None,
            architecture: Some(&ArchitectureConfig::default()),
            workspace_root: Some(git_ws.root()),
            page: &options(50),
        },
        None,
    )
    .unwrap();
    assert!(
        !unchanged_res["items"]
            .as_array()
            .unwrap()
            .iter()
            .any(|v| v["rule_id"] == "syntax.cognitive_complexity_exceeded"),
        "unchanged baseline complexity must not fail ratchet: {unchanged_res:?}"
    );
    drop(git_conn);

    // Increase complexity past baseline -> ratchet must report.
    let mut nested_v2 = String::from("def heavy(items):\n    total = 0\n");
    for i in 0..8 {
        let indent = "    ".repeat(i + 1);
        nested_v2.push_str(&format!("{indent}if items:\n"));
    }
    nested_v2.push_str(&format!(
        "{}total += 1\n    return total\n",
        "    ".repeat(9)
    ));
    git_ws.write("app/heavy.py", &nested_v2);
    git_ws.build();
    let git_conn2 = git_ws.open();
    let regressed_res = run_lint_with_diff(
        &git_conn2,
        &LintRequest {
            target: None,
            paths: None,
            categories: Some(&[LintCategory::Syntax]),
            rule_ids: None,
            minimum_severity: None,
            architecture: Some(&ArchitectureConfig::default()),
            workspace_root: Some(git_ws.root()),
            page: &options(50),
        },
        None,
    )
    .unwrap();
    assert!(
        regressed_res["items"]
            .as_array()
            .unwrap()
            .iter()
            .any(|v| v["rule_id"] == "syntax.cognitive_complexity_exceeded"),
        "increased complexity past baseline must fail ratchet: {regressed_res:?}"
    );

    // 4. Embedded universal rule fixtures pass `eval_rules`.
    let reader = acdd_index::db::CodeMapReader::open(&ws.db_path(), ws.root()).unwrap();
    let eval_res = eval_rules(&RuleEvalRequest {
        reader: Some(&reader),
        architecture: Some(&ArchitectureConfig::default()),
        rule_ids: None,
        link_fn: acdd_index::linker::link_compact_with_typed_registry,
    })
    .unwrap();
    assert_eq!(
        eval_res["summary"]["errors"], 0,
        "all embedded rule fixtures must pass: {eval_res:?}"
    );
    assert!(eval_res["summary"]["rules_evaluated"].as_u64().unwrap() >= 7);
}

#[test]
fn complexity_ceiling_overrides_baseline_matrix() {
    use acdd_core::lint::LintCategory;
    use acdd_index::db::lint::{
        eval_rules, run_lint_with_diff, LintDiffContext, LintRequest, RuleEvalRequest,
    };

    // Unchanged callable of complexity 28 committed at HEAD (default limit 20).
    let ws = Workspace::new();
    let mut heavy = String::from("def heavy(items):\n    total = 0\n");
    for i in 0..7 {
        heavy.push_str(&format!("{}if items:\n", "    ".repeat(i + 1)));
    }
    heavy.push_str(&format!(
        "{}total += 1\n    return total\n",
        "    ".repeat(8)
    ));
    ws.write("app/heavy.py", &heavy);
    for args in [
        &["init"][..],
        &["config", "user.email", "test@example.com"],
        &["config", "user.name", "Test"],
        &["config", "commit.gpgsign", "false"],
        &["add", "app/heavy.py"],
        &["commit", "-m", "baseline"],
    ] {
        assert!(acdd_core::git::git_command(ws.root(), args)
            .unwrap()
            .status
            .success());
    }
    ws.build();
    let conn = ws.open();
    let arch = |ceiling: Option<usize>| {
        let yaml = ceiling.map_or(String::new(), |c| {
            format!("settings:\n  syntax.cognitive_complexity_exceeded:\n    max_cognitive_complexity_ceiling: {c}\n")
        });
        acdd_core::config::lint_file::architecture_from_lint_yaml(&[("t.yaml", &yaml)]).unwrap()
    };
    let reported = |ceiling: Option<usize>, no_baseline: bool| {
        let architecture = arch(ceiling);
        let res = run_lint_with_diff(
            &conn,
            &LintRequest {
                target: None,
                paths: None,
                categories: Some(&[LintCategory::Syntax]),
                rule_ids: None,
                minimum_severity: None,
                architecture: Some(&architecture),
                workspace_root: Some(ws.root()),
                page: &options(50),
            },
            Some(&LintDiffContext {
                no_baseline,
                ..Default::default()
            }),
        )
        .unwrap();
        res["items"]
            .as_array()
            .unwrap()
            .iter()
            .filter(|v| v["rule_id"] == "syntax.cognitive_complexity_exceeded")
            .map(|v| {
                (
                    v["severity"].as_str().unwrap().to_owned(),
                    v["message"].as_str().unwrap().to_owned(),
                )
            })
            .collect::<Vec<_>>()
    };
    // (ceiling, no_baseline, reported): ratchet band suppresses; ceiling and no_baseline report.
    for (ceiling, no_baseline, expect) in [
        (None, false, 0),
        (Some(60), false, 0),
        (Some(28), false, 0),
        (Some(27), false, 1),
        (Some(20), false, 1),
        (None, true, 1),
        (Some(60), true, 1),
    ] {
        let items = reported(ceiling, no_baseline);
        assert_eq!(
            items.len(),
            expect,
            "ceiling={ceiling:?} no_baseline={no_baseline}"
        );
        if let Some((severity, message)) = items.first().filter(|_| ceiling.is_some_and(|c| c < 28))
        {
            assert_eq!(severity, "warn");
            assert!(
                message.contains(&format!("ceiling {}", ceiling.unwrap())),
                "{message}"
            );
        }
    }

    // Embedded fixtures prove ceiling-overrides-baseline and the in-band ratchet in memory.
    let reader = acdd_index::db::CodeMapReader::open(&ws.db_path(), ws.root()).unwrap();
    let rule_ids = ["syntax.cognitive_complexity_exceeded".to_owned()];
    for (ceiling, fixtures) in [(None, 3), (Some(60), 5), (Some(20), 4)] {
        let res = eval_rules(&RuleEvalRequest {
            reader: Some(&reader),
            architecture: Some(&arch(ceiling)),
            rule_ids: Some(&rule_ids),
            link_fn: acdd_index::linker::link_compact_with_typed_registry,
        })
        .unwrap();
        assert_eq!(
            res["summary"]["fixtures_total"], fixtures,
            "{ceiling:?}: {res:?}"
        );
        assert_eq!(res["summary"]["errors"], 0, "{ceiling:?}: {res:?}");
    }
}

#[test]
fn field_leak_flags_external_typed_writes_and_excludes_owner_methods_across_languages() {
    use acdd_core::lint::{ArchitectureConfig, LintCategory};
    use acdd_index::db::lint::{run_lint_with_diff, LintRequest};

    let ws = Workspace::new();
    ws.write(
        "app/account.rs",
        "pub struct Row { pub n: i64 }\n\
         #[derive(Clone, Copy)]\npub struct CopyRow { pub n: i64 }\n\
         pub struct ReadOnlyMap;\nimpl ReadOnlyMap { pub fn or_insert(&self, n: i64) -> i64 { n } }\n\
         pub struct Local { pub cell: std::cell::Cell<i64>, pub armed: i64 }\n\
         pub struct Account { pub balance: i64, pub items: Vec<i64>, pub rows: Vec<Row>, pub row: CopyRow, pub copies: Vec<CopyRow>, pub counts: std::collections::HashMap<i64, i64>, pub cache: ReadOnlyMap, pub cell: std::cell::Cell<i64>, pub armed: i64, pub first: i64, pub second: i64, pub third: i64 }\n\
         impl Account {\n    pub fn deposit(&mut self, n: i64) { self.balance += n; self.items.push(n); }\n}\n\
         pub fn plain(a: &mut Account) { a.balance = 1; }\n\
         pub fn borrow(a: &mut Account) { let r = &mut a.balance; *r += 1; }\n\
         pub fn indexed(a: &mut Account) { a.items[0] = 1; }\n\
         pub fn method(a: &mut Account) { a.items.push(2); }\n\
         pub fn accessor(a: &mut Account) { a.rows.get_mut(0).unwrap().n = 1; }\n\
         pub fn alias(a: &mut Account) { let d = a.rows.get_mut(0).unwrap(); d.n = 1; }\n\
         pub fn element(a: &mut Account) { for r in a.rows.iter_mut() { r.n = 1; } }\n\
         pub fn reborrow(a: &mut Account) { let _ = a.rows.iter_mut(); }\n\
         pub fn rebound(a: &mut Account) { let a = Account::default(); a.balance = 1; }\n\
         pub fn guard(a: &Account, o: Option<Local>) { a.cell.set(1); match o { Some(mut a) if { a.cell.set(9); true } => { a.armed = 2; } _ => {} } }\n\
         pub fn owned_copy(a: &mut Account) { let mut local = a.row; local.n = 1; let r = a.copies.get_mut(0).unwrap(); let mut copied = *r; copied.n = 2; let mut paren = (*r); paren.n = 4; let mut nested = ((*r)); nested.n = 5; let mut blk = { *r }; blk.n = 6; for x in a.copies.iter_mut() { let mut c = *x; c.n = 3; } }\n\
         pub fn reassigned(a: &mut Account) { let mut x = a.rows.first_mut().unwrap(); x.n = 1; let mut d = Row { n: 0 }; x = &mut d; x.n = 2; }\n\
         pub fn entry_alias(a: &mut Account) { let e = a.counts.entry(1); e.or_insert(2); }\n\
         pub fn read_only(a: &Account) { a.cache.or_insert(1); }\n\
         pub fn take_loop(a: &mut Account) { for x in a.rows.iter_mut().take(1) { x.n = 1; } }\n\
         pub fn closure(a: &Account, l: &Local) { let f = |a: &Local| a.cell.set(1); f(l); }\n\
         pub fn block_assignment(a: &mut Account) { a.first = 1; { let mut a = Local { cell: Default::default(), armed: 0 }; a = Local { cell: Default::default(), armed: 1 }; a.armed = 2; } a.third = 3; }\n\
         pub fn enum_alias(a: &mut Account) { let it = a.rows.iter_mut().enumerate(); for (_i, x) in it { x.n = 1; } }\n\
         pub fn enum_adapter(a: &mut Account) { for (i, x) in a.rows.iter_mut().enumerate().take(1) { x.n = i as i64; } }\n\
         pub fn delayed(a: &mut Account) { a.first = 1; { let mut a: Local; a = Local { cell: Default::default(), armed: 0 }; a.armed = 2; } a.third = 3; }\n\
         pub fn enum_take(a: &mut Account) { let it = a.rows.iter_mut().enumerate(); let taken = it.take(1); for (i, x) in taken { let mut saved = i; let _ = &mut saved; x.n = 1; } }\n\
         pub fn enum_late(a: &mut Account) { let it = a.rows.iter_mut(); let indexed = it.enumerate(); for (_i, x) in indexed { x.n = 1; } }\n\
         pub fn borrowed_alias(a: &mut Account) { let r = &mut a.rows; for x in r { x.n = 1; } }\n\
         pub fn if_accessor(a: &mut Account) { if let Some(x) = a.rows.get_mut(0) { x.n = 1; } }\n\
         pub fn while_accessor(a: &mut Account) { while let Some(x) = a.rows.get_mut(0) { x.n = 1; break; } }\n\
         pub fn else_accessor(a: &mut Account) { let Some(x) = a.rows.get_mut(0) else { return }; x.n = 1; }\n\
         pub fn match_accessor(a: &mut Account) { match a.rows.get_mut(0) { Some(x) => x.n = 1, None => () } }\n\
         pub fn popped(a: &mut Account) { while let Some(mut x) = a.rows.pop() { x.n = 1; } }\n\
         pub fn read(a: &Account) -> i64 { a.balance }\n",
    );
    ws.write(
        "app/account.py",
        "class Row:\n    n: int\n\
         class Other:\n    first = 0\n\
         class Account:\n    balance = 0\n    first = 0\n    items = []\n    rows: list[Row] = []\n    def deposit(self, n):\n        self.balance += n\n        self.items.append(n)\n\
         def plain(a: Account):\n    a.balance = 1\n\
         def indexed(a: Account):\n    a.items[0] = 1\n\
         def method(a: Account):\n    a.items.append(2)\n\
         def alias(a: Account):\n    d = a.items\n    d.append(1)\n\
         def rebound(a: Account):\n    a = Account()\n    a.balance = 1\n\
         def element_alias(a: Account):\n    x = a.rows[0]\n    x.n = 1\n\
         def iterate(a: Account):\n    for x in a.rows:\n        x.n = 1\n\
         def annotation_only(a: Account):\n    a: Other\n    a.first = 1\n\
         def capture(a: Account):\n    x = a\n    def inner(a: Other):\n        x.first = 1\n    return inner\n\
         def def_shadow(a: Account):\n    a.first = 1\n    def a():\n        pass\n    a.second = 2\n\
         def untyped(a):\n    a.balance = 2\n\
         def read(a: Account):\n    return a.balance\n",
    );
    ws.write(
        "app/account.ts",
        "class Row { n = 0; }\nclass Other { first = 0; second = 0; }\n\
         class Account { balance = 0; first = 0; second = 0; third = 0; items: number[] = []; rows: Row[] = [];\n  deposit(n: number) { this.balance += n; this.items.push(n); } }\n\
         function plain(a: Account) { a.balance = 1; }\n\
         function indexed(a: Account) { a.items[0] = 1; }\n\
         function method(a: Account) { a.items.push(2); }\n\
         function alias(a: Account) { const d = a.items; d.push(1); }\n\
         function rebound(a: Account) { a = new Account(); a.balance = 1; }\n\
         function element_alias(a: Account) { const x = a.rows[0]; x.n = 1; }\n\
         function iterate(a: Account) { for (const x of a.rows) { x.n = 1; } }\n\
         function var_block(a: Account) { a.first = 1; { var a = new Other(); a.second = 2; } a.third = 3; }\n\
         function let_block(a: Account) { { let a = new Other(); a.second = 2; } a.third = 3; }\n\
         function capture(a: Account) { const x = a; return function inner(a: Other) { x.first = 1; }; }\n\
         function block_assignment(a: Account) { a.first = 1; { let a = new Other(); a = new Other(); a.second = 2; } a.third = 3; }\n\
         function class_block(a: Account) { { class a { static second = 0; } a.second = 1; } a.third = 2; }\n\
         function delayed(a: Account) { a.first = 1; { let a: Other; a = new Other(); a.second = 2; } a.third = 3; }\n\
         function for_shadow(a: Account) { for (let a = new Other(); a.first < 1; ) { a.second = 2; } a.third = 3; }\n\
         function switch_shadow(a: Account, k: number) { switch (k) { case 1: let a = new Other(); a.second = 2; } a.third = 3; }\n\
         function fn_shadow(a: Account) { { function a() {} a.second = 2; } a.third = 3; }\n\
         function abstract_shadow(a: Account) { { abstract class a { static second = 0; } a.second = 1; } a.third = 2; }\n\
         function gen_shadow(a: Account) { const run = function* (a: Other) { a.second = 2; yield 1; }; a.third = 3; return run; }\n\
         function untyped(a) { a.balance = 2; }\n\
         function read(a: Account) { return a.balance; }\n",
    );
    ws.build();
    let conn = ws.open();
    let arch_cfg = ArchitectureConfig::default();
    let res = run_lint_with_diff(
        &conn,
        &LintRequest {
            target: None,
            paths: None,
            categories: Some(&[LintCategory::Arch]),
            rule_ids: Some(&["arch.design_depth.field_leak".to_owned()]),
            minimum_severity: None,
            architecture: Some(&arch_cfg),
            workspace_root: Some(ws.root()),
            page: &options(100),
        },
        None,
    )
    .unwrap();
    // Exact (path, line, writer, field) per persisted edge: a write attributed to the wrong type or
    // the wrong binding shows up as its own row.
    let mut leaks: Vec<(String, u64, String, String)> = res["items"]
        .as_array()
        .unwrap()
        .iter()
        .map(|v| {
            let message: Vec<&str> = v["message"].as_str().unwrap().split('\'').collect();
            let path = v["path"].as_str().unwrap().to_owned();
            let line = v["line"].as_u64().unwrap();
            (path, line, message[1].to_owned(), message[3].to_owned())
        })
        .collect();
    leaks.sort();
    let expected: Vec<(String, u64, String, String)> = [
        ("app/account.py", 14, "plain", "Account.balance"),
        ("app/account.py", 16, "indexed", "Account.items"),
        ("app/account.py", 18, "method", "Account.items"),
        ("app/account.py", 21, "alias", "Account.items"),
        ("app/account.py", 27, "element_alias", "Row.n"),
        ("app/account.py", 30, "iterate", "Row.n"),
        ("app/account.py", 33, "annotation_only", "Account.first"),
        ("app/account.py", 40, "def_shadow", "Account.first"),
        ("app/account.rs", 11, "plain", "Account.balance"),
        ("app/account.rs", 12, "borrow", "Account.balance"),
        ("app/account.rs", 13, "indexed", "Account.items"),
        ("app/account.rs", 14, "method", "Account.items"),
        ("app/account.rs", 15, "accessor", "Row.n"),
        ("app/account.rs", 16, "alias", "Row.n"),
        ("app/account.rs", 17, "element", "Row.n"),
        ("app/account.rs", 20, "guard", "Account.cell"),
        ("app/account.rs", 22, "reassigned", "Row.n"),
        ("app/account.rs", 23, "entry_alias", "Account.counts"),
        ("app/account.rs", 25, "take_loop", "Row.n"),
        ("app/account.rs", 27, "block_assignment", "Account.first"),
        ("app/account.rs", 27, "block_assignment", "Account.third"),
        ("app/account.rs", 28, "enum_alias", "Row.n"),
        ("app/account.rs", 29, "enum_adapter", "Row.n"),
        ("app/account.rs", 30, "delayed", "Account.first"),
        ("app/account.rs", 30, "delayed", "Account.third"),
        ("app/account.rs", 31, "enum_take", "Row.n"),
        ("app/account.rs", 32, "enum_late", "Row.n"),
        ("app/account.rs", 33, "borrowed_alias", "Account.rows"),
        ("app/account.rs", 33, "borrowed_alias", "Row.n"),
        // A payload pattern over an accessor binds its element; an owned popped value does not.
        ("app/account.rs", 34, "if_accessor", "Row.n"),
        ("app/account.rs", 35, "while_accessor", "Row.n"),
        ("app/account.rs", 36, "else_accessor", "Row.n"),
        ("app/account.rs", 37, "match_accessor", "Row.n"),
        ("app/account.rs", 38, "popped", "Account.rows"),
        ("app/account.ts", 5, "plain", "Account.balance"),
        ("app/account.ts", 6, "indexed", "Account.items"),
        ("app/account.ts", 7, "method", "Account.items"),
        ("app/account.ts", 8, "alias", "Account.items"),
        ("app/account.ts", 10, "element_alias", "Row.n"),
        ("app/account.ts", 11, "iterate", "Row.n"),
        ("app/account.ts", 12, "var_block", "Account.first"),
        ("app/account.ts", 13, "let_block", "Account.third"),
        ("app/account.ts", 15, "block_assignment", "Account.first"),
        ("app/account.ts", 15, "block_assignment", "Account.third"),
        ("app/account.ts", 16, "class_block", "Account.third"),
        ("app/account.ts", 17, "delayed", "Account.first"),
        ("app/account.ts", 17, "delayed", "Account.third"),
        ("app/account.ts", 18, "for_shadow", "Account.third"),
        ("app/account.ts", 19, "switch_shadow", "Account.third"),
        ("app/account.ts", 20, "fn_shadow", "Account.third"),
        ("app/account.ts", 21, "abstract_shadow", "Account.third"),
        // An anonymous generator writes through its own parameter.
        ("app/account.ts", 22, "gen_shadow", "Account.third"),
        ("app/account.ts", 22, "run", "Other.second"),
    ]
    .iter()
    .map(|&(path, line, caller, field)| {
        (path.to_owned(), line, caller.to_owned(), field.to_owned())
    })
    .collect();
    assert_eq!(
        leaks, expected,
        "external typed writers only; owner methods, untyped receivers and reads stay clean: {res:#?}"
    );
    // Every persisted `mutates` occurrence with its exact target, own-type writes included, so a
    // duplicated, misattributed or leaked store cannot hide behind the per-edge lint report.
    let occurrences = crate::common::sqlite::query_strings(
        &conn,
        "SELECT sp.path || ':' || e.line || ' ' || s.name || ' -> ' || dp.path || ' ' || d.qualname
         FROM edge_occurrences e JOIN nodes s ON s.node_hash = e.src_hash
         JOIN nodes d ON d.node_hash = e.dst_hash JOIN path_dictionary sp ON sp.path_id = s.path_id
         JOIN path_dictionary dp ON dp.path_id = d.path_id
         WHERE e.kind = 'mutates' ORDER BY sp.path, e.line, s.name, d.qualname",
        [],
    );
    // Class-body stores and owner methods stay own-type; the `&mut` borrow and the store through
    // its alias are two occurrences; shadowed, rebound, copied, captured and look-alike writes
    // (`Local`, `Other`, `CopyRow`, `ReadOnlyMap`, class `a`) persist none.
    let expected = [
        "app/account.py:4 Other -> app/account.py app.account.Other.first",
        "app/account.py:6 Account -> app/account.py app.account.Account.balance",
        "app/account.py:7 Account -> app/account.py app.account.Account.first",
        "app/account.py:8 Account -> app/account.py app.account.Account.items",
        "app/account.py:9 Account -> app/account.py app.account.Account.rows",
        "app/account.py:11 deposit -> app/account.py app.account.Account.balance",
        "app/account.py:12 deposit -> app/account.py app.account.Account.items",
        "app/account.py:14 plain -> app/account.py app.account.Account.balance",
        "app/account.py:16 indexed -> app/account.py app.account.Account.items",
        "app/account.py:18 method -> app/account.py app.account.Account.items",
        "app/account.py:21 alias -> app/account.py app.account.Account.items",
        "app/account.py:27 element_alias -> app/account.py app.account.Row.n",
        "app/account.py:30 iterate -> app/account.py app.account.Row.n",
        "app/account.py:33 annotation_only -> app/account.py app.account.Account.first",
        "app/account.py:40 def_shadow -> app/account.py app.account.Account.first",
        "app/account.rs:9 deposit -> app/account.rs app.account.Account.balance",
        "app/account.rs:9 deposit -> app/account.rs app.account.Account.items",
        "app/account.rs:11 plain -> app/account.rs app.account.Account.balance",
        "app/account.rs:12 borrow -> app/account.rs app.account.Account.balance",
        "app/account.rs:12 borrow -> app/account.rs app.account.Account.balance",
        "app/account.rs:13 indexed -> app/account.rs app.account.Account.items",
        "app/account.rs:14 method -> app/account.rs app.account.Account.items",
        "app/account.rs:15 accessor -> app/account.rs app.account.Row.n",
        "app/account.rs:16 alias -> app/account.rs app.account.Row.n",
        "app/account.rs:17 element -> app/account.rs app.account.Row.n",
        "app/account.rs:20 guard -> app/account.rs app.account.Account.cell",
        "app/account.rs:22 reassigned -> app/account.rs app.account.Row.n",
        "app/account.rs:23 entry_alias -> app/account.rs app.account.Account.counts",
        "app/account.rs:25 take_loop -> app/account.rs app.account.Row.n",
        "app/account.rs:27 block_assignment -> app/account.rs app.account.Account.first",
        "app/account.rs:27 block_assignment -> app/account.rs app.account.Account.third",
        "app/account.rs:28 enum_alias -> app/account.rs app.account.Row.n",
        "app/account.rs:29 enum_adapter -> app/account.rs app.account.Row.n",
        "app/account.rs:30 delayed -> app/account.rs app.account.Account.first",
        "app/account.rs:30 delayed -> app/account.rs app.account.Account.third",
        "app/account.rs:31 enum_take -> app/account.rs app.account.Row.n",
        "app/account.rs:32 enum_late -> app/account.rs app.account.Row.n",
        "app/account.rs:33 borrowed_alias -> app/account.rs app.account.Account.rows",
        "app/account.rs:33 borrowed_alias -> app/account.rs app.account.Row.n",
        "app/account.rs:34 if_accessor -> app/account.rs app.account.Row.n",
        "app/account.rs:35 while_accessor -> app/account.rs app.account.Row.n",
        "app/account.rs:36 else_accessor -> app/account.rs app.account.Row.n",
        "app/account.rs:37 match_accessor -> app/account.rs app.account.Row.n",
        "app/account.rs:38 popped -> app/account.rs app.account.Account.rows",
        "app/account.ts:4 deposit -> app/account.ts app.account.Account.balance",
        "app/account.ts:4 deposit -> app/account.ts app.account.Account.items",
        "app/account.ts:5 plain -> app/account.ts app.account.Account.balance",
        "app/account.ts:6 indexed -> app/account.ts app.account.Account.items",
        "app/account.ts:7 method -> app/account.ts app.account.Account.items",
        "app/account.ts:8 alias -> app/account.ts app.account.Account.items",
        "app/account.ts:10 element_alias -> app/account.ts app.account.Row.n",
        "app/account.ts:11 iterate -> app/account.ts app.account.Row.n",
        "app/account.ts:12 var_block -> app/account.ts app.account.Account.first",
        "app/account.ts:13 let_block -> app/account.ts app.account.Account.third",
        "app/account.ts:15 block_assignment -> app/account.ts app.account.Account.first",
        "app/account.ts:15 block_assignment -> app/account.ts app.account.Account.third",
        "app/account.ts:16 class_block -> app/account.ts app.account.Account.third",
        "app/account.ts:17 delayed -> app/account.ts app.account.Account.first",
        "app/account.ts:17 delayed -> app/account.ts app.account.Account.third",
        "app/account.ts:18 for_shadow -> app/account.ts app.account.Account.third",
        "app/account.ts:19 switch_shadow -> app/account.ts app.account.Account.third",
        "app/account.ts:20 fn_shadow -> app/account.ts app.account.Account.third",
        "app/account.ts:21 abstract_shadow -> app/account.ts app.account.Account.third",
        "app/account.ts:22 gen_shadow -> app/account.ts app.account.Account.third",
        "app/account.ts:22 run -> app/account.ts app.account.Other.second",
    ];
    assert_eq!(occurrences, expected, "persisted mutates occurrences");
}

#[test]
fn heuristic_classifier_rules_live_lint_matrix() {
    use acdd_core::lint::ArchitectureConfig;
    use acdd_index::db::lint::{run_lint_with_diff, LintRequest};

    let python = |name: &str, [prefix, suffix, part]: [&str; 3]| {
        format!("def {name}(path):\n    if path.startswith(\"{prefix}\"):\n        return 1\n    if path.endswith(\"{suffix}\"):\n        return 2\n    if \"{part}\" in path:\n        return 3\n    return 0\n")
    };
    let rust = |name: &str| {
        format!("    pub fn {name}(path: &str) -> u8 {{\n        if path.starts_with(\"rs/\") {{ 1 }} else if path.ends_with(\".rs\") {{ 2 }} else if path.contains(\"target\") {{ 3 }} else {{ 0 }}\n    }}\n")
    };
    let typescript = |name: &str| {
        format!("export function {name}(path: string): number {{\n  if (path.startsWith(\"ts/\")) return 1;\n  if (path.endsWith(\".ts\")) return 2;\n  switch (path) {{ case \"node_modules\": return 3; default: return 0; }}\n}}\n")
    };
    let generated = ["gen/", ".pb.py", "vendor"];
    let ws = Workspace::new();
    ws.write("app/paths.py", &python("classify", generated));
    ws.write("lib/other.py", &python("is_generated", generated));
    ws.write(
        "app/own.py",
        &python("is_archived", ["old/", ".bak", "archive"]),
    );
    ws.write("app/dots.py", &python("classify", [".", ".", "."]));
    ws.write("lib/dots.py", &python("is_dot", [".", ".", "."]));
    ws.write(
        "app/single.py",
        "def is_tests(path):\n    return path.startswith(\"tests/\")\n",
    );
    ws.write("app/config.py", "def classify(path, a, b, c):\n    if path.startswith(a):\n        return 1\n    if path.endswith(b):\n        return 2\n    if c in path:\n        return 3\n    return 0\n");
    ws.write("app/generated_pb2.py", &python("classify", generated));
    ws.write(
        "app/names.py",
        "def collect(path):\n    string_tests = [path]\n    return string_tests\n",
    );
    ws.write("tests/test_paths.py", &python("classify", generated));
    ws.write(
        "src/lib.rs",
        &format!(
            "pub mod a {{\n{}}}\npub mod b {{\n{}{}}}\n",
            rust("classify"),
            rust("is_rust"),
            rust("is_crate")
        ),
    );
    ws.write("web/a.ts", &typescript("classify"));
    ws.write("web/b.ts", &typescript("isTs"));
    ws.write("web/tpl.ts", "export function classify(p: string, k: string): number {\n  if (p.startsWith(`${k}/`) || p.endsWith(`.${k}`) || p.includes(`${k}`)) return 1;\n  return 0;\n}\n");
    ws.write(
        "app/chain.py",
        "def compare(p, q, r):\n    return \"a\" < p == q or \"b\" < q == r or \"c\" < r == p\n",
    );
    ws.write("web/lead.ts", "export function lead(p: string): boolean {\n  return p.startsWith(/* a */ \"la/\") || p.endsWith(/* b */ \".lb\") || p.includes(/* c */ \"lc\");\n}\n");
    let equals = |name: &str, literals: &[String]| {
        let tests: Vec<String> = literals.iter().map(|l| format!("p == \"{l}\"")).collect();
        format!("def {name}(p):\n    return {}\n", tests.join(" or "))
    };
    let lits = |names: &[&str]| names.iter().map(|n| (*n).to_owned()).collect::<Vec<_>>();
    ws.write(
        "rank/p.py",
        &equals("probe", &lits(&["r1", "r2", "r3", "r4", "r5"])),
    );
    ws.write("rank/x.py", &equals("exact", &lits(&["r1", "r2", "r3"])));
    for i in 0..9 {
        let near = lits(&["r1", "r2", "r3", "r4", &format!("y{i}")]);
        ws.write(format!("rank/y{i}.py"), &equals("near", &near));
    }
    let big: Vec<String> = (0..32).map(|i| format!("l{i}")).collect();
    ws.write("big/a.py", &equals("wide", &big));
    ws.write("big/b.py", &equals("wide", &big));
    for i in 0..20 {
        let unique = lits(&["pop", &format!("u{i}a"), &format!("u{i}b")]);
        ws.write(format!("pop/m{i}.py"), &equals("popular", &unique));
    }
    ws.write(
        "pop/twin.py",
        &equals("twin", &lits(&["pop", "u0a", "u0b"])),
    );
    for i in 0..33 {
        ws.write(
            format!("sat/s{i}.py"),
            &python("classify", ["s/", ".s", "sat"]),
        );
    }
    for module in ["a", "b"] {
        let source: String = (0..33)
            .map(|i| python(&format!("classify{i}"), ["t/", ".t", "dense"]))
            .collect::<Vec<_>>()
            .join("\n");
        ws.write(format!("dense/{module}.py"), &source);
    }
    ws.write("app/mixed.py", "def forward(p, group):\n    return p == \"one\" in group and p.startswith(\"two\")\n\n\ndef backward(p, group):\n    return p in \"one\" == group and p.startswith(\"two\")\n");
    // A rejected empty or oversized middle literal never hides the admissible literal beside it.
    let long = "L".repeat(78);
    ws.write("app/rejected.py", &format!("def empty_kept(p):\n    return p != \"\" in \"empty-kept\" or p == \"e1\" or p == \"e2\"\n\n\ndef long_kept(p):\n    return p != \"{long}\" not in \"long-kept\" or p == \"k1\" or p == \"k2\"\n\n\ndef before_after(p):\n    return \"before\" != \"\" == \"after\" or p == \"b1\"\n\n\ndef before_after_long(p):\n    return \"before\" != \"{long}\" == \"after\" or p == \"l1\"\n"));
    ws.build();
    let conn = ws.open();
    let page = options(100);
    let findings = |target: Option<&str>,
                    paths: Option<&[String]>,
                    architecture: Option<&ArchitectureConfig>| {
        let request = LintRequest {
            target,
            paths,
            categories: Some(acdd_core::lint::LintCategory::ALL),
            rule_ids: None,
            minimum_severity: None,
            architecture,
            workspace_root: Some(ws.root()),
            page: &page,
        };
        let result = run_lint_with_diff(&conn, &request, None).unwrap();
        let mut found: Vec<(String, String, String)> = result["items"]
            .as_array()
            .unwrap()
            .iter()
            .filter(|v| {
                v["rule_id"]
                    .as_str()
                    .is_some_and(|id| id.contains("classifier"))
            })
            .map(|v| {
                let text = |key: &str| v[key].as_str().unwrap_or_default().to_owned();
                (text("rule_id"), text("path"), text("message"))
            })
            .collect();
        found.sort();
        found
    };
    let located = |found: &[(String, String, String)], prefix: &str| -> Vec<(String, String)> {
        found
            .iter()
            .filter(|(_, p, _)| p.starts_with(prefix))
            .map(|(r, p, _)| (r.clone(), p.clone()))
            .collect()
    };
    let pairs = |rows: &[(&str, &str)]| -> Vec<(String, String)> {
        rows.iter()
            .map(|(r, p)| ((*r).to_owned(), (*p).to_owned()))
            .collect()
    };
    let (overlap, text) = ("duplicates.classifier_overlap", "syntax.text_classifier");

    let unsaturated: Vec<String> = ["app", "lib", "src", "web", "tests"]
        .map(str::to_owned)
        .into();
    let outside_sat = findings(None, Some(&unsaturated), None);
    assert_eq!(
        located(&outside_sat, ""),
        pairs(&[
            (overlap, "app/paths.py"),
            (overlap, "src/lib.rs"),
            (overlap, "src/lib.rs"),
            (overlap, "web/a.ts"),
            (text, "app/dots.py"),
            (text, "app/mixed.py"),
            (text, "app/mixed.py"),
            (text, "app/own.py"),
            (text, "app/paths.py"),
            (text, "app/rejected.py"),
            (text, "app/rejected.py"),
            (text, "app/rejected.py"),
            (text, "app/rejected.py"),
            (text, "lib/dots.py"),
            (text, "lib/other.py"),
            (text, "src/lib.rs"),
            (text, "src/lib.rs"),
            (text, "src/lib.rs"),
            (text, "web/a.ts"),
            (text, "web/b.ts"),
            (text, "web/lead.ts"),
        ]),
        "single-literal, parameter, interpolated, generated, test, same-module, and one-literal sets report no overlap: {outside_sat:#?}"
    );
    let messages: Vec<&str> = outside_sat
        .iter()
        .filter(|(r, _, _)| r == overlap)
        .map(|(_, _, m)| m.as_str())
        .collect();
    for (first, second) in [
        ("app.paths.classify", "lib.other.is_generated"),
        ("a.classify", "b.is_rust"),
        ("a.classify", "b.is_crate"),
        ("web.a.classify", "web.b.isTs"),
    ] {
        assert!(
            messages
                .iter()
                .any(|m| m.contains(first) && m.contains(second)),
            "overlap names {first} and {second}: {messages:#?}"
        );
    }
    for name in [
        "'app.mixed.forward'",
        "'app.mixed.backward'",
        "'app.rejected.empty_kept'",
        "'app.rejected.long_kept'",
        "'app.rejected.before_after'",
        "'app.rejected.before_after_long'",
    ] {
        assert!(
            outside_sat
                .iter()
                .any(|(r, _, m)| r == text && m.contains(name) && m.contains(" 3 string")),
            "a literal under two declared forms counts once per form in either order: {name}"
        );
    }

    let scoped = findings(Some("app/paths.py"), None, None);
    assert_eq!(
        located(&scoped, ""),
        pairs(&[(overlap, "app/paths.py"), (text, "app/paths.py")]),
        "scoped lint pairs against unchanged modules"
    );
    let saturated = findings(Some("sat/s7.py"), None, None);
    let saturated_overlaps: Vec<_> = saturated.iter().filter(|(r, _, _)| r == overlap).collect();
    assert_eq!(saturated_overlaps.len(), 8, "{saturated:#?}");
    assert!(
        saturated_overlaps
            .iter()
            .any(|(_, _, m)| m.contains("24 more overlapping callables not listed")),
        "{saturated:#?}"
    );
    let (dense_paths, overlap_only) = (["dense".to_owned()], [overlap.to_owned()]);
    let dense = run_lint_with_diff(
        &conn,
        &LintRequest {
            target: None,
            paths: Some(&dense_paths),
            categories: Some(acdd_core::lint::LintCategory::ALL),
            rule_ids: Some(&overlap_only),
            minimum_severity: None,
            architecture: None,
            workspace_root: Some(ws.root()),
            page: &page,
        },
        None,
    )
    .unwrap();
    let suffixes: Vec<&str> = dense["items"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(|v| v["message"].as_str()?.split("; ").nth(1))
        .collect();
    assert_eq!(
        dense["total"], 264,
        "two 33-callable modules cap each probe once per pair"
    );
    assert!(
        !suffixes.is_empty()
            && suffixes
                .iter()
                .all(|s| *s == "25 more overlapping callables not listed"),
        "exact unlisted counts: {suffixes:#?}"
    );

    let ranked = findings(Some("rank/p.py"), None, None);
    let ranked_overlaps: Vec<&str> = ranked
        .iter()
        .filter(|(r, _, _)| r == overlap)
        .map(|(_, _, m)| m.as_str())
        .collect();
    assert_eq!(ranked_overlaps.len(), 8, "{ranked:#?}");
    for needle in [
        "'rank.x.exact'",
        "(3 of 3 literals shared)",
        "2 more overlapping callables not listed",
    ] {
        assert!(
            ranked_overlaps.iter().any(|m| m.contains(needle)),
            "a 3-of-3 partner outranks saturating 4-of-5 partners: {needle} in {ranked:#?}"
        );
    }
    let popular = findings(Some("pop/m0.py"), None, None);
    assert_eq!(
        popular
            .iter()
            .filter(|(r, _, _)| r == overlap)
            .map(|(_, _, m)| m.contains("'pop.twin.twin'"))
            .collect::<Vec<_>>(),
        [true],
        "a literal shared by every classifier pairs only the qualifying twin: {popular:#?}"
    );
    let boundary = acdd_core::config::lint_file::architecture_from_lint_yaml(&[(
        "b.yaml",
        "settings:\n  duplicates.classifier_overlap:\n    min_literal_tests: 32\n",
    )])
    .unwrap();
    let widest = findings(Some("big/a.py"), None, Some(&boundary));
    assert!(
        widest
            .iter()
            .any(|(r, _, m)| r == overlap && m.contains("(32 of 32 literals shared)")),
        "the largest admissible overlap threshold still matches stored literals: {widest:#?}"
    );

    let stricter = acdd_core::config::lint_file::architecture_from_lint_yaml(&[(
        "t.yaml",
        "settings:\n  syntax.text_classifier:\n    min_literal_tests: 33\n  duplicates.classifier_overlap:\n    enabled: false\n",
    )])
    .unwrap();
    assert!(
        findings(None, None, Some(&stricter)).is_empty(),
        "settings override thresholds and enablement"
    );
}

#[test]
fn heuristic_error_text_match_live_lint_matrix() {
    use acdd_index::db::lint::{run_lint_with_diff, LintRequest};

    let python = "def run(path):\n    try:\n        open(path)\n    except OSError as error:\n        if str(error).startswith(\"No such file\"):\n            return 1\n    return 0\n";
    let rust = "pub fn run(result: Result<u8, std::io::Error>) -> u8 {\n    match result {\n        Ok(value) => value,\n        Err(error) => u8::from(error.to_string().contains(\"not found\")),\n    }\n}\n";
    let typescript = "export function run(path: string): number {\n  try {\n    return path.length;\n  } catch (error) {\n    return error.message === \"timeout\" ? 1 : 2;\n  }\n}\n";
    let ws = Workspace::new();
    ws.write("app/run.py", python);
    ws.write("src/run.rs", rust);
    ws.write("web/run.ts", typescript);
    ws.write("tests/test_run.py", python);
    ws.write("app/run_pb2.py", python);
    ws.write(
        "app/value.py",
        "def run(value):\n    return str(value).startswith(\"x\")\n",
    );
    ws.write("web/code.ts", "export function run(p: string): number {\n  try {\n    return p.length;\n  } catch (error) {\n    return error.code === \"ENOENT\" ? 1 : 2;\n  }\n}\n");
    ws.build();
    let conn = ws.open();
    let page = options(100);
    let paths = |architecture| {
        let request = LintRequest {
            target: None,
            paths: None,
            categories: Some(acdd_core::lint::LintCategory::ALL),
            rule_ids: None,
            minimum_severity: None,
            architecture,
            workspace_root: Some(ws.root()),
            page: &page,
        };
        let result = run_lint_with_diff(&conn, &request, None).unwrap();
        let mut found: Vec<String> = result["items"]
            .as_array()
            .unwrap()
            .iter()
            .filter(|v| v["rule_id"] == "syntax.error_text_match")
            .map(|v| v["path"].as_str().unwrap().to_owned())
            .collect();
        found.sort();
        found
    };
    assert_eq!(paths(None), ["app/run.py", "src/run.rs", "web/run.ts"]);
    let disabled = acdd_core::config::lint_file::architecture_from_lint_yaml(&[(
        "e.yaml",
        "settings:\n  syntax.error_text_match:\n    enabled: false\n",
    )])
    .unwrap();
    assert!(
        paths(Some(&disabled)).is_empty(),
        "disabled rule reports nothing"
    );
    let reader = acdd_index::db::CodeMapReader::open(&ws.db_path(), ws.root()).unwrap();
    let eval = acdd_index::db::lint::eval_rules(&acdd_index::db::lint::RuleEvalRequest {
        reader: Some(&reader),
        architecture: None,
        rule_ids: Some(&["syntax.error_text_match".to_owned()]),
        link_fn: acdd_index::linker::link_compact_with_typed_registry,
    })
    .unwrap();
    assert_eq!(
        (
            eval["summary"]["fixtures_total"].as_u64(),
            eval["summary"]["errors"].as_u64()
        ),
        (Some(9), Some(0)),
        "embedded fail/pass/skip examples hold: {eval:#?}"
    );
}

#[test]
fn heuristic_language_hardcode_live_lint_matrix() {
    use acdd_index::db::lint::{run_lint_with_diff, LintRequest};

    const RULE: &str = "arch.language_hardcode";
    let rust = "pub const KIND: &str = \"function_item\";\npub const RAW: &str = r\"fn\";\npub const SEP: &str = \"::\";\npub const ESCAPED: &str = \"\\u{66}n\";\npub const PAREN: &str = (\"fn\");\npub const ID: &str = \"rust\";\npub const PLAIN: &str = \"quarterly report\";\npub const PUNCT: &str = \"{\";\n// \"fn\" in a comment\n#[cfg(test)]\nmod tests {\n    const IN_TEST: &str = \"fn\";\n}\n";
    let python = "\"\"\"function_definition\"\"\"\nLANGUAGE = \"rust\"\nESCAPED = \"d\\x65f\"\nBYTES = b\"def\"\nPLAIN = \"hello\"\n\n\ndef run():\n    \"def\"\n    return 1\n";
    let typescript = "export const A = 'class';\nexport const T = (k: string) => `class${k}`;\nexport const P = \"plain text\";\nexport const U = `class`;\n";
    let ws = Workspace::new();
    ws.write("app/kinds.rs", rust);
    ws.write("app/lang.py", python);
    ws.write("app/kw.ts", typescript);
    ws.write("profile/kinds.rs", rust);
    ws.write("tests/test_kinds.py", python);
    ws.write("app/kinds.pb.rs", rust);
    // Documentation, pattern, attribute, concatenated, raw-tagged, CRLF-continued, TSX, and same-line literal forms.
    ws.write("app/forms.rs", "#![doc = \"function_item\"]\n#[doc = \"function_item\"]\n#[doc(alias = \"struct_item\")]\n#[cfg(feature = \"rust\")]\npub fn k(x: &str) -> u8 {\n    match x {\n        \"function_item\" => 1,\n        \"impl_item\" | \"trait_item\" => 2,\n        _ => 0,\n    }\n}\npub const PAIR: (&str, &str) = (\"fn\", \"fn\");\npub const CONT: &str = \"d\\\r\n    ef\";\n");
    ws.write("app/forms.py", "\"\"\"function_definition\"\"\"\n(\"function_definition\")\n\"function_\" \"definition\"\nX = \"def\" \"initely\"\nY = \"function_\" \"definition\"\nZ = f\"{X}\" \"def\"\nB = b\"de\" b\"f\"\nM = b\"de\" \"f\"\n\n\ndef f(k):\n    match k:\n        case \"function_definition\":\n            return 1\n    return k\nW = \"d\\\r\nef\"\n");
    ws.write("app/forms.ts", "type K = \"function_item\";\nexport const A = String.raw`\\u0064ef`;\nexport const B = String.raw`class`;\nexport const C = `\\u0064ef`;\nexport const D = String.raw`a${A}`;\nexport const E = \"d\\\r\nef\";\nexport const F = String . raw`\\u0064ef`;\nexport const G = String /* c */ . raw`\\u0064ef`;\n");
    ws.write("app/forms.js", "export const A = String.raw`\\u0064ef`;\nexport const B = String . raw`\\u0064ef`;\nexport const C = String /* c */ . raw`\\u0064ef`;\nexport const D = `\\u0064ef`;\n");
    ws.write(
        "app/forms.tsx",
        "export const J = [<br key={\"jsx_self_closing_element\"} />, <p>{\"jsx_element\"}</p>];\n",
    );
    ws.write(
        "app/broken.rs",
        "pub const X: &str = \"fn\";\nfn broken( {\n",
    );
    ws.write(
        "profile/go.rs",
        "pub const GO: &str = \"type_switch_statement\";\n",
    );
    ws.build();
    let conn = ws.open();
    let page = options(100);
    type Found = Vec<(String, u64, u64, String)>;
    let lint = |rule: &str,
                target: Option<&str>,
                architecture: Option<&acdd_core::lint::ArchitectureConfig>|
     -> Result<Found, String> {
        let request = LintRequest {
            target,
            paths: None,
            categories: Some(acdd_core::lint::LintCategory::ALL),
            rule_ids: Some(&[rule.to_owned()]),
            minimum_severity: None,
            architecture,
            workspace_root: Some(ws.root()),
            page: &page,
        };
        let result = run_lint_with_diff(&conn, &request, None).map_err(|e| e.to_string())?;
        let found: Found = result["items"]
            .as_array()
            .unwrap()
            .iter()
            .map(|v| {
                let message = v["message"].as_str().unwrap().to_owned();
                (
                    v["path"].as_str().unwrap().to_owned(),
                    v["line"].as_u64().unwrap(),
                    v["column"].as_u64().unwrap_or(0),
                    message,
                )
            })
            .collect();
        Ok(found)
    };
    let findings = |target: Option<&str>,
                    architecture: Option<&acdd_core::lint::ArchitectureConfig>| {
        lint(RULE, target, architecture).unwrap()
    };
    let configured = |settings: &str| {
        let yaml = format!("zones:\n  shared:\n    - \"app/**\"\n  profile:\n    - \"profile/**\"\nsettings:\n  {RULE}:\n{settings}");
        acdd_core::config::lint_file::architecture_from_lint_yaml(&[("z.yaml", &yaml)]).unwrap()
    };
    let located = |found: &Found| -> Vec<(String, u64)> {
        found.iter().map(|(p, l, _, _)| (p.clone(), *l)).collect()
    };

    assert!(
        findings(None, None).is_empty(),
        "no zone configured reports nothing"
    );
    let flagged = configured("    zones: [shared]\n");
    let found = findings(None, Some(&flagged));
    let expected: Vec<(&str, u64)> = vec![
        ("app/forms.js", 4),
        ("app/forms.py", 5),
        ("app/forms.py", 7),
        ("app/forms.py", 13),
        ("app/forms.py", 16),
        ("app/forms.rs", 4),
        ("app/forms.rs", 7),
        ("app/forms.rs", 8),
        ("app/forms.rs", 8),
        ("app/forms.rs", 12),
        ("app/forms.rs", 12),
        ("app/forms.rs", 13),
        ("app/forms.ts", 1),
        ("app/forms.ts", 3),
        ("app/forms.ts", 4),
        ("app/forms.ts", 6),
        ("app/forms.tsx", 1),
        ("app/forms.tsx", 1),
        ("app/kinds.rs", 1),
        ("app/kinds.rs", 2),
        ("app/kinds.rs", 3),
        ("app/kinds.rs", 4),
        ("app/kinds.rs", 5),
        ("app/kinds.rs", 6),
        ("app/kw.ts", 1),
        ("app/kw.ts", 4),
        ("app/lang.py", 2),
        ("app/lang.py", 3),
        ("app/lang.py", 4),
    ];
    let expected: Vec<(String, u64)> = expected
        .into_iter()
        .map(|(p, l)| (p.to_owned(), l))
        .collect();
    assert_eq!(
        located(&found),
        expected,
        "zone files only, no test code, generated or unparsable files, comments, documentation strings or attributes, plain, punctuation, interpolated, or mixed byte literals: {found:#?}"
    );
    let message = |path: &str, line: u64| {
        found
            .iter()
            .find(|(p, l, _, _)| p == path && *l == line)
            .unwrap()
            .3
            .clone()
    };
    let pair = found.iter().filter(|f| f.0 == "app/forms.rs" && f.1 == 12);
    let pair: Vec<_> = pair
        .map(|f| (f.2, f.3.contains("\"fn\" repeats")))
        .collect();
    assert_eq!(pair, [(33, true), (39, true)], "one finding per occurrence");
    for (_, _, _, text) in found.iter().filter(|f| f.0 == "app/forms.tsx") {
        assert!(
            text.contains("grammar node kind of javascript, typescript"),
            "{text}"
        );
    }
    // php also declares `fn`; a compiled-out grammar contributes no vocabulary.
    let rust_keyword = if cfg!(feature = "lang-php") {
        "keyword of php, rust"
    } else {
        "keyword of rust"
    };
    let class_kinds = if cfg!(feature = "lang-ruby") {
        "grammar node kind of javascript, ruby, typescript, vue; keyword of "
    } else {
        "grammar node kind of javascript, typescript, vue; keyword of "
    };
    for (path, line, needle) in [
        ("app/kinds.rs", 1, "grammar node kind of rust"),
        ("app/kinds.rs", 2, rust_keyword),
        ("app/kinds.rs", 4, rust_keyword),
        ("app/kinds.rs", 3, "syntax token of rust"),
        ("app/kinds.rs", 6, "language id of rust"),
        ("app/lang.py", 2, "language id of rust"),
        ("app/lang.py", 3, "keyword of python"),
        ("app/kw.ts", 1, "keyword of "),
        ("app/forms.ts", 3, class_kinds),
        ("app/forms.js", 4, "\"def\""),
        ("app/forms.ts", 4, "\"def\""),
        ("app/forms.ts", 6, "\"def\""),
        ("app/forms.py", 5, "\"function_definition\""),
        ("app/forms.py", 7, "\"def\""),
        ("app/forms.py", 16, "\"def\""),
        ("app/forms.rs", 4, "language id of rust"),
        ("app/forms.rs", 13, "\"def\""),
    ] {
        let text = message(path, line);
        assert!(text.contains(needle), "{path}:{line} {needle} in {text}");
    }
    assert!(
        message("app/lang.py", 3).contains("\"def\""),
        "an escaped literal is reported in decoded form"
    );
    let scoped = findings(Some("app/lang.py"), Some(&flagged));
    assert_eq!(
        located(&scoped),
        [
            ("app/lang.py".to_owned(), 2),
            ("app/lang.py".to_owned(), 3),
            ("app/lang.py".to_owned(), 4)
        ]
    );

    let both = findings(None, Some(&configured("    zones: [shared, profile]\n")));
    assert!(both.iter().any(|(p, _, _, _)| p == "profile/kinds.rs"));
    assert_eq!(
        both.iter().any(|(p, _, _, _)| p == "profile/go.rs"),
        cfg!(feature = "lang-go"),
        "a compiled-out grammar contributes no vocabulary"
    );
    let parse = lint("syntax.parse", Some("app/broken.rs"), Some(&flagged)).unwrap();
    assert_eq!(located(&parse), [("app/broken.rs".to_owned(), 2)]);
    assert!(findings(None, Some(&configured("    zones: []\n"))).is_empty());
    assert!(findings(
        None,
        Some(&configured("    enabled: false\n    zones: [shared]\n"))
    )
    .is_empty());

    let reader = acdd_index::db::CodeMapReader::open(&ws.db_path(), ws.root()).unwrap();
    let eval = acdd_index::db::lint::eval_rules(&acdd_index::db::lint::RuleEvalRequest {
        reader: Some(&reader),
        architecture: None,
        rule_ids: Some(&[RULE.to_owned()]),
        link_fn: acdd_index::linker::link_compact_with_typed_registry,
    })
    .unwrap();
    assert_eq!(
        (
            eval["summary"]["fixtures_total"].as_u64(),
            eval["summary"]["errors"].as_u64()
        ),
        (Some(10), Some(0)),
        "embedded fail/pass/skip examples hold: {eval:#?}"
    );

    // Without an explicit architecture the persisted adapter's is read, its zone names validated as in the merge.
    drop(reader);
    let writer = rusqlite::Connection::open(ws.db_path()).unwrap();
    let persist = |architecture: &serde_json::Value| {
        let raw: String = writer
            .query_row(
                "SELECT value FROM metadata WHERE key='adapter'",
                [],
                |row| row.get(0),
            )
            .unwrap();
        let mut adapter: serde_json::Value = serde_json::from_str(&raw).unwrap();
        adapter["architecture"] = architecture.clone();
        writer
            .execute(
                "UPDATE metadata SET value=?1 WHERE key='adapter'",
                [adapter.to_string()],
            )
            .unwrap();
    };
    let mut persisted = serde_json::to_value(&flagged).unwrap();
    persist(&persisted);
    assert_eq!(
        findings(None, None),
        found,
        "a persisted declared zone round-trips"
    );
    persisted["zones"].as_object_mut().unwrap().remove("shared");
    persist(&persisted);
    let rejected = lint(RULE, None, None).unwrap_err();
    assert!(
        rejected.contains("undeclared zone 'shared'; declared zones: profile"),
        "{rejected}"
    );

    // Source changed since indexing: the rule fails closed on the preloaded digest, while an explicitly selected
    // unrelated rule never starts its source pass.
    ws.write("app/forms.rs", "pub const CHANGED: &str = \"fn\";\n");
    let stale = lint(RULE, None, Some(&flagged)).unwrap_err();
    assert!(stale.contains("source changed since indexing"), "{stale}");
    assert!(lint("syntax.text_classifier", None, Some(&flagged)).is_ok());
}

#[test]
fn symbol_selector_sql_and_memory_predicates_agree_on_segments_wildcards_and_case() {
    use acdd_index::db::reader::SymbolSelector;
    let rows = [
        ("bar", "foo.bar"),
        ("bar", "a.foo.bar"),
        ("bar", "xfoo.bar"),
        ("my_fn", "m.my_fn"),
        ("myXfn", "m.myXfn"),
        ("100%", "m.100%"),
        ("1000", "m.1000"),
        ("Foo", "suffix.api.Foo"),
        ("foo", "suffix.api.foo"),
    ];
    let conn = rusqlite::Connection::open_in_memory().unwrap();
    conn.execute("CREATE TABLE n(name TEXT, qualname TEXT)", [])
        .unwrap();
    for (name, qualname) in rows {
        conn.execute("INSERT INTO n VALUES(?1,?2)", [name, qualname])
            .unwrap();
    }
    let predicate = SymbolSelector::sql_predicate("name", "qualname", 1);
    for (raw, expected) in [
        ("foo.bar", vec!["a.foo.bar", "foo.bar"]),
        ("foo::bar", vec!["a.foo.bar", "foo.bar"]),
        ("my_fn", vec!["m.my_fn"]),
        ("100%", vec!["m.100%"]),
        ("api.Foo", vec!["suffix.api.Foo"]),
    ] {
        let selector = SymbolSelector::new(raw);
        let mut stmt = conn
            .prepare(&format!(
                "SELECT qualname FROM n WHERE {predicate} ORDER BY qualname"
            ))
            .unwrap();
        let sql: Vec<String> = stmt
            .query_map(rusqlite::params_from_iter(selector.sql_params()), |r| {
                r.get(0)
            })
            .unwrap()
            .flatten()
            .collect();
        let memory: Vec<&str> = {
            let mut m: Vec<_> = rows
                .iter()
                .filter(|(n, q)| selector.matches(n, q))
                .map(|(_, q)| *q)
                .collect();
            m.sort_unstable();
            m
        };
        assert_eq!(sql, expected, "{raw}");
        assert_eq!(memory, expected, "{raw}");
    }
}
