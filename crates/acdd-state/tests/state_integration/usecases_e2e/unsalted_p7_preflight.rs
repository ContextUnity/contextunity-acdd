use super::*;
use acdd_state::context::ClaimResp;
use acdd_state::usecases::dto::StartResp;
use acdd_state::usecases::StateEngineConfig;

fn claim(eng: &StateEngine, rid: &str, node: &str, worker: &str) -> ClaimResp {
    claim_node(eng, rid, node, worker, None, false, false, None).unwrap()
}

#[test]
fn seam_git_e2e_unsalted_check_and_nocommit_archive_recovery() {
    // 2. Unsalted check + fail-closed no-commit archive recovery matrix.
    let nocommit_tmp = make_temp_dir("nocommit-rec");
    let nroot = nocommit_tmp.path();
    init_git_repo(nroot, "main");
    fs::create_dir_all(nroot.join("docs/milestones/archive")).unwrap();
    let nc_p = write_profile(
        nroot,
        "nocommit.yaml",
        r#"version: 2
inherit: none
git: { isolation: in_place, worktrees: manual }
commands:
  build_cmd:
    command: "sh -c 'printf \"test %s ... ok\\n\" \"$2\"; exit 0' -- {test_filter}"
    test_filter: "--filter {test}"
gates:
  - id: pre
    proof: command
    command: build_cmd
    checks: [{ check: http.headers }]
    save: none
  - id: tasks
    swarm:
      over: spec.tasks
      gates:
        - id: prep
          proof: none
          pass: work
        - id: work
          proof: none
          need: [prep]
  - id: handoff
    proof: none
    need: [pre]
    save:
      handoff: { commit_scope: false, immutable: true, archive: true, prune: true }
"#,
    );
    fs::write(nroot.join("docs/milestones/AC-300.md"), "---\nid: AC-300\ntitle: NoCommit Recovery\nstatus: planned\n---\n### task: t1\n```yaml\ntask_ref: t1\ntarget: work\nscope: [src/lib.rs]\n```\n").unwrap();
    git_ok(nroot, &["add", "."]);
    git_ok(nroot, &["commit", "-m", "seed nocommit"]);
    let ncfg = base_config(nroot);
    let (nmock, nprov) = build_provider_with_mock(&ncfg.modules);
    let neng = StateEngine::open(ncfg, nprov).unwrap();
    let nstart = start_run(
        &neng,
        StartReq {
            spec_path: Some("docs/milestones/AC-300.md".to_owned()),
            workflow: Some(nc_p),
            in_place: true,
            ..StartReq::default()
        },
    )
    .unwrap();
    let nrid = nstart.run.run_id.to_string();

    let pre_c = claim(&neng, &nrid, "pre", "w-nc");
    nmock.set_unsalted_check(true);
    assert!(
        verify_node(
            &neng,
            &nrid,
            "pre",
            "w-nc",
            Some("t_unsalted"),
            Some(pre_c.claim_revision)
        )
        .unwrap()
        .passed
    );
    nmock.set_fail_check(true);
    let mut unsalted_req = pass_req(&nrid, "pre", "w-nc", Some(pre_c.claim_revision), true);
    unsalted_req.test_target = Some("t_unsalted".to_owned());
    assert_eq!(
        submit_req(&neng, unsalted_req).unwrap_err().code,
        ErrorCode::TaskProofUnobserved
    );
    nmock.set_fail_check(false);
    nmock.set_unsalted_check(false);

    verify_node(
        &neng,
        &nrid,
        "pre",
        "w-nc",
        Some("t_ok"),
        Some(pre_c.claim_revision),
    )
    .unwrap();
    let mut pre_ok_req = pass_req(&nrid, "pre", "w-nc", Some(pre_c.claim_revision), true);
    pre_ok_req.test_target = Some("t_ok".to_owned());
    submit_req(&neng, pre_ok_req).unwrap();
    let t1_p = claim(&neng, &nrid, "t1.prep", "w-nc");
    submit_req(
        &neng,
        pass_req(&nrid, "t1.prep", "w-nc", Some(t1_p.claim_revision), true),
    )
    .unwrap();
    let t1_c = claim(&neng, &nrid, "t1.work", "w-nc");
    submit_req(
        &neng,
        pass_req(&nrid, "t1.work", "w-nc", Some(t1_c.claim_revision), true),
    )
    .unwrap();
    let h_nc = claim(&neng, &nrid, "handoff", "w-nc");
    fs::remove_file(nroot.join("docs/milestones/AC-300.md")).unwrap();

    let base_line = nstart
        .run
        .target_base
        .as_deref()
        .map(|b| format!("  target_base: {b}\n"))
        .unwrap_or_default();
    let commit_line = nstart
        .run
        .target_base_commit
        .as_ref()
        .map(|c| format!("  target_base_commit: {c}\n"))
        .unwrap_or_default();
    let mismatched_md = format!(
        "---\nid: AC-300\ntitle: NoCommit Recovery\nstatus: completed\nclosure:\n  status: completed\n  closed_at: '2026-01-01T00:00:00Z'\n{base_line}{commit_line}---\n### task: t1\n```yaml\ntask_ref: t1\ntarget: work\nscope: [src/lib.rs]\n```\n"
    );
    for (label, content, drift_lib, expect_code) in [
        ("bogus", "not valid spec frontmatter", false, ErrorCode::ExternalGitDrift),
        ("wrong_id", "---\nid: AC-999\ntitle: Wrong\nstatus: completed\nclosure:\n  status: completed\n  closed_at: '2026-01-01T00:00:00Z'\n---\n# Wrong\n", false, ErrorCode::ExternalGitDrift),
        ("mismatched_closure", mismatched_md.as_str(), false, ErrorCode::ExternalGitDrift),
        ("immutable_drift", mismatched_md.as_str(), true, ErrorCode::TaskCandidateMismatch),
    ] {
        fs::write(nroot.join("docs/milestones/archive/AC-300.md"), content).unwrap();
        if drift_lib {
            fs::write(nroot.join("src/lib.rs"), "pub fn drifted_after_claim() {}\n").unwrap();
        }
        assert_eq!(submit_req(&neng, pass_req(&nrid, "handoff", "w-nc", Some(h_nc.claim_revision), true)).unwrap_err().code, expect_code, "{label}");
    }
}

