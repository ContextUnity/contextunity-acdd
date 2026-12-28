use super::*;

fn assert_linked_roadmap_contains(
    linked: &std::path::Path,
    primary: &std::path::Path,
    provider: &std::sync::Arc<acdd_core::ports::CompositeDomainProvider>,
    expected_id: &str,
    context: &str,
) -> Vec<String> {
    let resolved = acdd_core::git::primary_worktree_root(linked).unwrap();
    assert_eq!(resolved, primary.canonicalize().unwrap());
    let ro = roadmap_engine(linked, provider.clone());
    let resp = roadmap_query(&ro, RoadmapReq::default());
    let ids: Vec<String> = wave_spec_ids(&resp)
        .into_iter()
        .map(str::to_owned)
        .collect();
    assert!(
        ids.iter().any(|s| s == expected_id),
        "expected {expected_id} from {context}, got: {ids:?}"
    );
    ids
}

fn start_git_run(
    root: &std::path::Path,
    spec_rel: &str,
    profile: String,
    in_place: bool,
) -> (
    acdd_state::usecases::StateEngineConfig,
    std::sync::Arc<acdd_core::ports::CompositeDomainProvider>,
    StateEngine,
    acdd_state::usecases::StartResp,
) {
    let cfg = base_config(root);
    let (_, provider) = build_provider_with_mock(&cfg.modules);
    let _ = init_git_repo(root, "main");
    git_commit_all(root, "init");
    let eng = StateEngine::open(cfg.clone(), provider.clone()).unwrap();
    let started = start_run(
        &eng,
        StartReq {
            spec_path: Some(spec_rel.to_owned()),
            workflow: Some(profile),
            in_place,
            ..StartReq::default()
        },
    )
    .unwrap();
    (cfg, provider, eng, started)
}

#[test]
fn seam_roadmap_query_waves_glob_roots_and_worktree_trailing_whitespace() {
    let adv_provider = mock_provider();

    // Round 8b: Whitespace-bearing glob root (`extensions/pkg /docs/archive/AC-SPACE.md`) works.
    let space_tmp = make_temp_dir("roadmap-r8-space-dir");
    let space_root = space_tmp.path();
    fs::create_dir_all(space_root.join("extensions/pkg /docs/archive")).unwrap();
    fs::write(
        space_root.join("extensions/pkg /docs/archive/AC-SPACE.md"),
        "---\nid: AC-SPACE\ntitle: Space Root\nstatus: completed\n---\n### task: T-01\n```yaml\ntask_ref: T-01\nscope: [src/**]\nstatus: completed\nacceptance_criteria: [ok]\n```\n",
    )
    .unwrap();
    fs::create_dir_all(space_root.join("docs/milestones")).unwrap();
    fs::write(
        space_root.join("docs/milestones/AC-USES-SPACE.md"),
        "---\nid: AC-USES-SPACE\ntitle: Uses Space Archive\nstatus: planned\ndepends_on: [AC-SPACE]\n---\n### task: T-01\n```yaml\ntask_ref: T-01\nscope: [src/**]\nacceptance_criteria: [ok]\n```\n",
    )
    .unwrap();
    let _ = init_git_repo(space_root, "main");
    git_commit_all(space_root, "space root");
    let mut space_cfg = base_config(space_root);
    with_ext_collection(&mut space_cfg, "extensions/*/docs");
    let space_ro = StateQueryEngine::open_read_only(space_cfg, adv_provider.clone()).unwrap();
    let space_resp = roadmap_query(
        &space_ro,
        RoadmapReq {
            archived: true,
            ..RoadmapReq::default()
        },
    );
    assert_eq!(space_resp.archived_count, 1);
    assert_eq!(
        space_resp.waves[0].specs[0].spec_id.as_str(),
        "AC-USES-SPACE"
    );
    assert!(space_resp.waves[0].specs[0].depends_on[0].satisfied);

    // Round 9a: `literal_git_prefix` trailing whitespace (`extensions/pkg /*/docs` ->
    // `"extensions/pkg "`) is preserved by `list_git_tree_entries` for committed archives.
    let pfx_tmp = make_temp_dir("roadmap-r9-prefix-space");
    let pfx_root = pfx_tmp.path();
    fs::create_dir_all(pfx_root.join("docs/milestones")).unwrap();
    fs::create_dir_all(pfx_root.join("extensions/pkg /team/docs/archive")).unwrap();
    fs::write(
        pfx_root.join("extensions/pkg /team/docs/archive/AC-PREFIX-SPACE.md"),
        "---\nid: AC-PREFIX-SPACE\ntitle: Prefix Space Archived\nstatus: completed\n---\n### task: T-01\n```yaml\ntask_ref: T-01\nscope: [src/**]\nstatus: completed\nacceptance_criteria: [ok]\n```\n",
    )
    .unwrap();
    fs::write(
        pfx_root.join("docs/milestones/AC-USES-PREFIX-SPACE.md"),
        "---\nid: AC-USES-PREFIX-SPACE\ntitle: Uses Prefix Space\nstatus: planned\ndepends_on: [\"AC-PREFIX-SPACE\"]\n---\n### task: T-01\n```yaml\ntask_ref: T-01\nscope: [src/**]\nacceptance_criteria: [ok]\n```\n",
    )
    .unwrap();
    let _ = init_git_repo(pfx_root, "main");
    git_ok(pfx_root, &["add", "-A"]);
    git_ok(
        pfx_root,
        &["commit", "-m", "committed prefix-space archive"],
    );
    fs::remove_dir_all(pfx_root.join("extensions")).unwrap();

    let mut pfx_cfg = base_config(pfx_root);
    with_ext_collection(&mut pfx_cfg, "extensions/pkg /*/docs");
    let pfx_ro = StateQueryEngine::open_read_only(pfx_cfg, adv_provider.clone()).unwrap();
    let pfx_resp = roadmap_query(&pfx_ro, RoadmapReq::default());
    assert_eq!(pfx_resp.archived_count, 1);
    assert_eq!(
        pfx_resp.waves[0].specs[0].spec_id.as_str(),
        "AC-USES-PREFIX-SPACE"
    );
    assert!(pfx_resp.waves[0].specs[0].depends_on[0].satisfied);

    // Round 11: Primary repo directory ending with `\n` (`owner\n`) and `\r` (`owner\r`)
    // preserves its trailing control byte in `git_rev_parse_path_exact` when resolved from a linked checkout.
    for (suffix, spec_id) in [("\n", "LF-001"), ("\r", "CR-001")] {
        let nl_tmp = make_temp_dir("roadmap-r11-nl");
        let nl_pri = nl_tmp.path().join(format!("owner{suffix}"));
        let nl_linked = nl_tmp.path().join("linked-nl");
        fs::create_dir_all(nl_pri.join("docs/milestones")).unwrap();
        let _ = init_git_repo(&nl_pri, "main");
        git_ok(&nl_pri, &["commit", "--allow-empty", "-m", "init"]);
        git_ok(
            &nl_pri,
            &[
                "worktree",
                "add",
                "-b",
                "feat-nl",
                nl_linked.to_str().unwrap(),
            ],
        );
        fs::write(
            nl_pri.join(format!("docs/milestones/{spec_id}.md")),
            format!("---\nid: {spec_id}\ntitle: Primary NL\nstatus: planned\n---\n### task: T-01\n```yaml\ntask_ref: T-01\nscope: [src/nl/**]\nacceptance_criteria: [ok]\n```\n"),
        )
        .unwrap();
        let _nl_ids = assert_linked_roadmap_contains(
            &nl_linked,
            &nl_pri,
            &adv_provider,
            spec_id,
            "primary worktree with trailing control byte",
        );
    }
}

