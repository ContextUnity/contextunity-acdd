use super::*;

#[test]
fn seam_git_e2e_budget_net_loc_and_review_cycle_limits() {
    // 5. Mechanical `max_net_loc` budget check (custom pre-task container, untracked UTF-8 path, explicit override decisions),
    //    `{scope_target}` digest sensitivity, custom builder role drift reset, and legacy `v0.6.0` trace compatibility.
    let loc_tmp = make_temp_dir("max-net-loc");
    let loc_root = loc_tmp.path();
    init_git_repo(loc_root, "main");
    fs::create_dir_all(loc_root.join("tests")).unwrap();
    fs::write(loc_root.join("tests/t1_test.rs"), "#[test] fn t0() {}\n").unwrap();
    fs::create_dir_all(loc_root.join("docs/milestones")).unwrap();
    let loc_p = write_profile(
        loc_root,
        "loc.yaml",
        "version: 2\ninherit: code\ngit: { isolation: in_place, worktrees: manual }\ncommands:\n  test:\n    command: \"true\"\n    test_filter: \"--filter {test}\"\n  build_check: { command: \"true\" }\n  verify_all: { command: \"true\" }\ngates:\n  - id: design\n    gates:\n      - id: synthesize\n        agent: architect\n        proof: blueprint\n        pass: review\n      - id: review\n        agent: independent_reviewer\n        proof: none\n        independent_from: [synthesize]\n  - id: tasks\n    swarm:\n      over: spec.tasks\n      gates:\n        - id: build\n          agent: builder\n          proof: none\n          save: readonly\n          pass: review\n        - id: review\n          agent: independent_reviewer\n          proof: none\n          independent_from: [build]\n          need: [build]\n          fail: build\n",
    );
    fs::write(
        loc_root.join("docs/milestones/AC-LOC.md"),
        "---\nid: AC-LOC\ntitle: Max Net LOC\nstatus: planned\n---\n### task: t1\n```yaml\ntask_ref: t1\nscope: [src/lib.rs, src/é.rs, tests/t1_test.rs]\n```\n",
    )
    .unwrap();
    git_ok(loc_root, &["add", "."]);
    git_ok(loc_root, &["commit", "-m", "seed loc"]);
    let loc_cfg = base_config(loc_root);
    let (_, loc_prov) = build_provider_with_mock(&loc_cfg.modules);
    let loc_eng = StateEngine::open(loc_cfg.clone(), loc_prov.clone()).unwrap();
    let loc_start = start_run(
        &loc_eng,
        StartReq {
            spec_path: Some("docs/milestones/AC-LOC.md".to_owned()),
            workflow: Some(loc_p),
            in_place: true,
            ..StartReq::default()
        },
    )
    .unwrap();
    let loc_rid = loc_start.run.run_id.clone();

    let syn_c = claim_node(
        &loc_eng,
        loc_rid.as_str(),
        "design.synthesize",
        "arch-1",
        None,
        false,
        false,
        None,
    )
    .unwrap();
    let mut syn_pass = pass_req(
        loc_rid.as_str(),
        "design.synthesize",
        "arch-1",
        Some(syn_c.claim_revision),
        true,
    );
    syn_pass.custom_evidence = Some(json!({
        "cited_invariants": ["INV-SINGLE-OWNER"],
        "cited_symbols": ["base"],
        "global_negative_boundaries": ["none"],
        "blackboard_decision_id": "bb-1",
        "tasks": {
            "t1": {
                "layer": "core",
                "summary": "extend base",
                "exported_interfaces": ["base"],
                "negative_boundaries": ["no shadow helpers"],
                "incoming_seams": [],
                "outgoing_seams": [],
                "canonical_owners": ["src/lib.rs::base"],
                "mechanism_rules": ["keep net prod delta <= 2 lines"],
                "consumers": ["src/lib.rs::base — extend cleanly"],
                "edge_cases": ["net prod delta > 2 -> fail closed"],
                "reference_patterns": ["src/lib.rs::base"],
                "max_net_loc": 2
            }
        }
    }));
    submit_req(&loc_eng, syn_pass).unwrap();
    let syn_r = claim_node(
        &loc_eng,
        loc_rid.as_str(),
        "design.review",
        "rev-bp",
        None,
        false,
        false,
        None,
    )
    .unwrap();
    submit_req(
        &loc_eng,
        pass_req(
            loc_rid.as_str(),
            "design.review",
            "rev-bp",
            Some(syn_r.claim_revision),
            true,
        ),
    )
    .unwrap();

    let b_loc = claim_node(
        &loc_eng,
        loc_rid.as_str(),
        "t1.build",
        "builder-loc",
        None,
        false,
        false,
        None,
    )
    .unwrap();
    // Test additions (+10 lines) excluded; +2 tracked (`src/lib.rs`) + +2 untracked UTF-8 (`src/é.rs`) -> fails with +4 vs max_net_loc=2.
    fs::write(
        loc_root.join("tests/t1_test.rs"),
        (0..11)
            .map(|i| format!("#[test] fn t{i}() {{}}\n"))
            .collect::<String>(),
    )
    .unwrap();
    fs::write(
        loc_root.join("src/lib.rs"),
        "pub fn base() -> i32 { 1 }\npub fn f1() {}\npub fn f2() {}\n",
    )
    .unwrap();
    fs::write(
        loc_root.join("src/é.rs"),
        "pub fn u1() {}\npub fn u2() {}\n",
    )
    .unwrap();
    let over_err = submit_req(
        &loc_eng,
        pass_req(
            loc_rid.as_str(),
            "t1.build",
            "builder-loc",
            Some(b_loc.claim_revision),
            true,
        ),
    )
    .unwrap_err();
    assert_eq!(over_err.code, ErrorCode::GateVerificationFailed);
    assert!(
        over_err.message.contains("+4") && over_err.message.contains("max_net_loc=2"),
        "unexpected error: {}",
        over_err.message
    );

    // Removing untracked `src/é.rs` lowers net prod delta to +2 -> passes immediately.
    fs::remove_file(loc_root.join("src/é.rs")).unwrap();
    submit_req(
        &loc_eng,
        pass_req(
            loc_rid.as_str(),
            "t1.build",
            "builder-loc",
            Some(b_loc.claim_revision),
            true,
        ),
    )
    .unwrap();

    // Auto-admitted edits under `ScopeMode::Lazy` (worktree isolation) are also enforced by `max_net_loc`.
    let lazy_loc_p = write_profile(
        loc_root,
        "lazy_loc.yaml",
        "version: 2\ninherit: code\ngit: { isolation: worktree, worktrees: managed }\ncommands:\n  test: { command: \"true\" }\n  build_check: { command: \"true\" }\n  verify_all: { command: \"true\" }\ngates:\n  - id: design\n    gates:\n      - id: synthesize\n        agent: architect\n        proof: blueprint\n        pass: review\n      - id: review\n        agent: independent_reviewer\n        proof: none\n        independent_from: [synthesize]\n  - id: tasks\n    swarm:\n      over: spec.tasks\n      gates:\n        - id: build\n          agent: builder\n          proof: command\n          command: test\n          save: readonly\n          pass: review\n        - id: review\n          agent: independent_reviewer\n          proof: none\n          independent_from: [build]\n          need: [build]\n          fail: build\n",
    );
    let lazy_loc_start = start_run(
        &loc_eng,
        StartReq {
            spec_path: Some("docs/milestones/AC-LOC.md".to_owned()),
            workflow: Some(lazy_loc_p.clone()),
            run_name: Some("lazy-loc".parse().unwrap()),
            worktree: true,
            ..StartReq::default()
        },
    )
    .unwrap();
    let lazy_loc_rid = lazy_loc_start.run.run_id.clone();
    let lsyn_c = claim_node(
        &loc_eng,
        lazy_loc_rid.as_str(),
        "design.synthesize",
        "arch-2",
        None,
        false,
        false,
        None,
    )
    .unwrap();
    let mut lsyn_pass = pass_req(
        lazy_loc_rid.as_str(),
        "design.synthesize",
        "arch-2",
        Some(lsyn_c.claim_revision),
        false,
    );
    lsyn_pass.custom_evidence = Some(json!({
        "cited_invariants": ["INV-SINGLE-OWNER"],
        "cited_symbols": ["base"],
        "global_negative_boundaries": ["none"],
        "blackboard_decision_id": "bb-2",
        "tasks": {
            "t1": {
                "layer": "core",
                "summary": "lazy max_net_loc",
                "exported_interfaces": ["base"],
                "negative_boundaries": ["no shadow helpers"],
                "incoming_seams": [],
                "outgoing_seams": [],
                "canonical_owners": ["src/lib.rs::base"],
                "mechanism_rules": ["count auto-admitted prod files"],
                "consumers": ["src/lib.rs::base — count auto-admitted files"],
                "edge_cases": ["auto-admitted file exceeds max_net_loc -> fail closed"],
                "reference_patterns": ["src/lib.rs::base"],
                "max_net_loc": 2
            }
        }
    }));
    submit_req(&loc_eng, lsyn_pass).unwrap();
    let lsyn_r = claim_node(
        &loc_eng,
        lazy_loc_rid.as_str(),
        "design.review",
        "rev-bp2",
        None,
        false,
        false,
        None,
    )
    .unwrap();
    submit_req(
        &loc_eng,
        pass_req(
            lazy_loc_rid.as_str(),
            "design.review",
            "rev-bp2",
            Some(lsyn_r.claim_revision),
            false,
        ),
    )
    .unwrap();
    let lb = claim_node(
        &loc_eng,
        lazy_loc_rid.as_str(),
        "t1.build",
        "builder-lazy-loc",
        None,
        false,
        false,
        None,
    )
    .unwrap();
    let lb_wt = PathBuf::from(&lb.worktree);
    // Add an out-of-scope file (`src/auto_extra.rs`, +3 prod lines) -> auto-admitted by verify, then rejected by max_net_loc=2 on submit.
    fs::write(
        lb_wt.join("src/auto_extra.rs"),
        "pub fn e1() {}\npub fn e2() {}\npub fn e3() {}\n",
    )
    .unwrap();
    assert!(
        verify_node(
            &loc_eng,
            lazy_loc_rid.as_str(),
            "t1.build",
            "builder-lazy-loc",
            None,
            Some(lb.claim_revision)
        )
        .unwrap()
        .passed
    );
    let lazy_over = submit_req(
        &loc_eng,
        pass_req(
            lazy_loc_rid.as_str(),
            "t1.build",
            "builder-lazy-loc",
            Some(lb.claim_revision),
            false,
        ),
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
    for (bound_tree, credited) in [
        (Some(TreeOid::new("1".repeat(40)).unwrap()), false),
        (None, true),
    ] {
        let stub: Arc<dyn BudgetSpansProvider> = Arc::new(StubSpans(bound_tree));
        let (_, spans_prov) = build_provider_with_budget_spans(&loc_cfg.modules, Some(stub));
        let spans_eng = StateEngine::open(loc_cfg.clone(), spans_prov).unwrap();
        let result = submit_req(
            &spans_eng,
            pass_req(
                lazy_loc_rid.as_str(),
                "t1.build",
                "builder-lazy-loc",
                Some(lb.claim_revision),
                false,
            ),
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
    clear_run(&loc_eng, lazy_loc_rid.as_str());

    // Reject review back to build, exceed again (+4 via `src/é.rs`), verify explicit decision table vs denied/insufficient strings.
    let r_loc = claim_node(
        &loc_eng,
        loc_rid.as_str(),
        "t1.review",
        "rev-loc",
        None,
        false,
        false,
        None,
    )
    .unwrap();
    submit_req(
        &loc_eng,
        SubmitReq {
            action: SubmitAction::Reject,
            rejection_findings: Some(RejectionFindings {
                kind: RejectionKind::defect(),
                summary: "expand slightly".to_owned(),
                blackboard_message_id: None,
                items: vec![FindingItem {
                    severity: FindingSeverity::Low,
                    path: Some("src/lib.rs".to_owned()),
                    message: "needs f3/f4".to_owned(),
                    remediation: "add u1/u2 with explicit budget override".to_owned(),
                }],
            }),
            ..pass_req(
                loc_rid.as_str(),
                "t1.review",
                "rev-loc",
                Some(r_loc.claim_revision),
                true,
            )
        },
    )
    .unwrap();
    let b_loc2 = claim_node(
        &loc_eng,
        loc_rid.as_str(),
        "t1.build",
        "builder-loc",
        None,
        false,
        false,
        None,
    )
    .unwrap();
    fs::write(
        loc_root.join("src/é.rs"),
        "pub fn u1() {}\npub fn u2() {}\n",
    )
    .unwrap();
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
        (
            &[(
                "coordinator",
                "{\"approved_max_net_loc\": 4, \"reason\": \"error handling\"}",
            )],
            None,
        ),
    ];
    // A numeric approval whose target is not a budget-enforced gate or its container (none, missing, root gate, review gates),
    // or whose build gate and container carry no blueprint `max_net_loc` to override, is rejected at post time.
    let budgetless_rid = start_run(
        &loc_eng,
        StartReq {
            spec_path: Some("docs/milestones/AC-LOC.md".to_owned()),
            workflow: Some(lazy_loc_p),
            run_name: Some("budgetless".parse().unwrap()),
            worktree: true,
            ..StartReq::default()
        },
    )
    .unwrap()
    .run
    .run_id;
    for (rid, recipient_node) in [
        (&loc_rid, None),
        (&loc_rid, Some("root:missing")),
        (&loc_rid, Some("design.review")),
        (&loc_rid, Some("t1.review")),
        (&loc_rid, Some("t1.review.impl_review")),
        (&budgetless_rid, Some("t1.build")),
        (&budgetless_rid, Some("task:t1")),
    ] {
        let err = loc_eng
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
    clear_run(&loc_eng, budgetless_rid.as_str());
    for (posts, expect_err) in budget_rows {
        // The lifting approval is addressed by `recipient_node` only and still binds to the task container.
        let by_recipient = expect_err.is_none();
        for (author, payload) in posts {
            loc_eng
                .execute(StateCommand::BlackboardPost(BlackboardPostReq {
                    run: Some(loc_rid.to_string()),
                    node: (!by_recipient).then(|| "t1.build".to_owned()),
                    recipient_node: by_recipient.then(|| "t1.build".to_owned()),
                    subtask_ref: None,
                    gate: Some("build".to_owned()),
                    author: (*author).to_owned(),
                    topic: BlackboardTopic::Decisions,
                    payload: (*payload).to_owned(),
                }))
                .unwrap();
        }
        let res = submit_req(
            &loc_eng,
            pass_req(
                loc_rid.as_str(),
                "t1.build",
                "builder-loc",
                Some(b_loc2.claim_revision),
                true,
            ),
        );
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

    // Cumulative review loop (`limits.max_review_cycles` = 3; one rejection persisted above): a coordinator
    // build reopen never resets the count, the third rejection escalates review, and an operator reopen
    // of the escalated review releases one claim whose rejection escalates again.
    let loc_query = StateQueryEngine::open_read_only(loc_cfg.clone(), loc_prov.clone()).unwrap();
    for (reopen, cycles_at_claim, escalates) in [
        (None, 1, false),
        (Some("t1.build"), 2, true),
        (Some("t1.review"), 3, true),
    ] {
        if let Some(target) = reopen {
            loc_eng
                .execute(StateCommand::Reopen(ReopenReq {
                    run: Some(loc_rid.to_string()),
                    node: target.to_owned(),
                    cascade: false,
                    reason: Some("loop row".to_owned()),
                }))
                .unwrap();
        }
        if reopen == Some("t1.build") {
            let rb = claim_node(
                &loc_eng,
                loc_rid.as_str(),
                "t1.build",
                "builder-loc",
                None,
                false,
                false,
                None,
            )
            .unwrap();
            submit_req(
                &loc_eng,
                pass_req(
                    loc_rid.as_str(),
                    "t1.build",
                    "builder-loc",
                    Some(rb.claim_revision),
                    true,
                ),
            )
            .unwrap();
        }
        let rc = claim_node(
            &loc_eng,
            loc_rid.as_str(),
            "t1.review",
            "rev-loc",
            None,
            false,
            false,
            None,
        )
        .unwrap();
        assert_eq!(
            rc.review_cycles.map(|c| (c.count, c.limit)),
            Some((cycles_at_claim, 3)),
            "reopen={reopen:?}"
        );
        submit_req(
            &loc_eng,
            SubmitReq {
                action: SubmitAction::Reject,
                rejection_findings: Some(RejectionFindings {
                    kind: RejectionKind::defect(),
                    summary: "still incomplete".to_owned(),
                    blackboard_message_id: None,
                    items: vec![FindingItem {
                        severity: FindingSeverity::Low,
                        path: Some("src/lib.rs".to_owned()),
                        message: "incomplete".to_owned(),
                        remediation: "finish".to_owned(),
                    }],
                }),
                ..pass_req(
                    loc_rid.as_str(),
                    "t1.review",
                    "rev-loc",
                    Some(rc.claim_revision),
                    true,
                )
            },
        )
        .unwrap();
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
            status
                .nodes
                .iter()
                .any(|n| n.node_id == "task:t1:review" && n.status == NodeStatus::Escalated),
            escalates,
            "reopen={reopen:?}"
        );
    }
    // `sync` re-plans the run from the spec but never resets the persisted cycle count.
    loc_eng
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
