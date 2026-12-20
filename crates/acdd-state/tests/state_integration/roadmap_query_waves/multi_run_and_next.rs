use super::*;

const MULTI_RUN_SOURCE: &str = "---\nid: AC-MULTI\ntitle: Multi Run\nstatus: planned\n---\n### task: T-01\n```yaml\ntask_ref: T-01\ntarget: Edit M\ndepends_on: ['AC-ARC:T-01']\nscope: [crates/m/**]\nacceptance_criteria: [ok]\n```\n";
const MULTI_ARC_SOURCE: &str = "---\nid: AC-ARC\ntitle: Archive producer\nstatus: planned\n---\n### task: T-01\n```yaml\ntask_ref: T-01\nscope: [src/**]\nacceptance_criteria: [ok]\n```\n";
const MULTI_PROFILE_YAML: &str = "version: 2\ninherit: base\ncommands:\n  test: { command: \"true\", test_filter: \"--filter {test}\" }\n  build_check: { command: \"true\" }\n  verify_all: { command: \"true\" }\ngates:\n  - id: tasks\n    swarm:\n      over: spec.tasks\n      gates:\n        - id: build\n          proof: none\n  - id: handoff\n    proof: none\n    need: [tasks.build]\n    save:\n      handoff: { archive: true, prune: true }\n";

struct MultiRunFixture {
    _tmp: TempDir,
    root: PathBuf,
    prof: String,
    cfg: StateEngineConfig,
    rw: StateEngine,
    ro: StateQueryEngine,
}

impl MultiRunFixture {
    fn new(label: &str) -> Self {
        let tmp = make_temp_dir(label);
        let root = acdd_state::git_ops::worktree::canonicalize_macos_var(tmp.path());
        fs::create_dir_all(root.join("docs/milestones")).unwrap();
        fs::write(root.join("docs/milestones/AC-MULTI.md"), MULTI_RUN_SOURCE).unwrap();
        fs::write(root.join("docs/milestones/AC-ARC.md"), MULTI_ARC_SOURCE).unwrap();
        let prof = write_profile(&root, "multi-p.yaml", MULTI_PROFILE_YAML);
        let mut cfg = base_config(&root);
        cfg.state_db_override = Some(root.join(".acdd/custom-state.sqlite"));
        let (_, provider) = build_provider_with_mock(&cfg.modules);
        let _ = init_git_repo(&root, "main");
        git_commit_all(&root, "init");
        fs::create_dir(root.join(".acdd/state.sqlite")).unwrap();
        let rw = StateEngine::open(cfg.clone(), provider.clone()).unwrap();
        let ro = StateQueryEngine::open_read_only(cfg.clone(), provider).unwrap();
        Self {
            _tmp: tmp,
            root,
            prof,
            cfg,
            rw,
            ro,
        }
    }

    fn start_sibling_run(&self) -> (acdd_state::usecases::StartResp, PathBuf) {
        let run_b = start_run(
            &self.rw,
            StartReq {
                spec_path: Some("docs/milestones/AC-MULTI.md".to_owned()),
                run_name: Some(RunName::new("run-b").unwrap()),
                workflow: Some(self.prof.clone()),
                in_place: false,
                worktree: true,
                ..StartReq::default()
            },
        )
        .unwrap();
        let wt_b = PathBuf::from(run_b.run.worktree.as_deref().unwrap());
        fs::create_dir_all(wt_b.join("custom/specs/archive")).unwrap();
        fs::write(
            wt_b.join("acdd.yaml"),
            "roots: [.]\nspecs:\n  sibling:\n    path: custom/specs\n",
        )
        .unwrap();
        fs::write(
            wt_b.join("custom/specs/AC-MULTI.md"),
            MULTI_RUN_SOURCE
                .replace("Multi Run", "Sibling Run")
                .replace("Edit M", "Edit N")
                .replace("crates/m/**", "crates/n/**")
                .replace(
                    "status: planned",
                    "status: planned\nrepositories: [{name: sibling, path: .}]\ndepends_on: [sibling/AC-ARC, sibling/AC-ABSENT]",
                ),
        )
        .unwrap();
        (run_b, wt_b)
    }

    fn start_wrong_run(&self, id: &str, in_place: bool) -> acdd_state::usecases::StartResp {
        let started = start_run(
            &self.rw,
            StartReq {
                spec_path: Some(format!("docs/milestones/{id}.md")),
                run_name: Some(RunName::new(format!("wrong-{id}")).unwrap()),
                workflow: Some(self.prof.clone()),
                in_place,
                worktree: !in_place,
                ..StartReq::default()
            },
        )
        .unwrap();
        let run_id = started.run.run_id.as_str();
        claim_node(
            &self.rw,
            run_id,
            "T-01.build",
            "wrong-worker",
            None,
            false,
            false,
            None,
        )
        .unwrap();
        self.rw
            .execute(StateCommand::Submit(Box::new(SubmitReq {
                run: Some(run_id.to_owned()),
                node: "T-01.build".to_owned(),
                action: SubmitAction::Pass,
                worker_id: WorkerId::new("wrong-worker").unwrap(),
                claim_revision: None,
                test_target: None,
                rejection_findings: None,
                custom_evidence: None,
                verified_invariants: Vec::new(),
                summary: None,
                allow_main: false,
                worktree: None,
            })))
            .unwrap();
        started
    }

