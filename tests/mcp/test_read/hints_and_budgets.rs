use super::read_tool;
use crate::cli::run_cli_json;
use crate::common::Workspace;
use crate::harness::McpTestHarness;
use acdd_core::contracts::model::ReadMode;
use acdd_core::subsystems::{filter_subsystem_tools, SubsystemPreset, SubsystemRegistry};
use acdd_index::reader::ReadRequest;
use serde_json::{json, Value};

#[test]
fn acdd_read_codemap_hints_and_outline_use_verified_graph_signals() {
    let cases = [("distinct.py", "Second"), ("repeated.py", "First")];
    let mut files: Vec<_> = cases
        .iter()
        .map(|(path, second)| {
            (
                *path,
                format!("class First:\n    def value(self):\n        return 1\n\nclass {second}:\n    def value(self):\n        return 2\n"),
            )
        })
        .collect();
    files.push((
        "calculator.py",
        "def compute_total(a, b):\n    x = a * 2\n    y = b * 3\n    return x + y\n\nclass TaxCalculator:\n    def calculate_tax(self, amount):\n        return amount * 0.2\n".to_owned(),
    ));
    files.extend([
        ("exact.py", "def exact():\n    return 1\n".to_owned()),
        (
            "nested/exact.py",
            "def shadow():\n    x = 1\n    y = 2\n    return x + y\n".to_owned(),
        ),
    ]);
    files.extend([
        (
            "acdd.yaml",
            "preset: minimal\nmodules: {codemap: true}\nroots: [.]\n",
        ),
        (
            "model.py",
            "class Base:\n    pass\n\nclass Child(Base):\n    pass\n\ndef standalone():\n    pass\n\nclass InvalidBase(standalone):\n    pass\n",
        ),
        (
            "service.py",
            "def compute():\n    return 42\n\ndef invoke():\n    return compute()\n",
        ),
        (
            "tests/test_service.py",
            "from service import compute\ndef test_compute():\n    assert compute() == 42\n",
        ),
    ].map(|(path, source)| (path, source.to_owned())));
    let file_refs: Vec<_> = files
        .iter()
        .map(|(path, source)| (*path, source.as_str()))
        .collect();
    let (w, harness) = McpTestHarness::indexed_workspace(&file_refs);
    let mut client = harness.expect("MCP initialize");
    for (arguments, expected) in [
        (
            json!({"path":"model.py","mode":"outline","include_hints":true}),
            false,
        ),
        (
            json!({"path":"model.py","mode":"lines","include_hints":true}),
            false,
        ),
        (
            json!({"path":"model.py","mode":"raw","include_hints":true}),
            false,
        ),
        (
            json!({"path":"model.py","mode":"search","pattern":"class","include_hints":true}),
            false,
        ),
        (json!({"selector":"model.py","include_hints":true}), false),
        (json!({"selector":"Base","include_hints":true}), true),
        (json!({"selector":"Child","include_hints":true}), false),
        (json!({"selector":"standalone","include_hints":true}), false),
    ] {
        let read = read_tool(&mut client, arguments);
        let hints = read["Hints"].as_str().unwrap_or("");
        let implementation = hints
            .split(';')
            .find(|call| call.contains("operation: \"implementations\""));
        assert_eq!(implementation.is_some(), expected, "{read}");
        if let Some(call) = implementation {
            let selector = call
                .split("selector: ")
                .nth(1)
                .unwrap()
                .split(", worktree:")
                .next()
                .unwrap();
            let selector: String = serde_json::from_str(selector).unwrap();
            let followed = client
                .payload(
                    "code_map_query",
                    json!({"operation":"implementations","selector":selector,"worktree":w.root()}),
                )
                .expect("MCP tool should succeed");
            assert_eq!(followed["nodes"]["total"], 1, "{followed}");
        }
    }
    for args in [
        vec!["read", "model.py", "--mode", "outline", "--include-hints"],
        vec!["read", "model.py", "--selector", "Base", "--include-hints"],
    ] {
        let output = run_cli_json(&w, &args);
        assert!(
            output.status.success(),
            "{}",
            String::from_utf8_lossy(&output.stderr)
        );
        let read: Value = serde_json::from_slice(&output.stdout).unwrap();
        assert_eq!(
            read["Hints"]
                .as_str()
                .unwrap_or("")
                .contains("operation: \"implementations\""),
            args.contains(&"Base"),
            "{read}"
        );
    }

    let outline = read_tool(&mut client, json!({"path":"service.py","mode":"outline"}));
    assert!(
        outline["content"].as_str().unwrap().contains("compute"),
        "{outline}"
    );
    assert!(
        !outline["content"].as_str().unwrap().contains("return 42"),
        "{outline}"
    );
    let no_hints = read_tool(&mut client, json!({"selector":"compute"}));
    assert!(no_hints.get("Hints").is_none(), "{no_hints}");
    for cli_args in [
        vec!["read", "service.py", "--selector", "compute"],
        vec!["read", "--selector", "compute"],
        vec!["read", "--selector", "compute", "--path", "service.py"],
    ] {
        let cli_read_out = run_cli_json(&w, &cli_args);
        assert!(
            cli_read_out.status.success(),
            "{cli_args:?}: {}",
            String::from_utf8_lossy(&cli_read_out.stderr)
        );
        let cli_read: Value = serde_json::from_slice(&cli_read_out.stdout).unwrap();
        assert_eq!(
            cli_read["node"], no_hints["node"],
            "{cli_args:?}: {cli_read}"
        );
    }
    let cli_search_out = run_cli_json(
        &w,
        &[
            "read",
            "--mode",
            "search",
            "--query",
            "return 42",
            "--path",
            "service.py",
        ],
    );
    assert!(
        cli_search_out.status.success(),
        "{}",
        String::from_utf8_lossy(&cli_search_out.stderr)
    );
    let cli_search: Value = serde_json::from_slice(&cli_search_out.stdout).unwrap();
    assert!(
        cli_search["content"]
            .as_str()
            .unwrap_or("")
            .contains("return 42"),
        "{cli_search}"
    );
    let cli_inspect_out = run_cli_json(&w, &["query", "inspect", "compute"]);
    assert!(
        cli_inspect_out.status.success(),
        "{}",
        String::from_utf8_lossy(&cli_inspect_out.stderr)
    );
    let cli_inspect: Value = serde_json::from_slice(&cli_inspect_out.stdout).unwrap();
    assert!(cli_inspect.get("coverage").is_none(), "{cli_inspect}");
    let snippet = read_tool(
        &mut client,
        json!({"selector":"compute","include_hints":true}),
    );
    assert_eq!(snippet["source"], "def compute():\n    return 42\n");
    let hints = snippet["Hints"].as_str().unwrap();
    assert!(
        hints.contains("code_map_explain(")
            && (hints.contains("code_map_impact(")
                || hints.contains("code_map_query(operation: \"tests\"")),
        "{snippet}"
    );
    assert!(
        !hints.contains("get_doc") && !hints.contains("task_"),
        "{snippet}"
    );
    assert!(hints.lines().count() <= 3);
    assert!(snippet["graph_pulse"]["callers"].as_u64().unwrap() >= 2);
    assert!(snippet["graph_pulse"]["edges"].as_u64().unwrap() >= 4);
    for (path, second) in cases {
        for (line, expected) in [(3, "return 1"), (7, "return 2")] {
            let response = read_tool(
                &mut client,
                json!({"path":path, "start_line":line, "line_count":1}),
            );
            assert_eq!(response["path"], path, "{response}");
            assert_eq!(response["content"], format!("{line}:         {expected}\n"));
            let footer = response["footer"].as_str().unwrap();
            let selector = footer
                .split("selector=\"")
                .nth(1)
                .unwrap()
                .split('"')
                .next()
                .unwrap();
            let snippet = read_tool(&mut client, json!({"path":path, "selector":selector}));
            assert_eq!(snippet["node"]["path"], path, "{snippet}");
            let (leading, class) = if line == 3 {
                ("", "First")
            } else {
                ("\n", second)
            };
            assert_eq!(
                snippet["source"],
                format!("{leading}class {class}:\n    def value(self):\n        {expected}\n"),
                "{snippet}"
            );
        }
    }

    let response = read_tool(
        &mut client,
        json!({"path":"calculator.py", "start_line":2, "line_count":2}),
    );
    assert_eq!(response["mode"], "lines");
    let footer = response["footer"]
        .as_str()
        .expect("footer should be present");
    assert!(
        footer.contains("Enclosing: `fn compute_total`"),
        "unexpected footer: {footer}"
    );
    assert!(
        footer.contains("acdd_read(path=\"calculator.py\", selector=\"compute_total\")"),
        "unexpected footer: {footer}"
    );

    let (_, markdown_response) = client
        .call(
            "acdd_read",
            json!({"path":"calculator.py", "start_line":2, "line_count":2}),
        )
        .expect("MCP transport");
    let markdown = markdown_response["result"]["content"][0]["text"]
        .as_str()
        .unwrap();
    assert!(
        markdown.contains("Enclosing: `fn compute_total`"),
        "unexpected markdown: {markdown}"
    );

    let response = read_tool(
        &mut client,
        json!({"path":"calculator.py", "start_line":8, "line_count":1}),
    );
    let footer = response["footer"]
        .as_str()
        .expect("footer should be present for method");
    assert!(
        footer.contains("Enclosing: `fn calculate_tax`"),
        "unexpected footer: {footer}"
    );
    assert!(
        footer.contains("selector=\"calculate_tax\""),
        "unexpected footer: {footer}"
    );
    for line_count in [1, 3] {
        let response = read_tool(
            &mut client,
            json!({"path":"exact.py", "start_line":2, "line_count":line_count}),
        );
        let footer = response["footer"].as_str().expect("enclosing symbol");
        assert!(footer.contains("fn exact"), "{response}");
    }
    client.finish().expect("server must finish successfully");
}

