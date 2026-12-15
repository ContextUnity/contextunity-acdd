use super::support::{git_cmd, init_git_repo_on_branch};
use crate::common::Workspace;
use acdd_core::ports::is_builtin_mcp_tool;
use serde_json::Value;
use std::fs::OpenOptions;
use std::path::Path;
use std::process::{Command, Output};

fn run_acdd(root: &Path, args: &[&str]) -> Output {
    let mut cmd = Command::new(env!("CARGO_BIN_EXE_acdd"));
    crate::common::isolate_acdd_env(&mut cmd)
        .current_dir(root)
        .args(args)
        .output()
        .expect("run acdd binary")
}

#[test]
fn cli_live_edit_silent_on_clean_bounded_on_trigger_and_resilient_under_locks_and_worktrees() {
    let ws = Workspace::new();
    init_git_repo_on_branch(ws.root(), "main");

    ws.write(
        "acdd.yaml",
        "roots: [.]\nmodules:\n  code: true\n  docs: true\n",
    );
    ws.write(
        ".acdd/lint/rules.yaml",
        r#"rules:
  - id: ARCH-NO-UNWRAP
    kind: ast_pattern
    severity: error
    from:
      paths: ["src/**"]
      languages: ["rust"]
    ast_pattern: "$EXPR.unwrap()"
    message: "Avoid .unwrap() in production code"
"#,
    );
    ws.write(
        "src/lib.rs",
        "pub fn clean_one(x: Option<i32>) -> i32 {\n    let a = x.unwrap_or(0);\n    let b = a + 1;\n    let c = b * 2;\n    let d = c + 3;\n    let e = d - 1;\n    e + 4\n}\n",
    );
    git_cmd(ws.root(), &["add", "."]);
    git_cmd(ws.root(), &["commit", "-m", "init clean"]);

    let build = run_acdd(ws.root(), &["build"]);
    assert!(
        build.status.success(),
        "build failed: {}",
        String::from_utf8_lossy(&build.stderr)
    );

    // 1. Clean file -> exit 0, ZERO stdout bytes.
    let clean = run_acdd(ws.root(), &["lint", "--live-edit", "src/lib.rs"]);
    assert!(
        clean.status.success(),
        "clean live-edit failed: {}",
        String::from_utf8_lossy(&clean.stderr)
    );
    assert!(
        clean.stdout.is_empty(),
        "expected 0 stdout bytes on clean, got: {}",
        String::from_utf8_lossy(&clean.stdout)
    );

    // 2. Missing / deleted / unindexed path -> exit 0, ZERO stdout bytes.
    let missing = run_acdd(ws.root(), &["lint", "--live-edit", "src/nonexistent.rs"]);
    assert!(missing.status.success());
    assert!(missing.stdout.is_empty());

    // 3. Triggered finding -> exit 0, <= 6 priority lines in stdout, valid JSON under --format json.
    ws.write(
        "src/lib.rs",
        "pub fn dirty_one(x: Option<i32>) -> i32 {\n    x.unwrap()\n}\n",
    );
    let triggered = run_acdd(ws.root(), &["lint", "--live-edit", "src/lib.rs"]);
    assert!(
        triggered.status.success(),
        "triggered live-edit must exit 0: {}",
        String::from_utf8_lossy(&triggered.stderr)
    );
    let stdout = String::from_utf8_lossy(&triggered.stdout);
    let lines: Vec<&str> = stdout.lines().filter(|l| !l.trim().is_empty()).collect();
    assert!(!lines.is_empty(), "expected advisory lines, got empty");
    assert!(lines.len() <= 6, "expected <= 6 lines, got: {lines:?}");
    assert!(
        stdout.contains("ARCH-NO-UNWRAP") || stdout.contains("unwrap"),
        "expected rule diagnostic in: {stdout}"
    );

    let json_out = run_acdd(
        ws.root(),
        &["--format", "json", "lint", "--live-edit", "src/lib.rs"],
    );
    assert!(json_out.status.success());
    let parsed: Value = serde_json::from_slice(&json_out.stdout).expect("valid JSON report");
    assert_eq!(parsed["checked_paths"], serde_json::json!(["src/lib.rs"]));
    assert!(!parsed["findings"].as_array().unwrap().is_empty());

    // 4. Exclusive lock held on .acdd/code-map.sqlite.lock -> non-blocking RAM-only fallback, exit 0.
    let lock_file = OpenOptions::new()
        .read(true)
        .write(true)
        .create(true)
        .truncate(false)
        .open(ws.path(".acdd/code-map.sqlite.lock"))
        .expect("open lock file");
    lock_file.try_lock().expect("acquire exclusive lock");
    let locked_run = run_acdd(ws.root(), &["lint", "--live-edit", "src/lib.rs"]);
    assert!(
        locked_run.status.success(),
        "locked live-edit must not block or fail: {}",
        String::from_utf8_lossy(&locked_run.stderr)
    );
    assert!(
        !String::from_utf8_lossy(&locked_run.stdout)
            .trim()
            .is_empty(),
        "RAM-only fallback should still surface AST rule findings"
    );

    // Also test CLI read --mode delta while lock is held -> bypasses open_locked cleanly.
    let delta_run = run_acdd(
        ws.root(),
        &[
            "read",
            "src/lib.rs",
            "--mode",
            "delta",
            "--baseline",
            "HEAD",
        ],
    );
    assert!(
        delta_run.status.success(),
        "delta read under exclusive lock failed: {}",
        String::from_utf8_lossy(&delta_run.stderr)
    );
    let delta_stdout = String::from_utf8_lossy(&delta_run.stdout);
    assert!(
        delta_stdout.contains("dirty_one") || delta_stdout.contains("diff"),
        "expected delta output, got: {delta_stdout}"
    );
    drop(lock_file);

    // 5. Cold worktree without .acdd/code-map.sqlite -> primary-root fallback detects clone.
    let wt_dir = ws.path(".worktrees/wt-cold");
    std::fs::create_dir_all(wt_dir.parent().unwrap()).unwrap();
    git_cmd(
        ws.root(),
        &["worktree", "add", "-b", "wt-cold", wt_dir.to_str().unwrap()],
    );
    assert!(!wt_dir.join(".acdd/code-map.sqlite").exists());
    std::fs::write(
        wt_dir.join("src/dup.rs"),
        "pub fn clean_two(y: Option<i32>) -> i32 {\n    let a = y.unwrap_or(0);\n    let b = a + 1;\n    let c = b * 2;\n    let d = c + 3;\n    let e = d - 1;\n    e + 4\n}\n",
    )
    .unwrap();
    let wt_out = run_acdd(&wt_dir, &["lint", "--live-edit", "src/dup.rs"]);
    assert!(
        wt_out.status.success(),
        "cold worktree live-edit failed: {}",
        String::from_utf8_lossy(&wt_out.stderr)
    );
    let wt_stdout = String::from_utf8_lossy(&wt_out.stdout);
    assert!(
        wt_stdout.contains("clean_one")
            || wt_stdout.contains("duplicate")
            || wt_stdout.contains("reuse"),
        "expected primary-root fallback duplicate/reuse finding in cold worktree, got: {wt_stdout}"
    );
}