    /// Completes `task:T-01` of `run_id` through the public transition-plan backend API.
    fn complete_task_t01(&self, run_id: &acdd_core::contracts::ids::RunId) {
        let backend = backend_for(&self.cfg);
        let generation = backend
            .load_run_graph(run_id)
            .unwrap()
            .unwrap()
            .run
            .generation;
        let plan = acdd_state::types::TransitionPlan {
            preconditions: empty_preconditions(generation),
            bump_run_generation: false,
            new_run_status: None,
            new_root_cycle_count: None,
            completed_at: None,
            node_patches: vec![acdd_state::types::NodeStatusPatch::status_only(
                "task:T-01",
                acdd_state::types::NodeStatus::Completed,
            )],
            dependency_patches: Vec::new(),
            claim_patches: Vec::new(),
            new_artifacts: Vec::new(),
            new_blackboard: Vec::new(),
            blackboard_patches: Vec::new(),
            new_subtasks: Vec::new(),
            significant_transition: true,
        };
        backend
            .exec_tx(|tx| tx.apply_transition_plan(run_id, &plan))
            .unwrap();
    }
}

#[test]
fn seam_roadmap_query_waves_same_id_runs_and_wrong_checkout_isolation() {
    let fx = MultiRunFixture::new("roadmap-r16-same-id");
    let multi_root = &fx.root;
    let multi_path = "docs/milestones/AC-MULTI.md";
    let sibling_path = "custom/specs/AC-MULTI.md";
    let run_a = start_run(
        &fx.rw,
        StartReq {
            spec_path: Some(multi_path.to_owned()),
            run_name: Some(RunName::new("run-a").unwrap()),
            workflow: Some(fx.prof.clone()),
            in_place: false,
            worktree: true,
            ..StartReq::default()
        },
    )
    .unwrap();
    let (run_b, wt_b) = fx.start_sibling_run();
    fs::write(
        wt_b.join("custom/specs/archive/AC-ARC.md"),
        MULTI_ARC_SOURCE
            .replace("status: planned", "status: completed")
            .replace("task_ref: T-01", "task_ref: T-01\nstatus: completed"),
    )
    .unwrap();
    let query_multi = || {
        roadmap_query(
            &fx.ro,
            RoadmapReq {
                spec_id: Some(acdd_core::contracts::ids::SpecId::new("AC-MULTI").unwrap()),
                ..RoadmapReq::default()
            },
        )
    };
    let uncommitted = query_multi();
    let sibling = uncommitted
        .in_progress
        .iter()
        .find(|entry| entry.run_id.as_ref().map(|r| r.as_str()) == Some(run_b.run.run_id.as_str()))
        .unwrap();
    assert_eq!(sibling.depends_on[0].status, "missing");
    assert!(!sibling.depends_on[0].satisfied);
    assert_eq!(sibling.tasks[0].status, "planned");
    git_ok(&wt_b, &["add", "custom/specs"]);
    git_ok(
        &wt_b,
        &["commit", "-m", "Archive producer in sibling collection"],
    );
    fs::remove_file(wt_b.join("custom/specs/archive/AC-ARC.md")).unwrap();
    fs::write(
        multi_root.join("docs/milestones/AC-ABSENT.md"),
        MULTI_ARC_SOURCE.replace("AC-ARC", "AC-ABSENT"),
    )
    .unwrap();
    let sibling_rel = wt_b.strip_prefix(multi_root).unwrap().display();
    let planned_deps = "['sibling/AC-ARC:T-01', 'sibling/AC-ABSENT:T-01']";
    fs::write(
        multi_root.join("docs/milestones/AC-CHECKOUT.md"),
        MULTI_ARC_SOURCE
            .replace("AC-ARC", "AC-CHECKOUT")
            .replace(
                "status: planned",
                &format!("status: planned\nrepositories: [{{name: sibling, path: {sibling_rel}}}]\ndepends_on: {planned_deps}"),
            )
            .replace("task_ref: T-01", &format!("task_ref: T-01\ndepends_on: {planned_deps}")),
    )
    .unwrap();
    let multi_resp = query_multi();
    assert_eq!(multi_resp.in_progress.len(), 2);
    assert!(multi_resp.in_progress[0].run_id < multi_resp.in_progress[1].run_id);
    for (run, title, path, task_target, satisfied) in [
        (&run_a, "Multi Run", multi_path, "Edit M", false),
        (&run_b, "Sibling Run", sibling_path, "Edit N", true),
    ] {
        let row = multi_resp
            .in_progress
            .iter()
            .find(|entry| {
                entry.run_id.as_ref().map(|r| r.as_str()) == Some(run.run.run_id.as_str())
            })
            .unwrap();
        assert_eq!((&*row.title, &*row.path), (title, path));
        assert_eq!(row.worktree, run.run.worktree);
        assert!(row.parallel_safe);
        assert!(row.scope_overlaps.is_empty());
        assert_eq!(row.tasks[0].target.as_deref(), Some(task_target));
        assert_eq!(row.tasks[0].depends_on[0].satisfied, satisfied);
        assert_eq!(
            row.tasks[0].status,
            if satisfied { "ready" } else { "planned" }
        );
        let StateQueryOutput::Next(next) = fx
            .ro
            .query(StateQuery::Next(NextReq {
                run: Some(run.run.run_id.to_string()),
                ..NextReq::default()
            }))
            .unwrap()
        else {
            panic!("unexpected next");
        };
        assert_eq!(
            next.ready_cursors.contains(&row.tasks[0].task_ref),
            row.tasks[0].status == "ready"
        );
        let annotations: Vec<_> = row
            .depends_on
            .iter()
            .map(|dep| (dep.raw.as_str(), dep.status.as_str(), dep.satisfied))
            .collect();
        if satisfied {
            assert_eq!(
                annotations,
                [
                    ("sibling/AC-ARC", "archived", true),
                    ("sibling/AC-ABSENT", "missing", false)
                ]
            );
        } else {
            assert!(annotations.is_empty());
        }
    }
    let StateQueryOutput::Roadmap(checkouts) = fx
        .ro
        .query(StateQuery::Roadmap(RoadmapReq {
            include_tasks: true,
            ..RoadmapReq::default()
        }))
        .unwrap()
    else {
        panic!("expected roadmap");
    };
    let planned = |id| {
        checkouts
            .waves
            .iter()
            .flat_map(|wave| &wave.specs)
            .find(|spec| spec.spec_id.as_str() == id)
            .unwrap()
    };
    let consumer = planned("AC-CHECKOUT");
    for deps in [&consumer.depends_on, &consumer.tasks[0].depends_on] {
        let outcomes: Vec<_> = deps
            .iter()
            .map(|dep| (dep.status.as_str(), dep.satisfied))
            .collect();
        assert_eq!(outcomes, [("archived", true), ("missing", false)]);
    }
    for id in ["AC-ARC", "AC-ABSENT"] {
        let stale = planned(id);
        for blocks in [&stale.blocks, &stale.tasks[0].blocks] {
            assert!(blocks.iter().all(|label| !label.starts_with("AC-CHECKOUT")));
        }
    }
    assert_eq!(planned("AC-ABSENT").unblocks_specs, 0);
    let wrong_runs = [
        fx.start_wrong_run("AC-ABSENT", true),
        fx.start_wrong_run("AC-ARC", false),
    ];
    let after_wrong_runs = query_multi();
    let sibling = after_wrong_runs
        .in_progress
        .iter()
        .find(|entry| entry.run_id.as_ref().map(|r| r.as_str()) == Some(run_b.run.run_id.as_str()))
        .unwrap();
    assert_eq!(
        sibling
            .depends_on
            .iter()
            .map(|dep| (dep.status.as_str(), dep.satisfied))
            .collect::<Vec<_>>(),
        [("archived", true), ("missing", false)]
    );
    let StateQueryOutput::Roadmap(after_wrong_runs) = fx
        .ro
        .query(StateQuery::Roadmap(RoadmapReq {
            include_tasks: true,
            ..RoadmapReq::default()
        }))
        .unwrap()
    else {
        panic!("expected roadmap");
    };
    let consumer = after_wrong_runs
        .waves
        .iter()
        .flat_map(|wave| &wave.specs)
        .find(|spec| spec.spec_id.as_str() == "AC-CHECKOUT")
        .unwrap();
    for deps in [&consumer.depends_on, &consumer.tasks[0].depends_on] {
        let outcomes: Vec<_> = deps
            .iter()
            .map(|dep| (dep.status.as_str(), dep.satisfied))
            .collect();
        assert_eq!(outcomes, [("archived", true), ("missing", false)]);
    }
    for run in &wrong_runs {
        let entry = after_wrong_runs
            .in_progress
            .iter()
            .find(|entry| {
                entry.run_id.as_ref().map(|r| r.as_str()) == Some(run.run.run_id.as_str())
            })
            .unwrap();
        assert!(entry
            .blocks
            .iter()
            .all(|label| !label.starts_with("AC-CHECKOUT")));
        assert!(entry.tasks[0]
            .blocks
            .iter()
            .all(|label| !label.starts_with("AC-CHECKOUT")));
    }
    fx.complete_task_t01(&run_b.run.run_id);
    let checkout_path = multi_root.join("docs/milestones/AC-CHECKOUT.md");
    let checkout_source = fs::read_to_string(&checkout_path).unwrap();
    fs::write(
        checkout_path,
        checkout_source.replace(
            planned_deps,
            "['sibling/AC-ARC:T-01', 'sibling/AC-ABSENT:T-01', 'sibling/AC-MULTI:T-01']",
        ),
    )
    .unwrap();
    let StateQueryOutput::Roadmap(duplicates) = fx
        .ro
        .query(StateQuery::Roadmap(RoadmapReq {
            spec_id: Some(acdd_core::contracts::ids::SpecId::new("AC-CHECKOUT").unwrap()),
            ..RoadmapReq::default()
        }))
        .unwrap()
    else {
        panic!("expected roadmap");
    };
    let consumer = duplicates
        .waves
        .iter()
        .flat_map(|wave| &wave.specs)
        .next()
        .unwrap();
    for deps in [&consumer.depends_on, &consumer.tasks[0].depends_on] {
        assert_eq!(
            (deps[2].status.as_str(), deps[2].satisfied),
            ("satisfied", true)
        );
    }
    let tomb_rel = "docs/milestones/archive/AC-TOMB.md";
    let tomb_doc = "---\nid: AC-TOMB\ntitle: Checkout Tomb\nstatus: completed\n---\n### task: T-01\n```yaml\ntask_ref: T-01\nscope: [src/t/**]\nstatus: completed\nacceptance_criteria: [ok]\n```\n";
    write_spec(multi_root, tomb_rel, tomb_doc);
    git_commit_all(multi_root, "root tombstone archive completed");
    write_spec(
        &wt_b,
        tomb_rel,
        &tomb_doc.replace(
            "status: completed\nacceptance_criteria",
            "status: planned\nacceptance_criteria",
        ),
    );
    let mut tomb_graph = build_rich_graph(
        multi_root,
        "run-tomb-local",
        acdd_state::types::IsolationMode::InPlace,
    );
    tomb_graph.run.run_name = RunName::new("tomb-local").unwrap();
    tomb_graph.run.spec_id = Some(acdd_core::contracts::ids::SpecId::new("AC-TOMB").unwrap());
    tomb_graph.run.worktree = None;
    let tomb_record = sample_tombstone(
        "run-tomb-local",
        "tomb-local",
        Some("AC-TOMB"),
        acdd_state::types::TerminalStatus::Completed,
        Some(tomb_rel),
    );
    backend_for(&fx.cfg)
        .exec_tx(|tx| {
            tx.insert_run_graph(&tomb_graph)?;
            tx.archive_and_prune_run(&empty_preconditions(1), &tomb_record)
        })
        .unwrap();
    let orphan_wt = fx._tmp.path().join("orphan-wt");
    git_ok(
        multi_root,
        &[
            "worktree",
            "add",
            "--orphan",
            "-b",
            "orphan-wt",
            orphan_wt.to_str().unwrap(),
        ],
    );
    write_spec(
        &orphan_wt,
        "docs/milestones/AC-ORPHAN.md",
        "---\nid: AC-ORPHAN\ntitle: Orphan\nstatus: active\n---\n### task: T-01\n```yaml\ntask_ref: T-01\nscope: [src/orphan/**]\nacceptance_criteria: [ok]\n```\n",
    );
    fs::write(
        multi_root.join("docs/milestones/AC-CHECKOUT.md"),
        MULTI_ARC_SOURCE
            .replace("AC-ARC", "AC-CHECKOUT")
            .replace(
                "status: planned",
                &format!("status: planned\nrepositories: [{{name: sibling, path: {sibling_rel}}}]\ndepends_on: ['sibling/AC-TOMB:T-01']"),
            )
            .replace("task_ref: T-01", "task_ref: T-01\ndepends_on: ['sibling/AC-TOMB:T-01']"),
    )
    .unwrap();
    let tomb_isolation = roadmap_query(
        &fx.ro,
        RoadmapReq {
            archived: true,
            include_tasks: true,
            ..RoadmapReq::default()
        },
    );
    assert!(tomb_isolation
        .waves
        .iter()
        .flat_map(|w| &w.specs)
        .any(|s| s.spec_id.as_str() == "AC-ORPHAN"));
    let consumer_tomb = tomb_isolation
        .waves
        .iter()
        .flat_map(|w| &w.specs)
        .find(|s| s.spec_id.as_str() == "AC-CHECKOUT")
        .unwrap();
    assert_eq!(
        (
            consumer_tomb.depends_on[0].status.as_str(),
            consumer_tomb.depends_on[0].satisfied
        ),
        ("missing", false)
    );
    assert_eq!(
        (
            consumer_tomb.tasks[0].depends_on[0].status.as_str(),
            consumer_tomb.tasks[0].depends_on[0].satisfied
        ),
        ("missing", false)
    );
    fs::write(wt_b.join("acdd.yaml"), "specs: [invalid").unwrap();
    let invalid_cfg = fx
        .ro
        .query(StateQuery::Roadmap(RoadmapReq {
            spec_id: Some(acdd_core::contracts::ids::SpecId::new("AC-MULTI").unwrap()),
            current_only: true,
            ..RoadmapReq::default()
        }))
        .unwrap_err();
    assert_eq!(invalid_cfg.code, ErrorCode::WorkflowSchemaInvalid);
    assert!(invalid_cfg.message.contains("acdd.yaml"));
}

