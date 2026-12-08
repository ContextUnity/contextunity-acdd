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
    use acdd_core::lint::{
        ArchitectureConfig, DesignDepthConfig, LintAllowEntry, LintAllowFile, LintCategory,
    };
    use acdd_index::db::lint::{allow, enforced_invariant_ids, run_lint, LintRequest};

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
    let clean_res = run_lint(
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
    ws.write(
        "app/consumer.py",
        &format!(
            "from app.shallow import {}\n\ndef use_all():\n    total = 0\n{caller_body}    return total\n",
            caller_imports.join(", ")
        ),
    );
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

    let mut arch_cfg = ArchitectureConfig::default();
    arch_cfg.design_depth.invariant = Some("INV-DESIGN-DEPTH-LINTS".to_owned());
    let res = run_lint(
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
    )
    .unwrap();
    let items = res["items"].as_array().unwrap();
    let rule_ids: BTreeSet<&str> = items.iter().filter_map(|v| v["rule_id"].as_str()).collect();
    assert!(
        rule_ids.contains("arch.design_depth.tangle"),
        "missing tangle: {items:?}"
    );
    assert!(
        rule_ids.contains("arch.design_depth.shallow_module"),
        "missing shallow_module: {items:?}"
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
        !items
            .iter()
            .any(|v| v["rule_id"] == "arch.design_depth.field_leak"),
        "own-method / class-init mutates must not trigger field_leak: {items:?}"
    );

    // 3. Disablement by short id + threshold override + allow-baseline suppression.
    let mut disabled_cfg = arch_cfg.clone();
    disabled_cfg.design_depth.disabled_rules =
        vec!["shallow-module".to_owned(), "tangle".to_owned()];
    disabled_cfg.design_depth.wide_directory_max_entries = 16;
    disabled_cfg.design_depth.field_leak_enabled = false;
    let disabled_res = run_lint(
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
    let baselined_res = run_lint(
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
    )
    .unwrap();
    assert_eq!(baselined_res["items"].as_array().unwrap().len(), 0);

    // 4. Config loader: valid design_depth, invalid threshold (0), and conflict fail-closed.
    ws.write("acdd.yaml", "preset: index\nlint_dirs:\n  - .acdd/lint\n");
    ws.write(
        ".acdd/lint/design_depth.yaml",
        "design_depth:\n  tangle_max_members: 5\n  invariant: INV-DESIGN-DEPTH-LINTS\n",
    );
    let loaded = load_adapter(ws.root(), None).unwrap();
    assert_eq!(loaded.architecture.design_depth.tangle_max_members, 5);
    assert!(allow::load_allow_file(ws.root(), None).unwrap().is_some());

    // Invalid threshold fails closed
    ws.write(
        ".acdd/lint/design_depth.yaml",
        "design_depth:\n  tangle_max_members: 0\n",
    );
    let zero_err = load_adapter(ws.root(), None).unwrap_err();
    assert_eq!(zero_err.code, ErrorCode::WorkflowSchemaInvalid);

    // Conflicting design_depth across two files fails closed
    ws.write(
        ".acdd/lint/design_depth.yaml",
        "design_depth:\n  tangle_max_members: 5\n",
    );
    ws.write(
        ".acdd/lint/other.yaml",
        "design_depth:\n  wide_directory_max_entries: 10\n",
    );
    let conflict_err = load_adapter(ws.root(), None).unwrap_err();
    assert_eq!(conflict_err.code, ErrorCode::WorkflowSchemaInvalid);

    // Invariant binding check via DesignDepthConfig::validate
    let invalid_inv = DesignDepthConfig {
        invariant: Some("   ".to_owned()),
        ..Default::default()
    };
    assert_eq!(
        invalid_inv.validate().unwrap_err().code,
        ErrorCode::WorkflowSchemaInvalid
    );
    let _ = enforced_invariant_ids(&conn, &[]);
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
    let leak_res = run_lint(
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
