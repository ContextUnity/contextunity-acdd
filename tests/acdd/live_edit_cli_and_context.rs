use super::support::{git_cmd, init_git_repo_on_branch};
use crate::common::Workspace;
use acdd_core::ports::is_builtin_mcp_tool;
use serde_json::Value;
use std::fs::OpenOptions;
use std::path::Path;
use std::process::{Command, Output};

fn run_acdd(root: &Path, args: &[&str]) -> Output {
    crate::common::cli::run_acdd_with_root("--root", root, args)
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

    // 3b. Without paths, the PostToolUse envelope on stdin names the edit targets; others stay silent. With
    // `--harness`, the advisory comes back in that harness's native response (pointer, expected prefix).
    let envelope = |tool: &str, path: String| {
        format!(
            r#"{{"hook_event_name":"PostToolUse","tool_name":"{tool}","tool_input":{{"file_path":"{path}"}}}}"#
        )
    };
    let absolute = ws.root().join("src/lib.rs").display().to_string();
    // Each harness's native post-tool envelope: Codex `apply_patch` body, Cursor `postToolUse`, Gemini
    // `AfterTool`, Antigravity `toolCall`.
    let patch = "*** Begin Patch\n*** Update File: src/lib.rs\n@@\n-a\n+b\n*** End Patch";
    let codex = serde_json::json!({"hook_event_name": "PostToolUse", "tool_name": "apply_patch",
        "tool_input": {"command": patch}})
    .to_string();
    let cursor = r#"{"hook_event_name":"postToolUse","tool_name":"Write","tool_input":{"file_path":"src/lib.rs"}}"#;
    let gemini = r#"{"hook_event_name":"AfterTool","tool_name":"write_file","tool_input":{"file_path":"src/lib.rs"}}"#;
    let native = r#"{"hookEventName":"PostToolUse","result":"done","toolCall":{"name":"edit_file","args":{"Path":"src/lib.rs"}}}"#;
    let edit = envelope("Edit", "src/lib.rs".into());
    let off = [("ACDD_HOOKS", "off")];
    let any = Some(("", ""));
    type Stdin<'a> = (
        String,
        &'a [&'a str],
        &'a [(&'a str, &'a str)],
        Option<(&'a str, &'a str)>,
    );
    let rows: [Stdin; 12] = [
        (edit.clone(), &[], &[], any),
        (envelope("Write", absolute), &[], &[], any),
        (envelope("Read", "src/lib.rs".into()), &[], &[], None),
        (envelope("Edit", "/elsewhere/lib.rs".into()), &[], &[], None),
        (String::new(), &[], &[], None),
        (edit.clone(), &[], &off, None),
        (
            edit.clone(),
            &["--harness", "claude"],
            &[],
            Some(("/hookSpecificOutput/additionalContext", "")),
        ),
        (
            codex,
            &["--harness", "codex"],
            &[],
            Some(("/hookSpecificOutput/additionalContext", "")),
        ),
        (
            cursor.to_owned(),
            &["--harness", "cursor"],
            &[],
            Some(("/additional_context", "")),
        ),
        (
            gemini.to_owned(),
            &["--harness", "gemini"],
            &[],
            Some(("/hookSpecificOutput/additionalContext", "")),
        ),
        (
            native.to_owned(),
            &["--harness", "antigravity"],
            &[],
            Some(("/overwriteResult", "done\n")),
        ),
        (
            envelope("Read", "src/lib.rs".into()),
            &["--harness", "claude"],
            &[],
            None,
        ),
    ];
    let live_edit = |ws: &Workspace, stdin: &str, extra: &[&str], env: &[(&str, &str)]| {
        let out = run_stdin(
            ws.root(),
            env,
            &[&["lint", "--live-edit"][..], extra].concat(),
            stdin,
        );
        assert!(
            out.status.success(),
            "{stdin}: {}",
            String::from_utf8_lossy(&out.stderr)
        );
        out.stdout
    };
    for (stdin, extra, env, expected) in rows {
        let stdout = live_edit(&ws, &stdin, extra, env);
        assert_eq!(!stdout.is_empty(), expected.is_some(), "{stdin} {extra:?}");
        if let Some((pointer, prefix)) = expected.filter(|(pointer, _)| !pointer.is_empty()) {
            let reply: Value = serde_json::from_slice(&stdout).expect("native JSON response");
            let text = reply
                .pointer(pointer)
                .and_then(Value::as_str)
                .unwrap_or_default();
            assert!(
                text.starts_with(prefix) && text.contains("unwrap"),
                "{extra:?}: {reply}"
            );
            // Nested responses always carry the exact native event discriminator they answer.
            if pointer.starts_with("/hookSpecificOutput/") {
                let event = if extra == ["--harness", "gemini"] {
                    "AfterTool"
                } else {
                    "PostToolUse"
                };
                assert_eq!(
                    reply.pointer("/hookSpecificOutput/hookEventName"),
                    Some(&Value::from(event)),
                    "{extra:?}: {reply}"
                );
            }
        }
    }
    // `hooks.enabled: false` silences the same dirty edit.
    let config = std::fs::read_to_string(ws.root().join("acdd.yaml")).unwrap();
    ws.write(
        "acdd.yaml",
        &format!("{config}\nhooks:\n  enabled: false\n"),
    );
    assert!(live_edit(&ws, &edit, &["--harness", "claude"], &[]).is_empty());
    ws.write("acdd.yaml", &config);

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
          context: [lint.edit_pulse]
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

    // 2. Claim clean-task -> lint.edit_pulse omitted with zero tokens when clean.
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
            .get("lint.edit_pulse")
            .is_none(),
        "expected lint.edit_pulse omitted when clean, got: {}",
        clean_val["Claim"]["context_lenses"]
    );

    // 3. Claim owned-task -> lint.edit_pulse surfaces memory_overlap via bridge_common.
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
    let pulse = &owned_val["Claim"]["context_lenses"]["lint.edit_pulse"];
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

