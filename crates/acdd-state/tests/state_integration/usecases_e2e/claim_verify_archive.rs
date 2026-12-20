use super::*;
use acdd_state::context::ClaimResp;
use acdd_state::usecases::dto::{StartResp, VerifyResp};
use acdd_state::usecases::StateEngineConfig;

/// Full Git E2E run `AC-020`: `pre_verify` (call + check), swarm `t1.build` -> `t1.review`, then `handoff` (archive).
struct E2e {
    _tmp: tempfile::TempDir,
    repo: PathBuf,
    cfg: StateEngineConfig,
    provider: Arc<acdd_core::ports::CompositeDomainProvider>,
    mock: Arc<MockHttpProvider>,
    engine: StateEngine,
    start: StartResp,
    rid: String,
}

fn e2e_fixture() -> E2e {
    let tmp = make_temp_dir("git-e2e");
    let repo = tmp.path().to_path_buf();
    let _initial_head = init_git_repo(&repo, "feat/phase2-e2e");
    let e2e_p = write_profile(
        &repo,
        "e2e.yaml",
        r#"version: 2
inherit: code
protected_paths: [Cargo.toml]
scope_args_by_pattern:
  "README.md": "--doc-scope"
  "src/**": "--src-scope"
commands:
  test:
    command: "true"
    test_filter: "--filter {test}"
  build_check: { command: "true" }
  verify_all: { command: "true" }
  ok_cmd:
    command: "true"
  test_cmd:
    command: "sh -c 'exit 0' -- {scope_target} {test_filter}"
    test_filter: "--filter {test}"
git:
  isolation: worktree
  worktrees: managed
gates:
  - id: pre_verify
    proof: command
    command: ok_cmd
    checks: [{ check: http.headers }]
    call: http.dispatch
    with: { target: prod-api }
    context: [http.endpoint_summary]
    save: readonly
  - id: tasks
    swarm:
      over: spec.tasks
      gates:
        - id: build
          agent: builder
          proof: command
          command: test_cmd
          save:
            snapshot: { immutable: true }
          pass: review
        - id: review
          agent: independent_reviewer
          proof: review
          independent_from: [build]
          need: [build]
          contours: [claims]
          save: commit
          fail: build
  - id: handoff
    proof: none
    need: [pre_verify]
    save:
      handoff: { commit_scope: true, archive: true, prune: true }
"#,
    );
    fs::create_dir_all(repo.join("docs/milestones")).unwrap();
    fs::write(repo.join("docs/milestones/AC-020-e2e.md"), "---\nid: AC-020\ntitle: Full Phase 2 E2E Run\nstatus: planned\n---\n### task: t1\n```yaml\ntask_ref: t1\nscope: [src/lib.rs]\nacceptance_criteria:\n  - Function returns 42\n```\n").unwrap();

    let cfg = base_config(&repo);
    let (mock, provider) = build_provider_with_mock(&cfg.modules);
    let engine = StateEngine::open(cfg.clone(), provider.clone()).unwrap();
    let start = start_run(
        &engine,
        StartReq {
            spec_path: Some("docs/milestones/AC-020-e2e.md".to_owned()),
            workflow: Some(e2e_p),
            worktree: true,
            ..StartReq::default()
        },
    )
    .unwrap();
    let rid = start.run.run_id.to_string();
    assert_eq!(start.ready_nodes, vec!["pre_verify".to_owned()]);
    E2e {
        _tmp: tmp,
        repo,
        cfg,
        provider,
        mock,
        engine,
        start,
        rid,
    }
}

const BUILD_TEST: Option<&str> = Some("t1_tests");

impl E2e {
    fn claim(&self, node: &str, worker: &str, fp: &str) -> ClaimResp {
        claim_node(
            &self.engine,
            &self.rid,
            node,
            worker,
            Some(fp),
            false,
            false,
            None,
        )
        .unwrap()
    }

    fn verify(
        &self,
        node: &str,
        worker: &str,
        test: Option<&str>,
        rev: u32,
    ) -> Result<VerifyResp, acdd_core::errors::AcddError> {
        verify_node(&self.engine, &self.rid, node, worker, test, Some(rev))
    }

    fn pass_req(&self, node: &str, worker: &str, rev: u32, summary: &str) -> SubmitReq {
        SubmitReq {
            summary: Some(summary.to_owned()),
            ..pass_req(&self.rid, node, worker, Some(rev), false)
        }
    }