#[test]
fn acdd_read_docs_outline_keeps_hierarchy_and_filters_disabled_navigation() {
    let mut client = McpTestHarness::indexed(&[
        (
            "acdd.yaml",
            "preset: minimal\nmodules: {docs: true}\nroots: [.]\ndocs: [docs]\n",
        ),
        (
            "docs/guide.md",
            "# Guide\n\nText\n\n## Setup\n\n### Install\n\n```md\n## Code example\n```\n",
        ),
        ("service.py", "def compute():\n    return 42\n"),
    ])
    .expect("MCP initialize");
    let result = read_tool(
        &mut client,
        json!({"path":"docs/guide.md","mode":"outline","include_hints":true}),
    );
    let outline = result["content"].as_str().unwrap();
    assert!(
        outline.contains("# Guide")
            && outline.contains("## Setup")
            && outline.contains("### Install"),
        "{result}"
    );
    assert!(!outline.contains("Code example"), "{result}");
    let hints = result["Hints"].as_str().unwrap();
    assert!(
        hints.contains("get_doc(") && hints.contains("acdd_search("),
        "{result}"
    );
    assert!(
        !hints.contains("code_map_") && !hints.contains("task_"),
        "{result}"
    );
    let (_, rejected) = client
        .call("acdd_read", json!({"path":"service.py","mode":"outline"}))
        .expect("MCP transport");
    assert_eq!(rejected["result"]["isError"], true, "{rejected}");
    assert!(
        rejected.to_string().contains("FEATURE_DISABLED"),
        "{rejected}"
    );
    client.finish().expect("server must finish successfully");
}

