use super::*;
use acdd_state::context::ClaimResp;
use acdd_state::usecases::StateEngineConfig;

fn claim(eng: &StateEngine, rid: &RunId, node: &str, worker: &str) -> ClaimResp {
    claim_node(eng, rid.as_str(), node, worker, None, false, false, None).unwrap()
}

fn pass(
    eng: &StateEngine,
    rid: &RunId,
    node: &str,
    worker: &str,
    claim: &ClaimResp,
    allow_main: bool,
) -> Result<acdd_state::usecases::dto::SubmitResp, acdd_core::errors::AcddError> {
    submit_req(
        eng,
        pass_req(
            rid.as_str(),
            node,
            worker,
            Some(claim.claim_revision),
            allow_main,
        ),
    )
}

/// Reject `node` as `worker` with one low-severity finding on `src/lib.rs`.
fn reject(
    eng: &StateEngine,
    rid: &RunId,
    node: &str,
    worker: &str,
    claim: &ClaimResp,
    (summary, message, remediation): (&str, &str, &str),
) {
    submit_req(
        eng,
        SubmitReq {
            action: SubmitAction::Reject,
            rejection_findings: Some(RejectionFindings {
                kind: RejectionKind::defect(),
                summary: summary.to_owned(),
                blackboard_message_id: None,
                items: vec![FindingItem {
                    severity: FindingSeverity::Low,
                    path: Some("src/lib.rs".to_owned()),
                    message: message.to_owned(),
                    remediation: remediation.to_owned(),
                }],
            }),
            ..pass_req(rid.as_str(), node, worker, Some(claim.claim_revision), true)
        },
    )
    .unwrap();
}

/// Blueprint evidence for `t1` with `max_net_loc: 2`.
fn blueprint_evidence(
    (bb_id, summary): (&str, &str),
    (rule, consumer, edge): (&str, &str, &str),
) -> serde_json::Value {
    json!({
        "cited_invariants": ["INV-SINGLE-OWNER"],
        "cited_symbols": ["base"],
        "global_negative_boundaries": ["none"],
        "blackboard_decision_id": bb_id,
        "rejected_alternatives": [{
            "option": "duplicate helper",
            "steelman_strength": "keeps change local",
            "killer_evidence": "INV-SINGLE-OWNER",
            "revisit_when": "owners diverge"
        }],
        "tasks": {
            "t1": {
                "layer": "core",
                "summary": summary,
                "exported_interfaces": ["base"],
                "negative_boundaries": ["no shadow helpers"],
                "incoming_seams": [],
                "outgoing_seams": [],
                "canonical_owners": ["src/lib.rs::base"],
                "mechanism_rules": [rule],
                "consumers": [format!("src/lib.rs::base — {consumer}")],
                "edge_cases": [edge],
                "reference_patterns": ["src/lib.rs::base"],
                "max_net_loc": 2
            }
        }
    })
}

/// Pass `design.synthesize` (architect) and `design.review` for `rid` so `t1.build` becomes claimable.
fn pass_blueprint(
    eng: &StateEngine,
    rid: &RunId,
    (architect, reviewer): (&str, &str),
    evidence: serde_json::Value,
    allow_main: bool,
) {
    let syn_c = claim(eng, rid, "design.synthesize", architect);
    let mut syn_pass = pass_req(
        rid.as_str(),
        "design.synthesize",
        architect,
        Some(syn_c.claim_revision),
        allow_main,
    );
    syn_pass.custom_evidence = Some(evidence);
    submit_req(eng, syn_pass).unwrap();
    let syn_r = claim(eng, rid, "design.review", reviewer);
    pass(eng, rid, "design.review", reviewer, &syn_r, allow_main).unwrap();
}

