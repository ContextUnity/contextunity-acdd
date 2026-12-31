use crate::cli::{run_cli, run_cli_json};
use crate::common::Workspace;
use crate::harness::McpTestHarness;
use serde_json::{json, Value};
use std::{collections::BTreeSet, fs};

const UNWRAP_RULE: &str = "rules:\n  - id: ARCH-NO-UNWRAP\n    kind: ast_pattern\n    severity: error\n    from:\n      paths: [\"src/**\"]\n      languages: [\"rust\"]\n    ast_pattern: \"$EXPR.unwrap()\"\n    message: \"no unwrap\"\n";

fn paths(report: &Value) -> Vec<String> {
    report["items"]
        .as_array()
        .unwrap()
        .iter()
        .map(|item| item["path"].as_str().unwrap().to_owned())
        .collect()
}

fn compiled_syntax_fixtures() -> Vec<(&'static str, &'static str, &'static str)> {
    vec![
        ("python", "py", "def\n"),
        ("rust", "rs", "fn broken( {\n"),
        ("javascript", "js", "function broken( {\n"),
        ("typescript", "ts", "function broken( {\n"),
        ("vue", "vue", "<script>function broken( {</script>\n"),
        ("proto", "proto", "message Broken { invalid = ;\n"),
        ("html", "html", "<div attr=\""),
        ("yaml", "yaml", "key: [one, two\n"),
        ("toml", "toml", "key = [\n"),
        ("bash", "sh", "case $x in ) ;;\n"),
        ("css", "css", "body { color: ;\n"),
        ("json", "json", "{ invalid json\n"),
        ("sql", "sql", "CREATE TABLE accounts (id INTEGER);\n"),
    ]
}

fn populate(workspace: &Workspace) -> BTreeSet<String> {
    let mut profiles = BTreeSet::new();
    for (lang, ext, source) in compiled_syntax_fixtures() {
        workspace.write(format!("src/broken.{ext}"), source);
        profiles.insert(lang.to_owned());
    }
    workspace.write(
        "README.md",
        "# Guide\nThis document is not syntax-checked.\n",
    );
    workspace.write("ignored.unknown", "This file has no compiled grammar.\n");
    profiles
}

#[test]
fn stored_syntax_lint_covers_compiled_profiles_without_mutating_index() {
    let workspace = Workspace::with_files(&[]);
    let expected = populate(&workspace);
    crate::harness::build_workspace(&workspace);
    let before = fs::read(workspace.db()).unwrap();
    let mut client = McpTestHarness::new(&workspace).expect("MCP initialize");
    if expected.is_empty() {
        assert!(client
            .payload(
                "code_map_lint",
                json!({"categories":["syntax"],"limit":100})
            )
            .is_err());
        return;
    }
    let result = client
        .payload(
            "code_map_lint",
            json!({"categories":["syntax"],"limit":100}),
        )
        .expect("syntax lint should succeed");
    let items = result["items"].as_array().unwrap();
    let mut expected_diagnostics = expected.clone();
    expected_diagnostics.remove("sql");
    assert_eq!(result["mode"], "lint");
    assert_eq!(result["categories"], json!(["syntax"]));
    assert_eq!(result["has_more"], false);
    assert_eq!(result["offset"], 0);
    assert_eq!(result["limit"], 100);
    assert_eq!(result["summary"]["total"], result["total"]);
    assert_eq!(
        result["summary"]["errors"].as_u64().unwrap()
            + result["summary"]["warnings"].as_u64().unwrap(),
        result["summary"]["total"].as_u64().unwrap(),
        "errors + warnings should equal total: {result}"
    );
    assert!(
        !items.is_empty() || expected_diagnostics.is_empty(),
        "expected syntax diagnostics for compiled profiles: {result}"
    );
    for item in items {
        let path = item["path"].as_str().unwrap();
        if matches!(path, "src/broken.css" | "src/broken.sh") {
            assert_eq!(item["rule_id"], "syntax.parse_gap", "{item}");
            assert_eq!(item["severity"], "warn", "{item}");
        } else {
            assert_eq!(item["rule_id"], "syntax.parse", "{item}");
            assert_eq!(item["severity"], "error", "{item}");
        }
        assert!(item["rule_id"].as_str().unwrap().starts_with("syntax."));
        assert_ne!(path, "README.md");
        assert_ne!(path, "src/broken.sql");
        assert!(item["line"].as_u64().unwrap() >= 1);
        assert!(!item["message"].as_str().unwrap().is_empty());
    }
    for target in ["../outside", " src/../outside "] {
        assert!(
            client
                .payload(
                    "code_map_lint",
                    json!({"categories":["syntax"],"path":target,"limit":100}),
                )
                .is_err(),
            "unsafe target must fail: {target}"
        );
    }
    assert_eq!(fs::read(workspace.db()).unwrap(), before);
    client.finish().expect("server must finish successfully");
}

