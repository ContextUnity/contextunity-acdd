use super::*;

#[cfg(unix)]
#[derive(Clone, Copy)]
enum TaskStoreSpecialKind {
    Fifo,
    Directory,
    FifoAlias,
}

#[cfg(unix)]
fn assert_navigation_independent_of_task_store_special_file(kind: TaskStoreSpecialKind) {
    use std::os::unix::{ffi::OsStrExt, fs::symlink};

    let workspace = Workspace::new();
    workspace.write("acdd.yaml", "state_db: .acdd/state.sqlite\n");
    let target = workspace.path(".acdd/state.sqlite");
    std::fs::create_dir_all(target.parent().unwrap()).unwrap();
    match kind {
        TaskStoreSpecialKind::Directory => std::fs::create_dir(&target).unwrap(),
        TaskStoreSpecialKind::Fifo | TaskStoreSpecialKind::FifoAlias => {
            let fifo = workspace.path(".acdd/pipe");
            let path = std::ffi::CString::new(fifo.as_os_str().as_bytes()).unwrap();
            // SAFETY: CString supplies a live, NUL-terminated path for this
            // synchronous syscall; mkfifo retains no pointer and writes no
            // Rust-owned memory.
            let result = unsafe { libc::mkfifo(path.as_ptr(), 0o600) };
            assert_eq!(
                result,
                0,
                "create task-store FIFO: {}",
                std::io::Error::last_os_error()
            );
            if matches!(kind, TaskStoreSpecialKind::FifoAlias) {
                symlink(&fifo, &target).unwrap();
            } else {
                std::fs::rename(fifo, &target).unwrap();
            }
        }
    }
    let mut client = McpTestHarness::new(&workspace).expect("MCP initialize");
    let expected_root = workspace.root().canonicalize().unwrap();
    for arguments in [json!({}), json!({"worktree":"."})] {
        let result = client
            .payload("code_map_overview", arguments)
            .expect("MCP tool should succeed");
        assert_eq!(
            result["workspace_root"],
            expected_root.to_str().unwrap(),
            "{result}"
        );
    }
    client.finish().expect("server must finish successfully");
}

#[cfg(unix)]
#[test]
fn mcp_navigation_is_independent_of_task_store_fifo() {
    assert_navigation_independent_of_task_store_special_file(TaskStoreSpecialKind::Fifo);
}

#[cfg(unix)]
#[test]
fn mcp_navigation_is_independent_of_task_store_directory() {
    assert_navigation_independent_of_task_store_special_file(TaskStoreSpecialKind::Directory);
}

#[cfg(unix)]
#[test]
fn mcp_navigation_is_independent_of_task_store_fifo_symlink() {
    assert_navigation_independent_of_task_store_special_file(TaskStoreSpecialKind::FifoAlias);
}

pub(super) fn query_cli_with_database(
    workspace: &Workspace,
    database: &std::path::Path,
    args: &[&str],
) -> anyhow::Result<Value> {
    let database = database.to_str().expect("database path should be UTF-8");
    let mut full_args = Vec::with_capacity(args.len() + 2);
    full_args.extend(["--db", database]);
    full_args.extend_from_slice(args);
    workspace.query(&full_args)
}

