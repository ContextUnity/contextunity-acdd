use acdd_code::pipeline;
use acdd_code::reader::codemap::CodeMapReader;
use acdd_code::scanner;
use acdd_code::store::reader;
use acdd_core::response::{QueryOptions, ResponsePolicy};
use std::fs;

fn page(limit: usize) -> QueryOptions {
    QueryOptions::resolve(&ResponsePolicy::default(), Some(limit), 0, None, None).unwrap()
}

#[test]
fn test_multi_workspace_indexing_and_resilience() {
    let temp_dir = acdd_core::fs::temp::ScopedTempDir::create("acdd-mw").unwrap();
    let temp_base = temp_dir.path();

    // 1. Setup primary workspace (traverse)
    let ws_traverse = temp_base.join("traverse");
    fs::create_dir_all(ws_traverse.join("src")).unwrap();
    fs::create_dir_all(ws_traverse.join("docs")).unwrap();
    fs::write(
        ws_traverse.join("src/traverse.py"),
        "def run_traverse():\n    return 'traverse'\n",
    )
    .unwrap();
    fs::write(
        ws_traverse.join("docs/traverse.md"),
        "# Traverse Specs\n## Route Planning\nTraverse plans optimal routes.\n",
    )
    .unwrap();

    // 2. Setup linked workspace 1 (commerce)
    let ws_commerce = temp_base.join("commerce");
    fs::create_dir_all(ws_commerce.join("extensions/commerce")).unwrap();
    fs::create_dir_all(ws_commerce.join("docs")).unwrap();
    fs::write(
        ws_commerce.join("extensions/commerce/snapshot.py"),
        "def revert_confirmed_bindings():\n    return 'reverted'\n",
    )
    .unwrap();
    fs::write(
        ws_commerce.join("docs/commerce.md"),
        "# Commerce Specs\n## Binding Rules\nBindings must be reversible.\n",
    )
    .unwrap();

    // 3. Setup linked workspace 2 (gridviewspec)
    let ws_grid = temp_base.join("gridviewspec");
    fs::create_dir_all(ws_grid.join("src")).unwrap();
    fs::write(
        ws_grid.join("src/grid.ts"),
        "export interface GridColumn {\n  id: string;\n  name: string;\n}\n",
    )
    .unwrap();

    // 4. Configure acdd.yaml in traverse linking commerce and gridviewspec
    let adapter_content = format!(
        r#"adapter_version: 1
roots:
  - src
docs:
  - docs
linked_workspaces:
  - name: commerce
    path: "{}"
    roots:
      - extensions
    docs:
      - docs
  - name: gridviewspec
    path: "{}"
    roots:
      - src
"#,
        ws_commerce.display(),
        ws_grid.display()
    );
    fs::write(ws_traverse.join("acdd.yaml"), &adapter_content).unwrap();

    let db_path = ws_traverse.join(".acdd/code-map.sqlite");

    // 5. Initial build & read: should index traverse + commerce + gridviewspec
    pipeline::build(&ws_traverse, &db_path, None).expect("initial multi-workspace build");
    let open_reader = || CodeMapReader::open(&db_path, &ws_traverse).expect("open reader");
    let overview_res = serde_json::to_value(
        open_reader()
            .overview_with_options(&reader::OverviewOptions {
                aspects: None,
                lint: None,
                page: &page(100),
            })
            .expect("read overview"),
    )
    .unwrap();

    let file_count = overview_res["counts"]["files"].as_i64().unwrap_or(0);
    // 2 files in traverse + 2 in commerce + 1 in gridviewspec = 5 files
    assert_eq!(
        file_count, 5,
        "expected 5 indexed files across 3 workspaces"
    );

    let src_opts = acdd_core::response::SourceOptions::resolve(
        &acdd_core::response::ResponsePolicy::default(),
        Some(false),
        None,
        None,
        0,
    )
    .unwrap();
    let page_100 = page(100);
    let inspect_opts = acdd_code::store::symbols::InspectOptions {
        show_doc: false,
        source: &src_opts,
        coverage: acdd_core::response::CoverageOptions::default(),
        page: &page_100,
    };
    let assert_linked_symbols = |expected_gr: bool, context: &str| {
        let conn = open_reader();
        let mut map = serde_json::Map::new();
        for selector in [
            "function:run_traverse",
            "function:revert_confirmed_bindings",
            "interface:GridColumn",
        ] {
            map.insert(
                selector.to_owned(),
                conn.inspect_with_path_options(&ws_traverse, selector, None, &inspect_opts)
                    .is_ok()
                    .into(),
            );
        }
        let node_check = serde_json::Value::Object(map);
        assert!(node_check["function:run_traverse"].as_bool().unwrap());
        assert!(node_check["function:revert_confirmed_bindings"]
            .as_bool()
            .unwrap());
        assert_eq!(
            node_check["interface:GridColumn"].as_bool().unwrap(),
            expected_gr,
            "{context}: GridColumn"
        );
    };
    assert_linked_symbols(true, "check symbols");

    // Check docs from both traverse and commerce are indexed
    let doc_check = {
        let conn = open_reader();
        let tr_doc = conn
            .search_docs_with_options(
                "Route Planning",
                &reader::DocSearchOptions {
                    doc_type: None,
                    component: None,
                    include_excerpt: false,
                    page: &page(5),
                },
            )
            .expect("traverse doc search");
        let cm_doc = conn
            .search_docs_with_options(
                "Binding Rules",
                &reader::DocSearchOptions {
                    doc_type: None,
                    component: None,
                    include_excerpt: false,
                    page: &page(5),
                },
            )
            .expect("commerce doc search");
        serde_json::json!({
            "tr_sections": tr_doc.items.len(),
            "cm_sections": cm_doc.items.len(),
        })
    };
    assert!(
        doc_check["tr_sections"].as_u64().unwrap() > 0,
        "traverse docs missing"
    );
    assert!(
        doc_check["cm_sections"].as_u64().unwrap() > 0,
        "commerce docs missing"
    );

    // 6. Resilience test: remove/delete gridviewspec workspace from disk!
    fs::remove_dir_all(&ws_grid).unwrap();

    // 7. Next build & read: pipeline must detect missing workspace, skip it, and reindex without errors!
    pipeline::build(&ws_traverse, &db_path, None).expect("rebuild after workspace removed");
    let overview_res2 = serde_json::to_value(
        open_reader()
            .overview_with_options(&reader::OverviewOptions {
                aspects: None,
                lint: None,
                page: &page(100),
            })
            .expect("read overview after workspace removed"),
    )
    .unwrap();

    let file_count2 = overview_res2["counts"]["files"].as_i64().unwrap_or(0);
    // 2 files in traverse + 2 in commerce = 4 files (gridviewspec safely purged)
    assert_eq!(
        file_count2, 4,
        "expected 4 indexed files after gridviewspec removed"
    );

    assert_linked_symbols(false, "check symbols after removal");
}

