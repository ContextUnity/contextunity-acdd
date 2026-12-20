use super::*;

#[test]
fn seam_roadmap_query_waves_missing_db_base_waves_overlay_detail() {
    let tmp = make_temp_dir("roadmap-seam");
    let root = tmp.path();
    write_spec(root, "docs/milestones/archive/AC-000-arch.md",
    "---\nid: AC-000\ntitle: Archived Base\nstatus: completed\ndepends_on: [AC-900, \"AC-900:\"]\n---\n### task: T-01\n```yaml\ntask_ref: T-01\nscope: [crates/arch/**]\nstatus: completed\nacceptance_criteria: [done]\n```\n### task: T-02\n```yaml\ntask_ref: T-02\nscope: [crates/arch2/**]\nstatus: cancelled\nacceptance_criteria: [dropped]\n```\n",
);
    fs::write(
    root.join("docs/milestones/AC-001-core.md"),
    "---\nid: AC-001\ntitle: Core Ready\nstatus: planned\ndepends_on: [AC-000]\n---\n### task: T-01\n```yaml\ntask_ref: T-01\nscope: [crates/shared/**]\nacceptance_criteria: [ok]\n```\n",
)
.unwrap();
    fs::write(
    root.join("docs/milestones/AC-002-overlap.md"),
    "---\nid: AC-002\ntitle: Overlap Ready\nstatus: planned\n---\n### task: T-01\n```yaml\ntask_ref: T-01\nscope: [crates/shared/sub/**]\nacceptance_criteria: [ok]\n```\n",
)
.unwrap();
    write_spec(root, "docs/plans/PLAN-001-mid.md",
    "---\nid: PLAN-001\ntitle: Mid Plan\ndoc_type: plan\nstatus: planned\ndepends_on: [AC-001]\n---\n### task: T-01\n```yaml\ntask_ref: T-01\nscope: [crates/plan/**]\nacceptance_criteria: [ok]\n```\n",
);
    fs::write(
    root.join("docs/milestones/AC-003-leaf.md"),
    "---\nid: AC-003\ntitle: Leaf Spec\nstatus: planned\ndepends_on: [PLAN-001]\n---\n### task: T-01\n```yaml\ntask_ref: T-01\ndepends_on: [\"PLAN-001:T-01\"]\nscope: [crates/leaf/**]\nacceptance_criteria: [ok]\n```\n### task: T-02\n```yaml\ntask_ref: T-02\ndepends_on: [\"PLAN-001:T-01\"]\nscope: [crates/leaf/sub/**]\nacceptance_criteria: [ok]\n```\n",
)
.unwrap();

    let mut cfg = base_config(root);
    cfg.spec_collections
        .insert("plans".to_owned(), plans_collection_cfg());
    let (_, provider) = build_provider_with_mock(&cfg.modules);

    // 1. Missing state.sqlite: query succeeds read-only and never creates state.sqlite.
    let ro_engine = StateQueryEngine::open_read_only(cfg.clone(), provider.clone()).unwrap();
    let db_path = cfg.resolved_state_db_path().0;
    assert!(!db_path.exists());

    let base_resp = roadmap_query(&ro_engine, RoadmapReq::default());
    assert!(
        !db_path.exists(),
        "Roadmap query must never create state.sqlite"
    );
    assert!(!base_resp.warnings.iter().any(|w| w.contains("AC-900:")));
    assert_eq!(base_resp.archived_count, 1);
    assert!(base_resp.archived.is_empty());
    assert_eq!(base_resp.waves.len(), 3);
    assert_eq!(base_resp.waves[0].specs.len(), 2);
    // AC-001 unblocks PLAN-001 and AC-003 -> ranked before AC-002 (0 unblocks).
    assert_eq!(base_resp.waves[0].specs[0].spec_id.as_str(), "AC-001");
    assert_eq!(base_resp.waves[0].specs[0].unblocks_specs, 2);
    assert!(!base_resp.waves[0].specs[0].parallel_safe);
    assert_eq!(base_resp.waves[0].specs[0].scope_overlaps, vec!["AC-002"]);
    assert_eq!(base_resp.waves[0].specs[0].depends_on[0].status, "archived");
    assert!(base_resp.waves[0].specs[0].depends_on[0].satisfied);
    assert_eq!(base_resp.waves[0].specs[1].spec_id.as_str(), "AC-002");
    assert_eq!(base_resp.waves[1].specs[0].spec_id.as_str(), "PLAN-001");
    assert_eq!(base_resp.waves[1].specs[0].spec, "plans");
    assert_eq!(base_resp.waves[2].specs[0].spec_id.as_str(), "AC-003");

    // 2. Overlay an active run for AC-004 and run table-driven filter matrix.
    fs::write(
    root.join("docs/milestones/AC-004-active.md"),
    "---\nid: AC-004\ntitle: Active Spec\nstatus: planned\n---\n### task: T-01\n```yaml\ntask_ref: T-01\nscope: [crates/active/**]\nacceptance_criteria: [ok]\n```\n",
)
.unwrap();
    let bound_p = write_profile(
    root,
    "roadmap-bound.yaml",
    "version: 2\ninherit: base\ncommands:\n  test: { command: \"true\", test_filter: \"--filter {test}\" }\n  build_check: { command: \"true\" }\n  verify_all: { command: \"true\" }\ngates:\n  - id: tasks\n    swarm:\n      over: spec.tasks\n      gates:\n        - id: build\n          proof: none\n  - id: handoff\n    proof: none\n    need: [tasks.build]\n    save:\n      handoff: { archive: true, prune: true }\n",
);
    let rw_engine = StateEngine::open(cfg.clone(), provider.clone()).unwrap();
    let started = start_run(
        &rw_engine,
        StartReq {
            spec_path: Some("docs/milestones/AC-004-active.md".to_owned()),
            workflow: Some(bound_p),
            in_place: true,
            ..StartReq::default()
        },
    )
    .unwrap();

    struct RoadmapCase<'a> {
        label: &'a str,
        req: RoadmapReq,
        expect_in_progress: usize,
        expect_waves: usize,
        expect_archived: usize,
    }
    let cases = [
        RoadmapCase {
            label: "include_archived",
            req: RoadmapReq {
                archived: true,
                ..RoadmapReq::default()
            },
            expect_in_progress: 1,
            expect_waves: 3,
            expect_archived: 1,
        },
        RoadmapCase {
            label: "ready_only",
            req: RoadmapReq {
                ready_only: true,
                ..RoadmapReq::default()
            },
            expect_in_progress: 0,
            expect_waves: 1,
            expect_archived: 0,
        },
        RoadmapCase {
            label: "active_only",
            req: RoadmapReq {
                active_only: true,
                ..RoadmapReq::default()
            },
            expect_in_progress: 1,
            expect_waves: 0,
            expect_archived: 0,
        },
        RoadmapCase {
            label: "collection_plans",
            req: RoadmapReq {
                spec: Some("plans".to_owned()),
                ..RoadmapReq::default()
            },
            expect_in_progress: 0,
            expect_waves: 1,
            expect_archived: 0,
        },
        RoadmapCase {
            label: "archived_spec_detail",
            req: RoadmapReq {
                spec_id: Some(acdd_core::contracts::ids::SpecId::new("AC-000").unwrap()),
                ..RoadmapReq::default()
            },
            expect_in_progress: 0,
            expect_waves: 0,
            expect_archived: 1,
        },
    ];
    for case in cases {
        let resp = match ro_engine.query(StateQuery::Roadmap(case.req)).unwrap() {
            StateQueryOutput::Roadmap(r) => r,
            other => panic!("{}: unexpected {other:?}", case.label),
        };
        assert_eq!(
            resp.in_progress.len(),
            case.expect_in_progress,
            "{}",
            case.label
        );
        assert_eq!(resp.waves.len(), case.expect_waves, "{}", case.label);
        assert_eq!(resp.archived.len(), case.expect_archived, "{}", case.label);
        assert_eq!(resp.archived_count, 1, "{}", case.label);
    }

    // 3. Task drill-down on AC-003 verifies cross-spec deps + intra-wave scope overlaps.
    let detail = roadmap_query(
        &ro_engine,
        RoadmapReq {
            spec_id: Some(acdd_core::contracts::ids::SpecId::new("AC-003").unwrap()),
            ..RoadmapReq::default()
        },
    );
    let ac3 = &detail.waves[0].specs[0];
    assert_eq!(ac3.tasks.len(), 2);
    assert_eq!(ac3.tasks[0].depends_on[0].raw, "PLAN-001:T-01");
    assert_eq!(ac3.tasks[0].depends_on[0].status, "planned");
    assert_eq!(ac3.tasks[0].scope_overlaps, vec!["T-02"]);
    assert_eq!(ac3.tasks[1].scope_overlaps, vec!["T-01"]);
    clear_run(&rw_engine, started.run.run_id.as_str());

    // 3b. Archived spec detail preserves cancelled task and real depends_on.
    let arch_detail = roadmap_query(
        &ro_engine,
        RoadmapReq {
            spec_id: Some(acdd_core::contracts::ids::SpecId::new("AC-000").unwrap()),
            ..RoadmapReq::default()
        },
    );
    assert!(arch_detail.warnings.iter().any(|w| w.contains("AC-900:")));
    let ac0 = &arch_detail.archived[0];
    assert_eq!(ac0.depends_on[0].raw, "AC-900");
    assert_eq!(ac0.depends_on[0].status, "missing");
    assert_eq!(ac0.tasks[0].status, "completed");
    assert_eq!(ac0.tasks[1].status, "cancelled");
}

