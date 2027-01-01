use super::{read_response, read_tool};
use crate::cli::run_cli_json;
use crate::common::Workspace;
use crate::harness::McpTestHarness;
use serde_json::{json, Value};

#[test]
fn acdd_read_symbol_alias_matches_selector_with_and_without_path() {
    let mut client = McpTestHarness::indexed(&[
        ("src/lib.rs", "pub fn unique_symbol() -> u32 {\n    42\n}\npub fn example() {}\npub fn paged_symbol() {\n    let x = 1;\n    let y = 2;\n    println!(\"{} {}\", x, y);\n}\n"),
        ("first.py", "def repeated():\n    return 1\n"),
        ("second.py", "def repeated():\n    return 2\n"),
        ("values.py", "def value():\n    return 42\n"),
    ])
    .expect("MCP initialize");
    let list = client
        .request_value("tools/list", json!({}))
        .expect("tools/list");
    let tools = list["result"]["tools"].as_array().unwrap();
    assert!(
        !tools.iter().any(|tool| tool["name"] == "forge_read"),
        "forge_read must not be registered after one-pass rename"
    );
    for preserved in [
        "acdd_search",
        "code_map_inspect",
        "code_map_impact",
        "code_map_query",
        "code_map_overview",
        "ast_grep_search",
        "acdd_guide",
        "acdd_state",
        "acdd_claim",
        "acdd_verify",
        "acdd_submit",
        "acdd_blackboard",
    ] {
        assert!(
            tools.iter().any(|tool| tool["name"] == preserved),
            "expected preserved MCP tool {preserved}"
        );
    }
    let tool = tools
        .iter()
        .find(|tool| tool["name"] == "acdd_read")
        .expect("acdd_read tool");
    let properties = &tool["inputSchema"]["properties"];
    assert!(properties["selector"].is_object(), "{tool}");
    assert!(
        properties.get("symbol").is_none(),
        "legacy alias symbol must be omitted from public schema: {tool}"
    );
    assert!(
        tool["description"].as_str().unwrap().contains("selector"),
        "canonical selector parameter must remain documented: {tool}"
    );

    for (name, path, expected_path, expected_source) in [
        ("unique_symbol", None, "src/lib.rs", "42"),
        ("unique_symbol", Some("src/lib.rs"), "src/lib.rs", "42"),
        ("repeated", Some("second.py"), "second.py", "return 2"),
    ] {
        let mut selector = json!({"selector":name});
        let mut symbol = json!({"symbol":name});
        if let Some(path) = path {
            selector["path"] = json!(path);
            symbol["path"] = json!(path);
        }
        let expected = read_tool(&mut client, selector);
        let actual = read_tool(&mut client, symbol);
        assert!(
            expected["source"]
                .as_str()
                .is_some_and(|s| s.contains(expected_source))
                || expected["dedup_unchanged"] == json!(true),
            "{expected}"
        );
        assert_eq!(actual["dedup_unchanged"], json!(true), "{actual}");
        assert_eq!(actual["node"]["path"], expected_path);
    }
    let mut rejected = vec![
        (json!({"selector":"repeated"}), "ambiguous_selector"),
        (json!({"symbol":"repeated"}), "ambiguous_selector"),
    ];
    let (_, repeated_err) = client
        .call("acdd_read", json!({"selector":"repeated","format":"json"}))
        .expect("MCP transport");
    assert_eq!(repeated_err["result"]["isError"], true, "{repeated_err}");
    let repeated_payload: Value = serde_json::from_str(
        repeated_err["result"]["content"][0]["text"]
            .as_str()
            .unwrap(),
    )
    .expect("structured same-name ambiguity JSON");
    assert_eq!(
        repeated_payload["code"], "AMBIGUOUS_SELECTOR",
        "{repeated_payload}"
    );
    assert_eq!(repeated_payload["candidates"].as_array().unwrap().len(), 2);
    rejected.extend(
        [
            ("example", "example"),
            ("example", "different"),
            ("example", ""),
            ("", "example"),
        ]
        .map(|(selector, symbol)| {
            (
                json!({"selector":selector,"symbol":symbol}),
                "duplicate field",
            )
        }),
    );
    for (arguments, diagnostic) in rejected {
        let response = read_response(&mut client, arguments);
        assert_eq!(response["result"]["isError"], true, "{response}");
        assert!(
            response.to_string().to_lowercase().contains(diagnostic),
            "{response}"
        );
    }
    for arguments in [
        json!({"selector":"example","symbol":null}),
        json!({"selector":null,"symbol":"example"}),
    ] {
        let result = read_tool(&mut client, arguments);
        assert!(
            result["source"]
                .as_str()
                .is_some_and(|s| s.contains("example"))
                || result["dedup_unchanged"] == json!(true),
            "{result}"
        );
    }
    let first = read_tool(
        &mut client,
        json!({"symbol":"paged_symbol","max_body_lines":1,"leading_lines":0}),
    );
    assert_eq!(first["source_preview"]["next_source_offset"], 1, "{first}");
    let next = read_tool(
        &mut client,
        json!({"symbol":"paged_symbol","max_body_lines":1,"leading_lines":0,
        "source_offset":first["source_preview"]["next_source_offset"],"generation":first["generation"]}),
    );
    let selector_next = read_tool(
        &mut client,
        json!({"selector":"paged_symbol","max_body_lines":1,"leading_lines":0,
        "source_offset":first["source_preview"]["next_source_offset"],"generation":first["generation"]}),
    );
    assert_eq!(
        selector_next["dedup_unchanged"],
        json!(true),
        "{selector_next}"
    );
    assert_eq!(next["source_preview"]["body_offset"], 1, "{next}");
    assert_eq!(next["generation"], first["generation"]);
    let response = read_tool(
        &mut client,
        json!({"paths":["values.py"], "selector":"value"}),
    );
    let source = response["batch"][0]["source"].as_str().unwrap();
    assert_eq!(response["content"], format!("### values.py\n\n{source}"));
    client.finish().expect("server must finish successfully");
}

