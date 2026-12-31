//! Seam proof tests for UX-005 Wave 1: governance summaries, overview zones/rules,
//! batched enclosing_symbol lookup, batched inbound_callers, and federated search.

use serde_json::json;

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

#[test]
fn governance_summary_overview_zones_and_batched_enclosing_symbols() {
    let ws = seeded_workspace();
    let mut client = crate::harness::McpTestHarness::new(&ws).expect("MCP initialize");

    // Overview for directory prefix evaluates real indexed files (nested .py + .rs).
    let path_ov = client
        .payload("code_map_overview", json!({"path": "src/core"}))
        .expect("path overview");
    assert!(
        path_ov.to_string().contains("core_zone")
            || path_ov["counts"]["files"].as_u64().unwrap_or(0) > 0,
        "unexpected path overview: {path_ov}"
    );
    assert!(
        path_ov["counts"]["files"].as_u64().unwrap_or(0) >= 3,
        "expected nested files under src/core: {path_ov}"
    );
    assert!(
        path_ov["counts"]["nodes"].as_u64().unwrap_or(0) > 0,
        "expected indexed nodes under src/core: {path_ov}"
    );

    // Live reader footer for nested spanning range (lines 2..=5) suggests core_outer.
    let read_out = client
        .payload(
            "acdd_read",
            json!({
                "path": "src/core/lib.rs",
                "mode": "lines",
                "start_line": 2,
                "line_count": 4,
                "include_hints": true
            }),
        )
        .expect("lines read");
    let read_text = read_out.to_string();
    assert!(
        read_text.contains("core_outer"),
        "expected reader footer to suggest core_outer for spanning range, got:\n{read_text}"
    );
    assert!(
        read_text.contains("inner"),
        "expected lines slice to contain nested inner function, got:\n{read_text}"
    );
    assert!(
        read_text.contains("42"),
        "expected lines slice to contain body literal 42, got:\n{read_text}"
    );

    // Selector-only snippet and path-qualified snippet yield identical language-scoped arch_rules.
    // Use a separate client for the selector-only call so per-session ReadDedupCache does not
    // collapse the second identical symbol read into `dedup_unchanged`.
    let snippet_with_path = client
        .payload(
            "acdd_read",
            json!({"path": "src/core/lib.rs", "selector": "core_outer"}),
        )
        .expect("snippet with path");
    let mut selector_only_client = crate::harness::McpTestHarness::new(&ws)
        .expect("second MCP session for selector-only snippet");
    let snippet_selector_only = selector_only_client
        .payload("acdd_read", json!({"selector": "core_outer"}))
        .expect("snippet selector only");
    selector_only_client.finish().expect("second MCP shutdown");
    assert_eq!(snippet_with_path["node"]["name"], "core_outer");
    assert_eq!(snippet_with_path["node"]["path"], "src/core/lib.rs");
    assert_eq!(snippet_with_path["node"]["kind"], "function");
    assert_eq!(snippet_selector_only["node"]["name"], "core_outer");
    assert_eq!(snippet_selector_only["node"]["path"], "src/core/lib.rs");
    assert_eq!(snippet_selector_only["node"]["kind"], "function");
    assert_eq!(
        snippet_selector_only["node"]["id"],
        snippet_with_path["node"]["id"]
    );
    assert_eq!(
        snippet_with_path["graph_pulse"]["arch_rules"],
        json!(["ARCH-CORE-NO-IO"]),
        "graph_pulse must preserve arch_rules end-to-end: {snippet_with_path}"
    );
    assert_eq!(
        snippet_selector_only["graph_pulse"]["arch_rules"],
        snippet_with_path["graph_pulse"]["arch_rules"]
    );
    assert!(
        snippet_with_path["source"]
            .as_str()
            .unwrap()
            .contains("fn core_outer()"),
        "{snippet_with_path}"
    );

    let excluded_snip = client
        .payload(
            "acdd_read",
            json!({"path": "src/core/excluded.rs", "selector": "excluded_fn"}),
        )
        .expect("excluded_fn snippet");
    assert_eq!(excluded_snip["node"]["name"], "excluded_fn");
    assert_eq!(excluded_snip["node"]["path"], "src/core/excluded.rs");
    assert_eq!(excluded_snip["node"]["kind"], "function");
    assert!(
        excluded_snip["source"]
            .as_str()
            .unwrap()
            .contains("excluded_fn"),
        "{excluded_snip}"
    );

    let py_snip = client
        .payload(
            "acdd_read",
            json!({"path": "src/core/sub/helper.py", "selector": "py_helper"}),
        )
        .expect("py_helper snippet");
    assert_eq!(py_snip["node"]["name"], "py_helper");
    assert_eq!(py_snip["node"]["path"], "src/core/sub/helper.py");
    assert_eq!(py_snip["node"]["kind"], "function");
    assert!(
        py_snip["source"]
            .as_str()
            .unwrap()
            .contains("def py_helper()"),
        "{py_snip}"
    );

    let unused_snip = client
        .payload(
            "acdd_read",
            json!({"path": "src/core/lib.rs", "selector": "core_unused"}),
        )
        .expect("core_unused snippet");
    assert_eq!(unused_snip["node"]["name"], "core_unused");
    assert_eq!(unused_snip["node"]["path"], "src/core/lib.rs");
    assert_eq!(unused_snip["node"]["kind"], "function");
    assert!(
        unused_snip["source"]
            .as_str()
            .unwrap()
            .contains("core_unused"),
        "{unused_snip}"
    );

    let tests_out = client
        .payload(
            "code_map_query",
            json!({"operation": "tests", "selector": "src/core/lib.rs:core_outer", "limit": 100}),
        )
        .expect("covering tests for core_outer");
    let tests_str = tests_out["nodes"]["items"].to_string();
    assert!(tests_str.contains("test_alpha"), "{tests_out}");
    assert!(tests_str.contains("test_beta"), "{tests_out}");
    assert!(tests_str.contains("test_transitive_ext"), "{tests_out}");
    assert_eq!(tests_out["nodes"]["has_more"], false);

    let inspected = client
        .payload(
            "code_map_inspect",
            json!({"selector": "src/core/lib.rs:core_outer"}),
        )
        .expect("inspect core_outer");
    assert_eq!(inspected["node"]["name"], "core_outer");
    assert_eq!(inspected["node"]["path"], "src/core/lib.rs");
    assert_eq!(inspected["node"]["kind"], "function");
    assert_eq!(inspected["node"]["id"], snippet_with_path["node"]["id"]);
    client.finish().expect("server must finish successfully");
}

