use super::*;

#[test]
fn seam_modules_matrix_enforces_feature_disabled_and_domain_capabilities() {
    let tmp = make_temp_dir("modules-matrix");
    let mut cfg = base_config(tmp.path());
    cfg.modules.disabled.insert("state".to_owned());
    let (_, provider) = build_provider_with_mock(&cfg.modules);

    assert_eq!(
        StateEngine::open(cfg.clone(), provider.clone())
            .err()
            .unwrap()
            .code,
        ErrorCode::FeatureDisabled
    );
    assert!(!tmp.path().join(".acdd/state.sqlite").exists());

    let ro = StateQueryEngine::open_read_only(cfg.clone(), provider.clone()).unwrap();
    for q in [
        StateQuery::Status(StatusReq::default()),
        StateQuery::List(ListReq::default()),
        StateQuery::Next(NextReq::default()),
        StateQuery::BlackboardRead(BlackboardReadReq::default()),
        StateQuery::Observability(ObservabilityReq::default()),
    ] {
        assert_eq!(ro.query(q).unwrap_err().code, ErrorCode::FeatureDisabled);
    }

    let harness = RunHarness::in_memory().unwrap();
    assert_eq!(
        harness
            .execute(
                &cfg,
                &provider,
                StateCommand::Draft(DraftReq {
                    spec: "milestones".to_owned(),
                    slug: "blocked".to_owned(),
                    prefix: None,
                    title: None,
                    workflow: None,
                })
            )
            .unwrap_err()
            .code,
        ErrorCode::FeatureDisabled
    );

    // #30: Stateless CallPluginTool remains usable with modules.state == false; run-scoped stays blocked.
    for (run, expect_ok) in [(None, true), (Some("run-x".to_owned()), false)] {
        let res = harness.execute(
            &cfg,
            &provider,
            StateCommand::CallPluginTool(CallPluginToolReq {
                tool_name: "http_probe".to_owned(),
                args: json!({ "url": "https://example.invalid/stateless" }),
                run,
                node: None,
                worktree: None,
            }),
        );
        if expect_ok {
            assert!(matches!(res, Ok(StateCommandOutput::CallPluginTool(_))));
        } else {
            assert_eq!(res.unwrap_err().code, ErrorCode::FeatureDisabled);
        }
    }

    let mut bb_cfg = base_config(tmp.path());
    bb_cfg.modules.disabled.insert("blackboard".to_owned());
    let (_, bb_prov) = build_provider_with_mock(&bb_cfg.modules);
    assert_eq!(
        queries::execute_query(
            &bb_cfg,
            &harness,
            &bb_prov,
            StateQuery::BlackboardRead(BlackboardReadReq::default())
        )
        .unwrap_err()
        .code,
        ErrorCode::FeatureDisabled
    );
    assert!(queries::execute_query(
        &bb_cfg,
        &harness,
        &bb_prov,
        StateQuery::Status(StatusReq::default())
    )
    .is_ok());
    assert_eq!(
        harness
            .execute(
                &bb_cfg,
                &bb_prov,
                StateCommand::BlackboardPost(BlackboardPostReq {
                    run: None,
                    node: None,
                    recipient_node: None,
                    subtask_ref: None,
                    gate: None,
                    author: "builder".to_owned(),
                    topic: BlackboardTopic::Notes,
                    payload: "note".to_owned(),
                })
            )
            .unwrap_err()
            .code,
        ErrorCode::FeatureDisabled
    );

    let mut no_cd_cfg = base_config(tmp.path());
    no_cd_cfg.modules.disabled.insert("code".to_owned());
    no_cd_cfg.modules.disabled.insert("docs".to_owned());
    let (_, no_cd_prov) = build_provider_with_mock(&no_cd_cfg.modules);
    assert!(
        !no_cd_prov.is_domain_enabled("code")
            && !no_cd_prov.is_domain_enabled("docs")
            && no_cd_prov.is_domain_enabled("http")
    );
    assert_eq!(
        no_cd_prov
            .validate_check_ref("code.graph_fresh", &json!({}))
            .unwrap_err()
            .code,
        ErrorCode::DomainCapabilityUnavailable
    );

    let mut no_http_cfg = base_config(tmp.path());
    no_http_cfg.modules.domains.insert("http".to_owned(), false);
    let (_, no_http_prov) = build_provider_with_mock(&no_http_cfg.modules);
    assert_eq!(
        harness
            .execute(
                &no_http_cfg,
                &no_http_prov,
                StateCommand::CallPluginTool(CallPluginToolReq {
                    tool_name: "http_probe".to_owned(),
                    args: json!({ "url": "https://example.invalid" }),
                    run: None,
                    node: None,
                    worktree: None,
                })
            )
            .unwrap_err()
            .code,
        ErrorCode::DomainCapabilityUnavailable
    );
}

