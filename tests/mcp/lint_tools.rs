use crate::cli::{run_cli, run_cli_json};
use crate::common::Workspace;
use crate::harness::McpTestHarness;
use acdd_code::{languages, spectrum::lint};
use acdd_core::response::{QueryOptions, ResponsePolicy};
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

fn populate(workspace: &Workspace) -> BTreeSet<String> {
    let mut profiles = BTreeSet::new();
    for profile in languages::profiles() {
        let source = match profile.id() {
            "python" => "def\n",
            "rust" => "fn broken( {\n",
            "javascript" | "typescript" => "function broken( {\n",
            "vue" => "<script>function broken( {</script>\n",
            "proto" => "message Broken { invalid = ;\n",
            "html" => "<div attr=\"",
            "yaml" => "key: [one, two\n",
            "toml" => "key = [\n",
            "go" => "package main\nfunc broken( {\n",
            "java" => "class Broken { void broken( }\n",
            "csharp" => "class Broken { void Broken( }\n",
            "kotlin" => "fun broken( {\n",
            "php" => "<?php function broken( {\n",
            "ruby" => "def broken(\n",
            "c" | "cpp" => "void broken( {\n",
            "bash" => "case $x in ) ;;\n",
            "css" => "body { color: ;\n",
            "json" => "{ invalid json\n",
            "sql" => "CREATE TABLE accounts (id INTEGER);\n",
            language => panic!("add a syntax fixture for compiled language {language}"),
        };
        workspace.write(format!("src/broken.{}", profile.extensions()[0]), source);
        profiles.insert(profile.id().to_owned());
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
    let conn = workspace.open();
    let before = fs::read(workspace.db()).unwrap();
    let options =
        QueryOptions::resolve(&ResponsePolicy::default(), Some(100), 0, None, None).unwrap();
    if expected.is_empty() {
        assert!(lint::syntax_paged(&conn, "", &options).is_err());
        return;
    }
    let result = lint::syntax_paged(&conn, "", &options).unwrap();
    let coverage = &result["coverage"];
    let actual: BTreeSet<_> = coverage["languages"]
        .as_array()
        .unwrap()
        .iter()
        .map(|row| row["language"].as_str().unwrap().to_owned())
        .collect();
    assert_eq!(actual, expected);
    assert_eq!(coverage["indexed_source_files"], expected.len());
    assert_eq!(coverage["other_indexed_files"], 1);
    assert_eq!(coverage["unindexed_files"], "not_enumerated");
    let diagnostics = result["diagnostics"]["items"].as_array().unwrap();
    let reported: BTreeSet<_> = diagnostics
        .iter()
        .map(|row| row["language"].as_str().unwrap().to_owned())
        .collect();
    let mut expected_diagnostics = expected.clone();
    expected_diagnostics.remove("sql");
    assert_eq!(reported, expected_diagnostics, "{result}");
    for item in diagnostics {
        assert_eq!(item["rule_id"], "syntax.parse");
        assert_eq!(item["severity"], "error");
        assert!(item["line"].as_u64().unwrap() >= 1);
        assert!(!item["message"].as_str().unwrap().is_empty());
    }
    for target in [
        "README.md",
        "ignored.unknown",
        "not-indexed",
        "../outside",
        " / ",
        " src/../outside ",
        "SELECT * FROM nodes",
    ] {
        assert!(
            lint::syntax_paged(&conn, target, &options).is_err(),
            "{target}"
        );
    }
    let missing = lint::syntax_paged(&conn, "nonexistent.rs", &options)
        .unwrap_err()
        .to_string();
    assert_eq!(
        missing,
        "PATH_NOT_INDEXED: 'nonexistent.rs' was not found in the indexed inventory"
    );
    let error = lint::syntax_paged(&conn, "README.md", &options)
        .unwrap_err()
        .to_string();
    assert!(
        error.contains("no indexed source files with a compiled language profile"),
        "{error}"
    );
    assert!(!error.contains("PATH_NOT_INDEXED"), "{error}");
    let unindexed = lint::syntax_paged(&conn, "ignored.unknown", &options)
        .unwrap_err()
        .to_string();
    assert_eq!(
        unindexed,
        "PATH_NOT_INDEXED: 'ignored.unknown' was not found in the indexed inventory"
    );
    assert_eq!(fs::read(workspace.db()).unwrap(), before);
}

#[test]
fn absence_of_stored_diagnostics_is_not_a_full_lint_success_claim() {
    let Some(profile) = languages::profiles().next() else {
        return;
    };
    let path = format!("source.{}", profile.extensions()[0]);
    let workspace = crate::common::Workspace::with_files(&[(path.as_str(), "\n")]);
    crate::harness::build_workspace(&workspace);
    let conn = workspace.open();
    let options =
        QueryOptions::resolve(&ResponsePolicy::default(), Some(10), 0, None, None).unwrap();
    let result = lint::syntax_paged(&conn, &path, &options).unwrap();
    assert_eq!(result["status"], "no_stored_syntax_diagnostics");
    assert_eq!(result["diagnostics"]["total"], 0);
    assert_eq!(
        result["coverage"]["checks"],
        json!(["stored_parser_diagnostics"])
    );
    assert!(result["coverage"]["limitations"]
        .as_str()
        .unwrap()
        .contains("does not prove syntactic validity"));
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
    let workspace = Workspace::with_files(&[("src/lib.rs", "pub fn a() {}\n")]);
    crate::harness::build_workspace(&workspace);
    let conn = workspace.open();
    let cache = lint::LintReportCache::default();
    let page = |offset, generation: Option<String>| {
        QueryOptions::resolve(
            &ResponsePolicy::default(),
            Some(1),
            offset,
            None,
            generation,
        )
        .unwrap()
    };
    let mut edited = acdd_code::lint_contract::ArchitectureConfig::default();
    edited
        .zones
        .insert("edited".to_owned(), vec!["src/**".to_owned()]);
    let diff_paths = ["src/lib.rs".to_owned()];
    let diff = lint::LintDiffContext {
        diff_paths: &diff_paths,
        baseline_ref: Some("HEAD"),
        ..Default::default()
    };
    let report =
        |page: &QueryOptions, arch: &acdd_code::lint_contract::ArchitectureConfig, diff| {
            let request = lint::LintRequest {
                target: None,
                paths: None,
                categories: Some(&[acdd_code::lint_contract::LintCategory::Arch]),
                rule_ids: None,
                minimum_severity: None,
                architecture: Some(arch),
                workspace_root: Some(workspace.root()),
                page,
            };
            let report = cache
                .report(&conn, &request, diff, lint::ReportReuse::Memory)
                .unwrap();
            let generation = report.page(&request, diff).unwrap()["generation"]
                .as_str()
                .map(str::to_owned);
            (report, generation)
        };
    let default = acdd_code::lint_contract::ArchitectureConfig::default();
    let (first, generation) = report(&page(0, None), &default, None);
    // A later page of the same generation reuses the report; a live config edit re-evaluates it.
    let (second, _) = report(&page(1, generation.clone()), &default, None);
    let (edited_report, _) = report(&page(0, generation.clone()), &edited, None);
    assert!(std::sync::Arc::ptr_eq(&first, &second));
    assert!(!std::sync::Arc::ptr_eq(&first, &edited_report));
    // Diff-aware requests are cached too: another page hits, the diff context itself is part of the key.
    let (diff_first, _) = report(&page(0, generation.clone()), &default, Some(&diff));
    let (diff_second, _) = report(&page(1, generation), &default, Some(&diff));
    assert!(std::sync::Arc::ptr_eq(&diff_first, &diff_second));
    assert!(!std::sync::Arc::ptr_eq(&first, &diff_first));
}

#[test]
fn persisted_lint_report_serves_later_readers_until_refresh_or_edit() {
    use lint::ReportReuse::{Memory, Persisted, Refresh};
    let workspace = Workspace::with_files(&[("src/lib.rs", "pub fn a() {}\n")]);
    crate::harness::build_workspace(&workspace);
    let page = QueryOptions::resolve(&ResponsePolicy::default(), None, 0, None, None).unwrap();
    let arch = acdd_code::lint_contract::ArchitectureConfig::default();
    let request = lint::LintRequest {
        target: None,
        paths: None,
        categories: Some(&[acdd_code::lint_contract::LintCategory::Syntax]),
        rule_ids: None,
        minimum_severity: None,
        architecture: Some(&arch),
        workspace_root: Some(workspace.root()),
        page: &page,
    };
    // Each call is a new reader, like a new process; the summary tells a persisted report from an evaluated one.
    let rules_evaluated = |reuse| {
        let report = lint::LintReportCache::default()
            .report(&workspace.open(), &request, None, reuse)
            .unwrap();
        report.page(&request, None).unwrap()["summary"]["rules_evaluated"].clone()
    };
    let evaluated = rules_evaluated(Persisted);
    let sidecars = || -> Vec<std::path::PathBuf> {
        let dir = workspace.db().parent().unwrap().to_owned();
        let entries = fs::read_dir(dir).unwrap().map(|e| e.unwrap().path());
        let is_report = |p: &std::path::PathBuf| p.to_string_lossy().contains(".lint-report-");
        entries.filter(is_report).collect()
    };
    let tamper = || {
        for path in sidecars() {
            let mut sidecar: Value = serde_json::from_slice(&fs::read(&path).unwrap()).unwrap();
            sidecar["report"]["rules_evaluated"] = json!(9999);
            fs::write(&path, serde_json::to_vec(&sidecar).unwrap()).unwrap();
        }
    };
    assert_eq!(sidecars().len(), 1, "one persisted report");
    tamper();
    for (step, reuse, expected) in [
        (
            "a later reader reuses the persisted report",
            Persisted,
            json!(9999),
        ),
        (
            "gate readers never trust the file",
            Memory,
            evaluated.clone(),
        ),
        ("refresh re-evaluates", Refresh, evaluated.clone()),
        (
            "and rewrites the persisted report",
            Persisted,
            evaluated.clone(),
        ),
    ] {
        assert_eq!(rules_evaluated(reuse), expected, "{step}");
    }
    tamper();
    workspace.write("src/lib.rs", "pub fn b() {}\n");
    crate::harness::build_workspace(&workspace);
    assert_eq!(
        rules_evaluated(Persisted),
        evaluated,
        "an edit changes the key"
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
    ws.seed_git().unwrap();
    ws.write(
        "src/staged.rs",
        "pub fn bad(x: Option<i32>) -> i32 { x.unwrap() }\n",
    );
    ws.stage_git_files(&["src/staged.rs"]).unwrap();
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
