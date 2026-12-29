//! Integration contract matrix for two-phase `PreparedSubmit`, non-terminal `SavePolicy::Handoff`,
//! `allowed_scope` immutable drift & rollback, and `submit_commit_after_git` crash recovery.

use super::common::git_ok;
use acdd_core::contracts::ids::{RunId, WorkerId};
use acdd_core::errors::{AcddError, ErrorCode};
use acdd_core::ports::CompositeDomainProvider;
use acdd_core::response::ResponsePolicy;
use acdd_core::subsystems::SubsystemRegistry;
use acdd_state::context::ClaimResp;
use acdd_state::types::{RunStatus, SubmitAction};
use acdd_state::usecases::config::StateEngineConfig;
use acdd_state::usecases::dto::{ClaimReq, StartReq, StartResp, SubmitReq, SubmitResp};
use acdd_state::usecases::{StateCommand, StateCommandOutput, StateEngine};
use acdd_state::workflow::inherit::resolve_workflow_from_str_with_dirs;
use acdd_state::workflow::schema::{HandoffSaveConfig, SavePolicy};
use acdd_state::workflow::validate::{validate_workflow, WorkflowValidationOptions};
use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::Arc;
use tempfile::TempDir;

fn open_engine(root: &Path) -> StateEngine {
    let cfg = StateEngineConfig {
        workspace_root: root.to_path_buf(),
        worktree: root.to_path_buf(),
        state_db_override: Some(root.join(".acdd/state.sqlite")),
        code_db_path: None,
        spec_collections: BTreeMap::new(),
        workflows_dirs: Vec::new(),
        linked_workspaces: BTreeMap::new(),
        modules: SubsystemRegistry::default(),
        response_policy: ResponsePolicy::default(),
        retain_traces: 5,
        max_snapshot_file_bytes: None,
        allowed_binary_extensions: None,
        claim_envelope_budget: None,
    };
    StateEngine::open(cfg, Arc::new(CompositeDomainProvider::default())).expect("open engine")
}

fn init_handoff_repo(workflow_yaml: &str) -> (TempDir, PathBuf, StateEngine, String) {
    let tmp = TempDir::new().expect("tempdir");
    let root = tmp.path().to_path_buf();
    fs::create_dir_all(root.join("src")).expect("mkdir src");
    fs::create_dir_all(root.join(".acdd/workflows")).expect("mkdir workflows");
    fs::write(root.join(".gitignore"), ".acdd/\n").expect("write gitignore");
    fs::write(root.join("README.md"), "# demo\n").expect("write readme");
    fs::write(root.join("src/lib.rs"), "pub fn v() -> u32 { 1 }\n").expect("write lib.rs");
    let wf_rel = ".acdd/workflows/handoff_test.yaml";
    fs::write(root.join(wf_rel), workflow_yaml).expect("write workflow");

    git_ok(&root, &["init", "-b", "main"]);
    git_ok(&root, &["config", "user.name", "Test"]);
    git_ok(&root, &["config", "user.email", "test@example.com"]);
    git_ok(&root, &["config", "commit.gpgsign", "false"]);
    git_ok(&root, &["add", "."]);
    git_ok(&root, &["commit", "-m", "init"]);
    git_ok(&root, &["checkout", "-b", "run/handoff-test"]);

    let eng = open_engine(&root);
    (tmp, root, eng, wf_rel.to_owned())
}

fn start_run(eng: &StateEngine, wf_rel: &str, scope: Vec<String>) -> StartResp {
    match eng
        .execute(StateCommand::Start(StartReq {
            goal: Some("Handoff test".to_owned()),
            workflow: Some(wf_rel.to_owned()),
            scope,
            in_place: false,
            ..StartReq::default()
        }))
        .expect("start run")
    {
        StateCommandOutput::Start(resp) => *resp,
        other => panic!("expected Start output, got {other:?}"),
    }
}

fn claim_gate(eng: &StateEngine, run_id: &RunId, gate: &str, worker: &str) -> ClaimResp {
    match eng
        .execute(StateCommand::Claim(ClaimReq {
            run: Some(run_id.to_string()),
            node: Some(gate.to_owned()),
            worker_id: WorkerId::new(worker).expect("worker id"),
            force: false,
            worktree: None,
            session_fingerprint: None,
            steal_remote: false,
            detail: acdd_core::response::Detail::Compact,
        }))
        .expect("claim gate")
    {
        StateCommandOutput::Claim(resp) => *resp,
        other => panic!("expected Claim output, got {other:?}"),
    }
}

