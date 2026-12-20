use super::{
    init_swarm_test_repo_at, setup_swarm_test_repo, start_in_mem_run, swarm_claim_cmd,
    swarm_pass_cmd,
};
use acdd_core::config::load_adapter;
use acdd_core::contracts::ids::{RunId, TaskRef, WorkerId};
use acdd_core::errors::ErrorCode;
use acdd_core::format::hash::sha256_hex;
use acdd_core::fs::temp::ScopedTempDir;
use acdd_core::path_policy::WorkspacePathPolicy;
use acdd_core::platform::lock::acquire_exclusive;
use acdd_core::ports::CompositeDomainProvider;
use acdd_core::response::Detail;
use acdd_state::git_ops::commit::{
    archive_spec_with_git, create_scoped_commit_with_expected, current_head_commit,
    ArchiveCommitReq, ScopedCommitReq,
};
use acdd_state::git_ops::integrate::{
    integrate_task_branch, verify_tasks_integrated_with_mode, IntegrateTaskReq,
    TaskIntegrationCheckInput,
};
use acdd_state::git_ops::repack::{repack_run_worktree, RepackWorktreeReq};
use acdd_state::git_ops::snapshot::current_scope_tree;
use acdd_state::git_ops::worktree::{
    create_managed_worktree, create_task_worktree, CreateWorktreeReq,
};
use acdd_state::harness::RunHarness;
use acdd_state::types::{NodeStatus, SubmitAction};
use acdd_state::usecases::dto::{
    ClaimReq, StartReq, StateCommand, StateCommandOutput, SubmitReq, VerifyReq,
};
use acdd_state::usecases::StateEngine;
use acdd_state::workflow::schema::{HandoffRepackMode, HandoffScopeMode};
use contextunity_acdd::state_bridge::build_domain_providers;
use std::fs;
use std::sync::Arc;

