use crate::{
    common::cli::{run_cli, run_cli_json},
    harness::McpTestHarness,
};
use acdd_core::response::MAX_OUTPUT_BYTES;
use contextunity_acdd::engine::guide;
use serde_json::{json, Value};

const GUIDANCE_TOPICS: [&str; 6] = ["lifecycle", "acdd", "gates", "subtasks", "code", "docs"];

#[test]
fn guide_configuration_matrix() {
    let (workspace, harness) = McpTestHarness::indexed_workspace(&[]);
    let mut harness = harness.unwrap();
    workspace.write("acdd.yaml", "roots: [\n");
    assert!(guide::run(workspace.root(), "init", false).is_err());
    assert_eq!(
        harness
            .call("acdd_guide", json!({"topic":"init"}))
            .unwrap()
            .1["result"]["isError"],
        true
    );
    assert!(!run_cli_json(&workspace, &["guide", "init"])
        .status
        .success());
    assert_eq!(
        std::fs::read_to_string(workspace.path("acdd.yaml")).unwrap(),
        "roots: [\n"
    );
    let response = harness
        .call("acdd_guide", json!({"topic":"init","force":true}))
        .unwrap()
        .1;
    assert_ne!(response["result"]["isError"], true, "{response}");
    let mcp_written = std::fs::read_to_string(workspace.path("acdd.yaml")).unwrap();
    assert!(mcp_written.contains("preset: full"), "{mcp_written}");
    assert!(mcp_written.contains("roots:"), "{mcp_written}");
    assert!(mcp_written.contains("specs:"), "{mcp_written}");
    let gitignore_written = std::fs::read_to_string(workspace.path(".gitignore")).unwrap();
    assert!(
        gitignore_written.contains("!/.acdd/workflows/**")
            && gitignore_written.contains("!/.acdd/specs/**"),
        "{gitignore_written}"
    );
    workspace.write("acdd.yaml", "roots: [\n");
    let cli = run_cli_json(&workspace, &["guide", "init", "--force"]);
    assert!(
        cli.status.success(),
        "{}",
        String::from_utf8_lossy(&cli.stderr)
    );
    assert_eq!(
        std::fs::read_to_string(workspace.path("acdd.yaml")).unwrap(),
        mcp_written
    );
    harness.finish().unwrap();
    workspace.write(
        "configs/guide.yaml",
        "modules:\n  codemap: false\n  docs: false\n  acdd: true\n  blackboard: false\n",
    );
    let output = run_cli_json(
        &workspace,
        &["--config", "configs/guide.yaml", "guide", "query", "--mcp"],
    );
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let query: Value = serde_json::from_slice(&output.stdout).unwrap();
    let topics = query["topics"].as_array().unwrap();
    assert!(!topics.contains(&json!("code")));
    assert!(!topics.contains(&json!("docs")));
    assert!(topics.contains(&json!("lifecycle")));
    let output = run_cli_json(
        &workspace,
        &["--config", "configs/guide.yaml", "guide", "lifecycle"],
    );
    assert!(output.status.success());
    let disabled_bb_lifecycle = String::from_utf8_lossy(&output.stdout);
    assert!(!disabled_bb_lifecycle.contains("task_blackboard"));
    assert!(!disabled_bb_lifecycle.contains("acdd_blackboard"));
    let default = guide::run(workspace.root(), "query", false).unwrap();
    assert!(default["topics"]
        .as_array()
        .unwrap()
        .contains(&json!("code")));
    let mut harness = McpTestHarness::new(&workspace).expect("module configuration");
    for bits in 0u8..16 {
        let codemap = bits & 1 != 0;
        let docs = bits & 2 != 0;
        let acdd = bits & 4 != 0;
        let blackboard = bits & 8 != 0;
        workspace.write("acdd.yaml", &format!("roots: [src/]\nmodules:\n  codemap: {codemap}\n  docs: {docs}\n  acdd: {acdd}\n  blackboard: {blackboard}\n"));
        if blackboard && !acdd {
            let err = harness.payload("acdd_guide", json!({})).unwrap_err();
            assert!(
                format!("{err:?}").contains("requires subsystem 'state'"),
                "explicit blackboard without state fails closed: {err:?}"
            );
            continue;
        }
        let query = harness
            .payload("acdd_guide", json!({}))
            .expect("default query");
        assert_eq!(
            query,
            harness
                .payload("acdd_guide", json!({"topic":"query"}))
                .unwrap()
        );
        assert_eq!(
            query,
            harness.payload("acdd_guide", json!({"topic":" "})).unwrap()
        );
        let cli = run_cli_json(&workspace, &["guide", "query", "--mcp"]);
        assert!(cli.status.success());
        assert_eq!(serde_json::from_slice::<Value>(&cli.stdout).unwrap(), query);
        let topics = query["topics"].as_array();
        assert!(topics.is_some());
        let topics = topics.unwrap();
        for (topic, enabled) in [
            ("query", true),
            ("init", true),
            ("adapter", true),
            ("validate", true),
            ("code", codemap),
            ("ast", codemap),
            ("docs", docs),
            ("lifecycle", acdd),
            ("acdd", acdd),
            ("gates", acdd),
            ("subtasks", acdd),
        ] {
            assert_eq!(topics.contains(&json!(topic)), enabled, "{bits}: {topic}");
            if matches!(topic, "init" | "adapter" | "validate" | "query") {
                continue;
            }
            let value = harness
                .payload("acdd_guide", json!({"topic":topic}))
                .expect("known topic");
            let cli = run_cli_json(&workspace, &["guide", topic, "--mcp"]);
            assert!(cli.status.success());
            assert_eq!(serde_json::from_slice::<Value>(&cli.stdout).unwrap(), value);
            assert_eq!(value == json!({}), !enabled, "{bits}: {topic}");
            let cli_default = run_cli_json(&workspace, &["guide", topic]);
            assert!(cli_default.status.success());
            assert_eq!(
                serde_json::from_slice::<Value>(&cli_default.stdout).unwrap() == json!({}),
                !enabled,
                "{bits}: default cli {topic}"
            );
            if topic == "acdd" && acdd {
                assert_eq!(
                    value.get("blackboard_topics").is_some(),
                    blackboard,
                    "{bits}: blackboard_topics"
                );
            }
            if topic == "lifecycle" && acdd {
                assert_eq!(value.to_string().contains("acdd_blackboard"), blackboard);
            }
        }
        for key in [
            "start",
            "sql_schema",
            "symbols",
            "snippets",
            "tests",
            "queries",
            "diagnostics",
            "recovery",
        ] {
            assert_eq!(query.get(key).is_some(), codemap, "{bits}: {key}");
        }
        assert_eq!(query.get("documents").is_some(), docs);
        assert_eq!(query.get("pages").is_some(), codemap || docs);
    }
    harness.finish().expect("guide cleanup");
}