#[test]
fn absence_of_stored_diagnostics_is_not_a_full_lint_success_claim() {
    let Some((_, ext, _)) = compiled_syntax_fixtures().into_iter().next() else {
        return;
    };
    let path = format!("source.{ext}");
    let workspace = crate::common::Workspace::with_files(&[(path.as_str(), "\n")]);
    crate::harness::build_workspace(&workspace);
    let mut client = McpTestHarness::new(&workspace).expect("MCP initialize");
    let result = client
        .payload(
            "code_map_lint",
            json!({"categories":["syntax"],"path":path,"limit":10}),
        )
        .expect("clean syntax lint should succeed");
    assert_eq!(result["mode"], "lint", "{result}");
    assert_eq!(result["total"], 0, "{result}");
    assert_eq!(result["summary"]["errors"], 0, "{result}");
    assert_eq!(result["summary"]["warnings"], 0, "{result}");
    assert!(result["items"].as_array().unwrap().is_empty(), "{result}");
    client.finish().expect("server must finish successfully");
}

#[test]
fn mcp_lint_is_opt_in_bounded_and_rejects_incompatible_requests() {
    let workspace = Workspace::with_files(&[]);
    if populate(&workspace).is_empty() {
        return;
    }
    workspace.write("clean.py", "def clean(): return 1\n");
    let mut client = McpTestHarness::new(&workspace).expect("MCP initialize");
    let default_overview = client
        .payload("code_map_overview", json!({}))
        .expect("MCP tool should succeed");
    let empty_aspect_overview = client
        .payload("code_map_overview", json!({"aspects":[]}))
        .expect("MCP tool should succeed");
    for aspect in [
        "components",
        "counts",
        "languages",
        "coverage_by_workspace",
        "compiled_profiles",
        "metadata",
        "discovery",
    ] {
        assert_eq!(
            empty_aspect_overview[aspect], default_overview[aspect],
            "aspect {aspect}"
        );
    }
    assert!(default_overview.get("cycles").is_none());
    assert!(empty_aspect_overview.get("cycles").is_none());
    for (aspect, expected_facet) in [
        ("discovery", "workspace_root"),
        ("manifest_components", "manifest_components"),
        ("documentation_hubs", "documentation_hubs"),
        ("runs", "active_runs"),
        ("milestones", "active_runs"),
    ] {
        let overview = client
            .payload("code_map_overview", json!({"aspects":[aspect]}))
            .expect("MCP tool should succeed");
        assert!(
            overview["discovery"].get(expected_facet).is_some(),
            "supported discovery aspect {aspect} omitted {expected_facet}: {overview}"
        );
    }

    let normal = client
        .payload("code_map_analyze", json!({"target":""}))
        .expect("MCP tool should succeed");
    assert!(normal.get("mode").is_none());
    let first = client
        .payload(
            "code_map_analyze",
            json!({"target":"","lint":true,"limit":1}),
        )
        .expect("MCP tool should succeed");
    assert_eq!(first["mode"], "lint");
    assert_eq!(first["diagnostics"]["items"].as_array().unwrap().len(), 1);
    let mut offset = first["diagnostics"]["next_offset"].clone();
    let generation = first["diagnostics"]["generation"].clone();
    let mut seen = first["diagnostics"]["items"].as_array().unwrap().clone();
    while !offset.is_null() {
        let next = client
            .payload(
                "code_map_analyze",
                json!({"target":"","lint":true,"limit":1,"offset":offset,"generation":generation}),
            )
            .expect("MCP tool should succeed");
        seen.extend(
            next["diagnostics"]["items"]
                .as_array()
                .unwrap()
                .iter()
                .cloned(),
        );
        offset = next["diagnostics"]["next_offset"].clone();
    }
    assert_eq!(
        seen.len(),
        crate::common::assertions::json_usize(&first["diagnostics"]["total"])
    );
    let all = client
        .payload(
            "code_map_analyze",
            json!({"target":"","lint":true,"limit":100}),
        )
        .expect("MCP tool should succeed");
    assert_eq!(json!(seen), all["diagnostics"]["items"]);
    for arguments in [
        json!({"target":"","lint":true,"include_cycles":true}),
        json!({"target":"","lint":true,"offset":1}),
        json!({"target":"","lint":true,"generation":"stale"}),
        json!({"target":"README.md","lint":true}),
        json!({"target":"ignored.unknown","lint":true}),
        json!({"target":"SELECT count(*) FROM nodes","lint":true}),
    ] {
        let result = client
            .call("code_map_analyze", arguments)
            .expect("MCP transport")
            .1;
        assert_eq!(result["result"]["isError"], true, "{result}");
    }
    let sql = client
        .payload(
            "code_map_analyze",
            json!({"target":"SELECT count(*) AS total FROM nodes"}),
        )
        .expect("MCP tool should succeed");
    assert!(sql["rows"]["items"][0]["total"].as_u64().unwrap() > 0);

    let mcp_clean = client
        .payload("code_map_analyze", json!({"target":"clean.py"}))
        .expect("MCP tool should succeed");
    let cli_clean = run_cli_json(&workspace, &["query", "analyze", "clean.py"]);
    assert!(
        cli_clean.status.success(),
        "{}",
        String::from_utf8_lossy(&cli_clean.stderr)
    );
    let cli_clean: Value = serde_json::from_slice(&cli_clean.stdout).unwrap();
    for field in [
        "scope",
        "total_errors",
        "total_unresolved",
        "total_external_imports",
    ] {
        assert_eq!(mcp_clean[field], cli_clean[field], "field {field}");
    }
    for page in ["errors", "resolution", "external_imports"] {
        assert_eq!(mcp_clean[page]["total"], cli_clean[page]["total"]);
        assert_eq!(mcp_clean[page]["items"], cli_clean[page]["items"]);
    }
    assert_eq!(mcp_clean["scope"], "file");
    assert_eq!(mcp_clean["total_errors"], 0);
    assert_eq!(mcp_clean["total_unresolved"], 0);
    assert_eq!(mcp_clean["total_external_imports"], 0);
    assert!(mcp_clean.get("top_files").is_none());
    assert!(cli_clean.get("top_files").is_none());

    for mode in ["diagnostics", "cycles"] {
        let expected_mode_error =
            format!("analysis target '{mode}' is interpreted as a path, not an analysis mode");
        let (_, mcp_mode_error) = client
            .call("code_map_analyze", json!({"target":mode}))
            .expect("MCP transport");
        assert_eq!(
            mcp_mode_error["result"]["isError"], true,
            "{mcp_mode_error}"
        );
        assert!(
            mcp_mode_error.to_string().contains(&expected_mode_error),
            "{mcp_mode_error}"
        );

        let cli_mode_error = run_cli(&workspace, &["query", "analyze", mode]);
        let cli_mode_stderr = String::from_utf8_lossy(&cli_mode_error.stderr);
        assert!(!cli_mode_error.status.success(), "{cli_mode_stderr}");
        assert!(
            cli_mode_stderr.contains(&expected_mode_error),
            "{cli_mode_stderr}"
        );
    }

    let expected_missing =
        "PATH_NOT_INDEXED: 'nonexistent.rs' was not found in the indexed inventory";
    let (_, missing_analyze) = client
        .call("code_map_analyze", json!({"target":"nonexistent.rs"}))
        .expect("MCP transport");
    let cli_missing = run_cli(&workspace, &["query", "analyze", "nonexistent.rs"]);
    let cli_missing_stderr = String::from_utf8_lossy(&cli_missing.stderr);
    assert!(
        missing_analyze["result"]["isError"] == true && !cli_missing.status.success(),
        "MCP: {missing_analyze}; CLI: {cli_missing_stderr}"
    );
    assert!(
        missing_analyze.to_string().contains(expected_missing)
            && cli_missing_stderr.contains(expected_missing),
        "MCP: {missing_analyze}; CLI: {cli_missing_stderr}"
    );

    let missing_lint = client
        .call(
            "code_map_analyze",
            json!({"target":"nonexistent.rs","lint":true}),
        )
        .expect("MCP transport")
        .1;
    assert_eq!(missing_lint["result"]["isError"], true, "{missing_lint}");
    assert!(
        missing_lint.to_string().contains(expected_missing),
        "{missing_lint}"
    );

    let clean_lint = client
        .payload("code_map_analyze", json!({"target":"clean.py","lint":true}))
        .expect("MCP tool should succeed");
    assert_eq!(clean_lint["mode"], "lint");
    assert_eq!(clean_lint["status"], "no_stored_syntax_diagnostics");
    assert_eq!(clean_lint["diagnostics"]["total"], 0);

    let unsupported_aspect = client
        .call("code_map_overview", json!({"aspects":["unsupported"]}))
        .expect("MCP transport")
        .1;
    assert_eq!(
        unsupported_aspect["result"]["isError"], true,
        "{unsupported_aspect}"
    );
    for aspect in [
        "counts",
        "components",
        "languages",
        "coverage_by_workspace",
        "cycles",
        "compiled_profiles",
        "metadata",
        "discovery",
        "manifest_components",
        "documentation_hubs",
        "runs",
        "milestones",
    ] {
        assert!(
            unsupported_aspect.to_string().contains(aspect),
            "missing allowed overview aspect {aspect}: {unsupported_aspect}"
        );
    }
    client.finish().expect("server must finish successfully");
}