    fn node_status(&self, node_id: &str) -> NodeStatus {
        reader_for(&self.cfg)
            .load_run_graph(&self.start.run.run_id)
            .unwrap()
            .unwrap()
            .nodes
            .iter()
            .find(|n| n.node_id.as_str() == node_id)
            .unwrap()
            .status
    }

    /// `pre_verify` claim -> verify -> pass (summary only; no interrupted-trace recovery).
    fn pass_pre_verify(&self, worker: &str, fp: &str, summary: &str) {
        let claim = self.claim("pre_verify", worker, fp);
        self.verify("pre_verify", worker, None, claim.claim_revision)
            .unwrap();
        let pass = self.pass_req("pre_verify", worker, claim.claim_revision, summary);
        submit_req(&self.engine, pass).unwrap();
    }

    /// `t1.build` verified (auto-admitting `README.md`) and passed with a lib edit; returns the task worktree.
    fn pass_build_with_lazy_readme(&self) -> PathBuf {
        let first = self.claim("t1.build", "builder-1", "host-a:200:1");
        let task_wt = PathBuf::from(&first.worktree);
        fs::write(task_wt.join("README.md"), "# Out of scope edit\n").unwrap();
        fs::write(task_wt.join("src/lib.rs"), "pub fn feat() -> i32 { 42 }\n").unwrap();
        // Immutable gate: rebind the claim tree to the edited candidate.
        let claim = claim_node(
            &self.engine,
            &self.rid,
            "t1.build",
            "builder-1",
            Some("host-a:200:2"),
            true,
            false,
            None,
        )
        .unwrap();
        self.verify("t1.build", "builder-1", BUILD_TEST, claim.claim_revision)
            .unwrap();
        let pass = self.pass_req(
            "t1.build",
            "builder-1",
            claim.claim_revision,
            "build contract verified",
        );
        submit_req(&self.engine, pass).unwrap();
        task_wt
    }

    fn review_evidence() -> serde_json::Value {
        pass_review_json(&["claims"], "LGTM")
    }

    fn pass_review(&self, claim: &ClaimResp) -> acdd_state::usecases::dto::SubmitResp {
        let req = SubmitReq {
            custom_evidence: Some(Self::review_evidence()),
            ..self.pass_req(
                "t1.review",
                "reviewer-1",
                claim.claim_revision,
                "review passed",
            )
        };
        submit_req(&self.engine, req).unwrap()
    }

    /// Pre-verified, built, reviewed and delivered; returns the task worktree.
    fn deliver_task(&self) -> PathBuf {
        self.pass_pre_verify("worker-pre", "host-a:999999:1", "pre verified");
        let task_wt = self.pass_build_with_lazy_readme();
        let rev = self.claim("t1.review", "reviewer-1", "host-a:201:1");
        self.pass_review(&rev);
        task_wt
    }
}

fn extended_scope_has_lazy_readme(claim: &ClaimResp) -> bool {
    claim.contract["extended_scope"]
        .as_array()
        .is_some_and(|arr| {
            arr.iter().any(|e| {
                e["path"].as_str() == Some("README.md")
                    && e["reason"].as_str() == Some("auto:lazy_scope")
            })
        })
}

