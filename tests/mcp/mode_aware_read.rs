//! Seam proof tests for UX-005 Wave 1: governance summaries, overview zones/rules,
//! batched enclosing_symbol lookup, batched inbound_callers, and federated search.

use acdd_core::response::{Detail, QueryOptions, ResponsePolicy};
use acdd_index::db::{
    reader::{
        self, batch_enclosing_ranges, overview_for_path, overview_with_options, preload_governance,
        OverviewOptions,
    },
    symbols::{
        search_federated, search_results_with_navigation, search_with_options, SearchOptions,
        SearchScope,
    },
};

fn page_at(limit: usize, offset: usize, generation: Option<&str>) -> QueryOptions {
    QueryOptions::resolve(
        &ResponsePolicy::default(),
        Some(limit),
        offset,
        Some(Detail::Compact),
        generation.map(str::to_owned),
    )
    .unwrap()
}

fn seeded_workspace() -> crate::common::Workspace {
    let ws = crate::common::Workspace::with_files(&[
        ("acdd.yaml", "sensitive:\n  - secrets.env\n"),
        (
            ".acdd/lint/architecture.yaml",
            concat!(
                "zones:\n",
                "  core_zone:\n",
                "    - \"src/core/**\"\n",
                "  py_zone:\n",
                "    - \"src/core/**/*.py\"\n",
                "rules:\n",
                "  - id: ARCH-CORE-NO-IO\n",
                "    severity: error\n",
                "    kind: forbid_dependency\n",
                "    from:\n",
                "      zones: [core_zone]\n",
                "      languages: [\"rust\"]\n",
                "      exclude_paths: [\"src/core/excluded.rs\"]\n",
                "    to:\n",
                "      paths: [\"src/io/**\"]\n",
                "    message: \"Core must not import IO\"\n",
                "    invariant: INV-CORE-PURE\n",
                "  - id: ARCH-PY-PURE\n",
                "    severity: warn\n",
                "    kind: forbid_dependency\n",
                "    from:\n",
                "      zones: [py_zone]\n",
                "    to:\n",
                "      paths: [\"src/io/**\"]\n",
                "    message: \"Python core helpers remain pure\"\n",
            ),
        ),
        (
            "src/core/lib.rs",
            concat!(
                "pub fn core_outer() -> u32 {\n",
                "    fn inner() -> u32 {\n",
                "        42\n",
                "    }\n",
                "    inner()\n",
                "}\n",
                "pub fn core_unused() -> u32 { 7 }\n",
                "#[cfg(test)]\n",
                "mod tests {\n",
                "    use super::core_outer;\n",
                "    #[test]\n",
                "    fn test_alpha() { let _ = core_outer(); }\n",
                "    #[test]\n",
                "    fn test_beta() { let _ = core_outer(); }\n",
                "}\n",
            ),
        ),
        (
            "src/core/excluded.rs",
            "pub fn excluded_fn() -> u32 { 1 }\n",
        ),
        ("src/core/sub/helper.py", "def py_helper():\n    return 1\n"),
        (
            "Cargo.toml",
            "[package]\nname = \"demo\"\nversion = \"0.1.0\"\nedition = \"2021\"\n",
        ),
        ("src/lib.rs", "pub mod core;\n"),
        ("src/core/mod.rs", "pub mod lib;\n"),
        (
            "tests/ext_core.rs",
            concat!(
                "use demo::core::lib::core_outer;\n",
                "fn relay_cycle() -> u32 { relay_helper() }\n",
                "fn relay_helper() -> u32 { if false { relay_cycle() } else { core_outer() } }\n",
                "#[test]\n",
                "fn test_transitive_ext() { let _ = relay_helper(); }\n",
            ),
        ),
        (
            "docs/arch.md",
            concat!(
                "# Core Architecture\n\n",
                "## Invariants\n\n",
                "- INV-CORE-PURE: Core remains pure through [`core_outer`](../src/core/lib.rs#L1).\n",
                "- INV-CORE-EXTRA: Core extra rule through [`core_unused`](../src/core/lib.rs#L7).\n",
            ),
        ),
        (
            "docs/arch_dup1.md",
            "- INV-CORE-PURE: Core remains pure through [`core_outer`](../src/core/lib.rs#L1).\n",
        ),
        (
            "docs/arch_dup2.md",
            "- INV-CORE-PURE: Core remains pure through [`core_outer`](../src/core/lib.rs#L1).\n",
        ),
        (
            "docs/arch_dup3.md",
            "- INV-CORE-PURE: Core remains pure through [`core_outer`](../src/core/lib.rs#L1).\n",
        ),
        (
            "docs/arch_dup4.md",
            "- INV-CORE-PURE: Core remains pure through [`core_outer`](../src/core/lib.rs#L1).\n",
        ),
        (
            "docs/arch_zebra.md",
            "- INV-ZEBRA: Late invariant through [`core_outer`](../src/core/lib.rs#L1).\n",
        ),
    ]);
    ws.build();
    ws
}