#[test]
fn lint_report_is_evaluated_once_per_generation_request_and_live_architecture() {
    let workspace = Workspace::with_files(&[
        (".acdd/lint/rules.yaml", UNWRAP_RULE),
        (
            "src/a.rs",
            "pub fn a(x: Option<i32>) -> i32 { x.unwrap() }\n",
        ),
        (
            "src/b.rs",
            "pub fn b(x: Option<i32>) -> i32 { x.unwrap() }\n",
        ),
        (
            "src/c.rs",
            "pub fn c(x: Option<i32>) -> i32 { x.unwrap() }\n",
        ),
    ]);
    crate::harness::build_workspace(&workspace);
    let mut client = McpTestHarness::new(&workspace).expect("MCP initialize");
    let first = client
        .payload(
            "code_map_lint",
            json!({"categories":["arch"],"limit":1,"offset":0}),
        )
        .expect("first arch lint page");
    let generation = first["generation"].as_str().unwrap().to_owned();
    assert_eq!(first["total"], 3, "{first}");
    assert_eq!(first["has_more"], true, "{first}");
    let second = client
        .payload(
            "code_map_lint",
            json!({"categories":["arch"],"limit":1,"offset":1,"generation":generation}),
        )
        .expect("second arch lint page");
    assert_eq!(second["generation"], first["generation"]);
    assert_eq!(second["offset"], 1, "{second}");
    assert_ne!(paths(&first), paths(&second));

    workspace.write("src/a.rs", "pub fn a() {}\n");
    workspace.write("src/b.rs", "pub fn b() {}\n");
    workspace.write("src/c.rs", "pub fn c() {}\n");
    workspace.write(
        "src/lib.rs",
        "pub fn lib(x: Option<i32>) -> i32 { x.unwrap() }\n",
    );
    crate::common::mcp_client::invalidate_mcp_connection_cache(&workspace.db()).unwrap();
    let edited = client
        .payload("code_map_lint", json!({"categories":["arch"],"limit":10}))
        .expect("arch lint after live edit");
    assert_eq!(edited["total"], 1, "{edited}");
    assert_eq!(paths(&edited), vec!["src/lib.rs"]);
    client.finish().expect("server must finish successfully");
}