/// Shared Git repo for the P7 seams: two tasks over `src/a.rs` / `src/b.rs` plus worktree and managed profiles.
struct P7 {
    _tmp: tempfile::TempDir,
    root: PathBuf,
    cfg: StateEngineConfig,
    prov: Arc<acdd_core::ports::CompositeDomainProvider>,
    eng: StateEngine,
    base_profile: String,
    managed_profile: String,
}

fn p7_fixture() -> P7 {
    // 3. P7 seams (#25-state, #13, #15, #7, #16-usecases, #5, #2) on shared Git repo.
    let tmp = make_temp_dir("p7-seams");
    let p7_root = tmp.path().to_path_buf();
    let _ = init_git_repo(&p7_root, "feat/p7");
    fs::write(p7_root.join("src/a.rs"), "pub fn a() -> i32 { 1 }\n").unwrap();
    fs::write(p7_root.join("src/b.rs"), "pub fn b() -> i32 { 2 }\n").unwrap();
    git_ok(&p7_root, &["add", "."]);
    git_ok(&p7_root, &["commit", "-m", "add src a and b"]);
    let p7_p = write_profile(&p7_root, "p7_base.yaml", "version: 2\ninherit: code\ngit: { isolation: worktree, worktrees: manual }\ncommands:\n  test:\n    command: \"true\"\n    test_filter: \"--filter {test}\"\n  check: { command: \"true\" }\n  lint: { command: \"true\" }\ngates:\n  - id: tasks\n    swarm:\n      over: spec.tasks\n      gates:\n        - id: build\n          proof: command\n          command: test\n          save: snapshot\n          pass: review\n        - id: review\n          proof: none\n          need: [build]\n          save:\n            snapshot: { immutable: true }\n");
    let p7_managed_p = write_profile(&p7_root, "p7_managed.yaml", "version: 2\ninherit: none\ngit: { isolation: worktree, worktrees: managed }\ngates:\n  - id: tasks\n    swarm:\n      over: spec.tasks\n      gates:\n        - id: build\n          proof: none\n");
    fs::create_dir_all(p7_root.join("docs/milestones")).unwrap();
    fs::write(p7_root.join("docs/milestones/AC-700-seams.md"), "---\nid: AC-700\ntitle: P7 Seams\nstatus: active\n---\n### task: t1\n```yaml\ntask_ref: t1\nscope: [src/a.rs]\n```\n### task: t2\n```yaml\ntask_ref: t2\nscope: [src/b.rs]\n```\n").unwrap();

    let cfg = base_config(&p7_root);
    let (_, prov) = build_provider_with_mock(&cfg.modules);
    let eng = StateEngine::open(cfg.clone(), prov.clone()).unwrap();
    P7 {
        _tmp: tmp,
        root: p7_root,
        cfg,
        prov,
        eng,
        base_profile: p7_p,
        managed_profile: p7_managed_p,
    }
}