/// In-place and lazy (`worktree`) workflows over the `AC-LOC` spec, both with a `max_net_loc` blueprint gate.
struct Loc {
    _tmp: tempfile::TempDir,
    root: PathBuf,
    cfg: StateEngineConfig,
    prov: Arc<acdd_core::ports::CompositeDomainProvider>,
    eng: StateEngine,
    in_place_profile: String,
    lazy_profile: String,
}

fn loc_fixture() -> Loc {
    // 5. Mechanical `max_net_loc` budget check (custom pre-task container, untracked UTF-8 path, explicit override decisions),
    //    `{scope_target}` digest sensitivity, custom builder role drift reset, and legacy `v0.6.0` trace compatibility.
    let loc_tmp = make_temp_dir("max-net-loc");
    let loc_root = loc_tmp.path().to_path_buf();
    init_git_repo(&loc_root, "main");
    fs::create_dir_all(loc_root.join("tests")).unwrap();
    fs::write(loc_root.join("tests/t1_test.rs"), "#[test] fn t0() {}\n").unwrap();
    fs::create_dir_all(loc_root.join("docs/milestones")).unwrap();
    let loc_p = write_profile(
        &loc_root,
        "loc.yaml",
        "version: 2\ninherit: code\ngit: { isolation: in_place, worktrees: manual }\nlimits: { max_review_cycles: 3 }\ncommands:\n  test:\n    command: \"true\"\n    test_filter: \"--filter {test}\"\n  build_check: { command: \"true\" }\n  verify_all: { command: \"true\" }\ngates:\n  - id: design\n    gates:\n      - id: synthesize\n        agent: architect\n        proof: blueprint\n        pass: review\n      - id: review\n        agent: independent_reviewer\n        proof: none\n        independent_from: [synthesize]\n  - id: tasks\n    swarm:\n      over: spec.tasks\n      gates:\n        - id: build\n          agent: builder\n          proof: none\n          save: readonly\n          pass: review\n        - id: review\n          agent: independent_reviewer\n          proof: none\n          independent_from: [build]\n          need: [build]\n          fail: build\n",
    );
    fs::write(
        loc_root.join("docs/milestones/AC-LOC.md"),
        "---\nid: AC-LOC\ntitle: Max Net LOC\nstatus: planned\n---\n### task: t1\n```yaml\ntask_ref: t1\nscope: [src/lib.rs, src/é.rs, tests/t1_test.rs]\n```\n",
    )
    .unwrap();
    git_ok(&loc_root, &["add", "."]);
    git_ok(&loc_root, &["commit", "-m", "seed loc"]);
    let lazy_loc_p = write_profile(
        &loc_root,
        "lazy_loc.yaml",
        "version: 2\ninherit: code\ngit: { isolation: worktree, worktrees: managed }\ncommands:\n  test: { command: \"true\" }\n  build_check: { command: \"true\" }\n  verify_all: { command: \"true\" }\ngates:\n  - id: design\n    gates:\n      - id: synthesize\n        agent: architect\n        proof: blueprint\n        pass: review\n      - id: review\n        agent: independent_reviewer\n        proof: none\n        independent_from: [synthesize]\n  - id: tasks\n    swarm:\n      over: spec.tasks\n      gates:\n        - id: build\n          agent: builder\n          proof: command\n          command: test\n          save: readonly\n          pass: review\n        - id: review\n          agent: independent_reviewer\n          proof: none\n          independent_from: [build]\n          need: [build]\n          fail: build\n",
    );
    let cfg = base_config(&loc_root);
    let (_, prov) = build_provider_with_mock(&cfg.modules);
    let eng = StateEngine::open(cfg.clone(), prov.clone()).unwrap();
    Loc {
        _tmp: loc_tmp,
        root: loc_root,
        cfg,
        prov,
        eng,
        in_place_profile: loc_p,
        lazy_profile: lazy_loc_p,
    }
}