#[test]
fn persisted_lint_report_serves_later_readers_until_refresh_or_edit() {
    let workspace = Workspace::with_files(&[("src/lib.rs", "pub fn a() {}\n")]);
    crate::harness::build_workspace(&workspace);
    let run_lint = || {
        let mut client = McpTestHarness::new(&workspace).expect("MCP initialize");
        let report = client
            .payload("code_map_lint", json!({"categories":["syntax"]}))
            .expect("syntax lint");
        client.finish().expect("server finish");
        report
    };
    let first = run_lint();
    let second = run_lint();
    assert_eq!(first["mode"], "lint");
    assert_eq!(first["total"], 0);
    assert_eq!(second["generation"], first["generation"]);
    assert_eq!(
        first["summary"]["rules_evaluated"],
        second["summary"]["rules_evaluated"]
    );
    workspace.write("src/lib.rs", "pub fn b() {}\n");
    crate::harness::build_workspace(&workspace);
    let after_edit = run_lint();
    assert_eq!(after_edit["total"], 0);
    assert_eq!(
        after_edit["summary"]["rules_evaluated"],
        first["summary"]["rules_evaluated"]
    );
}

#[test]
fn mcp_lint_diff_flags_scope_findings_like_cli() {
    let ws = Workspace::with_files(&[
        (
            "acdd.yaml",
            "roots: [.]\nmodules:\n  code: true\n  docs: true\n",
        ),
        (".acdd/lint/rules.yaml", UNWRAP_RULE),
        (
            "src/existing.rs",
            "pub fn old(x: Option<i32>) -> i32 { x.unwrap() }\n",
        ),
        (
            "src/staged.rs",
            "pub fn ok(x: Option<i32>) -> i32 { x.unwrap_or(0) }\n",
        ),
    ]);
    ws.seed_git();
    ws.write(
        "src/staged.rs",
        "pub fn bad(x: Option<i32>) -> i32 { x.unwrap() }\n",
    );
    ws.stage_git_files(&["src/staged.rs"]);
    crate::harness::build_workspace(&ws);

    let mut mcp = McpTestHarness::new(&ws).expect("MCP harness");
    for (args, expected) in [
        (json!({}), vec!["src/existing.rs", "src/staged.rs"]),
        (json!({"staged": true}), vec!["src/staged.rs"]),
        (json!({"changed": true}), vec!["src/staged.rs"]),
        (json!({"base": "HEAD"}), vec!["src/staged.rs"]),
    ] {
        let report = mcp.payload("code_map_lint", args.clone()).unwrap();
        let mut actual = paths(&report);
        actual.sort();
        assert_eq!(actual, expected, "{args}: {report}");
    }
    let conflict = mcp.payload("code_map_lint", json!({"staged": true, "changed": true}));
    assert!(
        conflict.is_err(),
        "mutually exclusive diff flags must fail closed"
    );
}