impl P7 {
    fn start(&self, profile: &str, worktree: bool) -> StartResp {
        start_run(
            &self.eng,
            StartReq {
                spec_path: Some("docs/milestones/AC-700-seams.md".to_owned()),
                workflow: Some(profile.to_owned()),
                worktree,
                ..StartReq::default()
            },
        )
        .unwrap()
    }
}

#[test]
fn seam_git_e2e_p7_cross_checkout_worktree_override_rejected() {
    let p7 = p7_fixture();
    let (p7_cfg, p7_eng) = (&p7.cfg, &p7.eng);

    let wt_s = p7.start(&p7.base_profile, true);
    let disk_prof: ResolvedWorkflow = serde_yaml::from_str(
        &fs::read_to_string(
            p7.root
                .join(".acdd/run")
                .join(wt_s.run.run_id.as_str())
                .join("profile.resolved.yaml"),
        )
        .unwrap(),
    )
    .unwrap();
    assert_eq!(
        (disk_prof.git.isolation, disk_prof.git.worktrees),
        (IsolationMode::Worktree, WorktreeLifecycle::Managed)
    );
    let wt_t1_claim = claim(p7_eng, wt_s.run.run_id.as_str(), "t1.build", "w-wt-1");
    assert!(wt_t1_claim.worktree.contains(".worktrees/"));
    let wt_t2_claim = claim(p7_eng, wt_s.run.run_id.as_str(), "t2.build", "w-wt-2");
    let wt_t2_path = PathBuf::from(&wt_t2_claim.worktree);
    assert_ne!(wt_t1_claim.worktree, wt_t2_claim.worktree);
    // Cross-checkout `--worktree` override MUST be rejected on both `verify` and `submit`
    // before any `auto:lazy_scope` admission or trace publication.
    fs::write(wt_t2_path.join("src/follower.rs"), "pub fn follower() {}\n").unwrap();
    let cross_verify_err = p7_eng
        .execute(StateCommand::Verify(acdd_state::usecases::VerifyReq {
            run: Some(wt_s.run.run_id.as_str().to_owned()),
            node: "t1.build".to_owned(),
            worker_id: Some("w-wt-1".parse().unwrap()),
            claim_revision: Some(wt_t1_claim.claim_revision),
            test_target: None,
            worktree: Some(wt_t2_path.clone()),
        }))
        .unwrap_err();
    assert_eq!(cross_verify_err.code, ErrorCode::ExternalGitDrift);
    let p7_reader = reader_for(p7_cfg);
    let wt_snap = p7_reader.load_run_graph(&wt_s.run.run_id).unwrap().unwrap();
    assert!(
        wt_snap
            .nodes
            .iter()
            .find(|n| n.node_id.as_str() == "task:t1")
            .unwrap()
            .extended_scope
            .is_empty(),
        "cross-checkout verify override must not mutate t1 extended_scope"
    );
    assert!(
        p7_reader
            .latest_trace(
                &wt_s.run.run_id,
                "task:t1:build",
                wt_t1_claim.claim_revision
            )
            .unwrap()
            .is_none(),
        "cross-checkout verify override must not publish a trace"
    );
    let mut cross_submit = pass_req(
        wt_s.run.run_id.as_str(),
        "t1.build",
        "w-wt-1",
        Some(wt_t1_claim.claim_revision),
        false,
    );
    cross_submit.worktree = Some(wt_t2_path);
    assert_eq!(
        submit_req(p7_eng, cross_submit).unwrap_err().code,
        ErrorCode::ExternalGitDrift
    );
    clear_run(p7_eng, wt_s.run.run_id.as_str());
}