#[test]
fn seam_roadmap_query_waves_cross_worktree_dedup() {
    // 4. Cross-worktree discovery + silent identical dedup + divergence warnings + current_only.
    let wt_tmp = make_temp_dir("roadmap-worktrees");
    let main_root = wt_tmp.path();
    fs::create_dir_all(main_root.join("docs/milestones")).unwrap();
    fs::write(
    main_root.join("docs/milestones/AC-001-shared.md"),
    "---\nid: AC-001\ntitle: Shared Main\nstatus: planned\n---\n### task: T-01\n```yaml\ntask_ref: T-01\nscope: [crates/a/**]\nacceptance_criteria: [ok]\n```\n",
)
.unwrap();
    fs::write(
    main_root.join("docs/milestones/AC-011-identical.md"),
    "---\nid: AC-011\ntitle: Identical\nstatus: planned\n---\n### task: T-01\n```yaml\ntask_ref: T-01\nscope: [crates/b/**]\nacceptance_criteria: [ok]\n```\n",
)
.unwrap();
    let _ = init_git_repo(main_root, "main");
    git_commit_all(main_root, "init");
    let (_, provider) = build_provider_with_mock(&base_config(main_root).modules);
    let feat_wt = main_root.join(".worktrees/feat-x");
    git_ok(
        main_root,
        &["worktree", "add", "-b", "feat-x", feat_wt.to_str().unwrap()],
    );
    fs::write(
    feat_wt.join("docs/milestones/AC-010-sec.md"),
    "---\nid: AC-010\ntitle: Secondary Only\nstatus: planned\n---\n### task: T-01\n```yaml\ntask_ref: T-01\nscope: [crates/c/**]\nacceptance_criteria: [ok]\n```\n",
)
.unwrap();
    fs::write(
    feat_wt.join("docs/milestones/AC-014-sec-active.md"),
    "---\nid: AC-014\ntitle: Secondary Active\nstatus: active\n---\n### task: T-01\n```yaml\ntask_ref: T-01\nscope: [crates/c/**]\nacceptance_criteria: [ok]\n```\n",
)
.unwrap();
    fs::write(
    feat_wt.join("docs/milestones/AC-001-shared.md"),
    "---\nid: AC-001\ntitle: Diverged In Feat\nstatus: active\n---\n### task: T-01\n```yaml\ntask_ref: T-01\nscope: [crates/a/**]\nacceptance_criteria: [ok]\n```\n",
)
.unwrap();
    fs::create_dir_all(feat_wt.join("docs/milestones/archive")).unwrap();
    fs::write(
    feat_wt.join("docs/milestones/archive/AC-012-sib-arch.md"),
    "---\nid: AC-012\ntitle: Sibling Only Archive\nstatus: completed\n---\n### task: T-01\n```yaml\ntask_ref: T-01\nscope: [crates/s/**]\nstatus: completed\nacceptance_criteria: [ok]\n```\n",
)
.unwrap();
    fs::write(
    main_root.join("docs/milestones/AC-013-uses-sib-arch.md"),
    "---\nid: AC-013\ntitle: Depends On Sibling Archive\nstatus: planned\ndepends_on: [AC-012]\n---\n### task: T-01\n```yaml\ntask_ref: T-01\nscope: [crates/s2/**]\nacceptance_criteria: [ok]\n```\n",
)
.unwrap();
    fs::write(
        main_root.join("docs/milestones/AC-015-uses-sibling.md"),
        "---\nid: AC-015\ntitle: Sibling dependency\nstatus: planned\ndepends_on: [AC-010]\n---\n### task: T-01\n```yaml\ntask_ref: T-01\nscope: [crates/x/**]\nacceptance_criteria: [ok]\n```\n",
    ).unwrap();

    let wt_cfg = base_config(main_root);
    let wt_engine = StateQueryEngine::open_read_only(wt_cfg, provider.clone()).unwrap();
    let query_cross_worktree = || {
        roadmap_query(
            &wt_engine,
            RoadmapReq {
                archived: true,
                ..RoadmapReq::default()
            },
        )
    };
    let uncommitted = query_cross_worktree();
    let sibling_dep = uncommitted
        .waves
        .iter()
        .flat_map(|wave| &wave.specs)
        .find(|spec| spec.spec_id.as_str() == "AC-015")
        .unwrap();
    assert_eq!(sibling_dep.depends_on[0].status, "planned");
    assert!(uncommitted
        .archived
        .iter()
        .any(|spec| spec.spec_id.as_str() == "AC-012"));
    let blocked = uncommitted
        .waves
        .iter()
        .find(|wave| wave.wave == 1)
        .unwrap()
        .specs
        .iter()
        .find(|spec| spec.spec_id.as_str() == "AC-013")
        .unwrap();
    assert_eq!(blocked.depends_on[0].status, "missing");
    assert!(!blocked.depends_on[0].satisfied);
    git_ok(
        &feat_wt,
        &["add", "docs/milestones/archive/AC-012-sib-arch.md"],
    );
    git_ok(&feat_wt, &["commit", "-m", "Commit sibling archive"]);
    // Archived copies with different digests must report divergence.
    fs::create_dir_all(main_root.join("docs/milestones/archive")).unwrap();
    fs::write(
        main_root.join("docs/milestones/archive/AC-012-sib-arch.md"),
        "---\nid: AC-012\ntitle: Sibling Archive In Main With Different Digest\nstatus: completed\n---\n### task: T-01\n```yaml\ntask_ref: T-01\nscope: [crates/s/**]\nstatus: completed\nacceptance_criteria: [ok]\n```\n",
    )
    .unwrap();
    git_ok(
        main_root,
        &["add", "docs/milestones/archive/AC-012-sib-arch.md"],
    );
    git_ok(main_root, &["commit", "-m", "Commit archive in main"]);
    fs::write(
        feat_wt.join("docs/milestones/AC-012-planned.md"),
        "---\nid: AC-012\ntitle: Uncommitted sibling copy\nstatus: planned\n---\n### task: T-01\n```yaml\ntask_ref: T-01\nscope: [crates/s/**]\nacceptance_criteria: [ok]\n```\n",
    ).unwrap();
    let cross_resp = query_cross_worktree();
    let all_w0: Vec<_> = cross_resp.waves[0].specs.iter().collect();
    assert_eq!(
        all_w0
            .iter()
            .filter(|s| s.spec_id.as_str() == "AC-011")
            .count(),
        1
    );
    assert!(
        !all_w0.iter().any(|s| s.spec_id.as_str() == "AC-010"),
        "Inactive planned spec in secondary worktree must not overlay onto main"
    );
    let ac14 = all_w0
        .iter()
        .find(|s| s.spec_id.as_str() == "AC-014")
        .expect("AC-014 active in secondary worktree visible from main");
    assert_eq!(ac14.source_worktree.as_deref(), Some(".worktrees/feat-x"));
    let ac01 = all_w0
        .iter()
        .find(|s| s.spec_id.as_str() == "AC-001")
        .unwrap();
    assert_eq!(ac01.divergence.len(), 2);
    assert!(cross_resp.warnings.iter().any(|w| w.contains("AC-001")));
    assert!(cross_resp
        .warnings
        .iter()
        .any(|w| w.contains("AC-012") && w.contains("diverges")));
    let ac13 = all_w0
        .iter()
        .find(|s| s.spec_id.as_str() == "AC-013")
        .expect("AC-013 unblocked by sibling-only archive AC-012");
    assert_eq!(ac13.depends_on[0].status, "archived");
    assert!(ac13.depends_on[0].satisfied);

    let cur_resp = roadmap_query(
        &wt_engine,
        RoadmapReq {
            current_only: true,
            ..RoadmapReq::default()
        },
    );
    assert!(!cur_resp.waves[0]
        .specs
        .iter()
        .any(|s| s.spec_id.as_str() == "AC-010"));
    assert!(!cur_resp.waves[0]
        .specs
        .iter()
        .any(|s| s.spec_id.as_str() == "AC-014"));
    assert!(cur_resp.warnings.is_empty());

    let writer_cfg = base_config(main_root);
    let _writer = StateEngine::open(writer_cfg.clone(), provider).unwrap();
    let mut graph = build_rich_graph(
        main_root,
        "run-cleared-archive",
        acdd_state::types::IsolationMode::InPlace,
    );
    graph.run.worktree = None;
    graph.run.run_name = RunName::new("cleared-archive").unwrap();
    let tombstone = sample_tombstone(
        "run-cleared-archive",
        "cleared-archive",
        Some("AC-012"),
        acdd_state::types::TerminalStatus::Cleared,
        None,
    );
    backend_for(&writer_cfg)
        .exec_tx(|tx| {
            tx.insert_run_graph(&graph)?;
            tx.archive_and_prune_run(&empty_preconditions(1), &tombstone)
        })
        .unwrap();
    let cleared = query_cross_worktree();
    let dependency = cleared
        .waves
        .iter()
        .flat_map(|wave| &wave.specs)
        .find(|spec| spec.spec_id.as_str() == "AC-013")
        .unwrap();
    assert_eq!(dependency.depends_on[0].status, "cleared");
    assert!(!dependency.depends_on[0].satisfied);
}