#[test]
fn acdd_read_validates_ranges_and_argument_names_at_the_mcp_seam() {
    let mut lines_content = String::new();
    for i in 1..=30 {
        lines_content.push_str(&format!("line {i}\n"));
    }
    let workspace = Workspace::with_files(&[
        ("acdd.yaml", "preset: minimal\n"),
        ("notes.txt", lines_content.as_str()),
        ("src/lib.rs", "pub fn value() {}\n"),
        ("test.txt", "hello\n"),
    ]);
    let disabled_build = crate::harness::run_code_rpc(
        workspace.root(),
        &workspace.path(".acdd/code-map.sqlite"),
        &acdd_core::ports::code_client::CodeRequest::Build {
            output: None,
            adapter_path: None,
            full: false,
        },
    )
    .expect("acdd-code RPC should respond");
    match disabled_build {
        acdd_core::ports::code_client::CodeResponse::Error { code, .. } => {
            assert_eq!(
                code.parse::<acdd_core::errors::ErrorCode>().ok(),
                Some(acdd_core::errors::ErrorCode::FeatureDisabled),
                "unexpected code: {code}"
            );
        }
        other => panic!("expected FeatureDisabled error, got: {other:?}"),
    }
    assert!(!workspace.path(".acdd/code-map.sqlite").exists());
    let mut client = McpTestHarness::new(&workspace).expect("MCP initialize");
    for lines in [
        "",
        "garbage",
        "2-1",
        "0-2",
        "1-x",
        "1-2-3",
        "1..",
        "-2",
        "0",
        "18446744073709551616",
    ] {
        let response = read_response(
            &mut client,
            json!({"path":"notes.txt", "lines":lines, "line_count":1}),
        );
        assert_eq!(response["result"]["isError"], true, "{lines}: {response}");
        assert!(response.to_string().contains("lines"), "{response}");
    }
    for (arguments, expected) in [
        (
            json!({"path":"notes.txt", "start_line":2, "end_line":1}),
            "end_line",
        ),
        (
            json!({"path":"src/lib.rs", "start_line":usize::MAX, "line_count":2}),
            "bounds",
        ),
        (
            json!({"path":"src/lib.rs", "start_line":usize::try_from(i64::MAX).unwrap(), "line_count":2}),
            "bounds",
        ),
        (
            json!({"path":"src/lib.rs", "start_line":2, "line_count":usize::MAX}),
            "bounds",
        ),
    ] {
        let details = arguments.to_string();
        let response = read_response(&mut client, arguments);
        assert_eq!(response["result"]["isError"], true, "{details}: {response}");
        assert!(
            response.to_string().contains(expected),
            "{details}: {response}"
        );
    }
    for (arguments, expected) in [
        (
            json!({"path":"notes.txt", "start_line":5, "end_line":10}),
            "5: line 5\n6: line 6\n7: line 7\n8: line 8\n9: line 9\n10: line 10\n",
        ),
        (
            json!({"path":"notes.txt", "lines":"12-15"}),
            "12: line 12\n13: line 13\n14: line 14\n15: line 15\n",
        ),
        (
            json!({"path":"notes.txt", "lines":"20..22"}),
            "20: line 20\n21: line 21\n22: line 22\n",
        ),
        (
            json!({"path":"notes.txt", "start_line":1, "lines":3}),
            "1: line 1\n2: line 2\n3: line 3\n",
        ),
        (
            json!({"path":"notes.txt", "start_line":25, "max_lines":2}),
            "25: line 25\n26: line 26\n",
        ),
    ] {
        let result = read_tool(&mut client, arguments);
        assert_eq!(result["content"], expected, "{result}");
    }

    let rejected = read_response(&mut client, json!({"path":"test.txt", "line_count_max":50}));
    assert_eq!(rejected["result"]["isError"], true);
    let rejected_json: Value =
        serde_json::from_str(rejected["result"]["content"][0]["text"].as_str().unwrap()).unwrap();
    assert_eq!(rejected_json["error"]["code"], "rejected_arguments");
    assert_eq!(rejected_json["error"]["fields"], json!(["line_count_max"]));
    let msg = rejected_json["error"]["message"].as_str().unwrap();
    assert!(
        msg.contains("Valid supported parameters for 'acdd_read'"),
        "expected parameter list in {msg}"
    );
    assert!(
        msg.contains("path") && msg.contains("start_line") && msg.contains("line_count"),
        "expected core params in {msg}"
    );
    assert!(
        msg.contains("Did you mean:"),
        "expected suggestion in {msg}"
    );
    assert!(
        rejected_json["error"]["supported_parameters"].is_array(),
        "expected supported_parameters list"
    );
    let target_rejected = read_response(&mut client, json!({"target": "test.txt"}));
    assert_eq!(target_rejected["result"]["isError"], true);
    assert!(
        target_rejected["result"]["content"][0]["text"]
            .as_str()
            .unwrap()
            .contains("'path' or 'selector'"),
        "{target_rejected}"
    );
    client.finish().expect("server must finish successfully");
}