#[test]
fn test_linked_workspace_toggle_enabled() {
    let temp_dir = acdd_core::fs::temp::ScopedTempDir::create("acdd-enabled").unwrap();
    let temp_base = temp_dir.path();
    let ws_main = temp_base.join("main");
    let ws_sibling = temp_base.join("sibling");
    fs::create_dir_all(ws_main.join("src")).unwrap();
    fs::create_dir_all(ws_sibling.join("src")).unwrap();
    fs::write(ws_main.join("src/main.rs"), "fn main() {}\n").unwrap();
    fs::write(ws_sibling.join("src/lib.rs"), "pub fn sibling() {}\n").unwrap();

    // 1. enabled: false -> should not be included in linked_workspaces
    let adapter_disabled = format!(
        r#"roots:
  - src
linked_workspaces:
  - name: sibling
    path: "{}"
    enabled: false
"#,
        ws_sibling.display()
    );
    fs::write(ws_main.join("acdd.yaml"), &adapter_disabled).unwrap();
    let adapter = scanner::load_adapter_with_lint(&ws_main, None).unwrap();
    assert!(
        adapter.linked_workspaces.is_empty(),
        "disabled linked workspace must be skipped"
    );

    // 2. enabled: true -> should be included
    let adapter_enabled = format!(
        r#"roots:
  - src
linked_workspaces:
  - name: sibling
    path: "{}"
    enabled: true
"#,
        ws_sibling.display()
    );
    fs::write(ws_main.join("acdd.yaml"), &adapter_enabled).unwrap();
    let adapter = scanner::load_adapter_with_lint(&ws_main, None).unwrap();
    assert_eq!(adapter.linked_workspaces.len(), 1);
    assert_eq!(adapter.linked_workspaces[0].name, "sibling");

    // 3. enabled omitted -> defaults to true
    let adapter_default = format!(
        r#"roots:
  - src
linked_workspaces:
  - name: sibling
    path: "{}"
"#,
        ws_sibling.display()
    );
    fs::write(ws_main.join("acdd.yaml"), &adapter_default).unwrap();
    let adapter = scanner::load_adapter_with_lint(&ws_main, None).unwrap();
    assert_eq!(adapter.linked_workspaces.len(), 1);
    assert_eq!(adapter.linked_workspaces[0].name, "sibling");
}

#[test]
fn test_linked_workspace_manifest_outside_roots_does_not_cause_admission_loop() {
    let temp_dir = acdd_core::fs::temp::ScopedTempDir::create("acdd-mw-loop").unwrap();
    let temp_base = temp_dir.path();

    let ws_main = temp_base.join("main");
    fs::create_dir_all(ws_main.join("src")).unwrap();
    fs::write(ws_main.join("src/main.rs"), "fn main() {}\n").unwrap();

    let ws_linked = temp_base.join("linked");
    fs::create_dir_all(ws_linked.join("src")).unwrap();
    fs::write(ws_linked.join("src/lib.rs"), "pub fn linked() {}\n").unwrap();

    // Create a manifest OUTSIDE of roots in the linked workspace
    fs::create_dir_all(ws_linked.join("other_dir")).unwrap();
    fs::write(
        ws_linked.join("other_dir/package.json"),
        r#"{"name": "outside", "version": "1.0.0"}"#,
    )
    .unwrap();

    let adapter_content = format!(
        r#"roots:
  - src
linked_workspaces:
  - name: linked
    path: "{}"
    roots:
      - src
"#,
        ws_linked.display()
    );
    fs::write(ws_main.join("acdd.yaml"), &adapter_content).unwrap();

    let db_path = ws_main.join(".acdd/code-map.sqlite");
    pipeline::build(&ws_main, &db_path, None)
        .expect("build must succeed without admission failure");
    let conn = CodeMapReader::open(&db_path, &ws_main).expect("open reader");
    let ov = serde_json::to_value(
        conn.overview_with_options(&reader::OverviewOptions {
            aspects: None,
            lint: None,
            page: &page(100),
        })
        .expect("overview must succeed without admission failure"),
    )
    .unwrap();
    assert_eq!(ov["counts"]["files"], serde_json::json!(2), "{ov}");
}

