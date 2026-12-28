use super::*;

#[test]
fn seam_show_artifacts_profile_omission_and_context_detail_matrix() {
    use acdd_core::ports::CompositeDomainProvider;
    use acdd_state::usecases::ArtifactSelector;

    let tmp = make_temp_dir("show-artifacts-ctx-detail");
    let root = tmp.path();
    let cfg = base_config(root);
    let provider = CompositeDomainProvider::default();
    let harness = RunHarness::in_memory().unwrap();
    let run = "run-show-art-001";
    let mut graph = build_rich_graph(root, run, IsolationMode::InPlace);
    assert!(!graph.run.profile_json.is_empty());
    graph.artifacts.push(GateArtifactRecord {
        run_id: RunId::new(run).unwrap(),
        node_id: acdd_core::contracts::ids::NodeId::new("task:t1:build").unwrap(),
        claim_revision: 1,
        kind: ArtifactKind::Proof,
        payload_json: r#"{"tasks":{"t1":{"summary":"done"}}}"#.to_owned(),
        snapshot_commit: None,
        created_at: "2026-11-27T10:01:00.000Z".to_owned(),
    });
    graph.artifacts.push(GateArtifactRecord {
        run_id: RunId::new(run).unwrap(),
        node_id: acdd_core::contracts::ids::NodeId::new("task:t1:build").unwrap(),
        claim_revision: 1,
        kind: ArtifactKind::Findings,
        payload_json: r#"{"summary":"fix"}"#.to_owned(),
        snapshot_commit: None,
        created_at: "2026-11-27T10:02:00.000Z".to_owned(),
    });
    graph.artifacts.push(GateArtifactRecord {
        run_id: RunId::new(run).unwrap(),
        node_id: acdd_core::contracts::ids::NodeId::new("task:t1:build").unwrap(),
        claim_revision: 1,
        kind: ArtifactKind::Receipt,
        payload_json: r#"{"status":"completed"}"#.to_owned(),
        snapshot_commit: None,
        created_at: "2026-11-27T10:03:00.000Z".to_owned(),
    });
    graph.artifacts.push(GateArtifactRecord {
        run_id: RunId::new(run).unwrap(),
        node_id: acdd_core::contracts::ids::NodeId::new("task:t1:build").unwrap(),
        claim_revision: 1,
        kind: ArtifactKind::AcceptedSnapshot,
        payload_json: r#"{"gate_id":"build"}"#.to_owned(),
        snapshot_commit: None,
        created_at: "2026-11-27T10:04:00.000Z".to_owned(),
    });
    harness.seed_run(&graph).unwrap();

    let show_cases = [
        ("default_compact", None, false, false, 0usize),
        ("with_profile", None, true, true, 0usize),
        (
            "proof_only",
            Some(ArtifactSelector::Proof),
            false,
            false,
            1usize,
        ),
        (
            "findings_only",
            Some(ArtifactSelector::Findings),
            false,
            false,
            1usize,
        ),
        (
            "all_artifacts",
            Some(ArtifactSelector::All),
            false,
            false,
            3usize,
        ),
    ];
    for (label, artifact, include_profile, expect_profile, expect_payloads) in show_cases {
        let StateQueryOutput::Show(s) = queries::execute_query(
            &cfg,
            &harness,
            &provider,
            StateQuery::Show(ShowReq {
                run: Some(run.to_owned()),
                node: Some("t1.build".to_owned()),
                artifact,
                include_profile,
            }),
        )
        .unwrap() else {
            panic!("expected Show output ({label})");
        };
        assert_eq!(
            !s.run.profile_json.is_empty(),
            expect_profile,
            "profile omission mismatch for {label}"
        );
        assert_eq!(
            s.gate_artifacts.len(),
            3,
            "AcceptedSnapshot must be excluded ({label})"
        );
        let payload_count = s
            .gate_artifacts
            .iter()
            .filter(|a| a.payload.is_some())
            .count();
        assert_eq!(payload_count, expect_payloads, "payload count ({label})");
    }

    for (detail, expect_full) in [
        (None, false),
        (Some(acdd_core::response::Detail::Compact), false),
        (Some(acdd_core::response::Detail::Full), true),
    ] {
        let StateQueryOutput::Context(ctx) = queries::execute_query(
            &cfg,
            &harness,
            &provider,
            StateQuery::Context(ContextReq {
                run: Some(run.to_owned()),
                node: Some("t1.build".to_owned()),
                worker_id: None,
                detail,
            }),
        )
        .unwrap() else {
            panic!("expected Context output");
        };
        assert_eq!(ctx.full_detail, expect_full);
    }
}