#[test]
fn acdd_read_handles_path_aliases_and_rejects_unsafe_paths() {
    let linked = Workspace::with_files(&[
        ("secrets/token.txt", "linked-secret\n"),
        (".git/HEAD", "x\n"),
        (".acdd/state.sqlite", "x\n"),
        ("notes.txt", "x\n"),
        ("vault/key.txt", "x\n"),
    ]);
    let w = Workspace::with_files(&[
        (
            "acdd.yaml",
            &format!("preset: minimal\nsensitive: ['secrets/**', '!secrets/public.txt', '!.env.local', '!.acdd/state.sqlite', '!.git/HEAD', 'kept.txt\\ ', '\\[linked\\]/vault', '\\[inner\\]/vault']\nlinked_workspaces:\n  - name: linked\n    path: {}\n  - name: inner\n    path: inner\n", linked.root().display()),
        ),
        ("inner/note.txt", "x inner-note\n"),
        ("inner/vault/key.txt", "x inner-vault\n"),
        ("notes.txt", "safe\n"),
        ("small.txt", "inside\n"),
        ("data.txt", "alpha\nbeta\ngamma needle\ndelta\n"),
        ("docs/guide.md", "# Guide\n"),
        ("secrets/token.txt", "secret\n"),
        ("secrets/public.txt", "x\n"),
        (" .env", "x\n"),
        (".env", "x\n"),
        (".env.local", "x\n"),
        (".git/HEAD", "x\n"),
        (".gitignore", "x\n"),
        ("config/env.txt", "x\n"),
        (".acdd/state.sqlite", "x\n"),
        (".acdd/state.sqlite-wal", "x\n"),
        (".acdd/command-log-debug--2026-12-01.jsonl", "x\n"),
        (".acdd/tmp/scratch.txt", "x\n"),
    ]);
    w.write_bytes("binary.dat", b"abc\0def");
    #[cfg(unix)]
    let outside = Workspace::new();
    #[cfg(unix)]
    {
        std::os::unix::fs::symlink(w.path("notes.txt"), outside.path("alias.txt")).unwrap();
        std::os::unix::fs::symlink(w.root(), outside.path("alias-dir")).unwrap();
    }
    let absolute_data_path = w.root().join("data.txt").display().to_string();
    let parent_absolute = format!(
        "/tmp/../{}/notes.txt",
        w.root().strip_prefix("/").unwrap().display()
    );
    let sibling = format!("{}small.txt", w.root().display());
    let mut client = McpTestHarness::new(&w).expect("MCP initialize");

    for (arguments, path, content) in [
        (
            json!({"file_path":"data.txt", "start_line":1, "line_count":2}),
            "data.txt",
            "1: alpha\n2: beta\n",
        ),
        (
            json!({"path":absolute_data_path.clone(), "start_line":1, "line_count":1}),
            "data.txt",
            "1: alpha\n",
        ),
        (
            json!({"file_path":absolute_data_path, "start_line":2, "line_count":1}),
            "data.txt",
            "2: beta\n",
        ),
    ] {
        let result = read_tool(&mut client, arguments);
        assert_eq!(result["path"], path);
        assert_eq!(result["content"], content);
    }
    let search = read_tool(
        &mut client,
        json!({"path":"data.txt", "mode":"search", "query":"needle"}),
    );
    assert!(search["content"].as_str().unwrap().contains("gamma needle"));

    let mut rejected_paths = vec![
        (json!({"path":"../notes.txt"}), Some("relative")),
        (json!({"path":parent_absolute}), Some("relative")),
        (json!({"path":sibling}), None),
        (json!({"path":"/etc/passwd"}), Some("relative")),
        (json!({"path":"secrets/token.txt"}), Some("SENSITIVE_FILE")),
        (json!({"path":"binary.dat"}), Some("BINARY_FILE")),
        (
            json!({"path":"notes.txt","mode":"snippet"}),
            Some("FEATURE_DISABLED"),
        ),
        (
            json!({"path":"notes.txt","mode":"outline"}),
            Some("FEATURE_DISABLED"),
        ),
        (
            json!({"path":"docs/guide.md","mode":"outline"}),
            Some("FEATURE_DISABLED"),
        ),
        (
            json!({"path":"notes.txt","mode":"search","pattern":"[","regex":true}),
            Some("regex"),
        ),
    ];
    #[cfg(unix)]
    {
        for path in [
            outside.path("alias.txt"),
            outside.path("alias-dir/notes.txt"),
        ] {
            rejected_paths.push((json!({"path":path}), None));
        }
        std::os::unix::fs::symlink(w.path("notes.txt"), w.path("alias.txt")).unwrap();
        rejected_paths.push((json!({"path":"alias.txt"}), None));
    }
    for (arguments, expected_error) in rejected_paths {
        let response = read_response(&mut client, arguments);
        assert_eq!(response["result"]["isError"], true, "{response}");
        if let Some(expected_error) = expected_error {
            assert!(response.to_string().contains(expected_error), "{response}");
        }
    }
    let absolute_state = format!("{}/.acdd/./state.sqlite", w.root().display());
    let linked_git = format!("{}/.git", linked.root().display());
    let linked_state = format!("{}/.acdd/./state.sqlite", linked.root().display());
    let linked_notes = format!("{}/notes.txt", linked.root().display());
    let linked_vault = format!("{}/vault", linked.root().display());
    let linked_vault_key = format!("{}/vault/./key.txt", linked.root().display());
    let linked_vault_glob = format!("{}//vault/*.txt", linked.root().display());
    #[cfg(unix)]
    w.write("kept.txt ", "x\n");
    let mut rows = vec![
        (".env", true),
        (".env.local", true),
        (".git/HEAD", true),
        (".git", true),
        (".git/", true),
        (".git/.", true),
        (".acdd/state.sqlite", true),
        (".acdd/state.sqlite-wal", true),
        (".acdd/command-log-debug--2026-12-01.jsonl", true),
        (".acdd/./state.sqlite", true),
        (".acdd//state.sqlite", true),
        ("./.env", true),
        (".acdd//command-log-debug--2026-12-01.jsonl", true),
        (absolute_state.as_str(), true),
        ("[linked]/.acdd/./state.sqlite", true),
        ("[linked]/.acdd//state.sqlite", true),
        ("[linked]/.git/", true),
        (".gitignore", false),
        ("config/env.txt", false),
        ("./config//env.txt", false),
        (".acdd/tmp/scratch.txt", false),
        ("[linked]/notes.txt", false),
        (linked_git.as_str(), true),
        (linked_state.as_str(), true),
        (linked_notes.as_str(), false),
        ("[linked]/vault", true),
        ("[linked]/./vault//key.txt", true),
        ("[linked]/vault/*.txt", true),
        (linked_vault.as_str(), true),
        (linked_vault_key.as_str(), true),
        (linked_vault_glob.as_str(), true),
        ("secrets/public.txt", false),
        (" .env", false),
        ("inner/vault", true),
        ("inner/vault/*.txt", true),
        ("inner/./vault//key.txt", true),
        ("inner/note.txt", false),
    ];
    #[cfg(unix)]
    rows.push(("kept.txt ", true));
    for (path, denied) in rows {
        for mode in ["search", "lines"] {
            let mcp = read_response(&mut client, json!({"path":path,"mode":mode,"pattern":"x"}));
            let cli = run_cli_json(&w, &["read", path, "--mode", mode, "--pattern", "x"]);
            let cli_text = format!(
                "{}{}",
                String::from_utf8_lossy(&cli.stdout),
                String::from_utf8_lossy(&cli.stderr)
            );
            if denied {
                assert_eq!(mcp["result"]["isError"], true, "{path} {mode}: {mcp}");
                assert!(
                    mcp.to_string().contains("SENSITIVE_FILE"),
                    "{path} {mode}: {mcp}"
                );
                assert!(!cli.status.success(), "{path} {mode}: {cli_text}");
                assert!(
                    cli_text.contains("SENSITIVE_FILE"),
                    "{path} {mode}: {cli_text}"
                );
            } else {
                assert_ne!(mcp["result"]["isError"], true, "{path} {mode}: {mcp}");
                assert!(cli.status.success(), "{path} {mode}: {cli_text}");
                assert!(cli_text.contains("1: x"), "{path} {mode}: {cli_text}");
            }
        }
    }
    for path in [".", "inner", "inner/*/*.txt", "[inner]/."] {
        let mcp = read_tool(
            &mut client,
            json!({"path":path,"mode":"search","pattern":"inner-"}),
        );
        let cli = run_cli_json(
            &w,
            &["read", path, "--mode", "search", "--pattern", "inner-"],
        );
        let cli_text = String::from_utf8_lossy(&cli.stdout);
        assert!(cli.status.success(), "{path}: {cli_text}");
        let glob = path.contains('*');
        for text in [mcp.to_string(), cli_text.into_owned()] {
            assert!(glob || text.contains("inner-note"), "{path}: {text}");
            assert!(!text.contains("inner-vault"), "{path}: {text}");
        }
    }
    let batch = read_tool(
        &mut client,
        json!({"paths":["notes.txt", ".acdd//command-log-debug--2026-12-01.jsonl", linked_vault_key],"mode":"raw"}),
    );
    let errors: Vec<_> = batch["batch"]
        .as_array()
        .expect("batch items")
        .iter()
        .map(|item| item["error"].as_str().unwrap_or_default())
        .collect();
    assert!(errors.len() == 3 && errors[0].is_empty(), "{batch}");
    for error in &errors[1..] {
        assert!(error.starts_with("SENSITIVE_FILE"), "{batch}");
    }
    assert!(batch.to_string().contains("safe"), "{batch}");
    if acdd_core::fs::path_identity::is_case_insensitive_volume(w.root()) {
        for args in [
            json!({"path": ".ENV.local", "mode": "raw"}),
            json!({"paths": [".ENV.local"], "mode": "outline"}),
            json!({"path": "[linked]/SECRETS/token.txt", "mode": "raw"}),
        ] {
            let response = read_response(&mut client, args);
            assert_eq!(response["result"]["isError"], true, "{response}");
        }
    }
    client.finish().expect("server must finish successfully");
}