#[test]
fn test_linked_workspaces_lint_flag_and_discovery_matrix() {
    use acdd_code::lint_contract::{LintCategory, LintSeverity};
    use acdd_code::{spectrum::lint::LintRequest, store::symbols::SearchOptions};
    use serde_json::{json, Value};

    let ws_main = crate::common::Workspace::new();
    let ws_default = crate::common::Workspace::new();
    let ws_explicit_off = crate::common::Workspace::new();
    let ws_opt_in = crate::common::Workspace::new();

    let seed_violations = |ws: &crate::common::Workspace, prefix: &str, full_matrix: bool| {
        ws.write("src/broken.py", "def\n");
        ws.write(
            "docs/guide.md",
            &format!(
                "# {prefix} Guide\nSee [`MissingSym`](../src/broken.py#L1-L2).\n\n```acdd-rule\nid: bad-rule\nkind: [unclosed\n```\n"
            ),
        );
        if full_matrix {
            let dup = "def dup_logic(x):\n    a = x + 1\n    b = a * 2\n    c = b - 3\n    d = c + 4\n    return d\n";
            ws.write("src/dup_a.py", dup);
            ws.write("src/dup_b.py", dup);
            ws.write("src/dead.py", "def unused_helper():\n    return 99\n");
            ws.write(
                "src/cyc_a.py",
                "import cyc_b\ndef fa():\n    return cyc_b.fb()\n",
            );
            ws.write(
                "src/cyc_b.py",
                "import cyc_a\ndef fb():\n    return cyc_a.fa()\n",
            );
            ws.write("src/callee.py", "def secret():\n    return 1\n");
            ws.write(
                "src/caller.py",
                "from callee import secret\ndef call_it():\n    return secret()\n",
            );
        }
    };

    seed_violations(&ws_main, "Main", false);
    seed_violations(&ws_default, "Default", true);
    seed_violations(&ws_explicit_off, "ExplicitOff", false);
    seed_violations(&ws_opt_in, "OptIn", true);

    ws_default.write("src/api.py", "def linked_api_fn():\n    return 42\n");
    ws_default.write(
        "docs/rules.md",
        "# Linked Rules\n## Linked Discovery\n> INV-LINKED-DISCOVERY: keep linked discovery active.\n```acdd-rule\nid: linked-arch-rule\ninvariant: INV-LINKED-DISCOVERY\nseverity: warn\nkind: forbid_dependency\nfrom: { zones: [\"caller_zone\"] }\nto: { zones: [\"callee_zone\"] }\n```\n",
    );
    ws_main.write(
        ".acdd/lint/rules.yaml",
        "zones:\n  caller_zone: [\"**/caller.py\"]\n  callee_zone: [\"**/callee.py\"]\nrules:\n  - id: FORBID-CALLER-CALLEE\n    severity: warn\n    kind: forbid_dependency\n    from: { zones: [\"caller_zone\"] }\n    to: { zones: [\"callee_zone\"] }\n",
    );
    // Hosts pass the live lint configuration; the code map no longer persists it.
    let lint = acdd_code::scanner::load_workspace(ws_main.root(), None)
        .unwrap()
        .1;

    let write_cfg = |default_lint: Option<bool>, opt_in_lint: bool| {
        let default_line = match default_lint {
            Some(v) => format!("    lint: {v}\n"),
            None => String::new(),
        };
        ws_main.write(
            "acdd.yaml",
            &format!(
                "roots: [src]\ndocs: [docs]\nlinked_workspaces:\n  - name: ws_default\n    path: {}\n{default_line}    roots: [src]\n    docs: [docs]\n  - name: ws_explicit_off\n    path: {}\n    lint: false\n    roots: [src]\n    docs: [docs]\n  - name: ws_opt_in\n    path: {}\n    lint: {opt_in_lint}\n    roots: [src]\n    docs: [docs]\n",
                ws_default.root().display(),
                ws_explicit_off.root().display(),
                ws_opt_in.root().display()
            ),
        );
    };
    write_cfg(None, true);

    let db_path = ws_main.path(".acdd/code-map.sqlite");
    let page_100 = page(100);
    let collect_paths = |res: &Value| -> Vec<String> {
        res["items"]
            .as_array()
            .unwrap()
            .iter()
            .map(|item| item["path"].as_str().unwrap().to_owned())
            .collect()
    };

    // 1. Default (omitted) & lint: false suppress violations across all categories and explicit targets
    //    while keeping get_doc, search_docs, code_map_*, and acdd-rule discovery intact.
    pipeline::build(ws_main.root(), &db_path, None).expect("phase 1 build");
    let phase1 = {
        let conn = CodeMapReader::open(&db_path, ws_main.root()).expect("phase 1 open");
        let all_lint = serde_json::to_value(
            conn.run_lint_with_diff(
                &LintRequest {
                    target: None,
                    paths: None,
                    categories: Some(LintCategory::ALL),
                    rule_ids: None,
                    minimum_severity: Some(LintSeverity::Warn),
                    architecture: Some(&lint),
                    workspace_root: Some(ws_main.root()),
                    page: &page_100,
                },
                None,
            )
            .expect("all_lint"),
        )
        .unwrap();
        let targeted_default_file = serde_json::to_value(
            conn.run_lint_with_diff(
                &LintRequest {
                    target: Some("[ws_default]/src/broken.py"),
                    paths: None,
                    categories: Some(LintCategory::ALL),
                    rule_ids: None,
                    minimum_severity: Some(LintSeverity::Warn),
                    architecture: Some(&lint),
                    workspace_root: Some(ws_main.root()),
                    page: &page_100,
                },
                None,
            )
            .expect("targeted_default_file"),
        )
        .unwrap();
        let targeted_explicit_off_file = serde_json::to_value(
            conn.run_lint_with_diff(
                &LintRequest {
                    target: Some("[ws_explicit_off]/src/broken.py"),
                    paths: None,
                    categories: Some(LintCategory::ALL),
                    rule_ids: None,
                    minimum_severity: Some(LintSeverity::Warn),
                    architecture: Some(&lint),
                    workspace_root: Some(ws_main.root()),
                    page: &page_100,
                },
                None,
            )
            .expect("targeted_explicit_off_file"),
        )
        .unwrap();
        let targeted_opt_in_file = serde_json::to_value(
            conn.run_lint_with_diff(
                &LintRequest {
                    target: Some("[ws_opt_in]/src/broken.py"),
                    paths: None,
                    categories: Some(LintCategory::ALL),
                    rule_ids: None,
                    minimum_severity: Some(LintSeverity::Warn),
                    architecture: Some(&lint),
                    workspace_root: Some(ws_main.root()),
                    page: &page_100,
                },
                None,
            )
            .expect("targeted_opt_in_file"),
        )
        .unwrap();
        let targeted_root = serde_json::to_value(
            conn.run_lint_with_diff(
                &LintRequest {
                    target: Some("[ws_default]"),
                    paths: None,
                    categories: Some(LintCategory::ALL),
                    rule_ids: None,
                    minimum_severity: Some(LintSeverity::Warn),
                    architecture: Some(&lint),
                    workspace_root: Some(ws_main.root()),
                    page: &page_100,
                },
                None,
            )
            .expect("targeted_root"),
        )
        .unwrap();
        let doc = serde_json::to_value(
            conn.get_doc_paged("[ws_default]/docs/rules.md", None, false, &page(20))
                .expect("get_doc"),
        )
        .unwrap();
        let doc_search = conn
            .search_docs_with_options(
                "Linked Discovery",
                &reader::DocSearchOptions {
                    doc_type: None,
                    component: None,
                    include_excerpt: false,
                    page: &page(10),
                },
            )
            .expect("search_docs");
        let sym_search = conn
            .search_results_with_navigation(
                ws_main.root(),
                "linked_api_fn",
                &SearchOptions {
                    kind: None,
                    path: None,
                    include_docs: false,
                    exact: true,
                    classification: None,
                    page: &page(10),
                },
                false,
                false,
            )
            .expect("search_results");
        let enforced = conn.enforced_invariant_ids(&lint).expect("enforced");
        json!({
            "all_lint": all_lint,
            "targeted_default_file_total": targeted_default_file["total"],
            "targeted_explicit_off_file_total": targeted_explicit_off_file["total"],
            "targeted_opt_in_file": targeted_opt_in_file,
            "targeted_root_total": targeted_root["total"],
            "doc": doc,
            "doc_search": doc_search,
            "sym_search": sym_search,
            "enforced": enforced.into_iter().collect::<Vec<_>>(),
        })
    };

    let paths1 = collect_paths(&phase1["all_lint"]);
    assert!(
        paths1
            .iter()
            .any(|p| p.starts_with("src/") || p.starts_with("docs/")),
        "expected primary workspace violations: {paths1:?}"
    );
    assert!(
        paths1.iter().any(|p| p.starts_with("[ws_opt_in]/")),
        "expected lint: true workspace violations: {paths1:?}"
    );
    assert!(
        !paths1
            .iter()
            .any(|p| p.starts_with("[ws_default]/") || p.starts_with("[ws_explicit_off]/")),
        "lint: false / omitted linked workspaces must emit zero violations: {paths1:?}"
    );
    let by_cat1 = phase1["all_lint"]["summary"]["by_category"]
        .as_object()
        .unwrap();
    for cat in [
        "arch",
        "docs",
        "syntax",
        "duplicates",
        "dead_tails",
        "cycles",
    ] {
        assert!(
            by_cat1.get(cat).and_then(Value::as_u64).unwrap_or(0) > 0,
            "expected non-zero {cat} violations from primary + lint:true workspace: {by_cat1:?}"
        );
    }
    assert_eq!(phase1["targeted_default_file_total"], 0);
    assert_eq!(phase1["targeted_explicit_off_file_total"], 0);
    assert_eq!(phase1["targeted_root_total"], 0);
    let opt_in_target_paths = collect_paths(&phase1["targeted_opt_in_file"]);
    assert!(
        opt_in_target_paths
            .iter()
            .any(|p| p == "[ws_opt_in]/src/broken.py"),
        "explicit target into lint:true workspace must emit its violation: {opt_in_target_paths:?}"
    );
    assert!(
        phase1["doc"]["sections"]["total"].as_u64().unwrap_or(0) > 0,
        "get_doc must still read lint:false linked doc: {}",
        phase1["doc"]
    );
    assert!(
        phase1["doc_search"]["total"].as_u64().unwrap_or(0) > 0,
        "search_docs must still search lint:false linked doc"
    );
    assert!(
        phase1["sym_search"]["nodes"]["total"].as_u64().unwrap_or(0) > 0,
        "code_map_search must still find lint:false linked symbol"
    );
    let enforced = phase1["enforced"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(Value::as_str)
        .collect::<Vec<_>>();
    assert!(
        enforced.contains(&"INV-LINKED-DISCOVERY"),
        "acdd-rule discovery must stay active for lint:false linked workspace: {enforced:?}"
    );

    // 2. Toggle lint flags in acdd.yaml -> rebuild updates persisted lint policy cleanly.
    write_cfg(Some(true), false);
    pipeline::build(ws_main.root(), &db_path, None).expect("phase 2 build after toggle");
    let phase2 = serde_json::to_value(
        CodeMapReader::open(&db_path, ws_main.root())
            .expect("phase 2 open")
            .run_lint_with_diff(
                &LintRequest {
                    target: None,
                    paths: None,
                    categories: Some(LintCategory::ALL),
                    rule_ids: None,
                    minimum_severity: Some(LintSeverity::Warn),
                    architecture: Some(&lint),
                    workspace_root: Some(ws_main.root()),
                    page: &page_100,
                },
                None,
            )
            .expect("phase 2 lint after toggle"),
    )
    .unwrap();
    let paths2 = collect_paths(&phase2);
    assert!(
        paths2.iter().any(|p| p.starts_with("[ws_default]/")),
        "toggling ws_default to lint:true must emit its violations: {paths2:?}"
    );
    assert!(
        !paths2.iter().any(|p| p.starts_with("[ws_opt_in]/")),
        "toggling ws_opt_in to lint:false must suppress its violations: {paths2:?}"
    );
}

#[test]
fn test_linked_workspace_local_facts_reuse_commitment_parity_and_fail_closed() {
    use acdd_code::pipeline;
    use acdd_code::store::reader as db_reader;
    use rusqlite::Connection;

    let temp_dir = acdd_core::fs::temp::ScopedTempDir::create("acdd-linked-reuse").unwrap();
    let base = temp_dir.path();

    let ws_main = base.join("main");
    let ws_linked = base.join("commerce");
    fs::create_dir_all(ws_main.join("src")).unwrap();
    fs::create_dir_all(ws_linked.join("src")).unwrap();

    fs::write(
        ws_main.join("src/app.py"),
        "from orders import compute_total\n\ndef checkout(items):\n    return compute_total(items)\n",
    )
    .unwrap();
    let orders_v1 = "def normalize_price(p):\n    return max(0, p)\n\ndef compute_total(items):\n    return sum(normalize_price(i) for i in items)\n";
    let helpers_v1 = "def format_currency(amount):\n    return f\"${amount:.2f}\"\n";
    fs::write(ws_linked.join("src/orders.py"), orders_v1).unwrap();
    fs::write(ws_linked.join("src/helpers.py"), helpers_v1).unwrap();

    fs::write(
        ws_linked.join("acdd.yaml"),
        "adapter_version: 1\nroots:\n  - src\n",
    )
    .unwrap();
    fs::write(
        ws_main.join("acdd.yaml"),
        format!(
            "adapter_version: 1\nroots:\n  - src\nlinked_workspaces:\n  - name: commerce\n    path: \"{}\"\n    roots:\n      - src\n",
            ws_linked.display()
        ),
    )
    .unwrap();

    let snapshot_graph = |db_path: &std::path::Path, root: &std::path::Path| {
        let conn = db_reader::open(db_path, root).expect("open db");
        let nodes: Vec<(String, String, String, String)> = conn
            .prepare("SELECT id, kind, name, qualname FROM nodes ORDER BY id")
            .unwrap()
            .query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)))
            .unwrap()
            .collect::<rusqlite::Result<_>>()
            .unwrap();
        let edges: Vec<(i64, String, i64, i64)> = conn
            .prepare("SELECT src_hash, kind, dst_hash, line FROM edges ORDER BY src_hash, kind, dst_hash")
            .unwrap()
            .query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)))
            .unwrap()
            .collect::<rusqlite::Result<_>>()
            .unwrap();
        (nodes, edges)
    };

    // 1. Baseline cold build with no linked code-map.sqlite.
    let cold_db = base.join("main-cold.sqlite");
    let cold_report = pipeline::build(&ws_main, &cold_db, None).expect("cold build");
    assert_eq!(cold_report.cleanup_error, None);
    assert_eq!(
        cold_report
            .pipeline
            .as_ref()
            .expect("pipeline metrics")
            .linked_facts_hits,
        0
    );
    let cold_root = cold_report.output_root.clone();
    let cold_graph = snapshot_graph(&cold_db, &ws_main);

    // 2. Build standalone linked workspace DB, then build main with a fresh extraction cache.
    let linked_db = ws_linked.join(".acdd/code-map.sqlite");
    pipeline::build(&ws_linked, &linked_db, None).expect("linked standalone build");
    let linked_mtime_before = fs::metadata(&linked_db).unwrap().modified().unwrap();

    let reused_db = base.join("main-reused.sqlite");
    let reused_report = pipeline::build(&ws_main, &reused_db, None).expect("reused build");
    assert_eq!(
        serde_json::to_value(&reused_report).unwrap()["pipeline"].get("extraction_cache_hits"),
        None,
        "retired extraction_cache_hits report key must not be emitted"
    );
    assert_eq!(
        reused_report
            .pipeline
            .as_ref()
            .expect("pipeline metrics")
            .linked_facts_hits,
        2,
        "both unchanged linked code files should hydrate from linked local_facts: {reused_report:?}"
    );
    assert_eq!(
        reused_report.output_root, cold_root,
        "reused linked local_facts must match cold build Merkle output_root bit-for-bit"
    );
    assert_eq!(reused_report.files, cold_report.files);
    assert_eq!(
        snapshot_graph(&reused_db, &ws_main),
        cold_graph,
        "reused linked local_facts must produce identical nodes and edges"
    );
    assert_eq!(
        fs::metadata(&linked_db).unwrap().modified().unwrap(),
        linked_mtime_before,
        "linked database must never be mutated during cold build"
    );

    // 3. Modify one linked file -> hash mismatch fails closed for that file while reusing the other.
    fs::write(
        ws_linked.join("src/orders.py"),
        "def normalize_price(p):\n    return max(1, p)\n\ndef compute_total(items):\n    return sum(normalize_price(i) for i in items)\n",
    )
    .unwrap();
    let stale_cold_db = base.join("main-stale-cold.sqlite");
    let stale_reused_db = base.join("main-stale-reused.sqlite");
    let stale_reused_report = pipeline::build(&ws_main, &stale_reused_db, None)
        .expect("reused build with one stale linked file");
    assert_eq!(
        stale_reused_report
            .pipeline
            .as_ref()
            .expect("pipeline metrics")
            .linked_facts_hits,
        1,
        "only unchanged linked file should be reused: {stale_reused_report:?}"
    );
    // Compare against a truly cold build with linked DB moved aside.
    let linked_backup = base.join("linked-backup.sqlite");
    fs::rename(&linked_db, &linked_backup).unwrap();
    let stale_cold_report = pipeline::build(&ws_main, &stale_cold_db, None)
        .expect("cold build with modified linked file");
    assert_eq!(
        stale_reused_report.output_root, stale_cold_report.output_root,
        "mixed reused + re-extracted build must match cold build output_root"
    );
    assert_eq!(stale_reused_report.files, stale_cold_report.files);
    assert_eq!(
        snapshot_graph(&stale_reused_db, &ws_main),
        snapshot_graph(&stale_cold_db, &ws_main),
        "mixed reused + re-extracted build must match cold nodes and edges"
    );

    // 4. Schema mismatch fails closed cleanly to cold extraction.
    fs::write(ws_linked.join("src/orders.py"), orders_v1).unwrap();
    let restored_cold_db = base.join("main-restored-cold.sqlite");
    let restored_cold_report = pipeline::build(&ws_main, &restored_cold_db, None)
        .expect("cold build with restored linked file");
    let restored_cold_root = restored_cold_report.output_root.clone();
    assert_eq!(restored_cold_report.files, cold_report.files);
    let restored_cold_graph = snapshot_graph(&restored_cold_db, &ws_main);
    assert_eq!(
        restored_cold_graph, cold_graph,
        "restored linked file must produce identical graph as initial cold build"
    );
    fs::rename(&linked_backup, &linked_db).unwrap();
    {
        let conn = Connection::open(&linked_db).unwrap();
        conn.execute(
            "UPDATE metadata SET value='999' WHERE key='schema_version'",
            [],
        )
        .unwrap();
    }
    let mismatch_db = base.join("main-schema-mismatch.sqlite");
    let mismatch_report = pipeline::build(&ws_main, &mismatch_db, None)
        .expect("build with incompatible linked schema");
    assert_eq!(
        mismatch_report
            .pipeline
            .as_ref()
            .expect("pipeline metrics")
            .linked_facts_hits,
        0,
        "incompatible linked schema must fail closed"
    );
    assert_eq!(
        mismatch_report.output_root, restored_cold_root,
        "schema-mismatch fallback must match cold output_root"
    );
    assert_eq!(mismatch_report.files, restored_cold_report.files);

    // 5. Symlinked linked database path fails closed without following symlink.
    #[cfg(unix)]
    {
        let moved_db = base.join("moved-linked.sqlite");
        fs::rename(&linked_db, &moved_db).unwrap();
        std::os::unix::fs::symlink(&moved_db, &linked_db).unwrap();
        let symlink_db = base.join("main-symlink.sqlite");
        let symlink_report =
            pipeline::build(&ws_main, &symlink_db, None).expect("build with symlinked linked DB");
        assert_eq!(
            symlink_report
                .pipeline
                .as_ref()
                .expect("pipeline metrics")
                .linked_facts_hits,
            0,
            "symlinked linked database must fail closed"
        );
        assert_eq!(symlink_report.output_root, restored_cold_root);
    }

    // 6. Manifest identity & MainRegistration fail-closed parity (F1 + F2).
    let ws_ep = base.join("ep-commerce");
    let ws_ep_main = base.join("ep-main");
    fs::create_dir_all(ws_ep.join("src")).unwrap();
    fs::create_dir_all(ws_ep_main.join("src")).unwrap();
    fs::write(ws_ep_main.join("src/app.py"), "def run():\n    return 1\n").unwrap();
    fs::write(ws_ep.join("src/orders.py"), orders_v1).unwrap();
    fs::write(
        ws_ep.join("pyproject.toml"),
        "[project]\nname = \"commerce\"\nversion = \"0.1.0\"\n[project.scripts]\ncommerce = \"orders:compute_total\"\n",
    )
    .unwrap();
    fs::write(
        ws_ep.join("acdd.yaml"),
        "adapter_version: 1\nroots:\n  - src\n",
    )
    .unwrap();
    fs::write(
        ws_ep_main.join("acdd.yaml"),
        format!(
            "adapter_version: 1\nroots:\n  - src\nlinked_workspaces:\n  - name: commerce\n    path: \"{}\"\n    roots:\n      - src\n",
            ws_ep.display()
        ),
    )
    .unwrap();
    let ep_linked_db = ws_ep.join(".acdd/code-map.sqlite");
    pipeline::build(&ws_ep, &ep_linked_db, None).expect("standalone ep linked build");
    let ep_reused_db = base.join("ep-main-reused.sqlite");
    let ep_reused = pipeline::build(&ws_ep_main, &ep_reused_db, None).expect("ep reused build");
    assert_eq!(
        ep_reused
            .pipeline
            .as_ref()
            .expect("pipeline metrics")
            .linked_facts_hits,
        0,
        "MainRegistration file must fail closed to cold extraction"
    );
    let ep_linked_bak = base.join("ep-linked-bak.sqlite");
    fs::rename(&ep_linked_db, &ep_linked_bak).unwrap();
    let ep_cold_db = base.join("ep-main-cold.sqlite");
    let ep_cold = pipeline::build(&ws_ep_main, &ep_cold_db, None).expect("ep cold build");
    assert_eq!(
        ep_reused.output_root, ep_cold.output_root,
        "MainRegistration fallback must match cold output_root bit-for-bit"
    );
    assert_eq!(ep_reused.files, ep_cold.files);
    assert_eq!(
        snapshot_graph(&ep_reused_db, &ws_ep_main),
        snapshot_graph(&ep_cold_db, &ws_ep_main),
        "MainRegistration node ids and edges must match cold extraction"
    );
    // Mutate only pyproject.toml [project.scripts] without rebuilding linked DB -> stale manifest fails closed.
    fs::rename(&ep_linked_bak, &ep_linked_db).unwrap();
    fs::write(
        ws_ep.join("pyproject.toml"),
        "[project]\nname = \"commerce\"\nversion = \"0.1.0\"\n[project.scripts]\nshop = \"orders:compute_total\"\n",
    )
    .unwrap();
    let stale_manifest_db = base.join("ep-main-stale-manifest.sqlite");
    let stale_manifest_report =
        pipeline::build(&ws_ep_main, &stale_manifest_db, None).expect("stale manifest build");
    assert_eq!(
        stale_manifest_report
            .pipeline
            .as_ref()
            .expect("pipeline metrics")
            .linked_facts_hits,
        0,
        "stale linked manifest_digest must fail closed"
    );
    fs::remove_file(&ep_linked_db).unwrap();
    let stale_manifest_cold_db = base.join("ep-main-stale-manifest-cold.sqlite");
    let stale_manifest_cold_report = pipeline::build(&ws_ep_main, &stale_manifest_cold_db, None)
        .expect("stale manifest cold build");
    assert_eq!(
        stale_manifest_report.output_root, stale_manifest_cold_report.output_root,
        "stale manifest fallback must match cold output_root bit-for-bit"
    );
    assert_eq!(
        stale_manifest_report.files,
        stale_manifest_cold_report.files
    );
}