#[test]
fn handoff_scope_mode_and_worktree_repack_matrix() {
    let tmp = ScopedTempDir::create("acdd-swarm-repack").expect("tempdir");
    let primary = tmp.path().join("primary");
    fs::create_dir_all(&primary).unwrap();
    super::super::support::init_git_repo_on_branch(&primary, "main");
    fs::create_dir_all(primary.join("src")).unwrap();
    fs::write(primary.join("src/lib.rs"), "pub fn base() {}\n").unwrap();
    super::super::support::git_cmd(&primary, &["add", "src/lib.rs"]);
    super::super::support::git_cmd(&primary, &["commit", "-m", "seed src"]);
    let main_base = current_head_commit(&primary).unwrap();

    // 1. Fail closed when repack is invoked on primary main checkout without allow_main.
    let main_repack_err = repack_run_worktree(&RepackWorktreeReq {
        worktree: primary.clone(),
        base_commit: main_base.clone(),
        mode: HandoffRepackMode::Squash,
        allow_main: false,
        squash_message: None,
    })
    .unwrap_err();
    assert_eq!(main_repack_err.code, ErrorCode::MainBranchProtected);

    let run_wt = create_managed_worktree(
        &CreateWorktreeReq {
            primary_worktree: primary.clone(),
            worktree_path: tmp.path().join("run-wt"),
            branch_name: "milestone/ac005-repack".to_owned(),
            base_ref: "main".to_owned(),
            copy_uncommitted_paths: vec![],
        },
        None,
    )
    .expect("create run worktree");

    let run_id = RunId::new("run-repack-01").unwrap();
    let policy = WorkspacePathPolicy::default();

    // Integrate two tasks into run_wt.
    let mut check_inputs = Vec::new();
    for (idx, task_name) in ["t1", "t2"].iter().enumerate() {
        let task_wt = create_task_worktree(
            &CreateWorktreeReq {
                primary_worktree: primary.clone(),
                worktree_path: tmp.path().join(format!("wt-{task_name}")),
                branch_name: format!("task/{task_name}"),
                base_ref: "milestone/ac005-repack".to_owned(),
                copy_uncommitted_paths: vec![],
            },
            None,
        )
        .expect("task wt");
        let initial_claim_tree = current_scope_tree(&task_wt.worktree, None, &policy).unwrap();
        let rel = format!("src/{task_name}.rs");
        fs::write(
            task_wt.worktree.join(&rel),
            format!("pub fn f_{idx}() -> usize {{ {idx} }}\n"),
        )
        .unwrap();
        let accepted_tree = current_scope_tree(&task_wt.worktree, None, &policy).unwrap();
        create_scoped_commit_with_expected(
            &ScopedCommitReq {
                worktree: task_wt.worktree.clone(),
                run_id: run_id.clone(),
                node_id: acdd_core::contracts::ids::NodeId::new(format!(
                    "task:{task_name}:deliver"
                ))
                .unwrap(),
                claim_revision: 1,
                base_head: task_wt.head_commit.clone(),
                admitted_scope: vec!["src/**".to_owned()],
                path_policy: policy.clone(),
                message: format!("deliver {task_name}"),
                allow_main: false,
            },
            None,
        )
        .unwrap();

        let task_ref = TaskRef::new(*task_name).unwrap();
        integrate_task_branch(&IntegrateTaskReq {
            target_worktree: run_wt.worktree.clone(),
            source_worktree: Some(task_wt.worktree.clone()),
            source_branch: format!("task/{task_name}"),
            run_id: run_id.clone(),
            task_ref: task_ref.clone(),
            accepted_tree: accepted_tree.clone(),
            allow_main: false,
        })
        .unwrap();

        check_inputs.push(TaskIntegrationCheckInput {
            task_ref,
            initial_claim_tree,
            accepted_tree,
            admitted_scope: vec!["src/**".to_owned()],
            downstream_tasks: vec![],
        });
    }

    // Add a pre-handoff polish commit touching src/t1.rs in run_wt.
    fs::write(
        run_wt.worktree.join("src/t1.rs"),
        "pub fn f_0() -> usize { 42 }\n",
    )
    .unwrap();
    super::super::support::git_cmd(&run_wt.worktree, &["add", "src/t1.rs"]);
    super::super::support::git_cmd(
        &run_wt.worktree,
        &["commit", "-m", "acdd(polish): refine t1"],
    );

    // scope_mode: lazy absorbs polish cleanly; strict rejects; off skips.
    assert!(verify_tasks_integrated_with_mode(
        &run_id,
        &run_wt.worktree,
        &check_inputs,
        HandoffScopeMode::Lazy
    )
    .unwrap()
    .is_empty());
    assert_eq!(
        verify_tasks_integrated_with_mode(
            &run_id,
            &run_wt.worktree,
            &check_inputs,
            HandoffScopeMode::Strict
        )
        .unwrap(),
        vec![TaskRef::new("t1").unwrap()]
    );
    assert!(verify_tasks_integrated_with_mode(
        &run_id,
        &run_wt.worktree,
        &check_inputs,
        HandoffScopeMode::Off
    )
    .unwrap()
    .is_empty());

    // Dirty worktree fails closed on repack.
    fs::write(run_wt.worktree.join("src/dirty.rs"), "// dirty\n").unwrap();
    let dirty_err = repack_run_worktree(&RepackWorktreeReq {
        worktree: run_wt.worktree.clone(),
        base_commit: run_wt.head_commit.clone(),
        mode: HandoffRepackMode::Squash,
        allow_main: false,
        squash_message: None,
    })
    .unwrap_err();
    assert_eq!(dirty_err.code, ErrorCode::ExternalGitDrift);
    fs::remove_file(run_wt.worktree.join("src/dirty.rs")).unwrap();

    // Repack squash preserves T_final and Acdd-Integrated trailers.
    let expected_tree = current_scope_tree(&run_wt.worktree, None, &policy).unwrap();
    let repack_resp = repack_run_worktree(&RepackWorktreeReq {
        worktree: run_wt.worktree.clone(),
        base_commit: run_wt.head_commit.clone(),
        mode: HandoffRepackMode::Squash,
        allow_main: false,
        squash_message: None,
    })
    .expect("repack squash");
    assert_eq!(repack_resp.commit_count, 1);
    assert_eq!(repack_resp.final_tree, expected_tree);
    let squashed_msg = super::super::support::git_cmd(
        &run_wt.worktree,
        &["show", "-s", "--format=%B", repack_resp.head_after.as_str()],
    );
    assert!(squashed_msg.contains("Acdd-Integrated: run-repack-01/t1/"));
    assert!(squashed_msg.contains("Acdd-Integrated: run-repack-01/t2/"));

    // 2. Ephemeral `save.handoff { commit_scope: true, repack: squash }`: drift fails closed; handoff & retry succeed.
    fs::create_dir_all(primary.join(".acdd/workflows")).unwrap();
    fs::write(primary.join(".acdd/workflows/er.yaml"), "version: 2\ninherit: none\ngit: { isolation: worktree, worktrees: manual }\nagents: { a1: { mode: inline } }\ngates:\n  - { id: handoff, agent: a1, save: { handoff: { commit_scope: true, repack: squash } } }\n").unwrap();
    let gcmd = |d: &std::path::Path, a: &[&str]| super::super::support::git_cmd(d, a);
    gcmd(&primary, &["add", ".acdd/workflows/er.yaml"]);
    gcmd(&primary, &["commit", "-m", "add er"]);
    let ad = load_adapter(&primary, None).unwrap();
    let pv = build_domain_providers(
        &primary,
        &ad,
        &crate::common::lint_of(&primary, &ad),
        None,
        vec![],
    )
    .unwrap();
    let eng = StateEngine::open(super::super::support::base_engine_config(&primary), pv).unwrap();
    let cr = CreateWorktreeReq {
        primary_worktree: primary,
        worktree_path: tmp.path().join("ewt"),
        branch_name: "milestone/er".into(),
        base_ref: "main".into(),
        copy_uncommitted_paths: vec![],
    };
    let wt = create_managed_worktree(&cr, None).unwrap();
    use acdd_state::usecases::dto::{StateCommand as Cmd, StateCommandOutput as Out};
    let start_ep = |g: &str| {
        let Out::Start(st) = eng
            .execute(Cmd::Start(StartReq {
                goal: Some(g.into()),
                workflow: Some(".acdd/workflows/er.yaml".into()),
                worktree_path: Some(wt.worktree.clone()),
                target_base: Some("main".into()),
                ..Default::default()
            }))
            .unwrap()
        else {
            unreachable!()
        };
        st.run.run_id
    };
    let claim_sub = |rid: &RunId| {
        let r = rid.as_str().to_owned();
        let (Cmd::Claim(mut cl), Cmd::Submit(mut sb)) = (
            swarm_claim_cmd(&r, Some("handoff"), "a1"),
            swarm_pass_cmd(&r, "handoff", "a1"),
        ) else {
            unreachable!()
        };
        (cl.worktree, sb.worktree) = (Some(wt.worktree.clone()), Some(wt.worktree.clone()));
        eng.execute(Cmd::Claim(cl)).unwrap();
        sb
    };
    let rid0 = start_ep("e-0");
    for f in ["c1.rs", "c2.rs"] {
        fs::write(wt.worktree.join(format!("src/{f}")), "// r\n").unwrap();
        gcmd(&wt.worktree, &["add", &format!("src/{f}")]);
        gcmd(&wt.worktree, &["commit", "-m", f]);
    }
    let sb0 = claim_sub(&rid0);
    let head0 = current_head_commit(&wt.worktree).unwrap();
    gcmd(&wt.worktree, &["commit", "--allow-empty", "-m", "ext"]);
    let revs = || gcmd(&wt.worktree, &["rev-list", "--count", "main..HEAD"]);
    let n0 = revs();
    assert_eq!(
        eng.execute(Cmd::Submit(sb0.clone())).unwrap_err().code,
        ErrorCode::ExternalGitDrift
    );
    assert_eq!(revs(), n0);
    gcmd(&wt.worktree, &["reset", "--hard", head0.as_str()]);
    let Out::Submit(sub0) = eng.execute(Cmd::Submit(sb0)).unwrap() else {
        unreachable!()
    };
    let oid = sub0.committed_oid.unwrap();
    assert!(
        gcmd(&wt.worktree, &["rev-parse", &format!("{oid}^")]).trim() != head0.as_str()
            && revs().trim() == "2"
    );

    let rid1 = start_ep("e-1");
    let sb1 = claim_sub(&rid1);
    let pre = create_scoped_commit_with_expected(
        &ScopedCommitReq {
            worktree: wt.worktree,
            run_id: rid1,
            node_id: acdd_core::contracts::ids::NodeId::new("root:handoff").unwrap(),
            claim_revision: 1,
            base_head: oid,
            admitted_scope: vec!["**".into()],
            path_policy: policy,
            message: "acdd(root:handoff): crash-retry".into(),
            allow_main: false,
        },
        None,
    )
    .unwrap()
    .committed_oid
    .unwrap();
    let Out::Submit(sub1) = eng.execute(Cmd::Submit(sb1)).unwrap() else {
        unreachable!()
    };
    assert_eq!(sub1.committed_oid, Some(pre));
}