#[test]
fn seam_mock_domain_provider_plugin_tool_and_gate_tools_matrix() {
    let tmp = make_temp_dir("plugin-tool");
    let cfg = base_config(tmp.path());
    let (mock, provider) = build_provider_with_mock(&cfg.modules);
    let engine = StateEngine::open(cfg, provider).unwrap();

    for (name, tool_name, args, expect_err, delta) in [
        (
            "valid_probe",
            "http_probe",
            json!({ "url": "https://example.invalid/health" }),
            None,
            1usize,
        ),
        (
            "missing_url",
            "http_probe",
            json!({}),
            Some(ErrorCode::WorkflowSchemaInvalid),
            0,
        ),
        (
            "extra_prop",
            "http_probe",
            json!({ "url": "https://x", "extra": 42 }),
            Some(ErrorCode::WorkflowSchemaInvalid),
            0,
        ),
        (
            "unknown_tool",
            "http_nonexistent",
            json!({}),
            Some(ErrorCode::DomainCapabilityUnavailable),
            0,
        ),
    ] {
        let before = mock.tool_calls();
        let res = engine.execute(StateCommand::CallPluginTool(CallPluginToolReq {
            tool_name: tool_name.to_owned(),
            args,
            run: None,
            node: None,
            worktree: None,
        }));
        assert_eq!(mock.tool_calls() - before, delta, "delta for {name}");
        match expect_err {
            None => match res.unwrap() {
                StateCommandOutput::CallPluginTool(out) => assert_eq!(
                    out.output,
                    DomainToolOutput::Json(
                        json!({ "tool": "probe", "url": "https://example.invalid/health", "status": 200 })
                    )
                ),
                other => panic!("unexpected output for {name}: {other:?}"),
            },
            Some(code) => assert_eq!(res.unwrap_err().code, code, "case {name}"),
        }
    }

    let make_tool_prof = |tool: &str| {
        format!(
        "version: 2\ninherit: base\ncommands:\n  test:\n    command: \"true\"\n    test_filter: \"--filter {{test}}\"\n  check:\n    command: \"true\"\n  lint:\n    command: \"true\"\ngates:\n  - id: probe_gate\n    proof: none\n    tools: [{tool}]\n  - id: tasks\n    swarm:\n      over: spec.tasks\n      gates:\n        - id: build\n          proof: none\n"
    )
    };
    let bad_p = write_profile(
        tmp.path(),
        "plugin_bad.yaml",
        &make_tool_prof("http_missing_tool"),
    );
    let ok_p = write_profile(tmp.path(), "plugin_ok.yaml", &make_tool_prof("http_probe"));
    assert_eq!(
        start_run(
            &engine,
            StartReq {
                goal: Some("Bad".to_owned()),
                workflow: Some(bad_p),
                ..StartReq::default()
            }
        )
        .unwrap_err()
        .code,
        ErrorCode::DomainCapabilityUnavailable
    );
    let ok_started = start_run(
        &engine,
        StartReq {
            goal: Some("Ok".to_owned()),
            workflow: Some(ok_p),
            in_place: true,
            ..StartReq::default()
        },
    )
    .unwrap();
    clear_run(&engine, ok_started.run.run_id.as_str());

    // #1: In-flight mutating call Running trace inspects prev.idempotency_key without abort/re-dispatch,
    // even under out-of-scope drift, and respects recovery_only if finished concurrently.
    let mut_tmp = make_temp_dir("mut-call");
    let _ = init_git_repo(mut_tmp.path(), "main");
    let mut_p = write_profile(
        mut_tmp.path(),
        "mut_call.yaml",
        r#"version: 2
inherit: base
protected_paths: [Cargo.toml]
commands:
  test:
    command: "true"
    test_filter: "--filter {test}"
  check: { command: "true" }
  lint: { command: "true" }
gates:
  - id: deploy_gate
    proof: call
    call: http.dispatch
    with: { target: prod }
  - id: tasks
    swarm:
      over: spec.tasks
      gates:
        - id: build
          proof: none
"#,
    );
    let mut_cfg = base_config(mut_tmp.path());
    let (mut_mock, mut_prov) = build_provider_with_mock(&mut_cfg.modules);
    mut_mock.set_assert_repo_lock_free(mut_tmp.path().join(".git/acdd/repo.lock"));
    let mut_engine = StateEngine::open(mut_cfg.clone(), mut_prov).unwrap();
    let mut_start = start_run(
        &mut_engine,
        StartReq {
            goal: Some("Mutating call crash recovery".to_owned()),
            workflow: Some(mut_p),
            in_place: true,
            ..StartReq::default()
        },
    )
    .unwrap();
    let mut_rid = mut_start.run.run_id.clone();
    let mut_claim = claim_node(
        &mut_engine,
        mut_rid.as_str(),
        "deploy_gate",
        "w-mut",
        None,
        false,
        false,
        None,
    )
    .unwrap();
    let mut_backend = backend_for(&mut_cfg);
    let before_snap = mut_backend.load_run_graph(&mut_rid).unwrap().unwrap();
    let deploy_node = before_snap
        .nodes
        .iter()
        .find(|n| n.node_id.as_str() == "root:deploy_gate")
        .unwrap();
    let precond = StoragePreconditions {
        expected_run_generation: before_snap.run.generation,
        expected_node_versions: vec![NodeVersionExpectation {
            node_id: deploy_node.node_id.clone(),
            expected_version: deploy_node.node_version,
        }],
        expected_claim_revision: Some(mut_claim.claim_revision),
        expected_contract_revision: Some(deploy_node.contract_revision),
        expected_worker_id: deploy_node.worker_id.clone(),
        required_predecessor_trees: Vec::new(),
    };
    mut_backend
        .exec_tx(|tx| {
            tx.start_trace(
                &precond,
                &TraceStartInput {
                    run_id: mut_rid.clone(),
                    node_id: deploy_node.node_id.clone(),
                    claim_revision: mut_claim.claim_revision,
                    contract_revision: deploy_node.contract_revision,
                    execution_digest: "deadbeef".to_owned(),
                    idempotency_key: Some("prior-crash-key".to_owned()),
                    command_id: None,
                    command_line: None,
                    action_id: Some(
                        acdd_core::contracts::ids::ActionId::new("http.dispatch").unwrap(),
                    ),
                    test_target: None,
                    candidate_tree_before: mut_claim.candidate_tree.clone(),
                    log_relpath: "logs/deploy.log".to_owned(),
                    started_at: "2026-11-18T00:00:00.000Z".to_owned(),
                },
            )
            .map(|_| ())
        })
        .unwrap();

    for (write_drift, expect_code, expect_lookup_delta) in [
        (false, ErrorCode::MutatingActionUncertainOutcome, 1usize),
        (true, ErrorCode::MutatingActionUncertainOutcome, 1),
    ] {
        if write_drift {
            fs::write(
                mut_tmp.path().join("Cargo.toml"),
                "[package]\nname = \"drift\"\n",
            )
            .unwrap();
        }
        let lb = mut_mock.lookup_calls();
        let ab = mut_mock.action_calls();
        let err = verify_node(
            &mut_engine,
            mut_rid.as_str(),
            "deploy_gate",
            "w-mut",
            None,
            Some(mut_claim.claim_revision),
        )
        .unwrap_err();
        assert_eq!(err.code, expect_code);
        assert_eq!(mut_mock.lookup_calls() - lb, expect_lookup_delta);
        assert_eq!(mut_mock.action_calls() - ab, 0);
        let tr = mut_backend
            .load_run_graph(&mut_rid)
            .unwrap()
            .unwrap()
            .traces
            .into_iter()
            .filter(|t| t.node_id.as_str() == "root:deploy_gate")
            .max_by_key(|t| t.trace_row_id.unwrap_or(0))
            .unwrap();
        assert_eq!(tr.status, TraceStatus::Running);
    }

    let tr_id = mut_backend
        .load_run_graph(&mut_rid)
        .unwrap()
        .unwrap()
        .traces
        .into_iter()
        .filter(|t| t.node_id.as_str() == "root:deploy_gate")
        .max_by_key(|t| t.trace_row_id.unwrap_or(0))
        .unwrap()
        .trace_row_id
        .unwrap();
    mut_backend
        .exec_tx(|tx| {
            tx.finish_trace(&TraceFinishInput {
                trace_row_id: tr_id,
                status: TraceStatus::Failed,
                exit_code: None,
                passed_tests: Vec::new(),
                failed_tests: Vec::new(),
                check_results: Vec::new(),
                candidate_tree_after: None,
                execution_digest: None,
                finished_at: "2026-11-18T00:01:00.000Z".to_owned(),
            })
        })
        .unwrap();
    let ab = mut_mock.action_calls();
    assert_eq!(
        verify_node(
            &mut_engine,
            mut_rid.as_str(),
            "deploy_gate",
            "w-mut",
            None,
            Some(mut_claim.claim_revision)
        )
        .unwrap_err()
        .code,
        ErrorCode::OutOfScopeChanges
    );
    assert_eq!(mut_mock.action_calls() - ab, 0);
}