#[test]
fn mcp_search_previews_and_impact_depth_defaults_are_bounded() {
    let body_lines = (0..24)
        .map(|line| format!("    value_{line} = {line}"))
        .collect::<Vec<_>>()
        .join("\n");
    let long_line = "x".repeat(6000);
    let hit_sources: Vec<_> = (0..4)
        .map(|index| {
            (
                format!("hit_{index}.py"),
                format!("def hit_{index}():\n{body_lines}\n    return \"{long_line}\"\n"),
            )
        })
        .collect();
    let mut files: Vec<(&str, &str)> = hit_sources
        .iter()
        .map(|(path, source)| (path.as_str(), source.as_str()))
        .collect();
    files.push((
        "calls.py",
        "def target():\n    return 1\ndef middle():\n    return target()\ndef outer():\n    return middle()\n",
    ));
    let (workspace, harness) = McpTestHarness::indexed_workspace(&files);
    let mut client = harness.expect("MCP initialize");
    let ast_guide = client
        .payload("acdd_guide", json!({"topic":"ast"}))
        .expect("MCP tool should succeed");
    for capability in [
        "complete_syntax",
        "declaration_without_body",
        "fragment_probe",
        "attribute",
    ] {
        assert!(ast_guide["capabilities"].get(capability).is_some());
    }
    assert!(ast_guide["wildcards"].get("$NAME").is_some());
    assert!(ast_guide["wildcards"].get("$$$SEQ").is_some());
    let (_, tool_list) = client
        .request("tools/list", json!({}))
        .expect("MCP transport");
    let tools = crate::json_array(&tool_list["result"]["tools"]);
    let ast_tool = tools
        .iter()
        .find(|tool| tool["name"] == "ast_grep_search")
        .unwrap();
    assert!(ast_tool["description"]
        .as_str()
        .unwrap()
        .contains("fragment_probe"));
    let inspect_tool = tools
        .iter()
        .find(|tool| tool["name"] == "code_map_inspect")
        .unwrap();
    let selector_description = inspect_tool["inputSchema"]["properties"]["selector"]["description"]
        .as_str()
        .unwrap();
    for selector_form in [
        "path:name",
        "path:known_kind:name",
        "path:line",
        "path#Lline",
    ] {
        assert!(
            selector_description.contains(selector_form),
            "{selector_description}"
        );
    }

    let without_previews = client
        .search("hit_*", json!({"kind":"function"}))
        .expect("MCP tool should succeed");
    assert_eq!(without_previews["nodes"]["total"], 4);
    for hit in crate::json_array(&without_previews["nodes"]["items"]) {
        assert!(hit["signature"]
            .as_str()
            .is_some_and(|value| !value.is_empty()));
        assert_eq!(
            hit["inspect_selector"],
            json!({"selector":hit["id"],"show_source":true})
        );
        assert!(hit.get("source").is_none());
    }

    let with_previews = client
        .search(
            "hit_*",
            json!({"kind":"function","include_preview":true,"limit":100}),
        )
        .expect("MCP tool should succeed");
    assert_eq!(with_previews["nodes"]["total"], 4);
    let mut preview_count = 0;
    let mut preview_bytes = 0;
    for hit in crate::json_array(&with_previews["nodes"]["items"]) {
        if let Some(source) = hit["source"].as_str() {
            preview_count += 1;
            preview_bytes += source.len();
            assert!(source.lines().count() <= 20);
            assert!(hit["source_preview"].is_object());
        }
    }
    assert_eq!(preview_count, 3);
    assert!(preview_bytes <= 12 * 1024, "{preview_bytes} preview bytes");

    let impact = client
        .payload("code_map_impact", json!({"selector":"calls.py:target"}))
        .expect("MCP tool should succeed");
    let generic_impact = client
        .payload(
            "code_map_query",
            json!({"operation":"impact","selector":"calls.py:target"}),
        )
        .expect("MCP tool should succeed");
    assert_eq!(impact["depth"], 1);
    assert_eq!(generic_impact["depth"], 2);
    let names = |value: &Value| {
        crate::json_array(&value["nodes"]["items"])
            .iter()
            .filter_map(|item| item["name"].as_str().map(str::to_owned))
            .collect::<Vec<_>>()
    };
    assert!(!names(&impact).iter().any(|name| name == "outer"));
    assert!(names(&generic_impact).iter().any(|name| name == "outer"));

    let db = workspace.path(".acdd/cli.sqlite");
    let run_cli = |args: &[&str]| query_cli_with_database(&workspace, &db, args);
    let cli_impact = run_cli(&["query", "impact", "calls.py:target"]).expect("CLI should succeed");
    let cli_generic_impact =
        run_cli(&["query", "run", "impact", "calls.py:target"]).expect("CLI should succeed");
    assert_eq!(cli_impact["depth"], 1);
    assert_eq!(cli_generic_impact["depth"], 2);
    assert!(!names(&cli_impact).iter().any(|name| name == "outer"));
    assert!(names(&cli_generic_impact)
        .iter()
        .any(|name| name == "outer"));
    client.finish().expect("server must finish successfully");
}

