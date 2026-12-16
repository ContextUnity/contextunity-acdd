use super::*;

struct RestoreCwd(Option<std::path::PathBuf>);
impl Drop for RestoreCwd {
    #[expect(clippy::let_underscore_must_use, reason = "Drop cannot propagate")]
    fn drop(&mut self) {
        if let Some(dir) = self.0.take() {
            let _ = std::env::set_current_dir(dir);
        }
    }
}

#[test]
fn seam_start_and_sync_owned_worktree_checkout_matrix() {
    use std::path::PathBuf;

    let tmp = make_temp_dir("source-checkout");
    let primary = tmp.path().join("primary");
    init_git_repo(&primary, "primary");
    let primary = primary.canonicalize().unwrap();
    let linked = primary.join(".worktrees/linked");
    git_ok(
        &primary,
        &["worktree", "add", "-b", "linked", linked.to_str().unwrap()],
    );
    let spec = "work/AC-001.md";
    let dependent = "work/AC-003.md";
    for (path, body) in [
        (
            spec,
            "---\nid: AC-001\ntitle: Linked checkout\nstatus: active\n---\n### task: build\n```yaml\ntask_ref: build\ntarget: build\nscope: [src/]\n```\n",
        ),
        (".acdd/workflows/default.yaml", "version: 2\ninherit: shared\n"),
        (
            dependent,
            "---\nid: AC-003\ntitle: Linked dependency\nstatus: active\ndepends_on: [AC-002]\n---\n### task: build\n```yaml\ntask_ref: build\ntarget: build\nscope: [src/]\n```\n",
        ),
        (
            "work/AC-010.md",
            "---\nid: AC-010\ntitle: Taskless lineage\nstatus: active\n---\n",
        ),
        (
            "work/archive/AC-002.md",
            "---\nid: AC-002\ntitle: Linked archive\nstatus: completed\n---\n",
        ),
        (
            "workflows/shared.yaml",
            "version: 2\ninherit: none\nsave: none\ngates:\n  - id: tasks\n    swarm:\n      over: spec.tasks\n      gates:\n        - id: build\n          save: commit\n  - id: handoff\n",
        ),
        (
            "acdd.yaml",
            "state_db: .acdd/foreign.sqlite\nworkflows_dirs: [workflows]\nspecs:\n  custom: {path: work}\nlinked_workspaces:\n  - name: configured\n    path: .\n",
        ),
        (
            "work/AC-004.md",
            "---\nid: AC-004\ntitle: Alias dependency\nstatus: active\n---\n### task: consume\n```yaml\ntask_ref: consume\ntarget: consume\nscope: [src/]\ndepends_on: [\"alias/producer-case:build\"]\n```\n",
        ),
        (
            "work/AC-005.md",
            "---\nid: AC-005\ntitle: Relative alias\nstatus: active\nrepositories:\n  - name: alias\n    path: ../linked\n---\n### task: consume\n```yaml\ntask_ref: consume\ntarget: consume\nscope: [src/]\ndepends_on: [\"alias/producer-case:build\"]\n```\n",
        ),
        (
            "work/archive/AC-006.md",
            "---\nid: AC-006\ntitle: Archived task\nstatus: completed\n---\n### task: build\n```yaml\ntask_ref: build\ntarget: build\nscope: [src/]\nstatus: completed\n```\n",
        ),
        (
            "work/archive/AC-PRODUCER.md",
            "---\nid: AC-PRODUCER\ntitle: Archived producer\nstatus: completed\n---\n### task: build\n```yaml\ntask_ref: build\ntarget: build\nscope: [src/]\nstatus: completed\n```\n",
        ),
        (
            "work/AC-007.md",
            "---\nid: AC-007\ntitle: Archive dependency\nstatus: active\n---\n### task: consume\n```yaml\ntask_ref: consume\ntarget: consume\nscope: [src/]\ndepends_on: [\"AC-006:build\"]\n```\n",
        ),
        (
            "work/AC-008.md",
            "---\nid: AC-008\ntitle: Rebind task\nstatus: active\n---\n### task: build\n```yaml\ntask_ref: build\ntarget: build\nscope: [src/]\n```\n",
        ),
        (
            "work/AC-009.md",
            "---\nid: AC-009\ntitle: Configured alias\nstatus: active\n---\n### task: consume\n```yaml\ntask_ref: consume\ntarget: consume\nscope: [src/]\ndepends_on: [\"configured/AC-006:build\"]\n```\n",
        ),
    ] {
        let path = linked.join(path);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, body).unwrap();
    }
    git_ok(&linked, &["add", "work/archive", "workflows"]);
    git_ok(&linked, &["commit", "-m", "linked inputs"]);
    let head = git_ok(&linked, &["rev-parse", "HEAD"]);
    fs::create_dir_all(primary.join("work")).unwrap();
    fs::write(
        primary.join("work/AC-006.md"),
        "---\nid: AC-006\ntitle: Active substitute\nstatus: active\n---\n### task: build\n```yaml\ntask_ref: build\ntarget: build\nscope: [src/]\n```\n",
    )
    .unwrap();
    fs::create_dir_all(primary.join("workflows")).unwrap();
    fs::write(
        primary.join("workflows/new-parent.yaml"),
        "version: 2\ninherit: none\nprotected_paths: [src/]\n",
    )
    .unwrap();
    git_ok(
        &primary,
        &["add", "workflows/new-parent.yaml", "work/AC-006.md"],
    );
    git_ok(&primary, &["commit", "-m", "primary profile"]);
    assert!(!primary.join(spec).exists());
    assert!(!primary.join(".acdd/workflows/default.yaml").exists());

    let foreign = tmp.path().join("foreign");
    init_git_repo(&foreign, "foreign");
    let alias = primary.join("alias");
    std::os::unix::fs::symlink(&foreign, &alias).unwrap();
    let owned_alias = primary.join("owned-alias");
    std::os::unix::fs::symlink(&linked, &owned_alias).unwrap();
    let mut cfg = base_config(&primary);
    cfg.linked_workspaces
        .insert("alias".to_owned(), linked.clone());
    let (_, provider) = build_provider_with_mock(&cfg.modules);
    let shared = StateEngine::open(cfg.clone(), provider.clone()).unwrap();
    let mut producer = build_rich_graph(&primary, "producer-id", IsolationMode::InPlace);
    producer.run.worktree = Some(linked.display().to_string());
    producer.run.run_name = RunName::new("producer-case").unwrap();
    producer.run.spec_id = Some("AC-PRODUCER".to_owned());
    let mut completed = producer
        .nodes
        .iter()
        .find(|node| node.node_id == "task:t1")
        .unwrap()
        .clone();
    completed.node_id = "task:build".into();
    completed.task_ref = Some(TaskRef::new("build").unwrap());
    completed.status = NodeStatus::Completed;
    producer.nodes.push(completed);
    let producer_tomb = sample_tombstone(
        "producer-id",
        "producer-case",
        Some("AC-PRODUCER"),
        TerminalStatus::Completed,
        Some("work/archive/AC-PRODUCER.md"),
    );
    let shared_backend = backend_for(&cfg);
    shared_backend
        .exec_tx(|tx| {
            tx.insert_run_graph(&producer)?;
            tx.archive_and_prune_run(&empty_preconditions(1), &producer_tomb)
        })
        .unwrap();
    let mut started_run = None;
    let created = primary.join(".worktrees/custom-destination");
    let managed = primary.join(".worktrees/managed");
    let cases = [
        ("caller", linked.clone(), None, Some(&linked)),
        (
            "create",
            linked.clone(),
            Some(created.clone()),
            Some(&created),
        ),
        ("managed", linked.clone(), None, Some(&managed)),
        (
            "alias-case",
            linked.clone(),
            None,
            Some(&primary.join(".worktrees/alias-case")),
        ),
        ("relative", linked.clone(), None, Some(&linked)),
        ("relative-cwd", linked.clone(), None, Some(&linked)),
        ("archive-task", linked.clone(), None, Some(&linked)),
        (
            "configured",
            primary.clone(),
            Some(PathBuf::from(".worktrees/linked")),
            Some(&linked),
        ),
        ("archive-base", linked.clone(), None, None),
        (
            "rebind-worktree",
            linked.clone(),
            None,
            Some(&primary.join(".worktrees/rebind-worktree")),
        ),
        (
            "lineage",
            linked.clone(),
            None,
            Some(&primary.join(".worktrees/lineage")),
        ),
        ("base-missing", linked.clone(), None, None),
        ("dependencies", linked.clone(), None, Some(&linked)),
        (
            "explicit",
            primary.clone(),
            Some(PathBuf::from(".worktrees/linked")),
            Some(&linked),
        ),
        (
            "unowned",
            primary.clone(),
            Some(tmp.path().to_path_buf()),
            None,
        ),
        ("foreign", primary.clone(), Some(foreign), None),
        (
            "subdirectory",
            primary.clone(),
            Some(linked.join("src")),
            None,
        ),
        (
            "escape",
            primary.clone(),
            Some(PathBuf::from("alias")),
            None,
        ),
        (
            "owned-symlink",
            primary.clone(),
            Some(owned_alias.clone()),
            None,
        ),
        (
            "trailing-dot",
            primary.clone(),
            Some(owned_alias.join(".")),
            None,
        ),
    ];
    for case in cases {
        let (name, worktree, explicit, expected) = case;
        let mut caller = cfg.clone();
        caller.worktree = worktree;
        if name == "relative" || name == "relative-cwd" {
            caller.linked_workspaces.remove("alias");
            fs::write(
                linked.join("acdd.yaml"),
                "state_db: .acdd/foreign.sqlite\nworkflows_dirs: [workflows]\nspecs:\n  custom: {path: work}\n",
            )
            .unwrap();
        }
        if name == "rebind-worktree" {
            fs::write(
                linked.join("workflows/shared.yaml"),
                "version: 2\ninherit: none\nsave: none\ngit:\n  isolation: in_place\ngates:\n  - id: tasks\n    swarm:\n      over: spec.tasks\n      gates:\n        - id: build\n          save: commit\n  - id: handoff\n",
            )
            .unwrap();
        }
        if name == "lineage" {
            fs::write(
                linked.join(".acdd/workflows/default.yaml"),
                "version: 2\ninherit: new-parent\n",
            )
            .unwrap();
            fs::write(
                linked.join("workflows/new-parent.yaml"),
                "version: 2\ninherit: none\nsave: none\ngates:\n  - id: handoff\n",
            )
            .unwrap();
        }
        let case_spec = match name {
            "dependencies" | "base-missing" => dependent,
            "alias-case" => "work/AC-004.md",
            "relative" | "relative-cwd" => "work/AC-005.md",
            "archive-task" | "archive-base" => "work/AC-007.md",
            "configured" => "work/AC-009.md",
            "rebind-worktree" => "work/AC-008.md",
            "lineage" => "work/AC-010.md",
            _ => spec,
        };
        let start = |engine: &StateEngine, worktree_path| {
            start_run(
                engine,
                StartReq {
                    spec_path: Some(case_spec.to_owned()),
                    run_name: Some(RunName::new(name).unwrap()),
                    worktree_path,
                    worktree: matches!(
                        name,
                        "managed"
                            | "alias-case"
                            | "lineage"
                            | "base-missing"
                            | "archive-base"
                            | "rebind-worktree"
                    ),
                    target_base: matches!(name, "base-missing" | "lineage" | "archive-base")
                        .then(|| "primary".to_owned()),
                    ..StartReq::default()
                },
            )
        };
        let sync = |run: &RunId| {
            StateCommand::Sync(SyncReq {
                run: Some(run.to_string()),
                rebind_workflow: true,
                rebind_base: false,
            })
        };

        if let Some(expected) = expected {
            let mut restore_cwd = RestoreCwd(None);
            if name == "relative-cwd" {
                restore_cwd.0 = Some(std::env::current_dir().unwrap());
                std::env::set_current_dir(&linked).unwrap();
            }
            let engine = StateEngine::open(caller, provider.clone()).unwrap();
            let started = start(&engine, explicit.clone());
            if name == "relative-cwd" {
                std::env::set_current_dir(&primary).unwrap();
            }
            let started = started.expect(name);
            let ready_nodes = started.ready_nodes.clone();
            let run = started.run;
            assert_eq!(run.collection.as_deref(), Some("custom"));
            assert_eq!(run.profile_id, ".acdd/workflows/default.yaml");
            assert_eq!(
                run.target_base.as_deref(),
                Some(if name == "lineage" {
                    "primary"
                } else {
                    "linked"
                })
            );
            assert_eq!(run.target_base_commit.as_ref().unwrap().as_str(), head);
            assert_eq!(run.worktree.as_deref(), expected.to_str());
            assert!(matches!(shared.execute(sync(&run.run_id)).unwrap(),
                StateCommandOutput::Sync(output) if output.rebound_workflow));
            if name == "explicit" {
                started_run = Some(run.run_id);
            } else if expected == &linked {
                if name == "relative" || name == "relative-cwd" {
                    let graph = shared_backend.load_run_graph(&run.run_id).unwrap().unwrap();
                    assert_eq!(
                        graph.dependencies[0].depends_on_run_id.as_str(),
                        "producer-id"
                    );
                    assert!(graph.dependencies[0].satisfied, "{name}");
                    fs::write(
                        linked.join("acdd.yaml"),
                        "state_db: .acdd/foreign.sqlite\nworkflows_dirs: [workflows]\nspecs:\n  custom: {path: work}\nlinked_workspaces:\n  - name: configured\n    path: .\n",
                    )
                    .unwrap();
                }
                if name == "configured" {
                    let graph = shared_backend.load_run_graph(&run.run_id).unwrap().unwrap();
                    assert_eq!(graph.dependencies[0].depends_on_ref.as_str(), "build");
                    assert!(graph.dependencies[0].satisfied, "{name}");
                }
                clear_run(&shared, run.run_id.as_str());
            } else {
                if name == "rebind-worktree" {
                    assert_eq!(run.isolation, IsolationMode::Worktree);
                    let node = ready_nodes
                        .iter()
                        .find(|cursor| cursor.as_str().ends_with(".build"))
                        .expect("ready task gate")
                        .clone();
                    let claimed = shared
                        .execute(StateCommand::Claim(ClaimReq {
                            run: Some(run.run_id.to_string()),
                            node: Some(node),
                            worker_id: WorkerId::new("worker-rebind").unwrap(),
                            session_fingerprint: None,
                            force: false,
                            steal_remote: false,
                            worktree: None,
                            detail: acdd_core::response::Detail::Compact,
                        }))
                        .expect(name);
                    let StateCommandOutput::Claim(claim) = claimed else {
                        panic!("expected claim");
                    };
                    let task_wt = primary.join(".worktrees").join(format!("{name}-build"));
                    assert_eq!(claim.worktree, task_wt.to_str().unwrap());
                    assert!(task_wt.is_dir(), "{name}");
                    fs::write(
                        linked.join("workflows/shared.yaml"),
                        "version: 2\ninherit: none\nsave: none\ngates:\n  - id: tasks\n    swarm:\n      over: spec.tasks\n      gates:\n        - id: build\n  - id: handoff\n",
                    )
                    .unwrap();
                } else if name == "alias-case" {
                    let graph = shared_backend.load_run_graph(&run.run_id).unwrap().unwrap();
                    assert_eq!(
                        graph.dependencies[0].depends_on_run_id.as_str(),
                        "producer-id"
                    );
                    assert!(graph.dependencies[0].satisfied);
                } else {
                    assert_eq!(
                        fs::read(expected.join(case_spec)).unwrap(),
                        fs::read(linked.join(case_spec)).unwrap()
                    );
                }
                let profile = ".acdd/workflows/default.yaml";
                assert_eq!(
                    fs::read(expected.join(profile)).unwrap(),
                    fs::read(linked.join(profile)).unwrap()
                );
            }
            if name == "lineage" {
                assert_eq!(
                    fs::read(expected.join("workflows/new-parent.yaml")).unwrap(),
                    fs::read(linked.join("workflows/new-parent.yaml")).unwrap()
                );
                fs::write(
                    linked.join(".acdd/workflows/default.yaml"),
                    "version: 2\ninherit: shared\n",
                )
                .unwrap();
            }
        } else if name == "base-missing" || name == "archive-base" {
            let engine = StateEngine::open(caller, provider.clone()).unwrap();
            assert!(start(&engine, None).is_err(), "{name}");
            assert!(!primary.join(".worktrees").join(name).exists(), "{name}");
            assert!(
                git_ok(&primary, &["branch", "--list", &format!("run/{name}")]).is_empty(),
                "{name}"
            );
        } else {
            let path = explicit.unwrap();
            assert_eq!(
                start(&shared, Some(path.clone())).unwrap_err().code,
                ErrorCode::ExternalGitDrift,
                "{name}"
            );
            caller.worktree = primary.join(path);
            let engine = StateEngine::open(caller.clone(), provider.clone()).unwrap();
            assert_eq!(
                start(&engine, None).unwrap_err().code,
                ErrorCode::ExternalGitDrift,
                "{name}"
            );
            let run = started_run.as_ref().unwrap();
            assert_eq!(
                engine.execute(sync(run)).unwrap_err().code,
                ErrorCode::ExternalGitDrift,
                "{name}"
            );

            let mut graph = shared_backend.load_run_graph(run).unwrap().unwrap();
            graph.run.run_id = RunId::new(format!("invalid-{name}")).unwrap();
            graph.run.run_name = RunName::new(format!("invalid-{name}")).unwrap();
            graph.run.worktree = Some(caller.worktree.display().to_string());
            graph.nodes.clear();
            shared_backend
                .exec_tx(|tx| tx.insert_run_graph(&graph))
                .unwrap();
            assert_eq!(
                shared.execute(sync(&graph.run.run_id)).unwrap_err().code,
                ErrorCode::ExternalGitDrift,
                "{name}"
            );
            assert_eq!(
                shared_backend
                    .load_run_graph(&graph.run.run_id)
                    .unwrap()
                    .unwrap()
                    .run
                    .generation,
                graph.run.generation
            );
        }
    }
    assert!(primary.join(".acdd/state.sqlite").is_file());
    assert!(!linked.join(".acdd/state.sqlite").exists());
}