#[test]
fn seam_git_e2e_p7_in_place_selector_budget_and_candidate_drift() {
    let p7 = p7_fixture();
    let (p7_root, p7_cfg, p7_eng, p7_prov) = (&p7.root, &p7.cfg, &p7.eng, &p7.prov);

    let ip_s = p7.start(&p7.base_profile, false);
    let ip_rid = ip_s.run.run_id.clone();

    let mut unbound_cfg = p7_cfg.clone();
    unbound_cfg.worktree = p7_root.join(".worktrees/unbound-checkout");
    fs::create_dir_all(&unbound_cfg.worktree).unwrap();
    assert_eq!(
        StateQueryEngine::open_read_only(unbound_cfg, p7_prov.clone())
            .unwrap()
            .query(StateQuery::Status(StatusReq::default()))
            .unwrap_err()
            .code,
        ErrorCode::RunSelectorAmbiguous
    );

    let mut tiny_cfg = p7_cfg.clone();
    tiny_cfg.response_policy.max_output_bytes = 64;
    // Show surfaces a context-preview assembly failure instead of dropping the preview.
    let show_err = StateQueryEngine::open_read_only(tiny_cfg.clone(), p7_prov.clone())
        .unwrap()
        .query(StateQuery::Show(ShowReq {
            run: Some(ip_rid.to_string()),
            node: Some("t1.build".to_owned()),
            ..ShowReq::default()
        }))
        .unwrap_err();
    assert_eq!(
        show_err.code,
        ErrorCode::GuidanceBudgetExceeded,
        "{show_err}"
    );
    let budget_eng = StateEngine::open(tiny_cfg, p7_prov.clone()).unwrap();
    assert_eq!(
        claim_node(
            &budget_eng,
            ip_rid.as_str(),
            "t1.build",
            "w-budget",
            None,
            false,
            false,
            None
        )
        .unwrap_err()
        .code,
        ErrorCode::GuidanceBudgetExceeded
    );
    let t1b_after_budget = reader_for(p7_cfg)
        .load_run_graph(&ip_rid)
        .unwrap()
        .unwrap()
        .nodes
        .into_iter()
        .find(|n| n.node_id.as_str() == "task:t1:build")
        .unwrap();
    assert_eq!(
        (t1b_after_budget.status, t1b_after_budget.claim_revision),
        (NodeStatus::Ready, 0)
    );

    let c1 = claim(p7_eng, ip_rid.as_str(), "t1.build", "w-1");

    verify_node(
        p7_eng,
        ip_rid.as_str(),
        "t1.build",
        "w-1",
        None,
        Some(c1.claim_revision),
    )
    .unwrap();
    submit_req(
        p7_eng,
        pass_req(
            ip_rid.as_str(),
            "t1.build",
            "w-1",
            Some(c1.claim_revision),
            true,
        ),
    )
    .unwrap();
    let r1 = claim(p7_eng, ip_rid.as_str(), "t1.review", "w-rev1");
    fs::write(p7_root.join("src/a.rs"), "pub fn a() -> i32 { 999 }\n").unwrap();
    assert_eq!(
        submit_req(
            p7_eng,
            pass_req(
                ip_rid.as_str(),
                "t1.review",
                "w-rev1",
                Some(r1.claim_revision),
                true
            )
        )
        .unwrap_err()
        .code,
        ErrorCode::TaskCandidateMismatch
    );
    assert_eq!(
        reader_for(p7_cfg)
            .load_run_graph(&ip_rid)
            .unwrap()
            .unwrap()
            .nodes
            .iter()
            .find(|n| n.node_id.as_str() == "task:t1:build")
            .unwrap()
            .status,
        NodeStatus::Stale
    );
    clear_run(p7_eng, ip_rid.as_str());
}