#[test]
fn seam_roadmap_query_waves_checkout_binding_provenance_and_sync() {
    let fx = MultiRunFixture::new("roadmap-r16-bind");
    let multi_root = &fx.root;
    let run_a = start_run(
        &fx.rw,
        StartReq {
            spec_path: Some("docs/milestones/AC-MULTI.md".to_owned()),
            run_name: Some(RunName::new("run-a").unwrap()),
            workflow: Some(fx.prof.clone()),
            in_place: true,
            worktree: false,
            ..StartReq::default()
        },
    )
    .unwrap();
    let (run_b, wt_b) = fx.start_sibling_run();
    git_ok(&wt_b, &["add", "custom/specs"]);
    git_ok(&wt_b, &["commit", "-m", "Sibling AC-MULTI"]);
    let run_b_id = run_b.run.run_id.as_str();
    fx.complete_task_t01(&run_b.run.run_id);
    let db = rusqlite::Connection::open(multi_root.join(".acdd/custom-state.sqlite")).unwrap();
    let sibling_rel = wt_b.strip_prefix(multi_root).unwrap().display();
    fs::write(
        multi_root.join("docs/milestones/AC-BIND.md"),
        format!("---\nid: AC-BIND\ntitle: Checkout binding\nstatus: planned\nrepositories: [{{name: sibling, path: {sibling_rel}}}, {{name: primary_alias, path: .}}]\n---\n### task: T-01\n```yaml\ntask_ref: T-01\ndepends_on: ['sibling/AC-MULTI:T-01']\nscope: [src/a/**]\nacceptance_criteria: [ok]\n```\n### task: T-02\n```yaml\ntask_ref: T-02\ndepends_on: ['primary_alias/AC-MULTI:T-01']\nscope: [src/b/**]\nacceptance_criteria: [ok]\n```\n### task: T-03\n```yaml\ntask_ref: T-03\ndepends_on: ['AC-MULTI:T-01']\nscope: [src/c/**]\nacceptance_criteria: [ok]\n```\n"),
    ).unwrap();
    let binding = start_run(
        &fx.rw,
        StartReq {
            spec_path: Some("docs/milestones/AC-BIND.md".to_owned()),
            run_name: Some(RunName::new("checkout-binding").unwrap()),
            workflow: Some(fx.prof.clone()),
            worktree: true,
            ..StartReq::default()
        },
    )
    .unwrap();
    let graph = reader_for(&fx.cfg)
        .load_run_graph(&binding.run.run_id)
        .unwrap()
        .unwrap();
    let dep = |task: &str| {
        graph
            .dependencies
            .iter()
            .find(|dep| dep.task_ref.as_str() == task)
            .unwrap()
    };
    assert_eq!(dep("T-01").depends_on_run_id, run_b.run.run_id);
    assert_eq!(dep("T-01").depends_on_workspace, wt_b.to_string_lossy());
    assert_eq!(
        dep("T-02").depends_on_workspace,
        multi_root.to_string_lossy()
    );
    assert_eq!(dep("T-03").depends_on_workspace, ".");
    for (task, run) in [("T-01", &run_a), ("T-02", &run_b), ("T-03", &run_b)] {
        db.execute(
            "UPDATE task_dependencies SET depends_on_run_id = ?1, satisfied = CASE WHEN task_ref = 'T-02' THEN 1 ELSE 0 END WHERE run_id = ?2 AND task_ref = ?3",
            [run.run.run_id.as_str(), binding.run.run_id.as_str(), task],
        ).unwrap();
    }
    let StateQueryOutput::Next(next) = fx
        .ro
        .query(StateQuery::Next(NextReq {
            run: Some(binding.run.run_id.to_string()),
            ..NextReq::default()
        }))
        .unwrap()
    else {
        panic!("expected next");
    };
    let StateQueryOutput::Roadmap(binding_roadmap) = fx
        .ro
        .query(StateQuery::Roadmap(RoadmapReq {
            include_tasks: true,
            ..RoadmapReq::default()
        }))
        .unwrap()
    else {
        panic!("expected roadmap");
    };
    let binding_row = binding_roadmap
        .in_progress
        .iter()
        .find(|entry| {
            entry.run_id.as_ref().map(|r| r.as_str()) == Some(binding.run.run_id.as_str())
        })
        .unwrap();
    for (task, ready) in [("T-01", true), ("T-02", false), ("T-03", true)] {
        let row = binding_row
            .tasks
            .iter()
            .find(|row| row.task_ref == task)
            .unwrap();
        assert_eq!(row.depends_on[0].satisfied, ready, "{task}");
        assert_eq!(
            next.ready_cursors.contains(&format!("{task}.build")),
            ready,
            "{task}: {next:?}"
        );
    }
    let sibling_row = binding_roadmap
        .in_progress
        .iter()
        .find(|entry| entry.run_id.as_ref().map(|r| r.as_str()) == Some(run_b_id))
        .unwrap();
    let blocks = &sibling_row.tasks[0].blocks;
    assert!(blocks.contains(&"AC-BIND:T-03".to_owned()));
    assert!(!blocks.contains(&"AC-BIND:T-02".to_owned()));
    let legacy_bind = "AC-BIND:T-01";
    for (run, expected) in [(&run_b, true), (&run_a, false)] {
        let row = binding_roadmap
            .in_progress
            .iter()
            .find(|entry| {
                entry.run_id.as_ref().map(|r| r.as_str()) == Some(run.run.run_id.as_str())
            })
            .unwrap();
        assert_eq!(
            row.blocks.contains(&legacy_bind.to_owned()),
            expected,
            "spec block before sync"
        );
        assert_eq!(
            row.tasks[0].blocks.contains(&legacy_bind.to_owned()),
            expected,
            "task block before sync"
        );
    }
    let producer = binding_roadmap
        .in_progress
        .iter()
        .find(|entry| entry.run_id.as_ref().map(|r| r.as_str()) == Some(run_a.run.run_id.as_str()))
        .unwrap();
    assert_eq!(
        producer.unblocks_specs, 1,
        "stale satisfied bit still fans out"
    );
    assert_eq!(
        producer.unblocks_tasks, 3,
        "stale satisfied bit still fans out"
    );
    fx.rw
        .execute(StateCommand::Sync(acdd_state::usecases::SyncReq {
            run: Some(binding.run.run_id.to_string()),
            rebind_workflow: false,
            rebind_base: false,
        }))
        .unwrap();
    let StateQueryOutput::Roadmap(binding_after_sync) = fx
        .ro
        .query(StateQuery::Roadmap(RoadmapReq {
            include_tasks: true,
            ..RoadmapReq::default()
        }))
        .unwrap()
    else {
        panic!("expected roadmap");
    };
    for (run, expected) in [(&run_b, true), (&run_a, false)] {
        let row = binding_after_sync
            .in_progress
            .iter()
            .find(|entry| {
                entry.run_id.as_ref().map(|r| r.as_str()) == Some(run.run.run_id.as_str())
            })
            .unwrap();
        assert_eq!(
            row.blocks.contains(&legacy_bind.to_owned()),
            expected,
            "spec block after sync"
        );
        assert_eq!(
            row.tasks[0].blocks.contains(&legacy_bind.to_owned()),
            expected,
            "task block after sync"
        );
    }
    let planned_wt = multi_root.join("planned-sibling");
    git_ok(
        multi_root,
        &[
            "worktree",
            "add",
            "-b",
            "planned-sibling",
            planned_wt.to_str().unwrap(),
        ],
    );
    let planned_canon = acdd_core::fs::workspace_paths::canonical_root(&planned_wt).unwrap();
    db.execute(
        "UPDATE task_dependencies SET depends_on_run_id = ?1, depends_on_workspace = ?2, satisfied = 0 WHERE run_id = ?3 AND task_ref = 'T-01'",
        [run_a.run.run_id.as_str(), planned_canon.to_str().unwrap(), binding.run.run_id.as_str()],
    )
    .unwrap();
    let StateQueryOutput::Roadmap(planned_roadmap) = fx
        .ro
        .query(StateQuery::Roadmap(RoadmapReq {
            include_tasks: true,
            ..RoadmapReq::default()
        }))
        .unwrap()
    else {
        panic!("expected roadmap");
    };
    let planned_target = planned_roadmap
        .waves
        .iter()
        .flat_map(|wave| &wave.specs)
        .find(|spec| {
            spec.spec_id.as_str() == "AC-MULTI"
                && spec.blocks.iter().any(|label| label == legacy_bind)
        })
        .expect("planned sibling target");
    assert!(planned_target.tasks.iter().any(|task| {
        task.task_ref == "T-01" && task.blocks.iter().any(|label| label == legacy_bind)
    }));
    let primary = planned_roadmap
        .in_progress
        .iter()
        .find(|entry| entry.run_id.as_ref().map(|r| r.as_str()) == Some(run_a.run.run_id.as_str()))
        .unwrap();
    assert!(!primary.blocks.iter().any(|label| label == legacy_bind));
    assert!(!primary.tasks[0]
        .blocks
        .iter()
        .any(|label| label == legacy_bind));
}

