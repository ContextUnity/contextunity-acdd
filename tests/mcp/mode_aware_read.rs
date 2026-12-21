//! Seam proof tests for UX-005 Wave 1: governance summaries, overview zones/rules,
//! batched enclosing_symbol lookup, batched inbound_callers, and federated search.

use acdd_core::config::load_adapter;
use acdd_core::response::{Detail, QueryOptions, ResponsePolicy};
use acdd_index::db::{
    reader::{
        self, batch_enclosing_ranges, overview_for_path, overview_with_options, preload_governance,
        OverviewOptions,
    },
    symbols::{
        search_results_with_navigation, search_with_options, FederatedSearch, SearchOptions,
        SearchScope,
    },
};
use acdd_lint::ArchitectureConfig;
use serde_json::{json, Value};

/// Lint configuration the host resolves live from the seeded workspace files.
fn seeded_lint(root: &std::path::Path) -> ArchitectureConfig {
    let adapter = load_adapter(root, None).unwrap();
    acdd_lint::load_architecture(root, &adapter.lint_dirs).unwrap()
}

/// Federated search with the seeded workspace lint configuration supplied by the caller.
fn search_federated(
    conn: &rusqlite::Connection,
    root: &std::path::Path,
    pattern: &str,
    scope: SearchScope,
    options: &SearchOptions<'_>,
    include_preview: bool,
    include_pulse: bool,
) -> anyhow::Result<Value> {
    let lint = seeded_lint(root);
    let federated = FederatedSearch {
        scope,
        include_preview,
        include_pulse,
        lint: Some(&lint),
    };
    acdd_index::db::symbols::search_federated(conn, root, pattern, options, &federated)
}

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
    static SNAPSHOT: std::sync::OnceLock<crate::harness::WorkspaceSnapshot> =
        std::sync::OnceLock::new();
    let snapshot = SNAPSHOT.get_or_init(|| {
        crate::harness::WorkspaceSnapshot::capture_indexed(
            &[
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
            ],
            false,
        )
    });
    snapshot.materialize()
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
    let lint = seeded_lint(ws.root());

    let protected_paths = vec!["Cargo.toml".to_string()];
    let (gov_stmts, preloaded) = count_executed_stmts(&conn, || {
        preload_governance(
            &conn,
            Some(&lint),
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
    let path_ov = overview_for_path(&conn, "src/core", &opts, Some(&lint)).unwrap();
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
            lint: Some(&lint),
            page: &opts,
        },
    )
    .unwrap();
    assert!(full_ov["lint_zones"]["core_zone"].is_array());
    assert_eq!(
        full_ov["active_rules"],
        serde_json::json!([
            "ARCH-CORE-NO-IO",
            "ARCH-PY-PURE",
            "syntax.test_file_lines_exceeded",
            "syntax.test_function_lines_exceeded",
            "syntax.cognitive_complexity_exceeded",
            "syntax.special_case",
            "syntax.test_without_production_path",
            "syntax.reachable_stub",
            "syntax.always_true_equality",
            "syntax.swallowed_error",
            "syntax.test_strength",
            "arch.design_depth.tangle",
            "arch.design_depth.shallow_module",
            "arch.design_depth.wide_directory",
            "arch.design_depth.field_leak",
            "arch.design_depth.pass_through",
            "arch.design_depth.test_only_param",
            "arch.design_depth.over_wide_visibility",
            "arch.unresolved_import",
            "duplicates.parallel_helper",
            "duplicates.signature_homonym"
        ])
    );

    // Empty directory scope returns empty zones and active_rules (no synthetic probe).
    let empty_ov = overview_for_path(&conn, "src/missing", &opts, Some(&lint)).unwrap();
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
    // Unique suffix resolves; ambiguous suffix ('lib.rs') and unindexed path return empty.
    let uniq_suffix = batch_enclosing_ranges(&conn, "core/lib.rs", &[(1, 1)]).unwrap();
    assert_eq!(
        uniq_suffix.get(&(1, 1)).map(|s| s.selector.as_str()),
        Some("core_outer")
    );
    let ambig_suffix = batch_enclosing_ranges(&conn, "lib.rs", &[(1, 1)]).unwrap();
    assert!(
        ambig_suffix.is_empty(),
        "ambiguous suffix must not guess: {ambig_suffix:?}"
    );
    let missing_path = batch_enclosing_ranges(&conn, "src/does_not_exist.rs", &[(1, 1)]).unwrap();
    assert!(missing_path.is_empty());
    assert_eq!(
        enclosed.get(&(2, 5)).map(|s| s.selector.as_str()),
        Some("core_outer")
    );
    assert!(!enclosed.contains_key(&(99, 99)));

    // Live reader footer for nested spanning range (lines 2..=5) suggests core_outer.
    let adapter = load_adapter(ws.root(), None).unwrap();
    let codemap = acdd_index::db::CodeMapReader::open(&ws.db(), ws.root()).unwrap();
    let source_opts = acdd_core::response::SourceOptions::resolve(
        &ResponsePolicy::default(),
        None,
        None,
        None,
        0,
    )
    .unwrap();
    let read_out = acdd_index::reader::acdd_read_tool(
        ws.root(),
        acdd_index::reader::ReadConfig {
            adapter: &adapter,
            lint: &seeded_lint(ws.root()),
        },
        &acdd_index::reader::ReadRequest {
            path: Some("src/core/lib.rs".to_string()),
            mode: acdd_core::contracts::model::ReadMode::Lines,
            start_line: Some(2),
            line_count: Some(4),
            include_hints: true,
            ..Default::default()
        },
        &opts,
        &source_opts,
        Some(&codemap),
        None,
    )
    .unwrap();
    let read_text = read_out.to_string();
    assert!(
        read_text.contains("core_outer"),
        "expected reader footer to suggest core_outer for spanning range, got:\n{read_text}"
    );

    // Selector-only snippet and path-qualified snippet yield identical language-scoped arch_rules.
    let snippet_with_path = acdd_index::reader::acdd_read_tool(
        ws.root(),
        acdd_index::reader::ReadConfig {
            adapter: &adapter,
            lint: &seeded_lint(ws.root()),
        },
        &acdd_index::reader::ReadRequest {
            path: Some("src/core/lib.rs".to_string()),
            selector: Some("core_outer".to_string()),
            mode: acdd_core::contracts::model::ReadMode::Snippet,
            ..Default::default()
        },
        &opts,
        &source_opts,
        Some(&codemap),
        None,
    )
    .unwrap();
    let snippet_selector_only = acdd_index::reader::acdd_read_tool(
        ws.root(),
        acdd_index::reader::ReadConfig {
            adapter: &adapter,
            lint: &seeded_lint(ws.root()),
        },
        &acdd_index::reader::ReadRequest {
            path: None,
            selector: Some("core_outer".to_string()),
            mode: acdd_core::contracts::model::ReadMode::Snippet,
            ..Default::default()
        },
        &opts,
        &source_opts,
        Some(&codemap),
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

const LIVE_RULE_COUNT: usize = 20;

fn live_long_file() -> String {
    let mut long_file = String::from("pub trait Greeter { fn greet(&self); }\n");
    long_file.push_str("pub struct Alpha;\nimpl Greeter for Alpha { fn greet(&self) {} }\n");
    long_file.push_str("pub fn prod_target() -> usize { 42 }\n");
    long_file.push_str("pub fn unannotated_in_a() -> usize { 10 }\n");
    for i in 6..=110 {
        long_file.push_str(&format!("// padding line {i}\n"));
    }
    long_file.push_str("#[cfg(test)]\nmod inline_tests {\n    #[test]\n    fn test_target() { let _ = super::prod_target(); }\n}\n");
    long_file
}

fn live_long_rules_yaml() -> String {
    let mut long_rules_yaml = String::from("zones:\n  shield_zone:\n    - \"src/a.rs\"\nrules:\n");
    for i in 1..=LIVE_RULE_COUNT {
        long_rules_yaml.push_str(&format!(
            "  - id: ARCH-SHIELD-BOUNDARY-RULE-{i:02}\n    severity: warn\n    kind: forbid_dependency\n    from:\n      zones: [shield_zone]\n    to:\n      paths: [\"src/io/**\"]\n    message: \"Shield boundary {i:02}\"\n"
        ));
    }
    long_rules_yaml
}

/// Per-test MCP harness over a process-wide indexed snapshot of the live read/search fixture.
fn live_mcp() -> crate::harness::SharedReadonlyMcpHarness {
    static SLOT: std::sync::OnceLock<crate::harness::WorkspaceSnapshot> =
        std::sync::OnceLock::new();
    let long_file = live_long_file();
    let long_rules_yaml = live_long_rules_yaml();
    crate::harness::SharedReadonlyMcpHarness::shared(
        &SLOT,
        &[
            ("acdd.yaml", "roots: [.]\nlint_dirs: [.acdd/lint]\n"),
            (".acdd/lint/zones.yaml", &long_rules_yaml),
            (
                "Cargo.toml",
                "[package]\nname = \"demo\"\nversion = \"0.1.0\"\n",
            ),
            (
                "docs/rules.md",
                "# Architecture Rules\n\n## Core Invariant\n\n- INV-CORE-PURE: Core stays deterministic and pure. See `src.a.prod_target`.\n",
            ),
            ("src/a.rs", &long_file),
            ("src/b.rs", "pub fn beta_target() -> usize { 7 }\n"),
            ("src/c.rs", "pub fn gamma_target() -> usize { 8 }\n"),
            ("src/d.rs", "pub fn delta_target() -> usize { 9 }\n"),
            ("src/other.rs", "pub fn prod_target() -> usize { 99 }\n"),
            ("extra/sub.rs", "pub fn extra_target() -> usize { 11 }\n"),
        ],
        false,
    )
}

#[test]
fn live_lines_read_pages_dedups_and_invalidates_on_tail_mutation() {
    let mut mcp = live_mcp();
    let root = mcp.workspace().root().to_path_buf();
    // F1: default Lines paging -> repeat dedup -> adjacent start_line=101 emits slice_tip
    let first = mcp
        .payload(
            "acdd_read",
            json!({ "path": "src/a.rs", "mode": "lines", "format": "json" }),
        )
        .unwrap();
    assert_eq!(first["next_start_line"], 101);
    assert!(first.get("_file_digest").is_none());

    let repeat = mcp
        .payload(
            "acdd_read",
            json!({ "path": "src/a.rs", "mode": "lines", "format": "json" }),
        )
        .unwrap();
    assert_eq!(repeat["dedup_unchanged"], true);

    let adj = mcp
        .payload(
            "acdd_read",
            json!({ "path": "src/a.rs", "mode": "lines", "start_line": 101, "format": "json" }),
        )
        .unwrap();
    assert!(
        adj["slice_tip"].as_str().is_some(),
        "expected slice_tip on adjacent default Lines read: {adj}"
    );

    // F1: literal vs regex with same pattern must NOT collapse
    let lit = mcp
        .payload(
            "acdd_read",
            json!({ "path": "src/a.rs", "mode": "search", "pattern": "prod_target", "regex": false, "format": "json" }),
        )
        .unwrap();
    assert!(lit.get("dedup_unchanged").is_none());
    let rx = mcp
        .payload(
            "acdd_read",
            json!({ "path": "src/a.rs", "mode": "search", "pattern": "prod_target", "regex": true, "format": "json" }),
        )
        .unwrap();
    assert!(
        rx.get("dedup_unchanged").is_none(),
        "regex=true must not collapse against regex=false: {rx}"
    );

    // F1: mutation outside visible slice invalidates full-file digest
    let mut mutated = live_long_file();
    mutated.push_str("// tail mutation outside lines 1..100\n");
    std::fs::write(root.join("src/a.rs"), &mutated).unwrap();
    let after_mut = mcp
        .payload(
            "acdd_read",
            json!({ "path": "src/a.rs", "mode": "lines", "format": "json" }),
        )
        .unwrap();
    assert!(
        after_mut.get("dedup_unchanged").is_none(),
        "tail mutation must invalidate full-file digest: {after_mut}"
    );
}

#[test]
fn live_search_annotates_prod_and_test_hits_and_snippet_shield_is_bounded() {
    let mut mcp = live_mcp();
    // F2: live single-file + glob search annotations with [prod] and [test], plus Snippet trait siblings
    let lit = mcp
        .payload(
            "acdd_read",
            json!({ "path": "src/a.rs", "mode": "search", "pattern": "prod_target", "regex": false, "format": "json" }),
        )
        .unwrap();
    let content = lit["content"].as_str().unwrap_or("");
    assert!(content.contains("[prod] prod_target"), "got: {content}");
    assert!(content.contains("[test] test_target"), "got: {content}");

    let glob = mcp
        .payload(
            "acdd_read",
            json!({ "path": "src/*.rs", "mode": "search", "pattern": "target", "format": "json" }),
        )
        .unwrap();
    let glob_content = glob["content"].as_str().unwrap_or("");
    assert!(glob_content.contains("## src/a.rs"), "got: {glob_content}");
    assert!(
        glob_content.contains("[prod] prod_target"),
        "got: {glob_content}"
    );
    assert!(
        glob_content.contains("[prod] beta_target"),
        "got: {glob_content}"
    );

    let snip = mcp
        .payload(
            "acdd_read",
            json!({ "path": "src/a.rs", "selector": "Greeter", "mode": "snippet", "format": "json" }),
        )
        .unwrap();
    let shield = snip["pre_edit_shield"].as_str().unwrap_or("");
    assert!(
        shield.contains("Alpha") || snip["graph_pulse"]["trait_siblings"].is_array(),
        "expected trait sibling in snippet shield/pulse: {snip}"
    );
    let prod_snip = mcp
        .payload(
            "acdd_read",
            json!({ "path": "src/a.rs", "selector": "prod_target", "mode": "snippet", "format": "json" }),
        )
        .unwrap();
    let prod_shield = prod_snip["pre_edit_shield"].as_str().unwrap_or("");
    assert!(
        prod_shield.len() > 250 && prod_shield.len() <= 1024,
        "raised PRE_EDIT_SHIELD_MAX_BYTES (1024 B) must preserve >250 B shield without exceeding 1024 B: len={}, shield={prod_shield:?}",
        prod_shield.len()
    );
}

#[test]
fn batched_read_tool_search_and_snippet_hints_keep_sql_bounded() {
    use acdd_core::contracts::model::ReadMode;
    use acdd_index::reader::{acdd_read_tool, ReadRequest};

    let mcp = live_mcp();
    let ws = mcp.workspace();
    // F3: multi-path batch Search + include_hints through acdd_read_tool
    let adapter = acdd_index::scanner::Adapter::default();
    let codemap = acdd_index::db::CodeMapReader::open(&ws.db(), ws.root()).unwrap();
    let page = page_at(20, 0, None);
    let source = acdd_core::response::SourceOptions::resolve(
        &ResponsePolicy::default(),
        None,
        None,
        None,
        0,
    )
    .unwrap();
    let run = |req: ReadRequest| {
        codemap.count_executed_statements(|| {
            acdd_read_tool(
                ws.root(),
                acdd_index::reader::ReadConfig {
                    adapter: &adapter,
                    lint: &seeded_lint(ws.root()),
                },
                &req,
                &page,
                &source,
                Some(&codemap),
                None,
            )
            .unwrap()
        })
    };
    let search_req = |paths: &[&str]| ReadRequest {
        paths: Some(paths.iter().map(|p| (*p).into()).collect()),
        mode: ReadMode::Search,
        pattern: Some("target".into()),
        include_hints: true,
        ..Default::default()
    };
    let snippet_req =
        |selector: &str, path: Option<&str>, paths: Option<Vec<String>>| ReadRequest {
            selector: Some(selector.into()),
            path: path.map(Into::into),
            paths,
            mode: ReadMode::Snippet,
            include_hints: true,
            ..Default::default()
        };
    let (single_stmts, _) = run(search_req(&["src/a.rs"]));
    let (batch_stmts, batch) = run(search_req(&[
        "src/a.rs", "src/b.rs", "src/c.rs", "src/d.rs",
    ]));
    assert_eq!(
        batch_stmts, single_stmts,
        "4-path Search+hints batch must execute identical O(1) SQL statements as 1-path ({batch_stmts} vs {single_stmts})"
    );
    let (glob_stmts, glob_batch) = run(search_req(&["src/*.rs", "extra"]));
    assert!(
        glob_stmts <= single_stmts,
        "multi-scope glob+dir Search batch must preload once with zero per-entry SQL ({glob_stmts} vs {single_stmts})"
    );
    let glob_batch_md = glob_batch["content"].as_str().unwrap_or("");
    assert!(
        glob_batch_md.contains("[prod] prod_target") && glob_batch_md.contains("extra_target"),
        "multi-scope Search batch must include both src/*.rs annotated and extra/ unannotated hits: {glob_batch}"
    );
    // Path-discriminated Snippet resolves owning file once at request boundary, emits selected-symbol doc hit, and avoids same-file doc bleed
    let (snip_stmts, sym_snip) = run(snippet_req("prod_target", Some("src/a.rs"), None));
    assert_eq!(sym_snip["node"]["name"], json!("prod_target"));
    assert_eq!(sym_snip["node"]["path"], json!("src/a.rs"));
    assert!(
        sym_snip["Hints"].to_string().contains("docs/rules.md"),
        "selected-symbol Snippet must include confirmed doc hint: {sym_snip}"
    );
    assert!(
        snip_stmts <= 25,
        "path-discriminated Snippet+hints must stay bounded ({snip_stmts} stmts)"
    );
    let (miss_stmts, same_file_miss) = run(snippet_req("unannotated_in_a", Some("src/a.rs"), None));
    assert_eq!(same_file_miss["node"]["name"], json!("unannotated_in_a"));
    assert!(
        !same_file_miss["Hints"]
            .to_string()
            .contains("docs/rules.md"),
        "same-file unannotated Snippet must not inherit sibling doc hint: {same_file_miss}"
    );
    assert!(
        miss_stmts <= 25,
        "same-file Snippet+hints must stay bounded ({miss_stmts} stmts)"
    );
    let (batch_snip_stmts, batch_snip) = run(snippet_req(
        "prod_target",
        None,
        Some(vec!["src/a.rs".into(), "src/other.rs".into()]),
    ));
    assert_eq!(batch_snip["batch"].as_array().map(Vec::len), Some(2));
    assert!(
        batch_snip_stmts <= snip_stmts * 2,
        "batch Snippet must preload once per target without extra per-retry SQL ({batch_snip_stmts} vs single {snip_stmts})"
    );
    let batch_md = batch["content"].as_str().unwrap_or("");
    assert!(batch_md.contains("[prod] prod_target"), "got: {batch_md}");
    assert!(batch_md.contains("[prod] delta_target"), "got: {batch_md}");
}

#[test]
fn batched_reader_facades_execute_constant_sql_independent_of_input_size() {
    use acdd_core::response::CoverageOptions;
    use acdd_index::db::symbols::InspectOptions;

    let mcp = live_mcp();
    let ws = mcp.workspace();
    let codemap = acdd_index::db::CodeMapReader::open(&ws.db(), ws.root()).unwrap();
    let page = page_at(20, 0, None);
    let source = acdd_core::response::SourceOptions::resolve(
        &ResponsePolicy::default(),
        Some(false),
        None,
        None,
        0,
    )
    .unwrap();
    let inspect_opts = InspectOptions {
        show_doc: false,
        source: &source,
        coverage: CoverageOptions::default(),
        page: &page,
    };

    // file_digests: empty=0 SQL; N=4 equals N=1
    let (empty_digests, _) = codemap.count_executed_statements(|| codemap.file_digests(&[]));
    assert_eq!(empty_digests, 0);
    let (d1, _) = codemap.count_executed_statements(|| codemap.file_digests(&["src/a.rs"]));
    let (d4, dm) = codemap.count_executed_statements(|| {
        codemap.file_digests(&["src/a.rs", "src/b.rs", "src/c.rs", "src/d.rs"])
    });
    assert_eq!(d4, d1, "file_digests must stay O(1) ({d4} vs {d1})");
    assert!(dm.contains_key("src/a.rs"));

    // resolve_symbol_defining_paths_batch: empty=0 SQL; N=3 equals N=1
    let (empty_res, _) = codemap.count_executed_statements(|| {
        codemap.resolve_symbol_defining_paths_batch(ws.root(), &[], &inspect_opts)
    });
    assert_eq!(empty_res, 0);
    let (r1, rm1) = codemap.count_executed_statements(|| {
        codemap.resolve_symbol_defining_paths_batch(
            ws.root(),
            &[(Some("src/a.rs"), "prod_target")],
            &inspect_opts,
        )
    });
    let (r4, rm4) = codemap.count_executed_statements(|| {
        codemap.resolve_symbol_defining_paths_batch(
            ws.root(),
            &[
                (Some("src/a.rs"), "prod_target"),
                (Some("src/a.rs"), "unannotated_in_a"),
                (Some("src/d.rs"), "delta_target"),
                (Some("src/other.rs"), "prod_target"),
            ],
            &inspect_opts,
        )
    });
    assert_eq!(
        r4, r1,
        "resolve_symbol_defining_paths_batch must stay O(1) ({r4} vs {r1})"
    );
    assert_eq!(
        rm1.get(&(Some("src/a.rs"), "prod_target")),
        Some(&Ok(Some("src/a.rs".to_owned())))
    );
    assert_eq!(
        rm4.get(&(Some("src/a.rs"), "unannotated_in_a")),
        Some(&Ok(Some("src/a.rs".to_owned())))
    );
    assert_eq!(
        rm4.get(&(Some("src/d.rs"), "delta_target")),
        Some(&Ok(Some("src/d.rs".to_owned())))
    );
    assert_eq!(
        rm4.get(&(Some("src/other.rs"), "prod_target")),
        Some(&Ok(Some("src/other.rs".to_owned())))
    );

    // tests_inbound_batch: empty=0 SQL; N=4 equals N=1
    let (empty_t, _) =
        codemap.count_executed_statements(|| codemap.tests_inbound_batch(&[], &page));
    assert_eq!(empty_t, 0);
    let (t1, _) =
        codemap.count_executed_statements(|| codemap.tests_inbound_batch(&["src/a.rs"], &page));
    let (t4, tm4) = codemap.count_executed_statements(|| {
        codemap.tests_inbound_batch(&["src/a.rs", "src/b.rs", "src/c.rs", "src/d.rs"], &page)
    });
    assert_eq!(tm4.len(), 4);
    assert_eq!(
        t4, t1,
        "tests_inbound_batch must stay O(depth), independent of N ({t4} vs {t1})"
    );

    // acdd_read_tool batch Snippet with source=true: N=1 == N=2 == N=4
    use acdd_core::contracts::model::ReadMode;
    use acdd_index::reader::{acdd_read_tool, ReadConfig, ReadRequest};
    let adapter = acdd_index::scanner::Adapter::default();
    let lint = seeded_lint(ws.root());
    let src_on = acdd_core::response::SourceOptions::resolve(
        &ResponsePolicy::default(),
        Some(true),
        None,
        None,
        0,
    )
    .unwrap();
    let run_snip = |paths: &[&str]| {
        let req = ReadRequest {
            paths: Some(paths.iter().map(|p| (*p).into()).collect()),
            mode: ReadMode::Snippet,
            ..Default::default()
        };
        codemap.count_executed_statements(|| {
            acdd_read_tool(
                ws.root(),
                ReadConfig {
                    adapter: &adapter,
                    lint: &lint,
                },
                &req,
                &page,
                &src_on,
                Some(&codemap),
                None,
            )
            .unwrap()
        })
    };
    let (sn1, s1) = run_snip(&["src/a.rs"]);
    let (sn2, s2) = run_snip(&["src/a.rs", "src/b.rs"]);
    let (sn4, s4) = run_snip(&["src/a.rs", "src/b.rs", "src/c.rs", "src/d.rs"]);
    assert!(s1["batch"][0]["source"]
        .as_str()
        .is_some_and(|s| !s.is_empty()));
    assert_eq!(s2["batch"].as_array().map(Vec::len), Some(2));
    assert_eq!(s4["batch"].as_array().map(Vec::len), Some(4));
    assert!(
        sn2 == sn1 && sn4 == sn1,
        "source-enabled snippets_batch must stay O(1) (n1={sn1}, n2={sn2}, n4={sn4})"
    );
}

#[test]
fn live_search_config_rules_and_all_scopes_render_file_uris() {
    let mut mcp = live_mcp();
    // F5: live acdd_search Config/Rules/All Markdown with file_uris=true and excerpts
    let cfg_md = mcp
        .text(
            "acdd_search",
            json!({ "pattern": "Cargo.toml", "scope": "config", "file_uris": true }),
        )
        .unwrap();
    assert!(
        cfg_md.contains("[Cargo.toml](file://"),
        "expected clickable URI in config markdown: {cfg_md}"
    );

    let rules_md = mcp
        .text(
            "acdd_search",
            json!({ "pattern": "INV-CORE-PURE", "scope": "rules", "file_uris": true }),
        )
        .unwrap();
    assert!(
        rules_md.contains("Core stays deterministic") && rules_md.contains("file://"),
        "expected rule text and URI in rules markdown: {rules_md}"
    );

    let all_md = mcp
        .text(
            "acdd_search",
            json!({ "pattern": "Core", "scope": "all", "include_excerpt": true, "limit": 1, "file_uris": true }),
        )
        .unwrap();
    assert!(all_md.contains("### Docs"), "got: {all_md}");
    assert!(all_md.contains("file://"), "got: {all_md}");
}

#[test]
fn live_batch_reads_dedup_collapse_and_refresh_on_mutation() {
    let mut mcp = live_mcp();
    let root = mcp.workspace().root().to_path_buf();
    // F1: live MCP batch dedup (repeat collapses aggregate + strips _file_digest; mutation refreshes)
    let batch_req = json!({
        "paths": ["src/b.rs", "src/c.rs"],
        "mode": "lines",
        "start_line": 1,
        "line_count": 20,
        "format": "json"
    });
    let batch1 = mcp.payload("acdd_read", batch_req.clone()).unwrap();
    assert!(
        batch1.get("_file_digest").is_none()
            && batch1["batch"]
                .as_array()
                .unwrap()
                .iter()
                .all(|i| i.get("_file_digest").is_none()),
        "batch must strip _file_digest: {batch1}"
    );
    let batch2 = mcp.payload("acdd_read", batch_req.clone()).unwrap();
    assert_eq!(batch2["dedup_unchanged"], json!(true));
    assert!(
        batch2["content"]
            .as_str()
            .unwrap_or("")
            .contains("unchanged"),
        "expected collapsed aggregate content: {batch2}"
    );
    std::fs::write(
        root.join("src/b.rs"),
        "pub fn delta_target() -> i64 { 99 }\n",
    )
    .unwrap();
    let batch3 = mcp.payload("acdd_read", batch_req).unwrap();
    assert!(
        batch3.get("dedup_unchanged").is_none(),
        "mutating one batch file must refresh aggregate: {batch3}"
    );
    assert!(
        batch3["content"].as_str().unwrap_or("").contains("99"),
        "expected refreshed b.rs content: {batch3}"
    );
}

#[test]
fn live_partial_raw_batch_and_glob_search_bypass_dedup_after_edits() {
    let mut mcp = live_mcp();
    let root = mcp.workspace().root().to_path_buf();
    let write_b = |value: u32| {
        std::fs::write(
            root.join("src/b.rs"),
            format!("// header\n\n---\n\npub fn delta_target() -> i64 {{ {value} }}\n"),
        )
        .unwrap();
    };
    // F1a: partial Raw batch with '---' inside file content preserves changed file without delimiter corruption
    write_b(101);
    let raw_req = json!({
        "paths": ["src/b.rs", "src/c.rs"],
        "mode": "raw",
        "format": "json"
    });
    let raw1 = mcp.payload("acdd_read", raw_req.clone()).unwrap();
    assert!(raw1["content"].as_str().unwrap_or("").contains("101"));
    write_b(202);
    let raw2 = mcp.payload("acdd_read", raw_req).unwrap();
    assert!(
        raw2.get("dedup_unchanged").is_none()
            && raw2["content"].as_str().unwrap_or("").contains("202"),
        "partial Raw batch with '---' must preserve updated b.rs: {raw2}"
    );

    // F1a: glob Search (no _file_digest) bypasses dedup and reflects intervening edits
    let glob_req = json!({
        "path": "src/*.rs",
        "mode": "search",
        "pattern": "delta_target",
        "format": "json"
    });
    let g1 = mcp.payload("acdd_read", glob_req.clone()).unwrap();
    assert!(g1["content"].as_str().unwrap_or("").contains("202"));
    write_b(303);
    let g2 = mcp.payload("acdd_read", glob_req).unwrap();
    assert!(
        g1.get("dedup_unchanged").is_none()
            && g2.get("dedup_unchanged").is_none()
            && g2["content"].as_str().unwrap_or("").contains("303"),
        "glob Search without _file_digest must bypass dedup and return edited match: {g2}"
    );
}

#[test]
fn live_delta_read_under_local_lock_diffs_against_active_task_baseline() {
    let mut mcp = live_mcp();
    let root = mcp.workspace().root().to_path_buf();
    // F4: deterministic linked-worktree live MCP ReadMode::Delta under exclusive local .lock contention
    let run_git = |dir: &std::path::Path, args: &[&str]| -> String {
        let out = std::process::Command::new("git")
            .args(args)
            .current_dir(dir)
            .env("GIT_AUTHOR_NAME", "test")
            .env("GIT_AUTHOR_EMAIL", "test@example.com")
            .env("GIT_COMMITTER_NAME", "test")
            .env("GIT_COMMITTER_EMAIL", "test@example.com")
            .output()
            .unwrap();
        assert!(
            out.status.success(),
            "git {args:?} failed: {}",
            String::from_utf8_lossy(&out.stderr)
        );
        String::from_utf8_lossy(&out.stdout).trim().to_owned()
    };
    std::fs::write(root.join("src/a.rs"), "pub fn prod_target() -> i64 { 1 }\n").unwrap();
    std::fs::write(
        root.join("src/caller.rs"),
        "pub fn invoke_prod() -> i64 { crate::a::prod_target() }\n",
    )
    .unwrap();
    crate::harness::build_workspace(mcp.workspace());
    std::fs::create_dir_all(root.join(".acdd/workflows")).unwrap();
    std::fs::write(
        root.join(".acdd/workflows/default.yaml"),
        "version: 2\ninherit: base\ngates:\n  - id: build\n    proof: none\n",
    )
    .unwrap();
    run_git(&root, &["init", "-q"]);
    run_git(&root, &["config", "commit.gpgsign", "false"]);
    run_git(&root, &["add", "-A"]);
    run_git(&root, &["commit", "-q", "-m", "baseline"]);
    let baseline_sha = run_git(&root, &["rev-parse", "HEAD"]);
    // Seed a real active task with a managed linked worktree and claim goal.build at baseline_sha
    let start_resp = mcp
        .payload(
            "acdd_state",
            json!({
                "action": "start",
                "goal": "delta-proof",
                "worktree": true
            }),
        )
        .unwrap();
    let run_id = start_resp["run"]["run_id"]
        .as_str()
        .unwrap_or_else(|| panic!("start must return run_id: {start_resp}"))
        .to_owned();
    let wt_dir =
        std::path::PathBuf::from(start_resp["run"]["worktree"].as_str().unwrap_or_else(|| {
            panic!("start with worktree:true must return worktree path: {start_resp}")
        }));
    let wt_name = wt_dir
        .file_name()
        .and_then(|s| s.to_str())
        .expect("worktree dir name")
        .to_owned();
    let ready_node = start_resp["ready_nodes"][0]
        .as_str()
        .unwrap_or("build")
        .to_owned();
    mcp.payload(
        "acdd_claim",
        json!({
            "run": run_id,
            "node": ready_node,
            "worker_id": "test-worker"
        }),
    )
    .unwrap();
    // Seed a readable local snapshot in the linked worktree before acquiring its exclusive .lock
    let _ = mcp
        .payload("code_map_overview", json!({ "worktree": wt_name }))
        .unwrap();
    assert!(
        wt_dir.join(".acdd/code-map.sqlite").exists(),
        "linked worktree must have a readable local snapshot before .lock contention"
    );
    // Advance HEAD in linked worktree with a changed signature (matching working tree) so HEAD != baseline_sha
    std::fs::write(
        wt_dir.join("src/a.rs"),
        "pub fn prod_target(x: i32) -> i64 { x as i64 }\n",
    )
    .unwrap();
    run_git(&wt_dir, &["add", "src/a.rs"]);
    run_git(&wt_dir, &["commit", "-q", "-m", "head-ahead-signature"]);
    // Hold exclusive local generation .lock in linked worktree
    std::fs::create_dir_all(wt_dir.join(".acdd")).unwrap();
    let local_lock = wt_dir.join(".acdd/code-map.sqlite.lock");
    let lock_file = std::fs::OpenOptions::new()
        .create(true)
        .truncate(false)
        .read(true)
        .write(true)
        .open(&local_lock)
        .unwrap();
    lock_file.try_lock().unwrap();
    let t0 = std::time::Instant::now();
    // Omit baseline so Delta automatically resolves the active task's baseline_sha
    let delta_under_lock = mcp
        .payload(
            "acdd_read",
            json!({
                "path": "src/a.rs",
                "mode": "delta",
                "worktree": wt_name,
                "format": "json"
            }),
        )
        .unwrap();
    let elapsed = t0.elapsed();
    drop(lock_file);
    assert!(
        elapsed < std::time::Duration::from_secs(2),
        "Delta under exclusive local .lock must fail-fast to primary-root fallback, took {elapsed:?}"
    );
    let delta_content = delta_under_lock["content"].as_str().unwrap_or("");
    assert!(
        delta_content.contains("-pub fn prod_target() -> i64 { 1 }")
            && delta_content.contains("+pub fn prod_target(x: i32) -> i64 { x as i64 }"),
        "Delta must diff against auto-selected active-task baseline_sha (not HEAD): {delta_under_lock}"
    );
    assert_eq!(
        delta_under_lock["baseline_commit"].as_str(),
        Some(baseline_sha.as_str()),
        "Delta must report the auto-selected active-task baseline_sha: {delta_under_lock}"
    );
    let pulse_lines = delta_under_lock["edit_pulse"]["lines"]
        .as_array()
        .map(|a| {
            a.iter()
                .filter_map(|v| v.as_str())
                .collect::<Vec<_>>()
                .join("\n")
        })
        .unwrap_or_default();
    assert!(
        pulse_lines.contains("signature") && pulse_lines.contains("invoke_prod"),
        "Delta edit_pulse must report signature change + primary-root indexed caller 'invoke_prod' (distinguishable from RAM-only): {delta_under_lock}"
    );
    assert!(!wt_dir.join(".acdd/code-map.sqlite-wal").exists());
    assert!(!wt_dir.join(".acdd/code-map.sqlite-shm").exists());
    assert!(!root.join(".acdd/code-map.sqlite-wal").exists());
    assert!(!root.join(".acdd/code-map.sqlite-shm").exists());
}