#[test]
fn cli_and_mcp_lint_refresh_unindexed_edits_identically() {
    let stale_workspace = || {
        let ws = Workspace::with_files(&[
            (
                "acdd.yaml",
                "roots: [.]\nmodules:\n  code: true\n  docs: true\n",
            ),
            (".acdd/lint/rules.yaml", UNWRAP_RULE),
            (
                "src/old.rs",
                "pub fn ok(x: Option<i32>) -> i32 { x.unwrap_or(0) }\n",
            ),
        ]);
        crate::harness::build_workspace(&ws);
        ws.write(
            "src/old.rs",
            "pub fn bad(x: Option<i32>) -> i32 { x.unwrap() }\n",
        );
        ws
    };
    let cli_ws = stale_workspace();
    let cli = run_cli_json(&cli_ws, &["lint"]);
    let cli_report: Value = serde_json::from_slice(&cli.stdout).unwrap();
    let mcp_ws = stale_workspace();
    let mcp_report = McpTestHarness::new(&mcp_ws)
        .expect("MCP harness")
        .payload("code_map_lint", json!({}))
        .unwrap();
    assert_eq!(paths(&cli_report), vec!["src/old.rs"], "{cli_report}");
    assert_eq!(paths(&mcp_report), paths(&cli_report), "{mcp_report}");
}