#[test]
fn cli_selector_commands_apply_workspace_path_scope() {
    let (workspace, harness) = McpTestHarness::indexed_workspace(&[
        ("service.py", "def target():\n    return 1\n"),
        ("other.py", "def target():\n    return 2\n"),
    ]);

    let acdd_dir = workspace.path(".acdd");
    let db = acdd_dir.join("cli.sqlite");
    let run_cli = |args: &[&str]| query_cli_with_database(&workspace, &db, args);
    let mut mcp = harness.expect("MCP initialize");

    let inspected =
        run_cli(&["query", "inspect", "target", "--path", "other.py"]).expect("CLI should succeed");
    assert_eq!(inspected["node"]["path"], "other.py");
    let explained =
        run_cli(&["query", "explain", "target", "--path", "other.py"]).expect("CLI should succeed");
    assert_eq!(explained["node"]["path"], "other.py");
    let impacted = run_cli(&[
        "query", "impact", "target", "--depth", "0", "--path", "other.py",
    ])
    .expect("CLI should succeed");
    assert_eq!(impacted["selector"]["path"], "other.py");
    let tested =
        run_cli(&["query", "tests", "target", "--path", "other.py"]).expect("CLI should succeed");
    assert_eq!(tested["selector"]["path"], "other.py");
    let removed =
        run_cli(&["query", "remove", "target", "--path", "other.py"]).expect("CLI should succeed");
    assert_eq!(removed["selected_ids"]["total"], 1);

    let mcp_scoped = mcp
        .inspect("target", json!({"path":"other.py","format":"json"}))
        .expect("MCP tool should succeed");
    assert_eq!(mcp_scoped["node"]["path"], "other.py");
    assert_eq!(inspected["node"]["line"], mcp_scoped["node"]["line"]);

    let invalid_cli_format = crate::cli::run_cli(
        &workspace,
        &["--format", "plain", "query", "inspect", "target"],
    );
    assert!(
        !invalid_cli_format.status.success(),
        "CLI accepted unsupported format `plain`"
    );
    let (_, invalid_mcp_format) = mcp
        .call(
            "code_map_inspect",
            json!({"selector":"target","format":"plain"}),
        )
        .expect("MCP transport");
    assert_eq!(invalid_mcp_format["result"]["isError"], true);
    let invalid_mcp_error: Value = serde_json::from_str(
        invalid_mcp_format["result"]["content"][0]["text"]
            .as_str()
            .unwrap(),
    )
    .unwrap();
    assert_eq!(invalid_mcp_error["error"]["code"], "INVALID_FORMAT");
    mcp.finish().expect("server must finish successfully");
}

#[test]
fn mcp_symbol_search_page_shapes_and_method_function_matching() {
    let mut client = shared_navigation_mcp();
    let zero = client
        .payload(
            "acdd_search",
            json!({"pattern":"*noise*","path":"service.py"}),
        )
        .expect("MCP tool should succeed");
    assert_eq!(
        zero,
        json!({"pattern":"*noise*","nodes":{"total":0,"items":[]}})
    );

    #[cfg(feature = "lang-python")]
    for (pattern, expected) in [("target", 1), ("target*", 2)] {
        let response = client
            .payload(
                "acdd_search",
                json!({"pattern":pattern,"kind":"function","group_by_file":true}),
            )
            .expect("MCP tool should succeed");
        assert_eq!(response["nodes"]["total"], expected, "{pattern}");
        assert_eq!(response["nodes"]["items"], json!([]));
        assert_eq!(
            crate::json_array(&response["nodes"]["grouped_by_file"]["service.py"]).len(),
            expected,
            "{pattern}"
        );
    }

    for kind in ["method", "function"] {
        let result = client
            .search("admit*", json!({"kind":kind,"path":"src/lib.rs"}))
            .expect("MCP tool should succeed");
        assert_eq!(result["nodes"]["total"], 1, "{kind}");
        assert_eq!(result["nodes"]["items"][0]["name"], "admit", "{kind}");
    }
    client.finish().expect("server must finish successfully");
}

fn shared_navigation_mcp() -> crate::harness::SharedReadonlyMcpHarness {
    static SHARED: std::sync::OnceLock<crate::harness::WorkspaceSnapshot> =
        std::sync::OnceLock::new();
    crate::harness::SharedReadonlyMcpHarness::shared(
        &SHARED,
        &[
            (
                "service.py",
                "def useful_symbol():\n    return 1\ndef target(): return 1\ndef target_helper(): return target()\n",
            ),
            (
                "src/lib.rs",
                "pub struct Server;\nimpl Server {\n    pub fn admit(&self) {}\n}\n",
            ),
            (
                "main.rs",
                "use std::fmt::Debug;\nuse missing::Thing;\n",
            ),
        ],
        false,
    )
}