fn submit_pass(
    eng: &StateEngine,
    run_id: &RunId,
    gate: &str,
    worker: &str,
    claim_revision: u32,
) -> Result<SubmitResp, AcddError> {
    let req = SubmitReq {
        run: Some(run_id.to_string()),
        node: gate.to_owned(),
        action: SubmitAction::Pass,
        worker_id: WorkerId::new(worker).expect("worker id"),
        claim_revision: Some(claim_revision),
        test_target: None,
        rejection_findings: None,
        custom_evidence: None,
        verified_invariants: Vec::new(),
        summary: None,
        allow_main: false,
        worktree: None,
    };
    match eng.execute(StateCommand::Submit(Box::new(req)))? {
        StateCommandOutput::Submit(resp) => Ok(*resp),
        other => panic!("expected Submit output, got {other:?}"),
    }
}

fn start_and_claim(
    eng: &StateEngine,
    wf_rel: &str,
    scope: Vec<String>,
    gate: &str,
    worker: &str,
) -> (RunId, u32) {
    let started = start_run(eng, wf_rel, scope);
    let claimed = claim_gate(eng, &started.run.run_id, gate, worker);
    (started.run.run_id, claimed.claim_revision)
}

#[test]
fn handoff_save_policy_allowed_scope_serde_and_non_terminal_validation_matrix() {
    // 1. Default HandoffSaveConfig omits empty allowed_scope on serialize.
    let default_handoff = SavePolicy::Handoff(HandoffSaveConfig {
        immutable: true,
        ..Default::default()
    });
    let json_default = serde_json::to_value(&default_handoff).expect("serialize default");
    assert!(json_default["handoff"].get("allowed_scope").is_none());

    // 2. Non-empty allowed_scope round-trips cleanly.
    let scoped_handoff = SavePolicy::Handoff(HandoffSaveConfig {
        immutable: true,
        allowed_scope: vec!["docs/specs/audit/**".to_owned()],
        ..Default::default()
    });
    let encoded = serde_json::to_string(&scoped_handoff).expect("serialize scoped");
    let decoded: SavePolicy = serde_json::from_str(&encoded).expect("deserialize scoped");
    assert_eq!(decoded, scoped_handoff);
    match &decoded {
        SavePolicy::Handoff(h) => assert_eq!(h.allowed_scope, vec!["docs/specs/audit/**"]),
        other => panic!("expected Handoff save policy, got {other:?}"),
    }

    // 3. Unknown fields on HandoffSaveConfig fail closed.
    let unknown_err = serde_json::from_str::<HandoffSaveConfig>(r#"{"close_audits": true}"#)
        .expect_err("reject domain-specific unknown field");
    assert!(unknown_err.to_string().contains("unknown field"));

    // 4. Non-terminal handoff validation matrix.
    let cases = [
        (
            "valid_non_terminal_handoff",
            "        allowed_scope:\n          - docs/specs/audit/**",
            "        prune: false",
            None,
        ),
        (
            "invalid_allowed_scope_glob",
            "        allowed_scope:\n          - ../escape/**",
            "        prune: false",
            Some(ErrorCode::WorkflowSchemaInvalid),
        ),
        (
            "non_terminal_handoff_with_prune_rejected",
            "        allowed_scope:\n          - docs/specs/audit/**",
            "        prune: true",
            Some(ErrorCode::WorkflowSchemaInvalid),
        ),
    ];
    for (name, allowed_yaml, prune_yaml, expected_err) in cases {
        let yaml = format!(
            r#"
version: 2
agents:
  reviewer: {{}}
gates:
  - id: handoff_mid
    agent: reviewer
    save:
      handoff:
        immutable: true
{prune_yaml}
{allowed_yaml}
    pass: final_gate
  - id: final_gate
    agent: reviewer
    save: none
"#
        );
        let resolved = resolve_workflow_from_str_with_dirs(&yaml, name, None, None, None, None)
            .expect("resolve yaml");
        let res = validate_workflow(&resolved, &WorkflowValidationOptions::default());
        match expected_err {
            None => assert!(res.is_ok(), "{name}: expected ok, got {res:?}"),
            Some(code) => {
                let err = res.expect_err(name);
                assert_eq!(err.code, code, "{name}");
            }
        }
    }
}

#[test]
fn handoff_allowed_scope_drift_and_rollback_matrix() {
    let wf_yaml = r#"
version: 2
inherit: none
git: { isolation: worktree, worktrees: manual }
gates:
  - id: handoff_mid
    proof: none
    save:
      handoff:
        commit_scope: true
        immutable: true
        allowed_scope:
          - src/**
    pass: final_gate
  - id: final_gate
    proof: none
    save: none
"#;

    // Case 1 (F1): no drift on scoped run succeeds cleanly (no false .gitignore/README mismatch).
    {
        let (_tmp, root, eng, wf) = init_handoff_repo(wf_yaml);
        let (run_id, rev) =
            start_and_claim(&eng, &wf, vec!["src/**".to_owned()], "handoff_mid", "w1");
        let resp = submit_pass(&eng, &run_id, "handoff_mid", "w1", rev)
            .expect("clean scoped handoff should succeed");
        assert_eq!(resp.run_status, RunStatus::Active);
        assert_eq!(resp.unblocked_nodes, vec!["final_gate"]);
        // Verify we can also retry-free proceed (commit count matches committed_oid presence).
        let expected_commits = if resp.committed_oid.is_some() {
            "1"
        } else {
            "0"
        };
        assert_eq!(
            git_ok(&root, &["rev-list", "--count", "main..HEAD"]),
            expected_commits
        );
    }

    // Case 2 (F2 ok + report schema_version): authorized edit inside allowed_scope commits and writes schema_version 1 report.
    let report_wf = r#"
version: 2
inherit: none
git: { isolation: worktree, worktrees: manual }
gates:
  - id: handoff_mid
    proof: none
    save:
      handoff:
        commit_scope: true
        immutable: true
        report: .acdd/reports/handoff.json
        allowed_scope:
          - src/**
    pass: final_gate
  - id: final_gate
    proof: none
    save: none
"#;
    {
        let (_tmp, root, eng, wf) = init_handoff_repo(report_wf);
        let (run_id, rev) =
            start_and_claim(&eng, &wf, vec!["src/**".to_owned()], "handoff_mid", "w1");
        fs::write(root.join("src/lib.rs"), "pub fn v() -> u32 { 2 }\n").expect("edit src/lib.rs");
        let resp = submit_pass(&eng, &run_id, "handoff_mid", "w1", rev)
            .expect("authorized allowed_scope edit should succeed");
        assert!(resp.committed_oid.is_some());
        assert_eq!(git_ok(&root, &["rev-list", "--count", "main..HEAD"]), "1");
        let report_raw =
            fs::read_to_string(root.join(".acdd/reports/handoff.json")).expect("read report");
        let report_json: serde_json::Value =
            serde_json::from_str(&report_raw).expect("parse report json");
        assert_eq!(report_json["schema_version"], 1);
    }

    // Case 3 (F2 err + mixed drift): edit both inside allowed_scope and outside allowed_scope fails closed.
    {
        let (_tmp, root, eng, wf) = init_handoff_repo(wf_yaml);
        let (run_id, rev) = start_and_claim(
            &eng,
            &wf,
            vec!["src/**".to_owned(), "README.md".to_owned()],
            "handoff_mid",
            "w1",
        );
        fs::write(root.join("src/lib.rs"), "pub fn v() -> u32 { 3 }\n").expect("edit src/lib.rs");
        fs::write(root.join("README.md"), "# unauthorized drift\n").expect("edit README.md");
        let err = submit_pass(&eng, &run_id, "handoff_mid", "w1", rev)
            .expect_err("mixed inside+outside drift must fail");
        assert_eq!(err.code, ErrorCode::TaskCandidateMismatch);
        assert_eq!(git_ok(&root, &["rev-list", "--count", "main..HEAD"]), "0");
    }

    // Case 4 (F3 rollback): pre-commit failure rolls back modified + newly created allowed_scope paths.
    let rollback_wf = r#"
version: 2
inherit: none
git: { isolation: worktree, worktrees: manual }
gates:
  - id: handoff_mid
    proof: none
    save:
      handoff:
        commit_scope: true
        immutable: true
        report: .acdd/reports/bad-report.json
        allowed_scope:
          - src/**
    pass: final_gate
  - id: final_gate
    proof: none
    save: none
"#;
    {
        let (_tmp, root, eng, wf) = init_handoff_repo(rollback_wf);
        let script_path = root.join("src/run.sh");
        fs::write(&script_path, "#!/bin/sh\necho old\n").expect("write run.sh");
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            fs::set_permissions(&script_path, fs::Permissions::from_mode(0o755))
                .expect("chmod 0755 run.sh");
        }
        git_ok(&root, &["add", "src/run.sh"]);
        git_ok(&root, &["commit", "-m", "add executable script"]);

        let (run_id, rev) =
            start_and_claim(&eng, &wf, vec!["src/**".to_owned()], "handoff_mid", "w1");
        // Place a directory where save.report expects a regular file so prevalidate fails before commit.
        fs::create_dir_all(root.join(".acdd/reports/bad-report.json"))
            .expect("create blocking dir");
        fs::write(root.join("src/lib.rs"), "pub fn v() -> u32 { 99 }\n")
            .expect("modify src/lib.rs");
        fs::write(&script_path, "#!/bin/sh\necho modified\n").expect("modify run.sh");
        fs::write(root.join("src/new_file.rs"), "pub fn extra() {}\n").expect("create new_file.rs");
        let err = submit_pass(&eng, &run_id, "handoff_mid", "w1", rev)
            .expect_err("blocked save.report must fail before commit");
        assert_eq!(err.code, ErrorCode::WorkflowSchemaInvalid);
        assert_eq!(
            fs::read_to_string(root.join("src/lib.rs")).expect("read rolled back lib.rs"),
            "pub fn v() -> u32 { 1 }\n"
        );
        assert_eq!(
            fs::read_to_string(&script_path).expect("read rolled back run.sh"),
            "#!/bin/sh\necho old\n"
        );
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = fs::metadata(&script_path)
                .expect("stat run.sh")
                .permissions()
                .mode()
                & 0o777;
            assert_eq!(mode, 0o755, "rollback must preserve executable bit");
        }
        assert!(
            !root.join("src/new_file.rs").exists(),
            "newly created allowed_scope file must be deleted on rollback"
        );
    }

    // Case 5 (G1): post-commit report write failure must NOT roll back the worktree; retry recovers.
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let post_commit_wf = r#"
version: 2
inherit: none
git: { isolation: worktree, worktrees: manual }
gates:
  - id: handoff_mid
    proof: none
    save:
      handoff:
        commit_scope: true
        immutable: true
        report: .acdd/reports/readonly/report.json
        allowed_scope:
          - src/**
    pass: final_gate
  - id: final_gate
    proof: none
    save: none
"#;
        let (_tmp, root, eng, wf) = init_handoff_repo(post_commit_wf);
        let ro_dir = root.join(".acdd/reports/readonly");
        fs::create_dir_all(&ro_dir).expect("mkdir readonly");
        fs::set_permissions(&ro_dir, fs::Permissions::from_mode(0o555)).expect("chmod 0555");
        let (run_id, rev) =
            start_and_claim(&eng, &wf, vec!["src/**".to_owned()], "handoff_mid", "w1");
        fs::write(root.join("src/lib.rs"), "pub fn v() -> u32 { 77 }\n").expect("edit src/lib.rs");
        let err = submit_pass(&eng, &run_id, "handoff_mid", "w1", rev);
        // Restore write permission immediately so TempDir cleanup always succeeds.
        fs::set_permissions(&ro_dir, fs::Permissions::from_mode(0o755)).expect("chmod 0755");
        err.expect_err("unwritable report dir must fail after commit");
        assert_eq!(
            git_ok(&root, &["rev-list", "--count", "main..HEAD"]),
            "1",
            "git commit landed before report write failed"
        );
        assert_eq!(
            fs::read_to_string(root.join("src/lib.rs")).expect("read post-commit lib.rs"),
            "pub fn v() -> u32 { 77 }\n",
            "post-commit failure must leave worktree equal to the landed commit"
        );
        // H1: a subsequent retry that fails inside prevalidate_report_destination must still
        // not roll back the worktree because HEAD already carries the exact claim commit.
        let blocking_dir = ro_dir.join("report.json");
        fs::create_dir_all(&blocking_dir).expect("create blocking report dir");
        let retry_err = submit_pass(&eng, &run_id, "handoff_mid", "w1", rev)
            .expect_err("blocking report dir must fail prevalidate on retry");
        assert_eq!(retry_err.code, ErrorCode::WorkflowSchemaInvalid);
        assert_eq!(
            fs::read_to_string(root.join("src/lib.rs")).expect("read lib.rs after retry failure"),
            "pub fn v() -> u32 { 77 }\n",
            "pre-commit error on retry must not revert files once claim commit is on HEAD"
        );
        assert_eq!(git_ok(&root, &["rev-list", "--count", "main..HEAD"]), "1");
        fs::remove_dir_all(&blocking_dir).expect("remove blocking report dir");
        let resp = submit_pass(&eng, &run_id, "handoff_mid", "w1", rev)
            .expect("retry after post-commit failure must recover idempotently");
        assert_eq!(resp.run_status, RunStatus::Active);
        assert_eq!(git_ok(&root, &["rev-list", "--count", "main..HEAD"]), "1");
    }
}

#[test]
fn submit_commit_after_git_failpoint_recovers_idempotently() {
    const SELF_TEST: &str =
        "state_integration::submit_two_phase::submit_commit_after_git_failpoint_recovers_idempotently";
    if let Ok(repo_str) = std::env::var("ACDD_SUBMIT_FP_REPO") {
        let root = Path::new(&repo_str);
        let run_id = RunId::new(std::env::var("ACDD_SUBMIT_FP_RUN").expect("run")).expect("run id");
        let rev: u32 = std::env::var("ACDD_SUBMIT_FP_REV")
            .expect("rev")
            .parse()
            .expect("parse rev");
        let eng = open_engine(root);
        submit_pass(&eng, &run_id, "handoff", "w-fp", rev)
            .expect("failpoint child should exit before returning");
        return;
    }

    let wf_yaml = r#"
version: 2
inherit: none
git: { isolation: worktree, worktrees: manual }
gates:
  - id: handoff
    proof: none
    save:
      handoff:
        commit_scope: true
        immutable: false
        archive: true
        prune: true
"#;
    let (_tmp, root, eng, wf) = init_handoff_repo(wf_yaml);
    let (run_id, rev) = start_and_claim(&eng, &wf, Vec::new(), "handoff", "w-fp");
    fs::write(root.join("src/lib.rs"), "pub fn v() -> u32 { 42 }\n").expect("edit src/lib.rs");

    let exe = std::env::current_exe().expect("current_exe");
    let status = Command::new(exe)
        .args(["--exact", SELF_TEST, "--nocapture"])
        .env("ACDD_FAILPOINT", "submit_commit_after_git:exit")
        .env("ACDD_SUBMIT_FP_REPO", &root)
        .env("ACDD_SUBMIT_FP_RUN", run_id.as_str())
        .env("ACDD_SUBMIT_FP_REV", rev.to_string())
        .status()
        .expect("spawn failpoint child");
    assert_eq!(status.code(), Some(137), "child must exit on failpoint");
    assert_eq!(
        git_ok(&root, &["rev-list", "--count", "main..HEAD"]),
        "1",
        "git commit landed before crash"
    );
    let commit_before_retry = git_ok(&root, &["rev-parse", "HEAD"]);

    // Retry submit without failpoint: must recover idempotently with zero duplicate commits.
    let resp = submit_pass(&eng, &run_id, "handoff", "w-fp", rev)
        .expect("retry after failpoint crash must succeed");
    assert_eq!(resp.run_status, RunStatus::Completed);
    assert_eq!(
        resp.committed_oid.as_ref().map(|c| c.as_str()),
        Some(commit_before_retry.as_str())
    );
    assert_eq!(
        resp.receipt
            .as_ref()
            .and_then(|r| r.committed_oid.as_ref())
            .map(|c| c.as_str()),
        Some(commit_before_retry.as_str()),
        "receipt must carry committed_oid stamped by finalize_with_commit_oid"
    );
    assert_eq!(
        git_ok(&root, &["rev-list", "--count", "main..HEAD"]),
        "1",
        "retry must not create a second commit"
    );
}
