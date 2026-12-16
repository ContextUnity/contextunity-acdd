pub(super) use super::common::*;
pub(super) use acdd_core::contracts::ids::{RunId, RunName, TreeOid};
pub(super) use acdd_core::errors::ErrorCode;
pub(super) use acdd_core::ports::{BudgetFactsReq, BudgetSpansProvider, BudgetTestFacts};
pub(super) use acdd_state::harness::RunHarness;
pub(super) use acdd_state::store::traits::{StateBackend, StateReader};
pub(super) use acdd_state::types::{
    BlackboardTopic, FindingItem, FindingSeverity, IsolationMode, NodeStatus, RejectionFindings,
    RejectionKind, RunStatus, SubmitAction, TerminalStatus, TraceStartInput, WorktreeLifecycle,
};
pub(super) use acdd_state::usecases::dto::{
    BlackboardPostReq, ListReq, ReopenReq, RunReq, ShowReq, StartReq, StatusReq, SubmitReq,
};
pub(super) use acdd_state::usecases::{
    StateCommand, StateCommandOutput, StateEngine, StateQuery, StateQueryEngine, StateQueryOutput,
};
pub(super) use acdd_state::workflow::ResolvedWorkflow;
pub(super) use serde_json::json;
pub(super) use std::collections::BTreeMap;
pub(super) use std::fs;
pub(super) use std::path::PathBuf;
pub(super) use std::sync::Arc;

mod audit_and_wave1;
mod budget_net_loc;
mod claim_verify_archive;
mod unsalted_p7_preflight;

#[test]
fn seam_run_workflow_runner_required_and_dry_run_in_place() {
    let tmp = make_temp_dir("run-cmd");
    let cfg = base_config(tmp.path());
    let (_, provider) = build_provider_with_mock(&cfg.modules);
    let harness = RunHarness::in_memory().unwrap();
    harness
        .seed_run(&build_rich_graph(
            tmp.path(),
            "run-auto-001",
            IsolationMode::InPlace,
        ))
        .unwrap();

    match harness
        .execute(
            &cfg,
            &provider,
            StateCommand::Run(RunReq {
                run: Some("run-auto-001".to_owned()),
                jobs: Some(4),
                allow_main: false,
                dry_run: true,
            }),
        )
        .unwrap()
    {
        StateCommandOutput::Run(resp) => {
            assert_eq!(resp.report.waves_executed, 0);
            assert!(resp
                .report
                .halted_reason
                .as_deref()
                .is_some_and(|s| s.contains("jobs=1")));
        }
        other => panic!("unexpected Run dry_run output: {other:?}"),
    }
    assert_eq!(
        harness
            .execute(
                &cfg,
                &provider,
                StateCommand::Run(RunReq {
                    run: Some("run-auto-001".to_owned()),
                    jobs: Some(1),
                    allow_main: false,
                    dry_run: false
                })
            )
            .unwrap_err()
            .code,
        ErrorCode::WorkflowRunnerRequired
    );
    let t1_build = harness
        .load_run_graph(&RunId::new("run-auto-001").unwrap())
        .unwrap()
        .unwrap()
        .nodes
        .into_iter()
        .find(|n| n.node_id == "task:t1:build")
        .unwrap();
    assert_eq!(t1_build.status, NodeStatus::Ready);
    assert_eq!(t1_build.claim_revision, 0);

    // #10: managed worktree RoleDef.runner executes inside `claim_resp.worktree`, not primary.
    let wt_tmp = make_temp_dir("run-wt-cwd");
    let wt_root = wt_tmp.path();
    let _ = init_git_repo(wt_root, "main");
    let wt_p = write_profile(wt_root, "wt_runner.yaml", "version: 2\ninherit: code\ngit:\n  isolation: worktree\n  worktrees: managed\ncommands:\n  test:\n    command: \"true\"\n    test_filter: \"--filter {test}\"\n  check: { command: \"true\" }\n  lint: { command: \"true\" }\nagents:\n  builder:\n    mode: subagent\n    runner: \"pwd > .acdd_runner_cwd\"\ngates:\n  - id: tasks\n    swarm:\n      over: spec.tasks\n      gates:\n        - id: build\n          agent: builder\n          proof: none\n          save: commit\n");
    let wt_cfg = base_config(wt_root);
    let (_, wt_prov) = build_provider_with_mock(&wt_cfg.modules);
    let wt_engine = StateEngine::open(wt_cfg, wt_prov).unwrap();
    let wt_start = start_run(
        &wt_engine,
        StartReq {
            goal: Some("Run inside managed task worktree".to_owned()),
            workflow: Some(wt_p),
            worktree: true,
            ..StartReq::default()
        },
    )
    .unwrap();
    assert_eq!(
        wt_engine
            .execute(StateCommand::Run(RunReq {
                run: Some(wt_start.run.run_id.to_string()),
                jobs: Some(1),
                allow_main: false,
                dry_run: false
            }))
            .unwrap_err()
            .code,
        ErrorCode::RunnerNoSubmission
    );
    let task_wt_dir = wt_root
        .join(".worktrees")
        .join(format!("{}-goal", wt_start.run.run_name));
    assert!(task_wt_dir.join(".acdd_runner_cwd").is_file());
    assert!(!wt_root.join(".acdd_runner_cwd").exists());
}