#[test]
fn archive_spec_rewrites_relative_links_atomically_and_fails_closed_on_broken_links() {
    let tmp = ScopedTempDir::create("acdd-swarm-archive-links").expect("tempdir");
    let primary = tmp.path().join("primary");
    fs::create_dir_all(&primary).unwrap();
    super::super::support::init_git_repo_on_branch(&primary, "main");
    fs::create_dir_all(primary.join("docs/milestones")).unwrap();
    fs::write(primary.join("docs/bar.md"), "# Bar\n").unwrap();
    fs::write(primary.join("docs/milestones/foo.md"), "# Foo\n").unwrap();
    fs::write(
        primary.join("ROADMAP.md"),
        "# Roadmap\n- [AC-005](docs/milestones/AC-005.md)\n",
    )
    .unwrap();
    fs::write(
        primary.join("docs/milestones/AC-006.md"),
        "# AC-006\nDepends on [AC-005](AC-005.md).\n",
    )
    .unwrap();
    let fenced = "~~~\n[missing](does-not-exist.md)\n~~~\n````\n```\n[gone](gone.md)\n````\n";
    let spec_md = &format!("# AC-005\nSee [foo](foo.md) and [bar](../bar.md).\n{fenced}");
    fs::write(primary.join("docs/milestones/AC-005.md"), spec_md).unwrap();
    super::super::support::git_cmd(&primary, &["add", "."]);
    super::super::support::git_cmd(&primary, &["commit", "-m", "seed docs"]);

    let run_wt = create_managed_worktree(
        &CreateWorktreeReq {
            primary_worktree: primary.clone(),
            worktree_path: tmp.path().join("run-wt"),
            branch_name: "milestone/ac005-arch".to_owned(),
            base_ref: "main".to_owned(),
            copy_uncommitted_paths: vec![],
        },
        None,
    )
    .unwrap();
    let run_id = RunId::new("run-arch-01").unwrap();

    // 1. Broken relative link aborts handoff before mutating disk or creating a commit.
    let broken_md = "# AC-005\nBroken [missing](does-not-exist.md).\n";
    let head_before = current_head_commit(&run_wt.worktree).unwrap();
    let err = archive_spec_with_git(&ArchiveCommitReq {
        worktree: run_wt.worktree.clone(),
        run_id: run_id.clone(),
        node_id: acdd_core::contracts::ids::NodeId::new("root:handoff").unwrap(),
        claim_revision: 1,
        run_base_head: Some(run_wt.head_commit.clone()),
        spec_relpath: "docs/milestones/AC-005.md".to_owned(),
        archive_relpath: "docs/milestones/archive/AC-005.md".to_owned(),
        rendered_archive_markdown: broken_md.to_owned(),
        rendered_archive_digest: sha256_hex(broken_md.as_bytes()),
        should_commit: true,
        allow_main: false,
        commit_message: "archive AC-005".to_owned(),
    })
    .unwrap_err();
    assert_eq!(err.code, ErrorCode::ExternalGitDrift);
    assert_eq!(current_head_commit(&run_wt.worktree).unwrap(), head_before);
    assert!(!run_wt
        .worktree
        .join("docs/milestones/archive/AC-005.md")
        .exists());

    // 2. Valid relative links rewrite atomically in archived spec, ROADMAP.md, and active milestones.
    let resp = archive_spec_with_git(&ArchiveCommitReq {
        worktree: run_wt.worktree.clone(),
        run_id,
        node_id: acdd_core::contracts::ids::NodeId::new("root:handoff").unwrap(),
        claim_revision: 1,
        run_base_head: Some(run_wt.head_commit),
        spec_relpath: "docs/milestones/AC-005.md".to_owned(),
        archive_relpath: "docs/milestones/archive/AC-005.md".to_owned(),
        rendered_archive_markdown: spec_md.to_owned(),
        rendered_archive_digest: sha256_hex(spec_md.as_bytes()),
        should_commit: true,
        allow_main: false,
        commit_message: "archive AC-005".to_owned(),
    })
    .expect("archive with link rewrite");
    assert!(resp.committed_oid.is_some());
    assert!(!run_wt.worktree.join("docs/milestones/AC-005.md").exists());

    let archived =
        fs::read_to_string(run_wt.worktree.join("docs/milestones/archive/AC-005.md")).unwrap();
    assert!(archived.contains("[foo](../foo.md)"), "{archived}");
    assert!(archived.contains("[bar](../../bar.md)"), "{archived}");
    assert!(
        archived.ends_with(fenced),
        "fenced links stay verbatim: {archived}"
    );

    let roadmap = fs::read_to_string(run_wt.worktree.join("ROADMAP.md")).unwrap();
    assert!(
        roadmap.contains("(docs/milestones/archive/AC-005.md)"),
        "{roadmap}"
    );

    let sibling = fs::read_to_string(run_wt.worktree.join("docs/milestones/AC-006.md")).unwrap();
    assert!(sibling.contains("(archive/AC-005.md)"), "{sibling}");
}

