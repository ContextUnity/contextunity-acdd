use acdd_core::response::{QueryOptions, ResponsePolicy};
use acdd_index::db::reader;
use acdd_index::scanner;
use contextunity_acdd::mcp::server::Server;
use std::fs;
use std::time::{SystemTime, UNIX_EPOCH};

fn page(limit: usize) -> QueryOptions {
    QueryOptions::resolve(&ResponsePolicy::default(), Some(limit), 0, None, None).unwrap()
}

#[test]
fn test_multi_workspace_indexing_and_resilience() {
    let nonce = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    let temp_base =
        std::env::temp_dir().join(format!("test_acdd_mw_{}_{}", std::process::id(), nonce));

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
    let server = Server::new(ws_traverse.clone(), db_path.clone());

    // 5. Initial read: should index traverse + commerce + gridviewspec
    let overview_res = server
        .read(|conn| {
            let ov = conn.overview_with_options(&reader::OverviewOptions {
                aspects: None,
                page: &page(100),
            })?;
            Ok(ov)
        })
        .expect("read overview");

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
    let inspect_opts = acdd_index::db::symbols::InspectOptions {
        show_doc: false,
        source: &src_opts,
        coverage: acdd_core::response::CoverageOptions::default(),
        page: &page_100,
    };
    // Check symbols from all workspaces are queryable
    let node_check = server
        .read(|conn| {
            // Inspect symbol from traverse
            let tr = conn
                .inspect_with_path_options(
                    &ws_traverse,
                    "function:run_traverse",
                    None,
                    &inspect_opts,
                )
                .is_ok();
            // Inspect symbol from commerce
            let cm = conn
                .inspect_with_path_options(
                    &ws_traverse,
                    "function:revert_confirmed_bindings",
                    None,
                    &inspect_opts,
                )
                .is_ok();
            // Inspect symbol from gridviewspec
            let gr = conn
                .inspect_with_path_options(
                    &ws_traverse,
                    "interface:GridColumn",
                    None,
                    &inspect_opts,
                )
                .is_ok();
            Ok(serde_json::json!({
                "tr": tr,
                "cm": cm,
                "gr": gr,
            }))
        })
        .expect("check symbols");
    assert!(
        node_check["tr"].as_bool().unwrap(),
        "run_traverse should be found"
    );
    assert!(
        node_check["cm"].as_bool().unwrap(),
        "revert_confirmed_bindings should be found"
    );
    assert!(
        node_check["gr"].as_bool().unwrap(),
        "GridColumn should be found"
    );

    // Check docs from both traverse and commerce are indexed
    let doc_check = server
        .read(|conn| {
            let tr_doc = conn.search_docs_with_options(
                "Route Planning",
                &reader::DocSearchOptions {
                    doc_type: None,
                    component: None,
                    include_excerpt: false,
                    page: &page(5),
                },
            )?;
            let cm_doc = conn.search_docs_with_options(
                "Binding Rules",
                &reader::DocSearchOptions {
                    doc_type: None,
                    component: None,
                    include_excerpt: false,
                    page: &page(5),
                },
            )?;
            Ok(serde_json::json!({
                "tr_sections": tr_doc["sections"]["items"].as_array().unwrap().len(),
                "cm_sections": cm_doc["sections"]["items"].as_array().unwrap().len(),
            }))
        })
        .expect("check docs");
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

    // 7. Next read: server must detect missing workspace, skip it, and automatically reindex without errors!
    let overview_res2 = server
        .read(|conn| {
            let ov = conn.overview_with_options(&reader::OverviewOptions {
                aspects: None,
                page: &page(100),
            })?;
            Ok(ov)
        })
        .expect("read overview after workspace removed");

    let file_count2 = overview_res2["counts"]["files"].as_i64().unwrap_or(0);
    // 2 files in traverse + 2 in commerce = 4 files (gridviewspec safely purged)
    assert_eq!(
        file_count2, 4,
        "expected 4 indexed files after gridviewspec removed"
    );

    let node_check2 = server
        .read(|conn| {
            let tr = conn
                .inspect_with_path_options(
                    &ws_traverse,
                    "function:run_traverse",
                    None,
                    &inspect_opts,
                )
                .is_ok();
            let cm = conn
                .inspect_with_path_options(
                    &ws_traverse,
                    "function:revert_confirmed_bindings",
                    None,
                    &inspect_opts,
                )
                .is_ok();
            let gr = conn
                .inspect_with_path_options(
                    &ws_traverse,
                    "interface:GridColumn",
                    None,
                    &inspect_opts,
                )
                .is_ok();
            Ok(serde_json::json!({
                "tr": tr,
                "cm": cm,
                "gr": gr,
            }))
        })
        .expect("check symbols after removal");
    assert!(
        node_check2["tr"].as_bool().unwrap(),
        "run_traverse should still exist"
    );
    assert!(
        node_check2["cm"].as_bool().unwrap(),
        "revert_confirmed_bindings should still exist"
    );
    assert!(
        !node_check2["gr"].as_bool().unwrap(),
        "GridColumn should be removed"
    );

    fs::remove_dir_all(&temp_base).unwrap();
}