#[test]
fn seam_in_memory_lifecycle_subtask_blackboard_extend_scope_reopen_sync_clear() {
    let tmp = make_temp_dir("lifecycle");
    let cfg = base_config(tmp.path());
    let (_, provider) = build_provider_with_mock(&cfg.modules);
    let harness = RunHarness::in_memory().unwrap();
    let mut graph = build_rich_graph(tmp.path(), "run-life-001", IsolationMode::Worktree);

    if let Some(n) = graph
        .nodes
        .iter_mut()
        .find(|n| n.node_id == "task:t2:build")
    {
        n.status = NodeStatus::InProgress;
        n.claim_revision = 1;
        n.worker_id = Some(WorkerId::new("worker-b").unwrap());
    }
    if let Some(n) = graph.nodes.iter_mut().find(|n| n.node_id == "task:t2") {
        n.status = NodeStatus::InProgress;
    }
    graph.claims.push(GateClaimRecord {
        claim_id: None,
        run_id: RunId::new("run-life-001").unwrap(),
        node_id: "task:t2:build".to_owned(),
        claim_revision: 1,
        worker_id: WorkerId::new("worker-b").unwrap(),
        session_fingerprint: Some("host:1:1".to_owned()),
        worktree: tmp.path().display().to_string(),
        span_id: "0123456789abcdef".to_owned(),
        claim_tree: TreeOid::new("fedcba9876543210fedcba9876543210fedcba98").unwrap(),
        claimed_at: "2026-11-17T10:01:00.000Z".to_owned(),
        ended_at: None,
        outcome: ClaimOutcome::Active,
    });
    harness.seed_run(&graph).unwrap();

    assert_eq!(
        harness
            .execute(
                &cfg,
                &provider,
                StateCommand::Subtask(SubtaskReq {
                    run: Some("run-life-001".to_owned()),
                    task_ref: TaskRef::new("t1").unwrap(),
                    subtask_ref: SubtaskRef::new("s1").unwrap(),
                    status: SubtaskStatus::Completed,
                    evidence: Some("   ".to_owned()),
                })
            )
            .unwrap_err()
            .code,
        ErrorCode::WorkflowSchemaInvalid
    );
    assert!(matches!(
        harness
            .execute(
                &cfg,
                &provider,
                StateCommand::Subtask(SubtaskReq {
                    run: Some("run-life-001".to_owned()),
                    task_ref: TaskRef::new("t1").unwrap(),
                    subtask_ref: SubtaskRef::new("s1").unwrap(),
                    status: SubtaskStatus::Completed,
                    evidence: Some("implemented in crates/a/src/lib.rs".to_owned()),
                })
            )
            .unwrap(),
        StateCommandOutput::Subtask(_)
    ));

    let bb_post_out = harness
        .execute(
            &cfg,
            &provider,
            StateCommand::BlackboardPost(BlackboardPostReq {
                run: Some("run-life-001".to_owned()),
                node: Some("t1.build".to_owned()),
                recipient_node: None,
                subtask_ref: None,
                gate: Some("build".to_owned()),
                author: "worker-a".to_owned(),
                topic: BlackboardTopic::Notes,
                payload: "shared note context".to_owned(),
            }),
        )
        .unwrap();
    assert_eq!(
        bb_post_out.into_untagged_json().unwrap()["entry"]["payload"],
        "shared note context"
    );

    for (author, payload, expected_field) in
        [(" ", "non-empty", "author"), ("worker-a", " ", "payload")]
    {
        let err = harness
            .execute(
                &cfg,
                &provider,
                StateCommand::BlackboardPost(BlackboardPostReq {
                    run: Some("run-life-001".to_owned()),
                    node: None,
                    recipient_node: None,
                    subtask_ref: None,
                    gate: None,
                    author: author.to_owned(),
                    topic: BlackboardTopic::Notes,
                    payload: payload.to_owned(),
                }),
            )
            .unwrap_err();
        assert_eq!(err.code, ErrorCode::WorkflowSchemaInvalid);
        assert!(err.message.contains(expected_field));
    }
    let bb_query_out = queries::execute_query(
        &cfg,
        &harness,
        &provider,
        StateQuery::BlackboardRead(BlackboardReadReq {
            run: Some("run-life-001".to_owned()),
            topic: Some(BlackboardTopic::Notes),
            ..BlackboardReadReq::default()
        }),
    )
    .unwrap();
    assert_eq!(
        bb_query_out.clone().into_untagged_json().unwrap()["total"],
        1
    );
    match bb_query_out {
        StateQueryOutput::BlackboardRead(bb) => {
            assert_eq!(bb.items[0].payload, "shared note context")
        }
        other => panic!("unexpected BlackboardRead output: {other:?}"),
    }

    assert_eq!(
        harness
            .execute(
                &cfg,
                &provider,
                StateCommand::ExtendScope(ExtendScopeReq {
                    run: Some("run-life-001".to_owned()),
                    node: "t1".to_owned(),
                    paths: vec!["crates/b/src/main.rs".to_owned()],
                    reason: "needs sibling crate".to_owned(),
                    worker_id: None,
                })
            )
            .unwrap_err()
            .code,
        ErrorCode::TaskScopeConflict
    );
    match harness
        .execute(
            &cfg,
            &provider,
            StateCommand::ExtendScope(ExtendScopeReq {
                run: Some("run-life-001".to_owned()),
                node: "t1".to_owned(),
                paths: vec!["crates/c/**".to_owned()],
                reason: "shared test helper".to_owned(),
                worker_id: None,
            }),
        )
        .unwrap()
    {
        StateCommandOutput::ExtendScope(e) => {
            assert_eq!(e.contract_revision, 2);
            assert!(e.admitted_scope.contains(&"crates/c/**".to_owned()));
        }
        other => panic!("unexpected ExtendScope output: {other:?}"),
    }

    // Spec `owners` confine extend_scope; an unreadable non-ephemeral run spec fails closed.
    let spec_file = tmp.path().join(graph.run.spec_path.as_deref().unwrap());
    let original_spec = fs::read_to_string(&spec_file).unwrap();
    let owned_spec = original_spec.replacen("---\n", "---\nowners: [crates/c]\n", 1);
    for (spec_body, path, expected) in [
        (Some(&owned_spec), "crates/c/extra.rs", None),
        (
            Some(&owned_spec),
            "crates/d/**",
            Some(ErrorCode::OutOfScopeChanges),
        ),
        (
            None,
            "crates/c/other.rs",
            Some(ErrorCode::SpecSchemaInvalid),
        ),
    ] {
        match spec_body {
            Some(body) => fs::write(&spec_file, body).unwrap(),
            None => fs::remove_file(&spec_file).unwrap(),
        }
        let outcome = harness.execute(
            &cfg,
            &provider,
            StateCommand::ExtendScope(ExtendScopeReq {
                run: Some("run-life-001".to_owned()),
                node: "t1".to_owned(),
                paths: vec![path.to_owned()],
                reason: "owners confinement".to_owned(),
                worker_id: None,
            }),
        );
        assert_eq!(outcome.err().map(|e| e.code), expected, "path {path}");
    }
    fs::write(&spec_file, &original_spec).unwrap();

    let snap = harness
        .load_run_graph(&RunId::new("run-life-001").unwrap())
        .unwrap()
        .unwrap();
    harness
        .exec_tx(|tx| {
            let t1_n = snap.nodes.iter().find(|n| n.node_id == "task:t1").unwrap();
            let t1_b = snap
                .nodes
                .iter()
                .find(|n| n.node_id == "task:t1:build")
                .unwrap();
            let tree = TreeOid::new("fedcba9876543210fedcba9876543210fedcba98").unwrap();
            let mut p1 = NodeStatusPatch::status_only("task:t1", NodeStatus::Completed);
            p1.accepted_tree = Some(Some(tree.clone()));
            let mut p2 = NodeStatusPatch::status_only("task:t1:build", NodeStatus::Completed);
            p2.accepted_tree = Some(Some(tree));
            tx.apply_transition_plan(
                &snap.run.run_id,
                &TransitionPlan {
                    preconditions: StoragePreconditions {
                        expected_run_generation: snap.run.generation,
                        expected_node_versions: vec![
                            NodeVersionExpectation {
                                node_id: t1_n.node_id.clone(),
                                expected_version: t1_n.node_version,
                            },
                            NodeVersionExpectation {
                                node_id: t1_b.node_id.clone(),
                                expected_version: t1_b.node_version,
                            },
                        ],
                        expected_claim_revision: None,
                        expected_contract_revision: None,
                        expected_worker_id: None,
                        required_predecessor_trees: Vec::new(),
                    },
                    bump_run_generation: true,
                    new_run_status: None,
                    new_root_cycle_count: None,
                    completed_at: None,
                    node_patches: vec![p1, p2],
                    dependency_patches: Vec::new(),
                    claim_patches: Vec::new(),
                    new_artifacts: Vec::new(),
                    new_blackboard: Vec::new(),
                    blackboard_patches: Vec::new(),
                    new_subtasks: Vec::new(),
                    significant_transition: true,
                },
            )
        })
        .unwrap();

    assert_eq!(
        harness
            .execute(
                &cfg,
                &provider,
                StateCommand::Reopen(ReopenReq {
                    run: Some("run-life-001".to_owned()),
                    node: "t1.build".to_owned(),
                    cascade: false,
                    reason: Some("fix".to_owned()),
                })
            )
            .unwrap_err()
            .code,
        ErrorCode::DependentTaskCompleted
    );
    assert!(matches!(
        harness
            .execute(
                &cfg,
                &provider,
                StateCommand::Reopen(ReopenReq {
                    run: Some("run-life-001".to_owned()),
                    node: "t1.build".to_owned(),
                    cascade: true,
                    reason: Some("cascade".to_owned()),
                })
            )
            .unwrap(),
        StateCommandOutput::Reopen(_)
    ));

    fs::write(tmp.path().join("docs/milestones/AC-001-sample.md"), "---\nid: AC-001\ntitle: Sample Updated\nstatus: active\n---\n### task: t1\n```yaml\ntask_ref: t1\nscope: [crates/a/**]\nacceptance_criteria:\n  - One\n```\n### task: t2\n```yaml\ntask_ref: t2\nscope: [crates/b/**]\ndepends_on: [t1]\nacceptance_criteria:\n  - Two\n```\n### task: t3\n```yaml\ntask_ref: t3\nscope: [crates/d/**]\nacceptance_criteria:\n  - Three\n```\n").unwrap();
    match harness
        .execute(
            &cfg,
            &provider,
            StateCommand::Sync(SyncReq {
                run: Some("run-life-001".to_owned()),
                rebind_workflow: false,
                rebind_base: false,
            }),
        )
        .unwrap()
    {
        StateCommandOutput::Sync(s) => assert!(s.added_nodes >= 2),
        other => panic!("unexpected Sync output: {other:?}"),
    }
    let mut done_graph = harness
        .load_run_graph(&RunId::new("run-life-001").unwrap())
        .unwrap()
        .unwrap();
    let done_id = RunId::new("run-life-done").unwrap();
    done_graph.run.run_id = done_id.clone();
    done_graph.run.run_name = RunName::new("done-run").unwrap();
    done_graph.run.spec_id = Some("AC-DONE".to_owned());
    done_graph.run.worktree = None;
    done_graph.run.branch = None;
    for node in &mut done_graph.nodes {
        node.run_id = done_id.clone();
    }
    done_graph.dependencies.clear();
    done_graph.subtasks.clear();
    done_graph.claims.clear();
    done_graph.traces.clear();
    done_graph.artifacts.clear();

    match harness
        .execute(
            &cfg,
            &provider,
            StateCommand::Clear(ClearReq {
                run: Some("run-life-001".to_owned()),
                reason: Some("cancelled".to_owned()),
                force: true,
                purge: false,
            }),
        )
        .unwrap()
    {
        StateCommandOutput::Clear(c) => {
            assert_eq!(c.tombstone.terminal_status, TerminalStatus::Cleared);
            assert!(harness
                .load_run_graph(&RunId::new("run-life-001").unwrap())
                .unwrap()
                .is_none());
        }
        other => panic!("unexpected Clear output: {other:?}"),
    }

    // Purging a cleared tombstone removes only terminal_status='cleared' while rejecting non-cleared or missing selectors.
    let err_missing = harness
        .execute(
            &cfg,
            &provider,
            StateCommand::Clear(ClearReq {
                run: Some("does-not-exist".to_owned()),
                purge: true,
                ..ClearReq::default()
            }),
        )
        .unwrap_err();
    assert_eq!(err_missing.code, ErrorCode::RunSelectorAmbiguous);

    let done_tomb = sample_tombstone(
        "run-life-done",
        "done-run",
        Some("AC-DONE"),
        TerminalStatus::Completed,
        None,
    );
    harness
        .exec_tx(|tx| {
            tx.insert_run_graph(&done_graph)?;
            tx.archive_and_prune_run(&empty_preconditions(done_graph.run.generation), &done_tomb)
        })
        .unwrap();
    let err_completed = harness
        .execute(
            &cfg,
            &provider,
            StateCommand::Clear(ClearReq {
                run: Some("run-life-done".to_owned()),
                purge: true,
                ..ClearReq::default()
            }),
        )
        .unwrap_err();
    assert_eq!(err_completed.code, ErrorCode::BackendConflict);

    match harness
        .execute(
            &cfg,
            &provider,
            StateCommand::Clear(ClearReq {
                run: Some("run-life-001".to_owned()),
                purge: true,
                ..ClearReq::default()
            }),
        )
        .unwrap()
    {
        StateCommandOutput::Clear(c) => {
            assert_eq!(c.tombstone.run_id.as_str(), "run-life-001");
            assert_eq!(c.cleaned_items, vec!["tombstone:run-life-001".to_owned()]);
            assert!(harness
                .load_tombstone(&RunId::new("run-life-001").unwrap())
                .unwrap()
                .is_none());
            assert!(harness.load_tombstone(&done_id).unwrap().is_some());
        }
        other => panic!("unexpected purge Clear output: {other:?}"),
    }
}