#[test]
fn registry_ownership_parity_across_dead_tails_query_full_and_isolated_lint() {
    use acdd_code::spectrum::lint::{run_lint_with_diff, LintRequest};
    use acdd_code::spectrum::traversal;
    use std::collections::BTreeSet;

    let temp_dir = acdd_core::fs::temp::ScopedTempDir::create("acdd-reg-owner").unwrap();
    let base = temp_dir.path();
    let ws_main = base.join("main");
    let ws_ext = base.join("ext");
    fs::create_dir_all(ws_main.join("app")).unwrap();
    fs::create_dir_all(ws_main.join(".acdd/frameworks")).unwrap();
    fs::create_dir_all(ws_ext.join("pkg")).unwrap();
    fs::create_dir_all(ws_ext.join(".acdd/frameworks")).unwrap();

    fs::write(
        ws_main.join(".acdd/frameworks/main.toml"),
        "subclass_entrypoints = [\"PrimaryPlugin\"]\n",
    )
    .unwrap();
    fs::write(
        ws_main.join("app/mod.py"),
        "class PrimaryPlugin:\n    pass\n\
class LinkedPlugin:\n    pass\n\
class PrimarySub(PrimaryPlugin):\n    def on_primary(self):\n        raise NotImplementedError\n\
class PrimaryCross(LinkedPlugin):\n    def on_primary_cross(self):\n        return 2\n",
    )
    .unwrap();
    fs::write(
        ws_ext.join(".acdd/frameworks/ext.toml"),
        "subclass_entrypoints = [\"LinkedPlugin\"]\n",
    )
    .unwrap();
    fs::write(
        ws_ext.join("pkg/mod.py"),
        "class PrimaryPlugin:\n    pass\n\
class LinkedPlugin:\n    pass\n\
class LinkedSub(LinkedPlugin):\n    def on_linked(self):\n        return 1\n\
class LinkedCross(PrimaryPlugin):\n    def on_linked_cross(self):\n        return 2\n",
    )
    .unwrap();
    fs::write(
        ws_main.join("acdd.yaml"),
        format!(
            "adapter_version: 1\nroots: [app]\nlinked_workspaces:\n  - name: ext\n    path: \"{}\"\n    roots: [pkg]\n    lint: true\n",
            ws_ext.display()
        ),
    )
    .unwrap();

    let db_path = ws_main.join(".acdd/code-map.sqlite");
    acdd_code::pipeline::build(&ws_main, &db_path, None).expect("build indexed workspace");
    let conn = rusqlite::Connection::open(&db_path).expect("open db");
    let opts = page(100);

    let run_dead_tail_names = |categories: &[acdd_code::lint_contract::LintCategory],
                               rule_ids: Option<&[String]>,
                               root: Option<&std::path::Path>| {
        let req = LintRequest {
            target: None,
            paths: None,
            categories: Some(categories),
            rule_ids,
            minimum_severity: None,
            architecture: None,
            workspace_root: root,
            page: &opts,
        };
        let report =
            serde_json::to_value(run_lint_with_diff(&conn, &req, None).expect("run lint")).unwrap();
        report["items"]
            .as_array()
            .unwrap()
            .iter()
            .filter(|v| v["rule_id"].as_str() == Some("dead_tails.unreachable"))
            .filter_map(|v| v["symbol"].as_str().map(str::to_owned))
            .collect::<BTreeSet<_>>()
    };

    // Query path relies on metadata WorkspaceRoot fallback (no explicit root argument).
    let query_res = crate::query_op(
        &conn,
        "dead_tails",
        None,
        None,
        2,
        traversal::ImpactDirection::Inbound,
        &opts,
    )
    .expect("query dead_tails");
    let query_dead: BTreeSet<String> = query_res["dead_tails"]["items"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(|v| v["qualname"].as_str().map(str::to_owned))
        .collect();

    // Running arch.design_depth.pass_through and dead_tails.unreachable in one request shares one LintIndexData.
    let combined_ids = vec![
        "arch.design_depth.pass_through".to_owned(),
        "dead_tails.unreachable".to_owned(),
    ];
    let combined_dead = run_dead_tail_names(
        &[
            acdd_code::lint_contract::LintCategory::Arch,
            acdd_code::lint_contract::LintCategory::DeadTails,
        ],
        Some(&combined_ids),
        Some(&ws_main),
    );
    let isolated_ids = vec!["dead_tails.unreachable".to_owned()];
    let isolated_dead = run_dead_tail_names(
        &[acdd_code::lint_contract::LintCategory::DeadTails],
        Some(&isolated_ids),
        Some(&ws_main),
    );
    let full_dead = run_dead_tail_names(
        acdd_code::lint_contract::LintCategory::ALL,
        None,
        Some(&ws_main),
    );

    let has_suffix = |set: &BTreeSet<String>, suffix: &str| set.iter().any(|s| s.ends_with(suffix));
    for (label, set) in [
        ("query", &query_dead),
        ("full", &full_dead),
        ("isolated", &isolated_dead),
        ("combined", &combined_dead),
    ] {
        assert!(
            !has_suffix(set, "on_primary"),
            "{label}: primary pack must keep on_primary live: {set:?}"
        );
        assert!(
            has_suffix(set, "on_primary_cross"),
            "{label}: linked pack must not leak into primary: {set:?}"
        );
        assert!(
            !has_suffix(set, "on_linked"),
            "{label}: linked pack must keep on_linked live: {set:?}"
        );
        assert!(
            has_suffix(set, "on_linked_cross"),
            "{label}: primary pack must not leak into linked: {set:?}"
        );
    }
    assert_eq!(query_dead, full_dead);
    assert_eq!(isolated_dead, full_dead);
    assert_eq!(combined_dead, full_dead);

    // Live-edit pulse and full lint must agree on a workspace with a local framework pack and no pyproject.toml.
    let stub_rule = vec!["syntax.reachable_stub".to_owned()];
    let full_stub_req = LintRequest {
        target: None,
        paths: None,
        categories: Some(&[acdd_code::lint_contract::LintCategory::Syntax]),
        rule_ids: Some(&stub_rule),
        minimum_severity: None,
        architecture: None,
        workspace_root: Some(&ws_main),
        page: &opts,
    };
    let full_stub_report = serde_json::to_value(
        run_lint_with_diff(&conn, &full_stub_req, None).expect("full stub lint"),
    )
    .unwrap();
    let full_has_stub = full_stub_report["items"]
        .as_array()
        .unwrap()
        .iter()
        .any(|v| {
            v["rule_id"].as_str() == Some("syntax.reachable_stub")
                && v["symbol"]
                    .as_str()
                    .is_some_and(|s| s.ends_with("on_primary"))
        });
    assert!(
        full_has_stub,
        "full lint must report reachable stub on primary pack entrypoint: {full_stub_report}"
    );
    let policy = acdd_core::path_policy::WorkspacePathPolicy::default();
    let pulse = acdd_code::reader::codemap::evaluate_edit_pulse(
        None,
        &acdd_code::spectrum::lint::EditPulseRequest {
            workspace_root: &ws_main,
            paths: &[String::from("app/mod.py")],
            architecture: None,
            policy: &policy,
            git_baseline: None,
            adapter: None,
            link_fn: Some(acdd_code::linker::link_compact_with_typed_registry),
        },
    )
    .expect("edit pulse without pyproject.toml");
    let pulse_has_stub = pulse.findings.iter().any(|f| {
        f.kind == "rule"
            && f.path == "app/mod.py"
            && f.message.contains("syntax.reachable_stub")
            && f.message.contains("on_primary")
    });
    assert!(
        pulse_has_stub,
        "edit_pulse must load .acdd/frameworks packs even without dependency manifests: {:?}",
        pulse.findings
    );
}

#[test]
fn standalone_worktree_db_bypasses_overlay_drift_while_overlay_stays_fail_closed() {
    use acdd_code::store::facade::overlay;
    use std::path::{Path, PathBuf};
    use std::process::Command;

    let run = |prog: &str, dir: Option<&Path>, args: &[&str]| {
        let mut cmd = Command::new(prog);
        if let Some(dir) = dir {
            cmd.current_dir(dir);
        }
        cmd.args(args)
            .env_remove("ACDD_DB")
            .env_remove("ACDD_RUN")
            .env_remove("ACDD_WORKSPACE_ROOT")
            .env_remove("ACDD_WORKTREE")
            .output()
            .expect("run command")
    };
    let git = |dir: &Path, args: &[&str]| {
        let mut full = vec![
            "-c",
            "commit.gpgsign=false",
            "-c",
            "user.name=Test",
            "-c",
            "user.email=test@example.com",
        ];
        full.extend_from_slice(args);
        let out = run("git", Some(dir), &full);
        assert!(
            out.status.success(),
            "git {args:?}: {}",
            String::from_utf8_lossy(&out.stderr)
        );
    };

    let dir = acdd_core::fs::temp::ScopedTempDir::create("contextunity-test-wt-standalone")
        .expect("temp dir");
    let primary = dir.path().join("primary");
    fs::create_dir_all(primary.join("src")).unwrap();
    fs::write(primary.join("acdd.yaml"), "roots:\n  - src\n").unwrap();
    fs::write(primary.join("src/app.py"), "def run():\n    return 1\n").unwrap();
    git(&primary, &["init", "-b", "main"]);
    git(&primary, &["add", "-A"]);
    git(&primary, &["commit", "-m", "initial"]);

    let primary_db = primary.join(".acdd/code-map.sqlite");
    pipeline::build(&primary, &primary_db, None).expect("primary build");

    let wt = primary.join(".worktrees/wt-pack");
    fs::create_dir_all(wt.parent().unwrap()).unwrap();
    git(
        &primary,
        &[
            "worktree",
            "add",
            "-b",
            "wt-pack",
            wt.to_str().unwrap(),
            "HEAD",
        ],
    );
    let wt_db = wt.join(".acdd/code-map.sqlite");

    // Clean policy, NO standalone DB -> writes primary overlay, never creates wt DB.
    fs::write(wt.join("src/app.py"), "def run():\n    return 2\n").unwrap();
    pipeline::delta_with_selection(&wt, &wt_db, &[PathBuf::from("src/app.py")], None)
        .expect("overlay delta");
    assert!(
        !wt_db.exists(),
        "overlay mode must not create standalone worktree DB"
    );
    assert!(
        primary.join(".acdd/overlays").is_dir(),
        "overlay dir should exist"
    );
    let ov_path = overlay::overlay_path_for_worktree(&primary, &wt).unwrap();
    assert!(ov_path.is_file(), "overlay delta must create overlay file");
    let ov_reader = CodeMapReader::open_with_overlay(&primary_db, &ov_path).expect("open overlay");
    let ov_overview = serde_json::to_value(
        ov_reader
            .overview_with_options(&reader::OverviewOptions {
                aspects: None,
                lint: None,
                page: &page(20),
            })
            .expect("overlay overview"),
    )
    .unwrap();
    assert_eq!(ov_overview["counts"]["files"], 1);
    drop(ov_reader);

    // Standalone build in linked worktree -> query/lint against standalone DB succeed.
    let pack = |id: &str| format!("subclass_entrypoints:\n  - {id}\n");
    fs::create_dir_all(wt.join(".acdd/frameworks")).unwrap();
    fs::write(wt.join(".acdd/frameworks/custom.yaml"), pack("custom-1")).unwrap();
    pipeline::build(&wt, &wt_db, None).expect("standalone wt build");
    assert!(wt_db.is_file(), "standalone build must create worktree DB");
    let wt_reader = CodeMapReader::open(&wt_db, &wt).expect("open standalone wt db");
    wt_reader
        .overview_with_options(&reader::OverviewOptions {
            aspects: None,
            lint: None,
            page: &page(20),
        })
        .expect("standalone wt overview");
    drop(wt_reader);

    // Stale standalone DB -> delta refreshes directly (0 drift).
    fs::write(wt.join(".acdd/frameworks/custom.yaml"), pack("custom-2")).unwrap();
    assert!(overlay::boundary_entry(&wt, None).unwrap().is_some());
    pipeline::delta_with_selection(&wt, &wt_db, &[PathBuf::from("src/app.py")], None)
        .expect("standalone delta refresh");

    // Explicit primary DB fails closed with DB_WORKSPACE_ROOT_MISMATCH.
    let mismatch_err = CodeMapReader::open(&primary_db, &wt)
        .err()
        .expect("explicit primary DB must fail closed")
        .to_string();
    assert!(
        mismatch_err.contains("DB_WORKSPACE_ROOT_MISMATCH")
            || mismatch_err.contains("database belongs to a different workspace"),
        "expected DB_WORKSPACE_ROOT_MISMATCH, got: {mismatch_err}"
    );

    // Symlink at worktree default DB path is rejected fail-closed before metadata inspection.
    #[cfg(unix)]
    {
        fs::remove_file(&wt_db).unwrap();
        std::os::unix::fs::symlink(&primary_db, &wt_db).unwrap();
        assert!(overlay::boundary_entry(&wt, None).unwrap().is_some());
    }

    // Missing standalone DB + missing primary DB -> fails closed with PRIMARY_INDEX_MISSING.
    fs::remove_file(&wt_db).unwrap();
    fs::remove_file(&primary_db).unwrap();
    let missing_err =
        pipeline::delta_with_selection(&wt, &wt_db, &[PathBuf::from("src/app.py")], None)
            .unwrap_err()
            .to_string();
    assert!(
        missing_err.contains("PRIMARY_INDEX_MISSING"),
        "expected PRIMARY_INDEX_MISSING, got: {missing_err}"
    );
}

#[test]
fn linked_worktree_overlay_skip_only_lifecycle_and_directory_coverage() {
    use std::path::PathBuf;
    let dir = crate::common::Workspace::new();
    let primary = dir.root().join("primary");
    let wt = dir.root().join("wt");
    fs::create_dir_all(primary.join("src")).unwrap();
    fs::write(
        primary.join("acdd.yaml"),
        "limits:\n  max_file_bytes: 64\n  max_total_bytes: 10000\n  allow_broad_root: true\n",
    )
    .unwrap();
    fs::write(primary.join("src/app.py"), "def app():\n    return 1\n").unwrap();
    for args in [
        &["init", "-q"][..],
        &["config", "user.email", "t@example.com"],
        &["config", "user.name", "t"],
        &["config", "commit.gpgsign", "false"],
        &["add", "."],
        &["commit", "-q", "-m", "init"],
        &[
            "worktree",
            "add",
            "-q",
            "-b",
            "wt-skip",
            wt.to_str().unwrap(),
        ],
    ] {
        let status = std::process::Command::new("git")
            .args(args)
            .current_dir(&primary)
            .status()
            .unwrap();
        assert!(status.success(), "git {args:?} failed");
    }
    let primary_db = primary.join(".acdd/code-map.sqlite");
    let wt_db = wt.join(".acdd/code-map.sqlite");
    let read_overview = |r: &CodeMapReader| {
        serde_json::to_value(
            r.overview_with_options(&reader::OverviewOptions {
                page: &page(20),
                aspects: None,
                lint: None,
            })
            .unwrap(),
        )
        .unwrap()
    };

    // Untracked indexed file must not inflate tracked directory_coverage above tracked count.
    fs::write(primary.join("src/untracked.py"), "def u():\n    return 2\n").unwrap();
    pipeline::build(&primary, &primary_db, None).unwrap();
    let primary_ov = read_overview(&CodeMapReader::open(&primary_db, &primary).unwrap());
    let src_cov = primary_ov["directory_coverage"]
        .as_array()
        .unwrap()
        .iter()
        .find(|d| d["directory"] == "src")
        .unwrap();
    assert_eq!(src_cov["indexed"], 1);
    assert_eq!(src_cov["tracked"], 1);

    // Linked-worktree skip-only lifecycle: add, repeat read, resize, delete.
    fs::write(wt.join("src/big.py"), "x = 1\n".repeat(20)).unwrap();
    pipeline::delta_with_selection(&wt, &wt_db, &[PathBuf::from("src/big.py")], None).unwrap();
    let overlay_path =
        acdd_code::store::facade::overlay::overlay_path_for_worktree(&primary, &wt).unwrap();
    let ov1 = read_overview(&CodeMapReader::open_with_overlay(&primary_db, &overlay_path).unwrap());
    assert_eq!(ov1["skipped_files"]["total"], 1);
    assert_eq!(ov1["skipped_files"]["largest"][0]["path"], "src/big.py");
    assert_eq!(ov1["skipped_files"]["largest"][0]["bytes"], 120);

    // Composed overlay DB must pass full commitments::verify after skip-only refresh (D1).
    let composed_path = overlay_path.with_file_name(format!(
        "{}.composed.sqlite",
        overlay_path.file_name().unwrap().to_string_lossy()
    ));
    assert!(composed_path.is_file(), "composed overlay DB missing");
    let composed_conn = rusqlite::Connection::open(&composed_path).unwrap();
    acdd_code::store::commitments::verify(&composed_conn).unwrap();
    drop(composed_conn);

    // Repeat read is a no-op with identical skipped entry.
    let ov2 = read_overview(&CodeMapReader::open_with_overlay(&primary_db, &overlay_path).unwrap());
    assert_eq!(ov2["skipped_files"]["total"], 1);
    assert_eq!(ov2["skipped_files"]["largest"][0]["path"], "src/big.py");
    assert_eq!(ov2["skipped_files"]["largest"][0]["bytes"], 120);

    // Resize skipped file updates byte count in overview (invalidates overlay_generation).
    fs::write(wt.join("src/big.py"), "x = 1\n".repeat(30)).unwrap();
    pipeline::delta_with_selection(&wt, &wt_db, &[PathBuf::from("src/big.py")], None).unwrap();
    let ov3 = read_overview(&CodeMapReader::open_with_overlay(&primary_db, &overlay_path).unwrap());
    assert_eq!(ov3["skipped_files"]["total"], 1);
    assert_eq!(ov3["skipped_files"]["largest"][0]["bytes"], 180);

    // Delete skipped file clears it from overview.
    fs::remove_file(wt.join("src/big.py")).unwrap();
    pipeline::delta_with_selection(&wt, &wt_db, &[PathBuf::from("src/big.py")], None).unwrap();
    let ov4 = if overlay_path.is_file() {
        read_overview(&CodeMapReader::open_with_overlay(&primary_db, &overlay_path).unwrap())
    } else {
        read_overview(&CodeMapReader::open(&primary_db, &primary).unwrap())
    };
    assert!(ov4.get("skipped_files").is_none());

    // Primary delta picks up a skip-only addition without cold rebuild.
    fs::write(primary.join("src/primary_big.py"), "p = 1\n".repeat(20)).unwrap();
    pipeline::delta_with_selection(
        &primary,
        &primary_db,
        &[PathBuf::from("src/primary_big.py")],
        None,
    )
    .unwrap();
    let p_ov = read_overview(&CodeMapReader::open(&primary_db, &primary).unwrap());
    assert_eq!(p_ov["skipped_files"]["total"], 1);
    assert_eq!(
        p_ov["skipped_files"]["largest"][0]["path"],
        "src/primary_big.py"
    );
    assert_eq!(p_ov["skipped_files"]["largest"][0]["bytes"], 120);
}