#[test]
fn goal_scope_follows_declared_spec_plan_capability_not_workflow_filename() {
    let workflow = |extra: &str| {
        format!("version: 2\ninherit: base\ngit:\n  isolation: in_place\nsave: none\n{extra}gates:\n  - id: plan\n    proof: none\n")
    };
    let unrelated_proof =
        "proofs:\n  spec_plan:\n    description: plan\n    schema: { type: object }\n";
    for (file, extra, scoped) in [
        ("renamed_planning.yaml", "goal_scope: spec_planning\n", true),
        ("spec_planning.yaml", "", false),
        ("unrelated_proof.yaml", unrelated_proof, false),
        ("explicit_planning.yaml", "goal_scope: explicit\n", false),
    ] {
        let tmp = make_temp_dir("spec-plan-capability");
        let root = tmp.path();
        let _ = init_git_repo(root, "main");
        let path = write_profile(root, file, &workflow(extra));
        let cfg = base_config(root);
        let (_, prov) = build_provider_with_mock(&cfg.modules);
        let eng = StateEngine::open(cfg, prov).unwrap();
        let started = start_run(
            &eng,
            StartReq {
                goal: Some("Plan".to_owned()),
                workflow: Some(path),
                ..StartReq::default()
            },
        )
        .unwrap();
        let rid = started.run.run_id.as_str();
        let claim = claim_node(
            &eng,
            rid,
            "plan",
            "w1",
            Some("host-a:1:1"),
            false,
            false,
            None,
        );
        let owners = &claim.unwrap().contract["owners"];
        assert_eq!(
            owners.as_array().is_some_and(|o| !o.is_empty()),
            scoped,
            "{file}: {owners}"
        );
    }
}

#[test]
fn seam_lazy_scope_admission_takes_repo_lock_once_for_both_save_policies() {
    // A lazily scoped build that admits a new path must commit the extension exactly once under
    // `repo.lock`: non-`save: none` gates reuse the verify lock (a second acquisition deadlocks),
    // while `save: none` gates acquire it for the admission alone.
    for (label, save) in [("save_none", "none"), ("save_snapshot", "{ snapshot: {} }")] {
        let tmp = make_temp_dir("lazy-lock");
        let repo = tmp.path();
        init_git_repo(repo, "feat/lazy-lock");
        let profile = write_profile(
            repo,
            "lazy.yaml",
            &format!(
                "version: 2\ninherit: none\nagents:\n  builder: {{ mode: subagent }}\ncommands:\n  test_cmd: {{ command: \"true\" }}\ngit: {{ isolation: worktree, worktrees: managed }}\ngates:\n  - id: tasks\n    swarm:\n      over: spec.tasks\n      gates:\n        - id: build\n          agent: builder\n          proof: command\n          command: test_cmd\n          save: {save}\n"
            ),
        );
        fs::create_dir_all(repo.join("docs/milestones")).unwrap();
        fs::write(repo.join("docs/milestones/AC-021.md"), "---\nid: AC-021\ntitle: Lazy lock\nstatus: planned\n---\n### task: t1\n```yaml\ntask_ref: t1\nscope: [src/lib.rs]\n```\n").unwrap();
        let cfg = base_config(repo);
        let (_, provider) = build_provider_with_mock(&cfg.modules);
        let engine = StateEngine::open(cfg, provider).unwrap();
        let rid = start_run(
            &engine,
            StartReq {
                spec_path: Some("docs/milestones/AC-021.md".to_owned()),
                workflow: Some(profile),
                worktree: true,
                ..StartReq::default()
            },
        )
        .unwrap()
        .run
        .run_id
        .to_string();
        let claim = claim_node(&engine, &rid, "t1.build", "b1", None, false, false, None).unwrap();
        fs::write(PathBuf::from(&claim.worktree).join("README.md"), "# lazy\n").unwrap();
        let verify = verify_node(
            &engine,
            &rid,
            "t1.build",
            "b1",
            None,
            Some(claim.claim_revision),
        )
        .unwrap();
        assert!(verify.passed, "{label}");
        let reclaim =
            claim_node(&engine, &rid, "t1.build", "b1", None, false, false, None).unwrap();
        assert!(
            reclaim.contract["extended_scope"]
                .as_array()
                .is_some_and(
                    |arr| arr.iter().any(|e| e["path"].as_str() == Some("README.md")
                        && e["reason"].as_str() == Some("auto:lazy_scope"))
                ),
            "{label}: README.md must be admitted as auto:lazy_scope"
        );
    }
}