#[test]
fn seam_git_e2e_pre_verify_ownership_unobserved_proof_and_interrupted_trace_recovery() {
    // 1. Full Git E2E run: pre_verify (call+check+recovery).
    let f = e2e_fixture();
    let (engine, rid, cfg, mock, start_resp) = (&f.engine, &f.rid, &f.cfg, &f.mock, &f.start);

    let unclaimed = pass_req(rid, "pre_verify", "worker-pre", None, false);
    assert_eq!(
        submit_req(engine, unclaimed).unwrap_err().code,
        ErrorCode::StaleClaimRevision
    );

    let pre_claim = f.claim("pre_verify", "worker-pre", "host-a:999999:1");
    assert!(pre_claim
        .context_lenses
        .contains_key("http.endpoint_summary"));
    assert_eq!(
        f.claim("pre_verify", "worker-pre", "host-a:999999:1")
            .claim_revision,
        pre_claim.claim_revision
    );
    assert_eq!(
        claim_node(
            engine,
            rid,
            "pre_verify",
            "thief",
            Some("host-b:111:1"),
            true,
            false,
            None
        )
        .unwrap_err()
        .code,
        ErrorCode::TaskAlreadyClaimed
    );

    let wrong_worker = pass_req(
        rid,
        "pre_verify",
        "thief",
        Some(pre_claim.claim_revision),
        false,
    );
    assert_eq!(
        submit_req(engine, wrong_worker).unwrap_err().code,
        ErrorCode::TaskAlreadyClaimed
    );
    let stale_rev = pass_req(
        rid,
        "pre_verify",
        "worker-pre",
        Some(pre_claim.claim_revision + 1),
        false,
    );
    assert_eq!(
        submit_req(engine, stale_rev).unwrap_err().code,
        ErrorCode::StaleClaimRevision
    );
    let no_trace = pass_req(
        rid,
        "pre_verify",
        "worker-pre",
        Some(pre_claim.claim_revision),
        false,
    );
    let err = submit_req(engine, no_trace).unwrap_err();
    assert_eq!(err.code, ErrorCode::TaskProofUnobserved);
    assert!(err.message.contains("run verify"));
    assert_eq!(mock.action_calls(), 0);

    let pre_verify_resp = f
        .verify("pre_verify", "worker-pre", None, pre_claim.claim_revision)
        .unwrap();
    assert!(
        pre_verify_resp.passed
            && pre_verify_resp.check_results.len() == 1
            && mock.action_calls() == 1
    );

    // Inject interrupted Running trace and verify idempotency recovery.
    let pre_backend = backend_for(cfg);
    let pre_snap = pre_backend
        .load_run_graph(&start_resp.run.run_id)
        .unwrap()
        .unwrap();
    let pre_node = pre_snap
        .nodes
        .iter()
        .find(|n| n.node_id.as_str() == "root:pre_verify")
        .unwrap()
        .clone();
    pre_backend
        .exec_tx(|tx| {
            tx.start_trace(
                &acdd_state::machine::graph::build_preconditions(
                    &pre_snap,
                    &[pre_node.node_id.as_str()],
                    Some(&pre_node),
                ),
                &TraceStartInput {
                    run_id: start_resp.run.run_id.clone(),
                    node_id: pre_node.node_id.clone(),
                    claim_revision: pre_node.claim_revision,
                    contract_revision: pre_node.contract_revision,
                    execution_digest: pre_verify_resp.execution_digest.clone(),
                    idempotency_key: Some(format!(
                        "{}:{}:{}:{}",
                        start_resp.run.run_id,
                        pre_node.node_id,
                        pre_node.claim_revision,
                        pre_verify_resp.execution_digest
                    )),
                    command_id: Some(acdd_core::contracts::ids::CommandId::new("ok_cmd").unwrap()),
                    command_line: None,
                    action_id: Some(
                        acdd_core::contracts::ids::ActionId::new("http.dispatch").unwrap(),
                    ),
                    test_target: None,
                    candidate_tree_before: pre_node.claim_tree.clone().unwrap(),
                    log_relpath: "logs/crash.log".to_owned(),
                    started_at: "2026-11-17T10:02:00.000Z".to_owned(),
                },
            )
            .map(|_| ())
        })
        .unwrap();
    let action_before = mock.action_calls();
    assert!(
        f.verify("pre_verify", "worker-pre", None, pre_claim.claim_revision)
            .unwrap()
            .passed
    );
    assert_eq!(
        (mock.action_calls(), mock.lookup_calls()),
        (action_before, 1)
    );

    let pre_pass = f.pass_req(
        "pre_verify",
        "worker-pre",
        pre_claim.claim_revision,
        "pre verified",
    );
    assert!(submit_req(engine, pre_pass)
        .unwrap()
        .committed_oid
        .is_none());
}

