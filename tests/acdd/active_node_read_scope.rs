use crate::common::Workspace;
use acdd_core::config::Adapter;
use acdd_core::contracts::ids::WorkerId;
use acdd_core::contracts::model::ReadMode;
use acdd_core::ports::CompositeDomainProvider;
use acdd_core::response::{QueryOptions, SourceOptions};
use acdd_index::reader::{acdd_read_tool, ReadRequest};
use acdd_state::usecases::{
    ClaimReq, ClearReq, StartReq, StateCommand, StateCommandOutput, StateEngine, StateEngineConfig,
};
use contextunity_acdd::state_bridge::services::{active_node_context, WorkspaceServices};
use std::fs;
use std::sync::Arc;

#[test]
fn read_with_state_module_resolves_active_node_scope_delta_and_hints() {
    let ws = Workspace::new();
    let root = ws.root().canonicalize().unwrap();
    let run_git = |args: &[&str]| {
        let out = acdd_core::git::git_command(&root, args).unwrap();
        assert!(
            out.status.success(),
            "git {args:?}: {}",
            String::from_utf8_lossy(&out.stderr)
        );
        String::from_utf8_lossy(&out.stdout).trim().to_owned()
    };
    run_git(&["init"]);
    run_git(&["config", "user.email", "test@example.com"]);
    run_git(&["config", "user.name", "Test"]);
    fs::create_dir_all(root.join("src")).unwrap();
    fs::create_dir_all(root.join(".acdd/workflows")).unwrap();
    fs::write(
        root.join(".acdd/workflows/default.yaml"),
        "version: 2\nprotected_paths:\n  - Cargo.toml\nagents:\n  builder:\n    mode: subagent\ncommands:\n  build_check: \"cargo check --lib\"\ngates:\n  - id: tasks\n    swarm:\n      over: spec.tasks\n      gates:\n        - id: build\n          agent: builder\n          save: snapshot\n          command: build_check\n",
    )
    .unwrap();
    fs::write(
        root.join("Cargo.toml"),
        "[package]\nname = \"p\"\nversion = \"0.1.0\"\n",
    )
    .unwrap();
    fs::write(root.join("src/scoped.rs"), "pub fn a() -> i32 { 1 }\n").unwrap();
    fs::write(root.join("src/other.rs"), "pub fn b() -> i32 { 2 }\n").unwrap();
    run_git(&["add", "."]);
    run_git(&["commit", "-m", "init"]);
    let base_commit = run_git(&["rev-parse", "HEAD"]);
    // Pre-claim in-place edit and pre-claim untracked file captured in `claim_tree`.
    fs::write(root.join("src/scoped.rs"), "pub fn a() -> i32 { 10 }\n").unwrap();
    fs::write(
        root.join("src/pre_claim_untracked.rs"),
        "pub fn pre_claim() {}\n",
    )
    .unwrap();

    let adapter = Adapter::default();
    let engine = StateEngine::open(
        StateEngineConfig {
            workspace_root: root.clone(),
            worktree: root.clone(),
            state_db_override: None,
            code_db_path: None,
            spec_collections: adapter.specs.clone(),
            workflows_dirs: adapter.workflows_dirs.clone(),
            linked_workspaces: std::collections::BTreeMap::new(),
            modules: adapter.modules.clone(),
            response_policy: adapter.response.clone(),
            retain_traces: adapter.retain_traces,
            max_snapshot_file_bytes: None,
            allowed_binary_extensions: None,
            claim_envelope_budget: None,
        },
        Arc::new(
            CompositeDomainProvider::with_module_flags(vec![], std::collections::BTreeMap::new())
                .unwrap(),
        ),
    )
    .unwrap();
    let started = engine
        .execute(StateCommand::Start(StartReq {
            spec_path: None,
            spec_paths: Vec::new(),
            goal: Some("edit scoped".into()),
            run_name: None,
            workflow: None,
            scope: vec!["src/scoped.rs".into()],
            target_base: None,
            worktree: false,
            in_place: true,
            worktree_path: None,
            inputs: None,
            event: None,
        }))
        .unwrap();
    let run_id = match started {
        StateCommandOutput::Start(resp) => resp.run.run_id.to_string(),
        other => panic!("unexpected start output: {other:?}"),
    };
    let claim_resp = engine
        .execute(StateCommand::Claim(ClaimReq {
            run: Some(run_id.clone()),
            node: None,
            worker_id: WorkerId::new("w1").unwrap(),
            session_fingerprint: None,
            force: false,
            steal_remote: false,
            worktree: Some(root.clone()),
            detail: acdd_core::response::Detail::Compact,
        }))
        .unwrap();
    let claim_tree = match claim_resp {
        StateCommandOutput::Claim(c) => c.candidate_tree.to_string(),
        other => panic!("unexpected claim output: {other:?}"),
    };
    assert_ne!(claim_tree, run_git(&["rev-parse", "HEAD^{tree}"]));

    // Post-claim edit + untracked file.
    fs::write(root.join("src/scoped.rs"), "pub fn a() -> i32 { 42 }\n").unwrap();
    fs::write(root.join("src/untracked.rs"), "pub fn newly_added() {}\n").unwrap();
    fs::write(root.join("src/ leading.rs"), "pub fn spaced() {}\n").unwrap();
    fs::write(root.join("src/leading.rs"), "pub fn plain_name() {}\n").unwrap();

    let page = QueryOptions::resolve(&adapter.response, None, 0, None, None).unwrap();
    let source = SourceOptions::resolve(&adapter.response, None, None, None, 0).unwrap();
    let read = |req: &ReadRequest| {
        let node_ctx = active_node_context(&root, &adapter, None, None)
            .ok()
            .flatten();
        acdd_read_tool(
            &root,
            acdd_index::reader::ReadConfig {
                adapter: &adapter,
                lint: &Default::default(),
            },
            req,
            &page,
            &source,
            None,
            node_ctx.as_ref(),
        )
        .unwrap()
    };
    let req_allowed = ReadRequest {
        path: Some("src/scoped.rs".into()),
        mode: ReadMode::Delta,
        include_hints: true,
        ..Default::default()
    };
    let allowed = read(&req_allowed);
    assert_eq!(allowed["in_write_scope"], "ALLOWED");
    assert_eq!(allowed["baseline_commit"], base_commit);
    assert_eq!(allowed["claim_tree"], claim_tree);
    let delta_text = allowed["content"].as_str().unwrap_or_default();
    assert!(
        delta_text.contains("-pub fn a() -> i32 { 10 }"),
        "{delta_text}"
    );
    assert!(
        delta_text.contains("+pub fn a() -> i32 { 42 }"),
        "{delta_text}"
    );
    let hints = allowed["Hints"].as_str().unwrap_or_default();
    assert!(hints.contains("acdd_blackboard"), "{hints}");

    let untracked_delta = read(&ReadRequest {
        path: Some("src/untracked.rs".into()),
        mode: ReadMode::Delta,
        ..Default::default()
    });
    let untracked_diff = untracked_delta["content"].as_str().unwrap_or_default();
    assert!(untracked_diff.contains("--- /dev/null"), "{untracked_diff}");
    assert!(
        untracked_diff.contains("+pub fn newly_added() {}"),
        "{untracked_diff}"
    );
    for (rel, expected_fn, forbidden_fn) in [
        ("src/ leading.rs", "pub fn spaced()", "plain_name()"),
        ("src/leading.rs", "pub fn plain_name()", "spaced()"),
    ] {
        let delta = read(&ReadRequest {
            path: Some(rel.to_owned()),
            mode: ReadMode::Delta,
            ..Default::default()
        });
        let diff = delta["content"].as_str().unwrap_or_default();
        assert!(diff.contains(expected_fn), "{rel}: {diff}");
        assert!(!diff.contains(forbidden_fn), "{rel}: {diff}");
    }

    // #12: Untracked file already identical in `claim_tree` must yield empty delta, NOT full `/dev/null` add.
    let pre_claim_untracked_delta = read(&ReadRequest {
        path: Some("src/pre_claim_untracked.rs".into()),
        mode: ReadMode::Delta,
        ..Default::default()
    });
    assert_eq!(
        pre_claim_untracked_delta["content"].as_str(),
        Some(""),
        "untracked file present in claim_tree must return empty delta: {pre_claim_untracked_delta}"
    );

    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let pre_abs = root.join("src/pre_claim_untracked.rs");
        let mut perms = fs::metadata(&pre_abs).unwrap().permissions();
        perms.set_mode(0o755);
        fs::set_permissions(&pre_abs, perms).unwrap();
        let mode_delta = read(&ReadRequest {
            path: Some("src/pre_claim_untracked.rs".into()),
            mode: ReadMode::Delta,
            ..Default::default()
        });
        let mode_diff = mode_delta["content"].as_str().unwrap_or_default();
        assert_eq!(
            mode_diff.matches("old mode 100644").count(),
            1,
            "{mode_diff}"
        );
        assert_eq!(
            mode_diff.matches("new mode 100755").count(),
            1,
            "{mode_diff}"
        );

        fs::write(&pre_abs, "pub fn pre_claim_untracked_v2() {}\n").unwrap();
        let mut perms2 = fs::metadata(&pre_abs).unwrap().permissions();
        perms2.set_mode(0o755);
        fs::set_permissions(&pre_abs, perms2).unwrap();
        let mode_content_delta = read(&ReadRequest {
            path: Some("src/pre_claim_untracked.rs".into()),
            mode: ReadMode::Delta,
            ..Default::default()
        });
        let mode_content_diff = mode_content_delta["content"].as_str().unwrap_or_default();
        assert_eq!(
            mode_content_diff.matches("old mode 100644").count(),
            1,
            "{mode_content_diff}"
        );
        assert_eq!(
            mode_content_diff.matches("new mode 100755").count(),
            1,
            "{mode_content_diff}"
        );
        assert!(
            mode_content_diff.contains("+pub fn pre_claim_untracked_v2()"),
            "{mode_content_diff}"
        );
    }

    let protected_read = read(&ReadRequest {
        path: Some("Cargo.toml".into()),
        mode: ReadMode::Lines,
        ..Default::default()
    });
    assert_eq!(
        protected_read["in_write_scope"], "OUT_OF_SCOPE",
        "{protected_read}"
    );

    let req_outside = ReadRequest {
        path: Some("src/other.rs".into()),
        mode: ReadMode::Lines,
        include_hints: true,
        ..Default::default()
    };
    let outside = read(&req_outside);
    assert_eq!(outside["in_write_scope"], "OUT_OF_SCOPE");
    let outside_hints = outside["Hints"].as_str().unwrap_or_default();
    assert!(outside_hints.contains("acdd_state"), "{outside_hints}");
    assert!(outside_hints.contains("acdd_blackboard"), "{outside_hints}");

    // Unscoped RootGate must also report OUT_OF_SCOPE for protected_paths (`Cargo.toml`).
    engine
        .execute(StateCommand::Clear(ClearReq {
            run: Some(run_id),
            reason: Some("reset for unscoped root gate check".into()),
            force: true,
            purge: false,
        }))
        .unwrap();
    fs::write(
        root.join(".acdd/workflows/default.yaml"),
        "version: 2\nprotected_paths:\n  - Cargo.toml\nagents:\n  architect:\n    mode: subagent\n  builder:\n    mode: subagent\ngates:\n  - id: verify\n    agent: architect\n  - id: tasks\n    swarm:\n      over: spec.tasks\n      gates:\n        - id: build\n          agent: builder\n",
    )
    .unwrap();
    let root_start = engine
        .execute(StateCommand::Start(StartReq {
            spec_path: None,
            spec_paths: Vec::new(),
            goal: Some("unscoped root check".into()),
            run_name: None,
            workflow: None,
            scope: vec![],
            target_base: None,
            worktree: false,
            in_place: true,
            worktree_path: None,
            inputs: None,
            event: None,
        }))
        .unwrap();
    let root_run_id = match root_start {
        StateCommandOutput::Start(resp) => resp.run.run_id.to_string(),
        other => panic!("unexpected root start: {other:?}"),
    };
    engine
        .execute(StateCommand::Claim(ClaimReq {
            run: Some(root_run_id),
            node: Some("verify".into()),
            worker_id: WorkerId::new("w1").unwrap(),
            session_fingerprint: None,
            force: false,
            steal_remote: false,
            worktree: Some(root.clone()),
            detail: acdd_core::response::Detail::Compact,
        }))
        .unwrap();
    let root_protected = read(&ReadRequest {
        path: Some("Cargo.toml".into()),
        mode: ReadMode::Lines,
        ..Default::default()
    });
    assert_eq!(
        root_protected["in_write_scope"], "OUT_OF_SCOPE",
        "{root_protected}"
    );
    let root_allowed = read(&ReadRequest {
        path: Some("src/other.rs".into()),
        mode: ReadMode::Lines,
        ..Default::default()
    });
    assert_eq!(root_allowed["in_write_scope"], "ALLOWED", "{root_allowed}");
}