#[test]
fn seam_roadmap_query_waves_active_run_cycles_blockers() {
    // 5. Empty Wave 0, active-run completed task unblocking, missing task blocker, filtered overlap,
    //    disjoint SCC cycles vs downstream blocked spec, and confinement fail-closed.
    let adv_tmp = make_temp_dir("roadmap-adv");
    let adv_root = adv_tmp.path();
    fs::create_dir_all(adv_root.join("docs/milestones")).unwrap();
    fs::create_dir_all(adv_root.join("docs/plans")).unwrap();
    fs::write(
    adv_root.join("docs/milestones/AC-100-active.md"),
    "---\nid: AC-100\ntitle: Active Run\nstatus: planned\n---\n### task: T-01\n```yaml\ntask_ref: T-01\nscope: [crates/a/**]\nacceptance_criteria: [ok]\n```\n### task: T-02\n```yaml\ntask_ref: T-02\ndepends_on: [T-01]\nscope: [crates/b/**]\nacceptance_criteria: [ok]\n```\n",
)
.unwrap();
    fs::write(
    adv_root.join("docs/plans/PLAN-101-unblocked.md"),
    "---\nid: PLAN-101\ntitle: Unblocked By Active Task\ndoc_type: plan\nstatus: planned\nrepositories: [{name: selfws, path: .}]\n---\n### task: T-01\n```yaml\ntask_ref: T-01\ndepends_on: ['selfws/AC-100:T-01']\nscope: [crates/shared/**]\nacceptance_criteria: [ok]\n```\n",
)
.unwrap();
    fs::write(
    adv_root.join("docs/milestones/AC-102-overlap.md"),
    "---\nid: AC-102\ntitle: Overlap Cross Collection\nstatus: planned\n---\n### task: T-01\n```yaml\ntask_ref: T-01\nscope: [crates/shared/sub/**]\nacceptance_criteria: [ok]\n```\n",
)
.unwrap();
    fs::write(
    adv_root.join("docs/milestones/AC-103-missing-dep.md"),
    "---\nid: AC-103\ntitle: Missing Task Blocker\nstatus: planned\ndepends_on: [\"AC-999:T-01\"]\n---\n### task: T-01\n```yaml\ntask_ref: T-01\ndepends_on: [\"AC-999:T-01\"]\nscope: [crates/m/**]\nacceptance_criteria: [ok]\n```\n",
)
.unwrap();
    fs::write(
    adv_root.join("docs/milestones/AC-105-cancelled-dep.md"),
    "---\nid: AC-105\ntitle: Cancelled Target Blocker\nstatus: planned\ndepends_on: [AC-106]\n---\n### task: T-01\n```yaml\ntask_ref: T-01\nscope: [crates/c1/**]\nacceptance_criteria: [ok]\n```\n",
)
.unwrap();
    fs::write(
    adv_root.join("docs/milestones/AC-106-cancelled.md"),
    "---\nid: AC-106\ntitle: Cancelled Spec\nstatus: cancelled\ncancellation_reason: obsolete\n---\n### task: T-01\n```yaml\ntask_ref: T-01\nscope: [crates/c2/**]\nacceptance_criteria: [ok]\n```\n",
)
.unwrap();
    // Disjoint cycles (CYC-1 <-> CYC-2, CYC-3 <-> CYC-4) + downstream AC-104 -> CYC-1.
    for (id, dep) in [
        ("CYC-1", "CYC-2"),
        ("CYC-2", "CYC-1"),
        ("CYC-3", "CYC-4"),
        ("CYC-4", "CYC-3"),
        ("AC-104", "CYC-1"),
    ] {
        fs::write(
        adv_root.join(format!("docs/milestones/{id}.md")),
        format!("---\nid: {id}\ntitle: {id}\nstatus: planned\ndepends_on: [{dep}]\n---\n### task: T-01\n```yaml\ntask_ref: T-01\nscope: [crates/{id}/**]\nacceptance_criteria: [ok]\n```\n"),
    )
    .unwrap();
    }

    let mut adv_cfg = base_config(adv_root);
    adv_cfg
        .spec_collections
        .insert("plans".to_owned(), plans_collection_cfg());
    let (_, adv_provider) = build_provider_with_mock(&adv_cfg.modules);
    let adv_bound = write_profile(
    adv_root,
    "adv-bound.yaml",
    "version: 2\ninherit: base\ncommands:\n  test: { command: \"true\", test_filter: \"--filter {test}\" }\n  build_check: { command: \"true\" }\n  verify_all: { command: \"true\" }\ngates:\n  - id: tasks\n    swarm:\n      over: spec.tasks\n      gates:\n        - id: build\n          proof: none\n          pass: deliver\n        - id: deliver\n          proof: none\n          need: [build]\n  - id: handoff\n    proof: none\n    need: [tasks.deliver]\n    save:\n      handoff: { archive: true, prune: true }\n",
);
    let adv_rw = StateEngine::open(adv_cfg.clone(), adv_provider.clone()).unwrap();
    let _ = init_git_repo(adv_root, "main");
    git_commit_all(adv_root, "init");
    let adv_run = start_run(
        &adv_rw,
        StartReq {
            spec_path: Some("docs/milestones/AC-100-active.md".to_owned()),
            workflow: Some(adv_bound),
            in_place: true,
            ..StartReq::default()
        },
    )
    .unwrap();
    // Complete T-01.build + T-01.deliver (proof: none) via real claim + submit so task:T-01 is Completed in state.sqlite.
    complete_task_build_deliver(&adv_rw, adv_run.run.run_id.as_str(), "w-adv");

    let adv_ro = StateQueryEngine::open_read_only(adv_cfg.clone(), adv_provider.clone()).unwrap();
    let filtered_plans = roadmap_query(
        &adv_ro,
        RoadmapReq {
            spec: Some("plans".to_owned()),
            ..RoadmapReq::default()
        },
    );
    // Overlap detection ran BEFORE --collection filter: PLAN-101 overlaps AC-102 in Wave 0.
    assert_eq!(filtered_plans.waves[0].wave, 0);
    assert_eq!(
        filtered_plans.waves[0].specs[0].spec_id.as_str(),
        "PLAN-101"
    );
    assert!(!filtered_plans.waves[0].specs[0].parallel_safe);
    assert_eq!(
        filtered_plans.waves[0].specs[0].scope_overlaps,
        vec!["AC-102"]
    );
    // Disjoint SCCs only (AC-104 downstream of CYC-1 is NOT lumped into cycles).
    assert_eq!(
        filtered_plans.cycles,
        vec![
            vec!["CYC-1".to_owned(), "CYC-2".to_owned()],
            vec!["CYC-3".to_owned(), "CYC-4".to_owned()],
        ]
    );

    // AC-103 (missing task blocker) and AC-105 (cancelled target) must be in Wave 1 (NOT Wave 0).
    for blocked_id in ["AC-103", "AC-105"] {
        let blocked_only = roadmap_query(
            &adv_ro,
            RoadmapReq {
                spec_id: Some(acdd_core::contracts::ids::SpecId::new(blocked_id).unwrap()),
                ..RoadmapReq::default()
            },
        );
        assert_eq!(blocked_only.waves.len(), 1, "{blocked_id}");
        assert_eq!(blocked_only.waves[0].wave, 1, "{blocked_id}");
        assert_eq!(
            blocked_only.waves[0].specs[0].status, "planned",
            "{blocked_id}"
        );
        let blocked_ready = roadmap_query(
            &adv_ro,
            RoadmapReq {
                spec_id: Some(acdd_core::contracts::ids::SpecId::new(blocked_id).unwrap()),
                ready_only: true,
                ..RoadmapReq::default()
            },
        );
        assert!(blocked_ready.waves.is_empty(), "{blocked_id}");
    }
    // Equal-priority tie-break: AC-105 and AC-103 both have unblocks=(0,0) in Wave 1 -> AC-105 sorts before AC-103 (spec_id DESC).
    let adv_all = roadmap_query(
        &adv_ro,
        RoadmapReq {
            include_tasks: true,
            ..RoadmapReq::default()
        },
    );
    assert_eq!(
        adv_all.in_progress[0].tasks[0].blocks,
        ["PLAN-101:T-01", "T-02"]
    );
    let w1_ids: Vec<&str> = adv_all
        .waves
        .iter()
        .find(|w| w.wave == 1)
        .unwrap()
        .specs
        .iter()
        .map(|s| s.spec_id.as_str())
        .collect();
    assert_eq!(w1_ids, vec!["AC-105", "AC-104", "AC-103"]);
    assert!(!adv_all.cycles.iter().flatten().any(|id| id == "AC-104"));
    let ac104_detail = roadmap_query(
        &adv_ro,
        RoadmapReq {
            spec_id: Some(acdd_core::contracts::ids::SpecId::new("AC-104").unwrap()),
            ..RoadmapReq::default()
        },
    );
    assert_eq!(ac104_detail.waves.len(), 1);
    assert_eq!(ac104_detail.waves[0].wave, 1);
    assert_eq!(ac104_detail.waves[0].specs[0].depends_on[0].raw, "CYC-1");
    assert!(!ac104_detail.waves[0].specs[0].depends_on[0].satisfied);
    let ac104_ready = roadmap_query(
        &adv_ro,
        RoadmapReq {
            spec_id: Some(acdd_core::contracts::ids::SpecId::new("AC-104").unwrap()),
            ready_only: true,
            ..RoadmapReq::default()
        },
    );
    assert!(ac104_ready.waves.is_empty());

    clear_run(&adv_rw, adv_run.run.run_id.as_str());
}