impl Loc {
    fn start(&self, profile: &str, run_name: Option<&str>, worktree: bool) -> RunId {
        start_run(
            &self.eng,
            StartReq {
                spec_path: Some("docs/milestones/AC-LOC.md".to_owned()),
                workflow: Some(profile.to_owned()),
                run_name: run_name.map(|n| n.parse().unwrap()),
                in_place: !worktree,
                worktree,
                ..StartReq::default()
            },
        )
        .unwrap()
        .run
        .run_id
    }

    /// Start the in-place run and pass its blueprint (`max_net_loc: 2`).
    fn start_in_place_with_blueprint(&self) -> RunId {
        let rid = self.start(&self.in_place_profile, None, false);
        pass_blueprint(
            &self.eng,
            &rid,
            ("arch-1", "rev-bp"),
            blueprint_evidence(
                ("bb-1", "extend base"),
                (
                    "keep net prod delta <= 2 lines",
                    "extend cleanly",
                    "net prod delta > 2 -> fail closed",
                ),
            ),
            true,
        );
        rid
    }

    /// Test additions (+10 lines) are excluded; tracked `src/lib.rs` adds +2.
    fn write_build_edits(&self) {
        fs::write(
            self.root.join("tests/t1_test.rs"),
            (0..11)
                .map(|i| format!("#[test] fn t{i}() {{}}\n"))
                .collect::<String>(),
        )
        .unwrap();
        fs::write(
            self.root.join("src/lib.rs"),
            "pub fn base() -> i32 { 1 }\npub fn f1() {}\npub fn f2() {}\n",
        )
        .unwrap();
    }

    /// Untracked UTF-8 path adding +2 prod lines.
    fn write_utf8_file(&self) {
        fs::write(
            self.root.join("src/é.rs"),
            "pub fn u1() {}\npub fn u2() {}\n",
        )
        .unwrap();
    }

    /// Build passes with +2, review rejects it, and the rebuilt candidate adds untracked `src/é.rs` (+4 total).
    fn rejected_build_reclaimed_over_budget(&self) -> (RunId, ClaimResp) {
        let rid = self.start_in_place_with_blueprint();
        let b_loc = claim(&self.eng, &rid, "t1.build", "builder-loc");
        self.write_build_edits();
        pass(&self.eng, &rid, "t1.build", "builder-loc", &b_loc, true).unwrap();
        let r_loc = claim(&self.eng, &rid, "t1.review", "rev-loc");
        reject(
            &self.eng,
            &rid,
            "t1.review",
            "rev-loc",
            &r_loc,
            (
                "expand slightly",
                "needs f3/f4",
                "add u1/u2 with explicit budget override",
            ),
        );
        let b_loc2 = claim(&self.eng, &rid, "t1.build", "builder-loc");
        self.write_utf8_file();
        (rid, b_loc2)
    }

    fn post_decision(&self, rid: &RunId, by_recipient: bool, author: &str, payload: &str) {
        self.eng
            .execute(StateCommand::BlackboardPost(BlackboardPostReq {
                run: Some(rid.to_string()),
                node: (!by_recipient).then(|| "t1.build".to_owned()),
                recipient_node: by_recipient.then(|| "t1.build".to_owned()),
                subtask_ref: None,
                gate: Some("build".to_owned()),
                author: author.to_owned(),
                topic: BlackboardTopic::Decisions,
                payload: payload.to_owned(),
            }))
            .unwrap();
    }
}