#[test]
fn seam_git_e2e_p7_managed_worktree_path_collisions_fail_closed() {
    let p7 = p7_fixture();
    let (p7_root, p7_eng) = (&p7.root, &p7.eng);

    let mgr_s = start_run(
        p7_eng,
        StartReq {
            spec_path: Some("docs/milestones/AC-700-seams.md".to_owned()),
            workflow: Some(p7.managed_profile.clone()),
            ..StartReq::default()
        },
    )
    .unwrap();
    let collide_wt = p7_root.join(format!(".worktrees/{}-t1", mgr_s.run.run_name));
    fs::create_dir_all(&collide_wt).unwrap();
    assert_eq!(
        claim_node(
            p7_eng,
            mgr_s.run.run_id.as_str(),
            "t1.build",
            "w-col",
            None,
            false,
            false,
            Some(collide_wt)
        )
        .unwrap_err()
        .code,
        ErrorCode::ExternalGitDrift
    );
    clear_run(p7_eng, mgr_s.run.run_id.as_str());

    let start_col_wt = p7_root.join(".worktrees/start-col-run");
    fs::create_dir_all(&start_col_wt).unwrap();
    assert_eq!(
        start_run(
            p7_eng,
            StartReq {
                spec_path: Some("docs/milestones/AC-700-seams.md".to_owned()),
                run_name: Some(RunName::new("start-col-run").unwrap()),
                workflow: Some(p7.managed_profile.clone()),
                worktree_path: Some(start_col_wt),
                ..StartReq::default()
            }
        )
        .unwrap_err()
        .code,
        ErrorCode::ExternalGitDrift
    );
}

/// Empty in-place repo with an archive dir for the commit-mode handoff seams.
struct CommitRepo {
    _tmp: tempfile::TempDir,
    root: PathBuf,
    cfg: StateEngineConfig,
    eng: StateEngine,
}

fn commit_repo() -> CommitRepo {
    // 4. Commit-mode preflight skip (#3), linked-worktree tombstone spec cleanup, and prune without archive.
    let tmp = make_temp_dir("commit-preflight-skip");
    let root = tmp.path().to_path_buf();
    init_git_repo(&root, "main");
    fs::create_dir_all(root.join("docs/milestones/archive")).unwrap();
    let cfg = base_config(&root);
    let (_, prov) = build_provider_with_mock(&cfg.modules);
    let eng = StateEngine::open(cfg.clone(), prov).unwrap();
    CommitRepo {
        _tmp: tmp,
        root,
        cfg,
        eng,
    }
}

#[test]
fn seam_git_e2e_commit_preflight_skip_rejects_unarchived_handoff() {
    let CommitRepo {
        _tmp,
        root: cs_root,
        eng: cs_eng,
        ..
    } = commit_repo();
    let cskip_p = write_profile(&cs_root, "cskip.yaml", "version: 2\ninherit: none\ngit: { isolation: in_place, worktrees: manual }\ncommands:\n  fail_cmd: { command: \"false\" }\ngates:\n  - id: handoff\n    proof: command\n    command: fail_cmd\n    save:\n      handoff: { commit_scope: true, archive: true, prune: true }\n");
    fs::write(
        cs_root.join("docs/milestones/AC-310.md"),
        "---\nid: AC-310\ntitle: Commit Preflight Skip\nstatus: planned\n---\n# Empty\n",
    )
    .unwrap();
    git_ok(&cs_root, &["add", "."]);
    git_ok(&cs_root, &["commit", "-m", "seed AC-310"]);
    let cs_s = start_run(
        &cs_eng,
        StartReq {
            spec_path: Some("docs/milestones/AC-310.md".to_owned()),
            workflow: Some(cskip_p.clone()),
            in_place: true,
            ..StartReq::default()
        },
    )
    .unwrap();
    let cs_c = claim(&cs_eng, cs_s.run.run_id.as_str(), "handoff", "w-cs");
    fs::write(cs_root.join("docs/milestones/archive/AC-310.md"), "---\nid: AC-310\ntitle: Commit Preflight Skip\nstatus: completed\nclosure:\n  status: completed\n  closed_at: '2026-01-01T00:00:00Z'\n---\n").unwrap();
    assert_eq!(
        submit_req(
            &cs_eng,
            pass_req(
                cs_s.run.run_id.as_str(),
                "handoff",
                "w-cs",
                Some(cs_c.claim_revision),
                true
            )
        )
        .unwrap_err()
        .code,
        ErrorCode::ExternalGitDrift
    );
    clear_run(&cs_eng, cs_s.run.run_id.as_str());
}

