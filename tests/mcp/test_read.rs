//! Contract tests for the layered reader.

use crate::cli::run_cli_json;
use crate::common::Workspace;
use crate::harness::McpTestHarness;
use serde_json::{json, Value};

#[path = "test_read/hints_and_budgets.rs"]
mod hints_and_budgets;
#[path = "test_read/selectors_and_modes.rs"]
mod selectors_and_modes;

pub(super) fn read_response(client: &mut McpTestHarness, arguments: Value) -> Value {
    client
        .call("acdd_read", arguments)
        .expect("MCP transport")
        .1
}

pub(super) fn read_tool(client: &mut McpTestHarness, arguments: Value) -> Value {
    client
        .payload("acdd_read", arguments)
        .expect("MCP tool should succeed")
}

#[test]
fn acdd_read_core_modes_and_cli_share_bounded_text() {
    let linked = Workspace::with_files(&[("lib.rs", "pub fn linked() { /* needle */ }\n")]);
    let w = Workspace::with_files(&[
        (
            "acdd.yaml",
            &format!(
                "preset: minimal\nroots: [src]\nlinked_workspaces:\n  - name: extra\n    path: {}\n",
                linked.root().display()
            ),
        ),
        ("notes.txt", "first\r\nПривіт 42\r\nthird\r\nfourth\r\n"),
        ("src/alpha.rs", "pub fn alpha() -> &'static str {\n    \"needle \\\"quoted\\\"\"\n}\n"),
        ("src/nested/beta.rs", "pub fn beta() {\n    // needle in nested file\n}\n"),
        ("src/notes.txt", "needle in non-rust file\n"),
        (".env", "SECRET=needle\n"),
    ]);
    std::fs::write(
        w.path("src/m_bad_utf8.bin"),
        [0xff_u8, 0xfe, b'n', b'e', b'e', b'd'],
    )
    .unwrap();
    let mut client = McpTestHarness::new(&w).expect("MCP initialize");
    for (mode, extra, expected) in [
        (
            "lines",
            json!({}),
            "1: first\r\n2: Привіт 42\r\n3: third\r\n4: fourth\r\n",
        ),
        (
            "raw",
            json!({"start_line":2,"line_count":1}),
            "Привіт 42\r\n",
        ),
        (
            "lines",
            json!({"start_line":2,"line_count":1}),
            "2: Привіт 42\r\n",
        ),
        (
            "search",
            json!({"pattern":"Привіт","context":0}),
            "2: Привіт 42\r\n",
        ),
        (
            "search",
            json!({"pattern":"[0-9]+$","regex":true,"context":0}),
            "",
        ),
        (
            "search",
            json!({"pattern":"[0-9]+","regex":true,"context":0}),
            "2: Привіт 42\r\n",
        ),
    ] {
        let mut args = extra;
        args["path"] = json!("notes.txt");
        args["mode"] = json!(mode);
        let result = read_tool(&mut client, args);
        assert_eq!(result["mode"], mode, "{result}");
        assert_eq!(result["content"], expected, "{result}");
        assert!(result.get("Hints").is_none(), "{result}");
    }
    let read_args = [
        "read",
        "notes.txt",
        "--mode",
        "raw",
        "--start-line",
        "2",
        "--line-count",
        "1",
    ];
    let mut parity_client = McpTestHarness::new(&w).expect("MCP initialize");
    let mcp = read_tool(
        &mut parity_client,
        json!({"path":"notes.txt","mode":"raw","start_line":2,"line_count":1}),
    );
    assert_eq!(mcp["content"], "Привіт 42\r\n", "{mcp}");
    parity_client.finish().expect("parity client finish");
    let output = run_cli_json(&w, &read_args);
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    assert_eq!(
        serde_json::from_slice::<serde_json::Value>(&output.stdout).unwrap(),
        mcp
    );
    let (_, old) = client
        .call(
            &["get_", "code_snippet"].concat(),
            json!({"selector":"notes.txt"}),
        )
        .expect("MCP transport");
    assert_eq!(old["result"]["isError"], true);
    let (_, md_resp) = client
        .call(
            "acdd_read",
            json!({"path": "src/alpha.rs", "mode": "lines"}),
        )
        .expect("MCP transport");
    let md_text = md_resp["result"]["content"][0]["text"].as_str().unwrap();
    assert!(md_text.contains("```rust\n1: pub fn alpha()"), "{md_text}");
    assert!(
        !md_text.contains("\\n") && !md_text.contains("Hints:"),
        "{md_text}"
    );

    for (args, expected, forbidden) in [
        (
            json!({"path": "src", "mode": "search", "pattern": "needle", "context": 0}),
            "## src/nested/beta.rs\n2:",
            ".env",
        ),
        (
            json!({"path": "src/**/*.rs", "mode": "search", "pattern": "needle", "context": 0}),
            "## src/alpha.rs\n2:",
            "src/notes.txt",
        ),
        (
            json!({"mode": "search", "pattern": "needle", "context": 0}),
            "## src/alpha.rs\n2:",
            "SECRET=needle",
        ),
    ] {
        let res = read_tool(&mut client, args);
        let content = res["content"].as_str().unwrap();
        assert!(
            content.contains(expected) && !content.contains(forbidden),
            "{content}"
        );
    }

    let linked_res = read_tool(
        &mut client,
        json!({"path": "[extra]/lib.rs", "mode": "search", "pattern": "needle", "context": 0}),
    );
    assert!(
        linked_res["content"].as_str().unwrap().starts_with("1: "),
        "{linked_res}"
    );
    assert!(!w.db().exists(), "core reads must not create the index");
    client.finish().expect("server must finish successfully");
}