#[test]
#[cfg(unix)]
fn seam_roadmap_query_waves_confinement_and_escapes() {
    let adv_provider = mock_provider();
    let adv_tmp = make_temp_dir("roadmap-confinement");
    let adv_root = adv_tmp.path();
    fs::create_dir_all(adv_root.join("docs/milestones")).unwrap();
    write_spec(
        adv_root,
        "docs/milestones/AC-CONF.md",
        "---\nid: AC-CONF\ntitle: Confinement Base\nstatus: planned\n---\n### task: T-01\n```yaml\ntask_ref: T-01\nscope: [src/**]\nacceptance_criteria: [ok]\n```\n",
    );
    let adv_ro =
        StateQueryEngine::open_read_only(base_config(adv_root), adv_provider.clone()).unwrap();
    // Confinement fail-closed on symlink escaping workspace root in docs/milestones/ AND in archive/.
    let outside = make_temp_dir("outside-escape");
    fs::write(outside.path().join("secret.md"), "# escaped\n").unwrap();
    let active_link = adv_root.join("docs/milestones/escape.md");
    std::os::unix::fs::symlink(outside.path().join("secret.md"), &active_link).unwrap();
    let err = roadmap_query_err(&adv_ro, RoadmapReq::default());
    assert_eq!(err.code, ErrorCode::SpecSchemaInvalid);
    fs::remove_file(&active_link).unwrap();

    // Also test symlinked archive .md file in a non-Git workspace.
    let arch_tmp = make_temp_dir("archive-symlink");
    let arch_root = arch_tmp.path();
    fs::create_dir_all(arch_root.join("docs/milestones/archive")).unwrap();
    std::os::unix::fs::symlink(
        outside.path().join("secret.md"),
        arch_root.join("docs/milestones/archive/AC-998-escape.md"),
    )
    .unwrap();
    let arch_ro =
        StateQueryEngine::open_read_only(base_config(arch_root), adv_provider.clone()).unwrap();
    let arch_err = roadmap_query_err(&arch_ro, RoadmapReq::default());
    assert_eq!(arch_err.code, ErrorCode::SpecSchemaInvalid);

    // Committed Git mode 120000 symlink in archive/ must also fail closed.
    let git_arch_tmp = make_temp_dir("git-archive-symlink");
    let git_arch_root = git_arch_tmp.path();
    fs::create_dir_all(git_arch_root.join("docs/milestones/archive")).unwrap();
    std::os::unix::fs::symlink(
        outside.path().join("secret.md"),
        git_arch_root.join("docs/milestones/archive/AC-997-escape.md"),
    )
    .unwrap();
    let _ = init_git_repo(git_arch_root, "main");
    git_commit_all(git_arch_root, "committed symlink");
    let git_arch_ro = roadmap_engine(git_arch_root, adv_provider.clone());
    let git_arch_err = roadmap_query_err(&git_arch_ro, RoadmapReq::default());
    assert_eq!(git_arch_err.code, ErrorCode::SpecSchemaInvalid);

    // Untracked symlink under docs/milestones/archive/escape.md in a primary Git repo must also fail closed.
    let git_untracked_tmp = make_temp_dir("git-untracked-archive-symlink");
    let git_untracked_root = git_untracked_tmp.path();
    fs::create_dir_all(git_untracked_root.join("docs/milestones/archive")).unwrap();
    fs::write(
    git_untracked_root.join("docs/milestones/AC-995.md"),
    "---\nid: AC-995\ntitle: Ok\nstatus: planned\n---\n### task: T-01\n```yaml\ntask_ref: T-01\nscope: [src/**]\nacceptance_criteria: [ok]\n```\n",
)
.unwrap();
    let _ = init_git_repo(git_untracked_root, "main");
    git_commit_all(git_untracked_root, "base");
    std::os::unix::fs::symlink(
        outside.path().join("secret.md"),
        git_untracked_root.join("docs/milestones/archive/escape.md"),
    )
    .unwrap();
    let git_untracked_ro = roadmap_engine(git_untracked_root, adv_provider.clone());
    let git_untracked_err = roadmap_query_err(&git_untracked_ro, RoadmapReq::default());
    assert_eq!(git_untracked_err.code, ErrorCode::SpecSchemaInvalid);
    fs::remove_file(git_untracked_root.join("docs/milestones/archive/escape.md")).unwrap();

    // Direct .md symlink containing literal '\' in filename inside archive/ must fail closed (disk).
    let backslash_link = git_untracked_root.join("docs/milestones/archive/bad\\name.md");
    std::os::unix::fs::symlink(outside.path().join("secret.md"), &backslash_link).unwrap();
    let backslash_err = roadmap_query_err(&git_untracked_ro, RoadmapReq::default());
    assert_eq!(backslash_err.code, ErrorCode::SpecSchemaInvalid);
    assert!(
        backslash_err.message.contains("bad\\name.md"),
        "expected bad\\name.md in error, got: {}",
        backslash_err.message
    );
    fs::remove_file(&backslash_link).unwrap();

    // Committed-only (removed from disk) Git mode 120000 symlink named archive/bad\name.md must also fail closed.
    let committed_bs_tmp = make_temp_dir("git-committed-bs-symlink");
    let committed_bs_root = committed_bs_tmp.path();
    fs::create_dir_all(committed_bs_root.join("docs/milestones/archive")).unwrap();
    let committed_bs_link = committed_bs_root.join("docs/milestones/archive/bad\\name.md");
    std::os::unix::fs::symlink(outside.path().join("secret.md"), &committed_bs_link).unwrap();
    let _ = init_git_repo(committed_bs_root, "main");
    git_ok(committed_bs_root, &["add", "-A"]);
    git_ok(
        committed_bs_root,
        &["commit", "-m", "committed backslash symlink"],
    );
    fs::remove_file(&committed_bs_link).unwrap();
    let committed_bs_ro = roadmap_engine(committed_bs_root, adv_provider.clone());
    let committed_bs_err = roadmap_query_err(&committed_bs_ro, RoadmapReq::default());
    assert_eq!(committed_bs_err.code, ErrorCode::SpecSchemaInvalid);
    assert!(
        committed_bs_err.message.contains("bad\\name.md"),
        "expected bad\\name.md in committed error, got: {}",
        committed_bs_err.message
    );

    // Unreadable glob prefix dir surfaces non-NotFound error in SpecConfig::resolve_dirs.
    use std::os::unix::fs::PermissionsExt;
    let locked_dir = git_untracked_root.join("extensions/locked");
    fs::create_dir_all(locked_dir.join("sub/docs")).unwrap();
    fs::set_permissions(&locked_dir, fs::Permissions::from_mode(0o000)).unwrap();
    let deny_effective = fs::read_dir(&locked_dir).is_err();
    let mut glob_cfg = base_config(git_untracked_root);
    glob_cfg.spec_collections.insert(
        "ext".to_owned(),
        acdd_core::config::SpecConfig {
            path: Some("extensions/locked/*/docs".to_owned()),
            ..Default::default()
        },
    );
    let glob_ro = StateQueryEngine::open_read_only(glob_cfg, adv_provider.clone()).unwrap();
    let glob_res = glob_ro.query(StateQuery::Roadmap(RoadmapReq::default()));
    fs::set_permissions(&locked_dir, fs::Permissions::from_mode(0o755)).unwrap();
    if deny_effective {
        let err = glob_res.unwrap_err();
        assert_eq!(err.code, ErrorCode::SpecSchemaInvalid);
    }
}