#[test]
fn seam_mechanical_verify_failure_routing_matrix() {
    use acdd_core::ports::CompositeDomainProvider;
    use acdd_state::types::{FindingItem, FindingSeverity, RejectionFindings, SubmitAction};
    use acdd_state::usecases::dto::{RunReq, SubmitReq, VerifyReq};

    let tmp = make_temp_dir("mechanical-verify");
    let root = tmp.path();
    init_git_repo(root, "main");
    let cfg = base_config(root);
    let provider = CompositeDomainProvider::default();
    let profile = write_profile(
        root,
        "mechanical-verify.yaml",
        r#"version: 2
inherit: base
agents:
  builder: { mode: subagent }
commands:
  check: { command: "test -f .acdd/verify-ready" }
gates:
  - id: run_tests
    proof: command
    command: check
    pass: handoff
    fail: polish
  - id: polish
    proof: none
    agent: builder
    pass: run_tests
  - id: handoff
    proof: none
"#,
    );
    let seed = RunHarness::in_memory().unwrap();
    let StateCommandOutput::Start(started) = seed
        .execute(
            &cfg,
            &provider,
            StateCommand::Start(StartReq {
                goal: Some("Verify the repository".to_owned()),
                workflow: Some(profile),
                in_place: true,
                ..StartReq::default()
            }),
        )
        .unwrap()
    else {
        panic!("expected Start output");
    };
    let run_id = &started.run.run_id;
    let baseline = seed.load_run_graph(run_id).unwrap().unwrap();

    for (case, action) in [
        ("automated", None),
        ("interactive reject", Some(SubmitAction::Reject)),
        ("interactive retry", Some(SubmitAction::Pass)),
    ] {
        let harness = RunHarness::in_memory().unwrap();
        harness.seed_run(&baseline).unwrap();
        let execute = |cmd| harness.execute(&cfg, &provider, cmd);
        let worker = WorkerId::new("operator").unwrap();
        let run = Some(run_id.to_string());
        let node = "run_tests".to_owned();
        let revision = if action.is_some() {
            let StateCommandOutput::Claim(claim) = execute(StateCommand::Claim(ClaimReq {
                run: run.clone(),
                node: Some(node.clone()),
                worker_id: worker.clone(),
                session_fingerprint: None,
                force: false,
                steal_remote: false,
                worktree: None,
                detail: acdd_core::response::Detail::Compact,
            }))
            .unwrap() else {
                panic!("expected Claim output");
            };
            Some(claim.claim_revision)
        } else {
            None
        };
        let verify = VerifyReq {
            run: run.clone(),
            node: node.clone(),
            worker_id: Some(worker.clone()),
            test_target: None,
            claim_revision: revision,
            worktree: None,
        };
        let (command, expected_error) = if action.is_some() {
            (
                StateCommand::Verify(verify.clone()),
                ErrorCode::GateVerificationFailed,
            )
        } else {
            // The runner reaches polish, where a subagent role without a runner stops it before claiming.
            (
                StateCommand::Run(RunReq {
                    run: run.clone(),
                    ..RunReq::default()
                }),
                ErrorCode::WorkflowRunnerRequired,
            )
        };
        assert_eq!(execute(command).unwrap_err().code, expected_error, "{case}");
        let failed = harness.load_run_graph(run_id).unwrap().unwrap();
        let trace = harness
            .latest_trace(run_id, "root:run_tests", revision.unwrap_or(1))
            .unwrap()
            .unwrap();
        assert_eq!(
            (trace.status, trace.exit_code),
            (TraceStatus::Failed, Some(1)),
            "{case}"
        );
        assert_eq!(
            trace.claim_revision, failed.nodes[0].claim_revision,
            "{case}"
        );

        if let Some(action) = action {
            assert_eq!(failed.nodes[0].status, NodeStatus::InProgress, "{case}");
            assert_eq!(Some(failed.nodes[0].claim_revision), revision, "{case}");
            assert_eq!(failed.run.root_cycle_count, 0, "{case}");
            assert_eq!(failed.nodes[1].status, NodeStatus::Pending, "{case}");

            let rejection_findings = if action == SubmitAction::Reject {
                Some(RejectionFindings {
                    kind: Default::default(),
                    summary: "Repository check failed".to_owned(),
                    blackboard_message_id: None,
                    items: vec![FindingItem {
                        severity: FindingSeverity::High,
                        path: None,
                        message: "Repository is unready".to_owned(),
                        remediation: "Prepare the repository".to_owned(),
                    }],
                })
            } else {
                fs::write(root.join(".acdd/verify-ready"), "").unwrap();
                let StateCommandOutput::Verify(retry) =
                    execute(StateCommand::Verify(verify)).unwrap()
                else {
                    panic!("expected Verify output");
                };
                assert!(retry.passed);
                assert_eq!(retry.trace_status, TraceStatus::Passed);
                assert_eq!(Some(retry.claim_revision), revision);
                None
            };
            execute(StateCommand::Submit(Box::new(SubmitReq {
                run,
                node,
                action,
                worker_id: worker,
                claim_revision: revision,
                test_target: None,
                rejection_findings,
                custom_evidence: None,
                verified_invariants: Vec::new(),
                summary: None,
                allow_main: false,
                worktree: None,
            })))
            .unwrap();
        }

        let final_graph = harness.load_run_graph(run_id).unwrap().unwrap();
        let (run_tests, polish, cycles) = if action == Some(SubmitAction::Pass) {
            (NodeStatus::Completed, NodeStatus::Pending, 0)
        } else {
            (NodeStatus::Pending, NodeStatus::Ready, 1)
        };
        assert_eq!(final_graph.nodes[0].status, run_tests, "{case}");
        assert_eq!(final_graph.nodes[1].status, polish, "{case}");
        assert_eq!(final_graph.run.root_cycle_count, cycles, "{case}");
    }
}