#[test]
fn seam_draft_sequential_numbering_and_archive_scan() {
    let tmp = make_temp_dir("draft");
    let milestones_dir = tmp.path().join("docs/milestones");
    fs::create_dir_all(milestones_dir.join("archive")).unwrap();
    fs::write(milestones_dir.join("AC-003-alpha.md"), "# AC-003\n").unwrap();
    fs::write(milestones_dir.join("archive/AC-007-omega.md"), "# AC-007\n").unwrap();

    let cfg = base_config(tmp.path());
    let (_, provider) = build_provider_with_mock(&cfg.modules);
    let harness = RunHarness::in_memory().unwrap();

    match harness
        .execute(
            &cfg,
            &provider,
            StateCommand::Draft(DraftReq {
                spec: "milestones".to_owned(),
                slug: "new-feature".to_owned(),
                prefix: None,
                title: Some("New Feature".to_owned()),
                workflow: None,
            }),
        )
        .unwrap()
    {
        StateCommandOutput::Draft(d) => {
            assert_eq!(d.spec_id.as_str(), "AC-008");
            assert_eq!(d.spec_path, "docs/milestones/AC-008-new-feature.md");
            assert!(tmp.path().join(&d.spec_path).is_file());
        }
        other => panic!("unexpected draft output: {other:?}"),
    }
    assert_eq!(
        harness
            .execute(
                &cfg,
                &provider,
                StateCommand::Draft(DraftReq {
                    spec: "milestones".to_owned(),
                    slug: "---".to_owned(),
                    prefix: None,
                    title: None,
                    workflow: None,
                })
            )
            .unwrap_err()
            .code,
        ErrorCode::SpecSchemaInvalid
    );
}