#[test]
fn seam_max_net_loc_counts_tracked_and_untracked_utf8_prod_lines() {
    let loc = loc_fixture();
    let loc_rid = loc.start_in_place_with_blueprint();

    let b_loc = claim(&loc.eng, &loc_rid, "t1.build", "builder-loc");
    // Test additions (+10 lines) excluded; +2 tracked (`src/lib.rs`) + +2 untracked UTF-8 (`src/é.rs`) -> fails with +4 vs max_net_loc=2.
    loc.write_build_edits();
    loc.write_utf8_file();
    let over_err = pass(&loc.eng, &loc_rid, "t1.build", "builder-loc", &b_loc, true).unwrap_err();
    assert_eq!(over_err.code, ErrorCode::GateVerificationFailed);
    assert!(
        over_err.message.contains("+4") && over_err.message.contains("max_net_loc=2"),
        "unexpected error: {}",
        over_err.message
    );

    // Removing untracked `src/é.rs` lowers net prod delta to +2 -> passes immediately.
    fs::remove_file(loc.root.join("src/é.rs")).unwrap();
    pass(&loc.eng, &loc_rid, "t1.build", "builder-loc", &b_loc, true).unwrap();
}

/// Content-bound budget facts stub: facts bound to `self.0` (or the submitted candidate tree when `None`).
struct StubSpans(Option<TreeOid>);

impl BudgetSpansProvider for StubSpans {
    fn budget_test_facts(&self, req: &BudgetFactsReq) -> Option<BudgetTestFacts> {
        Some(BudgetTestFacts {
            candidate_tree: self.0.clone().unwrap_or_else(|| req.candidate_tree.clone()),
            baseline_spans: Default::default(),
            candidate_spans: [("src/auto_extra.rs".to_owned(), vec![(1, 2)])].into(),
            test_files: Default::default(),
        })
    }
}

#[test]
fn seam_max_net_loc_counts_lazy_admitted_edits_and_content_bound_test_facts() {
    let loc = loc_fixture();
    // Auto-admitted edits under `ScopeMode::Lazy` (worktree isolation) are also enforced by `max_net_loc`.
    let lazy_loc_rid = loc.start(&loc.lazy_profile, Some("lazy-loc"), true);
    pass_blueprint(
        &loc.eng,
        &lazy_loc_rid,
        ("arch-2", "rev-bp2"),
        blueprint_evidence(
            ("bb-2", "lazy max_net_loc"),
            (
                "count auto-admitted prod files",
                "count auto-admitted files",
                "auto-admitted file exceeds max_net_loc -> fail closed",
            ),
        ),
        false,
    );
    let lb = claim(&loc.eng, &lazy_loc_rid, "t1.build", "builder-lazy-loc");
    let lb_wt = PathBuf::from(&lb.worktree);
    // Add an out-of-scope file (`src/auto_extra.rs`, +3 prod lines) -> auto-admitted by verify, then rejected by max_net_loc=2 on submit.
    fs::write(
        lb_wt.join("src/auto_extra.rs"),
        "pub fn e1() {}\npub fn e2() {}\npub fn e3() {}\n",
    )
    .unwrap();
    assert!(
        verify_node(
            &loc.eng,
            lazy_loc_rid.as_str(),
            "t1.build",
            "builder-lazy-loc",
            None,
            Some(lb.claim_revision)
        )
        .unwrap()
        .passed
    );
    let lazy_over = pass(
        &loc.eng,
        &lazy_loc_rid,
        "t1.build",
        "builder-lazy-loc",
        &lb,
        false,
    )
    .unwrap_err();
    assert_eq!(lazy_over.code, ErrorCode::GateVerificationFailed);
    assert!(
        lazy_over.message.contains("+3") && lazy_over.message.contains("max_net_loc=2"),
        "expected auto-admitted edit to count toward max_net_loc=2, got: {}",
        lazy_over.message
    );

    // Content-bound budget facts computed before the lock: facts bound to the submitted candidate tree credit the
    // inline test lines (+3 - 2 = +1 passes), while facts bound to another tree are discarded (+3 still fails).
    for (bound_tree, credited) in [
        (Some(TreeOid::new("1".repeat(40)).unwrap()), false),
        (None, true),
    ] {
        let stub: Arc<dyn BudgetSpansProvider> = Arc::new(StubSpans(bound_tree));
        let (_, spans_prov) = build_provider_with_budget_spans(&loc.cfg.modules, Some(stub));
        let spans_eng = StateEngine::open(loc.cfg.clone(), spans_prov).unwrap();
        let result = pass(
            &spans_eng,
            &lazy_loc_rid,
            "t1.build",
            "builder-lazy-loc",
            &lb,
            false,
        );
        match (credited, result) {
            (false, Err(err)) => assert!(err.message.contains("+3"), "{}", err.message),
            (true, result) => {
                result.unwrap();
            }
            (false, Ok(_)) => {
                panic!("facts bound to another tree must not credit inline test lines")
            }
        }
    }
    clear_run(&loc.eng, lazy_loc_rid.as_str());
}