#[test]
fn guide_content_and_surfaces_matrix() {
    let (workspace, harness) = McpTestHarness::indexed_workspace(&[
        ("src/lib.rs", "pub fn guide_contract() {}\n"),
        ("docs/guide.md", "---\ntitle: Guide contract\ndoc_type: guide\n---\n# Guide contract\nNavigation example.\n"),
    ]);
    let mut harness = harness.expect("indexed guide workspace");

    assert!(guide::run(workspace.root(), "unknown-topic", false)
        .unwrap_err()
        .to_string()
        .contains("unknown guide topic"));
    let mcp = harness
        .call("acdd_guide", json!({"topic":"unknown-topic"}))
        .unwrap()
        .1;
    assert_eq!(mcp["result"]["isError"], true);
    assert!(mcp["result"]["content"][0]["text"]
        .as_str()
        .unwrap()
        .contains("unknown guide topic"));
    let cli = run_cli_json(&workspace, &["guide", "unknown-topic"]);
    assert!(!cli.status.success());
    assert!(String::from_utf8_lossy(&cli.stderr).contains("unknown guide topic"));
    let query = guide::run(workspace.root(), "query", false).unwrap();
    assert_eq!(guide::run(workspace.root(), " ", false).unwrap(), query);
    assert_eq!(
        serde_json::from_slice::<Value>(&run_cli_json(&workspace, &["guide", " ", "--mcp"]).stdout)
            .unwrap(),
        query
    );

    let list = harness
        .request_value("tools/list", json!({}))
        .expect("tool discovery");
    let tools = list["result"]["tools"].as_array().expect("tools array");
    let schema = tools
        .iter()
        .find(|tool| tool["name"] == "acdd_guide")
        .expect("guide tool");
    let description = schema["inputSchema"]["properties"]["topic"]["description"]
        .as_str()
        .expect("topic discovery");
    for topic in GUIDANCE_TOPICS {
        assert!(description.contains(topic), "schema must advertise {topic}");
        let value = harness
            .payload("acdd_guide", json!({"topic":topic}))
            .expect("supported guide");
        let shared = guide::run(workspace.root(), topic, false).unwrap();
        assert_eq!(value, shared);
        let cli = run_cli_json(&workspace, &["guide", topic, "--mcp"]);
        assert!(
            cli.status.success(),
            "{}",
            String::from_utf8_lossy(&cli.stderr)
        );
        assert_eq!(serde_json::from_slice::<Value>(&cli.stdout).unwrap(), value);
        match topic {
            "lifecycle" => {
                let text = value.to_string().to_lowercase();
                for operation in [
                    "acdd next",
                    "acdd_state",
                    "acdd claim",
                    "acdd_claim",
                    "acdd verify",
                    "acdd_verify",
                    "acdd submit",
                    "acdd_submit",
                    "acdd run",
                    "acdd_blackboard",
                ] {
                    assert!(
                        text.contains(operation),
                        "missing lifecycle operation {operation}"
                    );
                }
                assert!(
                    !text.contains("acdd_state(action: \"roadmap\")")
                        && !text.contains("acdd_state(action: \"draft\")"),
                    "lifecycle guide must not instruct retired MCP acdd_state actions: {text}"
                );
                let authority = value["authority"].to_string().to_lowercase();
                for source in ["workflowdef", "acdd_claim", "authoritative"] {
                    assert!(
                        authority.contains(source),
                        "missing workflow authority distinction {source}"
                    );
                }
                let runners = value["runners"].to_string().to_lowercase();
                assert!(runners.contains("acdd_run_id"));
                assert!(runners.contains("acdd_agent_session_id"));
                assert!(runners.contains("claimresp"));
                for rule in [
                    "runner",
                    "acdd_node_cursor",
                    "acdd_claim_revision",
                    "acdd_worker_id",
                    "acdd_worktree",
                    "sanitized",
                ] {
                    assert!(
                        runners.contains(rule),
                        "missing live runner boundary {rule}"
                    );
                }
                for code in [
                    "TASK_ALREADY_CLAIMED",
                    "STALE_CLAIM_REVISION",
                    "TASK_PROOF_UNOBSERVED",
                    "TASK_CANDIDATE_MISMATCH",
                    "TASK_NOT_INTEGRATED",
                ] {
                    assert!(
                        value["recovery"][code]
                            .as_str()
                            .is_some_and(|next| !next.trim().is_empty()),
                        "missing next action for {code}"
                    );
                }
            }
            "acdd" => {
                let text = value.to_string().to_lowercase();
                for term in ["workflowdef", "18 static", "domainprovider", "acdd start"] {
                    assert!(
                        text.contains(term),
                        "acdd guide must explain {term}: {text}"
                    );
                }
                assert!(value["mcp_tools"].is_object());
                assert!(
                    !text.contains("code_map_tests") && !text.contains("code_map_prove_removal")
                );
                assert!(value["blackboard_topics"].is_object());
                assert!(value["review_contours"].is_array());
            }
            "gates" => {
                let when = value["when"].to_string().to_lowercase();
                for term in ["boolean", "tag", "tasks", "container", "gate"] {
                    assert!(when.contains(term), "when expression must explain {term}");
                }
                let transitions = value["transitions"].to_string().to_lowercase();
                for term in [
                    "pass",
                    "fail",
                    "reset_context",
                    "rejection_kinds",
                    "max_attempts",
                    "escalated",
                    "independent_from",
                ] {
                    assert!(transitions.contains(term), "missing routing rule {term}");
                }
                let persistence = value["persistence"].to_string().to_lowercase();
                for term in [
                    "git.isolation",
                    "worktree",
                    "in_place",
                    "none",
                    "commit",
                    "immutable",
                ] {
                    assert!(
                        persistence.contains(term),
                        "missing persistence boundary {term}"
                    );
                }
                assert!(
                    persistence.contains("snapshot")
                        && persistence.contains("leaf task gates")
                        && !persistence.contains("save.pre"),
                    "persistence guide must document leaf-task snapshot save and omit save.pre: {persistence}"
                );
                let text = value["verification"].to_string().to_lowercase();
                for term in [
                    "verify",
                    "gate_traces",
                    "execution_digest",
                    "contract_revision",
                    "test_target",
                    "candidate_tree_before",
                ] {
                    assert!(
                        text.contains(term),
                        "missing observed-proof rule {term}: {text}"
                    );
                }
            }
            "subtasks" => {
                let text = value.to_string().to_lowercase();
                for term in [
                    "acdd subtask",
                    "in_progress",
                    "completed",
                    "cancelled",
                    "evidence",
                    "receipt: true",
                ] {
                    assert!(text.contains(term), "missing subtask guidance {term}");
                }
                assert_eq!(
                    value["delivery"]["terminal_statuses"],
                    json!(["completed", "cancelled"])
                );
                assert_eq!(
                    value["delivery"]["evidence_required_for"],
                    json!(["completed", "cancelled"])
                );
                let evidence = value["delivery"]["evidence_boundary"]
                    .as_str()
                    .expect("evidence explanation")
                    .to_lowercase();
                for term in ["verif", "not", "independent"] {
                    assert!(
                        evidence.contains(term) || evidence.contains("proof"),
                        "subtask evidence is stored text, not independent proof: {evidence}"
                    );
                }
            }
            _ => {}
        }
        let name = value["example"]["mcp"]["name"]
            .as_str()
            .expect("MCP example");
        let tool = tools
            .iter()
            .find(|tool| tool["name"] == name)
            .expect("real MCP tool");
        let args = value["example"]["mcp"]["arguments"]
            .as_object()
            .expect("example arguments");
        let properties = tool["inputSchema"]["properties"]
            .as_object()
            .expect("tool arguments");
        for key in args.keys() {
            assert!(properties.contains_key(key), "{name} has no {key} argument");
        }
        if let Some(required) = tool["inputSchema"]["required"].as_array() {
            for key in required {
                assert!(
                    args.contains_key(key.as_str().unwrap()),
                    "{name} example misses {key}"
                );
            }
        }
        let command = value["example"]["cli"].as_str().expect("CLI example");
        assert!(
            command.starts_with("acdd "),
            "invalid command example: {command}"
        );
    }
    for (topic, operations) in [
        (
            "code",
            &[
                "code_map_overview",
                "acdd_search",
                "code_map_inspect",
                "acdd_read",
                "code_map_explain",
                "code_map_impact",
                "code_map_query",
                "ast_grep_search",
                "candidate",
                "lexical",
                "verified",
            ][..],
        ),
        (
            "docs",
            &["acdd_search", "get_doc", "docs search", "docs get"][..],
        ),
    ] {
        let value = harness.payload("acdd_guide", json!({"topic":topic}));
        assert!(value.is_ok());
        let value = value.unwrap();
        let text = value.to_string();
        for operation in operations {
            assert!(text.contains(operation), "{topic} must cover {operation}");
        }
        if topic == "docs" {
            assert!(value["frontmatter"].is_string());
            assert!(value["invariant"].is_string());
            assert!(value["types"].is_array());
        }
        let example = &value["example"];
        let name = example["mcp"]["name"].as_str().expect("MCP example name");
        assert!(
            matches!(
                name,
                "code_map_overview" | "acdd_search" | "get_doc" | "acdd_read"
            ),
            "navigation example must use a read operation"
        );
        let observed = harness
            .call(name, example["mcp"]["arguments"].clone())
            .expect("execute MCP example")
            .1;
        assert!(observed.get("error").is_none(), "{observed}");
        assert_ne!(observed["result"]["isError"], true, "{observed}");
        let words = example["cli"]
            .as_str()
            .expect("CLI example")
            .split_whitespace()
            .collect::<Vec<_>>();
        assert_eq!(words.first().copied(), Some("acdd"));
        let output = run_cli_json(&workspace, &words[1..]);
        assert!(
            output.status.success(),
            "{}",
            String::from_utf8_lossy(&output.stderr)
        );
        assert!(serde_json::from_slice::<Value>(&output.stdout).is_ok());
    }

    for topic in GUIDANCE_TOPICS
        .into_iter()
        .chain(["query", "ast", "adapter", "validate", "init"])
    {
        let mut markdown = None;
        for format in [None, Some("markdown"), Some("json")] {
            let mut args = json!({"topic":topic});
            let mut cli_args = vec!["guide", topic];
            if topic == "init" {
                args["force"] = json!(true);
                cli_args.push("--force");
            }
            cli_args.push("--mcp");
            if let Some(format) = format {
                args["format"] = json!(format);
                cli_args.extend(["--format", format]);
            }
            let (bytes, envelope) = harness.call("acdd_guide", args).expect("guide request");
            assert!(bytes <= MAX_OUTPUT_BYTES);
            assert_ne!(envelope["result"]["isError"], true, "{topic}: {envelope}");
            let mcp = envelope["result"]["content"][0]["text"]
                .as_str()
                .expect("guide text");
            let cli = run_cli(&workspace, &cli_args);
            assert!(
                cli.status.success(),
                "{}",
                String::from_utf8_lossy(&cli.stderr)
            );
            let cli = String::from_utf8(cli.stdout).unwrap();
            if format == Some("json") {
                let mcp_val: Value = serde_json::from_str(mcp).expect("structured JSON");
                assert_eq!(serde_json::from_str::<Value>(&cli).unwrap(), mcp_val);
                if GUIDANCE_TOPICS.contains(&topic) {
                    assert!(mcp_val["purpose"]
                        .as_str()
                        .is_some_and(|s| !s.trim().is_empty()));
                    assert!(mcp_val["steps"].as_array().is_some_and(|s| !s.is_empty()));
                    assert!(mcp_val["references"]
                        .as_array()
                        .is_some_and(|s| !s.is_empty()));
                }
                if topic == "code" {
                    assert!(
                        mcp_val.get("cli_commands").is_none(),
                        "MCP guide code must stay MCP-focused without cli_commands dump: {mcp_val}"
                    );
                }
            } else {
                assert_eq!(cli.trim_end_matches('\n'), mcp.trim_end_matches('\n'));
                assert!(
                    mcp.starts_with("# acdd_guide\n"),
                    "MCP guide '{topic}' must render Markdown heading # acdd_guide: {mcp}"
                );
                if let Some(default) = &markdown {
                    assert_eq!(default, mcp);
                } else {
                    markdown = Some(mcp.to_owned());
                }
            }
        }
    }

    // Default CLI `acdd guide [topic]` (without `--mcp`) omits MCP tool names across ALL topics
    // in both JSON and default Markdown output, and uses `# acdd guide` Markdown heading.
    let forbidden_mcp = [
        "acdd_",
        "code_map_",
        "acdd_read",
        "ast_grep_search",
        "acdd_search",
        "get_doc",
        "acdd_guide",
        "acdd_state",
        "acdd_claim",
        "acdd_verify",
        "acdd_submit",
        "acdd_blackboard",
        "mcp_tools",
        "\"mcp\":",
    ];
    for topic in [
        "code",
        "query",
        "ast",
        "docs",
        "lifecycle",
        "acdd",
        "gates",
        "subtasks",
        "adapter",
        "validate",
        "init",
    ] {
        let mut base_args = vec!["guide", topic];
        if topic == "init" {
            base_args.push("--force");
        }
        let cli_json = run_cli_json(&workspace, &base_args);
        assert!(
            cli_json.status.success(),
            "guide {topic} json: {}",
            String::from_utf8_lossy(&cli_json.stderr)
        );
        let json_text = String::from_utf8(cli_json.stdout).unwrap();
        let cli_md = run_cli(&workspace, &base_args);
        assert!(
            cli_md.status.success(),
            "guide {topic} markdown: {}",
            String::from_utf8_lossy(&cli_md.stderr)
        );
        let md_text = String::from_utf8(cli_md.stdout).unwrap();
        assert!(
            md_text.starts_with("# acdd guide\n"),
            "default CLI guide '{topic}' must have '# acdd guide' heading: {md_text}"
        );
        for (surface, text) in [("json", &json_text), ("markdown", &md_text)] {
            for forbidden in forbidden_mcp {
                assert!(
                    !text.contains(forbidden),
                    "default CLI guide '{topic}' ({surface}) must omit MCP reference '{forbidden}': {text}"
                );
            }
        }
        if topic == "code" {
            for required in [
                "acdd read",
                "--selector",
                "--mode",
                "acdd query overview",
                "acdd query search",
                "acdd query inspect",
                "acdd query impact",
                "acdd query explain",
                "acdd query analyze",
                "acdd query run",
                "duplicates",
                "dead_tails",
                "tests",
                "prove_removal",
                "slice",
                "untested",
                "implementations",
                "acdd ast grep",
                "acdd lint",
                "acdd docs search",
                "acdd docs get",
                "acdd exec",
            ] {
                assert!(
                    json_text.contains(required),
                    "default CLI guide code missing '{required}': {json_text}"
                );
            }
            assert!(
                md_text.contains("acdd query run"),
                "default CLI guide code markdown missing 'acdd query run': {md_text}"
            );
        }
    }
    let cli_default_topic_json = run_cli_json(&workspace, &["guide"]);
    assert!(cli_default_topic_json.status.success());
    assert!(!String::from_utf8_lossy(&cli_default_topic_json.stdout).contains("code_map_"));
    let cli_default_topic_md = run_cli(&workspace, &["guide"]);
    assert!(cli_default_topic_md.status.success());
    let cli_default_topic_md_text = String::from_utf8(cli_default_topic_md.stdout).unwrap();
    assert!(cli_default_topic_md_text.starts_with("# acdd guide\n"));
    assert!(!cli_default_topic_md_text.contains("acdd_"));
    assert!(!cli_default_topic_md_text.contains("code_map_"));

    harness.finish().expect("guide cleanup");
}