/// Whether a thread of this process waits on the flock of `lock_path` before `thread` finishes.
#[cfg(target_os = "linux")]
fn waits_on_flock<T>(
    lock_path: &std::path::Path,
    thread: &std::thread::ScopedJoinHandle<'_, T>,
) -> bool {
    use std::os::unix::fs::MetadataExt;
    let inode = format!(":{} ", fs::metadata(lock_path).unwrap().ino());
    while !thread.is_finished() {
        let locks = fs::read_to_string("/proc/locks").unwrap();
        if locks
            .lines()
            .any(|l| l.contains("-> FLOCK") && l.contains(&inode))
        {
            return true;
        }
        std::thread::yield_now();
    }
    false
}

#[cfg(target_os = "linux")]
#[test]
fn seam_save_none_lazy_admission_rechecks_owners_under_contended_repo_lock() {
    // A `save: none` plan admitting nothing completes while another holder keeps `repo.lock`. An
    // admitting plan waits for the lock, then re-reads spec `owners` narrowed meanwhile and fails closed.
    let spec = "---\nid: AC-022\ntitle: Lazy owners\nstatus: planned\nowners: [README.md, src]\n---\n### task: t1\n```yaml\ntask_ref: t1\nscope: [src/lib.rs]\n```\n";
    for (changed, admits) in [("src/lib.rs", false), ("README.md", true)] {
        let tmp = make_temp_dir("lazy-owners");
        let repo = tmp.path();
        init_git_repo(repo, "feat/lazy-owners");
        let profile = write_profile(
            repo,
            "lazy.yaml",
            "version: 2\ninherit: none\nagents:\n  builder: { mode: subagent }\ncommands:\n  test_cmd: { command: \"true\" }\ngit: { isolation: worktree, worktrees: managed }\ngates:\n  - id: tasks\n    swarm:\n      over: spec.tasks\n      gates:\n        - id: build\n          agent: builder\n          proof: command\n          command: test_cmd\n          save: none\n",
        );
        fs::create_dir_all(repo.join("docs/milestones")).unwrap();
        fs::write(repo.join("docs/milestones/AC-022.md"), spec).unwrap();
        let cfg = base_config(repo);
        let (_, provider) = build_provider_with_mock(&cfg.modules);
        let engine = StateEngine::open(cfg, provider).unwrap();
        let run = start_run(
            &engine,
            StartReq {
                spec_path: Some("docs/milestones/AC-022.md".to_owned()),
                workflow: Some(profile),
                worktree: true,
                ..StartReq::default()
            },
        )
        .unwrap()
        .run;
        let rid = run.run_id.to_string();
        let run_spec = PathBuf::from(run.worktree.unwrap()).join("docs/milestones/AC-022.md");
        let claim = claim_node(&engine, &rid, "t1.build", "b1", None, false, false, None).unwrap();
        let task_wt = PathBuf::from(&claim.worktree);
        fs::create_dir_all(task_wt.join("src")).unwrap();
        fs::write(task_wt.join(changed), "// lazy\n").unwrap();

        let lock_path = repo.join(".git/acdd/repo.lock");
        let held = acdd_core::platform::lock::acquire_exclusive(&lock_path).unwrap();
        let outcome = std::thread::scope(|s| {
            let verify = s.spawn(|| {
                verify_node(
                    &engine,
                    &rid,
                    "t1.build",
                    "b1",
                    None,
                    Some(claim.claim_revision),
                )
            });
            if admits {
                assert!(
                    waits_on_flock(&lock_path, &verify),
                    "an admitting save:none plan must wait for repo.lock"
                );
                fs::write(&run_spec, spec.replace("[README.md, src]", "[src]")).unwrap();
                drop(held);
            }
            verify.join().unwrap()
        });
        if admits {
            assert_eq!(outcome.unwrap_err().code, ErrorCode::OutOfScopeChanges);
            // Restore the run spec digest so the reclaim below can bind the claim again.
            fs::write(&run_spec, spec).unwrap();
        } else {
            assert!(
                outcome.unwrap().passed,
                "zero-admission verify runs under a held repo.lock"
            );
        }
        let reclaim =
            claim_node(&engine, &rid, "t1.build", "b1", None, false, false, None).unwrap();
        assert!(
            !reclaim.contract["extended_scope"]
                .as_array()
                .is_some_and(|arr| arr.iter().any(|e| e["path"].as_str() == Some(changed))),
            "{changed} must not be admitted"
        );
    }
}