#[test]
fn seam_roadmap_query_waves_stale_and_same_basename_sibling_checkouts() {
    let adv_provider = mock_provider();

    // Round 9b: `enumerate_worktree_roots` preserves trailing whitespace on worktree paths
    // (`wt-space `) via `-z` and does not conflate with unrelated sibling `wt-space`.
    let wt_tmp = make_temp_dir("roadmap-r9-wt-space");
    let wt_pri = wt_tmp.path().join("repo");
    let wt_space_dir = wt_tmp.path().join("wt-space ");
    let wt_sibling_dir = wt_tmp.path().join("wt-space");
    fs::create_dir_all(wt_pri.join("docs/milestones")).unwrap();
    fs::write(
        wt_pri.join("docs/milestones/AC-PRI.md"),
        "---\nid: AC-PRI\ntitle: Primary\nstatus: planned\n---\n### task: T-01\n```yaml\ntask_ref: T-01\nscope: [src/**]\nacceptance_criteria: [ok]\n```\n",
    )
    .unwrap();
    let _ = init_git_repo(&wt_pri, "main");
    git_commit_all(&wt_pri, "init");
    git_ok(
        &wt_pri,
        &[
            "worktree",
            "add",
            "-b",
            "feat-space",
            wt_space_dir.to_str().unwrap(),
        ],
    );
    fs::write(
        wt_space_dir.join("docs/milestones/AC-WT-SPACE.md"),
        "---\nid: AC-WT-SPACE\ntitle: Trailing Space WT\nstatus: active\n---\n### task: T-01\n```yaml\ntask_ref: T-01\nscope: [src/space/**]\nacceptance_criteria: [ok]\n```\n",
    )
    .unwrap();
    // Unrelated sibling without trailing space must NOT be discovered.
    fs::create_dir_all(wt_sibling_dir.join("docs/milestones")).unwrap();
    fs::write(
        wt_sibling_dir.join("docs/milestones/AC-SIBLING.md"),
        "---\nid: AC-SIBLING\ntitle: Sibling\nstatus: planned\n---\n### task: T-01\n```yaml\ntask_ref: T-01\nscope: [src/sib/**]\nacceptance_criteria: [ok]\n```\n",
    )
    .unwrap();

    let wt_ro =
        StateQueryEngine::open_read_only(base_config(&wt_pri), adv_provider.clone()).unwrap();
    let wt_resp = roadmap_query(&wt_ro, RoadmapReq::default());
    let discovered_ids = wave_spec_ids(&wt_resp);
    assert!(
        discovered_ids.contains(&"AC-WT-SPACE"),
        "expected AC-WT-SPACE from trailing-space worktree, got: {discovered_ids:?}"
    );
    assert!(
        !discovered_ids.contains(&"AC-SIBLING"),
        "sibling wt-space must not be conflated with wt-space , got: {discovered_ids:?}"
    );

    // Round 10a: Stale registered worktree replaced by a separate independent repository
    // at the same path (`wt-space `) must be rejected by `list_owned_worktrees`.
    let wt_moved_dir = wt_tmp.path().join("wt-space-moved");
    fs::rename(&wt_space_dir, &wt_moved_dir).unwrap();
    fs::create_dir_all(wt_space_dir.join("docs/milestones")).unwrap();
    fs::write(
        wt_space_dir.join("docs/milestones/ALIEN-001.md"),
        "---\nid: ALIEN-001\ntitle: Alien Repo\nstatus: planned\n---\n### task: T-01\n```yaml\ntask_ref: T-01\nscope: [src/alien/**]\nacceptance_criteria: [ok]\n```\n",
    )
    .unwrap();
    let _ = init_git_repo(&wt_space_dir, "main");
    git_commit_all(&wt_space_dir, "alien");
    let stale_resp = roadmap_query(&wt_ro, RoadmapReq::default());
    let stale_ids = wave_spec_ids(&stale_resp);
    assert!(
        !stale_ids.contains(&"ALIEN-001"),
        "foreign repo at stale worktree path must not be scanned, got: {stale_ids:?}"
    );
    fs::remove_dir_all(&wt_moved_dir).unwrap();

    // Round 10b: Linked checkout whose primary root has trailing space (`owner `)
    // resolves `owner ` (not unrelated sibling `owner`) and never scans `OTHER-001`.
    let own_tmp = make_temp_dir("roadmap-r10-owner-space");
    let own_pri = own_tmp.path().join("owner ");
    let own_sibling = own_tmp.path().join("owner");
    let own_linked = own_tmp.path().join("linked-wt");
    fs::create_dir_all(own_pri.join("docs/milestones")).unwrap();
    fs::write(
        own_pri.join("docs/milestones/AC-OWNER.md"),
        "---\nid: AC-OWNER\ntitle: Owner Space\nstatus: planned\n---\n### task: T-01\n```yaml\ntask_ref: T-01\nscope: [src/owner/**]\nacceptance_criteria: [ok]\n```\n",
    )
    .unwrap();
    let _ = init_git_repo(&own_pri, "main");
    git_commit_all(&own_pri, "owner");
    git_ok(
        &own_pri,
        &[
            "worktree",
            "add",
            "-b",
            "feat-linked",
            own_linked.to_str().unwrap(),
        ],
    );
    fs::create_dir_all(own_sibling.join("docs/milestones")).unwrap();
    fs::write(
        own_sibling.join("docs/milestones/OTHER-001.md"),
        "---\nid: OTHER-001\ntitle: Sibling Owner\nstatus: planned\n---\n### task: T-01\n```yaml\ntask_ref: T-01\nscope: [src/other/**]\nacceptance_criteria: [ok]\n```\n",
    )
    .unwrap();
    let _ = init_git_repo(&own_sibling, "main");

    let linked_ids = assert_linked_roadmap_contains(
        &own_linked,
        &own_pri,
        &adv_provider,
        "AC-OWNER",
        "primary worktree 'owner '",
    );
    assert!(
        !linked_ids.iter().any(|s| s == "OTHER-001"),
        "sibling repo 'owner' must not be scanned, got: {linked_ids:?}"
    );

    // Round 12: Same-basename sibling checkouts (`left/checkout` and `right/checkout`)
    // with divergent copies of a spec (absent from primary) disambiguate labels,
    // preserve both copies in `divergence`, mark exactly one `canonical: true`,
    // and emit a `diverges across worktrees` warning.
    let sib_tmp = make_temp_dir("roadmap-r12-same-basename");
    let sib_pri = sib_tmp.path().join("repo");
    let sib_left = sib_tmp.path().join("left/checkout");
    let sib_right = sib_tmp.path().join("right/checkout");
    fs::create_dir_all(sib_pri.join("docs/milestones")).unwrap();
    let _ = init_git_repo(&sib_pri, "main");
    git_ok(&sib_pri, &["commit", "--allow-empty", "-m", "init"]);
    git_ok(
        &sib_pri,
        &[
            "worktree",
            "add",
            "-b",
            "feat-left",
            sib_left.to_str().unwrap(),
        ],
    );
    git_ok(
        &sib_pri,
        &[
            "worktree",
            "add",
            "-b",
            "feat-right",
            sib_right.to_str().unwrap(),
        ],
    );
    fs::create_dir_all(sib_left.join("docs/milestones")).unwrap();
    fs::create_dir_all(sib_right.join("docs/milestones")).unwrap();
    fs::write(
        sib_left.join("docs/milestones/AC-DIV.md"),
        "---\nid: AC-DIV\ntitle: Left Copy\nstatus: active\n---\n### task: T-01\n```yaml\ntask_ref: T-01\nscope: [src/left/**]\nacceptance_criteria: [ok]\n```\n",
    )
    .unwrap();
    fs::write(
        sib_right.join("docs/milestones/AC-DIV.md"),
        "---\nid: AC-DIV\ntitle: Right Copy\nstatus: active\n---\n### task: T-01\n```yaml\ntask_ref: T-01\nscope: [src/right/**]\nacceptance_criteria: [ok]\n```\n",
    )
    .unwrap();
    let sib_ro =
        StateQueryEngine::open_read_only(base_config(&sib_pri), adv_provider.clone()).unwrap();
    let sib_resp = roadmap_query(&sib_ro, RoadmapReq::default());
    let div_spec = sib_resp
        .waves
        .iter()
        .flat_map(|w| w.specs.iter())
        .find(|s| s.spec_id.as_str() == "AC-DIV")
        .unwrap();
    assert_eq!(div_spec.divergence.len(), 2);
    assert_ne!(
        div_spec.divergence[0].worktree,
        div_spec.divergence[1].worktree
    );
    assert_eq!(
        div_spec.divergence.iter().filter(|d| d.canonical).count(),
        1
    );
    assert!(sib_resp
        .warnings
        .iter()
        .any(|w| w.contains("AC-DIV") && w.contains("diverges across worktrees")));
}