#[test]
fn seam_git_e2e_build_protected_scope_lazy_admission_and_immutable_candidate() {
    // 1. Full Git E2E run: build under lazy scope, protected-path reject, immutable candidate.
    let f = e2e_fixture();
    let (engine, rid, cfg, start_resp) = (&f.engine, &f.rid, &f.cfg, &f.start);
    f.pass_pre_verify("worker-pre", "host-a:999999:1", "pre verified");
    let pre_backend = backend_for(cfg);

    let t1_claim = f.claim("t1.build", "builder-1", "host-a:200:1");
    let task_wt = PathBuf::from(&t1_claim.worktree);
    assert!(task_wt.is_dir());
    // Under IsolationMode::Worktree (`ScopeMode::Lazy`), mixed protected + eligible edits fail
    // closed with OUT_OF_SCOPE_CHANGES without mutating `extended_scope`.
    let orig_cargo = fs::read_to_string(task_wt.join("Cargo.toml")).ok();
    fs::write(
        task_wt.join("Cargo.toml"),
        "[package]\nname = \"blocked\"\nversion = \"0.1.0\"\n",
    )
    .unwrap();
    fs::write(task_wt.join("README.md"), "# Out of scope edit\n").unwrap();
    assert_eq!(
        f.verify("t1.build", "builder-1", BUILD_TEST, t1_claim.claim_revision)
            .unwrap_err()
            .code,
        ErrorCode::OutOfScopeChanges
    );
    let after_mixed_reject = pre_backend
        .load_run_graph(&start_resp.run.run_id)
        .unwrap()
        .unwrap();
    assert!(
        after_mixed_reject
            .nodes
            .iter()
            .find(|n| n.node_id.as_str() == "task:t1")
            .unwrap()
            .extended_scope
            .is_empty(),
        "mixed protected + eligible edit must not mutate extended_scope"
    );
    match orig_cargo {
        Some(content) => fs::write(task_wt.join("Cargo.toml"), content).unwrap(),
        None => fs::remove_file(task_wt.join("Cargo.toml")).unwrap(),
    }

    // With protected path removed, the eligible out-of-scope edit (`README.md`) auto-admits cleanly
    // and persists `extended_scope` (`auto:lazy_scope`), surviving through review and delivery commit.
    let lazy_verify = f
        .verify("t1.build", "builder-1", BUILD_TEST, t1_claim.claim_revision)
        .unwrap();
    assert!(lazy_verify.passed);
    let lazy_trace = pre_backend
        .latest_trace(
            &start_resp.run.run_id,
            "task:t1:build",
            t1_claim.claim_revision,
        )
        .unwrap()
        .expect("lazy verify recorded trace");
    assert!(
        lazy_trace
            .command_line
            .as_deref()
            .is_some_and(|cmd| cmd.contains("--doc-scope")),
        "auto-admitted README.md must flow into {{scope_target}}, got: {:?}",
        lazy_trace.command_line
    );

    let t1_c2 = f.claim("t1.build", "builder-1", "host-a:200:1");
    assert!(
        extended_scope_has_lazy_readme(&t1_c2),
        "expected README.md persisted in extended_scope after lazy verify"
    );
    assert!(
        f.verify("t1.build", "builder-1", BUILD_TEST, t1_c2.claim_revision)
            .unwrap()
            .passed
    );
    fs::write(task_wt.join("src/lib.rs"), "pub fn feat() -> i32 { 42 }\n").unwrap();
    let mut immut_req = pass_req(
        rid,
        "t1.build",
        "builder-1",
        Some(t1_c2.claim_revision),
        false,
    );
    immut_req.test_target = Some("t1_tests".to_owned());
    assert_eq!(
        submit_req(engine, immut_req).unwrap_err().code,
        ErrorCode::TaskCandidateMismatch
    );

    let t1_c3 = claim_node(
        engine,
        rid,
        "t1.build",
        "builder-1",
        Some("host-a:200:2"),
        true,
        false,
        None,
    )
    .unwrap();
    assert!(t1_c3.claim_revision > t1_c2.claim_revision);
    assert!(
        f.verify("t1.build", "builder-1", BUILD_TEST, t1_c3.claim_revision)
            .unwrap()
            .passed
    );
    let b_pass = f.pass_req(
        "t1.build",
        "builder-1",
        t1_c3.claim_revision,
        "build contract verified",
    );
    submit_req(engine, b_pass).unwrap();
}