#[test]
fn seam_start_ephemeral_goal_and_cross_workspace_depends_on_matrix() {
    let root_tmp = make_temp_dir("start-main");
    let other_tmp = make_temp_dir("start-other");
    let mut cfg = base_config(root_tmp.path());
    cfg.linked_workspaces
        .insert("other".to_owned(), other_tmp.path().to_path_buf());
    let (_, provider) = build_provider_with_mock(&cfg.modules);
    let engine = StateEngine::open(cfg.clone(), provider.clone()).unwrap();

    let bound_p = write_profile(
        root_tmp.path(),
        "bound.yaml",
        "version: 2\ninherit: base\ncommands:\n  test:\n    command: \"true\"\n    test_filter: \"--filter {test}\"\n  build_check: { command: \"true\" }\n  verify_all: { command: \"true\" }\ngates:\n  - id: tasks\n    swarm:\n      over: spec.tasks\n      gates:\n        - id: build\n          proof: none\n  - id: handoff\n    proof: none\n    need: [tasks.build]\n    save:\n      handoff: { archive: true, prune: true }\n",
    );
    assert_eq!(
        start_run(
            &engine,
            StartReq {
                spec_path: Some("docs/milestones/AC-001.md".to_owned()),
                goal: Some("Also".to_owned()),
                ..StartReq::default()
            }
        )
        .unwrap_err()
        .code,
        ErrorCode::WorkflowSchemaInvalid
    );
    let eph = start_run(
        &engine,
        StartReq {
            goal: Some("Ship ephemeral run".to_owned()),
            workflow: Some(bound_p.clone()),
            scope: vec!["crates/a/**".to_owned()],
            in_place: true,
            ..StartReq::default()
        },
    )
    .unwrap();
    assert!(eph.run.is_ephemeral);
    assert!(root_tmp
        .path()
        .join(eph.materialized_spec_path.unwrap())
        .is_file());
    assert!(root_tmp
        .path()
        .join(format!(
            ".acdd/run/{}/profile.resolved.yaml",
            eph.run.run_id
        ))
        .is_file());
    clear_run(&engine, eph.run.run_id.as_str());

    fs::create_dir_all(root_tmp.path().join("docs/milestones")).unwrap();
    let dep_spec = "---\nid: AC-010\ntitle: Dependent Run\nstatus: planned\ndepends_on:\n  - \"other/AC-001:t1\"\n---\n### task: t1\n```yaml\ntask_ref: t1\nscope: [crates/a/**]\nacceptance_criteria:\n  - Consumer works\n```\n";
    fs::write(
        root_tmp.path().join("docs/milestones/AC-010-dep.md"),
        dep_spec,
    )
    .unwrap();
    fs::write(
        root_tmp.path().join("docs/milestones/AC-010-bad-task.md"),
        dep_spec.replace("other/AC-001:t1", "other/AC-001:missing_task"),
    )
    .unwrap();

    let other_cfg = base_config(other_tmp.path());
    let _other_engine = StateEngine::open(other_cfg.clone(), provider).unwrap();
    let other_backend = backend_for(&other_cfg);
    let og1 = build_rich_graph(other_tmp.path(), "run-other-001", IsolationMode::InPlace);
    let tomb1 = sample_tombstone(
        "run-other-001",
        "other-cleared",
        Some("AC-001"),
        TerminalStatus::Cleared,
        None,
    );
    other_backend
        .exec_tx(|tx| {
            tx.insert_run_graph(&og1)?;
            tx.archive_and_prune_run(&empty_preconditions(1), &tomb1)
        })
        .unwrap();
    assert_eq!(
        start_run(
            &engine,
            StartReq {
                spec_path: Some("docs/milestones/AC-010-dep.md".to_owned()),
                workflow: Some(bound_p.clone()),
                in_place: true,
                ..StartReq::default()
            }
        )
        .unwrap_err()
        .code,
        ErrorCode::GateVerificationFailed
    );

    let mut og2 = build_rich_graph(other_tmp.path(), "run-other-002", IsolationMode::InPlace);
    og2.run.run_name = RunName::new("other-completed").unwrap();
    let mut tomb2 = sample_tombstone(
        "run-other-002",
        "other-completed",
        Some("AC-001"),
        TerminalStatus::Completed,
        Some("docs/milestones/archive/AC-001.md"),
    );
    tomb2.closed_at = "2026-11-17T10:20:00.000Z".to_owned();
    fs::create_dir_all(other_tmp.path().join("docs/milestones/archive")).unwrap();
    fs::write(other_tmp.path().join("docs/milestones/archive/AC-001.md"), "---\nid: AC-001\ntitle: Producer Completed\nstatus: completed\n---\n### task: t1\n```yaml\ntask_ref: t1\ntarget: Producer task\nscope: [src/]\nstatus: completed\n```\n").unwrap();
    other_backend
        .exec_tx(|tx| {
            tx.insert_run_graph(&og2)?;
            tx.archive_and_prune_run(&empty_preconditions(1), &tomb2)
        })
        .unwrap();

    assert_eq!(
        start_run(
            &engine,
            StartReq {
                spec_path: Some("docs/milestones/AC-010-bad-task.md".to_owned()),
                workflow: Some(bound_p.clone()),
                in_place: true,
                ..StartReq::default()
            }
        )
        .unwrap_err()
        .code,
        ErrorCode::GateVerificationFailed
    );
    assert!(start_run(
        &engine,
        StartReq {
            spec_path: Some("docs/milestones/AC-010-dep.md".to_owned()),
            workflow: Some(bound_p),
            in_place: true,
            ..StartReq::default()
        }
    )
    .is_ok());
}

