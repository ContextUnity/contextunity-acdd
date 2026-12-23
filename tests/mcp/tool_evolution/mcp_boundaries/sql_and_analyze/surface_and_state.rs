use super::super::*;

#[test]
fn checkpoint_crud_enforces_scope_and_uses_sqlite_instead_of_legacy_json() {
    let w = Workspace::with_files(&[
        ("acdd.yaml", "state_db: .acdd/state.sqlite\nmodules: {state: true, blackboard: true}\n"),
        (".gitignore", ".acdd/\n"),
        (
            ".acdd/workflows/default.yaml",
            "version: 2\ngit:\n  isolation: in_place\n  worktrees: manual\nagents:\n  worker: { mode: subagent }\ngates:\n  - id: tasks\n    swarm:\n      over: spec.tasks\n      gates:\n        - id: verify\n          agent: worker\n          proof: none\n",
        ),
    ]);
    w.seed_git().unwrap();
    let mut m = McpTestHarness::new(&w).expect("MCP initialize");
    assert!(m
        .payload("acdd_state", json!({"action":"list"}))
        .expect("MCP tool should succeed")
        .is_object());
    let (_, removed) = m
        .call("session_checkpoint", json!({"action":"list"}))
        .expect("MCP transport");
    assert!(
        removed.get("error").is_some() || removed["result"]["isError"] == true,
        "session_checkpoint must stay removed: {removed}"
    );
    w.write(".acdd/checkpoints.json", "{invalid JSON");
    assert!(
        m.payload("acdd_state", json!({"action":"list"}))
            .expect("MCP tool should succeed")["page"]["runs"]
            .as_array()
            .unwrap()
            .is_empty(),
        "legacy JSON checkpoint files must not affect state.sqlite"
    );
    let started = m
        .payload(
            "acdd_state",
            json!({"action":"start","goal":"blackboard sqlite boundary","in_place":true}),
        )
        .expect("start run");
    let run_id = started["run"]["run_id"]
        .as_str()
        .or_else(|| started["run_id"].as_str())
        .unwrap()
        .to_owned();
    let rejection = m
        .text(
            "acdd_blackboard",
            json!({"action":"post","run":&run_id,"topic":"invalid_topic","payload":"x"}),
        )
        .expect_err("invalid topic must reject");
    assert!(
        rejection.tool_message().is_some(),
        "expected tool rejection: {rejection}"
    );
    m.payload(
        "acdd_blackboard",
        json!({"action":"post","run":&run_id,"topic":"notes","author":"w3-tests","payload":"sqlite note"}),
    )
    .expect("blackboard post");
    let entries = m
        .payload(
            "acdd_blackboard",
            json!({"action":"read","run":&run_id,"format":"json"}),
        )
        .expect("blackboard read");
    assert_eq!(entries["items"][0]["payload"], "sqlite note");
    m.finish().expect("server must finish successfully");
}