#[test]
fn test_linked_workspace_toggle_enabled() {
    let temp_base = std::env::temp_dir().join(format!("acdd_test_enabled_{}", std::process::id()));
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
    let adapter = scanner::load_adapter(&ws_main, None).unwrap();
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
    let adapter = scanner::load_adapter(&ws_main, None).unwrap();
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
    let adapter = scanner::load_adapter(&ws_main, None).unwrap();
    assert_eq!(adapter.linked_workspaces.len(), 1);
    assert_eq!(adapter.linked_workspaces[0].name, "sibling");

    fs::remove_dir_all(&temp_base).unwrap();
}

#[test]
fn test_linked_workspace_manifest_outside_roots_does_not_cause_admission_loop() {
    let nonce = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    let temp_base = std::env::temp_dir().join(format!(
        "test_acdd_mw_loop_{}_{}",
        std::process::id(),
        nonce
    ));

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
    let server = Server::new(ws_main.clone(), db_path);

    // Initial read must succeed without looping or erroring on admission
    let res = server.read(|conn| {
        let ov = conn.overview_with_options(&reader::OverviewOptions {
            aspects: None,
            page: &page(100),
        })?;
        Ok(ov)
    });

    assert!(
        res.is_ok(),
        "server read must succeed without admission failure: {:?}",
        res.err()
    );

    fs::remove_dir_all(&temp_base).unwrap();
}

#[test]
fn test_linked_workspaces_lint_flag_and_discovery_matrix() {
    use acdd_core::lint::{LintCategory, LintSeverity};
    use acdd_index::db::{lint::LintRequest, symbols::SearchOptions};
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
    let server = Server::new(ws_main.root().to_path_buf(), db_path);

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
    let phase1 = server
        .read(|conn| {
            let all_lint = conn.run_lint_with_diff(
                &LintRequest {
                    target: None,
                    paths: None,
                    categories: Some(LintCategory::ALL),
                    rule_ids: None,
                    minimum_severity: Some(LintSeverity::Warn),
                    architecture: None,
                    workspace_root: Some(ws_main.root()),
                    page: &page_100,
                },
                None,
            )?;
            let targeted_default_file = conn.run_lint_with_diff(
                &LintRequest {
                    target: Some("[ws_default]/src/broken.py"),
                    paths: None,
                    categories: Some(LintCategory::ALL),
                    rule_ids: None,
                    minimum_severity: Some(LintSeverity::Warn),
                    architecture: None,
                    workspace_root: Some(ws_main.root()),
                    page: &page_100,
                },
                None,
            )?;
            let targeted_explicit_off_file = conn.run_lint_with_diff(
                &LintRequest {
                    target: Some("[ws_explicit_off]/src/broken.py"),
                    paths: None,
                    categories: Some(LintCategory::ALL),
                    rule_ids: None,
                    minimum_severity: Some(LintSeverity::Warn),
                    architecture: None,
                    workspace_root: Some(ws_main.root()),
                    page: &page_100,
                },
                None,
            )?;
            let targeted_opt_in_file = conn.run_lint_with_diff(
                &LintRequest {
                    target: Some("[ws_opt_in]/src/broken.py"),
                    paths: None,
                    categories: Some(LintCategory::ALL),
                    rule_ids: None,
                    minimum_severity: Some(LintSeverity::Warn),
                    architecture: None,
                    workspace_root: Some(ws_main.root()),
                    page: &page_100,
                },
                None,
            )?;
            let targeted_root = conn.run_lint_with_diff(
                &LintRequest {
                    target: Some("[ws_default]"),
                    paths: None,
                    categories: Some(LintCategory::ALL),
                    rule_ids: None,
                    minimum_severity: Some(LintSeverity::Warn),
                    architecture: None,
                    workspace_root: Some(ws_main.root()),
                    page: &page_100,
                },
                None,
            )?;
            let doc = conn.get_doc_paged("[ws_default]/docs/rules.md", None, false, &page(20))?;
            let doc_search = conn.search_docs_with_options(
                "Linked Discovery",
                &reader::DocSearchOptions {
                    doc_type: None,
                    component: None,
                    include_excerpt: false,
                    page: &page(10),
                },
            )?;
            let sym_search = conn.search_results_with_navigation(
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
            )?;
            let enforced = conn.enforced_invariant_ids(&[])?;
            Ok(json!({
                "all_lint": all_lint,
                "targeted_default_file_total": targeted_default_file["total"],
                "targeted_explicit_off_file_total": targeted_explicit_off_file["total"],
                "targeted_opt_in_file": targeted_opt_in_file,
                "targeted_root_total": targeted_root["total"],
                "doc": doc,
                "doc_search": doc_search,
                "sym_search": sym_search,
                "enforced": enforced.into_iter().collect::<Vec<_>>(),
            }))
        })
        .expect("phase 1 lint and discovery");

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
        phase1["doc_search"]["sections"]["total"]
            .as_u64()
            .unwrap_or(0)
            > 0,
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

    // 2. Toggle lint flags in acdd.yaml -> adapter.digest triggers clean metadata update.
    write_cfg(Some(true), false);
    let phase2 = server
        .read(|conn| {
            conn.run_lint_with_diff(
                &LintRequest {
                    target: None,
                    paths: None,
                    categories: Some(LintCategory::ALL),
                    rule_ids: None,
                    minimum_severity: Some(LintSeverity::Warn),
                    architecture: None,
                    workspace_root: Some(ws_main.root()),
                    page: &page_100,
                },
                None,
            )
            .map_err(Into::into)
        })
        .expect("phase 2 lint after toggle");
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