#[test]
fn acdd_read_delta_uses_the_admitted_linked_git_context() {
    let linked = Workspace::with_files(&[]);
    let primary = Workspace::with_files(&[(
        "acdd.yaml",
        &format!(
            "preset: minimal\nsensitive: ['**/secrets/**']\nlinked_workspaces:\n  - name: linked\n    path: {}\n",
            linked.root().display()
        ),
    )]);
    let primary_paths = [
        ":(glob)**",
        "*",
        "?",
        "[ab]",
        ":(literal)secrets/token.txt",
        "--option.txt",
    ];
    for (index, path) in primary_paths.iter().enumerate() {
        primary.write(path, &format!("safe-before-{index}\n"));
    }
    primary.write("secrets/token.txt", "old-secret\n");
    let paths = ["nested/notes.txt", "nested/:(glob)**"];
    for path in paths {
        linked.write(path, "linked-before\n");
        primary.write(format!("[linked]/{path}"), "decoy-before\n");
    }
    linked.write("nested/secrets/token.txt", "secret-before\n");
    primary.seed_git();
    linked.seed_git();
    primary
        .run_git(&["tag", "primary-only"])
        .expect("git tag primary-only");
    linked
        .run_git(&["tag", "linked-only"])
        .expect("git tag linked-only");
    for path in paths {
        linked.write(path, "linked-after\n");
        primary.write(format!("[linked]/{path}"), "decoy-after\n");
    }
    linked.write("nested/secrets/token.txt", "secret-after\n");
    for (index, path) in primary_paths.iter().enumerate() {
        primary.write(path, &format!("safe-after-{index}\n"));
    }
    primary.write("secrets/token.txt", "new-secret\n");
    let mut client = McpTestHarness::new(&primary).expect("MCP initialize");
    let mut failures = Vec::new();
    let mut cases: Vec<_> = primary_paths
        .iter()
        .enumerate()
        .map(|(index, path)| {
            (
                (*path).to_owned(),
                Some("HEAD"),
                format!("safe-before-{index}"),
                format!("safe-after-{index}"),
            )
        })
        .collect();
    for path in paths {
        for baseline in [None, Some("linked-only")] {
            cases.push((
                format!("[linked]/{path}"),
                baseline,
                "linked-before".to_owned(),
                "linked-after".to_owned(),
            ));
        }
    }
    for (path, baseline, before, after) in cases {
        let raw = read_tool(&mut client, json!({"path":path,"mode":"raw"}));
        assert!(
            raw["content"] == format!("{after}\n") || raw["dedup_unchanged"] == json!(true),
            "{raw}"
        );
        let mut request = json!({"path":path,"mode":"delta"});
        let mut args = vec!["read", "--mode", "delta"];
        if let Some(baseline) = baseline {
            request["baseline"] = json!(baseline);
            args.extend(["--baseline", baseline]);
        }
        args.extend(["--", &path]);
        let result = read_tool(&mut client, request);
        let content = result["content"].as_str().unwrap();
        assert!(
            content.contains(&format!("-{before}")) && content.contains(&format!("+{after}")),
            "{result}"
        );
        for forbidden in ["decoy-", "secret-", "old-secret", "new-secret"] {
            assert!(
                !content.contains(forbidden),
                "sensitive sibling or decoy leaked: {result}"
            );
        }
        assert_eq!(content.matches("diff --git ").count(), 1, "{result}");
        let output = run_cli_json(&primary, &args);
        assert!(
            output.status.success(),
            "{}",
            String::from_utf8_lossy(&output.stderr)
        );
        let cli: Value = serde_json::from_slice(&output.stdout).unwrap();
        assert_eq!(
            cli["content"], result["content"],
            "CLI/MCP delta diverged for {path}"
        );
    }
    for baseline in ["primary-only", "--output=escaped", "missing-revision"] {
        let (_, response) = client
            .call(
                "acdd_read",
                json!({"path":"[linked]/nested/notes.txt","mode":"delta","baseline":baseline}),
            )
            .expect("MCP transport");
        let output = run_cli_json(
            &primary,
            &[
                "read",
                "[linked]/nested/notes.txt",
                "--mode",
                "delta",
                &format!("--baseline={baseline}"),
            ],
        );
        if response["result"]["isError"] != true || output.status.success() {
            failures.push(format!(
                "unavailable/unsafe baseline accepted: {baseline}: {response}"
            ));
        }
    }
    let (_, response) = client
        .call(
            "acdd_read",
            json!({"path":"[linked]/nested/secrets/token.txt","mode":"delta"}),
        )
        .expect("MCP transport");
    assert_eq!(response["result"]["isError"], true, "{response}");
    assert!(response.to_string().contains("SENSITIVE_FILE"));
    assert!(failures.is_empty(), "{}", failures.join("\n"));
    client.finish().expect("server must finish successfully");
}