#[test]
fn seam_roadmap_query_waves_malformed_linked_deps() {
    let adv_provider = mock_provider();

    // Malformed depends_on emits warning & blocks spec without aborting roadmap; repeated linked-ws deps reuse cache.
    let mal_tmp = make_temp_dir("roadmap-malformed-linked");
    let mal_root = mal_tmp.path();
    let link_tmp = make_temp_dir("roadmap-linked-target");
    let link_root = link_tmp.path();
    fs::create_dir_all(mal_root.join("docs/milestones")).unwrap();
    fs::create_dir_all(link_root.join("docs/milestones")).unwrap();
    fs::write(
    link_root.join("acdd.yaml"),
    "roots: [.]\nmodules:\n  code: false\n  docs: false\nspecs:\n  milestones:\n    path: docs/milestones\n    prefixes: [EXT]\n    digits: 3\n",
)
.unwrap();
    fs::write(
    link_root.join("docs/milestones/EXT-001.md"),
    "---\nid: EXT-001\ntitle: External\nstatus: planned\n---\n### task: T-01\n```yaml\ntask_ref: T-01\nscope: [src/**]\nacceptance_criteria: [ok]\n```\n",
)
.unwrap();
    fs::write(
    mal_root.join("docs/milestones/AC-200-bad-dep.md"),
    "---\nid: AC-200\ntitle: Malformed Dep\nstatus: planned\ndepends_on: [\"AC-100:\"]\n---\n### task: T-01\n```yaml\ntask_ref: T-01\nscope: [crates/x/**]\nacceptance_criteria: [ok]\n```\n",
)
.unwrap();
    fs::write(
    mal_root.join("docs/milestones/AC-201-linked.md"),
    "---\nid: AC-201\ntitle: Linked Consumer\nstatus: planned\n---\n### task: T-01\n```yaml\ntask_ref: T-01\ndepends_on: []\nscope: [crates/y1/**]\nacceptance_criteria: [ok]\n```\n### task: T-02\n```yaml\ntask_ref: T-02\ndepends_on: [\"ext/EXT-001:T-01\"]\nscope: [crates/y2/**]\nacceptance_criteria: [ok]\n```\n",
)
.unwrap();
    let mut mal_cfg = base_config(mal_root);
    mal_cfg
        .linked_workspaces
        .insert("ext".to_owned(), link_root.to_path_buf());
    let mal_ro = StateQueryEngine::open_read_only(mal_cfg, adv_provider.clone()).unwrap();
    let mal_resp = roadmap_query(
        &mal_ro,
        RoadmapReq {
            include_tasks: true,
            ..RoadmapReq::default()
        },
    );
    assert!(mal_resp
        .warnings
        .iter()
        .any(|w| w.contains("AC-200") && w.contains("malformed depends_on")));
    assert_eq!(mal_resp.waves.len(), 2);
    assert_eq!(mal_resp.waves[0].wave, 0);
    assert_eq!(mal_resp.waves[0].specs.len(), 1);
    let ac201 = &mal_resp.waves[0].specs[0];
    assert_eq!(ac201.spec_id.as_str(), "AC-201");
    assert_eq!(ac201.tasks[0].task_ref, "T-01");
    assert_eq!(ac201.tasks[0].status, "ready");
    assert_eq!(ac201.tasks[0].wave, 0);
    assert_eq!(ac201.tasks[1].task_ref, "T-02");
    assert_eq!(ac201.tasks[1].status, "planned");
    assert_eq!(ac201.tasks[1].wave, 1);
    assert_eq!(ac201.tasks[1].depends_on[0].status, "planned");
    assert_eq!(mal_resp.waves[1].wave, 1);
    assert_eq!(mal_resp.waves[1].specs.len(), 1);
    let ac200 = &mal_resp.waves[1].specs[0];
    assert_eq!(ac200.spec_id.as_str(), "AC-200");
    assert_eq!(ac200.depends_on[0].status, "invalid");
    let mal_ready_resp = roadmap_query(
        &mal_ro,
        RoadmapReq {
            ready_only: true,
            ..RoadmapReq::default()
        },
    );
    assert_eq!(mal_ready_resp.waves.len(), 1);
    assert_eq!(mal_ready_resp.waves[0].wave, 0);
    assert_eq!(mal_ready_resp.waves[0].specs.len(), 1);
    assert_eq!(mal_ready_resp.waves[0].specs[0].spec_id.as_str(), "AC-201");
}