#[test]
fn seam_roadmap_query_waves_pre_task_barrier_and_worktree_scope_overlap() {
    // Round 13: Active run with unfinished pre-task `blueprint_synthesis` barrier keeps
    // dependency-free tasks as `"planned"` until the barrier clears, then projects `"ready"`.
    let bp_tmp = make_temp_dir("roadmap-r13-pretask-barrier");
    let bp_root = bp_tmp.path();
    fs::create_dir_all(bp_root.join("docs/milestones")).unwrap();
    fs::write(
        bp_root.join("docs/milestones/AC-BP-001.md"),
        "---\nid: AC-BP-001\ntitle: Barrier Spec\nstatus: planned\n---\n### task: T-01\n```yaml\ntask_ref: T-01\nscope: [crates/bp/**]\nacceptance_criteria: [ok]\n```\n",
    )
    .unwrap();
    let bp_profile = write_profile(
        bp_root,
        "bp-barrier.yaml",
        "version: 2\ninherit: base\ncommands:\n  test: { command: \"true\", test_filter: \"--filter {test}\" }\n  build_check: { command: \"true\" }\n  verify_all: { command: \"true\" }\ngates:\n  - id: blueprint_synthesis\n    gates:\n      - id: synthesize\n        proof: none\n  - id: tasks\n    swarm:\n      over: spec.tasks\n      gates:\n        - id: build\n          proof: none\n  - id: handoff\n    proof: none\n    need: [tasks.build]\n    save:\n      handoff: { archive: true, prune: true }\n",
    );
    let (bp_cfg, bp_provider, bp_rw, bp_started) =
        start_git_run(bp_root, "docs/milestones/AC-BP-001.md", bp_profile, true);

    let bp_ro = StateQueryEngine::open_read_only(bp_cfg, bp_provider).unwrap();
    let before_resp = roadmap_query(
        &bp_ro,
        RoadmapReq {
            spec_id: Some(acdd_core::contracts::ids::SpecId::new("AC-BP-001").unwrap()),
            include_tasks: true,
            ..RoadmapReq::default()
        },
    );
    assert_eq!(before_resp.in_progress[0].tasks[0].task_ref, "T-01");
    assert_eq!(before_resp.in_progress[0].tasks[0].status, "planned");

    {
        let (node, worker) = ("blueprint_synthesis.synthesize", "arch");
        claim_node(
            &bp_rw,
            bp_started.run.run_id.as_str(),
            node,
            worker,
            None,
            false,
            false,
            None,
        )
        .unwrap();
        bp_rw
            .execute(StateCommand::Submit(Box::new(SubmitReq {
                run: Some(bp_started.run.run_id.as_str().to_owned()),
                node: node.to_owned(),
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
            })))
            .unwrap();
    }

    let after_resp = roadmap_query(
        &bp_ro,
        RoadmapReq {
            spec_id: Some(acdd_core::contracts::ids::SpecId::new("AC-BP-001").unwrap()),
            include_tasks: true,
            ..RoadmapReq::default()
        },
    );
    assert_eq!(after_resp.in_progress[0].tasks[0].task_ref, "T-01");
    assert_eq!(after_resp.in_progress[0].tasks[0].status, "ready");

    // Round 14: In Worktree isolation, claiming `T-01` (`crates/ov/**`) marks overlapping
    // dependency-free `T-02` (`crates/ov/sub/**`) as `"planned"` until `T-01` completes.
    let ov_tmp = make_temp_dir("roadmap-r14-claimed-overlap");
    let ov_root = ov_tmp.path();
    fs::create_dir_all(ov_root.join("docs/milestones")).unwrap();
    fs::write(
        ov_root.join("docs/milestones/AC-OV-001.md"),
        "---\nid: AC-OV-001\ntitle: Overlap Claimed\nstatus: planned\n---\n### task: T-01\n```yaml\ntask_ref: T-01\nscope: [crates/ov/**]\nacceptance_criteria: [ok]\n```\n### task: T-02\n```yaml\ntask_ref: T-02\nscope: [crates/ov/sub/**]\nacceptance_criteria: [ok]\n```\n",
    )
    .unwrap();
    let ov_profile = write_profile(
        ov_root,
        "ov-worktree.yaml",
        "version: 2\ninherit: base\ncommands:\n  test: { command: \"true\", test_filter: \"--filter {test}\" }\n  build_check: { command: \"true\" }\n  verify_all: { command: \"true\" }\ngates:\n  - id: tasks\n    swarm:\n      over: spec.tasks\n      gates:\n        - id: build\n          proof: none\n          save: readonly\n          pass: deliver\n        - id: deliver\n          proof: none\n          need: [build]\n          save: commit\n  - id: handoff\n    proof: none\n    need: [tasks.deliver]\n    save:\n      handoff: { archive: true, prune: true }\n",
    );
    let (ov_cfg, ov_provider, ov_rw, ov_started) =
        start_git_run(ov_root, "docs/milestones/AC-OV-001.md", ov_profile, false);
    let ov_run_id = ov_started.run.run_id.as_str();
    let ov_wt = ov_root.join(".worktrees/ov-t1");
    git_ok(
        ov_root,
        &["worktree", "add", "-b", "ov-t1", ov_wt.to_str().unwrap()],
    );
    claim_node(
        &ov_rw,
        ov_run_id,
        "T-01.build",
        "w-ov",
        None,
        false,
        false,
        Some(ov_wt.clone()),
    )
    .unwrap();

    let ov_ro = StateQueryEngine::open_read_only(ov_cfg, ov_provider).unwrap();
    let claimed_resp = roadmap_query(
        &ov_ro,
        RoadmapReq {
            spec_id: Some(acdd_core::contracts::ids::SpecId::new("AC-OV-001").unwrap()),
            include_tasks: true,
            ..RoadmapReq::default()
        },
    );
    assert_eq!(claimed_resp.in_progress[0].tasks[0].task_ref, "T-01");
    assert_eq!(claimed_resp.in_progress[0].tasks[0].status, "in_progress");
    assert_eq!(claimed_resp.in_progress[0].tasks[1].task_ref, "T-02");
    assert_eq!(claimed_resp.in_progress[0].tasks[1].status, "planned");

    ov_rw
        .execute(StateCommand::Submit(Box::new(SubmitReq {
            run: Some(ov_run_id.to_owned()),
            node: "T-01.build".to_owned(),
            action: SubmitAction::Pass,
            worker_id: WorkerId::new("w-ov").unwrap(),
            claim_revision: None,
            test_target: None,
            rejection_findings: None,
            custom_evidence: None,
            verified_invariants: Vec::new(),
            summary: None,
            allow_main: false,
            worktree: Some(ov_wt.clone()),
        })))
        .unwrap();
    claim_node(
        &ov_rw,
        ov_run_id,
        "T-01.deliver",
        "w-ov",
        None,
        false,
        false,
        Some(ov_wt.clone()),
    )
    .unwrap();
    ov_rw
        .execute(StateCommand::Submit(Box::new(SubmitReq {
            run: Some(ov_run_id.to_owned()),
            node: "T-01.deliver".to_owned(),
            action: SubmitAction::Pass,
            worker_id: WorkerId::new("w-ov").unwrap(),
            claim_revision: None,
            test_target: None,
            rejection_findings: None,
            custom_evidence: None,
            verified_invariants: Vec::new(),
            summary: None,
            allow_main: false,
            worktree: Some(ov_wt),
        })))
        .unwrap();

    let done_resp = roadmap_query(
        &ov_ro,
        RoadmapReq {
            spec_id: Some(acdd_core::contracts::ids::SpecId::new("AC-OV-001").unwrap()),
            include_tasks: true,
            ..RoadmapReq::default()
        },
    );
    assert_eq!(done_resp.in_progress[0].tasks[0].status, "completed");
    assert_eq!(done_resp.in_progress[0].tasks[1].status, "ready");
}