fn run_hook(root: &Path, env: &[(&str, &str)], args: &[&str], envelope: &str) -> Output {
    run_stdin(
        root,
        env,
        &[&["hook", "pre-tool"][..], args].concat(),
        envelope,
    )
}

/// Runs `acdd --root <root> <args>` with `envelope` piped to stdin and the ambient ACDD environment removed.
fn run_stdin(root: &Path, env: &[(&str, &str)], args: &[&str], envelope: &str) -> Output {
    use std::io::Write;
    use std::process::Stdio;
    let mut command = Command::new(env!("CARGO_BIN_EXE_acdd"));
    command
        .arg("--root")
        .arg(root)
        .args(args)
        .envs(env.iter().copied())
        .env_remove("ACDD_RUN")
        .env_remove("ACDD_DB")
        .env_remove("ACDD_STATE_DB")
        .env_remove("ACDD_WORKTREE")
        .env_remove("ACDD_WORKSPACE_ROOT")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    let mut child = command.spawn().expect("spawn acdd hook");
    child
        .stdin
        .take()
        .expect("piped stdin")
        .write_all(envelope.as_bytes())
        .expect("write envelope");
    child.wait_with_output().expect("hook output")
}

fn hook_tool(name: &str, input: &str) -> String {
    format!(r#"{{"tool_name":"{name}","tool_input":{input}}}"#)
}

/// Every plain file directly under `.acdd/` (index, state, WAL/SHM/journal sidecars): name, length, and content digest.
fn acdd_dir_bytes(root: &Path) -> std::collections::BTreeMap<String, (usize, u64)> {
    std::fs::read_dir(root.join(".acdd"))
        .into_iter()
        .flatten()
        .flatten()
        .filter(|entry| entry.path().is_file())
        .map(|entry| {
            let bytes = std::fs::read(entry.path()).expect("acdd file");
            let digest = std::hash::BuildHasher::hash_one(
                &std::hash::BuildHasherDefault::<std::hash::DefaultHasher>::default(),
                &bytes,
            );
            (
                entry.file_name().to_string_lossy().into_owned(),
                (bytes.len(), digest),
            )
        })
        .collect()
}

/// Runs every `(args, envelope, expected)` row: `Some(text)` must be a verdict containing `text` (denied unless
/// `advisory`), `None` must be silent.
fn assert_hook_rows(root: &Path, rows: &[(&[&str], String, Option<&str>)]) {
    for (args, envelope, expected) in rows {
        let out = run_hook(root, &[], args, envelope);
        let stdout = String::from_utf8_lossy(&out.stdout);
        assert!(
            out.status.success(),
            "{envelope}: {}",
            String::from_utf8_lossy(&out.stderr)
        );
        match expected {
            Some(text) => assert!(stdout.contains(text), "{args:?} {envelope}: {stdout}"),
            None => assert!(stdout.is_empty(), "{args:?} {envelope}: {stdout}"),
        }
    }
}

#[test]
fn cli_pre_tool_hook_decision_matrix_is_silent_when_off_and_never_writes_state() {
    let ws = Workspace::new();
    init_git_repo_on_branch(ws.root(), "main");
    ws.write(
        "acdd.yaml",
        "roots: [.]\nmodules:\n  code: true\n  docs: true\n  state: true\n",
    );
    ws.write(
        ".acdd/workflows/default.yaml",
        "version: 2\nprotected_paths:\n  - Cargo.toml\n  - .acdd/workflows/**\nagents:\n  builder:\n    mode: subagent\ncommands:\n  build_check: \"cargo check --lib\"\ngates:\n  - id: tasks\n    swarm:\n      over: spec.tasks\n      gates:\n        - id: build\n          agent: builder\n          save: snapshot\n          command: build_check\n",
    );
    ws.write(
        "Cargo.toml",
        "[package]\nname = \"p\"\nversion = \"0.1.0\"\n",
    );
    let body: String = (0..160)
        .map(|i| format!("pub fn f{i}() -> i32 {{ {i} }}\n"))
        .collect();
    ws.write("src/big.rs", &body);
    ws.write("src/small.rs", "pub fn small_symbol() -> i32 { 1 }\n");
    ws.write("src/scoped.rs", "pub fn scoped_symbol() -> i32 { 3 }\n");
    ws.write(
        "src/other.rs",
        "pub fn other_symbol() -> i32 { crate::scoped::scoped_symbol() }\n",
    );
    ws.write("src/stale.rs", &body);
    // A same-named symbol outside `src` and an option-shaped directory for the emitted-command rows.
    ws.write("lib/dup.rs", "pub fn small_symbol() -> i32 { 2 }\n");
    ws.write("-d/dash.rs", "pub fn dash_symbol() -> i32 { 4 }\n");
    git_cmd(ws.root(), &["add", "."]);
    git_cmd(ws.root(), &["commit", "-m", "fixture"]);
    assert!(run_acdd(ws.root(), &["build"]).status.success());
    let root = ws.root().canonicalize().expect("root");
    let root_str = root.display().to_string();
    let db = ws.root().join(".acdd/code-map.sqlite");
    let before = std::fs::read(&db).expect("index db");

    let big = hook_tool("Read", r#"{"file_path":"src/big.rs"}"#);
    let cwd_grep = format!(
        r#"{{"hook_event_name":"PreToolUse","tool_name":"Grep","cwd":"{root_str}/src","tool_input":{{"pattern":"small_symbol","path":"."}}}}"#
    );
    let rows: Vec<(&[&str], String, Option<&str>)> = vec![
        (&[], hook_tool("Grep", r#"{"pattern":"small_symbol","path":"src"}"#), Some("acdd query inspect --path=src small_symbol")),
        (&[], hook_tool("Grep", r#"{"pattern":"nothing here"}"#), Some("acdd search 'nothing here'`")),
        (&[], hook_tool("Glob", r#"{"pattern":"**/*.rs"}"#), Some("acdd search '**/*.rs'")),
        (&[], big.clone(), Some("acdd read --mode outline src/big.rs")),
        (&[], hook_tool("mcp__lean-ctx__ctx_read", r#"{"path":"src/big.rs"}"#), Some("--mode outline")),
        (&[], hook_tool("mcp__lean-ctx__ctx_read", r#"{"path":"src/small.rs"}"#), Some("acdd read --mode outline src/small.rs")),
        (&[], hook_tool("ctx_tree", r#"{"path":"src"}"#), Some("acdd query overview")),
        (&[], hook_tool("ctx_tree", r#"{"path":"."}"#), Some("Run `acdd query overview` instead")),
        (&[], hook_tool("Bash", r#"{"command":"rg foo src/ | head"}"#), Some("acdd search --path=src foo")),
        (&[], hook_tool("Bash", r#"{"command":"cat src/big.rs > /tmp/acdd-hook-out"}"#), Some("acdd read --mode outline src/big.rs")),
        (&[], hook_tool("Bash", r#"{"command":"true && rg foo src"}"#), Some("acdd search --path=src foo")),
        (&[], hook_tool("Bash", r#"{"command":"echo hi\nrg -g '*.rs' foo src"}"#), Some("acdd search --path=src foo")),
        (&[], hook_tool("ctx_shell", r#"{"command":"acdd lint --severity error"}"#), Some("Run `acdd lint --severity error` directly in Bash instead of through `ctx_shell`")),
        (&[], cwd_grep, Some("acdd query inspect --path=src small_symbol")),
        (&["--harness", "gemini"], r#"{"hook_event_name":"BeforeTool","tool_name":"mcp_lean-ctx_ctx_read","tool_input":{"file_path":"src/big.rs"}}"#.to_owned(), Some(r#""decision":"deny""#)),
        (&["--harness", "cursor"], format!(r#"{{"hook_event_name":"beforeReadFile","file_path":"{root_str}/src/big.rs"}}"#), Some(r#""permission":"deny""#)),
        (&["--harness", "cursor"], r#"{"hook_event_name":"beforeShellExecution","command":"rg foo src"}"#.to_owned(), Some(r#""permission":"deny""#)),
        (&["--harness", "claude"], r#"{"hook_event_name":"PreToolUse","tool_name":"Read","tool_input":{"file_path":"src/big.rs"}}"#.to_owned(), Some(r#""permissionDecision":"deny""#)),
        (&["--harness", "claude"], r#"{"hook_event_name":"PostToolUse","tool_name":"Read","tool_input":{"file_path":"src/big.rs"}}"#.to_owned(), None),
        (&[], r#"{"hook_event_name":"PostToolUse","tool_name":"Read","tool_input":{"file_path":"src/big.rs"}}"#.to_owned(), None),
        (&["--harness", "antigravity"], r#"{"hookEventName":"PreToolUse","toolCall":{"name":"read_file","args":{"Path":"src/big.rs"}}}"#.to_owned(), Some(r#""decision":"deny""#)),
        (&[], hook_tool("Grep", r#"{"pattern":"-x","path":"src"}"#), Some("acdd search --path=src -- -x")),
        (&[], hook_tool("Grep", r#"{"pattern":"needle","path":"-d"}"#), Some("acdd search --path=-d needle")),
        (&[], hook_tool("Bash", r#"{"command":"grep \"123\"< /tmp/in src"}"#), Some("acdd search --path=src 123")),
        (&[], hook_tool("Grep", r#"{"pattern":"","path":"src"}"#), None),
        (&[], hook_tool("custom_grep", r#"{"pattern":"foo","path":"src"}"#), None),
        (&[], hook_tool("Grep", "{}"), None),
        (&[], hook_tool("Grep", r#"{"pattern":"foo","path":7}"#), None),
        (&[], r#"{"toolName":"ctx_read","toolInput":{"path":"src/big.rs"}}"#.to_owned(), Some(r#""decision":"deny""#)),
        (&["--harness", "claude", "--mode", "advisory"], r#"{"hook_event_name":"PreToolUse","tool_name":"Read","tool_input":{"file_path":"src/big.rs"}}"#.to_owned(), Some(r#""additionalContext":"Run `acdd read --mode outline src/big.rs"#)),
        (&["--harness", "codex", "--mode", "advisory"], r#"{"hook_event_name":"PreToolUse","tool_name":"Read","tool_input":{"file_path":"src/big.rs"}}"#.to_owned(), Some(r#""additionalContext":"Run `acdd read --mode outline src/big.rs"#)),
        (&["--harness", "cursor", "--mode", "advisory"], r#"{"hook_event_name":"beforeReadFile","file_path":"src/big.rs"}"#.to_owned(), Some(r#""permission":"allow""#)),
        (&["--harness", "gemini", "--mode", "advisory"], r#"{"hook_event_name":"BeforeTool","tool_name":"read_file","tool_input":{"file_path":"src/big.rs"}}"#.to_owned(), Some(r#"{"systemMessage":"Run `acdd read"#)),
        (&["--harness", "claude"], hook_tool("Grep", "null"), None),
        (&[], hook_tool("Read", r#"{"file_path":"src/big.rs","limit":50}"#), None),
        (&[], hook_tool("Read", r#"{"file_path":"src/small.rs"}"#), None),
        (&[], hook_tool("Grep", r"null"), None),
        (&[], hook_tool("Bash", r#"{"command":"git grep foo src"}"#), None),
        (&[], hook_tool("Bash", r#"{"command":"cargo test | rg foo"}"#), None),
        (&[], hook_tool("Bash", r#"{"command":"cat /tmp/x"}"#), None),
        (&[], hook_tool("Bash", r#"{"command":"cat .acdd/tmp/x"}"#), None),
        (&[], hook_tool("Read", r#"{"file_path":"../outside.rs"}"#), None),
        // SecurityFence: always blocks (`deny`) even under `--mode advisory` and for paths outside the repo.
        (&["--mode", "advisory"], hook_tool("Bash", r#"{"command":"gopass ls"}"#), Some(r#""permissionDecision":"deny""#)),
        (&["--mode", "advisory"], hook_tool("ctx_shell", r#"{"command":"gopass show prod/api"}"#), Some(r#""permissionDecision":"deny""#)),
        (&["--mode", "advisory"], hook_tool("ctx_read", r#"{"path":"~/.local/share/gopass/stores/root/a.gpg"}"#), Some(r#""permissionDecision":"deny""#)),
        (&["--mode", "advisory"], hook_tool("read_file", r#"{"Path":"/home/u/.gnupg/secring.gpg"}"#), Some(r#""permissionDecision":"deny""#)),
        (&[], hook_tool("Edit", r#"{"file_path":"src/big.rs"}"#), None),
        (&[], hook_tool("UnknownTool", r#"{"path":"src"}"#), None),
        (&[], "not json".to_owned(), None),
    ];
    assert_hook_rows(ws.root(), &rows);
    // Emitted suggestions execute as rendered: option-terminated, path-scoped exact symbol, dash-led path.
    for args in [
        &["search", "--path=src", "--", "-x"][..],
        &["query", "inspect", "--path=src", "small_symbol"],
        &["search", "--path=-d", "dash_symbol"],
    ] {
        let out = run_acdd(ws.root(), args);
        assert!(
            out.status.success(),
            "{args:?}: {}",
            String::from_utf8_lossy(&out.stderr)
        );
    }
    // A stale indexed path replaced by a symlink leaving the checkout is never evaluated.
    std::fs::remove_file(ws.root().join("src/stale.rs")).expect("remove stale");
    std::os::unix::fs::symlink("/etc/hostname", ws.root().join("src/stale.rs")).expect("symlink");
    assert_hook_rows(
        ws.root(),
        &[
            (
                &[],
                hook_tool("mcp__lean-ctx__ctx_read", r#"{"path":"src/stale.rs"}"#),
                None,
            ),
            (
                &[],
                hook_tool("Read", r#"{"file_path":"src/big.rs"}"#),
                Some("acdd read"),
            ),
        ],
    );
    let mcp = run_hook(ws.root(), &[], &["--surface", "mcp"], &big);
    assert!(String::from_utf8_lossy(&mcp.stdout).contains("acdd_read(path=\\\"src/big.rs\\\""));
    let advisory = run_hook(ws.root(), &[], &["--mode", "advisory"], &big);
    let advisory = String::from_utf8_lossy(&advisory.stdout);
    assert!(
        advisory.contains("additionalContext") && !advisory.contains("\"deny\""),
        "{advisory}"
    );
    assert_eq!(
        std::fs::read(&db).expect("index db"),
        before,
        "hook must not write the index"
    );

    // Active claim: out-of-scope and protected writes block with `extend-scope`, an in-scope write allows,
    // scratch paths and `scope_guard: false` stay silent, and no hook row changes index, state, or sidecars.
    assert!(run_acdd(
        ws.root(),
        &[
            "start",
            "--goal",
            "hook",
            "--in-place",
            "--scope",
            "src/scoped.rs",
            "--scope",
            "src/small.rs"
        ]
    )
    .status
    .success());
    let claim = run_acdd(ws.root(), &["claim", "--worker", "w1"]);
    assert!(
        claim.status.success(),
        "{}",
        String::from_utf8_lossy(&claim.stderr)
    );
    // A current-checkout ignore change exempts reads and unprotected writes; a protected ignored write still blocks.
    ws.write(".gitignore", "gen/\nsrc/big.rs\nlib/\n");
    let guarded = acdd_dir_bytes(ws.root());
    let other = hook_tool("Edit", r#"{"file_path":"src/other.rs"}"#);
    let patch = r#"{"hook_event_name":"PreToolUse","tool_name":"apply_patch","tool_input":{"command":"*** Begin Patch\n*** Update File: src/other.rs\n@@\n-a\n+b\n*** End Patch"}}"#;
    let multi = r#"{"hook_event_name":"PreToolUse","tool_name":"apply_patch","tool_input":{"command":"*** Begin Patch\n*** Update File: gen/out.rs\n*** Update File: src/scoped.rs\n*** Update File: src/small.rs\n*** Add File: .acdd/tmp/n.txt\n*** End Patch"}}"#;
    assert_hook_rows(
        ws.root(),
        &[
            (&[], other.clone(), Some("`src/other.rs` is outside the scope of claim `goal.build` or protected. Run `acdd extend-scope goal.build --path=src/other.rs")),
            (&[], hook_tool("Write", r#"{"file_path":"Cargo.toml"}"#), Some("`Cargo.toml` is outside the scope")),
            (&[], hook_tool("Write", r#"{"file_path":".acdd/workflows/x.yaml"}"#), Some("`.acdd/workflows/x.yaml` is outside the scope")),
            (&["--harness", "codex"], patch.to_owned(), Some(r#""permissionDecision":"deny""#)),
            (&[], hook_tool("Edit", r#"{"file_path":"src/scoped.rs"}"#), Some("pre_edit_shield for `src/scoped.rs`")),
            (&[], hook_tool("Write", r#"{"file_path":".acdd/tmp/scratch.txt"}"#), None),
            (&[], hook_tool("Write", r#"{"file_path":"gen/out.rs"}"#), None),
            (&[], hook_tool("Read", r#"{"file_path":"src/big.rs"}"#), None),
            (&[], hook_tool("Grep", r#"{"pattern":"small_symbol","path":"lib"}"#), None),
            (&[], hook_tool("Grep", r#"{"pattern":"small_symbol","path":"lib/dup.rs"}"#), None),
            (&[], multi.to_owned(), Some("pre_edit_shield for `src/scoped.rs`")),
            (&[], multi.to_owned(), Some("pre_edit_shield for `src/small.rs`")),
            (&[], hook_tool("Write", r#"{"file_path":"/tmp/outside.txt"}"#), None),
            (&["--mode", "advisory"], other.clone(), Some("additionalContext")),
        ],
    );
    // Across the first invocation every file keeps its bytes; the only additions are the read-only state
    // reader's empty WAL and its shared-memory index, which later hooks leave byte-identical.
    let first = acdd_dir_bytes(ws.root());
    let added: Vec<&String> = first
        .keys()
        .filter(|name| !guarded.contains_key(*name))
        .collect();
    assert_eq!(added, ["state.sqlite-shm", "state.sqlite-wal"]);
    assert_eq!(first["state.sqlite-wal"].0, 0, "the state WAL stays empty");
    assert!(
        guarded
            .iter()
            .all(|(name, bytes)| first.get(name) == Some(bytes)),
        "{first:?}"
    );
    // Without a code-map snapshot, state-claim scope enforcement MUST still deny out-of-scope
    // writes, while in-scope writes degrade cleanly without shields and without creating a snapshot.
    let parked = ws.root().join(".acdd/tmp/parked.sqlite");
    std::fs::create_dir_all(parked.parent().expect("tmp")).expect("tmp dir");
    std::fs::rename(&db, &parked).expect("park index");
    assert_hook_rows(
        ws.root(),
        &[
            (&[], other.clone(), Some("is outside the scope")),
            (
                &[],
                hook_tool("Edit", r#"{"file_path":"src/scoped.rs"}"#),
                None,
            ),
        ],
    );
    assert!(
        !db.exists(),
        "pre-tool hook without code-map snapshot must not create code-map.sqlite"
    );
    std::fs::rename(&parked, &db).expect("restore index");
    ws.write("acdd.yaml", "roots: [.]\nmodules:\n  code: true\n  docs: true\n  state: true\nhooks:\n  scope_guard: false\n");
    assert_hook_rows(ws.root(), &[(&[], other.clone(), None)]);
    assert_eq!(
        acdd_dir_bytes(ws.root()),
        first,
        "repeat hooks keep every file byte-identical"
    );

    // Switched off by env or config: silent even with an unrelated missing workflow, and nothing is created.
    let off = run_hook(ws.root(), &[("ACDD_HOOKS", "off")], &[], &big);
    assert!(off.status.success() && off.stdout.is_empty());
    let cold = Workspace::new();
    cold.write("acdd.yaml", "roots: [.]\nhooks:\n  enabled: false\n");
    let disabled = run_hook(cold.root(), &[], &["--workflow", "missing.yaml"], &big);
    assert!(
        disabled.status.success() && disabled.stdout.is_empty(),
        "{}",
        String::from_utf8_lossy(&disabled.stderr)
    );
    cold.write("acdd.yaml", "roots: [.]\n");
    let missing_index = [
        hook_tool("Grep", r#"{"pattern":"x","path":"src"}"#),
        hook_tool("ctx_shell", r#"{"command":"acdd lint"}"#),
        hook_tool("Edit", r#"{"file_path":"src/a.rs"}"#),
    ];
    for envelope in &missing_index {
        let out = run_hook(cold.root(), &[], &[], envelope);
        assert!(out.status.success() && out.stdout.is_empty(), "{envelope}");
    }
    // SecurityFence still blocks in an index-less workspace under `--mode advisory` without creating `.acdd`.
    assert_hook_rows(
        cold.root(),
        &[
            (
                &["--mode", "advisory"],
                hook_tool("Bash", r#"{"command":"gopass ls"}"#),
                Some(r#""permissionDecision":"deny""#),
            ),
            (
                &["--mode", "advisory"],
                hook_tool("read_file", r#"{"Path":"/home/u/.gnupg/secring.gpg"}"#),
                Some(r#""permissionDecision":"deny""#),
            ),
        ],
    );
    let absent = run_hook(Workspace::new().root(), &[], &[], &big);
    assert!(absent.status.success() && absent.stdout.is_empty());
    assert!(
        !cold.root().join(".acdd").exists(),
        "disabled, off, and index-less hooks create nothing"
    );

    // Linked worktree with its own active claim (the default worker layout): guarded verdicts with zero Git
    // processes. A `git` wrapper first on the child's `PATH` records every invocation; this process's environment
    // stays untouched.
    ws.write(
        "acdd.yaml",
        "roots: [.]\nmodules:\n  code: true\n  docs: true\n  state: true\n",
    );
    for args in [
        &[
            "start",
            "--goal",
            "linked",
            "--name",
            "linked",
            "--worktree",
            "--scope",
            "src/scoped.rs",
        ][..],
        &["claim", "--run", "linked", "--worker", "w2"],
    ] {
        let out = run_acdd(ws.root(), args);
        assert!(
            out.status.success(),
            "{args:?}: {}",
            String::from_utf8_lossy(&out.stderr)
        );
    }
    let linked = root.join(".worktrees/linked");
    let probe = root.join(".acdd/probe");
    std::fs::create_dir_all(&probe).expect("probe dir");
    let calls = probe.join("calls");
    let path = std::env::var_os("PATH").expect("PATH");
    let real_git = std::env::split_paths(&path)
        .map(|d| d.join("git"))
        .find(|g| g.is_file())
        .expect("git");
    let wrapper = probe.join("git");
    std::fs::write(
        &wrapper,
        format!(
            "#!/bin/sh\necho \"$*\" >> '{}'\nexec '{}' \"$@\"\n",
            calls.display(),
            real_git.display()
        ),
    )
    .expect("wrapper");
    std::fs::set_permissions(
        &wrapper,
        std::os::unix::fs::PermissionsExt::from_mode(0o755),
    )
    .expect("chmod");
    let probed = std::env::join_paths(std::iter::once(probe).chain(std::env::split_paths(&path)))
        .expect("PATH");
    let probed = probed.to_str().expect("utf8");
    std::fs::write(linked.join(".gitignore"), "lib/\n").expect("linked ignore");
    for (envelope, expected) in [
        (hook_tool("Grep", r#"{"pattern":"small_symbol","path":"src"}"#), Some("acdd query inspect --path=src small_symbol")),
        (other, Some("`src/other.rs` is outside the scope of claim `goal.build` or protected. Run `acdd extend-scope goal.build --path=src/other.rs")),
        (hook_tool("Edit", r#"{"file_path":"src/scoped.rs"}"#), Some("pre_edit_shield for `src/scoped.rs`")),
        (hook_tool("Grep", r#"{"pattern":"small_symbol","path":"lib"}"#), None),
    ] {
        let out = run_hook(&linked, &[("PATH", probed)], &[], &envelope);
        let stdout = String::from_utf8_lossy(&out.stdout);
        let verdict = expected.map_or(stdout.is_empty(), |text| stdout.contains(text));
        assert!(out.status.success() && verdict, "{envelope}: {stdout}");
    }
    // A `--separate-git-dir` primary (`.git` pointer, gitdir without `commondir`) also resolves without Git.
    std::fs::rename(root.join(".git"), root.join(".sepgit")).expect("separate gitdir");
    std::fs::write(root.join(".git"), "gitdir: .sepgit\n").expect("pointer");
    let grep = hook_tool("Grep", r#"{"pattern":"small_symbol","path":"src"}"#);
    let out = run_hook(ws.root(), &[("PATH", probed)], &[], &grep);
    assert!(
        String::from_utf8_lossy(&out.stdout).contains("acdd query inspect --path=src small_symbol")
    );
    std::fs::remove_file(root.join(".git")).expect("drop pointer");
    std::fs::rename(root.join(".sepgit"), root.join(".git")).expect("restore gitdir");
    assert!(
        !calls.exists(),
        "linked-worktree and separate-gitdir hooks must not spawn Git: {:?}",
        std::fs::read_to_string(&calls)
    );

    // Stage 1-3 HookPipeline from primary root: `.worktrees/linked/...` re-rooting (even when `.worktrees/` is
    // gitignored), extended shell detectors (`awk`, `find`, `cd ... && rg`), and shared `DebounceGuard` per session.
    ws.write(".gitignore", ".worktrees/\n");
    let primary_wt_rows: Vec<(&[&str], String, Option<&str>)> = vec![
        (
            &["--surface", "mcp", "--mode", "advisory"],
            hook_tool("Bash", r#"{"command":"awk '/f0/ {print}' src/big.rs"}"#),
            Some("acdd_read(path=\\\"src/big.rs\\\""),
        ),
        (
            &["--surface", "mcp", "--mode", "advisory"],
            hook_tool("Bash", r#"{"command":"find src -name '*.rs'"}"#),
            Some("code_map_overview()"),
        ),
        (
            &["--surface", "mcp", "--mode", "advisory"],
            hook_tool(
                "Bash",
                r#"{"command":"cd .worktrees/linked && rg small_symbol src"}"#,
            ),
            Some("small_symbol"),
        ),
        (
            &[
                "--harness",
                "antigravity",
                "--surface",
                "mcp",
                "--mode",
                "advisory",
            ],
            format!(
                r#"{{"hookEventName":"PreToolUse","cwd":"{root_str}","toolCall":{{"name":"read_file","args":{{"Path":"{root_str}/.worktrees/linked/src/big.rs"}}}}}}"#
            ),
            Some("acdd_read(path=\\\"src/big.rs\\\""),
        ),
    ];
    assert_hook_rows(ws.root(), &primary_wt_rows);

    // Shared DebounceGuard with session_id: hit 1 emits, hits 2-3 suppress, hit 4 re-emits (default every_n_hits=3).
    let sess_awk = format!(
        r#"{{"hookEventName":"PreToolUse","conversationId":"sess-debounce-test","cwd":"{root_str}","toolCall":{{"name":"run_command","args":{{"CommandLine":"awk '/f0/' src/big.rs"}}}}}}"#
    );
    let mut emitted = Vec::new();
    for _ in 0..4 {
        let out = run_hook(
            ws.root(),
            &[],
            &[
                "--harness",
                "antigravity",
                "--surface",
                "mcp",
                "--mode",
                "advisory",
            ],
            &sess_awk,
        );
        assert!(out.status.success());
        emitted.push(!out.stdout.is_empty());
    }
    assert_eq!(emitted, vec![true, false, false, true]);
}