#[test]
fn seam_git_e2e_review_independence_reject_rework_and_delivery_commit() {
    // Independence check -> force steal reject -> rework -> review pass -> delivery commit.
    let f = e2e_fixture();
    let (engine, rid) = (&f.engine, &f.rid);
    f.pass_pre_verify("worker-pre", "host-a:999999:1", "pre verified");
    let task_wt = f.pass_build_with_lazy_readme();

    let same_rev_c = f.claim("t1.review", "builder-1", "host-a:200:2");
    let review_ev = E2e::review_evidence();
    let same_worker_req = SubmitReq {
        custom_evidence: Some(review_ev.clone()),
        ..pass_req(
            rid,
            "t1.review",
            "builder-1",
            Some(same_rev_c.claim_revision),
            false,
        )
    };
    assert_eq!(
        submit_req(engine, same_worker_req).unwrap_err().code,
        ErrorCode::TaskReviewNotIndependent
    );

    let rev_c = claim_node(
        engine,
        rid,
        "t1.review",
        "reviewer-1",
        Some("host-a:201:1"),
        true,
        true,
        None,
    )
    .unwrap();
    submit_req(
        engine,
        SubmitReq {
            action: SubmitAction::Reject,
            rejection_findings: Some(RejectionFindings {
                kind: RejectionKind::defect(),
                summary: "need cleaner docs comment".to_owned(),
                blackboard_message_id: None,
                items: vec![FindingItem {
                    severity: FindingSeverity::Medium,
                    path: Some("src/lib.rs".to_owned()),
                    message: "missing doc comment".to_owned(),
                    remediation: "add /// doc comment".to_owned(),
                }],
            }),
            ..pass_req(
                rid,
                "t1.review",
                "reviewer-1",
                Some(rev_c.claim_revision),
                false,
            )
        },
    )
    .unwrap();

    let b2 = f.claim("t1.build", "builder-1", "host-a:200:1");
    assert_eq!(
        b2.unresolved_findings
            .as_ref()
            .and_then(|u| u["findings"]["summary"].as_str()),
        Some("need cleaner docs comment")
    );
    f.verify("t1.build", "builder-1", BUILD_TEST, b2.claim_revision)
        .unwrap();
    let mut b2_pass = pass_req(rid, "t1.build", "builder-1", Some(b2.claim_revision), false);
    b2_pass.test_target = Some("t1_tests".to_owned());
    submit_req(engine, b2_pass).unwrap();

    let r2 = f.claim("t1.review", "reviewer-1", "host-a:201:1");
    assert!(
        r2.unresolved_findings.is_none(),
        "expected resolved findings cleared after passing build, got: {:?}",
        r2.unresolved_findings
    );
    assert!(
        extended_scope_has_lazy_readme(&r2),
        "expected README.md auto:lazy_scope entry to survive into review contract"
    );
    let rev_pass = f.pass_review(&r2);
    let committed_oid = rev_pass.committed_oid.as_ref().unwrap();
    let committed_files = git_ok(
        &task_wt,
        &[
            "show",
            "--pretty=format:",
            "--name-only",
            committed_oid.as_str(),
        ],
    );
    assert!(
        committed_files
            .lines()
            .any(|line| line.trim() == "README.md"),
        "expected lazy-scope edit README.md in delivery commit, got: {committed_files}"
    );
}