#[test]
fn acdd_read_acdd_badges_and_hints_follow_the_unique_claimed_worktree() {
    for with_command in [false, true] {
        let gate_def = if with_command {
            "          - id: build\n            agent: builder\n            proof: command\n            command: reader-check\n"
        } else {
            "          - id: build\n            agent: builder\n            proof: none\n"
        };
        let profile_yaml = format!(
            "version: 2\n\
             git:\n  isolation: in_place\n  worktrees: manual\n\
             agents:\n  builder:\n    mode: subagent\n\
             commands:\n  reader-check:\n    command: \"true\"\n\
             gates:\n  - id: tasks\n    swarm:\n      over: spec.tasks\n      gates:\n{gate_def}"
        );
        let w = Workspace::with_files(&[
            (
                "acdd.yaml",
                "preset: full\nmodules: {code: true, docs: true, state: true, blackboard: true}\nroots: [.]\ndocs: [docs]\nspecs:\n  milestones:\n    path: docs/milestones\n",
            ),
            (".acdd/workflows/default.yaml", &profile_yaml),
            ("allowed.txt", "allowed\n"),
            ("other.txt", "other\n"),
            (
                "docs/milestones/010-reader.md",
                "---\nid: m-reader\ntitle: Reader\ndoc_type: milestone\nstatus: active\n---\n\n### task: read\n```yaml\ntask_ref: read\ntarget: Read scoped text\nscope: [allowed.txt]\n```\n",
            ),
        ]);
        for args in [
            vec!["init", "-q"],
            vec!["config", "user.email", "test@example.com"],
            vec!["config", "user.name", "Test"],
            vec!["add", "-A"],
            vec!["commit", "-q", "-m", "init"],
        ] {
            assert!(
                std::process::Command::new("git")
                    .args(&args)
                    .current_dir(w.root())
                    .status()
                    .unwrap()
                    .success(),
                "git {args:?} failed"
            );
        }
        let start = run_cli_json(
            &w,
            &["start", "docs/milestones/010-reader.md", "--in-place"],
        );
        assert!(
            start.status.success(),
            "start failed: {}\n{}",
            String::from_utf8_lossy(&start.stdout),
            String::from_utf8_lossy(&start.stderr)
        );
        let claim = run_cli_json(&w, &["claim", "read.build", "--worker-id", "reader-build"]);
        assert!(
            claim.status.success(),
            "claim failed: {}\n{}",
            String::from_utf8_lossy(&claim.stdout),
            String::from_utf8_lossy(&claim.stderr)
        );
        let mut client = McpTestHarness::new(&w).expect("MCP initialize");
        let allowed = read_tool(&mut client, json!({"path":"allowed.txt"}));
        assert_eq!(allowed["in_write_scope"], "ALLOWED", "{allowed}");
        let outside_default = read_tool(&mut client, json!({"path":"other.txt"}));
        assert!(outside_default.get("Hints").is_none(), "{outside_default}");
        let outside = read_tool(
            &mut client,
            json!({"path":"other.txt","include_hints":true}),
        );
        assert_eq!(outside["in_write_scope"], "OUT_OF_SCOPE", "{outside}");
        let hints = outside["Hints"].as_str().unwrap();
        assert!(
            hints.contains("extend_scope") && hints.contains("acdd_blackboard"),
            "{outside}"
        );
        assert!(
            !hints.contains("code_map_") && !hints.contains("get_doc"),
            "{outside}"
        );
        assert_eq!(hints.contains("acdd_verify("), with_command, "{outside}");
        client.finish().expect("server must finish successfully");
    }
}