/// `Start` replays pending tombstone cleanups: a linked-workspace spec entry is removed while an
/// entry for a removed (missing) workspace is skipped, and the tombstone is marked cleaned.
#[test]
fn resume_pending_tombstone_cleanups_handles_linked_and_missing_worktree() {
    use acdd_state::types::ArchiveCleanupEntry;
    let cskip_tmp = make_temp_dir("tombstone-cleanup");
    let cs_root = cskip_tmp.path();
    init_git_repo(cs_root, "main");
    fs::create_dir_all(cs_root.join("docs/milestones/archive")).unwrap();
    let cskip_p = write_profile(
        cs_root,
        "cskip.yaml",
        "version: 2\ninherit: none\ngit: { isolation: in_place, worktrees: manual }\ngates:\n  - id: handoff\n    proof: none\n",
    );
    let mut cs_cfg = base_config(cs_root);
    cs_cfg.spec_collections = acdd_core::config::default_specs();
    let cs_eng = StateEngine::open(
        cs_cfg.clone(),
        std::sync::Arc::new(acdd_core::ports::CompositeDomainProvider::default()),
    )
    .unwrap();
    let linked_spec = cs_root.join("linked-wt/docs/milestones/AC-LNK.md");
    fs::create_dir_all(linked_spec.parent().unwrap()).unwrap();
    fs::write(&linked_spec, "# linked spec\n").unwrap();
    for (id, title) in [
        ("AC-LNK", "Linked Spec Replay"),
        ("AC-FAIL", "Failed Cleanup Retry"),
        ("AC-LNK2", "Replay Trigger"),
    ] {
        fs::write(
            cs_root.join(format!("docs/milestones/{id}.md")),
            format!("---\nid: {id}\ntitle: {title}\nstatus: planned\n---\n# Empty\n"),
        )
        .unwrap();
    }
    let linked_wt_abs = cs_root.join("linked-wt").canonicalize().unwrap();
    let start = |spec: &str| {
        start_run(
            &cs_eng,
            StartReq {
                spec_path: Some(spec.to_owned()),
                workflow: Some(cskip_p.clone()),
                in_place: true,
                ..StartReq::default()
            },
        )
        .unwrap()
    };
    let lnk_s = start("docs/milestones/AC-LNK.md");
    let mut link_tomb = sample_tombstone(
        lnk_s.run.run_id.as_str(),
        lnk_s.run.run_name.as_str(),
        Some("AC-LNK"),
        TerminalStatus::Completed,
        Some("docs/milestones/archive/AC-LNK.md"),
    );
    link_tomb.workspace = linked_wt_abs.to_string_lossy().into_owned();
    link_tomb.title = "AC-LNK".to_owned();
    link_tomb.generation = lnk_s.run.generation + 1;
    link_tomb.cleanup_pending = true;
    link_tomb.cleanup_manifest = vec![
        ArchiveCleanupEntry {
            kind: "spec_file".to_owned(),
            path_or_ref: "docs/milestones/AC-LNK.md".to_owned(),
            workspace: Some(linked_wt_abs.to_string_lossy().into_owned()),
            force: false,
        },
        ArchiveCleanupEntry {
            kind: "spec_file".to_owned(),
            path_or_ref: "docs/milestones/AC-LNK.md".to_owned(),
            workspace: Some(
                cs_root
                    .parent()
                    .unwrap()
                    .join("removed-wt-gone")
                    .to_string_lossy()
                    .into_owned(),
            ),
            force: false,
        },
    ];
    backend_for(&cs_cfg)
        .exec_tx(|tx| {
            tx.archive_and_prune_run(&empty_preconditions(lnk_s.run.generation), &link_tomb)
        })
        .unwrap();

    // A worktree entry that Git refuses to remove (the primary checkout) keeps the tombstone pending.
    let fail_s = start("docs/milestones/AC-FAIL.md");
    let mut fail_tomb = sample_tombstone(
        fail_s.run.run_id.as_str(),
        fail_s.run.run_name.as_str(),
        Some("AC-FAIL"),
        TerminalStatus::Cleared,
        None,
    );
    fail_tomb.workspace = cs_root.to_string_lossy().into_owned();
    fail_tomb.generation = fail_s.run.generation + 1;
    fail_tomb.cleanup_pending = true;
    fail_tomb.cleanup_manifest = vec![ArchiveCleanupEntry {
        kind: "worktree".to_owned(),
        path_or_ref: cs_root.to_string_lossy().into_owned(),
        workspace: None,
        force: false,
    }];
    backend_for(&cs_cfg)
        .exec_tx(|tx| {
            tx.archive_and_prune_run(&empty_preconditions(fail_s.run.generation), &fail_tomb)
        })
        .unwrap();

    // Each `Start` resumes pending tombstone cleanups before admitting the new run.
    start("docs/milestones/AC-LNK2.md");
    assert!(
        reader_for(&cs_cfg)
            .load_tombstone(&fail_s.run.run_id)
            .unwrap()
            .unwrap()
            .cleanup_pending,
        "failed worktree cleanup must leave cleanup_pending=true for retry"
    );
    assert!(
        !linked_spec.exists(),
        "linked-workspace spec_file entry must be cleaned"
    );
    assert!(
        cs_root.join("docs/milestones/AC-LNK.md").is_file(),
        "primary checkout spec must not be touched by linked-workspace entries"
    );
    assert!(
        !reader_for(&cs_cfg)
            .load_tombstone(&lnk_s.run.run_id)
            .unwrap()
            .unwrap()
            .cleanup_pending
    );
}