fn count_executed_stmts<F, T>(conn: &rusqlite::Connection, f: F) -> (usize, T)
where
    F: FnOnce() -> T,
{
    unsafe extern "C" fn trace_cb(
        _mask: std::os::raw::c_uint,
        ctx: *mut std::os::raw::c_void,
        _p: *mut std::os::raw::c_void,
        _x: *mut std::os::raw::c_void,
    ) -> std::os::raw::c_int {
        let counter = &*(ctx as *const std::sync::atomic::AtomicUsize);
        counter.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        0
    }
    let count = std::sync::atomic::AtomicUsize::new(0);
    unsafe {
        rusqlite::ffi::sqlite3_trace_v2(
            conn.handle(),
            rusqlite::ffi::SQLITE_TRACE_STMT as u32,
            Some(trace_cb),
            (&count as *const std::sync::atomic::AtomicUsize) as *mut std::os::raw::c_void,
        );
    }
    let res = f();
    unsafe {
        rusqlite::ffi::sqlite3_trace_v2(conn.handle(), 0, None, std::ptr::null_mut());
    }
    (count.load(std::sync::atomic::Ordering::SeqCst), res)
}

#[test]
fn governance_summary_overview_zones_and_batched_enclosing_symbols() {
    let ws = seeded_workspace();
    let conn = reader::open(&ws.root().join(".acdd/code-map.sqlite"), ws.root()).unwrap();

    let protected_paths = vec!["Cargo.toml".to_string()];
    let (gov_stmts, preloaded) = count_executed_stmts(&conn, || {
        preload_governance(
            &conn,
            &[
                "src/core/lib.rs".to_string(),
                "src/core/excluded.rs".to_string(),
                "Cargo.toml".to_string(),
                "secrets.env".to_string(),
            ],
            &protected_paths,
            true,
        )
        .unwrap()
    });
    assert!(
        gov_stmts <= 6,
        "preload_governance must batch across paths in constant SQL statements, executed {gov_stmts}"
    );

    // Real file governance: zones, rules, indexed INV-* text, runnable covering tests (including transitive), and protected_paths.
    let gov = preloaded
        .cached_summary("src/core/lib.rs")
        .expect("preloaded summary")
        .clone();
    assert_eq!(gov.zones, vec!["core_zone"]);
    assert_eq!(gov.arch_rules, vec!["ARCH-CORE-NO-IO"]);
    assert!(!gov.protected);
    assert!(
        gov.invariants.iter().any(|inv| inv.id == "INV-CORE-PURE"
            && inv
                .rule
                .as_deref()
                .is_some_and(|r| r.contains("Core remains pure"))),
        "expected INV-CORE-PURE with rule text, got {:?}",
        gov.invariants
    );
    // Parity with canonical governing_invariants_for_scope (including repeated declarations across separate docs).
    let canonical_direct =
        reader::governing_invariants_for_scope(&conn, &["src/core/lib.rs".to_string()]).unwrap()
            ["direct"]
            .as_array()
            .unwrap()
            .iter()
            .map(|item| {
                (
                    item["id"].as_str().unwrap().to_owned(),
                    item["rule"].as_str().map(str::to_owned),
                )
            })
            .collect::<Vec<_>>();
    let preloaded_pairs = gov
        .invariants
        .iter()
        .map(|inv| (inv.id.clone(), inv.rule.clone()))
        .collect::<Vec<_>>();
    assert_eq!(preloaded_pairs.len(), 5);
    assert!(
        !preloaded_pairs.iter().any(|(id, _)| id == "INV-ZEBRA"),
        "5-row cap must displace later INV-ZEBRA"
    );
    assert_eq!(preloaded_pairs, canonical_direct);
    assert!(
        gov.covering_tests
            .iter()
            .any(|t| t == "src/core/lib.rs:test_alpha")
            && gov
                .covering_tests
                .iter()
                .any(|t| t == "src/core/lib.rs:test_beta")
            && gov
                .covering_tests
                .iter()
                .any(|t| t == "tests/ext_core.rs:test_transitive_ext"),
        "expected direct and transitive covering tests, got {:?}",
        gov.covering_tests
    );

    // Excluded file does not match ARCH-CORE-NO-IO.
    let excluded_gov = preloaded
        .cached_summary("src/core/excluded.rs")
        .expect("excluded summary");
    assert_eq!(excluded_gov.zones, vec!["core_zone"]);
    assert!(excluded_gov.arch_rules.is_empty());

    // Workflow protected_paths vs adapter sensitive: Cargo.toml is protected, secrets.env is not.
    assert!(
        preloaded
            .cached_summary("Cargo.toml")
            .expect("Cargo.toml summary")
            .protected
    );
    assert!(
        !preloaded
            .cached_summary("secrets.env")
            .expect("secrets.env summary")
            .protected
    );

    // Overview for directory prefix evaluates real indexed files (nested .py + .rs).
    let opts = page_at(10, 0, None);
    let path_ov = overview_for_path(&conn, "src/core", &opts).unwrap();
    assert_eq!(
        path_ov["lint_zones"],
        serde_json::json!(["core_zone", "py_zone"])
    );
    assert_eq!(
        path_ov["active_rules"],
        serde_json::json!(["ARCH-CORE-NO-IO", "ARCH-PY-PURE"])
    );

    let aspects = vec!["topology".to_string()];
    let full_ov = overview_with_options(
        &conn,
        &OverviewOptions {
            aspects: Some(&aspects),
            page: &opts,
        },
    )
    .unwrap();
    assert!(full_ov["lint_zones"]["core_zone"].is_array());
    assert_eq!(
        full_ov["active_rules"],
        serde_json::json!(["ARCH-CORE-NO-IO", "ARCH-PY-PURE"])
    );

    // Empty directory scope returns empty zones and active_rules (no synthetic probe).
    let empty_ov = overview_for_path(&conn, "src/missing", &opts).unwrap();
    assert_eq!(empty_ov["lint_zones"], serde_json::json!([]));
    assert_eq!(empty_ov["active_rules"], serde_json::json!([]));

    // Single-query batched enclosing_ranges lookup: spanning range (2, 5) resolves outer, not inner.
    let (enc_stmts, enclosed) = count_executed_stmts(&conn, || {
        batch_enclosing_ranges(
            &conn,
            "src/core/lib.rs",
            &[(1, 1), (3, 3), (2, 5), (99, 99)],
        )
        .unwrap()
    });
    assert_eq!(
        enc_stmts, 1,
        "batch_enclosing_ranges must execute one SQL statement for multiple ranges"
    );
    assert_eq!(
        enclosed.get(&(1, 1)).map(|s| s.selector.as_str()),
        Some("core_outer")
    );
    assert_eq!(
        enclosed.get(&(3, 3)).map(|s| s.selector.as_str()),
        Some("inner")
    );
    assert_eq!(
        enclosed.get(&(2, 5)).map(|s| s.selector.as_str()),
        Some("core_outer")
    );
    assert!(!enclosed.contains_key(&(99, 99)));

    // Live reader footer for nested spanning range (lines 2..=5) suggests core_outer.
    let adapter = acdd_core::config::Adapter::default();
    let source_opts = acdd_core::response::SourceOptions::resolve(
        &ResponsePolicy::default(),
        None,
        None,
        None,
        0,
    )
    .unwrap();
    let read_out = contextunity_acdd::engine::reader::acdd_read_tool(
        ws.root(),
        &adapter,
        &contextunity_acdd::engine::reader::ReadRequest {
            path: Some("src/core/lib.rs".to_string()),
            mode: acdd_core::model::ReadMode::Lines,
            start_line: Some(2),
            line_count: Some(4),
            include_hints: true,
            ..Default::default()
        },
        &opts,
        &source_opts,
        Some(&conn),
        None,
    )
    .unwrap();
    let read_text = read_out.to_string();
    assert!(
        read_text.contains("core_outer"),
        "expected reader footer to suggest core_outer for spanning range, got:\n{read_text}"
    );

    // Selector-only snippet and path-qualified snippet yield identical language-scoped arch_rules.
    let snippet_with_path = contextunity_acdd::engine::reader::acdd_read_tool(
        ws.root(),
        &adapter,
        &contextunity_acdd::engine::reader::ReadRequest {
            path: Some("src/core/lib.rs".to_string()),
            selector: Some("core_outer".to_string()),
            mode: acdd_core::model::ReadMode::Snippet,
            ..Default::default()
        },
        &opts,
        &source_opts,
        Some(&conn),
        None,
    )
    .unwrap();
    let snippet_selector_only = contextunity_acdd::engine::reader::acdd_read_tool(
        ws.root(),
        &adapter,
        &contextunity_acdd::engine::reader::ReadRequest {
            path: None,
            selector: Some("core_outer".to_string()),
            mode: acdd_core::model::ReadMode::Snippet,
            ..Default::default()
        },
        &opts,
        &source_opts,
        Some(&conn),
        None,
    )
    .unwrap();
    assert_eq!(
        snippet_selector_only["graph_pulse"]["arch_rules"],
        serde_json::json!(["ARCH-CORE-NO-IO"])
    );
    assert_eq!(
        snippet_selector_only["graph_pulse"]["arch_rules"],
        snippet_with_path["graph_pulse"]["arch_rules"]
    );
}