#[test]
fn cli_score_and_mcp_code_map_analyze_score_match_exactly() {
    let ws = Workspace::with_files(&[
        (
            "acdd.yaml",
            "roots: [.]\nmodules:\n  code: true\n  docs: true\n",
        ),
        (
            "src/lib.rs",
            "pub fn swallow_a(r: Result<(), ()>) { let _ = r; }\n\
             pub fn swallow_b(r: Result<(), ()>) { let _ = r; }\n",
        ),
    ]);
    crate::harness::build_workspace(&ws);
    for args in [
        &["init", "-b", "main"][..],
        &["config", "user.email", "test@example.com"],
        &["config", "user.name", "Test"],
        &["config", "commit.gpgsign", "false"],
        &["add", "."],
        &["commit", "-m", "baseline"],
    ] {
        let st = acdd_core::git::git_command(ws.root(), args).unwrap().status;
        assert!(st.success(), "git {args:?} failed");
    }
    let cli = run_cli_json(&ws, &["score", "--top", "5", "--base", "HEAD"]);
    assert!(
        cli.status.success(),
        "{}",
        String::from_utf8_lossy(&cli.stderr)
    );
    let cli_score: Value = serde_json::from_slice(&cli.stdout).unwrap();
    let mcp_score = McpTestHarness::new(&ws)
        .expect("MCP harness")
        .payload(
            "code_map_analyze",
            json!({ "mode": "score", "limit": 5, "base": "HEAD" }),
        )
        .unwrap();
    assert_eq!(cli_score["mode"], "score");
    assert_eq!(cli_score["overall_score"], mcp_score["overall_score"]);
    assert_eq!(cli_score["ai_slop_index"], mcp_score["ai_slop_index"]);
    assert_eq!(cli_score["grade"], mcp_score["grade"]);
    assert_eq!(cli_score["axes"], mcp_score["axes"]);
    assert_eq!(cli_score["hotspots"], mcp_score["hotspots"]);
    assert_eq!(cli_score["delta"], mcp_score["delta"]);

    let zero_top = run_cli_json(&ws, &["score", "--top", "0"]);
    assert!(
        zero_top.status.success(),
        "acdd score --top 0 must succeed: {}",
        String::from_utf8_lossy(&zero_top.stderr)
    );
    let zero_json: Value = serde_json::from_slice(&zero_top.stdout).unwrap();
    assert_eq!(zero_json["hotspots"].as_array().unwrap().len(), 0);
}