#[test]
fn cli_federated_search_renders_bucket_only_markdown_and_json() {
    let ws = Workspace::new();
    ws.write(
        "acdd.yaml",
        "roots: [.]\nmodules:\n  code: true\n  docs: true\ndocs:\n  - docs/\n",
    );
    ws.write(
        ".acdd/lint/rules.yaml",
        r#"rules:
  - id: ARCH-BUCKET-ONLY
    kind: ast_pattern
    severity: warn
    from:
      paths: ["src/**"]
      languages: ["rust"]
    ast_pattern: "forbidden_call()"
    message: "Unique bucket rule diagnostic"
"#,
    );
    ws.write("src/lib.rs", "pub fn alpha_symbol() -> i32 { 1 }\n");
    ws.write("docs/guide.md", "# Guide\n\nbucket_doc_token_xyz\n");

    let build = run_acdd(ws.root(), &["build"]);
    assert!(build.status.success());

    // Bucket-only rules query in Markdown and JSON with zero code symbol matches.
    let rules_md = run_acdd(
        ws.root(),
        &["search", "ARCH-BUCKET-ONLY", "--scope", "rules"],
    );
    assert!(
        rules_md.status.success(),
        "search rules failed: {}",
        String::from_utf8_lossy(&rules_md.stderr)
    );
    let rules_md_str = String::from_utf8_lossy(&rules_md.stdout);
    assert!(rules_md_str.contains("ARCH-BUCKET-ONLY"));

    let rules_json = run_acdd(
        ws.root(),
        &[
            "--format",
            "json",
            "search",
            "ARCH-BUCKET-ONLY",
            "--scope",
            "all",
        ],
    );
    assert!(rules_json.status.success());
    let val: Value = serde_json::from_slice(&rules_json.stdout).expect("valid JSON");
    assert_eq!(
        val["nodes"]["items"].as_array().map(Vec::len).unwrap_or(0),
        0,
        "expected zero code symbol hits for bucket-only rule query"
    );
    assert!(
        !val["rules"]["items"].as_array().unwrap().is_empty(),
        "expected rules bucket hit"
    );

    // Docs bucket query.
    let docs_json = run_acdd(
        ws.root(),
        &[
            "--format",
            "json",
            "search",
            "bucket_doc_token_xyz",
            "--scope",
            "docs",
        ],
    );
    assert!(docs_json.status.success());
    let docs_val: Value = serde_json::from_slice(&docs_json.stdout).expect("valid docs JSON");
    let docs_items = docs_val["docs"]["items"]
        .as_array()
        .or_else(|| docs_val["docs"].as_array())
        .expect("docs items array");
    assert!(!docs_items.is_empty(), "expected docs bucket hit");
}