#[test]
fn lockfree_save_none_claims_and_cas_race_under_held_repo_lock() {
    let tmp = ScopedTempDir::create("acdd-swarm-lockfree-cas").expect("tempdir");
    let primary = tmp.path().join("primary");
    fs::create_dir_all(&primary).unwrap();
    super::super::support::init_git_repo_on_branch(&primary, "main");
    fs::write(primary.join("README.md"), "# Lockfree test\n").unwrap();
    super::super::support::git_cmd(&primary, &["add", "."]);
    super::super::support::git_cmd(&primary, &["commit", "-m", "seed"]);

    let wf_yaml = r#"version: 2
inherit: none
agents:
  worker:
    mode: subagent
commands:
  ok_cmd:
    command: "true"
gates:
  - id: checks
    mode: parallel
    max_concurrency: 2
    gates:
      - id: a
        agent: worker
        command: ok_cmd
        proof: command
        save: none
      - id: b
        agent: worker
        proof: none
        save: none
"#;
    fs::create_dir_all(primary.join(".acdd/workflows")).unwrap();
    fs::write(primary.join(".acdd/workflows/lockfree.yaml"), wf_yaml).unwrap();

    let config = super::super::support::base_engine_config(&primary);
    let engine = StateEngine::open(config, Arc::new(CompositeDomainProvider::default())).unwrap();

    let run_id = match engine
        .execute(StateCommand::Start(StartReq {
            workflow: Some(".acdd/workflows/lockfree.yaml".to_owned()),
            goal: Some("lockfree cas".to_owned()),
            in_place: true,
            ..Default::default()
        }))
        .unwrap()
    {
        StateCommandOutput::Start(s) => s.run.run_id.to_string(),
        other => panic!("unexpected start output: {other:?}"),
    };

    // Hold `.git/acdd/repo.lock` externally across all `save: none` claims, verifies, and submits.
    let _external_repo_lock = acquire_exclusive(&primary.join(".git/acdd/repo.lock")).unwrap();

    // Multi-threaded `node: None` self-claim race under SQLite CAS retry: both threads succeed on distinct shards.
    let claimed_cursors = std::thread::scope(|s| {
        let h1 = s.spawn(|| {
            engine.execute(StateCommand::Claim(ClaimReq {
                run: Some(run_id.clone()),
                node: None,
                worker_id: WorkerId::new("w-race-1").unwrap(),
                session_fingerprint: None,
                force: false,
                steal_remote: false,
                worktree: None,
                detail: Detail::Compact,
            }))
        });
        let h2 = s.spawn(|| {
            engine.execute(StateCommand::Claim(ClaimReq {
                run: Some(run_id.clone()),
                node: None,
                worker_id: WorkerId::new("w-race-2").unwrap(),
                session_fingerprint: None,
                force: false,
                steal_remote: false,
                worktree: None,
                detail: Detail::Compact,
            }))
        });
        let r1 = h1.join().unwrap().expect("thread 1 lock-free claim");
        let r2 = h2.join().unwrap().expect("thread 2 lock-free claim");
        let c1 = match r1 {
            StateCommandOutput::Claim(c) => (c.node_cursor.to_string(), c.worker_id.to_string()),
            other => panic!("unexpected output: {other:?}"),
        };
        let c2 = match r2 {
            StateCommandOutput::Claim(c) => (c.node_cursor.to_string(), c.worker_id.to_string()),
            other => panic!("unexpected output: {other:?}"),
        };
        [c1, c2]
    });
    assert_ne!(claimed_cursors[0].0, claimed_cursors[1].0);

    // Racing a third worker onto already-claimed `checks.a` fails closed without partial state.
    let loser = engine
        .execute(StateCommand::Claim(ClaimReq {
            run: Some(run_id.clone()),
            node: Some("checks.a".to_owned()),
            worker_id: WorkerId::new("w-loser").unwrap(),
            session_fingerprint: None,
            force: false,
            steal_remote: false,
            worktree: None,
            detail: Detail::Compact,
        }))
        .unwrap_err();
    assert_eq!(loser.code, ErrorCode::TaskAlreadyClaimed);

    // Non-pure `save: none` gate (`checks.a` with `command:` + `proof: command`) verifies and submits lock-free.
    let worker_a = claimed_cursors
        .iter()
        .find(|(c, _)| c == "checks.a")
        .map(|(_, w)| w.clone())
        .unwrap();
    let worker_b = claimed_cursors
        .iter()
        .find(|(c, _)| c == "checks.b")
        .map(|(_, w)| w.clone())
        .unwrap();
    engine
        .execute(StateCommand::Verify(VerifyReq {
            run: Some(run_id.clone()),
            node: "checks.a".to_owned(),
            worker_id: Some(WorkerId::new(&worker_a).unwrap()),
            test_target: None,
            claim_revision: None,
            worktree: None,
        }))
        .expect("non-pure save: none verify must succeed while repo.lock is held");

    let submit_branch = |cursor: &'static str, worker: String| {
        engine.execute(StateCommand::Submit(Box::new(SubmitReq {
            run: Some(run_id.clone()),
            node: cursor.to_owned(),
            action: SubmitAction::Pass,
            worker_id: WorkerId::new(worker).unwrap(),
            claim_revision: None,
            test_target: None,
            rejection_findings: None,
            custom_evidence: None,
            verified_invariants: Vec::new(),
            summary: Some("passed lock-free".to_owned()),
            allow_main: false,
            worktree: None,
        })))
    };
    std::thread::scope(|s| {
        let sa = s.spawn(|| submit_branch("checks.a", worker_a));
        let sb = s.spawn(|| submit_branch("checks.b", worker_b));
        sa.join()
            .unwrap()
            .expect("concurrent save: none submit a must succeed under CAS retry");
        sb.join()
            .unwrap()
            .expect("concurrent save: none submit b must succeed under CAS retry");
    });
    drop(_external_repo_lock);

    // Mixed-task (`save: none` -> `save: commit`) and scoped `save: none` under `Worktree + Managed`:
    // `claim`, `verify`, and `submit` on the `save: none` gate must all succeed under a held `repo.lock`
    // without creating a worktree or computing `TreeOid` snapshots.
    let mixed_wf = r#"version: 2
inherit: none
git: { isolation: worktree, worktrees: managed }
agents:
  worker:
    mode: subagent
commands:
  ok_cmd:
    command: "true"
gates:
  - id: tasks
    swarm:
      over: input.items
      gates:
        - id: check
          agent: worker
          command: ok_cmd
          proof: command
          save: none
          scope: ["README.md"]
        - id: commit_step
          agent: worker
          need: [check]
          proof: none
          save: commit
          scope: ["README.md"]
