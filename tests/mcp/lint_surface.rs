use crate::cli::{run_cli, run_cli_json};
use crate::common::Workspace;
use crate::harness::McpTestHarness;
use acdd_core::ports::is_builtin_mcp_tool;
use acdd_core::subsystems::{SubsystemId, SubsystemRegistry};
use serde_json::{json, Value};

#[test]
fn mcp_lint_surface_registration_parity_and_budgeting() {
    assert!(is_builtin_mcp_tool("code_map_lint"));
    assert_eq!(
        SubsystemRegistry::subsystem_id_for_tool("code_map_lint"),
        Some(SubsystemId::Lint)
    );

    let ws = Workspace::with_files(&[
        (
            "acdd.yaml",
            r#"roots: [src, docs]
response:
  max_output_bytes: 2560
"#,
        ),
        (
            ".acdd/lint/zones.yaml",
            r#"zones:
  core: ["src/core/**"]
  infra: ["src/infra/**"]
"#,
        ),
        (
            "docs/architecture/rules.md",
            r#"---
title: Architecture Rules
doc_type: architecture
---
# Architecture Rules

> - INV-TEST-CORE-ISOLATION: `core` must never import `infra`.

```acdd-rule
id: INV-TEST-CORE-ISOLATION
kind: forbid_dependency
severity: error
edge_kinds: [imports]
from:
  zones: [core]
to:
  zones: [infra]
message: "core must not depend on infra"
```

```acdd-rule
id: WARN-NO-TODO
kind: ast_pattern
severity: warn
from:
  paths: ["src/**"]
  languages: [rust]
ast_pattern: "connect()"
message: "avoid direct connect calls"
```
"#,
        ),
        ("src/infra/db.rs", "pub fn connect() {}\n"),
        (
            "src/core/service.rs",
            "use crate::infra::db::connect;\npub fn run() { connect(); }\npub fn todo_placeholder() {}\n",
        ),
        ("src/core/clean.rs", "pub fn ok() -> i32 { 1 }\n"),
    ]);
    crate::harness::build_workspace(&ws);

    let mut mcp = McpTestHarness::new(&ws).expect("MCP harness");
    let listed = mcp
        .request_value("tools/list", json!({}))
        .expect("tools/list");
    let tool_names: Vec<&str> = listed["result"]["tools"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(|t| t["name"].as_str())
        .collect();
    assert_eq!(tool_names.len(), 17);
    assert!(tool_names
        .iter()
        .all(|name| acdd_core::ports::is_builtin_mcp_tool(name)));
    assert!(tool_names.contains(&"code_map_lint"));
    assert!(!tool_names.contains(&"code_map_tests"));
    assert!(!tool_names.contains(&"code_map_prove_removal"));

    // Table-driven CLI vs MCP JSON parity & exit code matrix.
    struct Case<'a> {
        label: &'a str,
        cli_args: Vec<&'a str>,
        mcp_args: Value,
        expect_cli_ok: bool,
        expected_errors: u64,
        expected_warnings: u64,
    }

    let cases = [
        Case {
            label: "default categories catch arch error + warn",
            cli_args: vec!["lint"],
            mcp_args: json!({}),
            expect_cli_ok: false,
            expected_errors: 1,
            expected_warnings: 2,
        },
        Case {
            label: "severity=error filters out warning",
            cli_args: vec!["lint", "--severity", "error"],
            mcp_args: json!({"severity": "error"}),
            expect_cli_ok: false,
            expected_errors: 1,
            expected_warnings: 0,
        },
        Case {
            label: "rule filter selects only warning -> exit 0",
            cli_args: vec!["lint", "--rule", "WARN-NO-TODO"],
            mcp_args: json!({"rules": ["WARN-NO-TODO"]}),
            expect_cli_ok: true,
            expected_errors: 0,
            expected_warnings: 1,
        },
        Case {
            label: "clean target -> 0 violations and exit 0",
            cli_args: vec!["lint", "src/core/clean.rs"],
            mcp_args: json!({"target": "src/core/clean.rs"}),
            expect_cli_ok: true,
            expected_errors: 0,
            expected_warnings: 0,
        },
        Case {
            label: "categories=syntax -> 0 violations and exit 0",
            cli_args: vec!["lint", "--categories", "syntax"],
            mcp_args: json!({"categories": ["syntax"]}),
            expect_cli_ok: true,
            expected_errors: 0,
            expected_warnings: 0,
        },
    ];

    let mcp_results: Vec<Value> = cases
        .iter()
        .map(|case| {
            let mcp_json = mcp
                .payload("code_map_lint", case.mcp_args.clone())
                .unwrap_or_else(|e| panic!("{}: MCP error: {e}", case.label));
            assert_eq!(
                mcp_json["summary"]["errors"], case.expected_errors,
                "{}: {mcp_json}",
                case.label
            );
            assert_eq!(
                mcp_json["summary"]["warnings"], case.expected_warnings,
                "{}: {mcp_json}",
                case.label
            );
            mcp_json
        })
        .collect();

    // Markdown surface checks on MCP before switching to CLI calls.
    let mcp_md_compact = mcp
        .text("code_map_lint", json!({"format": "markdown"}))
        .expect("MCP markdown");
    let mcp_md_uris = mcp
        .text(
            "code_map_lint",
            json!({"format": "markdown", "file_uris": true}),
        )
        .expect("MCP markdown with URIs");
    let expected_prefix = format!("file://{}", ws.root().canonicalize().unwrap().display());
    assert!(
        mcp_md_uris.contains(&expected_prefix),
        "MCP opt-in missing confined file:/// URI: {mcp_md_uris}"
    );

    // Response budgeting & paging under configured 2048-byte limit (MCP before CLI to avoid rebuild ping-pong).
    let mut big_src = String::from("use crate::infra::db::connect;\n");
    for i in 0..8 {
        big_src.push_str(&format!("pub fn todo_placeholder_{i}() {{ connect(); }}\n"));
    }
    let mut extra_rules =
        String::from("---\ntitle: Extra Rules\ndoc_type: architecture\n---\n# Extra Rules\n");
    let pad = "padding_".repeat(25);
    for i in 0..6 {
        extra_rules.push_str(&format!(
            "```acdd-rule\nid: WARN-EXTRA-{i}\nkind: ast_pattern\nseverity: warn\nfrom:\n  paths: [\"src/core/service.rs\"]\n  languages: [rust]\nast_pattern: \"pub fn todo_placeholder_{i}() {{ $$$BODY }}\"\nmessage: \"extra diagnostic payload {pad} {i} for response budget test\"\n```\n"
        ));
    }

    // Align persisted adapter_path with CLI auto-discovery before running CLI parity checks.
    ws.build_with_adapter(ws.db(), Some(&ws.path("acdd.yaml")));
    for (case, mcp_json) in cases.iter().zip(&mcp_results) {
        let cli_out = run_cli_json(&ws, &case.cli_args);
        assert_eq!(
            cli_out.status.success(),
            case.expect_cli_ok,
            "{}: stderr={}",
            case.label,
            String::from_utf8_lossy(&cli_out.stderr)
        );
        let cli_json: Value = serde_json::from_slice(&cli_out.stdout)
            .unwrap_or_else(|e| panic!("{}: invalid CLI JSON: {e}", case.label));
        assert_eq!(cli_json["summary"], mcp_json["summary"], "{}", case.label);
        assert_eq!(cli_json["items"], mcp_json["items"], "{}", case.label);
    }

    let cli_md = run_cli(&ws, &["lint"]);
    assert!(!cli_md.status.success());
    let cli_md_text = String::from_utf8_lossy(&cli_md.stdout);
    for (surface, md) in [
        ("CLI", cli_md_text.as_ref()),
        ("MCP", mcp_md_compact.as_str()),
    ] {
        assert!(md.contains("INV-TEST-CORE-ISOLATION"), "{surface}: {md}");
        assert!(
            !md.contains("file://"),
            "{surface} compact default omits file:// URIs: {md}"
        );
        assert!(
            !md.contains(".."),
            "{surface} leaked parent traversal: {md}"
        );
    }

    ws.write("src/core/service.rs", &big_src);
    ws.write("docs/architecture/extra.md", &extra_rules);
    crate::harness::build_workspace(&ws);
    let budgeted = mcp
        .payload("code_map_lint", json!({"detail": "compact", "limit": 50}))
        .expect("budgeted code_map_lint");
    assert!(
        budgeted["items"].as_array().unwrap().len() < 6 || budgeted["byte_limited"] == true,
        "expected response budget compaction/trimming: {budgeted}"
    );
    let paged_md = mcp
        .text("code_map_lint", json!({"limit": 1, "format": "markdown"}))
        .expect("paged markdown");
    assert!(
        paged_md.contains("`generation=") && !paged_md.contains("`generation=`"),
        "continuation line must not contain nested backticks: {paged_md}"
    );
    mcp.finish().expect("MCP cleanup");
}