#[test]
fn ux004_mcp_surface_consolidation_and_analyze_cli_parity_contract() {
    use std::collections::BTreeSet;

    let w = Workspace::with_files(&[
        (
            "acdd.yaml",
            "roots: [.]\nstate_db: var/custom-state.sqlite\nsensitive: [\".env\"]\nmodules: {code: true, docs: true, state: true, blackboard: true}\n",
        ),
        (".gitignore", ".acdd/\n"),
        (
            "src/core.py",
            "def leaf():\n    return 1\n\ndef compute():\n    return leaf()\n",
        ),
        (
            "src/entry.py",
            "from src.core import compute\n\ndef run_entry():\n    return compute()\n",
        ),
        (
            "tests/test_core.py",
            "from src.core import compute\n\ndef test_compute():\n    assert compute() == 1\n",
        ),
    ]);
    w.seed_git().expect("seed git repo");
    w.write(".env", "SECRET=do-not-leak\n");
    w.write("var/custom-state.sqlite-wal", "wal-sidecar-must-not-leak\n");
    w.write(
        "src/core.py",
        "def leaf():\n    return 2\n\ndef compute():\n    return leaf()\n",
    );
    w.write(
        "src/entry.py",
        "from src.core import compute\n\ndef run_entry():\n    return compute() + 1\n",
    );
    w.stage_git_files(&[
        ".env",
        "var/custom-state.sqlite-wal",
        "src/core.py",
        "src/entry.py",
    ])
    .expect("stage cochange");
    w.commit_git("cochange core and entry", None)
        .expect("commit cochange");
    w.write("var/custom-state.sqlite-wal", "wal-sidecar-edited\n");
    w.write(
        "src/core.py",
        "def leaf(delta=0):\n    return 2 + delta\n\ndef compute():\n    return leaf()\n",
    );
    crate::harness::build_workspace(&w);

    let mut m = McpTestHarness::new(&w).expect("MCP initialize");
    let listed = m
        .request_value("tools/list", json!({}))
        .expect("tools/list");
    let tools = listed["result"]["tools"].as_array().expect("tools array");
    let tool_names: BTreeSet<&str> = tools.iter().filter_map(|t| t["name"].as_str()).collect();
    assert_eq!(
        tool_names.len(),
        17,
        "expected 17 static tools: {tool_names:?}"
    );
    assert!(tool_names
        .iter()
        .all(|name| acdd_core::ports::is_builtin_mcp_tool(name)));
    assert!(!tool_names.contains("code_map_tests"));
    assert!(!tool_names.contains("code_map_prove_removal"));

    let query_schema = &tools
        .iter()
        .find(|t| t["name"] == "code_map_query")
        .unwrap()["inputSchema"]["properties"];
    let query_props: BTreeSet<&str> = query_schema
        .as_object()
        .unwrap()
        .keys()
        .map(String::as_str)
        .collect();
    let expected_query_props: BTreeSet<&str> = [
        "operation",
        "selector",
        "symbol",
        "sql",
        "query",
        "target",
        "level",
        "min_lines",
        "path",
        "file_path",
        "direction",
        "include_coverage",
        "depth",
        "limit",
        "offset",
        "detail",
        "file_uris",
        "generation",
        "worktree",
        "format",
    ]
    .into_iter()
    .collect();
    assert_eq!(query_props, expected_query_props);

    let analyze_props = tools
        .iter()
        .find(|t| t["name"] == "code_map_analyze")
        .unwrap()["inputSchema"]["properties"]
        .as_object()
        .unwrap();
    for field in ["mode", "to", "base", "target", "include_cycles", "lint"] {
        assert!(analyze_props.contains_key(field), "missing {field}");
    }
    let mode_enum: BTreeSet<&str> = analyze_props["mode"]["enum"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(Value::as_str)
        .collect();
    assert_eq!(
        mode_enum,
        BTreeSet::from([
            "summary",
            "hotspots",
            "boundary",
            "path",
            "entrypoints",
            "score",
            "diff_impact",
            "cochange",
            "file_domains",
            "worktree_diff",
        ])
    );

    let state_schema = &tools.iter().find(|t| t["name"] == "acdd_state").unwrap()["inputSchema"];
    let state_props = state_schema["properties"].as_object().unwrap();
    for canonical_field in ["workflow", "rebind_workflow"] {
        assert!(
            state_props.contains_key(canonical_field),
            "canonical state field '{canonical_field}' missing"
        );
    }
    for removed_field in [
        "collection",
        "slug",
        "prefix",
        "title",
        "spec_id",
        "ready_only",
        "active_only",
        "include_tasks",
    ] {
        assert!(
            !state_props.contains_key(removed_field),
            "removed state field '{removed_field}' still exposed"
        );
    }
    let state_schema_str = serde_json::to_string(state_schema).unwrap();
    assert!(!state_schema_str.contains("\"roadmap\""));
    assert!(!state_schema_str.contains("\"draft\""));

    let schema_bytes = serde_json::to_vec(&listed["result"]["tools"])
        .unwrap()
        .len();
    assert!(
        schema_bytes < 56_000,
        "tools/list schema bytes must remain strictly compacted below 20-tool baseline (~58.4 KiB): {schema_bytes}"
    );

    for (tool, args, expected_needles) in [
        (
            "code_map_prove_removal",
            json!({"selector": "src/core.py:compute"}),
            &[
                "RETIRED_TOOL",
                "code_map_query(operation=\"prove_removal\"",
                "acdd query remove",
            ][..],
        ),
        (
            "code_map_tests",
            json!({"selector": "src/core.py:compute"}),
            &[
                "RETIRED_TOOL",
                "code_map_query(operation=\"tests\"",
                "acdd query tests",
            ][..],
        ),
        (
            "acdd_state",
            json!({"action": "roadmap", "ready_only": true}),
            &["UNSUPPORTED_ACTION", "acdd roadmap"][..],
        ),
        (
            "acdd_state",
            json!({"action": "draft", "collection": "milestones", "slug": "demo"}),
            &["UNSUPPORTED_ACTION", "acdd draft"][..],
        ),
        (
            "acdd_state",
            json!({"action": "swarm_wait", "timeout_seconds": 0}),
            &["timeout_seconds"][..],
        ),
        (
            "acdd_state",
            json!({"action": "swarm_pulse"}),
            &["RUN_SELECTOR_AMBIGUOUS"][..],
        ),
        (
            "acdd_blackboard",
            json!({"action": "wait", "timeout_seconds": 0}),
            &["timeout_seconds"][..],
        ),
    ] {
        let (_, resp) = m.call(tool, args).expect("MCP transport");
        assert_eq!(resp["result"]["isError"], true, "{tool}: {resp}");
        let msg = resp["result"]["content"][0]["text"].as_str().unwrap_or("");
        for needle in expected_needles {
            assert!(msg.contains(needle), "{tool} missing '{needle}': {msg}");
        }
    }
    assert!(
        !w.path("var/custom-state.sqlite").exists() && !w.path(".acdd/state.sqlite").exists(),
        "fail-closed roadmap/draft redirects must not create state.sqlite"
    );

    let mcp_tests = m
        .payload(
            "code_map_query",
            json!({"operation": "tests", "selector": "src/core.py:compute"}),
        )
        .expect("mcp tests");
    let mcp_remove = m
        .payload(
            "code_map_query",
            json!({"operation": "prove_removal", "selector": "src/core.py:compute"}),
        )
        .expect("mcp prove_removal");

    let analyze_cases = [
        (
            json!({"mode": "hotspots", "target": "src"}),
            vec!["query", "analyze", "src", "--mode", "hotspots"],
            "hotspots",
        ),
        (
            json!({"mode": "boundary", "target": "src/core.py"}),
            vec!["query", "analyze", "src/core.py", "--mode", "boundary"],
            "boundary",
        ),
        (
            json!({"mode": "path", "target": "src/entry.py:run_entry", "to": "src/core.py:leaf"}),
            vec![
                "query",
                "analyze",
                "src/entry.py:run_entry",
                "--mode",
                "path",
                "--to",
                "src/core.py:leaf",
            ],
            "path",
        ),
        (
            json!({"mode": "entrypoints", "target": "src/core.py:leaf"}),
            vec![
                "query",
                "analyze",
                "src/core.py:leaf",
                "--mode",
                "entrypoints",
            ],
            "entrypoints",
        ),
        (
            json!({"mode": "diff_impact"}),
            vec!["query", "analyze", "--mode", "diff_impact"],
            "diff_impact",
        ),
        (
            json!({"mode": "cochange", "target": "src/core.py"}),
            vec!["query", "analyze", "src/core.py", "--mode", "cochange"],
            "cochange",
        ),
        (
            json!({"mode": "file_domains", "target": "src/core.py"}),
            vec!["query", "analyze", "src/core.py", "--mode", "file_domains"],
            "file_domains",
        ),
        (
            json!({"mode": "worktree_diff"}),
            vec!["query", "analyze", "--mode", "worktree_diff"],
            "worktree_diff",
        ),
    ];
    let mcp_analyze: Vec<(Value, String)> = analyze_cases
        .iter()
        .map(|(mcp_args, _, expected_mode)| {
            let mcp_val = m
                .payload("code_map_analyze", mcp_args.clone())
                .unwrap_or_else(|e| panic!("MCP analyze {expected_mode} failed: {e}"));
            assert_eq!(mcp_val["mode"], *expected_mode);
            let mut md_args = mcp_args.clone();
            md_args["format"] = json!("markdown");
            let md = m
                .text("code_map_analyze", md_args)
                .expect("markdown analyze");
            assert!(md.contains(expected_mode), "{expected_mode}: {md}");
            (mcp_val, md)
        })
        .collect();
    assert!(
        !w.path("var/custom-state.sqlite").exists() && !w.path(".acdd/state.sqlite").exists(),
        "read-only MCP analyze must succeed without creating missing state DB"
    );

    w.write("var/custom-state.sqlite", "not-a-valid-sqlite-database");
    let corrupt_cases = [
        (
            json!({"mode": "diff_impact"}),
            vec!["query", "analyze", "--mode", "diff_impact"],
        ),
        (
            json!({"mode": "cochange", "target": "src/core.py"}),
            vec!["query", "analyze", "src/core.py", "--mode", "cochange"],
        ),
    ];
    for (mcp_args, _) in &corrupt_cases {
        let mcp_err = m
            .text("code_map_analyze", mcp_args.clone())
            .expect_err("corrupt state DB must fail closed over MCP");
        assert!(
            mcp_err.tool_message().is_some(),
            "expected MCP tool error on corrupt state DB: {mcp_err}"
        );
    }

    for (bad_args, expected_err) in [
        (
            json!({"mode": "hotspots", "lint": true}),
            "lint=true cannot be combined with mode='hotspots'",
        ),
        (
            json!({"mode": "hotspots", "to": "src/core.py:leaf"}),
            "'to' is only supported for mode='path'",
        ),
        (
            json!({"mode": "boundary", "base": "HEAD~1"}),
            "'base' is only supported for mode='diff_impact', 'cochange', or 'score'",
        ),
        (
            json!({"mode": "hotspots", "include_cycles": true}),
            "include_cycles=true is only supported for mode='summary'",
        ),
        (
            json!({"mode": "file_domains", "lint": true}),
            "lint=true cannot be combined with mode='file_domains'",
        ),
        (
            json!({"mode": "file_domains", "base": "HEAD~1"}),
            "'base' is only supported for mode='diff_impact', 'cochange', or 'score'",
        ),
        (
            json!({"mode": "worktree_diff", "lint": true}),
            "lint=true cannot be combined with mode='worktree_diff'",
        ),
        (
            json!({"mode": "worktree_diff", "base": "HEAD~1"}),
            "'base' is only supported for mode='diff_impact', 'cochange', or 'score'",
        ),
    ] {
        let err = m
            .text("code_map_analyze", bad_args)
            .expect_err("incompatible analyze args must fail closed");
        assert!(
            err.tool_message()
                .is_some_and(|msg| msg.contains(expected_err)),
            "expected '{expected_err}': {err}"
        );
    }

    m.finish().expect("server must finish successfully");

    // Run CLI parity and negative checks after MCP pass; align adapter_path cleanly via cache.
    w.build_with_adapter(w.db(), Some(&w.path("acdd.yaml")));
    let cli_tests = w
        .query(&["query", "tests", "src/core.py:compute"])
        .expect("cli tests");
    assert_eq!(mcp_tests["nodes"]["total"], cli_tests["nodes"]["total"]);
    assert_eq!(mcp_tests["discovery_method"], cli_tests["discovery_method"]);

    let cli_remove = w
        .query(&["query", "remove", "src/core.py:compute"])
        .expect("cli remove");
    assert_eq!(mcp_remove["safe_to_remove"], cli_remove["safe_to_remove"]);
    assert_eq!(
        mcp_remove["incoming_dependencies"]["total"],
        cli_remove["incoming_dependencies"]["total"]
    );

    for (_, cli_args) in &corrupt_cases {
        let cli_err = w
            .query(cli_args)
            .expect_err("corrupt state DB must fail closed over CLI");
        assert!(
            !cli_err.to_string().contains("custom-state.sqlite-wal"),
            "CLI error must not leak excluded paths: {cli_err}"
        );
    }
    crate::common::remove_file_if_exists(w.path("var/custom-state.sqlite"));

    for ((_, cli_args, expected_mode), (mcp_val, md)) in analyze_cases.iter().zip(mcp_analyze) {
        let cli_val = w
            .query(cli_args)
            .unwrap_or_else(|e| panic!("CLI analyze {expected_mode} failed: {e}"));
        assert_eq!(cli_val["mode"], *expected_mode);
        if *expected_mode == "file_domains" {
            assert_eq!(mcp_val["files"]["items"], cli_val["files"]["items"]);
            assert_eq!(
                mcp_val["summary"], cli_val["summary"],
                "mcp_diag={} cli_diag={}",
                mcp_val["diagnostics"], cli_val["diagnostics"]
            );
        } else if *expected_mode == "worktree_diff" {
            assert_eq!(
                mcp_val["summary"], cli_val["summary"],
                "mcp_diag={} cli_diag={}",
                mcp_val["diagnostics"], cli_val["diagnostics"]
            );
            assert_eq!(mcp_val["worktrees"], cli_val["worktrees"]);
            assert_eq!(mcp_val["read_only"], true);
            assert_eq!(mcp_val["summary"]["active_worktrees"], 0);
        }
        let mcp_json = serde_json::to_string(&mcp_val).unwrap();
        let cli_json = serde_json::to_string(&cli_val).unwrap();
        for excluded in [".env", "custom-state.sqlite-wal"] {
            assert!(
                !md.contains(excluded)
                    && !mcp_json.contains(excluded)
                    && !cli_json.contains(excluded),
                "excluded path '{excluded}' leaked in {expected_mode}: md={md}"
            );
        }
    }
    assert!(
        !w.path("var/custom-state.sqlite").exists() && !w.path(".acdd/state.sqlite").exists(),
        "read-only CLI analyze must succeed without creating missing state DB"
    );
}

#[test]
fn wave4_mcp_swarm_ops_and_blackboard_wait_active_run_contract() {
    let wf = r#"version: 2
inherit: none
agents:
  worker:
    mode: subagent
gates:
  - id: batch
    mode: parallel
    gates:
      - id: g1
        agent: worker
        proof: none
        save: none
      - id: g2
        agent: worker
        proof: none
        save: none
"#;
    let w = Workspace::with_files(&[
        (
            "acdd.yaml",
            "roots: [.]\nmodules: {state: true, blackboard: true}\n",
        ),
        (".acdd/workflows/ops.yaml", wf),
    ]);
    w.seed_git().expect("seed git repo");
    let mut m = McpTestHarness::new(&w).expect("MCP initialize");

    let started = m
        .payload(
            "acdd_state",
            json!({
                "action": "start",
                "goal": "mcp swarm test",
                "workflow": ".acdd/workflows/ops.yaml",
                "in_place": true,
                "format": "json"
            }),
        )
        .expect("acdd_state start");
    let run_id = started["run"]["run_id"]
        .as_str()
        .or_else(|| started["run_id"].as_str())
        .expect("run_id string")
        .to_owned();

    let pulse = m
        .payload(
            "acdd_state",
            json!({
                "action": "swarm_pulse",
                "run": &run_id,
                "container": "batch",
                "format": "json"
            }),
        )
        .expect("acdd_state swarm_pulse");
    assert_eq!(pulse["settled"], false);
    assert_eq!(pulse["ready"], 2);

    let claimed = m
        .payload(
            "acdd_state",
            json!({
                "action": "swarm_claim",
                "run": &run_id,
                "container": "batch",
                "worker_id": "mcp-w1",
                "format": "json"
            }),
        )
        .expect("acdd_state swarm_claim");
    assert_eq!(
        claimed["node_cursor"]["Root"][0], "batch",
        "unexpected cursor: {claimed}"
    );

    let waited = m
        .payload(
            "acdd_state",
            json!({
                "action": "swarm_wait",
                "run": &run_id,
                "container": "batch",
                "timeout_seconds": 1,
                "format": "json"
            }),
        )
        .expect("acdd_state swarm_wait");
    assert_eq!(waited["settled"], false);
    assert_eq!(waited["active"], 1);

    m.payload(
        "acdd_blackboard",
        json!({
            "action": "post",
            "run": &run_id,
            "topic": "notes",
            "author": "mcp-w1",
            "payload": "ping @mcp-w2",
            "format": "json"
        }),
    )
    .expect("acdd_blackboard post");
    let bb_wait = m
        .payload(
            "acdd_blackboard",
            json!({
                "action": "wait",
                "run": &run_id,
                "recipient": "mcp-w2",
                "since_seq": 0,
                "timeout_seconds": 1,
                "format": "json"
            }),
        )
        .expect("acdd_blackboard wait");
    assert_eq!(bb_wait["timed_out"], false);
    assert_eq!(bb_wait["items"].as_array().map(Vec::len), Some(1));
    assert_eq!(bb_wait["items"][0]["payload"], "ping @mcp-w2");

    m.finish().expect("server must finish successfully");
}

#[test]
fn pf007_worktree_diff_conflict_slice_and_readonly_confinement_contract() {
    let run_acdd = |args: &[&str], root: &std::path::Path| {
        let out = crate::cli::run_acdd_with_root("--root", root, args);
        assert!(
            out.status.success(),
            "acdd {args:?} failed in {}: stdout={} stderr={}",
            root.display(),
            String::from_utf8_lossy(&out.stdout),
            String::from_utf8_lossy(&out.stderr)
        );
    };

    // 1. Non-git workspace returns clean empty slice without error or panic.
    let nongit = Workspace::with_files(&[
        ("acdd.yaml", "roots: [src]\nmodules: {code: true}\n"),
        ("src/lib.rs", "pub fn lonely() {}\n"),
    ]);
    run_acdd(&["build"], nongit.root());
    let nongit_val = nongit
        .query(&["query", "analyze", "--mode", "worktree_diff"])
        .expect("non-git worktree_diff should succeed cleanly");
    assert_eq!(nongit_val["mode"], "worktree_diff");
    assert_eq!(nongit_val["read_only"], true);
    assert_eq!(nongit_val["summary"]["active_worktrees"], 0);
    assert_eq!(nongit_val["summary"]["overlapping_files"], 0);

    // 2. Primary repo with two active linked worktrees editing overlapping file & symbol.
    let primary = Workspace::with_files(&[
        (".gitignore", ".acdd/\n.worktrees/\n"),
        (
            "src/lib.rs",
            "pub fn shared() -> i32 { 1 }\npub fn caller() -> i32 { shared() + 1 }\n",
        ),
    ]);
    primary.seed_git().expect("seed git repo");
    run_acdd(&["build"], primary.root());

    let wt_a = primary.path(".worktrees/wt-a");
    let wt_b = primary.path(".worktrees/wt-b");
    for wt in [&wt_a, &wt_b] {
        primary
            .run_git(&["worktree", "add", "--detach", wt.to_str().unwrap()])
            .expect("add linked worktree");
    }
    fs::write(
        wt_a.join("src/lib.rs"),
        "pub fn shared() -> i32 { 10 }\npub fn caller() -> i32 { shared() + 1 }\n",
    )
    .unwrap();
    fs::write(
        wt_b.join("src/lib.rs"),
        "pub fn shared() -> i32 { 20 }\npub fn caller() -> i32 { shared() + 1 }\n",
    )
    .unwrap();
    run_acdd(&["delta", "src/lib.rs"], &wt_a);
    run_acdd(&["delta", "src/lib.rs"], &wt_b);

    // Plant an unowned overlay file (for a deleted worktree) and verify it is ignored and untouched.
    let unowned_overlay = primary.path(".acdd/overlays/deleted-wt-deadbe.sqlite");
    let unowned_bytes = b"not-an-owned-overlay-bytes".to_vec();
    fs::create_dir_all(unowned_overlay.parent().unwrap()).unwrap();
    fs::write(&unowned_overlay, &unowned_bytes).unwrap();

    let mut m = McpTestHarness::new(&primary).expect("MCP initialize");
    let mcp_val = m
        .payload("code_map_analyze", json!({"mode": "worktree_diff"}))
        .expect("MCP worktree_diff");
    let mcp_md = m
        .text(
            "code_map_analyze",
            json!({"mode": "worktree_diff", "format": "markdown"}),
        )
        .expect("MCP worktree_diff markdown");
    let cli_val = primary
        .query(&["query", "analyze", "--mode", "worktree_diff"])
        .expect("CLI worktree_diff");

    assert_eq!(
        mcp_val["summary"], cli_val["summary"],
        "mcp_diag={} cli_diag={}",
        mcp_val["diagnostics"], cli_val["diagnostics"]
    );
    assert_eq!(mcp_val["overlapping_files"], cli_val["overlapping_files"]);
    assert_eq!(
        mcp_val["overlapping_symbols"],
        cli_val["overlapping_symbols"]
    );
    assert_eq!(mcp_val["impacted_callers"], cli_val["impacted_callers"]);
    assert_eq!(mcp_val["read_only"], true);
    assert_eq!(mcp_val["summary"]["active_worktrees"], 2);
    assert_eq!(mcp_val["summary"]["overlays_scanned"], 2);
    assert_eq!(mcp_val["summary"]["stale_overlays"], 0);
    assert_eq!(mcp_val["summary"]["overlapping_files"], 1);
    assert_eq!(mcp_val["overlapping_files"][0]["path"], "src/lib.rs");
    assert_eq!(
        mcp_val["overlapping_files"][0]["worktrees"]
            .as_array()
            .map(Vec::len),
        Some(2)
    );
    assert!(
        mcp_val["overlapping_symbols"]
            .as_array()
            .unwrap()
            .iter()
            .any(|s| s["name"] == "shared" && s["worktrees"].as_array().map(Vec::len) == Some(2)),
        "expected overlapping symbol 'shared': {mcp_val}"
    );
    assert!(
        mcp_val["impacted_callers"]
            .as_array()
            .unwrap()
            .iter()
            .any(|c| c["name"] == "caller"),
        "expected impacted caller 'caller': {mcp_val}"
    );
    assert!(mcp_md.contains("worktree_diff") && mcp_md.contains("Overlapping files"));
    assert_eq!(
        fs::read(&unowned_overlay).unwrap(),
        unowned_bytes,
        "unowned overlay must never be mutated during read-only worktree_diff"
    );

    // 3. Stale overlay anchor drift is reported explicitly without failing or mutating overlays.
    primary.write(
        "src/lib.rs",
        "pub fn shared() -> i32 { 999 }\npub fn caller() -> i32 { shared() + 1 }\n",
    );
    primary.build();
    let stale_val = m
        .payload("code_map_analyze", json!({"mode": "worktree_diff"}))
        .expect("stale overlay worktree_diff must not fail");
    assert_eq!(stale_val["summary"]["stale_overlays"], 2);
    assert!(
        stale_val["diagnostics"]
            .as_array()
            .unwrap()
            .iter()
            .any(|d| d["code"] == "OVERLAY_STALE_ANCHOR"),
        "expected OVERLAY_STALE_ANCHOR diagnostic: {stale_val}"
    );

    // 4. Malformed owned overlays (missing overlay_meta / missing overlay_changed_files)
    // emit OVERLAY_UNREADABLE and keep the query successful and read-only.
    let wt_a_overlay =
        acdd_index::db::facade::overlay::overlay_path_for_worktree(primary.root(), &wt_a)
            .expect("wt_a overlay path");
    for setup_sql in [
        "CREATE TABLE unrelated (k TEXT);",
        "CREATE TABLE overlay_meta (key TEXT PRIMARY KEY, value TEXT NOT NULL); \
         INSERT INTO overlay_meta VALUES ('base_tree_oid', 'deadbeef'), ('schema_version', '20');",
    ] {
        fs::remove_file(&wt_a_overlay).expect("remove previous wt_a overlay");
        let conn = rusqlite::Connection::open(&wt_a_overlay).expect("create malformed overlay");
        conn.execute_batch(setup_sql)
            .expect("seed malformed overlay");
        drop(conn);
        let bad_val = m
            .payload("code_map_analyze", json!({"mode": "worktree_diff"}))
            .expect("malformed owned overlay must not abort worktree_diff");
        assert_eq!(bad_val["summary"]["active_worktrees"], 2);
        assert!(
            bad_val["worktrees"]
                .as_array()
                .unwrap()
                .iter()
                .any(|w| w["overlay_status"] == "unreadable"),
            "expected unreadable worktree for sql='{setup_sql}': {bad_val}"
        );
        assert!(
            bad_val["diagnostics"]
                .as_array()
                .unwrap()
                .iter()
                .any(|d| d["code"] == "OVERLAY_UNREADABLE"),
            "expected OVERLAY_UNREADABLE diagnostic for sql='{setup_sql}': {bad_val}"
        );
    }
    m.finish().expect("server must finish successfully");
}