"#;
    fs::write(
        primary.join(".acdd/workflows/mixed_lockfree.yaml"),
        mixed_wf,
    )
    .unwrap();
    super::super::support::git_cmd(&primary, &["add", "."]);
    super::super::support::git_cmd(&primary, &["commit", "-m", "mixed lockfree wf"]);

    let mixed_run = match engine
        .execute(StateCommand::Start(StartReq {
            workflow: Some(".acdd/workflows/mixed_lockfree.yaml".to_owned()),
            goal: Some("mixed lockfree".to_owned()),
            inputs: Some(serde_json::json!({ "items": [{ "id": "m1" }] })),
            ..Default::default()
        }))
        .unwrap()
    {
        StateCommandOutput::Start(s) => s.run.run_id.to_string(),
        other => panic!("unexpected start output: {other:?}"),
    };

    let _mixed_repo_lock = acquire_exclusive(&primary.join(".git/acdd/repo.lock")).unwrap();
    let StateCommandOutput::Claim(mixed_claim) = engine
        .execute(StateCommand::Claim(ClaimReq {
            run: Some(mixed_run.clone()),
            node: Some("m1.check".to_owned()),
            worker_id: WorkerId::new("w-mixed").unwrap(),
            session_fingerprint: None,
            force: false,
            steal_remote: false,
            worktree: None,
            detail: Detail::Compact,
        }))
        .expect("scoped/mixed save:none claim must succeed under held repo.lock")
    else {
        panic!("expected Claim");
    };
    assert!(
        !primary
            .join(".worktrees")
            .join(format!("{mixed_run}-m1"))
            .exists(),
        "save:none claim in mixed task must not create managed task worktree: {:?}",
        mixed_claim.worktree
    );
    engine
        .execute(StateCommand::Verify(VerifyReq {
            run: Some(mixed_run.clone()),
            node: "m1.check".to_owned(),
            worker_id: Some(WorkerId::new("w-mixed").unwrap()),
            claim_revision: None,
            test_target: None,
            worktree: None,
        }))
        .expect("scoped/mixed save:none verify must succeed under held repo.lock");
    engine
        .execute(StateCommand::Submit(Box::new(SubmitReq {
            run: Some(mixed_run),
            node: "m1.check".to_owned(),
            action: SubmitAction::Pass,
            worker_id: WorkerId::new("w-mixed").unwrap(),
            claim_revision: None,
            test_target: None,
            rejection_findings: None,
            custom_evidence: None,
            verified_invariants: Vec::new(),
            summary: Some("mixed save:none passed".to_owned()),
            allow_main: false,
            worktree: None,
        })))
        .expect("scoped/mixed save:none submit must succeed under held repo.lock");
}

#[test]
fn parallel_save_non_none_overlapping_scope_conflicts_while_disjoint_succeeds() {
    let make_wf = |scope_a: &str, scope_b: &str| {
        format!(
            r#"version: 2
inherit: none
agents:
  worker:
    mode: subagent
gates:
  - id: edits
    mode: parallel
    max_concurrency: 2
    gates:
      - id: a
        agent: worker
        proof: none
        save: commit
        scope: ["{scope_a}"]
      - id: b
        agent: worker
        proof: none
        save: commit
        scope: ["{scope_b}"]
"#
        )
    };

    let setup_git_harness = |wf_content: &str| {
        let h = RunHarness::on_disk(vec![]).unwrap();
        let root = h.workspace_root().unwrap().to_path_buf();
        super::super::support::init_git_repo_on_branch(&root, "main");
        fs::create_dir_all(root.join(".acdd/workflows")).unwrap();
        fs::write(root.join(".acdd/workflows/scope.yaml"), wf_content).unwrap();
        super::super::support::git_cmd(&root, &["add", "."]);
        super::super::support::git_cmd(&root, &["commit", "-m", "seed"]);
        let cfg = super::super::support::base_engine_config(&root);
        (h, cfg)
    };
    let provider = CompositeDomainProvider::default();

    let claim_req = |run_id: &str, node: &str, worker: &str| {
        StateCommand::Claim(ClaimReq {
            run: Some(run_id.to_owned()),
            node: Some(node.to_owned()),
            worker_id: WorkerId::new(worker).unwrap(),
            session_fingerprint: None,
            force: false,
            steal_remote: false,
            worktree: None,
            detail: Detail::Compact,
        })
    };

    // 1. Overlapping scopes without worktree isolation -> TASK_SCOPE_CONFLICT.
    let (h_overlap, cfg_overlap) = setup_git_harness(&make_wf("src/**", "src/api/**"));
    let run_overlap = match h_overlap
        .execute(
            &cfg_overlap,
            &provider,
            StateCommand::Start(StartReq {
                workflow: Some(".acdd/workflows/scope.yaml".to_owned()),
                goal: Some("overlap".to_owned()),
                in_place: true,
                ..Default::default()
            }),
        )
        .unwrap()
    {
        StateCommandOutput::Start(s) => s.run.run_id.to_string(),
        other => panic!("unexpected start output: {other:?}"),
    };
    h_overlap
        .execute(
            &cfg_overlap,
            &provider,
            claim_req(&run_overlap, "edits.a", "w-a"),
        )
        .unwrap();
    let err = h_overlap
        .execute(
            &cfg_overlap,
            &provider,
            claim_req(&run_overlap, "edits.b", "w-b"),
        )
        .unwrap_err();
    assert_eq!(err.code, ErrorCode::TaskScopeConflict);

    // 2. Disjoint scopes -> both parallel claims succeed.
    let (h_disjoint, cfg_disjoint) = setup_git_harness(&make_wf("src/a/**", "src/b/**"));
    let run_disjoint = match h_disjoint
        .execute(
            &cfg_disjoint,
            &provider,
            StateCommand::Start(StartReq {
                workflow: Some(".acdd/workflows/scope.yaml".to_owned()),
                goal: Some("disjoint".to_owned()),
                in_place: true,
                ..Default::default()
            }),
        )
        .unwrap()
    {
        StateCommandOutput::Start(s) => s.run.run_id.to_string(),
        other => panic!("unexpected start output: {other:?}"),
    };
    for (cursor, worker) in [("edits.a", "w-a"), ("edits.b", "w-b")] {
        h_disjoint
            .execute(
                &cfg_disjoint,
                &provider,
                claim_req(&run_disjoint, cursor, worker),
            )
            .expect("disjoint save: commit parallel claims should succeed");
    }
    let sub_a = match h_disjoint
        .execute(
            &cfg_disjoint,
            &provider,
            swarm_pass_cmd(&run_disjoint, "edits.a", "w-a"),
        )
        .expect("edits.a save: commit submit must succeed")
    {
        StateCommandOutput::Submit(s) => s,
        other => panic!("unexpected submit: {other:?}"),
    };
    assert_eq!(
        sub_a.run_status,
        acdd_state::types::RunStatus::Active,
        "child save: commit branch must not complete run while edits.b is in-flight"
    );
    let sub_b = match h_disjoint
        .execute(
            &cfg_disjoint,
            &provider,
            swarm_pass_cmd(&run_disjoint, "edits.b", "w-b"),
        )
        .expect("edits.b save: commit submit must succeed")
    {
        StateCommandOutput::Submit(s) => s,
        other => panic!("unexpected submit: {other:?}"),
    };
    assert_eq!(
        sub_b.run_status,
        acdd_state::types::RunStatus::Completed,
        "completing final branch of terminal container must complete run"
    );

    // 3. Overlapping scopes in distinct worktrees bypass TASK_SCOPE_CONFLICT.
    let (h_wt, cfg_wt) = setup_git_harness(&make_wf("src/**", "src/api/**"));
    let wt_b = h_wt.workspace_root().unwrap().join(".worktrees/wt-b");
    super::super::support::git_cmd(
        h_wt.workspace_root().unwrap(),
        &[
            "worktree",
            "add",
            "-b",
            "parallel/wt-b",
            wt_b.to_str().unwrap(),
        ],
    );
    let run_wt = match h_wt
        .execute(
            &cfg_wt,
            &provider,
            StateCommand::Start(StartReq {
                workflow: Some(".acdd/workflows/scope.yaml".to_owned()),
                goal: Some("distinct worktrees".to_owned()),
                in_place: false,
                ..Default::default()
            }),
        )
        .unwrap()
    {
        StateCommandOutput::Start(s) => s.run.run_id.to_string(),
        other => panic!("unexpected start output: {other:?}"),
    };
    h_wt.execute(&cfg_wt, &provider, claim_req(&run_wt, "edits.a", "w-a"))
        .unwrap();
    h_wt.execute(
        &cfg_wt,
        &provider,
        StateCommand::Claim(ClaimReq {
            run: Some(run_wt),
            node: Some("edits.b".to_owned()),
            worker_id: WorkerId::new("w-b").unwrap(),
            session_fingerprint: None,
            force: false,
            steal_remote: false,
            worktree: Some(wt_b),
            detail: Detail::Compact,
        }),
    )
    .expect("distinct worktree must bypass TASK_SCOPE_CONFLICT");
}

