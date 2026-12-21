use crate::common::Workspace;
use acdd_core::contracts::ids::RunId;
use acdd_core::platform::telemetry::{SpanId, TraceId, TraceParent, WorktreeSpanContext};
use contextunity_acdd::telemetry::{log_cli, SpanGuard};
use std::fs;

#[test]
fn span_guard_writes_w3c_traces_and_enforces_retention() {
    let ws = Workspace::new();
    let root = ws.root();
    let ok = acdd_core::git::git_command(root, &["init"])
        .unwrap()
        .status
        .success();
    assert!(ok);

    let parent = TraceParent::new(TraceId::new(), SpanId::new());
    let ctx = WorktreeSpanContext {
        run_id: RunId::new("run-new").unwrap(),
        node_id: acdd_core::contracts::ids::NodeId::new("t1.build").unwrap(),
        trace_id: parent.trace_id,
        span_id: parent.span_id,
    };
    let old_dir = root.join(".acdd/run/old-run");
    fs::create_dir_all(&old_dir).unwrap();
    fs::write(old_dir.join("traces.jsonl"), "{\"old\":true}\n").unwrap();

    let mut guard = SpanGuard::from_worktree_context(root, Some(&ctx), "acdd_verify", 1);
    guard.set_attribute("exit_code", serde_json::json!(0));
    guard.set_status("ok");
    guard.finish();

    let trace_file = root.join(".acdd/run/run-new/traces.jsonl");
    let content = fs::read_to_string(&trace_file).unwrap();
    let record: serde_json::Value = serde_json::from_str(content.trim()).unwrap();
    assert_eq!(record["operation"], "acdd_verify");
    assert_eq!(record["status"], "ok");
    assert_eq!(record["run_id"], "run-new");
    assert_eq!(record["node_id"], "t1.build");
    assert_eq!(record["trace_id"], parent.trace_id.to_string());
    assert_eq!(record["parent_span_id"], parent.span_id.to_string());
    let child: TraceParent = format!(
        "00-{}-{}-01",
        record["trace_id"].as_str().unwrap(),
        record["span_id"].as_str().unwrap()
    )
    .parse()
    .unwrap();
    assert_eq!(child.trace_id, parent.trace_id);
    assert_ne!(child.span_id, parent.span_id);
    assert!(!old_dir.join("traces.jsonl").exists());

    // Verify Tokio async runtime flush offloads without blocking/panicking on current_thread.
    let rt = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap();
    rt.block_on(async {
        let mut async_guard = SpanGuard::from_worktree_context(root, Some(&ctx), "acdd_async", 1);
        async_guard.set_status("ok");
        async_guard.set_debug_mcp(
            root,
            "acdd_async",
            "{\"mode\":\"with_ctx\"}",
            &serde_json::json!({ "ok": true }),
        );
        async_guard.finish_async().await;

        let mut no_ctx_guard = SpanGuard::from_worktree_context(root, None, "code_map_search", 1);
        no_ctx_guard.set_debug_mcp(
            root,
            "code_map_search",
            "{\"pattern\":\"foo\"}",
            &serde_json::json!({ "ok": true }),
        );
        no_ctx_guard.finish_async().await;
    });
    let after = fs::read_to_string(&trace_file).unwrap();
    assert_eq!(after.lines().count(), 2);
    let debug_files: Vec<_> = fs::read_dir(root.join(".acdd"))
        .unwrap()
        .filter_map(Result::ok)
        .map(|e| e.path())
        .filter(|p| {
            p.file_name()
                .and_then(|n| n.to_str())
                .is_some_and(|n| n.starts_with("command-log-debug--"))
        })
        .collect();
    assert_eq!(debug_files.len(), 1);
    let debug_lines = fs::read_to_string(&debug_files[0]).unwrap();
    assert_eq!(debug_lines.lines().count(), 2);
    for line in debug_lines.lines() {
        let entry: serde_json::Value = serde_json::from_str(line).unwrap();
        assert!(entry["timestamp"].as_str().unwrap().ends_with('Z'));
    }
    // Symlinked `.acdd` directory must be rejected without escaping.
    #[cfg(unix)]
    {
        let outside = Workspace::new();
        let sym_ws = Workspace::new();
        std::os::unix::fs::symlink(outside.root(), sym_ws.root().join(".acdd")).unwrap();
        log_cli(sym_ws.root(), "scan", None, &serde_json::json!({"ok": 1}));
        assert!(fs::read_dir(outside.root()).unwrap().next().is_none());
    }
}