#[test]
fn rule_catalog_and_docs_check_matrix() {
    let (workspace, harness) = McpTestHarness::indexed_workspace(&[
        ("src/lib.rs", "pub fn catalog_seed() {}\n"),
        (
            "docs/guide.md",
            "---\ntitle: Catalog Guide\ndoc_type: guide\n---\n# Catalog Guide\n\n> - INV-TEST-LOCAL: Local test invariant.\n",
        ),
    ]);
    let mut harness = harness.expect("indexed catalog workspace");

    // 1. Embedded-only catalog across CLI --list-rules, CLI/MCP guide lint, and MCP code_map_lint(list_rules=true)
    let cli_list = run_cli_json(&workspace, &["lint", "--list-rules"]);
    assert!(
        cli_list.status.success(),
        "{}",
        String::from_utf8_lossy(&cli_list.stderr)
    );
    let cli_val: Value = serde_json::from_slice(&cli_list.stdout).unwrap();
    assert_eq!(cli_val["mode"], "rule_catalog");
    assert_eq!(cli_val["repository_count"], 0);
    assert!(cli_val["embedded_count"].as_u64().unwrap_or(0) >= 15);
    let mut mcp_list = harness
        .payload("code_map_lint", json!({"list_rules": true}))
        .expect("mcp code_map_lint list_rules");
    if let Some(obj) = mcp_list.as_object_mut() {
        obj.remove("freshness");
    }
    assert_eq!(mcp_list, cli_val);
    let guide_val = harness
        .payload("acdd_guide", json!({"topic": "lint"}))
        .expect("mcp acdd_guide lint");
    assert_eq!(guide_val, cli_val);
    let cli_guide = run_cli_json(&workspace, &["guide", "lint"]);
    assert!(cli_guide.status.success());
    assert_eq!(
        serde_json::from_slice::<Value>(&cli_guide.stdout).unwrap(),
        cli_val
    );

    let rules = cli_val["rules"].as_array().expect("rules array");
    for required_id in [
        "arch.design_depth.pass_through",
        "syntax.weakened_assertion",
        "syntax.suppression_growth",
        "syntax.special_case",
        "syntax.test_without_production_path",
        "syntax.reachable_stub",
        "syntax.always_true_equality",
        "syntax.swallowed_error",
        "syntax.test_strength",
        "dead_tails.unreachable",
        "duplicates.exact",
        "duplicates.block",
        "duplicates.similar",
        "duplicates.reuse_hint",
        "duplicates.parallel_helper",
        "arch.unresolved_import",
        "docs.stored_error",
        "docs.broken_symbol_claim",
        "docs.stale_symbol_range",
        "docs.duplicate_invariant",
        "docs.orphan_invariant",
        "docs.invalid_arch_rule",
        "docs.duplicate_rule_id",
        "docs.unused_arch_zone",
    ] {
        let entry = rules
            .iter()
            .find(|r| r["id"] == required_id)
            .unwrap_or_else(|| panic!("missing catalog rule {required_id}"));
        assert_eq!(entry["origin"], "embedded");
        assert!(entry["fix"].as_str().is_some_and(|s| !s.trim().is_empty()));
    }

    let cli_md = run_cli(&workspace, &["lint", "--list-rules"]);
    assert!(cli_md.status.success());
    let md_text = String::from_utf8(cli_md.stdout).unwrap();
    assert!(md_text.contains("arch.design_depth.pass_through") && md_text.contains("embedded"));
    let guide_md = run_cli(&workspace, &["guide", "lint"]);
    assert!(guide_md.status.success());
    let guide_md_text = String::from_utf8(guide_md.stdout).unwrap();
    assert!(guide_md_text.contains("arch.design_depth.pass_through"));

    // 2. Repository rule + disabled embedded rule
    workspace.write(
        "acdd.yaml",
        "roots: [src]\ndocs: [docs]\nlint_dirs: [.acdd/lint]\n",
    );
    workspace.write(
        ".acdd/lint/rules.yaml",
        "zones:\n  core:\n    - \"src/**\"\nsettings:\n  arch.design_depth.pass_through:\n    enabled: false\nrules:\n  - id: ARCH-LOCAL-SAMPLE\n    invariant: INV-TEST-LOCAL\n    severity: error\n    kind: ast_pattern\n    from:\n      zones: [core]\n    ast_pattern: \"todo!()\"\n    fix: \"Remove todo!()\"\n  - id: ARCH-LOCAL-OFF\n    enabled: false\n    kind: forbid_cycles\n",
    );
    let updated_val: Value =
        serde_json::from_slice(&run_cli_json(&workspace, &["lint", "--list-rules"]).stdout)
            .unwrap();
    let updated_rules = updated_val["rules"].as_array().unwrap();
    let repo_rule = updated_rules
        .iter()
        .find(|r| r["id"] == "ARCH-LOCAL-SAMPLE")
        .expect("repo rule in catalog");
    assert_eq!(repo_rule["origin"], "repository");
    assert_eq!(repo_rule["fix"], "Remove todo!()");
    assert!(!updated_rules
        .iter()
        .any(|r| r["id"] == "arch.design_depth.pass_through"));
    // One `disabled_rules` list of `{id, source}`: a built-in names the lint file that disables it, a
    // `.acdd/lint` rule its declaring `path:line`, and a rule off by declaration has no source.
    assert_eq!(
        updated_val["disabled_rules"],
        json!([
            {"id": "ARCH-LOCAL-OFF", "source": ".acdd/lint/rules.yaml:16"},
            {"id": "arch.design_depth.pass_through", "source": ".acdd/lint/rules.yaml"},
            {"id": "dead_tails.unused_public_api"},
            {"id": "syntax.file_prod_lines_exceeded"}
        ])
    );
    assert!(updated_val.get("disabled_sources").is_none());
    assert_eq!(repo_rule["source"], ".acdd/lint/rules.yaml:8");
    assert!(updated_rules
        .iter()
        .any(|r| r["id"] == "arch.design_depth.test_only_param"));
    let cognitive = updated_rules
        .iter()
        .find(|r| r["id"] == "syntax.cognitive_complexity_exceeded")
        .expect("embedded cognitive rule in catalog");
    assert!(cognitive["settings"].as_array().unwrap().iter().any(|s| {
        s["name"] == "max_cognitive_complexity" && s["value"] == 20 && s.get("source").is_none()
    }));
    let human_rules = run_cli(&workspace, &["lint", "--list-rules"]);
    let human_text = String::from_utf8_lossy(&human_rules.stdout);
    for needle in [
        "**Setting:** `max_cognitive_complexity` = `20` (default)",
        "`arch.design_depth.pass_through` (override: .acdd/lint/rules.yaml)",
        "`ARCH-LOCAL-OFF` (override: .acdd/lint/rules.yaml:16)",
        "`dead_tails.unused_public_api`, `syntax.file_prod_lines_exceeded`",
        "source: `.acdd/lint/rules.yaml:8`",
    ] {
        assert!(human_text.contains(needle), "{needle}: {human_text}");
    }

    // 3. acdd docs check verification matrix
    let ok_check = run_cli(&workspace, &["docs", "check"]);
    assert!(
        ok_check.status.success(),
        "{}",
        String::from_utf8_lossy(&ok_check.stderr)
    );

    // Missing invariant section for error rule
    workspace.write(
        "docs/guide.md",
        "---\ntitle: Catalog Guide\ndoc_type: guide\n---\n# Catalog Guide\nNo invariant here.\n",
    );
    let missing_inv = run_cli(&workspace, &["docs", "check"]);
    assert!(!missing_inv.status.success());
    let missing_inv_err = String::from_utf8_lossy(&missing_inv.stderr);
    assert!(
        missing_inv_err.contains("ARCH-LOCAL-SAMPLE")
            && missing_inv_err.contains("INV-TEST-LOCAL")
            && missing_inv_err.contains(".acdd/lint/rules.yaml:8"),
        "expected missing invariant error, got: {missing_inv_err}"
    );

    // Unknown zone in acdd-rule + missing rule id reference
    workspace.write(
        "docs/guide.md",
        "---\ntitle: Catalog Guide\ndoc_type: guide\n---\n# Catalog Guide\n\n> - INV-TEST-LOCAL: Local test invariant.\n\nSee `ARCH-MISSING-RULE`.\n\n```acdd-rule\nid: ARCH-BAD-ZONE\nkind: forbid_dependency\nfrom:\n  zones: [ghost_zone]\nto:\n  zones: [core]\n```\n",
    );
    let bad_doc = run_cli(&workspace, &["docs", "check"]);
    assert!(!bad_doc.status.success());
    let bad_doc_err = String::from_utf8_lossy(&bad_doc.stderr);
    assert!(
        bad_doc_err.contains("ARCH-MISSING-RULE") && bad_doc_err.contains("ghost_zone"),
        "expected missing rule and unknown zone errors, got: {bad_doc_err}"
    );

    harness.finish().expect("catalog cleanup");
}