/// Fixture CLI runs ignore a conflicting parent `ACDD_WORKSPACE_ROOT` / `ACDD_WORKTREE` / `ACDD_RUN`
/// (tests launched inside a run worktree) and still target their own fixture workspace.
#[test]
fn cli_fixture_runs_target_their_fixture_under_conflicting_parent_acdd_env() {
    let outer = Workspace::new();
    outer.write("acdd.yaml", "roots: [.]\nmodules:\n  code: true\n");
    let mut child = Command::new(std::env::current_exe().expect("test binary path"));
    child
        .args([
            "acdd::live_edit_cli_and_context::cli_federated_search_renders_bucket_only_markdown_and_json",
            "--exact",
        ])
        .env("ACDD_WORKSPACE_ROOT", outer.root())
        .env("ACDD_WORKTREE", outer.root())
        .env("ACDD_RUN", "outer-run");
    let out = child
        .output()
        .expect("run fixture test under conflicting env");
    let stdout = String::from_utf8_lossy(&out.stdout);
    assert!(
        out.status.success() && stdout.contains("1 passed"),
        "fixture CLI followed the parent ACDD_* env: {stdout}\n{}",
        String::from_utf8_lossy(&out.stderr)
    );
}

#[test]
fn opt_in_code_edit_pulse_surfaces_memory_overlap_omits_when_clean_and_preserves_mcp_cap() {
    let ws = Workspace::new();
    init_git_repo_on_branch(ws.root(), "main");

    ws.write(
        "acdd.yaml",
        r#"roots: [.]
modules:
  code: true
  docs: true
  state: true
specs:
  memories:
    path: docs/memories/*.md
    base: memory
  milestones:
    path: docs/milestones/*.md
    base: contract
"#,
    );
    ws.write(
        ".acdd/workflows/opt_in.yaml",
        r#"version: 2
inherit: none
save: none
commands:
  build_check:
    command: "true"
agents:
  builder:
    mode: subagent
gates:
  - id: tasks
    swarm:
      over: spec.tasks
      gates:
        - id: build
          agent: builder
          proof: command
          command: build_check
          context: [code.edit_pulse]
"#,
    );
    ws.write(
        "docs/memories/MEM-1.md",
        r#"---
id: MEM-1
title: Owned memory
spec: memories
status: active
---

## Memories

### rule: owned-rule
```yaml
scope:
  - src/owned.rs
statement: "Keep owned.rs pure"
status: active
evidence:
  - M1
```
"#,
    );
    ws.write("src/clean.rs", "pub fn clean() -> i32 { 1 }\n");
    ws.write("src/owned.rs", "pub fn owned() -> i32 { 2 }\n");
    ws.write(
        "docs/milestones/M1.md",
        r#"---
id: M1
title: Milestone One
spec: contract
status: planned
---

## Tasks

### task: clean-task
```yaml
task_ref: clean-task
target: "Clean task"
scope:
  - src/clean.rs
status: planned
```

### task: owned-task
```yaml
task_ref: owned-task
target: "Owned task"
scope:
  - src/owned.rs
status: planned
```
"#,
    );
    git_cmd(ws.root(), &["add", "."]);
    git_cmd(ws.root(), &["commit", "-m", "init"]);

    // 1. Start run with opt-in workflow.
    let start = run_acdd(
        ws.root(),
        &[
            "start",
            "--workflow",
            ".acdd/workflows/opt_in.yaml",
            "docs/milestones/M1.md",
        ],
    );
    assert!(
        start.status.success(),
        "start failed: {}",
        String::from_utf8_lossy(&start.stderr)
    );

    // 2. Claim clean-task -> code.edit_pulse omitted with zero tokens when clean.
    let claim_clean = run_acdd(
        ws.root(),
        &[
            "--format",
            "json",
            "claim",
            "clean-task.build",
            "--worker",
            "w1",
        ],
    );
    assert!(
        claim_clean.status.success(),
        "claim clean-task failed: {}",
        String::from_utf8_lossy(&claim_clean.stderr)
    );
    let clean_val: Value = serde_json::from_slice(&claim_clean.stdout).expect("valid JSON");
    assert!(
        clean_val["Claim"]["context_lenses"]
            .get("code.edit_pulse")
            .is_none(),
        "expected code.edit_pulse omitted when clean, got: {}",
        clean_val["Claim"]["context_lenses"]
    );

    // 3. Claim owned-task -> code.edit_pulse surfaces memory_overlap via bridge_common.
    let claim_owned = run_acdd(
        ws.root(),
        &[
            "--format",
            "json",
            "claim",
            "owned-task.build",
            "--worker",
            "w1",
        ],
    );
    assert!(
        claim_owned.status.success(),
        "claim owned-task failed: {}",
        String::from_utf8_lossy(&claim_owned.stderr)
    );
    let owned_val: Value = serde_json::from_slice(&claim_owned.stdout).expect("valid JSON");
    let pulse = &owned_val["Claim"]["context_lenses"]["code.edit_pulse"];
    let items = pulse["items"]
        .as_array()
        .unwrap_or_else(|| panic!("expected edit_pulse items, got owned_val={owned_val}"));
    assert!(
        items
            .iter()
            .any(|i| i["kind"] == "memory_overlap" && i["ref"] == "owned-rule"),
        "expected memory_overlap for owned-rule, got: {pulse}"
    );

    // 4. Built-in MCP tool cap invariance (17 built-in tools after Wave 2 consolidation).
    let builtin_candidates = [
        "acdd_read",
        "acdd_search",
        "acdd_state",
        "acdd_claim",
        "acdd_verify",
        "acdd_submit",
        "acdd_blackboard",
        "acdd_guide",
        "code_map_overview",
        "code_map_inspect",
        "code_map_explain",
        "code_map_impact",
        "code_map_analyze",
        "code_map_query",
        "code_map_lint",
        "ast_grep_search",
        "get_doc",
    ];
    let count = builtin_candidates
        .iter()
        .filter(|name| is_builtin_mcp_tool(name))
        .count();
    assert_eq!(count, 17, "expected 17 built-in MCP tools");
    assert!(!is_builtin_mcp_tool("code_map_search"));
    assert!(!is_builtin_mcp_tool("search_docs"));
}