#[test]
fn batched_inbound_callers_and_federated_search_buckets() {
    let ws = seeded_workspace();
    let conn = reader::open(&ws.root().join(".acdd/code-map.sqlite"), ws.root()).unwrap();
    let opts = page_at(10, 0, None);
    let search_opts = SearchOptions {
        kind: None,
        classification: None,
        path: None,
        include_docs: false,
        exact: false,
        page: &opts,
    };

    // Nonzero distinct callers (3: test_alpha, test_beta, relay_helper) and zero-count hit (0) through both search APIs.
    let raw = search_with_options(&conn, "core_outer", &search_opts).unwrap();
    assert_eq!(raw["nodes"]["items"][0]["inbound_callers"], 3);
    let raw_zero = search_with_options(&conn, "core_unused", &search_opts).unwrap();
    assert_eq!(raw_zero["nodes"]["items"][0]["inbound_callers"], 0);

    let nav =
        search_results_with_navigation(&conn, ws.root(), "core_outer", &search_opts, false, true)
            .unwrap();
    assert_eq!(nav["nodes"]["items"][0]["inbound_callers"], 3);
    let nav_zero =
        search_results_with_navigation(&conn, ws.root(), "core_unused", &search_opts, false, true)
            .unwrap();
    assert_eq!(nav_zero["nodes"]["items"][0]["inbound_callers"], 0);

    // Exact and include_pulse=false fast paths (including ranked non-exact & wildcard) must not touch edges table.
    conn.authorizer(Some(
        |ctx: rusqlite::hooks::AuthContext<'_>| -> rusqlite::hooks::Authorization {
            if matches!(
                ctx.action,
                rusqlite::hooks::AuthAction::Read {
                    table_name: "edges",
                    ..
                }
            ) {
                rusqlite::hooks::Authorization::Deny
            } else {
                rusqlite::hooks::Authorization::Allow
            }
        },
    ));
    let exact_opts = SearchOptions {
        exact: true,
        ..search_opts
    };
    let exact_raw = search_with_options(&conn, "core_outer", &exact_opts).unwrap();
    assert!(exact_raw["nodes"]["items"][0]
        .get("inbound_callers")
        .is_none());
    let exact_nav =
        search_results_with_navigation(&conn, ws.root(), "core_outer", &exact_opts, false, false)
            .unwrap();
    assert!(exact_nav["nodes"]["items"][0]
        .get("inbound_callers")
        .is_none());
    for pattern in ["core_outer", "core_*", "core"] {
        let no_pulse_nav =
            search_results_with_navigation(&conn, ws.root(), pattern, &search_opts, false, false)
                .unwrap();
        assert!(
            no_pulse_nav["nodes"]["items"][0]
                .get("inbound_callers")
                .is_none(),
            "pulse-disabled search for {pattern} must not emit inbound_callers or read edges"
        );
    }
    conn.authorizer(None::<fn(rusqlite::hooks::AuthContext<'_>) -> rusqlite::hooks::Authorization>);

    // Federated search across code, docs, rules, config, and all.
    let all = search_federated(
        &conn,
        ws.root(),
        "core",
        SearchScope::All,
        &search_opts,
        false,
        true,
    )
    .unwrap();
    assert_eq!(all["scope"], "all");
    assert!(!all["nodes"]["items"].as_array().unwrap().is_empty());
    assert!(!all["docs"]["items"].as_array().unwrap().is_empty());
    assert!(!all["rules"]["items"].as_array().unwrap().is_empty());
    assert!(!all["config"]["items"].as_array().unwrap().is_empty());

    // Coherent generation-fenced pagination: standalone Rules continuation uses its own token & rejects stale tokens.
    let page1_opts = page_at(1, 0, None);
    let r1 = search_federated(
        &conn,
        ws.root(),
        "core",
        SearchScope::Rules,
        &SearchOptions {
            page: &page1_opts,
            ..search_opts
        },
        false,
        false,
    )
    .unwrap();
    let rules_gen = r1["rules"]["generation"]
        .as_str()
        .expect("rules generation");
    let page2_opts = page_at(1, 1, Some(rules_gen));
    let r2 = search_federated(
        &conn,
        ws.root(),
        "core",
        SearchScope::Rules,
        &SearchOptions {
            page: &page2_opts,
            ..search_opts
        },
        false,
        false,
    )
    .unwrap();
    assert_eq!(r1["rules"]["has_more"], true);
    assert_eq!(r1["rules"]["next_offset"], 1);
    assert_ne!(r1["rules"]["items"][0]["id"], r2["rules"]["items"][0]["id"]);
    let stale_opts = page_at(1, 1, Some("stale-generation-token"));
    assert!(
        search_federated(
            &conn,
            ws.root(),
            "core",
            SearchScope::Rules,
            &SearchOptions {
                page: &stale_opts,
                ..search_opts
            },
            false,
            false,
        )
        .is_err(),
        "stale generation token must be rejected"
    );

    // Standalone Config continuation using its own generation token.
    let c1 = search_federated(
        &conn,
        ws.root(),
        "zone",
        SearchScope::Config,
        &SearchOptions {
            page: &page1_opts,
            ..search_opts
        },
        false,
        false,
    )
    .unwrap();
    let cfg_gen = c1["config"]["generation"]
        .as_str()
        .expect("config generation");
    let cfg_page2 = page_at(1, 1, Some(cfg_gen));
    let c2 = search_federated(
        &conn,
        ws.root(),
        "zone",
        SearchScope::Config,
        &SearchOptions {
            page: &cfg_page2,
            ..search_opts
        },
        false,
        false,
    )
    .unwrap();
    assert_eq!(c1["config"]["has_more"], true);
    assert_ne!(
        c1["config"]["items"][0]["name"],
        c2["config"]["items"][0]["name"]
    );

    // Consistent path validation: '/' rejected across all scopes; missing prefix yields 0 total/items across Docs/Rules/Config.
    let invalid_path_opts = SearchOptions {
        path: Some("/"),
        ..search_opts
    };
    for scope in [
        SearchScope::Code,
        SearchScope::Docs,
        SearchScope::Rules,
        SearchScope::Config,
        SearchScope::All,
    ] {
        assert!(
            search_federated(
                &conn,
                ws.root(),
                "core",
                scope,
                &invalid_path_opts,
                false,
                false
            )
            .is_err(),
            "scope {scope:?} must reject '/'"
        );
    }
    let missing_opts = SearchOptions {
        path: Some("./src/missing/"),
        ..search_opts
    };
    let missing_all = search_federated(
        &conn,
        ws.root(),
        "core",
        SearchScope::All,
        &missing_opts,
        false,
        false,
    )
    .unwrap();
    assert_eq!(missing_all["docs"]["total"], 0);
    assert_eq!(missing_all["docs"]["has_more"], false);
    assert!(missing_all["rules"]["items"].as_array().unwrap().is_empty());
    assert!(missing_all["config"]["items"]
        .as_array()
        .unwrap()
        .is_empty());
}
