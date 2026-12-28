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

    let pre_land_doc = acdd_core::spec::parse_spec("---\nid: AC-021\ntitle: Dependent Before Landing\nstatus: planned\ndepends_on: [\"AC-020:t1\"]\n---\n### task: t1\n```yaml\ntarget: consume AC-020\nscope: [src/]\n```\n").unwrap();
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

#[test]
fn seam_verify_post_command_index_refresh_matrix() {
    use acdd_core::contracts::ids::WorkerId;
    use acdd_core::contracts::schema::SchemaDef;
    use acdd_core::errors::ErrorCode;
    use acdd_core::ports::{
        ActionCapability, CheckCapability, CompositeDomainProvider, DomainActionReq,
        DomainActionResult, DomainCapabilities, DomainCheckOutcome, DomainCheckReq,
        DomainContextReq, DomainProvider, FreshnessObservation,
    };
    use acdd_state::harness::RunHarness;
    use acdd_state::types::{SubmitAction, TraceStatus};
    use acdd_state::usecases::dto::{
        ClaimReq, StartReq, StateCommand, StateCommandOutput, SubmitReq, VerifyReq,
    };
    use serde_json::Value;
    use std::sync::atomic::{AtomicUsize, Ordering};

    struct RefreshProbeProvider {
        domain: &'static str,
        check_name: &'static str,
        salt_only: bool,
        run_check_calls: AtomicUsize,
        action_calls: AtomicUsize,
    }

    impl RefreshProbeProvider {
        fn new(domain: &'static str, check_name: &'static str, salt_only: bool) -> Self {
            Self {
                domain,
                check_name,
                salt_only,
                run_check_calls: AtomicUsize::new(0),
                action_calls: AtomicUsize::new(0),
            }
        }

        fn gen_for(req: &DomainCheckReq) -> &'static str {
            if req.worktree.join(".acdd/index-refreshed").exists() {
                "gen-2"
            } else {
                "gen-1"
            }
        }
    }

    impl DomainProvider for RefreshProbeProvider {
        fn domain_id(&self) -> &str {
            self.domain
        }

        fn capabilities(&self) -> DomainCapabilities {
            DomainCapabilities {
                actions: if self.domain == "lint" {
                    vec![ActionCapability {
                        name: "act".to_owned(),
                        mutating: true,
                        supports_result_lookup: true,
                        input_schema: SchemaDef::object(),
                    }]
                } else {
                    Vec::new()
                },
                checks: vec![CheckCapability {
                    name: self.check_name.to_owned(),
                    input_schema: SchemaDef::object(),
                    observes_changed_paths: false,
                }],
                context: Vec::new(),
                supports_collection_context: false,
                tools: Vec::new(),
            }
        }

        fn execute_action(
            &self,
            action: &str,
            _params: &Value,
            _idempotency_key: &str,
            _req: &DomainActionReq,
        ) -> Result<DomainActionResult, acdd_core::errors::AcddError> {
            assert_eq!(action, "act");
            self.action_calls.fetch_add(1, Ordering::SeqCst);
            Ok(DomainActionResult {
                summary: "mutating action ok".to_owned(),
                output: json!({}),
            })
        }

        fn lookup_action_result(
            &self,
            _action: &str,
            _idempotency_key: &str,
        ) -> Result<Option<DomainActionResult>, acdd_core::errors::AcddError> {
            Ok(None)
        }

        fn run_check(
            &self,
            check: &str,
            _params: &Value,
            req: &DomainCheckReq,
        ) -> Result<DomainCheckOutcome, acdd_core::errors::AcddError> {
            assert_eq!(check, self.check_name);
            self.run_check_calls.fetch_add(1, Ordering::SeqCst);
            if req.worktree.join(".acdd/lint-fail").exists() {
                Ok(DomainCheckOutcome::Failed {
                    summary: "lint failed on refreshed index".to_owned(),
                    diagnostics: vec!["ERR post-command lint failure".to_owned()],
                })
            } else {
                let gen = Self::gen_for(req);
                Ok(DomainCheckOutcome::Passed {
                    summary: format!("{} passed", self.check_name),
                    diagnostics: Vec::new(),
                    execution_digest_salt: self.salt_only.then(|| format!("salt-{gen}")),
                })
            }
        }

        fn observe_freshness(
            &self,
            check: &str,
            _params: &Value,
            req: &DomainCheckReq,
        ) -> Result<FreshnessObservation, acdd_core::errors::AcddError> {
            assert_eq!(check, self.check_name);
            let gen = Self::gen_for(req);
            Ok(FreshnessObservation::Passed {
                index_generation: (!self.salt_only).then(|| gen.to_owned()),
                execution_digest_salt: Some(format!("salt-{gen}")),
            })
        }

        fn provide_context(
            &self,
            lens: &str,
            _req: &DomainContextReq,
        ) -> Result<Value, acdd_core::errors::AcddError> {
            Err(acdd_core::errors::AcddError::new(
                acdd_core::errors::ErrorCode::DomainCapabilityUnavailable,
                format!("unsupported lens '{lens}'"),
            ))
        }
    }

    struct Case {
        name: &'static str,
        command: &'static str,
        domain: &'static str,
        check_name: &'static str,
        salt_only: bool,
        with_call: bool,
        expected_check_calls: usize,
        expected_verify_err: Option<ErrorCode>,
        expected_trace_status: Option<TraceStatus>,
        submit_should_pass: bool,
    }

    let cases = [
        Case {
            name: "unchanged_index_skips_rerun",
            command: "true",
            domain: "lint",
            check_name: "lint",
            salt_only: false,
            with_call: false,
            expected_check_calls: 1,
            expected_verify_err: None,
            expected_trace_status: Some(TraceStatus::Passed),
            submit_should_pass: true,
        },
        Case {
            name: "refreshed_index_unchanged_tree_reruns_and_submits",
            command: "touch .acdd/index-refreshed",
            domain: "lint",
            check_name: "lint",
            salt_only: false,
            with_call: false,
            expected_check_calls: 2,
            expected_verify_err: None,
            expected_trace_status: Some(TraceStatus::Passed),
            submit_should_pass: true,
        },
        Case {
            name: "refreshed_index_surfaces_lint_failure_fails_closed",
            command: "touch .acdd/index-refreshed .acdd/lint-fail",
            domain: "lint",
            check_name: "lint",
            salt_only: false,
            with_call: false,
            expected_check_calls: 2,
            expected_verify_err: Some(ErrorCode::GateVerificationFailed),
            expected_trace_status: Some(TraceStatus::CheckFailed),
            submit_should_pass: false,
        },
        Case {
            name: "mutated_working_tree_fails_closed_on_drift",
            command: "sh -c 'touch .acdd/index-refreshed && echo drifted >> src/lib.rs'",
            domain: "lint",
            check_name: "lint",
            salt_only: false,
            with_call: false,
            expected_check_calls: 1,
            expected_verify_err: None,
            expected_trace_status: Some(TraceStatus::Passed),
            submit_should_pass: false,
        },
        Case {
            name: "call_command_checks_refreshes_digest_and_preserves_idempotency_key",
            command: "touch .acdd/index-refreshed",
            domain: "lint",
            check_name: "lint",
            salt_only: false,
            with_call: true,
            expected_check_calls: 2,
            expected_verify_err: None,
            expected_trace_status: Some(TraceStatus::Passed),
            submit_should_pass: true,
        },
        Case {
            name: "docs_specs_salt_only_refresh_reruns_and_submits",
            command: "touch .acdd/index-refreshed",
            domain: "docs",
            check_name: "specs",
            salt_only: true,
            with_call: false,
            expected_check_calls: 2,
            expected_verify_err: None,
            expected_trace_status: Some(TraceStatus::Passed),
            submit_should_pass: true,
        },
    ];

    for case in cases {
        let tmp = make_temp_dir(case.name);
        let root = tmp.path();
        init_git_repo(root, "main");
        let cfg = base_config(root);
        let probe = Arc::new(RefreshProbeProvider::new(
            case.domain,
            case.check_name,
            case.salt_only,
        ));
        let provider = CompositeDomainProvider::with_module_flags(
            vec![probe.clone() as Arc<dyn DomainProvider>],
            std::collections::BTreeMap::from([(case.domain.to_owned(), true)]),
        )
        .unwrap();
        let call_line = if case.with_call {
            "    call: lint.act\n"
        } else {
            ""
        };
        let profile = write_profile(
            root,
            "verify-refresh.yaml",
            &format!(
                r#"version: 2
inherit: base
agents:
  builder: {{ mode: subagent }}
commands:
  refresh: {{ command: "{}" }}
gates:
  - id: build
    proof: command
    command: refresh
{call_line}    save: commit
    checks:
      - {}.{}
    agent: builder
    pass: handoff
  - id: handoff
    proof: none
"#,
                case.command, case.domain, case.check_name
            ),
        );
        let harness = RunHarness::in_memory().unwrap();
        let StateCommandOutput::Start(started) = harness
            .execute(
                &cfg,
                &provider,
                StateCommand::Start(StartReq {
                    goal: Some("Refresh index on verify".to_owned()),
                    workflow: Some(profile),
                    in_place: true,
                    ..StartReq::default()
                }),
            )
            .unwrap()
        else {
            panic!("expected Start output for {}", case.name);
        };
        let run_id = &started.run.run_id;
        let worker = WorkerId::new("builder-1").unwrap();
        let StateCommandOutput::Claim(claim) = harness
            .execute(
                &cfg,
                &provider,
                StateCommand::Claim(ClaimReq {
                    run: Some(run_id.to_string()),
                    node: Some("build".to_owned()),
                    worker_id: worker.clone(),
                    session_fingerprint: None,
                    force: false,
                    steal_remote: false,
                    worktree: None,
                    detail: acdd_core::response::Detail::Compact,
                }),
            )
            .unwrap()
        else {
            panic!("expected Claim output for {}", case.name);
        };

        let verify_res = harness.execute(
            &cfg,
            &provider,
            StateCommand::Verify(VerifyReq {
                run: Some(run_id.to_string()),
                node: "build".to_owned(),
                worker_id: Some(worker.clone()),
                test_target: None,
                claim_revision: Some(claim.claim_revision),
                worktree: None,
            }),
        );
        assert_eq!(
            probe.run_check_calls.load(Ordering::SeqCst),
            case.expected_check_calls,
            "{}",
            case.name
        );
        let verify_digest = match case.expected_verify_err {
            Some(expected_code) => {
                let err = verify_res.expect_err(case.name);
                assert_eq!(err.code, expected_code, "{}", case.name);
                None
            }
            None => {
                let StateCommandOutput::Verify(resp) = verify_res.expect(case.name) else {
                    panic!("expected Verify output for {}", case.name);
                };
                assert!(resp.passed, "{}", case.name);
                assert_eq!(Some(resp.trace_status), case.expected_trace_status);
                Some(resp.execution_digest)
            }
        };
        let trace = harness
            .latest_trace(run_id, "root:build", claim.claim_revision)
            .unwrap()
            .unwrap();
        assert_eq!(
            Some(trace.status),
            case.expected_trace_status,
            "{}",
            case.name
        );
        if let Some(expected_digest) = verify_digest {
            assert_eq!(trace.execution_digest, expected_digest, "{}", case.name);
        }
        if case.with_call {
            assert_eq!(
                probe.action_calls.load(Ordering::SeqCst),
                1,
                "{}",
                case.name
            );
            let key = trace
                .idempotency_key
                .as_deref()
                .expect("call gate must preserve idempotency_key");
            assert!(
                !key.ends_with(&trace.execution_digest),
                "idempotency_key must keep the original pre-refresh digest, got {key}"
            );
        }
        if case.salt_only {
            assert_eq!(
                trace.check_results[0].execution_digest_salt.as_deref(),
                Some("salt-gen-2"),
                "{}",
                case.name
            );
        }

        let submit_res = harness.execute(
            &cfg,
            &provider,
            StateCommand::Submit(Box::new(SubmitReq {
                run: Some(run_id.to_string()),
                node: "build".to_owned(),
                action: SubmitAction::Pass,
                worker_id: worker,
                claim_revision: Some(claim.claim_revision),
                test_target: None,
                rejection_findings: None,
                custom_evidence: None,
                verified_invariants: Vec::new(),
                summary: None,
                allow_main: false,
                worktree: None,
            })),
        );
        if case.submit_should_pass {
            submit_res.expect(case.name);
            if case.with_call {
                assert_eq!(
                    probe.action_calls.load(Ordering::SeqCst),
                    1,
                    "{}",
                    case.name
                );
            }
        } else {
            let err = submit_res.expect_err(case.name);
            if case.name == "mutated_working_tree_fails_closed_on_drift" {
                assert_ne!(
                    Some(&trace.candidate_tree_before),
                    trace.candidate_tree_after.as_ref(),
                    "expected mutated tree to be recorded on trace"
                );
                assert!(
                    matches!(
                        err.code,
                        ErrorCode::TaskCandidateMismatch | ErrorCode::TaskProofUnobserved
                    ),
                    "unexpected error code for mutated tree submit: {:?}",
                    err
                );
            }
        }
    }
}