#[test]
fn minimal_subsystems_filter_tools_and_check_batch_outline_admission() {
    let mut registry = SubsystemRegistry {
        preset: SubsystemPreset::Minimal,
        ..Default::default()
    };
    assert_eq!(
        filter_subsystem_tools(["acdd_read", "get_doc", "code_map_explain"], &registry),
        ["acdd_read"]
    );
    let req = ReadRequest {
        mode: ReadMode::Outline,
        paths: Some(vec!["README.md".into(), "src/lib.rs".into()]),
        ..Default::default()
    };
    assert!(req
        .requires_index(&acdd_core::config::Adapter {
            modules: registry.clone(),
            ..Default::default()
        })
        .is_err());

    registry.enabled.insert("docs".into());
    let adapter_docs = acdd_core::config::Adapter {
        modules: registry.clone(),
        ..Default::default()
    };
    let req_md = ReadRequest {
        mode: ReadMode::Outline,
        paths: Some(vec!["README.md".into(), "GUIDE.markdown".into()]),
        ..Default::default()
    };
    assert!(req_md.requires_index(&adapter_docs).is_ok());

    let req_mixed = ReadRequest {
        mode: ReadMode::Outline,
        paths: Some(vec!["README.md".into(), "src/lib.rs".into()]),
        ..Default::default()
    };
    assert!(req_mixed.requires_index(&adapter_docs).is_err());

    registry.enabled.insert("codemap".into());
    let adapter_both = acdd_core::config::Adapter {
        modules: registry,
        ..Default::default()
    };
    assert!(req_mixed.requires_index(&adapter_both).is_ok());
}