#[test]
fn seam_budget_approval_posts_rejected_for_unenforced_targets() {
    let loc = loc_fixture();
    let loc_rid = loc.start_in_place_with_blueprint();
    // A numeric approval whose target is not a budget-enforced gate or its container (none, missing, root gate, review gates),
    // or whose build gate and container carry no blueprint `max_net_loc` to override, is rejected at post time.
    let budgetless_rid = loc.start(&loc.lazy_profile, Some("budgetless"), true);
    for (rid, recipient_node) in [
        (&loc_rid, None),
        (&loc_rid, Some("root:missing")),
        (&loc_rid, Some("design.review")),
        (&loc_rid, Some("t1.review")),
        (&loc_rid, Some("t1.review.impl_review")),
        (&budgetless_rid, Some("t1.build")),
        (&budgetless_rid, Some("task:t1")),
    ] {
        let err = loc
            .eng
            .execute(StateCommand::BlackboardPost(BlackboardPostReq {
                run: Some(rid.to_string()),
                node: None,
                recipient_node: recipient_node.map(str::to_owned),
                subtask_ref: None,
                gate: None,
                author: "coordinator".to_owned(),
                topic: BlackboardTopic::Decisions,
                payload: "{\"approved_max_net_loc\": 4}".to_owned(),
            }))
            .unwrap_err();
        assert_eq!(
            err.code,
            ErrorCode::WorkflowSchemaInvalid,
            "{rid} {recipient_node:?}"
        );
    }
    clear_run(&loc.eng, budgetless_rid.as_str());
}

#[test]
fn seam_budget_override_decisions_lift_only_latest_numeric_non_self_approval() {
    let loc = loc_fixture();
    // Reject review back to build, exceed again (+4 via `src/é.rs`), verify explicit decision table vs denied/insufficient strings.
    let (loc_rid, b_loc2) = loc.rejected_build_reclaimed_over_budget();
    // Decisions accumulate across rows; only the latest numeric non-self approval covering +4 lifts the budget.
    type DecisionPosts<'a> = &'a [(&'a str, &'a str)];
    let budget_rows: [(DecisionPosts, Option<&str>); 6] = [
        (
            &[("architect", "BUDGET_OVERRIDE: expanded error handling")],
            Some("exceeds blueprint budget"),
        ),
        (
            &[("builder-loc", "Budget exception denied.")],
            Some("exceeds blueprint budget"),
        ),
        (
            &[
                ("architect", "{\"approved_max_net_loc\": 10}"),
                ("coordinator", "approved_budget: 3"),
            ],
            Some("approved_max_net_loc=3"),
        ),
        (
            &[("builder-loc", "{\"approved_max_net_loc\": 4}")],
            Some("self-approved"),
        ),
        (
            &[("builder-loc", "BUDGET_OVERRIDE: self-approved")],
            Some("self-approved"),
        ),
        (&[("coordinator", LIFTING_APPROVAL)], None),
    ];
    for (posts, expect_err) in budget_rows {
        // The lifting approval is addressed by `recipient_node` only and still binds to the task container.
        let by_recipient = expect_err.is_none();
        for (author, payload) in posts {
            loc.post_decision(&loc_rid, by_recipient, author, payload);
        }
        let res = pass(&loc.eng, &loc_rid, "t1.build", "builder-loc", &b_loc2, true);
        match expect_err {
            None => {
                res.unwrap_or_else(|err| panic!("posts={posts:?}: {err:?}"));
            }
            Some(needle) => {
                let err = res.unwrap_err();
                assert_eq!(err.code, ErrorCode::GateVerificationFailed, "{posts:?}");
                for part in [needle, "+4", "approved_max_net_loc"] {
                    assert!(err.message.contains(part), "{posts:?}: {}", err.message);
                }
            }
        }
    }
}