#[test]
fn workspace_services_active_node_context_uses_target_root_for_linked_worktree() {
    let ws = Workspace::new();
    let root = ws.root().canonicalize().unwrap();
    let run_git = |cwd: &std::path::Path, args: &[&str]| {
        let out = acdd_core::git::git_command(cwd, args).unwrap();
        assert!(
            out.status.success(),
            "git {args:?}: {}",
            String::from_utf8_lossy(&out.stderr)
        );
    };
    run_git(&root, &["init"]);
    run_git(&root, &["config", "user.email", "test@example.com"]);
    run_git(&root, &["config", "user.name", "Test"]);
    fs::create_dir_all(root.join("src")).unwrap();
    fs::create_dir_all(root.join(".acdd/workflows")).unwrap();
    fs::write(
        root.join(".acdd/workflows/default.yaml"),
        "version: 2\nagents:\n  architect:\n    mode: subagent\ngates:\n  - id: verify\n    agent: architect\n",
    )
    .unwrap();
    fs::write(root.join("src/lib.rs"), "pub fn f() {}\n").unwrap();
    run_git(&root, &["add", "."]);
    run_git(&root, &["commit", "-m", "init"]);
    let linked_wt = root.join(".worktrees/linked-wt");
    run_git(
        &root,
        &[
            "worktree",
            "add",
            "-b",
            "run/linked-wt",
            linked_wt.to_str().unwrap(),
        ],
    );
    let linked_wt = linked_wt.canonicalize().unwrap();

    let adapter = Adapter::default();
    let engine = StateEngine::open(
        StateEngineConfig {
            workspace_root: root.clone(),
            worktree: linked_wt.clone(),
            state_db_override: None,
            code_db_path: None,
            spec_collections: adapter.specs.clone(),
            workflows_dirs: adapter.workflows_dirs.clone(),
            linked_workspaces: std::collections::BTreeMap::new(),
            modules: adapter.modules.clone(),
            response_policy: adapter.response.clone(),
            retain_traces: adapter.retain_traces,
            max_snapshot_file_bytes: None,
            allowed_binary_extensions: None,
            claim_envelope_budget: None,
        },
        Arc::new(
            CompositeDomainProvider::with_module_flags(vec![], std::collections::BTreeMap::new())
                .unwrap(),
        ),
    )
    .unwrap();
    let started = engine
        .execute(StateCommand::Start(StartReq {
            spec_path: None,
            spec_paths: Vec::new(),
            goal: Some("linked worktree active node".into()),
            run_name: None,
            workflow: None,
            scope: vec!["src/lib.rs".into()],
            target_base: None,
            worktree: true,
            in_place: false,
            worktree_path: Some(linked_wt.clone()),
            inputs: None,
            event: None,
        }))
        .unwrap();
    let run_id = match started {
        StateCommandOutput::Start(resp) => resp.run.run_id.to_string(),
        other => panic!("unexpected start output: {other:?}"),
    };
    engine
        .execute(StateCommand::Claim(ClaimReq {
            run: Some(run_id.clone()),
            node: Some("verify".into()),
            worker_id: WorkerId::new("w1").unwrap(),
            session_fingerprint: None,
            force: false,
            steal_remote: false,
            worktree: Some(linked_wt.clone()),
            detail: acdd_core::response::Detail::Compact,
        }))
        .unwrap();

    let services = WorkspaceServices::new(
        root.clone(),
        root.clone(),
        None,
        None,
        Arc::new(adapter),
        Arc::default(),
    )
    .unwrap();
    assert!(services.active_node_context().unwrap().is_none());
    let linked_ctx = services
        .with_target_root(linked_wt)
        .active_node_context()
        .unwrap()
        .expect("linked worktree target_root resolves active node");
    assert_eq!(linked_ctx.run_id.to_string(), run_id);
    assert_eq!(linked_ctx.node_cursor, "verify");
}