#[test]
fn acdd_read_inline_budget_and_next_start_line_continuation_matrix() {
    let mut big_lines = String::new();
    for i in 1..=260 {
        big_lines.push_str(&format!(
            "pub fn generated_item_{i:03}() -> &'static str {{ \"{}\"; }}\n",
            "payload_".repeat(12)
        ));
    }
    let single_long = format!(
        "pub fn oversized() -> &'static str {{ \"{}\" }}\n",
        "z".repeat(22_000)
    );
    let w = Workspace::with_files(&[
        ("acdd.yaml", "preset: minimal\nroots: [.]\n"),
        ("src/big.rs", &big_lines),
        ("src/long_line.rs", &single_long),
    ]);
    let mut client = McpTestHarness::new(&w).expect("MCP initialize");

    // 1. Default inline read stays <= 20,480 bytes and paginates losslessly.
    let mut start_line = 1usize;
    let mut reconstructed = String::new();
    let mut pages = 0usize;
    loop {
        let (md_bytes, md_resp) = client
            .call(
                "acdd_read",
                json!({
                    "path": "src/big.rs",
                    "mode": "raw",
                    "start_line": start_line,
                    "line_count": 300
                }),
            )
            .expect("MCP markdown read");
        assert_ne!(md_resp["result"]["isError"], true, "{md_resp}");
        assert!(md_bytes <= 20_480, "markdown frame was {md_bytes} bytes");
        let md_text = md_resp["result"]["content"][0]["text"].as_str().unwrap();

        let (json_bytes, json_resp) = client
            .call(
                "acdd_read",
                json!({
                    "path": "src/big.rs",
                    "mode": "raw",
                    "start_line": start_line,
                    "line_count": 300,
                    "format": "json"
                }),
            )
            .expect("MCP json read");
        assert_ne!(json_resp["result"]["isError"], true, "{json_resp}");
        assert!(json_bytes <= 20_480, "json frame was {json_bytes} bytes");
        let payload = crate::common::assertions::mcp_payload(&json_resp);
        reconstructed.push_str(payload["content"].as_str().unwrap());
        pages += 1;

        if payload["truncated"] == true {
            let next = crate::common::assertions::json_usize(&payload["next_start_line"]);
            assert_eq!(
                next,
                start_line + payload["content"].as_str().unwrap().lines().count()
            );
            assert!(
                md_text.contains(&format!("next_start_line={next}")),
                "markdown must surface next_start_line={next}: {md_text}"
            );
            start_line = next;
        } else {
            assert!(payload.get("next_start_line").is_none());
            break;
        }
    }
    assert!(
        pages >= 2,
        "expected multiple <= 20,480-byte pages, got {pages}"
    );
    assert_eq!(reconstructed, big_lines);

    // 2. `detail="full"` preserves > 20,480-byte slices.
    let full = read_tool(
        &mut client,
        json!({"path": "src/big.rs", "mode": "raw", "line_count": 300, "detail": "full"}),
    );
    assert_eq!(full["truncated"], false, "{full}");
    assert_eq!(full["content"], big_lines);

    // 3. Oversized single line fails closed on default inline read, succeeds with `detail="full"`.
    let (_, long_err) = client
        .call(
            "acdd_read",
            json!({"path": "src/long_line.rs", "mode": "raw"}),
        )
        .expect("MCP transport");
    assert_eq!(long_err["result"]["isError"], true, "{long_err}");
    let long_ok = read_tool(
        &mut client,
        json!({"path": "src/long_line.rs", "mode": "raw", "detail": "full"}),
    );
    assert_eq!(long_ok["content"], single_long);

    // 4. Exact JSON-escape byte accounting + CLI `--detail` parity.
    let tabs_long = format!("{}\n", "\t".repeat(12_000));
    let mut tabs_multi = String::new();
    for i in 1..=180 {
        tabs_multi.push_str(&format!("\"\\\x07{i:03}{}\n", "\t".repeat(75)));
    }
    let batch_body: Vec<String> = (1..=3)
        .map(|b| {
            (1..=90)
                .map(|l| {
                    format!(
                        "pub fn batch_{b}_{l:02}() -> &'static str {{ \"{}\"; }}\n",
                        "seg_".repeat(14)
                    )
                })
                .collect()
        })
        .collect();
    std::fs::write(w.path("src/tabs_long.txt"), &tabs_long).unwrap();
    std::fs::write(w.path("src/tabs_multi.txt"), &tabs_multi).unwrap();
    std::fs::write(w.path("src/b1.rs"), &batch_body[0]).unwrap();
    std::fs::write(w.path("src/b2.rs"), &batch_body[1]).unwrap();
    std::fs::write(w.path("src/b3.rs"), &batch_body[2]).unwrap();

    let (_, tabs_err) = client
        .call(
            "acdd_read",
            json!({"path": "src/tabs_long.txt", "mode": "raw"}),
        )
        .expect("MCP transport");
    assert_eq!(tabs_err["result"]["isError"], true, "{tabs_err}");
    let (tabs_multi_json_bytes, tabs_multi_json) = client
        .call(
            "acdd_read",
            json!({"path": "src/tabs_multi.txt", "mode": "raw", "line_count": 200, "format": "json"}),
        )
        .expect("MCP json read");
    assert_ne!(
        tabs_multi_json["result"]["isError"], true,
        "{tabs_multi_json}"
    );
    assert!(
        tabs_multi_json_bytes <= 20_480,
        "escaped tabs JSON frame exceeded 20,480: {tabs_multi_json_bytes}"
    );
    let tabs_multi_payload = crate::common::assertions::mcp_payload(&tabs_multi_json);
    assert_eq!(
        tabs_multi_payload["truncated"], true,
        "{tabs_multi_payload}"
    );
    assert!(tabs_multi_payload["next_start_line"].as_u64().is_some());

    let cli_tabs_err = run_cli_json(&w, &["read", "src/tabs_long.txt", "--mode", "raw"]);
    assert!(
        !cli_tabs_err.status.success(),
        "12,000-tab line must fail closed on default CLI read, got stdout len {}",
        cli_tabs_err.stdout.len()
    );
    let cli_tabs_full = run_cli_json(
        &w,
        &[
            "read",
            "src/tabs_long.txt",
            "--mode",
            "raw",
            "--detail",
            "full",
        ],
    );
    assert!(
        cli_tabs_full.status.success(),
        "{}",
        String::from_utf8_lossy(&cli_tabs_full.stderr)
    );
    let cli_tabs_val: Value = serde_json::from_slice(&cli_tabs_full.stdout).unwrap();
    assert_eq!(cli_tabs_val["content"], tabs_long);

    let cli_multi_compact = run_cli_json(
        &w,
        &[
            "read",
            "src/tabs_multi.txt",
            "--mode",
            "raw",
            "--line-count",
            "200",
            "--detail",
            "compact",
        ],
    );
    assert!(cli_multi_compact.status.success());
    assert!(
        cli_multi_compact.stdout.len() <= 20_480,
        "CLI compact JSON read was {} bytes",
        cli_multi_compact.stdout.len()
    );
    let cli_multi_val: Value = serde_json::from_slice(&cli_multi_compact.stdout).unwrap();
    assert_eq!(cli_multi_val["truncated"], true, "{cli_multi_val}");

    let cli_big_full = run_cli_json(
        &w,
        &[
            "read",
            "src/big.rs",
            "--mode",
            "raw",
            "--line-count",
            "300",
            "--detail",
            "full",
        ],
    );
    assert!(cli_big_full.status.success());
    assert!(cli_big_full.stdout.len() > 20_480);
    let cli_big_full_val: Value = serde_json::from_slice(&cli_big_full.stdout).unwrap();
    assert_eq!(cli_big_full_val["content"], big_lines);

    let cli_invalid_detail = run_cli_json(&w, &["read", "src/big.rs", "--detail", "invalid"]);
    assert!(!cli_invalid_detail.status.success());

    // 5. Batch reads (`paths`) enforce <= 20,480-byte aggregate cap with continuation metadata.
    let batch_paths = ["src/b1.rs", "src/b2.rs", "src/b3.rs"];
    let (batch_md_bytes, batch_md) = client
        .call(
            "acdd_read",
            json!({"paths": batch_paths, "mode": "raw", "line_count": 100}),
        )
        .expect("MCP batch markdown");
    assert_ne!(batch_md["result"]["isError"], true, "{batch_md}");
    assert!(
        batch_md_bytes <= 20_480,
        "batch markdown frame was {batch_md_bytes} bytes"
    );
    let batch_md_text = batch_md["result"]["content"][0]["text"].as_str().unwrap();
    assert!(batch_md_text.contains("truncated=true"), "{batch_md_text}");
    assert!(
        batch_md_text.contains("next_path_index="),
        "{batch_md_text}"
    );

    let (batch_json_bytes, batch_json) = client
        .call(
            "acdd_read",
            json!({"paths": batch_paths, "mode": "raw", "line_count": 100, "format": "json"}),
        )
        .expect("MCP batch json");
    assert_ne!(batch_json["result"]["isError"], true, "{batch_json}");
    assert!(
        batch_json_bytes <= 20_480,
        "batch json frame was {batch_json_bytes} bytes"
    );
    let batch_payload = crate::common::assertions::mcp_payload(&batch_json);
    assert_eq!(batch_payload["truncated"], true, "{batch_payload}");
    let next_idx = crate::common::assertions::json_usize(&batch_payload["next_path_index"]);
    let remaining: Vec<String> = batch_payload["remaining_paths"]
        .as_array()
        .expect("batch must emit remaining_paths")
        .iter()
        .map(|v| v.as_str().unwrap().to_owned())
        .collect();
    assert_eq!(remaining, batch_paths[next_idx..]);
    assert!(!remaining.is_empty());

    let batch_full = read_tool(
        &mut client,
        json!({"paths": batch_paths, "mode": "raw", "line_count": 100, "detail": "full"}),
    );
    assert!(batch_full.get("truncated").is_none(), "{batch_full}");
    assert_eq!(batch_full["batch"].as_array().unwrap().len(), 3);

    let (_, batch_oversized_err) = client
        .call(
            "acdd_read",
            json!({"paths": ["src/long_line.rs", "src/b1.rs"], "mode": "raw"}),
        )
        .expect("MCP transport");
    assert_eq!(
        batch_oversized_err["result"]["isError"], true,
        "{batch_oversized_err}"
    );

    // 6. Metadata-oversized batch (700 paths) + 30,001-tab line LINE_TOO_LONG.
    std::fs::write(w.path("src/tiny.txt"), "ok\n").unwrap();
    let many_paths: Vec<&str> = vec!["src/tiny.txt"; 700];
    let (many_md_bytes, many_md) = client
        .call("acdd_read", json!({"paths": many_paths, "mode": "raw"}))
        .expect("MCP 700-path markdown");
    assert_ne!(many_md["result"]["isError"], true, "{many_md}");
    assert!(
        many_md_bytes <= 20_480,
        "700-path compact batch markdown frame was {many_md_bytes} bytes"
    );

    let (many_json_bytes, many_json) = client
        .call(
            "acdd_read",
            json!({"paths": many_paths, "mode": "raw", "format": "json"}),
        )
        .expect("MCP 700-path json");
    assert_ne!(many_json["result"]["isError"], true, "{many_json}");
    assert!(
        many_json_bytes <= 20_480,
        "700-path compact batch json frame was {many_json_bytes} bytes"
    );
    let many_payload = crate::common::assertions::mcp_payload(&many_json);
    assert_eq!(many_payload["truncated"], true, "{many_payload}");
    assert_eq!(many_payload["total_paths"], 700);
    let many_next = many_payload["next_path_index"].as_u64().unwrap();
    assert!(
        many_next > 0,
        "batch must make forward progress: {many_payload}"
    );
    assert_eq!(many_payload["remaining_count"], 700 - many_next);

    let tabs_30k = format!("{}\n", "\t".repeat(30_001));
    std::fs::write(w.path("src/tabs_30k.txt"), &tabs_30k).unwrap();
    let cli_tabs_30k = run_cli_json(
        &w,
        &[
            "read",
            "src/tabs_30k.txt",
            "--mode",
            "raw",
            "--detail",
            "full",
        ],
    );
    let cli_tabs_err = String::from_utf8_lossy(&cli_tabs_30k.stderr);
    assert!(!cli_tabs_30k.status.success(), "{cli_tabs_err}");
    let (_, mcp_tabs_30k) = client
        .call(
            "acdd_read",
            json!({"path": "src/tabs_30k.txt", "mode": "raw", "detail": "full"}),
        )
        .expect("MCP transport");
    assert_eq!(mcp_tabs_30k["result"]["isError"], true, "{mcp_tabs_30k}");
    for text in [cli_tabs_err.to_string(), mcp_tabs_30k.to_string()] {
        assert!(
            text.contains("LINE_TOO_LONG") && text.contains("detail=") && text.contains("mode="),
            "{text}"
        );
    }

    client.finish().expect("server must finish successfully");
}