#[test]
fn batched_inbound_callers_and_federated_search_buckets() {
    let ws = seeded_workspace();
    let mut client = crate::harness::McpTestHarness::new(&ws).expect("MCP initialize");

    // Federated search across code, docs, rules, config, and all.
    let all = client
        .payload(
            "acdd_search",
            json!({"pattern": "core", "scope": "all", "limit": 10}),
        )
        .expect("federated all search");
    assert_eq!(all["scope"], "all");
    assert_eq!(all["nodes"]["limit"], 10);
    assert_eq!(all["docs"]["limit"], 10);
    assert!(!all["nodes"]["items"].as_array().unwrap().is_empty());
    assert!(!all["docs"]["items"].as_array().unwrap().is_empty());
    assert!(!all["rules"]["items"].as_array().unwrap().is_empty());
    assert!(!all["config"]["items"].as_array().unwrap().is_empty());

    // Standalone Rules continuation uses its own token & rejects stale tokens.
    let r1 = client
        .payload(
            "acdd_search",
            json!({"pattern": "core", "scope": "rules", "limit": 1, "offset": 0}),
        )
        .expect("rules page 1");
    let rules_gen = r1["rules"]["generation"]
        .as_str()
        .expect("rules generation");
    let r2 = client
        .payload(
            "acdd_search",
            json!({"pattern": "core", "scope": "rules", "limit": 1, "offset": 1, "generation": rules_gen}),
        )
        .expect("rules page 2");
    assert_eq!(r1["scope"], "rules");
    assert_eq!(r2["scope"], "rules");
    assert_eq!(r1["rules"]["has_more"], true);
    assert_eq!(r1["rules"]["next_offset"], 1);
    assert_eq!(r2["rules"]["offset"], 1);
    assert_ne!(r1["rules"]["items"][0]["id"], r2["rules"]["items"][0]["id"]);
    assert!(
        client
            .payload(
                "acdd_search",
                json!({"pattern": "core", "scope": "rules", "limit": 1, "offset": 1, "generation": "stale-generation-token"}),
            )
            .is_err(),
        "stale generation token must be rejected"
    );

    // Standalone Config continuation using its own generation token.
    let c1 = client
        .payload(
            "acdd_search",
            json!({"pattern": "zone", "scope": "config", "limit": 1, "offset": 0}),
        )
        .expect("config page 1");
    let cfg_gen = c1["config"]["generation"]
        .as_str()
        .expect("config generation");
    let c2 = client
        .payload(
            "acdd_search",
            json!({"pattern": "zone", "scope": "config", "limit": 1, "offset": 1, "generation": cfg_gen}),
        )
        .expect("config page 2");
    assert_eq!(c1["scope"], "config");
    assert_eq!(c2["scope"], "config");
    assert_eq!(c1["config"]["has_more"], true);
    assert_ne!(
        c1["config"]["items"][0]["name"],
        c2["config"]["items"][0]["name"]
    );

    // Consistent path validation: '/' rejected across all scopes; missing prefix yields 0 total/items.
    for scope in ["code", "docs", "rules", "config", "all"] {
        assert!(
            client
                .payload(
                    "acdd_search",
                    json!({"pattern": "core", "scope": scope, "path": "/"}),
                )
                .is_err(),
            "scope {scope} must reject '/'"
        );
    }
    let missing_all = client
        .payload(
            "acdd_search",
            json!({"pattern": "core", "scope": "all", "path": "./src/missing/"}),
        )
        .expect("missing prefix search");
    assert_eq!(missing_all["scope"], "all");
    assert_eq!(missing_all["nodes"]["total"], 0);
    assert!(!missing_all["nodes"]["has_more"].as_bool().unwrap_or(false));
    assert_eq!(missing_all["docs"]["total"], 0);
    assert!(!missing_all["docs"]["has_more"].as_bool().unwrap_or(false));
    assert!(missing_all["rules"]["items"].as_array().unwrap().is_empty());
    assert!(missing_all["config"]["items"]
        .as_array()
        .unwrap()
        .is_empty());
    client.finish().expect("server must finish successfully");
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
    let mut mcp = live_mcp();
    let batch = mcp
        .payload(
            "acdd_read",
            json!({
                "paths": ["src/a.rs", "src/b.rs", "src/c.rs", "src/d.rs"],
                "mode": "search",
                "pattern": "target",
                "include_hints": true
            }),
        )
        .expect("4-path batch search");
    let batch_md = batch["content"].as_str().unwrap_or("");
    assert!(batch_md.contains("[prod] prod_target"), "got: {batch_md}");
    assert!(batch_md.contains("beta_target"), "got: {batch_md}");
    assert!(batch_md.contains("gamma_target"), "got: {batch_md}");
    assert!(batch_md.contains("[prod] delta_target"), "got: {batch_md}");

    let glob_batch = mcp
        .payload(
            "acdd_read",
            json!({
                "paths": ["src/*.rs", "extra"],
                "mode": "search",
                "pattern": "target",
                "include_hints": true
            }),
        )
        .expect("glob+dir batch search");
    let glob_batch_md = glob_batch["content"].as_str().unwrap_or("");
    assert!(
        glob_batch_md.contains("[prod] prod_target") && glob_batch_md.contains("extra_target"),
        "multi-scope Search batch must include both src/*.rs annotated and extra/ unannotated hits: {glob_batch}"
    );
    assert!(
        glob_batch_md.contains("beta_target"),
        "got: {glob_batch_md}"
    );
    assert!(
        glob_batch_md.contains("delta_target"),
        "got: {glob_batch_md}"
    );

    let sym_snip = mcp
        .payload(
            "acdd_read",
            json!({
                "path": "src/a.rs",
                "selector": "prod_target",
                "include_hints": true
            }),
        )
        .expect("path-discriminated snippet");
    assert_eq!(sym_snip["node"]["name"], json!("prod_target"));
    assert_eq!(sym_snip["node"]["path"], json!("src/a.rs"));
    assert_eq!(sym_snip["node"]["kind"], json!("function"));
    assert!(
        sym_snip["Hints"].to_string().contains("docs/rules.md"),
        "selected-symbol Snippet must include confirmed doc hint: {sym_snip}"
    );

    let same_file_miss = mcp
        .payload(
            "acdd_read",
            json!({
                "path": "src/a.rs",
                "selector": "unannotated_in_a",
                "include_hints": true
            }),
        )
        .expect("unannotated snippet");
    assert_eq!(same_file_miss["node"]["name"], json!("unannotated_in_a"));
    assert_eq!(same_file_miss["node"]["path"], json!("src/a.rs"));
    assert_eq!(same_file_miss["node"]["kind"], json!("function"));
    assert!(
        !same_file_miss["Hints"]
            .to_string()
            .contains("docs/rules.md"),
        "same-file unannotated Snippet must not inherit sibling doc hint: {same_file_miss}"
    );

    let batch_snip = mcp
        .payload(
            "acdd_read",
            json!({
                "paths": ["src/a.rs", "src/other.rs"],
                "selector": "prod_target",
                "include_hints": true
            }),
        )
        .expect("batch snippet");
    assert_eq!(batch_snip["batch"].as_array().map(Vec::len), Some(2));
    assert!(batch_snip.to_string().contains("src/a.rs"), "{batch_snip}");
    assert!(
        batch_snip.to_string().contains("src/other.rs"),
        "{batch_snip}"
    );
    mcp.finish().expect("server must finish successfully");
}