#[test]
fn build_path_policy_trace_pruning_and_checkout_config_invariants() {
    use acdd_core::config::{ACDD_DIR, WORKTREES_DIR};
    use acdd_state::store::sqlite::SqliteStateReader;
    use acdd_state::usecases::lifecycle::{
        build_path_policy, checkout_config, prune_old_run_trace_dirs,
    };
    let dir = make_temp_dir("lifecycle-policy");
    let root = dir.path();
    let harness = RunHarness::in_memory().expect("in-memory harness");
    let mut graph = RunHarness::build_sample_graph(
        "run-life-1",
        "AC-001",
        root.to_str().unwrap(),
        None,
        &["t1"],
    )
    .expect("build sample graph");
    graph.run.collection = Some("milestones".to_owned());
    graph.run.spec_path = Some("docs/milestones/AC-001.md".to_owned());
    graph.run.branch = Some("feature/user-owned".to_owned());
    let task_wt = root
        .join(WORKTREES_DIR)
        .join("AC-001-t1")
        .to_string_lossy()
        .into_owned();
    graph
        .nodes
        .iter_mut()
        .filter(|n| n.is_shard_root())
        .for_each(|n| {
            n.branch = Some("task/AC-001-t1".to_owned());
            n.worktree = Some(task_wt.clone());
        });
    harness
        .exec_tx(|tx| tx.insert_run_graph(&graph))
        .expect("insert graph");

    let mut cfg = base_config(root);
    cfg.spec_collections = acdd_core::config::default_specs();
    cfg.retain_traces = 10;

    // 1. build_path_policy marks active spec_path and derived archive_path as engine-managed,
    //    isolates sibling worktree runs via zero-SQLite fast path, and scans shared checkouts.
    let policy = build_path_policy(&cfg, &harness, &[], None, None).expect("build_path_policy");
    assert!(!policy.is_candidate_included("docs/milestones/AC-001.md"));
    assert!(!policy.is_candidate_included("docs/milestones/archive/AC-001.md"));
    assert!(policy.is_candidate_included("src/lib.rs"));

    let mut sibling_graph = RunHarness::build_sample_graph(
        "run-life-2",
        "AC-002",
        root.to_str().unwrap(),
        None,
        &["t1"],
    )
    .expect("build sibling graph");
    sibling_graph.run.collection = Some("milestones".to_owned());
    sibling_graph.run.spec_path = Some("docs/milestones/AC-002.md".to_owned());
    let wt1 = root.join(WORKTREES_DIR).join("AC-001");
    let wt2 = root.join(WORKTREES_DIR).join("AC-002");
    fs::create_dir_all(&wt1).expect("mkdir wt1");
    fs::create_dir_all(&wt2).expect("mkdir wt2");
    sibling_graph.run.worktree = Some(wt2.to_string_lossy().into_owned());
    harness
        .exec_tx(|tx| tx.insert_run_graph(&sibling_graph))
        .expect("insert sibling graph");

    let scoped_wt1 = build_path_policy(&cfg, &harness, &[], Some(&graph.run), Some(&wt1))
        .expect("scoped policy wt1");
    assert!(!scoped_wt1.is_candidate_included("docs/milestones/AC-001.md"));
    assert!(!scoped_wt1.is_candidate_included("docs/milestones/archive/AC-001.md"));
    assert!(
        scoped_wt1.is_candidate_included("docs/milestones/AC-002.md"),
        "sibling run in another worktree must not alter candidate_tree inclusion"
    );

    let corrupt_db = root.join("not-sqlite.db");
    fs::write(&corrupt_db, b"not a sqlite database").expect("write corrupt db");
    let bad_reader = SqliteStateReader::new(corrupt_db);
    let fast_wt1 = build_path_policy(&cfg, &bad_reader, &[], Some(&graph.run), Some(&wt1))
        .expect("isolated worktree fast path must bypass SQLite list_runs");
    assert!(!fast_wt1.is_candidate_included("docs/milestones/AC-001.md"));
    assert!(!fast_wt1.is_candidate_included("docs/milestones/archive/AC-001.md"));
    assert!(fast_wt1.is_candidate_included("docs/milestones/AC-002.md"));

    let scoped_shared =
        build_path_policy(&cfg, &harness, &[], Some(&sibling_graph.run), Some(root))
            .expect("scoped policy shared root");
    assert!(!scoped_shared.is_candidate_included("docs/milestones/AC-001.md"));
    assert!(!scoped_shared.is_candidate_included("docs/milestones/AC-002.md"));

    let mut in_place_a = RunHarness::build_sample_graph(
        "run-life-3",
        "AC-003",
        root.to_str().unwrap(),
        None,
        &["t1"],
    )
    .expect("build in_place_a");
    in_place_a.run.isolation = IsolationMode::InPlace;
    in_place_a.run.collection = Some("milestones".to_owned());
    in_place_a.run.spec_path = Some("docs/milestones/AC-003.md".to_owned());
    in_place_a.run.worktree = Some(wt1.to_string_lossy().into_owned());
    let mut in_place_b = RunHarness::build_sample_graph(
        "run-life-4",
        "AC-004",
        root.to_str().unwrap(),
        None,
        &["t1"],
    )
    .expect("build in_place_b");
    in_place_b.run.isolation = IsolationMode::InPlace;
    in_place_b.run.collection = Some("milestones".to_owned());
    in_place_b.run.spec_path = Some("docs/milestones/AC-004.md".to_owned());
    harness
        .exec_tx(|tx| {
            tx.insert_run_graph(&in_place_a)?;
            tx.insert_run_graph(&in_place_b)
        })
        .expect("insert in_place runs");
    assert!(
        build_path_policy(&cfg, &bad_reader, &[], Some(&in_place_a.run), Some(&wt1)).is_err(),
        "in_place runs must not skip SQLite list_runs fast path"
    );
    let in_place_policy = build_path_policy(&cfg, &harness, &[], Some(&in_place_b.run), Some(root))
        .expect("shared in_place checkout policy");
    assert!(!in_place_policy.is_candidate_included("docs/milestones/AC-001.md"));
    assert!(!in_place_policy.is_candidate_included("docs/milestones/AC-004.md"));
    assert!(in_place_policy.is_candidate_included("docs/milestones/AC-003.md"));
    assert!(in_place_policy.is_candidate_included("docs/milestones/AC-002.md"));

    // 2. `prune_old_run_trace_dirs` preserves active runs & `exempt_run_id` under count & byte
    //    budgets, and fails closed (deletes nothing) when the state DB reader errors.
    let run_root = root.join(ACDD_DIR).join("run");
    let active_dir = run_root.join("run-active-keep");
    let exempt_dir = run_root.join("run-exempt-keep");
    let closed_small = run_root.join("run-closed-small");
    let closed_big = run_root.join("run-closed-big");
    for d in [&active_dir, &exempt_dir, &closed_small, &closed_big] {
        fs::create_dir_all(d).expect("mkdir trace dir");
    }
    fs::write(active_dir.join("traces.jsonl"), vec![b'a'; 64]).unwrap();
    fs::write(exempt_dir.join("traces.jsonl"), vec![b'e'; 64]).unwrap();
    fs::write(closed_big.join("traces.jsonl"), vec![b'b'; 256]).unwrap();
    fs::write(closed_small.join("traces.jsonl"), vec![b's'; 32]).unwrap();
    let active_graph = RunHarness::build_sample_graph(
        "run-active-keep",
        "AC-ACTIVE",
        root.to_str().unwrap(),
        None,
        &[],
    )
    .expect("active graph");
    harness
        .exec_tx(|tx| tx.insert_run_graph(&active_graph))
        .expect("seed active");

    // Budget = 160 bytes (active 64 + exempt 64 = 128 -> closed_small 32 fits, closed_big 256 pruned!).
    prune_old_run_trace_dirs(root, &harness, 10, Some(160), Some("run-exempt-keep"))
        .expect("prune with budget");
    assert!(active_dir.is_dir(), "active run dir must never be pruned");
    assert!(
        exempt_dir.is_dir(),
        "exempt_run_id dir must never be pruned"
    );
    assert!(
        !closed_big.exists(),
        "closed dir exceeding byte budget must be pruned"
    );
    assert!(
        closed_small.is_dir(),
        "closed dir within count & byte budget kept"
    );

    // Fail closed when the state DB cannot be read: preserve existing closed dirs.
    let corrupt_db = root.join(ACDD_DIR).join("corrupt-state.sqlite");
    fs::write(&corrupt_db, b"not-a-valid-sqlite-database").unwrap();
    let corrupt_reader = SqliteStateReader::new(corrupt_db);
    assert!(prune_old_run_trace_dirs(root, &corrupt_reader, 0, Some(0), None).is_err());
    assert!(
        closed_small.is_dir(),
        "corrupt reader must fail closed without deleting trace dirs"
    );

    // 3. `checkout_config` overlays `limits.{max_snapshot_file_bytes,allowed_binary_extensions}`.
    let mut ad = acdd_core::config::Adapter::default();
    ad.limits.max_snapshot_file_bytes = Some(8192);
    ad.limits.allowed_binary_extensions = Some(vec![".PNG".to_owned(), "mo".to_owned()]);
    let overlaid = checkout_config(&cfg, root, root, Some(&ad)).expect("checkout_config");
    assert_eq!(overlaid.max_snapshot_file_bytes, Some(8192));
    assert_eq!(
        overlaid.allowed_binary_extensions,
        Some(std::collections::BTreeSet::from([
            "mo".to_owned(),
            "png".to_owned()
        ]))
    );
}