#[test]
fn seam_git_e2e_prune_without_archive_keeps_linked_worktree_spec() {
    let CommitRepo {
        _tmp,
        root: cs_root,
        cfg: cs_cfg,
        eng: cs_eng,
    } = commit_repo();
    let prune_p = write_profile(&cs_root, "prune_only.yaml", "version: 2\ninherit: none\ngit: { isolation: in_place, worktrees: manual }\ngates:\n  - id: handoff\n    proof: none\n    save:\n      handoff: { commit_scope: false, archive: false, prune: true }\n");
    fs::write(
        cs_root.join("docs/milestones/AC-NP.md"),
        "---\nid: AC-NP\ntitle: Prune Without Archive\nstatus: planned\n---\n# Keep\n",
    )
    .unwrap();
    let np_linked_wt = cs_root.join("np-linked-wt");
    git_ok(
        &cs_root,
        &[
            "worktree",
            "add",
            "-b",
            "feat/ac-np",
            np_linked_wt.to_str().unwrap(),
        ],
    );
    let np_linked_spec = np_linked_wt.join("docs/milestones/AC-NP.md");
    fs::create_dir_all(np_linked_spec.parent().unwrap()).unwrap();
    fs::write(
        &np_linked_spec,
        "---\nid: AC-NP\ntitle: Prune Without Archive\nstatus: planned\n---\n# Keep\n",
    )
    .unwrap();
    let np_s = start_run(
        &cs_eng,
        StartReq {
            spec_path: Some("docs/milestones/AC-NP.md".to_owned()),
            workflow: Some(prune_p),
            in_place: true,
            ..StartReq::default()
        },
    )
    .unwrap();
    let np_c = claim_node(
        &cs_eng,
        np_s.run.run_id.as_str(),
        "handoff",
        "w-np",
        None,
        false,
        false,
        Some(np_linked_wt.clone()),
    )
    .unwrap();
    let mut np_pass = pass_req(
        np_s.run.run_id.as_str(),
        "handoff",
        "w-np",
        Some(np_c.claim_revision),
        true,
    );
    np_pass.worktree = Some(np_linked_wt);
    submit_req(&cs_eng, np_pass).unwrap();
    let np_tomb = reader_for(&cs_cfg)
        .load_tombstone(&np_s.run.run_id)
        .unwrap()
        .unwrap();
    assert!(!np_tomb
        .cleanup_manifest
        .iter()
        .any(|e| e.kind == "spec_file"));
    assert!(cs_root.join("docs/milestones/AC-NP.md").exists() && np_linked_spec.exists());
}