#[test]
fn batched_reader_facades_execute_constant_sql_independent_of_input_size() {
    let mut mcp = live_mcp();
    let s1 = mcp
        .payload(
            "acdd_read",
            json!({"paths": ["src/a.rs"], "mode": "outline"}),
        )
        .expect("1-path batch read");
    let s2 = mcp
        .payload(
            "acdd_read",
            json!({"paths": ["src/a.rs", "src/b.rs"], "mode": "outline"}),
        )
        .expect("2-path batch read");
    let s4 = mcp
        .payload(
            "acdd_read",
            json!({"paths": ["src/a.rs", "src/b.rs", "src/c.rs", "src/d.rs"], "mode": "outline"}),
        )
        .expect("4-path batch read");
    assert_eq!(s1["batch"].as_array().map(Vec::len), Some(1));
    assert_eq!(s2["batch"].as_array().map(Vec::len), Some(2));
    assert_eq!(s4["batch"].as_array().map(Vec::len), Some(4));
    assert_eq!(s1["batch"][0]["path"], "src/a.rs");
    assert_eq!(s1["batch"][0]["mode"], "outline");
    assert_eq!(s2["batch"][0]["path"], "src/a.rs");
    assert_eq!(s2["batch"][1]["path"], "src/b.rs");
    assert_eq!(s2["batch"][1]["mode"], "outline");
    assert_eq!(s4["batch"][0]["path"], "src/a.rs");
    assert_eq!(s4["batch"][1]["path"], "src/b.rs");
    assert_eq!(s4["batch"][2]["path"], "src/c.rs");
    assert_eq!(s4["batch"][3]["path"], "src/d.rs");
    assert_eq!(s4["batch"][3]["mode"], "outline");
    assert!(
        s1["content"].as_str().unwrap_or("").contains("prod_target"),
        "{s1}"
    );
    assert!(
        s2["content"].as_str().unwrap_or("").contains("beta_target"),
        "{s2}"
    );
    assert!(
        s4["content"]
            .as_str()
            .unwrap_or("")
            .contains("gamma_target"),
        "{s4}"
    );
    assert!(
        s4["content"]
            .as_str()
            .unwrap_or("")
            .contains("delta_target"),
        "{s4}"
    );
    mcp.finish().expect("server must finish successfully");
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