#[test]
fn lint_enablement_matrix_gates_cli_mcp_and_reports_skipped_docs_category() {
    let ws = Workspace::with_files(&[
        ("acdd.yaml", "roots: [src, docs]\n"),
        ("src/lib.rs", "pub fn ok() -> i32 { 1 }\n"),
        (".acdd/lint/zones.yaml", "zones:\n  core: [\"src/**\"]\n"),
        (
            "docs/guide.md",
            "---\ntitle: Guide\ndoc_type: guide\n---\n# Guide\n",
        ),
    ]);
    // (modules block, categories, expected skipped docs, expected failure fragment)
    let rows: [(&str, &str, bool, Option<&str>); 5] = [
        ("", "arch,docs", false, None),
        ("modules:\n  docs: false\n", "arch,docs", true, None),
        (
            "modules:\n  docs: false\n",
            "docs",
            false,
            Some("FEATURE_DISABLED: lint category 'docs'"),
        ),
        (
            "modules:\n  lint: false\n",
            "arch",
            false,
            Some("FEATURE_DISABLED"),
        ),
        (
            "modules:\n  code: false\n  lint: true\n",
            "arch",
            false,
            Some("requires subsystem 'code'"),
        ),
    ];
    for (modules, categories, skipped, failure) in rows {
        let label = format!("{modules:?} --categories {categories}");
        ws.write("acdd.yaml", &format!("roots: [src, docs]\n{modules}"));
        if failure.is_some_and(|f| f.starts_with("requires")) {
            let cli = run_cli_json(&ws, &["lint", "--categories", categories]);
            let cli_err = String::from_utf8_lossy(&cli.stderr);
            assert!(cli_err.contains(failure.unwrap()), "{label}: CLI {cli_err}");
            continue;
        }
        let mut mcp = McpTestHarness::new(&ws).expect("MCP harness");
        let listed = mcp.request_value("tools/list", json!({})).unwrap();
        let tool_listed = listed["result"]["tools"]
            .as_array()
            .unwrap()
            .iter()
            .any(|tool| tool["name"] == "code_map_lint");
        let cli = run_cli_json(&ws, &["lint", "--categories", categories]);
        let mcp_args = json!({"categories": categories.split(',').collect::<Vec<_>>()});
        let mcp_result = mcp.payload("code_map_lint", mcp_args);
        // CLI and MCP overview share one lint gate: zones appear only while lint is enabled.
        let lint_on = !modules.contains("lint: false");
        let mcp_overview = mcp
            .payload("code_map_overview", json!({}))
            .unwrap_or_else(|e| panic!("{label}: overview must work: {e}"));
        let cli_overview = run_cli_json(&ws, &["query", "overview"]);
        assert!(cli_overview.status.success(), "{label}: CLI overview");
        let cli_overview: Value = serde_json::from_slice(&cli_overview.stdout).unwrap();
        for key in ["lint_zones", "active_rules"] {
            assert_eq!(
                cli_overview.get(key),
                mcp_overview.get(key),
                "{label}: {key}"
            );
            let value = &cli_overview[key];
            let populated = value.as_array().is_some_and(|v| !v.is_empty())
                || value.as_object().is_some_and(|m| !m.is_empty());
            assert_eq!(populated, lint_on, "{label}: {key} {cli_overview}");
        }
        match failure {
            Some(fragment) => {
                let cli_err = String::from_utf8_lossy(&cli.stderr);
                assert!(cli_err.contains(fragment), "{label}: CLI {cli_err}");
                if fragment == "FEATURE_DISABLED" {
                    assert!(!tool_listed, "{label}: disabled lint hides the MCP tool");
                    let names: Vec<_> = listed["result"]["tools"]
                        .as_array()
                        .unwrap()
                        .iter()
                        .map(|t| t["name"].as_str().unwrap_or_default())
                        .collect();
                    for tool in ["code_map_overview", "code_map_inspect"] {
                        assert!(names.contains(&tool), "{label}: {tool} stays listed");
                    }
                    mcp.payload("code_map_inspect", json!({"selector": "ok"}))
                        .unwrap_or_else(|e| panic!("{label}: inspect must work: {e}"));
                } else {
                    assert!(mcp_result.is_err(), "{label}: MCP must fail closed");
                }
            }
            None => {
                assert!(tool_listed, "{label}");
                assert!(cli.status.success(), "{label}: {:?}", cli.stderr);
                let cli_json: Value = serde_json::from_slice(&cli.stdout).unwrap();
                let mcp_json = mcp_result.unwrap_or_else(|e| panic!("{label}: {e}"));
                let markdown = run_cli(
                    &ws,
                    &["--format", "markdown", "lint", "--categories", categories],
                );
                let markdown = String::from_utf8_lossy(&markdown.stdout);
                assert_eq!(
                    markdown.contains("**Skipped category:** `docs`"),
                    skipped,
                    "{label}: {markdown}"
                );
                for report in [&cli_json, &mcp_json] {
                    assert_eq!(
                        report["skipped_categories"][0]["category"] == "docs",
                        skipped,
                        "{label}: {report}"
                    );
                    assert_eq!(
                        report["categories"]
                            .as_array()
                            .unwrap()
                            .contains(&json!("docs")),
                        !skipped,
                        "{label}: {report}"
                    );
                }
            }
        }
        mcp.finish().expect("MCP cleanup");
    }

    // `docs check` keeps reporting documentation-catalog errors with lint enabled.
    ws.write("acdd.yaml", "roots: [src, docs]\n");
    ws.write(
        "docs/rules.md",
        "---\ntitle: Rules\ndoc_type: architecture\n---\n# Rules\n\n```acdd-rule\nid: BAD-RULE\nkind: not_a_kind\nseverity: error\n```\n",
    );
    let docs_check = run_cli(&ws, &["docs", "check"]);
    assert!(!docs_check.status.success());
    assert!(
        String::from_utf8_lossy(&docs_check.stderr).contains("BAD-RULE")
            || String::from_utf8_lossy(&docs_check.stderr).contains("not_a_kind")
    );
}