#[test]
fn save_none_task_gate_closes_container_respects_repo_lock_when_snapshot_refs_exist() {
    use super::super::support::{base_engine_config, git_cmd, init_git_repo_on_branch};
    use crate::common::Workspace;

    let run_case = |build_save: &str, expect_lock_conflict: bool| {
        let ws = Workspace::new();
        init_git_repo_on_branch(ws.root(), "dev");
        ws.write(".gitignore", ".acdd/\n");
        ws.write(
            "docs/milestones/AC-CLOSE.md",
            "---\nid: AC-CLOSE\ntitle: Close Lock\nstatus: planned\n---\n# Close\n\n### task: t1\n```yaml\ntask_ref: t1\ntarget: close lock\nscope: [src/lib.rs]\n```\n",
        );
        ws.write(
            ".acdd/workflows/close-lock.yaml",
            &format!(
                r#"version: 2
inherit: none
git: {{ isolation: in_place, worktrees: manual }}
agents:
  worker:
    mode: subagent
gates:
  - id: tasks
    swarm:
      over: spec.tasks
      gates:
        - id: build
          agent: worker
          proof: none
          save: {build_save}
          pass: deliver
        - id: deliver
          agent: worker
          need: [build]
          proof: none
          save: none
  - id: finish
    need: [tasks.deliver]
    proof: none
    save: none
"#
            ),
        );
        git_cmd(ws.root(), &["add", "."]);
        git_cmd(ws.root(), &["commit", "-m", "seed close lock"]);

        let adapter = load_adapter(ws.root(), None).unwrap();
        let providers = build_domain_providers(
            ws.root(),
            &adapter,
            &crate::common::lint_of(ws.root(), &adapter),
            None,
            Vec::new(),
        )
        .unwrap();
        let engine = StateEngine::open(base_engine_config(ws.root()), providers).unwrap();
        let StateCommandOutput::Start(start) = engine
            .execute(StateCommand::Start(StartReq {
                spec_path: Some("docs/milestones/AC-CLOSE.md".to_owned()),
                workflow: Some(".acdd/workflows/close-lock.yaml".to_owned()),
                in_place: true,
                ..StartReq::default()
            }))
            .unwrap()
        else {
            panic!("expected StartResp");
        };
        let run_str = start.run.run_id.to_string();

        let claim = |cursor: &str, worker: &str| {
            StateCommand::Claim(ClaimReq {
                run: Some(run_str.clone()),
                node: Some(cursor.to_owned()),
                worker_id: WorkerId::new(worker).unwrap(),
                force: false,
                worktree: None,
                session_fingerprint: None,
                detail: Detail::Compact,
                steal_remote: false,
            })
        };
        let pass = |cursor: &str, worker: &str| {
            StateCommand::Submit(Box::new(SubmitReq {
                run: Some(run_str.clone()),
                node: cursor.to_owned(),
                action: SubmitAction::Pass,
                worker_id: WorkerId::new(worker).unwrap(),
                claim_revision: None,
                test_target: None,
                rejection_findings: None,
                custom_evidence: None,
                verified_invariants: Vec::new(),
                summary: None,
                allow_main: false,
                worktree: None,
            }))
        };

        engine.execute(claim("t1.build", "w1")).unwrap();
        engine.execute(pass("t1.build", "w1")).unwrap();
        engine.execute(claim("t1.deliver", "w2")).unwrap();

        let lock = acquire_exclusive(&ws.root().join(".git/acdd/repo.lock")).unwrap();
        let res = engine.execute(pass("t1.deliver", "w2"));
        res.expect("closing save: none gate must stay lock-free even when snapshot refs exist");
        drop(lock);
        if expect_lock_conflict {
            engine.execute(claim("finish", "w3")).unwrap();
            engine.execute(pass("finish", "w3")).unwrap();
        }
    };

    run_case("none", false);
    run_case("snapshot", false);
}