#[test]
fn seam_git_e2e_handoff_integration_pre_verify_drift_reopen_and_archive_landing() {
    // integrate -> need drift -> reopen -> handoff archive -> landing -> depends_on.
    let f = e2e_fixture();
    let (engine, rid, cfg, start_resp, repo) = (&f.engine, &f.rid, &f.cfg, &f.start, &f.repo);
    let task_wt = f.deliver_task();

    assert_eq!(
        claim_node(
            engine,
            rid,
            "handoff",
            "handoff-1",
            Some("host-a:202:1"),
            false,
            false,
            None
        )
        .unwrap_err()
        .code,
        ErrorCode::TaskNotIntegrated
    );
    let run_wt = PathBuf::from(start_resp.run.worktree.as_deref().unwrap());
    let t1_branch = git_ok(&task_wt, &["rev-parse", "--abbrev-ref", "HEAD"]);
    git_ok(&run_wt, &["merge", "--ff-only", t1_branch.trim()]);

    let h_claim = f.claim("handoff", "handoff-1", "host-a:202:1");
    let drift_req = f.pass_req(
        "handoff",
        "handoff-1",
        h_claim.claim_revision,
        "should detect pre_verify drift",
    );
    assert_eq!(
        submit_req(engine, drift_req).unwrap_err().code,
        ErrorCode::TaskCandidateMismatch
    );
    assert_eq!(f.node_status("root:pre_verify"), NodeStatus::Stale);

    engine
        .execute(StateCommand::Reopen(ReopenReq {
            run: Some(rid.clone()),
            node: "pre_verify".to_owned(),
            cascade: false,
            reason: Some("reopen stale".to_owned()),
        }))
        .unwrap();
    f.pass_pre_verify("worker-pre", "host-a:999999:2", "re-verified");

    let h_pass = f.pass_req(
        "handoff",
        "handoff-1",
        h_claim.claim_revision,
        "all tasks shipped",
    );
    let h_sub = submit_req(engine, h_pass).unwrap();
    assert_eq!(h_sub.run_status, RunStatus::Completed);
    assert_eq!(
        h_sub.archive_path.as_deref(),
        Some("docs/milestones/archive/AC-020-e2e.md")
    );
    let closed_oid = h_sub.committed_oid.expect("handoff committed_oid");
    assert!(!PathBuf::from(start_resp.run.worktree.as_deref().unwrap()).exists());
    assert!(!repo.join("docs/milestones/archive/AC-020-e2e.md").exists());
    assert!(!repo.join("docs/milestones/AC-020-e2e.md").exists());
    assert_eq!(
        git_ok(repo, &["rev-parse", "--verify", "refs/heads/run/AC-020"]),
        closed_oid.as_str()
    );
    assert!(git_ok(
        repo,
        &[
            "show",
            &format!(
                "{}:docs/milestones/archive/AC-020-e2e.md",
                closed_oid.as_str()
            )
        ]
    )
    .contains("id: AC-020"));

    let pre_land_doc = acdd_spec::parse_spec("---\nid: AC-021\ntitle: Dependent Before Landing\nstatus: planned\ndepends_on: [\"AC-020:t1\"]\n---\n### task: t1\n```yaml\ntarget: consume AC-020\nscope: [src/]\n```\n").unwrap();
    acdd_state::usecases::deps::verify_run_level_depends_on(cfg, &reader_for(cfg), &pre_land_doc)
        .expect("closed_commit archive satisfies depends_on before landing");
    git_ok(repo, &["merge", "--ff-only", "refs/heads/run/AC-020"]);
    assert!(repo.join("docs/milestones/archive/AC-020-e2e.md").is_file());
    assert!(!repo.join("docs/milestones/AC-020-e2e.md").exists());
    match query_with(
        cfg,
        &f.provider,
        StateQuery::List(ListReq {
            include_tombstones: true,
            ..ListReq::default()
        }),
    )
    .unwrap()
    {
        StateQueryOutput::List(l) => {
            assert_eq!((l.page.total_runs, l.page.total_tombstones), (0, 1));
            assert_eq!(
                l.page.tombstones[0].spec_id.as_ref().map(|s| s.as_str()),
                Some("AC-020")
            );
            assert_eq!(
                l.page.tombstones[0].terminal_status,
                TerminalStatus::Completed
            );
            assert!(!l.page.tombstones[0].cleanup_pending);
        }
        other => panic!("unexpected List output: {other:?}"),
    }
    assert!(repo.join(format!(".acdd/run/{rid}/traces.jsonl")).is_file());
}

#[test]
fn verify_post_commit_trace_append_failure_preserves_transition_and_warns() {
    let f = e2e_fixture();
    let trace_path = f.repo.join(format!(".acdd/run/{}/traces.jsonl", f.rid));
    if trace_path.exists() {
        std::fs::remove_file(&trace_path).unwrap();
    }
    std::fs::create_dir_all(&trace_path).unwrap();
    let claim = f.claim("pre_verify", "builder-1", "host-a:300:1");
    let resp = f
        .verify("pre_verify", "builder-1", BUILD_TEST, claim.claim_revision)
        .expect("post-commit trace append failure must not fail committed verify");
    assert!(resp.passed);
    assert!(
        !resp.warnings.is_empty(),
        "expected post-commit trace failure warning, got empty warnings"
    );
    let submit_resp = submit_req(
        &f.engine,
        pass_req(
            &f.rid,
            "pre_verify",
            "builder-1",
            Some(claim.claim_revision),
            false,
        ),
    )
    .expect("post-commit trace append failure must not fail committed submit");
    assert!(
        !submit_resp.warnings.is_empty(),
        "expected post-commit trace failure warning on submit, got empty warnings"
    );
}