#[test]
fn debug_logger_writes_to_acdd_directory() {
    let ws = Workspace::new();
    let root = ws.root();
    let utc_now = acdd_core::platform::telemetry::now_utc_iso_ms();
    let date_str = utc_now.split('T').next().unwrap();
    let expected_jsonl_file = root
        .join(".acdd")
        .join(format!("command-log-debug--{date_str}.jsonl"));

    assert!(!expected_jsonl_file.exists());

    log_cli(
        root,
        "query overview",
        None,
        &serde_json::json!({"status": "ok"}),
    );

    let mut mcp_guard = SpanGuard::from_worktree_context(root, None, "code_map_inspect", 1);
    mcp_guard.set_debug_mcp(
        root,
        "code_map_inspect",
        "{\"selector\": \"foo::bar\"}",
        &serde_json::json!({"found": true}),
    );
    mcp_guard.finish();

    assert!(
        expected_jsonl_file.exists(),
        "JSONL log file must be created"
    );

    let content = fs::read_to_string(&expected_jsonl_file).unwrap();
    let lines: Vec<&str> = content.trim().lines().collect();
    assert_eq!(lines.len(), 2);

    let cli_entry: serde_json::Value = serde_json::from_str(lines[0]).expect("valid jsonl line 1");
    assert_eq!(cli_entry["source"], "cli");
    assert_eq!(cli_entry["command"], "query overview");
    assert_eq!(cli_entry["output"]["status"], "ok");

    let mcp_entry: serde_json::Value = serde_json::from_str(lines[1]).expect("valid jsonl line 2");
    assert_eq!(mcp_entry["source"], "mcp");
    assert_eq!(mcp_entry["tool"], "code_map_inspect");
    assert_eq!(mcp_entry["parameters"]["selector"], "foo::bar");
    assert_eq!(mcp_entry["output"]["found"], true);

    // Count retention via SpanGuard::finish: keep today's log plus newest historical log when retain_traces=2.
    let acdd_dir = root.join(".acdd");
    let old_log = acdd_dir.join("command-log-debug--2020-01-01.jsonl");
    let mid_log = acdd_dir.join("command-log-debug--2020-01-02.jsonl");
    let new_log = acdd_dir.join("command-log-debug--2020-01-03.jsonl");
    fs::write(&old_log, "{\"old\":true}\n").unwrap();
    fs::write(&mid_log, "{\"mid\":true}\n").unwrap();
    fs::write(&new_log, "{\"new\":true}\n").unwrap();
    let ctx = WorktreeSpanContext {
        run_id: RunId::new("run-debug-retention").unwrap(),
        node_id: acdd_core::contracts::ids::NodeId::new("t1.build").unwrap(),
        trace_id: TraceId::new(),
        span_id: SpanId::new(),
    };
    let mut retain_guard = SpanGuard::from_worktree_context(root, Some(&ctx), "acdd_verify", 2);
    retain_guard.set_status("ok");
    retain_guard.finish();
    assert!(expected_jsonl_file.exists(), "exempt today log kept");
    assert!(new_log.exists(), "newest historical log kept");
    assert!(!mid_log.exists(), "older historical log pruned by count");
    assert!(!old_log.exists(), "oldest historical log pruned by count");
}