const LIFTING_APPROVAL: &str = "{\"approved_max_net_loc\": 4, \"reason\": \"error handling\"}";

#[test]
fn seam_review_cycle_limit_is_cumulative_across_reopen_and_sync() {
    let loc = loc_fixture();
    let (loc_rid, b_loc2) = loc.rejected_build_reclaimed_over_budget();
    // A coordinator approval lifts the budget so the rebuilt candidate passes (one rejection already persisted).
    loc.post_decision(&loc_rid, true, "coordinator", LIFTING_APPROVAL);
    pass(&loc.eng, &loc_rid, "t1.build", "builder-loc", &b_loc2, true).unwrap();

    // Cumulative review loop (`limits.max_review_cycles` = 3; one rejection persisted above): a coordinator
    // build reopen never resets the count, the third rejection escalates review, and an operator reopen
    // of the escalated review releases one claim whose rejection escalates again.
    let loc_query = StateQueryEngine::open_read_only(loc.cfg.clone(), loc.prov.clone()).unwrap();
    for (reopen, cycles_at_claim, escalates) in [
        (None, 1, false),
        (Some("t1.build"), 2, true),
        (Some("t1.review"), 3, true),
    ] {
        if let Some(target) = reopen {
            loc.eng
                .execute(StateCommand::Reopen(ReopenReq {
                    run: Some(loc_rid.to_string()),
                    node: target.to_owned(),
                    cascade: false,
                    reason: Some("loop row".to_owned()),
                }))
                .unwrap();
        }
        if reopen == Some("t1.build") {
            let rb = claim(&loc.eng, &loc_rid, "t1.build", "builder-loc");
            pass(&loc.eng, &loc_rid, "t1.build", "builder-loc", &rb, true).unwrap();
        }
        let rc = claim(&loc.eng, &loc_rid, "t1.review", "rev-loc");
        assert_eq!(
            rc.review_cycles.map(|c| (c.count, c.limit)),
            Some((cycles_at_claim, 3)),
            "reopen={reopen:?}"
        );
        reject(
            &loc.eng,
            &loc_rid,
            "t1.review",
            "rev-loc",
            &rc,
            ("still incomplete", "incomplete", "finish"),
        );
        let StateQueryOutput::Status(status) = loc_query
            .query(StateQuery::Status(StatusReq {
                run: Some(loc_rid.to_string()),
            }))
            .unwrap()
        else {
            panic!("expected status output");
        };
        assert_eq!(status.review_cycles["task:t1"].count, cycles_at_claim + 1);
        assert_eq!(
            status.nodes.iter().any(
                |n| n.node_id.as_str() == "task:t1:review" && n.status == NodeStatus::Escalated
            ),
            escalates,
            "reopen={reopen:?}"
        );
    }
    // `sync` re-plans the run from the spec but never resets the persisted cycle count.
    loc.eng
        .execute(StateCommand::Sync(acdd_state::usecases::dto::SyncReq {
            run: Some(loc_rid.to_string()),
            rebind_workflow: false,
            rebind_base: false,
        }))
        .unwrap();
    let StateQueryOutput::Status(status) = loc_query
        .query(StateQuery::Status(StatusReq {
            run: Some(loc_rid.to_string()),
        }))
        .unwrap()
    else {
        panic!("expected status output");
    };
    assert_eq!(status.review_cycles["task:t1"].count, 4);
}