#[test]
fn seam_roadmap_query_waves_live_dependency_sync_and_reverse_blockers() {
    // Round 15: Active-run task readiness obeys live `graph.dependencies` in SQLite,
    // NOT unsynced disk edits; removing `T-02`'s dependency on disk keeps `T-02`
    // `"planned"` until `StateCommand::Sync` updates the run graph.
    let sync_tmp = make_temp_dir("roadmap-r15-live-deps-sync");
    let sync_root = sync_tmp.path();
    fs::create_dir_all(sync_root.join("docs/milestones")).unwrap();
    let sync_spec = sync_root.join("docs/milestones/AC-SYNC-001.md");
    let producer_path = "docs/milestones/AC-SYNC-000.md";
    fs::write(
        sync_root.join(producer_path),
        "---\nid: AC-SYNC-000\ntitle: Producer\nstatus: planned\n---\n### task: T-01\n```yaml\ntask_ref: T-01\nscope: [src/**]\nacceptance_criteria: [ok]\n```\n",
    )
    .unwrap();
    let producer_source = fs::read_to_string(sync_root.join(producer_path)).unwrap();
    fs::create_dir(sync_root.join("docs/plans")).unwrap();
    fs::write(
        sync_root.join("docs/plans/PLAN-NEXT.md"),
        producer_source.replace("AC-SYNC-000", "PLAN-NEXT"),
    )
    .unwrap();
    fs::create_dir(sync_root.join("docs/milestones/archive")).unwrap();
    fs::write(
        sync_root.join("docs/milestones/archive/AC-PREREQ.md"),
        producer_source
            .replace("AC-SYNC-000", "AC-PREREQ")
            .replace("status: planned", "status: completed"),
    )
    .unwrap();
    let consumer_source = producer_source
        .replace("AC-SYNC-000", "AC-SYNC-001")
        .replace("title: Producer", "title: Live Dep Sync")
        .replace(
            "status: planned",
            "status: planned\ndepends_on: [AC-PREREQ]",
        );
    let consumer_source = format!(
        "{consumer_source}### task: T-02\n{fence}yaml\ntask_ref: T-02\ndepends_on: [T-01, 'AC-SYNC-000:T-01']\nscope: [crates/s2/**]\nacceptance_criteria: [ok]\n{fence}\n",
        fence = "```",
    );
    fs::write(&sync_spec, &consumer_source).unwrap();
    let sync_profile = write_profile(
        sync_root,
        "sync-p.yaml",
        "version: 2\ninherit: base\ncommands:\n  test: { command: \"true\", test_filter: \"--filter {test}\" }\n  build_check: { command: \"true\" }\n  verify_all: { command: \"true\" }\ngates:\n  - id: tasks\n    swarm:\n      over: spec.tasks\n      gates:\n        - id: build\n          proof: none\n  - id: handoff\n    proof: none\n    need: [tasks.build]\n    save:\n      handoff: { archive: true, prune: true }\n",
    );
    let mut sync_cfg = base_config(sync_root);
    sync_cfg.spec_collections = acdd_core::config::default_specs();
    sync_cfg.state_db_override = Some(sync_root.join(".acdd/custom-state.sqlite"));
    let (_, sync_provider) = build_provider_with_mock(&sync_cfg.modules);
    let _ = init_git_repo(sync_root, "main");
    git_commit_all(sync_root, "init");
    let sync_rw = StateEngine::open(sync_cfg.clone(), sync_provider.clone()).unwrap();
    let producer = start_run(
        &sync_rw,
        StartReq {
            spec_path: Some(producer_path.to_owned()),
            workflow: Some(sync_profile.clone()),
            worktree: true,
            ..StartReq::default()
        },
    )
    .unwrap();
    let sync_started = start_run(
        &sync_rw,
        StartReq {
            spec_path: Some("docs/milestones/AC-SYNC-001.md".to_owned()),
            workflow: Some(sync_profile),
            in_place: true,
            ..StartReq::default()
        },
    )
    .unwrap();
    let sync_run_id = sync_started.run.run_id.as_str().to_owned();

    let removed_edges =
        consumer_source.replace("depends_on: [T-01, 'AC-SYNC-000:T-01']", "depends_on: []");
    fs::write(
        &sync_spec,
        removed_edges
            .replace(
                "status: planned",
                "status: planned\nrepositories: [{name: invalid, path: missing}]",
            )
            .replace(
                "depends_on: [AC-PREREQ]",
                "depends_on: [AC-PREREQ, PLAN-NEXT, invalid/AC-999]",
            )
            .replace(
                "scope: [src/**]",
                "depends_on: ['AC-SYNC-000:T-01', 'invalid/AC-999:T-01']\nscope: [src/**]",
            ),
    )
    .unwrap();

    let sync_ro = StateQueryEngine::open_read_only(sync_cfg, sync_provider.clone()).unwrap();
    let unsynced_resp = roadmap_query(
        &sync_ro,
        RoadmapReq {
            include_tasks: true,
            ..RoadmapReq::default()
        },
    );
    let consumer = unsynced_resp
        .in_progress
        .iter()
        .find(|s| s.spec_id.as_str() == "AC-SYNC-001")
        .unwrap();
    let producer_row = unsynced_resp
        .in_progress
        .iter()
        .find(|s| s.spec_id.as_str() == "AC-SYNC-000")
        .unwrap();
    assert_eq!(consumer.total_tasks, 2);
    assert_eq!(consumer.depends_on[0].raw, "AC-PREREQ");
    assert!(consumer.depends_on[0].satisfied);
    assert_eq!(consumer.depends_on[1].raw, "PLAN-NEXT");
    assert_eq!(consumer.depends_on[1].status, "planned");
    assert!(!consumer.depends_on[1].satisfied);
    assert_eq!(consumer.depends_on[2].status, "invalid");
    assert!(unsynced_resp
        .warnings
        .iter()
        .any(|warning| { warning.contains(&sync_run_id) && warning.contains("invalid/AC-999") }));
    assert_eq!(consumer.tasks[0].blocks, vec!["T-02"]);
    assert!(consumer.tasks[0].depends_on.is_empty());
    assert_eq!(consumer.tasks[1].status, "planned");
    assert_eq!(consumer.tasks[1].wave, 1);
    assert!(consumer.tasks[1]
        .depends_on
        .iter()
        .any(|dep| dep.raw == "T-01"));
    assert!(consumer.tasks[1].depends_on.iter().any(|dep| {
        dep.raw.ends_with(&format!("{}:T-01", producer.run.run_id)) && !dep.satisfied
    }));
    assert_eq!(producer_row.tasks[0].blocks, ["AC-SYNC-001:T-02"]);
    assert_eq!(producer_row.unblocks_specs, 1);

    fs::write(&sync_spec, removed_edges).unwrap();
    sync_rw
        .execute(StateCommand::Sync(acdd_state::usecases::SyncReq {
            run: Some(sync_run_id),
            rebind_workflow: false,
            rebind_base: false,
        }))
        .unwrap();
    let synced_resp = roadmap_query(
        &sync_ro,
        RoadmapReq {
            include_tasks: true,
            ..RoadmapReq::default()
        },
    );
    let consumer = synced_resp
        .in_progress
        .iter()
        .find(|s| s.spec_id.as_str() == "AC-SYNC-001")
        .unwrap();
    let producer_row = synced_resp
        .in_progress
        .iter()
        .find(|s| s.spec_id.as_str() == "AC-SYNC-000")
        .unwrap();
    assert!(consumer.tasks[0].blocks.is_empty());
    assert_eq!(consumer.depends_on.len(), 1);
    assert!(consumer.depends_on[0].satisfied);
    assert_eq!(consumer.tasks[1].status, "ready");
    assert_eq!(consumer.tasks[1].wave, 0);
    assert!(consumer.tasks[1].depends_on.is_empty());
    assert!(producer_row.tasks[0].blocks.is_empty());
    assert_eq!(producer_row.unblocks_specs, 0);

    // The linked checkout lacks the producer task on disk. Its shared DB still provides it.
    let lw_tmp = make_temp_dir("roadmap-r16-linked-wt");
    let lw_ext_pri = lw_tmp.path().join("ext-pri");
    let lw_ext_sec = lw_tmp.path().join("ext-sec");
    let lw_main = lw_tmp.path().join("main-ws");
    fs::create_dir_all(lw_ext_pri.join("docs/milestones")).unwrap();
    fs::write(
        lw_ext_pri.join("acdd.yaml"),
        "roots: [.]\nmodules:\n  code: false\n  docs: false\nspecs:\n  milestones:\n    path: docs/milestones\n    prefixes: [EXT]\n    digits: 3\n",
    )
    .unwrap();
    fs::write(
        lw_ext_pri.join("docs/milestones/EXT-010.md"),
        "---\nid: EXT-010\ntitle: External\nstatus: planned\n---\n### task: T-01\n```yaml\ntask_ref: T-01\nscope: [src/**]\nacceptance_criteria: [ok]\n```\n",
    )
    .unwrap();
    let ext_prof = write_profile(
        &lw_ext_pri,
        "ext-p.yaml",
        "version: 2\ninherit: base\ncommands:\n  test: { command: \"true\", test_filter: \"--filter {test}\" }\n  build_check: { command: \"true\" }\n  verify_all: { command: \"true\" }\ngates:\n  - id: tasks\n    swarm:\n      over: spec.tasks\n      gates:\n        - id: build\n          proof: none\n          save: readonly\n          pass: deliver\n        - id: deliver\n          proof: none\n          need: [build]\n          save: commit\n  - id: handoff\n    proof: none\n    need: [tasks.deliver]\n    save:\n      handoff: { archive: true, prune: true }\n",
    );
    let _ = init_git_repo(&lw_ext_pri, "main");
    git_commit_all(&lw_ext_pri, "ext init");
    git_ok(
        &lw_ext_pri,
        &[
            "worktree",
            "add",
            "-b",
            "ext-sec",
            lw_ext_sec.to_str().unwrap(),
        ],
    );
    let ext_cfg = base_config(&lw_ext_pri);
    let (_, ext_provider) = build_provider_with_mock(&ext_cfg.modules);
    let ext_rw = StateEngine::open(ext_cfg.clone(), ext_provider).unwrap();
    let ext_started = start_run(
        &ext_rw,
        StartReq {
            spec_path: Some("docs/milestones/EXT-010.md".to_owned()),
            workflow: Some(ext_prof),
            in_place: true,
            ..StartReq::default()
        },
    )
    .unwrap();
    let ext_run_id = ext_started.run.run_id.as_str().to_owned();
    for gate in ["T-01.build", "T-01.deliver"] {
        claim_node(
            &ext_rw,
            &ext_run_id,
            gate,
            "w-ext",
            None,
            false,
            false,
            None,
        )
        .unwrap();
        ext_rw
            .execute(StateCommand::Submit(Box::new(SubmitReq {
                run: Some(ext_run_id.clone()),
                node: gate.to_owned(),
                action: SubmitAction::Pass,
                worker_id: WorkerId::new("w-ext").unwrap(),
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
    }

    fs::create_dir_all(lw_main.join("docs/milestones")).unwrap();
    let ext_copy = lw_ext_sec.join("docs/milestones/EXT-010.md");
    fs::write(
        &ext_copy,
        fs::read_to_string(&ext_copy)
            .unwrap()
            .replace("T-01", "T-02"),
    )
    .unwrap();
    let linked_source = "---\nid: MAIN-001\ntitle: Main\nstatus: planned\nrepositories: [{name: ext, path: ../ext-sec}]\ndepends_on: ['ext/EXT-010:T-01']\n---\n### task: T-01\n```yaml\ntask_ref: T-01\ndepends_on: ['ext/EXT-010:T-01']\nscope: [src/m/**]\nacceptance_criteria: [ok]\n```\n";
    fs::write(lw_main.join("docs/milestones/MAIN-001.md"), linked_source).unwrap();
    let linked_doc = acdd_core::spec::parse_spec(linked_source).unwrap();
    let issues = acdd_state::usecases::overlay::validate_spec_dependencies(
        &lw_main,
        &acdd_core::config::load_adapter(&lw_main, None).unwrap(),
        None,
        None,
        &linked_doc,
        std::slice::from_ref(&linked_doc),
    );
    assert!(issues.is_empty(), "{issues:?}");
    let archive = "docs/milestones/archive/EXT-011.md";
    let archived_doc = "---\nid: EXT-011\ntitle: Closed\nstatus: completed\n---\n### task: T-01\n```yaml\ntask_ref: T-01\nscope: [src/**]\nstatus: completed\nacceptance_criteria: [ok]\n```\n### task: T-02\n```yaml\ntask_ref: T-02\nscope: [src/**]\nstatus: planned\nacceptance_criteria: [ok]\n```\n";
    write_spec(&lw_ext_pri, archive, archived_doc);
    git_commit_all(&lw_ext_pri, "closed archive");
    let closed = git_ok(&lw_ext_pri, &["rev-parse", "HEAD"]);
    let mut graph = build_rich_graph(
        &lw_ext_pri,
        "run-ext-closed",
        acdd_state::types::IsolationMode::InPlace,
    );
    graph.run.run_name = RunName::new("ext-closed").unwrap();
    graph.run.worktree = None;
    let mut tomb = sample_tombstone(
        "run-ext-closed",
        "ext-closed",
        Some("EXT-011"),
        acdd_state::types::TerminalStatus::Completed,
        Some(archive),
    );
    tomb.closed_commit = Some(acdd_core::contracts::ids::CommitOid::new(closed.trim()).unwrap());
    backend_for(&ext_cfg)
        .exec_tx(|tx| {
            tx.insert_run_graph(&graph)?;
            tx.archive_and_prune_run(&empty_preconditions(1), &tomb)
        })
        .unwrap();
    write_spec(
        &lw_ext_pri,
        archive,
        &archived_doc.replace(
            "status: completed\nacceptance_criteria",
            "status: planned\nacceptance_criteria",
        ),
    );
    git_commit_all(&lw_ext_pri, "change archive after closure");
    for (task, expected_ok) in [("T-01", true), ("T-02", false), ("missing", false)] {
        let source = linked_source.replace("EXT-010:T-01", &format!("EXT-011:{task}"));
        let doc = acdd_core::spec::parse_spec(&source).unwrap();
        let issues = acdd_state::usecases::overlay::validate_spec_dependencies(
            &lw_main,
            &acdd_core::config::load_adapter(&lw_main, None).unwrap(),
            None,
            None,
            &doc,
            std::slice::from_ref(&doc),
        );
        assert_eq!(issues.is_empty(), expected_ok, "{task}: {issues:?}");
    }
    fs::write(
        lw_ext_sec.join("docs/milestones/EXT-bad.md"),
        "# Missing frontmatter",
    )
    .unwrap();
    let lw_main_cfg = base_config(&lw_main);
    let lw_ro =
        StateQueryEngine::open_read_only(lw_main_cfg.clone(), sync_provider.clone()).unwrap();
    let lw_resp = roadmap_query(&lw_ro, RoadmapReq::default());
    assert_eq!(lw_resp.waves[0].wave, 0);
    assert_eq!(lw_resp.waves[0].specs[0].spec_id.as_str(), "MAIN-001");
    assert!(lw_resp.waves[0].specs[0].depends_on[0].satisfied);
    assert!(lw_resp
        .warnings
        .iter()
        .any(|warning| warning.contains("EXT-bad.md")));

    let outside_spec = lw_tmp.path().join("outside.md");
    fs::write(&outside_spec, "# Outside\n").unwrap();
    #[cfg(unix)]
    {
        for (checkout, link, target, diagnostic) in [
            (
                "ext-sec",
                lw_ext_sec.join("docs/milestones/EXT-999.md"),
                outside_spec,
                "must not be a symlink",
            ),
            (
                "ext-dangling",
                lw_tmp.path().join("ext-dangling"),
                lw_tmp.path().join("absent"),
                "invalid or confined-check failed",
            ),
        ] {
            std::os::unix::fs::symlink(target, &link).unwrap();
            fs::write(
                lw_main.join("docs/milestones/MAIN-001.md"),
                linked_source.replace("../ext-sec", &format!("../{checkout}")),
            )
            .unwrap();
            let error = roadmap_query_err(&lw_ro, RoadmapReq::default());
            assert_eq!(error.code, ErrorCode::SpecSchemaInvalid);
            assert!(error.message.contains(diagnostic), "{error}");
            fs::remove_file(link).unwrap();
        }
    }
}