#[test]
fn seam_roadmap_query_waves_late_producer_checkout_sync() {
    let fx = MultiRunFixture::new("roadmap-r16-late");
    let multi_root = &fx.root;
    fs::write(
        multi_root.join("docs/milestones/AC-ABSENT.md"),
        MULTI_ARC_SOURCE.replace("AC-ARC", "AC-ABSENT"),
    )
    .unwrap();
    let wrong_absent = fx.start_wrong_run("AC-ABSENT", true);
    let late_checkout = multi_root.join("late-target");
    git_ok(
        multi_root,
        &[
            "worktree",
            "add",
            "-b",
            "late-target",
            late_checkout.to_str().unwrap(),
        ],
    );
    let _ = write_profile(&late_checkout, "multi-p.yaml", MULTI_PROFILE_YAML);
    fs::write(
        late_checkout.join("docs/milestones/AC-ABSENT.md"),
        MULTI_ARC_SOURCE.replace("AC-ARC", "AC-ABSENT"),
    )
    .unwrap();
    fs::write(
        multi_root.join("docs/milestones/AC-LATE.md"),
        "---\nid: AC-LATE\ntitle: Late consumer\nstatus: planned\nrepositories: [{name: late, path: late-target}]\n---\n### task: T-01\n```yaml\ntask_ref: T-01\ndepends_on: ['late/AC-ABSENT:T-01']\nscope: [src/late/**]\nacceptance_criteria: [ok]\n```\n",
    ).unwrap();
    let late_consumer = start_run(
        &fx.rw,
        StartReq {
            spec_path: Some("docs/milestones/AC-LATE.md".to_owned()),
            run_name: Some(RunName::new("late-consumer").unwrap()),
            workflow: Some(fx.prof.clone()),
            worktree: true,
            ..StartReq::default()
        },
    )
    .unwrap();
    let late_graph = reader_for(&fx.cfg)
        .load_run_graph(&late_consumer.run.run_id)
        .unwrap()
        .unwrap();
    assert_eq!(
        late_graph.dependencies[0].depends_on_run_id.as_str(),
        "AC-ABSENT"
    );
    let late_producer = start_run(
        &fx.rw,
        StartReq {
            spec_path: Some("docs/milestones/AC-ABSENT.md".to_owned()),
            run_name: Some(RunName::new("late-producer").unwrap()),
            workflow: Some(fx.prof.clone()),
            worktree_path: Some(late_checkout),
            ..StartReq::default()
        },
    )
    .unwrap();
    for sync in [false, true] {
        if sync {
            fx.rw
                .execute(StateCommand::Sync(acdd_state::usecases::SyncReq {
                    run: Some(late_consumer.run.run_id.to_string()),
                    rebind_workflow: false,
                    rebind_base: false,
                }))
                .unwrap();
            let graph = reader_for(&fx.cfg)
                .load_run_graph(&late_consumer.run.run_id)
                .unwrap()
                .unwrap();
            assert_eq!(
                graph.dependencies[0].depends_on_run_id,
                late_producer.run.run_id
            );
        }
        let StateQueryOutput::Roadmap(roadmap) = fx
            .ro
            .query(StateQuery::Roadmap(RoadmapReq {
                include_tasks: true,
                ..RoadmapReq::default()
            }))
            .unwrap()
        else {
            panic!("expected roadmap");
        };
        for (run, expected) in [(&late_producer, true), (&wrong_absent, false)] {
            let row = roadmap
                .in_progress
                .iter()
                .find(|row| {
                    row.run_id.as_ref().map(|r| r.as_str()) == Some(run.run.run_id.as_str())
                })
                .unwrap();
            assert_eq!(
                row.blocks.contains(&"AC-LATE:T-01".to_owned()),
                expected,
                "spec block, sync={sync}"
            );
            assert_eq!(
                row.tasks[0].blocks.contains(&"AC-LATE:T-01".to_owned()),
                expected,
                "task block, sync={sync}"
            );
        }
    }
}