#[test]
fn managed_worktree_swarm_allocates_per_shard_worktrees_only_for_mutating_gates() {
    let h_wt = RunHarness::on_disk(vec!["docs/milestones".to_owned()]).unwrap();
    let root_wt = h_wt.workspace_root().unwrap().to_path_buf();
    let (cfg_wt, provider_wt) = init_swarm_test_repo_at(&root_wt);
    std::fs::write(
        root_wt.join(".acdd/workflows/wt_swarm.yaml"),
        r#"version: 2
git:
  isolation: worktree
  worktrees: managed
agents:
  w: { mode: inline }
gates:
  - id: shards
    agent: w
    save: commit
    swarm:
      over:
        items: ["s1", "s2"]
"#,
    )
    .unwrap();
    super::super::support::git_cmd(&root_wt, &["add", "."]);
    super::super::support::git_cmd(&root_wt, &["commit", "-m", "init wt_swarm"]);
    let StateCommandOutput::Start(s_wt) = h_wt
        .execute(
            &cfg_wt,
            &provider_wt,
            StateCommand::Start(StartReq {
                goal: Some("wt-shards".to_owned()),
                workflow: Some(".acdd/workflows/wt_swarm.yaml".to_owned()),
                in_place: false,
                ..Default::default()
            }),
        )
        .unwrap()
    else {
        panic!("expected Start");
    };
    let run_wt = s_wt.run.run_id.as_str().to_owned();
    let g_wt_start = h_wt
        .reader()
        .load_run_graph(&s_wt.run.run_id)
        .unwrap()
        .unwrap();
    for nid in ["task:0", "task:0:shards", "task:1", "task:1:shards"] {
        assert!(
            g_wt_start
                .nodes
                .iter()
                .find(|n| n.node_id.as_str() == nid)
                .unwrap()
                .worktree
                .is_none(),
            "Worktree+Managed dynamic shard {nid} must leave worktree=None until claim"
        );
    }
    let StateCommandOutput::Claim(c_wt0) = h_wt
        .execute(
            &cfg_wt,
            &provider_wt,
            swarm_claim_cmd(&run_wt, Some("0.shards"), "w1"),
        )
        .unwrap()
    else {
        panic!("expected Claim");
    };
    let StateCommandOutput::Claim(c_wt1) = h_wt
        .execute(
            &cfg_wt,
            &provider_wt,
            swarm_claim_cmd(&run_wt, Some("1.shards"), "w2"),
        )
        .unwrap()
    else {
        panic!("expected Claim");
    };
    assert_ne!(
        c_wt0.worktree, c_wt1.worktree,
        "Worktree+Managed shards must allocate distinct per-shard worktrees"
    );
    assert!(
        c_wt0.worktree.ends_with("-0") && c_wt1.worktree.ends_with("-1"),
        "expected per-shard worktree suffixes -0 and -1, got {} and {}",
        c_wt0.worktree,
        c_wt1.worktree
    );

    // `save: none` `swarm:` shards in `Worktree + Managed` do NOT allocate per-shard worktrees
    // and `InPlace` `save: none` `swarm:` shards run concurrently even with overlapping/empty scopes.
    std::fs::write(
        root_wt.join(".acdd/workflows/wt_swarm_ro.yaml"),
        r#"version: 2
git:
  isolation: worktree
  worktrees: managed
agents:
  w: { mode: inline }
gates:
  - id: shards
    agent: w
    save: none
    swarm:
      over:
        items: ["r1", "r2"]
"#,
    )
    .unwrap();
    super::super::support::git_cmd(&root_wt, &["add", "."]);
    super::super::support::git_cmd(&root_wt, &["commit", "-m", "init wt_swarm_ro"]);
    let StateCommandOutput::Start(s_ro_wt) = h_wt
        .execute(
            &cfg_wt,
            &provider_wt,
            StateCommand::Start(StartReq {
                goal: Some("wt-ro-shards".to_owned()),
                workflow: Some(".acdd/workflows/wt_swarm_ro.yaml".to_owned()),
                in_place: false,
                ..Default::default()
            }),
        )
        .unwrap()
    else {
        panic!("expected Start");
    };
    let run_ro_wt = s_ro_wt.run.run_id.as_str().to_owned();
    let StateCommandOutput::Claim(c_ro_wt0) = h_wt
        .execute(
            &cfg_wt,
            &provider_wt,
            swarm_claim_cmd(&run_ro_wt, Some("0.shards"), "w1"),
        )
        .unwrap()
    else {
        panic!("expected Claim");
    };
    let StateCommandOutput::Claim(c_ro_wt1) = h_wt
        .execute(
            &cfg_wt,
            &provider_wt,
            swarm_claim_cmd(&run_ro_wt, Some("1.shards"), "w2"),
        )
        .unwrap()
    else {
        panic!("expected Claim");
    };
    assert_eq!(
        c_ro_wt0.worktree, c_ro_wt1.worktree,
        "save: none shards in Worktree+Managed must share the run worktree without per-shard allocation"
    );
    assert!(
        !c_ro_wt0.worktree.ends_with("-0") && !c_ro_wt1.worktree.ends_with("-1"),
        "save: none shards must not allocate -0/-1 worktrees: {} / {}",
        c_ro_wt0.worktree,
        c_ro_wt1.worktree
    );

    let StateCommandOutput::Start(s_ro_ip) = h_wt
        .execute(
            &cfg_wt,
            &provider_wt,
            StateCommand::Start(StartReq {
                goal: Some("ip-ro-shards".to_owned()),
                workflow: Some(".acdd/workflows/wt_swarm_ro.yaml".to_owned()),
                in_place: true,
                ..Default::default()
            }),
        )
        .unwrap()
    else {
        panic!("expected Start");
    };
    let run_ro_ip = s_ro_ip.run.run_id.as_str().to_owned();
    assert!(
        h_wt.execute(
            &cfg_wt,
            &provider_wt,
            swarm_claim_cmd(&run_ro_ip, Some("0.shards"), "w1"),
        )
        .is_ok(),
        "first InPlace save:none shard must claim"
    );
    let acdd_state::usecases::dto::StateQueryOutput::Next(next_ro_ip) =
        acdd_state::usecases::queries::execute_query(
            &cfg_wt,
            h_wt.reader(),
            &provider_wt,
            acdd_state::usecases::dto::StateQuery::Next(acdd_state::usecases::dto::NextReq {
                run: Some(run_ro_ip.clone()),
                ..Default::default()
            }),
        )
        .unwrap()
    else {
        panic!("expected Next");
    };
    assert!(
        next_ro_ip
            .ready_gates
            .iter()
            .any(|g| g.cursor.as_str() == "1.shards" || g.cursor.as_str() == "1"),
        "second InPlace save:none shard must remain schedule-eligible while first is in_progress: {:?}",
        next_ro_ip.ready_gates
    );
    assert!(
        h_wt.execute(
            &cfg_wt,
            &provider_wt,
            swarm_claim_cmd(&run_ro_ip, Some("1.shards"), "w2"),
        )
        .is_ok(),
        "second InPlace save:none shard must claim concurrently with overlapping/empty scope"
    );
}