#[test]
fn seam_claim_context_hydrates_blueprint_slice_and_live_subtasks() {
    let tmp = make_temp_dir("claim-context");
    let cfg = base_config(tmp.path());
    let (_, provider) = build_provider_with_mock(&cfg.modules);
    let harness = RunHarness::in_memory().unwrap();
    let run = "run-context-001";
    let mut graph = build_rich_graph(tmp.path(), run, IsolationMode::Worktree);
    fs::write(
        tmp.path().join(graph.run.spec_path.as_ref().unwrap()),
        "---\nid: AC-001\ntitle: Sample\nstatus: active\n---\n### task: t1\n```yaml\ntask_ref: t1\nscope: [crates/a/**]\nsubtasks:\n  - subtask_ref: s1\n    title: Stale checklist title\n```\n### task: t2\n```yaml\ntask_ref: t2\nscope: [crates/b/**]\nsubtasks:\n  - subtask_ref: s2\n    title: YAML fallback\n```\n",
    )
    .unwrap();

    let root = graph
        .nodes
        .iter()
        .find(|n| n.node_id.as_str() == "root:handoff")
        .unwrap()
        .clone();
    for node in &mut graph.nodes {
        node.seq_order += 3;
    }
    for (seq, gate, proof) in [
        (
            0,
            "synthesize",
            json!({"tasks": {"t1": {"max_net_loc": 160, "canonical_owners": ["crates/a"]}}}),
        ),
        (1, "review", json!({"decision": "pass"})),
        (2, "other_review", json!({"tasks": []})),
    ] {
        let mut node = root.clone();
        node.node_id =
            acdd_core::contracts::ids::NodeId::new(format!("root:blueprint_synthesis:{gate}"))
                .unwrap();
        node.gate_id = acdd_core::contracts::ids::NodeGateId::new(gate).unwrap();
        node.status = NodeStatus::Completed;
        node.seq_order = seq;
        node.claim_revision = 1;
        graph.artifacts.push(GateArtifactRecord {
            run_id: graph.run.run_id.clone(),
            node_id: node.node_id.clone(),
            claim_revision: node.claim_revision,
            kind: ArtifactKind::Proof,
            payload_json: proof.to_string(),
            snapshot_commit: None,
            created_at: format!("2026-11-17T10:0{seq}:00.000Z"),
        });
        graph.nodes.push(node);
    }
    harness.seed_run(&graph).unwrap();

    let show = |cfg: &_, node: &str| {
        let query = StateQuery::Show(ShowReq {
            run: Some(run.to_owned()),
            node: Some(node.to_owned()),
            ..Default::default()
        });
        let StateQueryOutput::Show(show) =
            queries::execute_query(cfg, &harness, &provider, query).unwrap()
        else {
            panic!("expected Show output");
        };
        show
    };

    let long_evidence = "🦀\\\"".repeat(440);
    assert_eq!(long_evidence.len(), 2640);
    let set_subtask = |subtask_ref: &str, status, evidence: Option<&str>| {
        harness
            .execute(
                &cfg,
                &provider,
                StateCommand::Subtask(SubtaskReq {
                    run: Some(run.to_owned()),
                    task_ref: TaskRef::new("t1").unwrap(),
                    subtask_ref: SubtaskRef::new(subtask_ref).unwrap(),
                    status,
                    evidence: evidence.map(str::to_owned),
                }),
            )
            .unwrap();
    };
    set_subtask("s1", SubtaskStatus::InProgress, None);
    let baseline_bytes = serde_json::to_vec(&show(&cfg, "t1.build").context_preview.unwrap())
        .unwrap()
        .len();
    let mut tight_cfg = cfg.clone();
    tight_cfg.response_policy.max_output_bytes = baseline_bytes + 300;
    for (config, status, evidence, include_evidence, count) in [
        (&cfg, SubtaskStatus::InProgress, None, true, 1),
        (
            &cfg,
            SubtaskStatus::Completed,
            Some("implementation verified"),
            true,
            1,
        ),
        (
            &cfg,
            SubtaskStatus::Cancelled,
            Some("superseded by another change"),
            true,
            1,
        ),
        (
            &tight_cfg,
            SubtaskStatus::Completed,
            Some(long_evidence.as_str()),
            false,
            1,
        ),
        (
            &tight_cfg,
            SubtaskStatus::Completed,
            Some("implementation verified"),
            true,
            30,
        ),
    ] {
        set_subtask("s1", status, evidence);
        for index in 1..count {
            let status = if index == count - 1 {
                SubtaskStatus::InProgress
            } else {
                SubtaskStatus::Pending
            };
            set_subtask(&format!("check-{index:02}"), status, None);
        }
        let shown = show(config, "t1.build");
        assert_eq!(shown.subtasks.len(), count);
        assert_eq!(shown.subtasks[0].evidence.as_deref(), evidence);
        let context = shown.context_preview.unwrap();
        assert!(
            serde_json::to_vec(&context).unwrap().len() <= config.response_policy.max_output_bytes
        );
        assert_eq!(context["pre_task_slice"]["max_net_loc"], 160);
        assert_eq!(
            context["pre_task_slice"]["canonical_owners"],
            json!(["crates/a"])
        );
        let subtasks = context["contract"]["subtasks"].as_array().unwrap();
        if count > 1 {
            assert_eq!(subtasks[0]["subtask_ref"], "check-29");
            assert_eq!(subtasks[0]["status"], "in_progress");
            assert!(subtasks.len() < count);
            assert_eq!(
                context["contract"]["subtasks_omitted"],
                count - subtasks.len()
            );
            continue;
        }
        assert_eq!(subtasks.len(), 1);
        assert_eq!(subtasks[0]["subtask_ref"], "s1");
        assert_eq!(subtasks[0]["title"], "Implement seam");
        assert_eq!(subtasks[0]["status"], json!(status));
        assert_eq!(
            subtasks[0]["evidence"],
            json!(evidence.filter(|_| include_evidence))
        );
    }

    let fallback = show(&cfg, "t2.build").context_preview.unwrap();
    assert_eq!(fallback["contract"]["subtasks"][0]["subtask_ref"], "s2");
    assert_eq!(fallback["contract"]["subtasks"][0]["status"], "pending");
}