#[test]
fn seam_next_recursive_ready_gates_in_nested_parallel_tasks() {
    use acdd_state::harness::RunHarness;
    use acdd_state::types::{IsolationMode, NodeStatus};

    let tmp = make_temp_dir("next-nested-par");
    let root = tmp.path();
    let _ = init_git_repo(root, "main");
    write_spec(
        root,
        "docs/milestones/AC-200-par.md",
        "---\nid: AC-200\ntitle: Nested Parallel Next\nstatus: planned\n---\n### task: T-01\n```yaml\ntask_ref: T-01\nscope: [crates/a/**]\nacceptance_criteria: [ok]\n```\n### task: T-02\n```yaml\ntask_ref: T-02\nscope: [crates/b/**]\nacceptance_criteria: [ok]\n```\n",
    );
    let par_wf = write_profile(
        root,
        "par-next.yaml",
        "version: 2\ninherit: none\nagents:\n  builder: { mode: subagent }\n  reviewer: { mode: subagent }\ncommands:\n  test: { command: \"true\", test_filter: \"--filter {test}\" }\n  build_check: { command: \"true\" }\n  verify_all: { command: \"true\" }\ngates:\n  - id: tasks\n    swarm:\n      over: spec.tasks\n      gates:\n        - id: build\n          agent: builder\n          proof: none\n          save: none\n          pass: review\n        - id: review\n          mode: parallel\n          pass: deliver\n          gates:\n            - id: impl_review\n              agent: reviewer\n              proof: none\n              save: readonly\n            - id: sub\n              mode: parallel\n              gates:\n                - id: arch_review\n                  agent: reviewer\n                  proof: none\n                  save: readonly\n                - id: sec_review\n                  agent: reviewer\n                  proof: none\n                  save: readonly\n        - id: deliver\n          agent: reviewer\n          proof: none\n          save: none\n          need: [review]\n  - id: verify\n    proof: none\n    save: none\n    need: [tasks.deliver]\n",
    );
    git_commit_all(root, "init nested parallel fixture");

    let cfg = base_config(root);
    let (_, provider) = build_provider_with_mock(&cfg.modules);
    let rw = StateEngine::open(cfg.clone(), provider.clone()).unwrap();
    let ro = StateQueryEngine::open_read_only(cfg.clone(), provider.clone()).unwrap();
    let started = start_run(
        &rw,
        StartReq {
            spec_path: Some("docs/milestones/AC-200-par.md".to_owned()),
            run_name: Some(RunName::new("AC-200").unwrap()),
            workflow: Some(par_wf),
            worktree: true,
            ..StartReq::default()
        },
    )
    .unwrap();
    let run_id = started.run.run_id.as_str();
    let query_next = |engine: &StateQueryEngine, rid: &str| match engine
        .query(StateQuery::Next(NextReq {
            run: Some(rid.to_owned()),
            ..NextReq::default()
        }))
        .unwrap()
    {
        StateQueryOutput::Next(n) => n,
        other => panic!("expected Next, got {other:?}"),
    };

    // 1. Initial Ready tasks expose their entry leaf gates.
    let n0 = query_next(&ro, run_id);
    assert_eq!(n0.ready_cursors, vec!["T-01.build", "T-02.build"]);
    assert_eq!(n0.ready_gates.len(), 2);

    // 2. Completing T-01.build puts T-01 InProgress and activates nested depth-2 parallel review.
    submit_pass(&rw, run_id, "T-01.build", "b1");
    let n1 = query_next(&ro, run_id);
    assert_eq!(
        n1.ready_cursors,
        vec![
            "T-01.review.impl_review",
            "T-01.review.sub.arch_review",
            "T-01.review.sub.sec_review",
            "T-02.build",
        ]
    );
    let gate_cursors: Vec<&str> = n1.ready_gates.iter().map(|g| g.cursor.as_str()).collect();
    assert_eq!(gate_cursors, n1.ready_cursors);

    // 3. Claiming one sibling leaves remaining Ready siblings visible, and concurrent sibling claim
    //    in the same worktree succeeds without TASK_SCOPE_CONFLICT.
    let c_impl = claim_node(
        &rw,
        run_id,
        "T-01.review.impl_review",
        "r1",
        None,
        false,
        false,
        None,
    )
    .expect("first readonly parallel sibling claim succeeds");
    let n2 = query_next(&ro, run_id);
    assert_eq!(
        n2.ready_cursors,
        vec![
            "T-01.review.sub.arch_review",
            "T-01.review.sub.sec_review",
            "T-02.build",
        ]
    );
    let c_arch = claim_node(
        &rw,
        run_id,
        "T-01.review.sub.arch_review",
        "r2",
        None,
        false,
        false,
        None,
    )
    .expect("concurrent readonly parallel sibling claim in same worktree must succeed");
    assert_eq!(c_arch.worktree, c_impl.worktree);
    let n3 = query_next(&ro, run_id);
    assert_eq!(
        n3.ready_cursors,
        vec!["T-01.review.sub.sec_review", "T-02.build"]
    );

    // 4. Settled ancestor & InPlace isolation matrices via fast in-memory snapshots.
    let base_snap = reader_for(&cfg)
        .load_run_graph(&started.run.run_id)
        .unwrap()
        .unwrap();
    for settled in [
        NodeStatus::Cancelled,
        NodeStatus::Completed,
        NodeStatus::Escalated,
    ] {
        let mut settled_snap = base_snap.clone();
        settled_snap
            .nodes
            .iter_mut()
            .find(|n| n.node_id.as_str() == "task:T-01:review.sub")
            .unwrap()
            .status = settled;
        let harness = RunHarness::in_memory().unwrap();
        harness.seed_run(&settled_snap).unwrap();
        let next_settled = match acdd_state::usecases::queries::execute_query(
            &cfg,
            harness.reader(),
            &provider,
            StateQuery::Next(NextReq {
                run: Some(run_id.to_owned()),
                ..NextReq::default()
            }),
        )
        .unwrap()
        {
            StateQueryOutput::Next(n) => n,
            other => panic!("expected Next, got {other:?}"),
        };
        assert!(
            !next_settled
                .ready_cursors
                .iter()
                .any(|c| c.contains("review.sub.")),
            "settled ancestor ({settled}) must exclude descendant ready gates: {:?}",
            next_settled.ready_cursors
        );
    }

    let mut ip_snap = base_snap;
    ip_snap.run.isolation = IsolationMode::InPlace;
    for n in &mut ip_snap.nodes {
        n.isolation = IsolationMode::InPlace;
    }
    ip_snap
        .nodes
        .iter_mut()
        .find(|n| n.node_id.as_str() == "root:verify")
        .unwrap()
        .status = NodeStatus::Ready;
    // With T-01.review.impl_review InProgress in InPlace mode, parallel sibling sec_review stays
    // ready while unrelated root:verify outside the parallel container is withheld.
    let ip_harness = RunHarness::in_memory().unwrap();
    ip_harness.seed_run(&ip_snap).unwrap();
    let next_ip = match acdd_state::usecases::queries::execute_query(
        &cfg,
        ip_harness.reader(),
        &provider,
        StateQuery::Next(NextReq {
            run: Some(run_id.to_owned()),
            ..NextReq::default()
        }),
    )
    .unwrap()
    {
        StateQueryOutput::Next(n) => n,
        other => panic!("expected Next, got {other:?}"),
    };
    assert!(
        next_ip
            .ready_cursors
            .iter()
            .any(|c| c == "T-01.review.sub.sec_review"),
        "in_place parallel sibling must remain ready: {:?}",
        next_ip.ready_cursors
    );
    assert!(
        !next_ip.ready_cursors.iter().any(|c| c == "verify"),
        "in_place with active parallel gate must withhold unrelated non-parallel Ready gate: {:?}",
        next_ip.ready_cursors
    );

    // Conversely, an active unrelated InProgress gate outside the parallel container withholds
    // T-01.review.sub.sec_review under InPlace isolation.
    for (nid, status) in [
        ("task:T-01:review.impl_review", NodeStatus::Ready),
        ("task:T-01:review.sub.arch_review", NodeStatus::Ready),
        ("root:verify", NodeStatus::InProgress),
    ] {
        ip_snap
            .nodes
            .iter_mut()
            .find(|n| n.node_id.as_str() == nid)
            .unwrap()
            .status = status;
    }
    let ip_blocked_harness = RunHarness::in_memory().unwrap();
    ip_blocked_harness.seed_run(&ip_snap).unwrap();
    let next_ip_blocked = match acdd_state::usecases::queries::execute_query(
        &cfg,
        ip_blocked_harness.reader(),
        &provider,
        StateQuery::Next(NextReq {
            run: Some(run_id.to_owned()),
            ..NextReq::default()
        }),
    )
    .unwrap()
    {
        StateQueryOutput::Next(n) => n,
        other => panic!("expected Next, got {other:?}"),
    };
    assert!(
        !next_ip_blocked
            .ready_cursors
            .iter()
            .any(|c| c == "T-01.review.sub.sec_review"),
        "in_place with unrelated InProgress gate must withhold non-parallel Ready gates: {:?}",
        next_ip_blocked.ready_cursors
    );
}