#[test]
fn seam_domain_context_req_forwards_graph_metadata_and_omits_undeclared_lens() {
    use acdd_core::ports::{
        CompositeDomainProvider, ContextCapability, DomainActionReq, DomainActionResult,
        DomainCapabilities, DomainCheckOutcome, DomainCheckReq, DomainContextReq, DomainProvider,
    };
    use acdd_state::types::{
        FindingItem, FindingSeverity, RejectionFindings, RejectionKind, SubmitAction,
    };
    use acdd_state::usecases::dto::SubmitReq;
    use std::sync::{Arc, Mutex};

    struct RecordingCodeProvider(Mutex<Vec<DomainContextReq>>);

    impl DomainProvider for RecordingCodeProvider {
        fn domain_id(&self) -> &str {
            "code"
        }
        fn capabilities(&self) -> DomainCapabilities {
            DomainCapabilities {
                context: vec![ContextCapability::simple("review_signals")],
                ..DomainCapabilities::default()
            }
        }
        fn execute_action(
            &self,
            _action: &str,
            _params: &serde_json::Value,
            _idempotency_key: &str,
            _req: &DomainActionReq,
        ) -> Result<DomainActionResult, acdd_core::errors::AcddError> {
            Err(acdd_core::errors::AcddError::new(
                acdd_core::errors::ErrorCode::DomainCapabilityUnavailable,
                "unused",
            ))
        }
        fn run_check(
            &self,
            _check: &str,
            _params: &serde_json::Value,
            _req: &DomainCheckReq,
        ) -> Result<DomainCheckOutcome, acdd_core::errors::AcddError> {
            Err(acdd_core::errors::AcddError::new(
                acdd_core::errors::ErrorCode::DomainCapabilityUnavailable,
                "unused",
            ))
        }
        fn provide_context(
            &self,
            lens: &str,
            req: &DomainContextReq,
        ) -> Result<serde_json::Value, acdd_core::errors::AcddError> {
            assert_eq!(lens, "review_signals");
            self.0.lock().unwrap().push(req.clone());
            Ok(json!({ "round_deltas": [{ "round": 1, "net_loc": 1 }] }))
        }
    }

    let tmp = make_temp_dir("domain-ctx-req");
    let repo = tmp.path();
    let _head = init_git_repo(repo, "main");
    fs::create_dir_all(repo.join("src")).unwrap();
    fs::create_dir_all(repo.join("docs/milestones")).unwrap();
    for file in [
        "src/a.rs",
        "src/shared.rs",
        "src/done.rs",
        "src/extended.rs",
    ] {
        fs::write(repo.join(file), "pub fn f() -> i32 { 0 }\n").unwrap();
    }
    let profile = write_profile(
        repo,
        "ctx-lens.yaml",
        r#"
version: 2
inherit: base
git: { isolation: worktree, worktrees: managed }
agents:
  builder: { mode: subagent }
  independent_reviewer: { mode: subagent }
contours:
  claims: { description: "ok", criteria: ["ok"] }
gates:
  - id: tasks
    swarm:
      over: spec.tasks
      gates:
        - id: build
          agent: builder
          proof: none
          save: snapshot
          pass: review
        - id: review
          agent: independent_reviewer
          proof: review
          contours: [claims]
          context: [code.review_signals]
          independent_from: [build]
          need: [build]
          save:
            readonly: { immutable: true }
          pass: deliver
          fail: build
        - id: deliver
          agent: independent_reviewer
          need: [build, review]
          proof: none
          save: commit
"#,
    );
    let spec = "docs/milestones/AC-RS.md";
    fs::write(
        repo.join(spec),
        r#"---
id: AC-RS
title: Domain Context Metadata
status: planned
---
### task: t3
```yaml
task_ref: t3
scope: [src/done.rs]
```
### task: t1
```yaml
task_ref: t1
scope: [src/a.rs, src/shared.rs, src/done.rs]
```
### task: t2
```yaml
task_ref: t2
scope: [src/shared.rs]
```
"#,
    )
    .unwrap();
    git_ok(repo, &["add", "src", "docs"]);
    git_ok(repo, &["commit", "-m", "seed baseline"]);

    let cfg = base_config(repo);
    let recorded = Arc::new(RecordingCodeProvider(Mutex::new(Vec::new())));
    let (mock_http, _) = build_provider_with_mock(&cfg.modules);
    let mut flags = cfg.modules.domains.clone();
    flags.insert("code".to_owned(), true);
    flags.insert("docs".to_owned(), true);
    flags.entry("http".to_owned()).or_insert(true);
    let provider = Arc::new(
        CompositeDomainProvider::with_module_flags(vec![recorded.clone(), mock_http], flags)
            .unwrap(),
    );
    let engine = StateEngine::open(cfg.clone(), provider.clone()).unwrap();
    let rid = start_run(
        &engine,
        StartReq {
            spec_path: Some(spec.to_owned()),
            workflow: Some(profile),
            ..StartReq::default()
        },
    )
    .unwrap()
    .run
    .run_id
    .to_string();

    // Complete t3 so its scope is terminal and excluded from reserved_task_scopes.
    claim_node(&engine, &rid, "t3.build", "b3", None, false, false, None).unwrap();
    submit_req(&engine, pass_req(&rid, "t3.build", "b3", None, false)).unwrap();
    let r3 = claim_node(&engine, &rid, "t3.review", "rev3", None, false, false, None).unwrap();
    assert!(r3.context_lenses.contains_key("code.review_signals"));
    let mut pass_r3 = pass_req(&rid, "t3.review", "rev3", None, false);
    pass_r3.custom_evidence = Some(pass_review_json(&["claims"], "ok"));
    submit_req(&engine, pass_r3).unwrap();
    claim_node(
        &engine,
        &rid,
        "t3.deliver",
        "rev3",
        None,
        false,
        false,
        None,
    )
    .unwrap();
    submit_req(&engine, pass_req(&rid, "t3.deliver", "rev3", None, false)).unwrap();

    // Extend t2's reserved scope before t1 builds.
    engine
        .execute(StateCommand::ExtendScope(ExtendScopeReq {
            run: Some(rid.clone()),
            node: "t2".to_owned(),
            paths: vec!["src/extended.rs".to_owned()],
            reason: "t2 extended scope".to_owned(),
            worker_id: None,
        }))
        .unwrap();

    // Non-review gate omits undeclared code.review_signals without invoking provider.
    let before_build = recorded.0.lock().unwrap().len();
    let b1 = claim_node(&engine, &rid, "t1.build", "b1", None, false, false, None).unwrap();
    assert!(!b1.context_lenses.contains_key("code.review_signals"));
    assert_eq!(recorded.0.lock().unwrap().len(), before_build);

    let wt = std::path::PathBuf::from(&b1.worktree);
    fs::write(wt.join("src/a.rs"), "pub fn f() -> i32 { 1 }\n").unwrap();
    submit_req(&engine, pass_req(&rid, "t1.build", "b1", None, false)).unwrap();

    // Unclaimed Context query and Claim both forward identical shard-root baseline_ref + reserved_task_scopes.
    let StateQueryOutput::Context(ctx1) = query_with(
        &cfg,
        &provider,
        StateQuery::Context(ContextReq {
            run: Some(rid.clone()),
            node: Some("t1.review".to_owned()),
            worker_id: Some(WorkerId::new("rev1").unwrap()),
            detail: Some(acdd_core::response::Detail::Compact),
        }),
    )
    .unwrap() else {
        panic!("expected Context");
    };
    let rev1 = claim_node(&engine, &rid, "t1.review", "rev1", None, false, false, None).unwrap();
    assert!(ctx1.context_lenses.contains_key("code.review_signals"));
    assert_eq!(
        ctx1.context_lenses.get("code.review_signals"),
        rev1.context_lenses.get("code.review_signals")
    );
    let (ctx_req, claim_req) = {
        let calls = recorded.0.lock().unwrap();
        (
            calls[calls.len() - 2].clone(),
            calls[calls.len() - 1].clone(),
        )
    };
    assert_eq!(ctx_req.baseline_ref, claim_req.baseline_ref);
    assert!(claim_req.baseline_ref.is_some());
    assert_eq!(
        claim_req.candidate_tree.as_ref(),
        Some(&rev1.candidate_tree)
    );
    assert!(claim_req.rejected_claim_trees.is_empty());
    assert_eq!(claim_req.reserved_task_scopes.len(), 1);
    assert_eq!(claim_req.reserved_task_scopes[0].task_ref.as_str(), "t2");
    assert_eq!(
        claim_req.reserved_task_scopes[0].scope,
        vec!["src/shared.rs", "src/extended.rs"]
    );

    // Reject round 1 -> round 2 forwards chronological non-zero rejected_claim_trees.
    submit_req(
        &engine,
        SubmitReq {
            run: Some(rid.clone()),
            node: "t1.review".to_owned(),
            action: SubmitAction::Reject,
            worker_id: WorkerId::new("rev1").unwrap(),
            claim_revision: Some(rev1.claim_revision),
            test_target: None,
            rejection_findings: Some(RejectionFindings {
                kind: RejectionKind::defect(),
                summary: "round 2".to_owned(),
                blackboard_message_id: None,
                items: vec![FindingItem {
                    severity: FindingSeverity::High,
                    path: Some("src/a.rs".to_owned()),
                    message: "bad".to_owned(),
                    remediation: "fix".to_owned(),
                }],
            }),
            custom_evidence: None,
            verified_invariants: Vec::new(),
            summary: None,
            allow_main: false,
            worktree: None,
        },
    )
    .unwrap();
    claim_node(&engine, &rid, "t1.build", "b1", None, false, false, None).unwrap();
    fs::write(wt.join("src/a.rs"), "pub fn f() -> i32 { 2 }\n").unwrap();
    submit_req(&engine, pass_req(&rid, "t1.build", "b1", None, false)).unwrap();
    let rev2 = claim_node(&engine, &rid, "t1.review", "rev1", None, false, false, None).unwrap();
    let calls = recorded.0.lock().unwrap();
    let round2_req = calls.last().unwrap();
    assert_eq!(round2_req.rejected_claim_trees, vec![rev1.candidate_tree]);
    assert_eq!(
        round2_req.candidate_tree.as_ref(),
        Some(&rev2.candidate_tree)
    );
    drop(calls);

    // Claim snapshot persists Markdown ONLY (no sibling .json) under .acdd/run/<run_id>/,
    // with canonical encoded node_id and revision suffix so rev1 and rev2 stay distinct.
    let rev1_rel = rev1
        .full_claim_path
        .as_deref()
        .expect("rev1 claim must report full_claim_path");
    let expected_rel = rev2
        .full_claim_path
        .as_deref()
        .expect("claim must report full_claim_path");
    assert_ne!(
        rev1_rel, expected_rel,
        "distinct claim revisions must persist distinct snapshots"
    );
    let expected_hash12 = &acdd_core::format::hash::sha256_hex(b"task:t1:review")[..12];
    let expected_stem = format!("claim-task-t1-review-{expected_hash12}");
    assert!(
        rev1_rel.contains(&expected_stem) && rev1_rel.ends_with("-r1.md"),
        "rev1 snapshot must encode canonical node_id slug, hash12, and revision: {rev1_rel}"
    );
    assert!(
        expected_rel.contains(&expected_stem) && expected_rel.ends_with("-r2.md"),
        "rev2 snapshot must encode canonical node_id slug, hash12, and revision: {expected_rel}"
    );
    assert!(
        repo.join(rev1_rel).is_file(),
        "rev1 snapshot must remain intact after rev2 claim"
    );
    let expected_md = repo.join(expected_rel);
    assert!(
        expected_md.is_file(),
        "snapshot file must exist: {}",
        expected_md.display()
    );
    assert!(
        !expected_md.with_extension("json").exists(),
        "must not write sibling .json snapshot"
    );

    // Explicit Detail::Full under a tight caller envelope still persists the full multiline Unicode payload.
    let multiline_unicode = format!("claim snapshot — café\nsecond line {}", "é".repeat(160));
    engine
        .execute(StateCommand::BlackboardPost(BlackboardPostReq {
            run: Some(rid.clone()),
            node: Some("t1.review".to_owned()),
            recipient_node: Some("t1.review".to_owned()),
            subtask_ref: None,
            gate: Some("review".to_owned()),
            author: "rev1".to_owned(),
            topic: BlackboardTopic::Notes,
            payload: multiline_unicode.clone(),
        }))
        .unwrap();
    let mut tight_cfg = cfg.clone();
    tight_cfg.claim_envelope_budget = Some(acdd_state::usecases::config::ClaimEnvelopeBudget {
        max_bytes: rev2.total_bytes.saturating_add(512),
        measure: Arc::new(|resp: &acdd_state::context::ClaimResp| {
            serde_json::to_string(resp)
                .map(|s| s.len())
                .unwrap_or(usize::MAX)
        }),
    });
    let tight_engine = StateEngine::open(tight_cfg, provider.clone()).unwrap();
    let StateCommandOutput::Claim(full_tight) = tight_engine
        .execute(StateCommand::Claim(ClaimReq {
            run: Some(rid.clone()),
            node: Some("t1.review".to_owned()),
            worker_id: WorkerId::new("rev1").unwrap(),
            session_fingerprint: None,
            force: false,
            steal_remote: false,
            worktree: None,
            detail: acdd_core::response::Detail::Full,
        }))
        .unwrap()
    else {
        panic!("expected ClaimResp");
    };
    let full_tight_md = fs::read_to_string(
        repo.join(
            full_tight
                .full_claim_path
                .as_deref()
                .expect("tight full claim must report full_claim_path"),
        ),
    )
    .unwrap();
    assert!(
        full_tight_md.contains(&multiline_unicode),
        "persisted .md must retain full multiline Unicode note even under a tight caller envelope"
    );

    // Symlinked ancestor under .acdd/run is rejected before creating any dir or file outside workspace.
    #[cfg(unix)]
    {
        let outside = make_temp_dir("claim-sym-outside");
        let run_dir = repo.join(".acdd/run");
        let backup = repo.join(".acdd/run-real");
        fs::rename(&run_dir, &backup).unwrap();
        std::os::unix::fs::symlink(outside.path(), &run_dir).unwrap();
        let err = claim_node(&engine, &rid, "t1.review", "rev1", None, false, false, None)
            .expect_err("symlinked .acdd/run must reject claim snapshot write");
        assert_eq!(err.code, ErrorCode::WorkflowSchemaInvalid);
        assert!(
            !outside.path().join(rid.as_str()).exists(),
            "must not create run directory through symlinked ancestor"
        );
        fs::remove_file(&run_dir).unwrap();
        fs::rename(&backup, &run_dir).unwrap();
    }
}