#[test]
#[cfg(unix)]
fn seam_roadmap_query_waves_archive_symlink_identity_and_non_utf8() {
    let adv_provider = mock_provider();

    let ws_tmp = make_temp_dir("roadmap-r7-git-identity");
    let ws_root = ws_tmp.path();
    let outside = make_temp_dir("roadmap-r7-outside");
    fs::write(outside.path().join("secret.md"), "# outside\n").unwrap();
    fs::create_dir_all(ws_root.join("docs/milestones/archive")).unwrap();
    fs::create_dir_all(ws_root.join("extensions/pkg/docs")).unwrap();
    fs::create_dir_all(ws_root.join("extensions/pkg/examples/archive")).unwrap();
    fs::write(
        ws_root.join("docs/milestones/archive/done.md"),
        "---\nid: AC-DONE\ntitle: Done\nstatus: completed\n---\n### task: T-01\n```yaml\ntask_ref: T-01\nscope: [src/**]\nstatus: completed\nacceptance_criteria: [ok]\n```\n",
    )
    .unwrap();
    fs::write(
        ws_root.join("docs/milestones/archive/ done.md"),
        "---\nid: AC-LEAD\ntitle: Leading Space\nstatus: completed\n---\n### task: T-01\n```yaml\ntask_ref: T-01\nscope: [src/**]\nstatus: completed\nacceptance_criteria: [ok]\n```\n",
    )
    .unwrap();
    // Trailing space ("done.md ") is not a .md file and must NOT alias "done.md".
    fs::write(
        ws_root.join("docs/milestones/archive/done.md "),
        "not valid yaml frontmatter\n",
    )
    .unwrap();
    // Legacy/unparseable frontmatter in archive must NOT emit schema warnings in roadmap.
    fs::write(
        ws_root.join("docs/milestones/archive/legacy_invalid.md"),
        "---\nid: AC-LEGACY\ntitle: Old Milestone\nstatus: completed\nrelated_plans: [docs/plans/old.md]\nstarted_at: 2026-01-01\n---\n",
    )
    .unwrap();
    // Unrelated symlink outside extensions/*/docs/archive/ must be ignored cleanly.
    std::os::unix::fs::symlink(
        outside.path().join("secret.md"),
        ws_root.join("extensions/pkg/examples/archive/escape.md"),
    )
    .unwrap();
    let _ = init_git_repo(ws_root, "main");
    git_commit_all(ws_root, "r7");

    let mut r7_cfg = base_config(ws_root);
    with_ext_collection(&mut r7_cfg, "extensions/*/docs");
    let r7_ro = StateQueryEngine::open_read_only(r7_cfg, adv_provider.clone()).unwrap();
    let r7_resp = roadmap_query(
        &r7_ro,
        RoadmapReq {
            archived: true,
            ..RoadmapReq::default()
        },
    );
    assert_eq!(r7_resp.archived_count, 2);
    let arch_ids: Vec<&str> = r7_resp
        .archived
        .iter()
        .map(|s| s.spec_id.as_str())
        .collect();
    assert_eq!(arch_ids, vec!["AC-DONE", "AC-LEAD"]);
    assert!(
        r7_resp.warnings.is_empty(),
        "unexpected warnings: {:?}",
        r7_resp.warnings
    );
    fs::write(
        ws_root.join("docs/milestones/archive/invalid-utf8.md"),
        [0xff],
    )
    .unwrap();
    git_commit_all(ws_root, "invalid utf8 archive");
    let mixed = roadmap_query(
        &r7_ro,
        RoadmapReq {
            archived: true,
            ..RoadmapReq::default()
        },
    );
    assert_eq!(mixed.archived_count, 2);
    assert!(mixed
        .warnings
        .iter()
        .any(|warning| warning.contains("invalid-utf8.md")));

    // Round 8a: Committed-only symlink AT `docs/milestones/archive` itself fails closed.
    let arch_sym_tmp = make_temp_dir("roadmap-r8-archive-dir-sym");
    let arch_sym_root = arch_sym_tmp.path();
    fs::create_dir_all(arch_sym_root.join("docs/milestones")).unwrap();
    std::os::unix::fs::symlink(
        outside.path(),
        arch_sym_root.join("docs/milestones/archive"),
    )
    .unwrap();
    let _ = init_git_repo(arch_sym_root, "main");
    git_commit_all(arch_sym_root, "archive dir symlink");
    fs::remove_file(arch_sym_root.join("docs/milestones/archive")).unwrap();
    let arch_sym_ro = roadmap_engine(arch_sym_root, adv_provider.clone());
    let arch_sym_err = roadmap_query_err(&arch_sym_ro, RoadmapReq::default());
    assert_eq!(arch_sym_err.code, ErrorCode::SpecSchemaInvalid);
    assert!(
        arch_sym_err.message.contains("archive"),
        "expected 'archive' in error, got: {}",
        arch_sym_err.message
    );

    // Round 8c: Non-UTF-8 byte under constrained glob fails closed.
    let nonutf8_tmp = make_temp_dir("roadmap-r8-nonutf8");
    let nonutf8_root = nonutf8_tmp.path();
    git_index_nonutf8_archive(nonutf8_root, b"extensions/pkg\xff/docs/archive/bad.md");
    let mut nonutf8_cfg = base_config(nonutf8_root);
    with_ext_collection(&mut nonutf8_cfg, "extensions/pkg*/docs");
    assert_eq!(
        roadmap_query_err(
            &StateQueryEngine::open_read_only(nonutf8_cfg, adv_provider.clone()).unwrap(),
            RoadmapReq::default(),
        )
        .code,
        ErrorCode::SpecSchemaInvalid
    );
}