#[test]
fn save_none_with_diff_files_reopen_and_dirty_worktree_contract() {
    let (_tmp, cfg, provider) = setup_swarm_test_repo("wave3-r4-diff-reopen");
    let root = _tmp.path();
    std::fs::write(
        root.join(".acdd/workflows/diff_and_reopen.yaml"),
        r#"version: 2
agents:
  a1: { mode: inline }
gates:
  - id: box
    gates:
      - id: s1
        agent: a1
        save: none
        scope: ["src/**"]
        swarm:
          over:
            items: ["x"]
  - id: after_diff
    agent: a1
    save: none
    when: "diff.files"
"#,
    )
    .unwrap();
    super::super::support::git_cmd(root, &["add", "."]);
    super::super::support::git_cmd(root, &["commit", "-m", "prep diff_and_reopen"]);
    let h8 = RunHarness::in_memory().unwrap();
    let run8 = start_in_mem_run(
        &h8,
        &cfg,
        &provider,
        ".acdd/workflows/diff_and_reopen.yaml",
        "diff-reopen",
    )
    .as_str()
    .to_owned();
    h8.execute(&cfg, &provider, swarm_claim_cmd(&run8, Some("0.s1"), "a1"))
        .unwrap();
    h8.execute(
        &cfg,
        &provider,
        StateCommand::Reopen(acdd_state::usecases::dto::ReopenReq {
            run: Some(run8.clone()),
            node: "box".to_owned(),
            reason: Some("reopen container".to_owned()),
            cascade: false,
        }),
    )
    .unwrap();
    let g8_reopen = h8
        .reader()
        .load_run_graph(&RunId::new(&run8).unwrap())
        .unwrap()
        .unwrap();
    assert_eq!(
        g8_reopen
            .nodes
            .iter()
            .find(|n| n.node_id.as_str() == "task:0:s1")
            .unwrap()
            .status,
        NodeStatus::Ready
    );
    assert!(
        g8_reopen.claims.iter().all(|c| c.ended_at.is_some()),
        "reopen on container must close active TaskGate claims"
    );
    h8.execute(&cfg, &provider, swarm_claim_cmd(&run8, Some("0.s1"), "a1"))
        .unwrap();
    std::fs::write(root.join("src/lib.rs"), "pub fn ok() -> bool { true }\n").unwrap();
    h8.execute(&cfg, &provider, swarm_pass_cmd(&run8, "0.s1", "a1"))
        .unwrap();
    let g8_after = h8
        .reader()
        .load_run_graph(&RunId::new(&run8).unwrap())
        .unwrap()
        .unwrap();
    assert_eq!(
        g8_after
            .nodes
            .iter()
            .find(|n| n.node_id.as_str() == "root:after_diff")
            .unwrap()
            .status,
        NodeStatus::Ready,
        "when: diff.files must evaluate true after save:none submit when tracked file changed"
    );

    // Dirty worktree + save: none gate in workflow using diff.files must not fail OutOfScopeChanges.
    let h_dirty = RunHarness::on_disk(vec!["docs/milestones".to_owned()]).unwrap();
    let root_dirty = h_dirty.workspace_root().unwrap().to_path_buf();
    let (cfg_dirty, prov_dirty) = init_swarm_test_repo_at(&root_dirty);
    std::fs::write(
        root_dirty.join(".acdd/workflows/r8_dirty_diff.yaml"),
        r#"version: 2
agents:
  a1: { mode: inline }
gates:
  - id: g1
    agent: a1
    save: none
    pass: g2
  - id: g2
    agent: a1
    save: none
    when: "diff.files"
"#,
    )
    .unwrap();
    super::super::support::git_cmd(&root_dirty, &["add", "."]);
    super::super::support::git_cmd(&root_dirty, &["commit", "-m", "prep dirty diff"]);
    std::fs::write(root_dirty.join("README.md"), "dirty out-of-scope change\n").unwrap();
    let StateCommandOutput::Start(s_dirty) = h_dirty
        .execute(
            &cfg_dirty,
            &prov_dirty,
            StateCommand::Start(StartReq {
                goal: Some("dirty diff test".to_owned()),
                workflow: Some(".acdd/workflows/r8_dirty_diff.yaml".to_owned()),
                in_place: true,
                ..Default::default()
            }),
        )
        .unwrap()
    else {
        panic!("expected Start");
    };
    let run_dirty = s_dirty.run.run_id.as_str().to_owned();
    h_dirty
        .execute(
            &cfg_dirty,
            &prov_dirty,
            swarm_claim_cmd(&run_dirty, Some("g1"), "a1"),
        )
        .unwrap();
    h_dirty
        .execute(
            &cfg_dirty,
            &prov_dirty,
            swarm_pass_cmd(&run_dirty, "g1", "a1"),
        )
        .unwrap();
    let g_dirty = h_dirty
        .reader()
        .load_run_graph(&s_dirty.run.run_id)
        .unwrap()
        .unwrap();
    assert_eq!(
        g_dirty
            .nodes
            .iter()
            .find(|n| n.node_id.as_str() == "root:g2")
            .unwrap()
            .status,
        NodeStatus::Ready
    );
}