#[cfg(feature = "lang-rust")]
#[test]
fn mcp_distinguishes_known_external_imports_from_missing_sources() {
    let mut client = shared_navigation_mcp();
    let overview = client
        .payload("code_map_overview", json!({}))
        .expect("MCP tool should succeed");
    assert_eq!(overview["counts"]["external_imports"], 2);
    assert_eq!(overview["counts"]["unresolved"], 0);
    let analysis = client
        .payload("code_map_analyze", json!({"target":"main.rs"}))
        .expect("MCP tool should succeed");
    assert_eq!(analysis["total_external_imports"], 2);
    assert_eq!(analysis["total_unresolved"], 0);
    assert_eq!(
        analysis["external_imports"]["items"][0]["expression"],
        "std::fmt::Debug"
    );
    assert_eq!(
        analysis["external_imports"]["items"][1]["expression"],
        "missing::Thing"
    );
    assert!(crate::json_array(&analysis["resolution"]["items"]).is_empty());
    client.finish().expect("server must finish successfully");
}

#[test]
fn code_map_search_compact_default_single_uri_omits_zero_pulse_and_resolves_indexed_text_line() {
    let ws = Workspace::with_files(&[
        (
            "acdd.yaml",
            "preset: minimal\nmodules: {codemap: true}\nroots: [src]\nresponse:\n  detail: full\n",
        ),
        (
            "src/lib.rs",
            "use std::fmt;\n\npub fn helper() {\n    let tag = \"needle_ref_token\";\n    let _ = tag;\n}\n\npub fn needle_ref_token() {}\n",
        ),
        (
            "src/caller.rs",
            &format!(
                "use super::*;\n\npub fn first() {{}}\npub fn invoke_target() {{\n    // {}\n    needle_ref_token();\n}}\n",
                "x".repeat(4500)
            ),
        ),
    ]);
    let mut client = McpTestHarness::new(&ws).expect("MCP initialize");

    // Even when workspace response.detail is `full`, code_map_search defaults to `compact` for limit > 10.
    let compact_default = client
        .payload("acdd_search", json!({"pattern":"*","path":"src"}))
        .expect("MCP tool should succeed");
    let first_item = &compact_default["nodes"]["items"][0];
    assert!(first_item.get("details").is_none(), "{compact_default}");

    // code_map_search with explicit limit <= 10 or detail=full preserves full details,
    // and unrelated code_map_query retains configured response.detail=full when limit > 10.
    let small_full = client
        .payload("acdd_search", json!({"pattern":"*","path":"src","limit":5}))
        .expect("MCP tool should succeed");
    assert!(
        small_full["nodes"]["items"][0].get("details").is_some(),
        "{small_full}"
    );
    let query_full = client
        .payload(
            "code_map_query",
            json!({"operation":"untested","target":"src","limit":20}),
        )
        .expect("MCP tool should succeed");
    assert!(
        query_full["nodes"]["items"][0].get("details").is_some(),
        "code_map_query must preserve policy detail=full: {query_full}"
    );

    // Whole-token matching must not match `"red"` inside `"prepared"`, and oversized line 3 context
    // must not exhaust PREVIEW_BYTES_PER_HIT before reaching the matched line #L6.
    let mod_hit = client
        .payload(
            "acdd_search",
            json!({"pattern":"needle_ref_token","path":"src/caller.rs"}),
        )
        .expect("MCP tool should succeed");
    let items = mod_hit["nodes"]["items"].as_array().unwrap();
    assert_eq!(items.len(), 1, "{mod_hit}");
    assert_eq!(items[0]["match_reason"], "indexed_text", "{mod_hit}");
    assert_eq!(items[0]["line"], 6, "{mod_hit}");
    assert_eq!(
        items[0]["match_snippet"], "needle_ref_token();",
        "{mod_hit}"
    );
    let preview_source = items[0]["source"].as_str().unwrap();
    assert!(
        preview_source.len() <= 4096,
        "preview exceeded cap: {}",
        preview_source.len()
    );
    assert!(
        preview_source.contains("6:     needle_ref_token();"),
        "{preview_source}"
    );

    let (_, md_resp) = client
        .call(
            "acdd_search",
            json!({"pattern":"needle_ref_token","path":"src/caller.rs","format":"markdown"}),
        )
        .expect("MCP transport");
    let markdown = md_resp["result"]["content"][0]["text"].as_str().unwrap();
    let expected_uri = ws.file_uri("src/caller.rs", Some(6));
    assert_eq!(
        markdown.matches(&expected_uri).count(),
        1,
        "URI should appear once, not duplicated: {markdown}"
    );
    assert!(
        !markdown.contains("- Graph pulse:"),
        "all-zero graph_pulse should be omitted: {markdown}"
    );
    assert!(
        markdown.contains("6:     needle_ref_token();"),
        "preview should center around matched line #L6, not line 1: {markdown}"
    );
    client.finish().expect("server must finish successfully");
}