#[test]
fn seam_git_e2e_ephemeral_handoff_skips_empty_commit_and_commits_changes() {
    for (case, edit_file, expect_new_commit) in [("clean", false, false), ("dirty", true, true)] {
        let CommitRepo {
            _tmp, root, eng, ..
        } = commit_repo();
        let profile = write_profile(
            &root,
            "ephemeral_handoff.yaml",
            "version: 2\ninherit: none\ngit: { isolation: worktree, worktrees: manual }\ngates:\n  - id: handoff\n    proof: none\n    save:\n      handoff: { commit_scope: true, archive: true, prune: true }\n",
        );
        git_ok(&root, &["checkout", "-b", "run/ephemeral-handoff"]);
        let started = start_run(
            &eng,
            StartReq {
                goal: Some("Release v0.9.5".to_owned()),
                workflow: Some(profile),
                in_place: false,
                ..StartReq::default()
            },
        )
        .expect(case);
        let claimed = claim(&eng, started.run.run_id.as_str(), "handoff", "w-eh");
        let head_before = git_ok(&root, &["rev-parse", "HEAD"]);
        if edit_file {
            fs::write(root.join("release-notes.txt"), "v0.9.5\n").unwrap();
        }
        let resp = submit_req(
            &eng,
            pass_req(
                started.run.run_id.as_str(),
                "handoff",
                "w-eh",
                Some(claimed.claim_revision),
                false,
            ),
        )
        .expect(case);
        let head_after = git_ok(&root, &["rev-parse", "HEAD"]);
        if expect_new_commit {
            assert_ne!(head_after, head_before, "{case}: expected handoff commit");
            assert_eq!(
                resp.committed_oid.as_ref().map(|c| c.as_str()),
                Some(head_after.as_str())
            );
            let subject = git_ok(&root, &["log", "-1", "--format=%s"]);
            assert_eq!(subject, "chore(handoff): Release v0.9.5", "{case}");
        } else {
            assert_eq!(head_after, head_before, "{case}: expected no empty commit");
            assert_eq!(
                resp.committed_oid.as_ref().map(|c| c.as_str()),
                Some(head_before.as_str())
            );
        }
    }

    // Repack `by_task`: 1 canonical commit is a no-op (skips empty handoff commit);
    // 2 untagged commits fold into 1 group (rewrites HEAD, keeps claim commit for crash recovery).
    for (case, extra_commit, expect_new_commit) in [
        ("by-task-canonical", false, false),
        ("by-task-fold", true, true),
    ] {
        let CommitRepo {
            _tmp,
            root,
            cfg,
            eng,
        } = commit_repo();
        let profile = write_profile(
            &root,
            "ephemeral_repack.yaml",
            "version: 2\ninherit: none\ngit: { isolation: worktree, worktrees: manual }\ngates:\n  - id: handoff\n    proof: none\n    save:\n      handoff: { commit_scope: true, repack: by_task, archive: true, prune: true }\n",
        );
        let wt = root.join("wt-repack");
        git_ok(
            &root,
            &["worktree", "add", "-b", "run/repack", wt.to_str().unwrap()],
        );
        let started = start_run(
            &eng,
            StartReq {
                goal: Some("Release v0.9.5".to_owned()),
                workflow: Some(profile),
                in_place: false,
                target_base: Some("main".to_owned()),
                worktree_path: Some(wt.clone()),
                ..StartReq::default()
            },
        )
        .expect(case);
        fs::write(wt.join("c1.txt"), "one\n").unwrap();
        git_ok(&wt, &["add", "c1.txt"]);
        let c1_msg = if extra_commit {
            "c1".to_owned()
        } else {
            format!(
                "feat(goal): deliver\n\nAcdd-Claim: {}/task:goal:deliver/1",
                started.run.run_id
            )
        };
        git_ok(&wt, &["commit", "-m", &c1_msg]);
        if extra_commit {
            fs::write(wt.join("c2.txt"), "two\n").unwrap();
            git_ok(&wt, &["add", "c2.txt"]);
            git_ok(&wt, &["commit", "-m", "c2"]);
        }
        let claimed = claim_node(
            &eng,
            started.run.run_id.as_str(),
            "handoff",
            "w-eh",
            None,
            false,
            false,
            Some(wt.clone()),
        )
        .expect(case);
        let head_before = git_ok(&wt, &["rev-parse", "HEAD"]);
        let mut req = pass_req(
            started.run.run_id.as_str(),
            "handoff",
            "w-eh",
            Some(claimed.claim_revision),
            false,
        );
        req.worktree = Some(wt.clone());
        let resp = submit_req(&eng, req).expect(case);
        let head_after = git_ok(&wt, &["rev-parse", "HEAD"]);
        if expect_new_commit {
            assert_ne!(
                head_after, head_before,
                "{case}: expected repack+claim commit"
            );
            assert_eq!(
                resp.committed_oid.as_ref().map(|c| c.as_str()),
                Some(head_after.as_str())
            );
            let msg = git_ok(&wt, &["show", "-s", "--format=%B", head_after.as_str()]);
            assert!(msg.contains("Acdd-Claim:"), "{case}: missing claim trailer");
            let tomb = reader_for(&cfg)
                .load_tombstone(&started.run.run_id)
                .unwrap()
                .unwrap();
            assert_eq!(
                tomb.closed_commit.as_ref().map(|c| c.as_str()),
                Some(head_after.as_str())
            );
        } else {
            assert_eq!(
                head_after, head_before,
                "{case}: expected no-op repack and no empty commit"
            );
            assert_eq!(
                resp.committed_oid.as_ref().map(|c| c.as_str()),
                Some(head_before.as_str())
            );
        }
    }
}