#[test]
fn seam_multi_path_draft_prefixless_and_whole_spec_deps() {
    let tmp = make_temp_dir("multi-path-whole-spec");
    let root = tmp.path();
    fs::create_dir_all(root.join("docs/milestones")).unwrap();
    fs::create_dir_all(root.join("extensions/ext-a/docs/milestones")).unwrap();
    fs::create_dir_all(root.join("docs/plans")).unwrap();
    fs::write(
        root.join("acdd.yaml"),
        "roots: [.]\nmodules:\n  code: false\n  docs: false\nspecs:\n  milestones:\n    paths:\n      - docs/milestones\n      - extensions/*/docs/milestones\n    prefixes: [AC]\n    digits: 3\n  plans:\n    path: docs/plans\n    prefixes: []\n    digits: 3\n",
    )
    .unwrap();

    let mut cfg = base_config(root);
    cfg.spec_collections = acdd_core::config::load_adapter(root, None).unwrap().specs;
    let (_, provider) = build_provider_with_mock(&cfg.modules);
    let engine = StateEngine::open(cfg.clone(), provider.clone()).unwrap();

    // 1. Prefixless draft creates docs/plans/my-slug.md with id: my-slug and rejects collision.
    let draft_plan = match engine
        .execute(StateCommand::Draft(DraftReq {
            spec: "plans".to_owned(),
            slug: "my-slug".to_owned(),
            title: Some("My Plan".to_owned()),
            prefix: None,
            workflow: None,
        }))
        .unwrap()
    {
        StateCommandOutput::Draft(d) => d,
        other => panic!("unexpected Draft output: {other:?}"),
    };
    assert_eq!(draft_plan.spec_id.as_str(), "my-slug");
    assert_eq!(draft_plan.spec_path, "docs/plans/my-slug.md");
    assert!(engine
        .execute(StateCommand::Draft(DraftReq {
            spec: "plans".to_owned(),
            slug: "my-slug".to_owned(),
            title: None,
            prefix: None,
            workflow: None,
        }))
        .is_err());

    // 2. Multi-path draft scans extensions/*/docs/milestones for max_num.
    fs::write(
        root.join("extensions/ext-a/docs/milestones/AC-004-ext.md"),
        "---\nid: AC-004\ntitle: Ext\nstatus: planned\n---\n### task: T1\n```yaml\ntask_ref: T1\nscope: [src/**]\nacceptance_criteria: [ok]\n```\n",
    )
    .unwrap();
    let draft_ms = match engine
        .execute(StateCommand::Draft(DraftReq {
            spec: "milestones".to_owned(),
            slug: "next".to_owned(),
            title: None,
            prefix: None,
            workflow: None,
        }))
        .unwrap()
    {
        StateCommandOutput::Draft(d) => d,
        other => panic!("unexpected Draft output: {other:?}"),
    };
    assert_eq!(draft_ms.spec_id.as_str(), "AC-005");
    assert_eq!(draft_ms.spec_path, "docs/milestones/AC-005-next.md");

    // 3. Task-to-whole-spec dependency validation, cycle detection, and runtime satisfaction.
    fs::write(
        root.join("docs/milestones/AC-005-next.md"),
        "---\nid: AC-005\ntitle: Next\nstatus: planned\n---\n### task: T1\n```yaml\ntask_ref: T1\ndepends_on: [my-slug]\nscope: [src/**]\nacceptance_criteria: [ok]\n```\n",
    )
    .unwrap();
    let report =
        acdd_state::validate::validate_workspace(root, None, Some("base"), &provider).unwrap();
    assert!(
        report.valid,
        "expected valid workspace, got: {:?}",
        report.diagnostics
    );

    // Cross-spec cycle via task-to-whole-spec dep must be rejected.
    fs::write(
        root.join("docs/plans/my-slug.md"),
        "---\nid: my-slug\ntitle: My Plan\nstatus: planned\n---\n### task: T1\n```yaml\ntask_ref: T1\ndepends_on: [AC-005]\nscope: [src/**]\nacceptance_criteria: [ok]\n```\n",
    )
    .unwrap();
    let cycle_report =
        acdd_state::validate::validate_workspace(root, None, Some("base"), &provider).unwrap();
    assert!(!cycle_report.valid, "expected cross-spec cycle failure");

    // Restore acyclic my-slug and start AC-005: T1 must be blocked until my-slug completes.
    fs::write(
        root.join("docs/plans/my-slug.md"),
        "---\nid: my-slug\ntitle: My Plan\nstatus: planned\n---\n### task: T1\n```yaml\ntask_ref: T1\nscope: [src/**]\nacceptance_criteria: [ok]\n```\n",
    )
    .unwrap();
    let p = write_profile(
        root,
        "p.yaml",
        "version: 2\ninherit: base\nagents:\n  builder:\n    mode: subagent\ngates:\n  - id: tasks\n    swarm:\n      over: spec.tasks\n      gates:\n        - id: build\n          agent: builder\n          proof: none\n",
    );
    let ac5_run = match engine
        .execute(StateCommand::Start(StartReq {
            spec_path: Some("docs/milestones/AC-005-next.md".to_owned()),
            run_name: Some(RunName::new("ac5").unwrap()),
            workflow: Some(p),
            in_place: true,
            ..Default::default()
        }))
        .unwrap()
    {
        StateCommandOutput::Start(s) => s.run.run_id,
        other => panic!("unexpected Start output: {other:?}"),
    };
    let next_before = match query_with(
        &cfg,
        &provider,
        StateQuery::Next(NextReq {
            run: Some(ac5_run.as_str().to_owned()),
            limit: None,
        }),
    )
    .unwrap()
    {
        StateQueryOutput::Next(n) => n.ready_cursors,
        other => panic!("unexpected Next output: {other:?}"),
    };
    assert!(!next_before.contains(&"T1.build".to_owned()));

    // Complete my-slug via tombstone, then AC-005 T1 becomes ready.
    let mut plan_graph = build_rich_graph(root, "run-my-slug", IsolationMode::InPlace);
    plan_graph.run.worktree = None;
    let plan_tomb = sample_tombstone(
        "run-my-slug",
        "my-slug",
        Some("my-slug"),
        TerminalStatus::Completed,
        None,
    );
    backend_for(&cfg)
        .exec_tx(|tx| {
            tx.insert_run_graph(&plan_graph)?;
            tx.archive_and_prune_run(&empty_preconditions(1), &plan_tomb)
        })
        .unwrap();
    let next_after = match query_with(
        &cfg,
        &provider,
        StateQuery::Next(NextReq {
            run: Some(ac5_run.as_str().to_owned()),
            limit: None,
        }),
    )
    .unwrap()
    {
        StateQueryOutput::Next(n) => n.ready_cursors,
        other => panic!("unexpected Next output: {other:?}"),
    };
    assert!(
        next_after.iter().any(|c| c == "T1" || c == "T1.build"),
        "got {next_after:?}"
    );

    // 4. Committed archive under glob collection (`extensions/*/docs/milestones`) in a git repo + linked-workspace cycle.
    let git_tmp = make_temp_dir("glob-git-archive");
    let git_root = git_tmp.path();
    let _ = init_git_repo(git_root, "main");
    let linked_tmp = make_temp_dir("linked-cycle");
    let linked_root = linked_tmp.path();
    fs::create_dir_all(git_root.join("extensions/pkg/docs/milestones/archive")).unwrap();
    fs::create_dir_all(git_root.join("docs/milestones/team")).unwrap();
    fs::write(
        git_root.join("acdd.yaml"),
        format!(
            "roots: [.]\nmodules:\n  code: false\n  docs: false\nspecs:\n  milestones:\n    paths:\n      - docs/milestones\n      - extensions/*/docs/milestones\n    prefixes: [AC]\n    digits: 3\nlinked_workspaces:\n  - name: other\n    path: {}\n",
            linked_root.display()
        ),
    )
    .unwrap();
    fs::write(
        git_root.join("extensions/pkg/docs/milestones/archive/AC-010-done.md"),
        "---\nid: AC-010\ntitle: Done\nstatus: completed\n---\n### task: T1\n```yaml\ntask_ref: T1\nscope: [src/**]\nstatus: completed\nacceptance_criteria: [ok]\n```\n",
    )
    .unwrap();
    fs::write(
        git_root.join("docs/milestones/team/AC-011-nested.md"),
        "---\nid: AC-011\ntitle: Nested\nstatus: planned\n---\n### task: T1\n```yaml\ntask_ref: T1\ndepends_on: [AC-010]\nscope: [src/**]\nacceptance_criteria: [ok]\n```\n",
    )
    .unwrap();
    git_ok(git_root, &["add", "-A"]);
    git_ok(git_root, &["commit", "-m", "commit glob archive"]);
    let git_report =
        acdd_state::validate::validate_workspace(git_root, None, Some("base"), &provider).unwrap();
    assert!(
        git_report.valid,
        "expected valid glob archive dep, got: {:?}",
        git_report.diagnostics
    );

    // Linked-workspace cross-spec cycle (`AC-011 -> other/B-001 -> back/AC-011`) must be rejected.
    fs::create_dir_all(linked_root.join("docs/milestones")).unwrap();
    fs::write(
        linked_root.join("acdd.yaml"),
        format!(
            "roots: [.]\nmodules:\n  code: false\n  docs: false\nspecs:\n  milestones:\n    path: docs/milestones\n    prefixes: [B]\n    digits: 3\nlinked_workspaces:\n  - name: back\n    path: {}\n",
            git_root.display()
        ),
    )
    .unwrap();
    fs::write(
        linked_root.join("docs/milestones/B-001-mid.md"),
        "---\nid: B-001\ntitle: Mid\nstatus: planned\n---\n### task: T1\n```yaml\ntask_ref: T1\ndepends_on: [back/AC-011]\nscope: [src/**]\nacceptance_criteria: [ok]\n```\n",
    )
    .unwrap();
    fs::write(
        git_root.join("docs/milestones/team/AC-011-nested.md"),
        "---\nid: AC-011\ntitle: Nested\nstatus: planned\n---\n### task: T1\n```yaml\ntask_ref: T1\ndepends_on: [other/B-001]\nscope: [src/**]\nacceptance_criteria: [ok]\n```\n",
    )
    .unwrap();
    let lw_cycle_report =
        acdd_state::validate::validate_workspace(git_root, None, Some("base"), &provider).unwrap();
    assert!(
        !lw_cycle_report.valid,
        "expected linked-workspace cross-spec cycle failure"
    );

    // 5. `extensions/**/docs/milestones` archives `extensions/pkg/docs/milestones/team/target.md` -> `extensions/pkg/docs/milestones/archive/target.md`
    //    and satisfies `resolve_dep_target` across both Git and non-Git workspaces.
    let nongit_tmp = make_temp_dir("deep-glob-nongit");
    let nongit_root = nongit_tmp.path();
    fs::create_dir_all(nongit_root.join("extensions/pkg/docs/milestones/archive")).unwrap();
    fs::create_dir_all(nongit_root.join("docs/milestones")).unwrap();
    fs::write(
        nongit_root.join("acdd.yaml"),
        "roots: [.]\nmodules:\n  code: false\n  docs: false\nspecs:\n  milestones:\n    paths:\n      - docs/milestones\n      - extensions/**/docs/milestones\n    prefixes: [AC]\n    digits: 3\n",
    )
    .unwrap();
    let deep_cols = acdd_core::config::load_adapter(nongit_root, None)
        .unwrap()
        .specs;
    assert_eq!(
        deep_cols["milestones"]
            .matched_concrete_root("extensions/pkg/docs/milestones/team/target.md")
            .as_deref(),
        Some("extensions/pkg/docs/milestones")
    );
    fs::write(
        nongit_root.join("extensions/pkg/docs/milestones/archive/target.md"),
        "---\nid: AC-020\ntitle: Deep Archived\nstatus: completed\n---\n### task: T1\n```yaml\ntask_ref: T1\nscope: [src/**]\nstatus: completed\nacceptance_criteria: [ok]\n```\n",
    )
    .unwrap();
    fs::write(
        nongit_root.join("docs/milestones/AC-021-consumer.md"),
        "---\nid: AC-021\ntitle: Consumer\nstatus: planned\n---\n### task: T1\n```yaml\ntask_ref: T1\ndepends_on: [AC-020]\nscope: [src/**]\nacceptance_criteria: [ok]\n```\n",
    )
    .unwrap();
    let nongit_report =
        acdd_state::validate::validate_workspace(nongit_root, None, Some("base"), &provider)
            .unwrap();
    assert!(
        nongit_report.valid,
        "expected valid non-git deep glob archive dep, got: {:?}",
        nongit_report.diagnostics
    );

    // Reject `extensions/pkg/docs/milestones/team/archive/` in both non-Git and Git modes under `extensions/**/docs/milestones`.
    fs::create_dir_all(nongit_root.join("extensions/pkg/docs/milestones/team/archive")).unwrap();
    fs::write(
        nongit_root.join("extensions/pkg/docs/milestones/team/archive/AC-022-sub.md"),
        "---\nid: AC-022\ntitle: Sub\nstatus: completed\n---\n### task: T1\n```yaml\ntask_ref: T1\nscope: [src/**]\nstatus: completed\nacceptance_criteria: [ok]\n```\n",
    )
    .unwrap();
    fs::write(
        nongit_root.join("docs/milestones/AC-021-consumer.md"),
        "---\nid: AC-021\ntitle: Consumer\nstatus: planned\n---\n### task: T1\n```yaml\ntask_ref: T1\ndepends_on: [AC-022]\nscope: [src/**]\nacceptance_criteria: [ok]\n```\n",
    )
    .unwrap();
    let nongit_sub_report =
        acdd_state::validate::validate_workspace(nongit_root, None, Some("base"), &provider)
            .unwrap();
    assert!(
        !nongit_sub_report.valid,
        "non-git mode must reject team/archive/ under extensions/**/docs/milestones"
    );

    let _ = init_git_repo(nongit_root, "main");
    git_ok(nongit_root, &["add", "-A"]);
    git_ok(nongit_root, &["commit", "-m", "deep glob archive parity"]);
    let git_sub_report =
        acdd_state::validate::validate_workspace(nongit_root, None, Some("base"), &provider)
            .unwrap();
    assert!(
        !git_sub_report.valid,
        "git mode must also reject team/archive/ under extensions/**/docs/milestones"
    );

    // 6. Parity matrix: `docs/milestones/**` rejects `team/archive/` and literal `docs/milestones` rejects `archive/team/` in both non-Git and Git modes.
    for (pat, bad_archive_rel, target_id) in [
        (
            "docs/milestones/**",
            "docs/milestones/team/archive/AC-030.md",
            "AC-030",
        ),
        (
            "docs/milestones",
            "docs/milestones/archive/team/AC-031.md",
            "AC-031",
        ),
    ] {
        let p_tmp = make_temp_dir("archive-parity");
        let p_root = p_tmp.path();
        fs::create_dir_all(p_root.join("docs/milestones")).unwrap();
        let bad_abs = p_root.join(bad_archive_rel);
        fs::create_dir_all(bad_abs.parent().unwrap()).unwrap();
        fs::write(
            &bad_abs,
            format!("---\nid: {target_id}\ntitle: Bad\nstatus: completed\n---\n### task: T1\n```yaml\ntask_ref: T1\nscope: [src/**]\nstatus: completed\nacceptance_criteria: [ok]\n```\n"),
        )
        .unwrap();
        fs::write(
            p_root.join("acdd.yaml"),
            format!("roots: [.]\nmodules:\n  code: false\n  docs: false\nspecs:\n  milestones:\n    path: {pat}\n    prefixes: [AC]\n    digits: 3\n"),
        )
        .unwrap();
        fs::write(
            p_root.join("docs/milestones/AC-032-consumer.md"),
            format!("---\nid: AC-032\ntitle: Consumer\nstatus: planned\n---\n### task: T1\n```yaml\ntask_ref: T1\ndepends_on: [{target_id}]\nscope: [src/**]\nacceptance_criteria: [ok]\n```\n"),
        )
        .unwrap();
        assert!(
            !acdd_state::validate::validate_workspace(p_root, None, Some("base"), &provider)
                .unwrap()
                .valid,
            "non-git mode must reject {bad_archive_rel} under {pat}"
        );
        let _ = init_git_repo(p_root, "main");
        git_ok(p_root, &["add", "-A"]);
        git_ok(p_root, &["commit", "-m", "parity"]);
        assert!(
            !acdd_state::validate::validate_workspace(p_root, None, Some("base"), &provider)
                .unwrap()
                .valid,
            "git mode must reject {bad_archive_rel} under {pat}"
        );
    }
}