#[test]
fn seam_roadmap_lazy_overlay_and_current_only_malformed_worktree_isolation() {
    let fx = MultiRunFixture::new("roadmap-lazy-overlay");
    let multi_root = &fx.root;
    fs::write(
        multi_root.join("docs/milestones/AC-UNREL.md"),
        MULTI_ARC_SOURCE.replace("AC-ARC", "AC-UNREL"),
    )
    .unwrap();
    git_commit_all(multi_root, "add AC-UNREL before sibling checkout");

    let run_unrel = start_run(
        &fx.rw,
        StartReq {
            spec_path: Some("docs/milestones/AC-UNREL.md".to_owned()),
            run_name: Some(RunName::new("run-unrel").unwrap()),
            workflow: Some(fx.prof.clone()),
            in_place: false,
            worktree: true,
            ..StartReq::default()
        },
    )
    .unwrap();
    let wt_unrel = PathBuf::from(run_unrel.run.worktree.as_deref().unwrap());

    // Remove AC-UNREL from primary root so it exists only on the sibling worktree,
    // and keep a dependency-free local active run on primary root.
    fs::remove_file(multi_root.join("docs/milestones/AC-UNREL.md")).unwrap();
    git_commit_all(multi_root, "remove AC-UNREL from primary root");

    let run_local = start_run(
        &fx.rw,
        StartReq {
            spec_path: Some("docs/milestones/AC-ARC.md".to_owned()),
            run_name: Some(RunName::new("run-local").unwrap()),
            workflow: Some(fx.prof.clone()),
            in_place: true,
            worktree: false,
            ..StartReq::default()
        },
    )
    .unwrap();

    // Corrupt acdd.yaml on the unrelated sibling worktree.
    fs::write(wt_unrel.join("acdd.yaml"), "specs: [unclosed").unwrap();

    // Unscoped roadmap fails closed on the sibling worktree's malformed acdd.yaml,
    // whereas --current-only isolates discovery + overlay and succeeds cleanly.
    let unscoped_err = roadmap_query_err(&fx.ro, RoadmapReq::default());
    assert_eq!(unscoped_err.code, ErrorCode::WorkflowSchemaInvalid);

    let current_only_resp = roadmap_query(
        &fx.ro,
        RoadmapReq {
            current_only: true,
            ..RoadmapReq::default()
        },
    );
    let local_entry = current_only_resp
        .in_progress
        .iter()
        .find(|e| e.run_id.as_ref().map(|r| r.as_str()) == Some(run_local.run.run_id.as_str()))
        .expect("local active run included under --current-only");
    assert!(
        local_entry.tasks.is_empty(),
        "default roadmap without include_tasks skips task projection"
    );

    let with_tasks = roadmap_query(
        &fx.ro,
        RoadmapReq {
            current_only: true,
            include_tasks: true,
            ..RoadmapReq::default()
        },
    );
    let local_with_tasks = with_tasks
        .in_progress
        .iter()
        .find(|e| e.run_id.as_ref().map(|r| r.as_str()) == Some(run_local.run.run_id.as_str()))
        .expect("local active run included with tasks");
    assert_eq!(local_with_tasks.tasks.len(), 1);
    assert_eq!(local_with_tasks.tasks[0].task_ref, "T-01");
}
