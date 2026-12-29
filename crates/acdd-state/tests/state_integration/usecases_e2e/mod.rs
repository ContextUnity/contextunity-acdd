pub(super) use super::common::*;
pub(super) use acdd_core::contracts::ids::{RunId, RunName, TreeOid};
pub(super) use acdd_core::errors::ErrorCode;
pub(super) use acdd_core::ports::{BudgetFactsReq, BudgetSpansProvider, BudgetTestFacts};
pub(super) use acdd_state::harness::RunHarness;
pub(super) use acdd_state::store::traits::{StateBackend, StateReader};
pub(super) use acdd_state::types::{
    BlackboardTopic, FindingItem, FindingSeverity, IsolationMode, NodeStatus, RejectionFindings,
    RejectionKind, RunStatus, SubmitAction, TerminalStatus, TraceStartInput, WorktreeLifecycle,
};
pub(super) use acdd_state::usecases::dto::{
    BlackboardPostReq, ListReq, ReopenReq, RunReq, ShowReq, StartReq, StatusReq, SubmitReq,
};
pub(super) use acdd_state::usecases::{
    StateCommand, StateCommandOutput, StateEngine, StateQuery, StateQueryEngine, StateQueryOutput,
};
pub(super) use acdd_state::workflow::ResolvedWorkflow;
pub(super) use serde_json::json;
pub(super) use std::collections::BTreeMap;
pub(super) use std::fs;
pub(super) use std::path::PathBuf;
pub(super) use std::sync::Arc;

mod audit_and_wave1;
mod budget_net_loc;
mod claim_verify_archive;
mod unsalted_p7_preflight;

#[test]
fn seam_run_workflow_runner_required_and_dry_run_in_place() {
    let tmp = make_temp_dir("run-cmd");
    let cfg = base_config(tmp.path());
    let (_, provider) = build_provider_with_mock(&cfg.modules);
    let harness = RunHarness::in_memory().unwrap();
    harness
        .seed_run(&build_rich_graph(
            tmp.path(),
            "run-auto-001",
            IsolationMode::InPlace,
        ))
        .unwrap();

    match harness
        .execute(
            &cfg,
            &provider,
            StateCommand::Run(RunReq {
                run: Some("run-auto-001".to_owned()),
                jobs: Some(4),
                allow_main: false,
                dry_run: true,
            }),
        )
        .unwrap()
    {
        StateCommandOutput::Run(resp) => {
            assert_eq!(resp.report.waves_executed, 0);
            assert!(resp
                .report
                .halted_reason
                .as_deref()
                .is_some_and(|s| s.contains("jobs=1")));
        }
        other => panic!("unexpected Run dry_run output: {other:?}"),
    }
    assert_eq!(
        harness
            .execute(
                &cfg,
                &provider,
                StateCommand::Run(RunReq {
                    run: Some("run-auto-001".to_owned()),
                    jobs: Some(1),
                    allow_main: false,
                    dry_run: false
                })
            )
            .unwrap_err()
            .code,
        ErrorCode::WorkflowRunnerRequired
    );
    let t1_build = harness
        .load_run_graph(&RunId::new("run-auto-001").unwrap())
        .unwrap()
        .unwrap()
        .nodes
        .into_iter()
        .find(|n| n.node_id.as_str() == "task:t1:build")
        .unwrap();
    assert_eq!(t1_build.status, NodeStatus::Ready);
    assert_eq!(t1_build.claim_revision, 0);

    // #10: managed worktree RoleDef.runner executes inside `claim_resp.worktree`, not primary.
    let wt_tmp = make_temp_dir("run-wt-cwd");
    let wt_root = wt_tmp.path();
    let _ = init_git_repo(wt_root, "main");
    let wt_p = write_profile(wt_root, "wt_runner.yaml", "version: 2\ninherit: code\ngit:\n  isolation: worktree\n  worktrees: managed\ncommands:\n  test:\n    command: \"true\"\n    test_filter: \"--filter {test}\"\n  check: { command: \"true\" }\n  lint: { command: \"true\" }\nagents:\n  builder:\n    mode: subagent\n    runner: \"pwd > .acdd_runner_cwd\"\ngates:\n  - id: tasks\n    swarm:\n      over: spec.tasks\n      gates:\n        - id: build\n          agent: builder\n          proof: none\n          save: commit\n");
    let wt_cfg = base_config(wt_root);
    let (_, wt_prov) = build_provider_with_mock(&wt_cfg.modules);
    let wt_engine = StateEngine::open(wt_cfg, wt_prov).unwrap();
    let wt_start = start_run(
        &wt_engine,
        StartReq {
            goal: Some("Run inside managed task worktree".to_owned()),
            workflow: Some(wt_p),
            worktree: true,
            ..StartReq::default()
        },
    )
    .unwrap();
    assert_eq!(
        wt_engine
            .execute(StateCommand::Run(RunReq {
                run: Some(wt_start.run.run_id.to_string()),
                jobs: Some(1),
                allow_main: false,
                dry_run: false
            }))
            .unwrap_err()
            .code,
        ErrorCode::RunnerNoSubmission
    );
    let task_wt_dir = wt_root
        .join(".worktrees")
        .join(format!("{}-goal", wt_start.run.run_name));
    assert!(task_wt_dir.join(".acdd_runner_cwd").is_file());
    assert!(!wt_root.join(".acdd_runner_cwd").exists());
}

#[test]
fn goal_scope_follows_declared_spec_plan_capability_not_workflow_filename() {
    let workflow = |extra: &str| {
        format!("version: 2\ninherit: base\ngit:\n  isolation: in_place\nsave: none\n{extra}gates:\n  - id: plan\n    proof: none\n")
    };
    let unrelated_proof =
        "proofs:\n  spec_plan:\n    description: plan\n    schema: { type: object }\n";
    for (file, extra, scoped) in [
        ("renamed_planning.yaml", "goal_scope: spec_planning\n", true),
        ("spec_planning.yaml", "", false),
        ("unrelated_proof.yaml", unrelated_proof, false),
        ("explicit_planning.yaml", "goal_scope: explicit\n", false),
    ] {
        let tmp = make_temp_dir("spec-plan-capability");
        let root = tmp.path();
        let _ = init_git_repo(root, "main");
        let path = write_profile(root, file, &workflow(extra));
        let cfg = base_config(root);
        let (_, prov) = build_provider_with_mock(&cfg.modules);
        let eng = StateEngine::open(cfg, prov).unwrap();
        let started = start_run(
            &eng,
            StartReq {
                goal: Some("Plan".to_owned()),
                workflow: Some(path),
                ..StartReq::default()
            },
        )
        .unwrap();
        let rid = started.run.run_id.as_str();
        let claim = claim_node(
            &eng,
            rid,
            "plan",
            "w1",
            Some("host-a:1:1"),
            false,
            false,
            None,
        );
        let owners = &claim.unwrap().contract["owners"];
        assert_eq!(
            owners.as_array().is_some_and(|o| !o.is_empty()),
            scoped,
            "{file}: {owners}"
        );
    }
}

#[test]
fn seam_lazy_scope_admission_takes_repo_lock_once_for_both_save_policies() {
    // A lazily scoped build that admits a new path must commit the extension exactly once under
    // `repo.lock`: non-`save: none` gates reuse the verify lock (a second acquisition deadlocks),
    // while `save: none` gates acquire it for the admission alone.
    for (label, save) in [("save_none", "none"), ("save_snapshot", "{ snapshot: {} }")] {
        let tmp = make_temp_dir("lazy-lock");
        let repo = tmp.path();
        init_git_repo(repo, "feat/lazy-lock");
        let profile = write_profile(
            repo,
            "lazy.yaml",
            &format!(
                "version: 2\ninherit: none\nagents:\n  builder: {{ mode: subagent }}\ncommands:\n  test_cmd: {{ command: \"true\" }}\ngit: {{ isolation: worktree, worktrees: managed }}\ngates:\n  - id: tasks\n    swarm:\n      over: spec.tasks\n      gates:\n        - id: build\n          agent: builder\n          proof: command\n          command: test_cmd\n          save: {save}\n"
            ),
        );
        fs::create_dir_all(repo.join("docs/milestones")).unwrap();
        fs::write(repo.join("docs/milestones/AC-021.md"), "---\nid: AC-021\ntitle: Lazy lock\nstatus: planned\n---\n### task: t1\n```yaml\ntask_ref: t1\nscope: [src/lib.rs]\n```\n").unwrap();
        let cfg = base_config(repo);
        let (_, provider) = build_provider_with_mock(&cfg.modules);
        let engine = StateEngine::open(cfg, provider).unwrap();
        let rid = start_run(
            &engine,
            StartReq {
                spec_path: Some("docs/milestones/AC-021.md".to_owned()),
                workflow: Some(profile),
                worktree: true,
                ..StartReq::default()
            },
        )
        .unwrap()
        .run
        .run_id
        .to_string();
        let claim = claim_node(&engine, &rid, "t1.build", "b1", None, false, false, None).unwrap();
        fs::write(PathBuf::from(&claim.worktree).join("README.md"), "# lazy\n").unwrap();
        let verify = verify_node(
            &engine,
            &rid,
            "t1.build",
            "b1",
            None,
            Some(claim.claim_revision),
        )
        .unwrap();
        assert!(verify.passed, "{label}");
        let reclaim =
            claim_node(&engine, &rid, "t1.build", "b1", None, false, false, None).unwrap();
        assert!(
            reclaim.contract["extended_scope"]
                .as_array()
                .is_some_and(
                    |arr| arr.iter().any(|e| e["path"].as_str() == Some("README.md")
                        && e["reason"].as_str() == Some("auto:lazy_scope"))
                ),
            "{label}: README.md must be admitted as auto:lazy_scope"
        );
    }
}

/// Whether a thread of this process holds a second descriptor on `lock_path`'s inode while
/// contending on the bounded polling lock before `thread` finishes.
#[cfg(target_os = "linux")]
fn waits_on_flock<T>(
    lock_path: &std::path::Path,
    thread: &std::thread::ScopedJoinHandle<'_, T>,
) -> bool {
    use std::os::unix::fs::MetadataExt;
    let target = fs::metadata(lock_path).unwrap();
    let (dev, ino) = (target.dev(), target.ino());
    while !thread.is_finished() {
        let count = fs::read_dir("/proc/self/fd")
            .unwrap()
            .filter_map(|e| e.ok())
            .filter(|e| fs::metadata(e.path()).is_ok_and(|m| m.dev() == dev && m.ino() == ino))
            .count();
        if count >= 2 {
            return true;
        }
        std::thread::yield_now();
    }
    false
}

#[cfg(target_os = "linux")]
#[test]
fn seam_save_none_lazy_admission_rechecks_owners_under_contended_repo_lock() {
    // A `save: none` plan admitting nothing completes while another holder keeps `repo.lock`. An
    // admitting plan waits for the lock, then re-reads spec `owners` narrowed meanwhile and fails closed.
    let spec = "---\nid: AC-022\ntitle: Lazy owners\nstatus: planned\nowners: [README.md, src]\n---\n### task: t1\n```yaml\ntask_ref: t1\nscope: [src/lib.rs]\n```\n";
    for (changed, admits) in [("src/lib.rs", false), ("README.md", true)] {
        let tmp = make_temp_dir("lazy-owners");
        let repo = tmp.path();
        init_git_repo(repo, "feat/lazy-owners");
        let profile = write_profile(
            repo,
            "lazy.yaml",
            "version: 2\ninherit: none\nagents:\n  builder: { mode: subagent }\ncommands:\n  test_cmd: { command: \"true\" }\ngit: { isolation: worktree, worktrees: managed }\ngates:\n  - id: tasks\n    swarm:\n      over: spec.tasks\n      gates:\n        - id: build\n          agent: builder\n          proof: command\n          command: test_cmd\n          save: none\n",
        );
        fs::create_dir_all(repo.join("docs/milestones")).unwrap();
        fs::write(repo.join("docs/milestones/AC-022.md"), spec).unwrap();
        let cfg = base_config(repo);
        let (_, provider) = build_provider_with_mock(&cfg.modules);
        let engine = StateEngine::open(cfg, provider).unwrap();
        let run = start_run(
            &engine,
            StartReq {
                spec_path: Some("docs/milestones/AC-022.md".to_owned()),
                workflow: Some(profile),
                worktree: true,
                ..StartReq::default()
            },
        )
        .unwrap()
        .run;
        let rid = run.run_id.to_string();
        let run_spec = PathBuf::from(run.worktree.unwrap()).join("docs/milestones/AC-022.md");
        let claim = claim_node(&engine, &rid, "t1.build", "b1", None, false, false, None).unwrap();
        let task_wt = PathBuf::from(&claim.worktree);
        fs::create_dir_all(task_wt.join("src")).unwrap();
        fs::write(task_wt.join(changed), "// lazy\n").unwrap();

        let lock_path = repo.join(".git/acdd/repo.lock");
        let held = acdd_core::platform::lock::acquire_exclusive(&lock_path).unwrap();
        let outcome = std::thread::scope(|s| {
            let verify = s.spawn(|| {
                verify_node(
                    &engine,
                    &rid,
                    "t1.build",
                    "b1",
                    None,
                    Some(claim.claim_revision),
                )
            });
            if admits {
                assert!(
                    waits_on_flock(&lock_path, &verify),
                    "an admitting save:none plan must wait for repo.lock"
                );
                fs::write(&run_spec, spec.replace("[README.md, src]", "[src]")).unwrap();
                drop(held);
            }
            verify.join().unwrap()
        });
        if admits {
            assert_eq!(outcome.unwrap_err().code, ErrorCode::OutOfScopeChanges);
            // Restore the run spec digest so the reclaim below can bind the claim again.
            fs::write(&run_spec, spec).unwrap();
        } else {
            assert!(
                outcome.unwrap().passed,
                "zero-admission verify runs under a held repo.lock"
            );
        }
        let reclaim =
            claim_node(&engine, &rid, "t1.build", "b1", None, false, false, None).unwrap();
        assert!(
            !reclaim.contract["extended_scope"]
                .as_array()
                .is_some_and(|arr| arr.iter().any(|e| e["path"].as_str() == Some(changed))),
            "{changed} must not be admitted"
        );
    }
}

#[test]
fn claim_grounder_and_held_quarantine_matrix() {
    let tmp = make_temp_dir("claim-grounder");
    let root = tmp.path();
    init_git_repo(root, "main");
    fs::create_dir_all(root.join("docs/milestones")).unwrap();
    fs::create_dir_all(root.join("docs/incidents")).unwrap();
    fs::create_dir_all(root.join("docs/notes")).unwrap();
    fs::create_dir_all(root.join("docs/task_cites")).unwrap();
    fs::write(root.join("a.txt"), "line1\nline2\nline3\n").unwrap();
    fs::write(
        root.join("docs/milestones/AC-CG.md"),
        "---\nid: AC-CG\ntitle: Claim Grounder\nstatus: planned\n---\n### task: t1\n```yaml\ntask_ref: t1\nscope: [a.txt, docs/incidents/, docs/notes/, docs/task_cites/]\n```\n",
    )
    .unwrap();
    let wf = write_profile(
        root,
        "cg.yaml",
        "version: 2\ninherit: code\ngit: { isolation: in_place, worktrees: manual }\ngates:\n  - id: design\n    gates:\n      - id: synthesize\n        agent: architect\n        proof: blueprint\n        pass: review\n      - id: review\n        agent: independent_reviewer\n        proof: none\n        independent_from: [synthesize]\n  - id: tasks\n    swarm:\n      over: spec.tasks\n      gates:\n        - id: build\n          agent: builder\n          checks: [docs.specs]\n          save: readonly\n",
    );
    git_ok(root, &["add", "."]);
    git_ok(root, &["commit", "-m", "seed cg"]);
    let head = String::from_utf8(
        std::process::Command::new("git")
            .args(["-C", root.to_str().unwrap(), "rev-parse", "HEAD"])
            .output()
            .unwrap()
            .stdout,
    )
    .unwrap();
    let head = head.trim().to_owned();

    let mut cfg = base_config(root);
    let incident_item = acdd_core::config::schema::SpecItemConfig {
        item: Some("entry".to_owned()),
        citation_fields: vec!["refs".to_owned()],
        fields: Some(acdd_core::contracts::schema::SchemaDef {
            additional_properties: Some(
                acdd_core::contracts::schema::AdditionalPropertiesDef::Boolean(true),
            ),
            ..acdd_core::contracts::schema::SchemaDef::object()
        }),
    };
    let mut incidents = acdd_core::config::SpecConfig {
        path: Some("docs/incidents".to_owned()),
        ..Default::default()
    };
    incidents.items.insert("entries".to_owned(), incident_item);
    cfg.spec_collections
        .insert("incidents".to_owned(), incidents);
    let mut notes = acdd_core::config::SpecConfig {
        path: Some("docs/notes".to_owned()),
        ..Default::default()
    };
    notes.items.insert(
        "notes".to_owned(),
        acdd_core::config::schema::SpecItemConfig {
            item: Some("note".to_owned()),
            citation_fields: Vec::new(),
            fields: Some(acdd_core::contracts::schema::SchemaDef {
                additional_properties: Some(
                    acdd_core::contracts::schema::AdditionalPropertiesDef::Boolean(true),
                ),
                ..acdd_core::contracts::schema::SchemaDef::object()
            }),
        },
    );
    cfg.spec_collections.insert("notes".to_owned(), notes);
    let mut task_cites = acdd_core::config::SpecConfig {
        path: Some("docs/task_cites".to_owned()),
        ..Default::default()
    };
    task_cites.items.insert(
        "tasks".to_owned(),
        acdd_core::config::schema::SpecItemConfig {
            item: Some("task".to_owned()),
            citation_fields: vec!["refs".to_owned()],
            fields: Some(acdd_core::contracts::schema::SchemaDef {
                additional_properties: Some(
                    acdd_core::contracts::schema::AdditionalPropertiesDef::Boolean(true),
                ),
                ..acdd_core::contracts::schema::SchemaDef::object()
            }),
        },
    );
    cfg.spec_collections
        .insert("task_cites".to_owned(), task_cites);

    let (_, prov) = build_provider_with_mock(&cfg.modules);
    let eng = StateEngine::open(cfg.clone(), prov.clone()).unwrap();
    let rid = start_run(
        &eng,
        StartReq {
            spec_path: Some("docs/milestones/AC-CG.md".to_owned()),
            workflow: Some(wf),
            in_place: true,
            ..StartReq::default()
        },
    )
    .unwrap()
    .run
    .run_id;
    let syn_c = claim_node(
        &eng,
        rid.as_str(),
        "design.synthesize",
        "arch",
        None,
        false,
        false,
        None,
    )
    .unwrap();
    // Post a real blackboard entry so F1 proves `#<id>` resolves while `#999999` is held.
    let bb_id = match eng
        .execute(StateCommand::BlackboardPost(BlackboardPostReq {
            run: Some(rid.as_str().to_owned()),
            node: Some("design.synthesize".to_owned()),
            recipient_node: None,
            subtask_ref: None,
            gate: None,
            author: "arch".to_owned(),
            topic: BlackboardTopic::Decisions,
            payload: "seed decision".to_owned(),
        }))
        .unwrap()
    {
        StateCommandOutput::BlackboardPost(resp) => resp.entry.id.unwrap(),
        other => panic!("unexpected blackboard response: {other:?}"),
    };
    let bb_ok = format!("#{bb_id}");
    let make_ev = |syms: &[&str], commits: &[&str], spans: &[&str], cites: &[&str]| {
        json!({
            "cited_invariants": ["INV-AGENT-CLAIMS-GROUNDED"],
            "cited_symbols": syms,
            "citations": cites,
            "commits": commits,
            "file_spans": spans,
            "global_negative_boundaries": ["none"],
            "blackboard_decision_id": bb_ok,
            "rejected_alternatives": [{
                "option": "none",
                "steelman_strength": "n/a",
                "killer_evidence": "INV-SINGLE-OWNER",
                "revisit_when": "never"
            }],
            "tasks": {
                "t1": {
                    "layer": "state",
                    "summary": "cg",
                    "exported_interfaces": ["ClaimGrounder"],
                    "negative_boundaries": ["no hardcoded memories"],
                    "incoming_seams": [],
                    "outgoing_seams": [],
                    "canonical_owners": ["crates/acdd-state/src/usecases/verify/claims.rs"],
                    "mechanism_rules": ["ground all"],
                    "consumers": ["verify_memory_spec_evidence"],
                    "edge_cases": ["stale index"],
                    "reference_patterns": ["memory_evidence"],
                    "max_net_loc": 300
                }
            }
        })
    };

    // Held rows: unresolved symbol, F2 exact diagnostic correlation, F1 bogus blackboard ID,
    // non-ancestor commit, OOB span, workspace escape.
    for (label, syms, commits, spans, cites) in [
        ("renamed_symbol", vec!["renamed_fn"], vec![], vec![], vec![]),
        (
            "exact_diag_match",
            vec!["Foo", "FooBar_missing"],
            vec![],
            vec![],
            vec![],
        ),
        (
            "bad_blackboard",
            vec!["valid_fn"],
            vec![],
            vec![],
            vec!["#999999"],
        ),
        (
            "bad_commit",
            vec!["valid_fn"],
            vec!["commit:deadbeef"],
            vec![],
            vec![],
        ),
        (
            "oob_span",
            vec!["valid_fn"],
            vec![],
            vec!["a.txt:L1-L99"],
            vec![],
        ),
        (
            "escape_path",
            vec!["valid_fn"],
            vec![],
            vec!["../outside.txt"],
            vec![],
        ),
    ] {
        let mut req = pass_req(
            rid.as_str(),
            "design.synthesize",
            "arch",
            Some(syn_c.claim_revision),
            true,
        );
        req.custom_evidence = Some(make_ev(&syms, &commits, &spans, &cites));
        let err = submit_req(&eng, req).unwrap_err();
        assert_eq!(err.code, ErrorCode::ClaimHeld, "{label}: {err}");
        if label == "exact_diag_match" {
            assert!(
                err.message.contains("FooBar_missing") && !err.message.contains("'sym:Foo'"),
                "valid sibling Foo must not be held by FooBar_missing: {err}"
            );
        }
    }

    // R2-02: wrong citation kind in commits, non-string array entry, and scalar key must fail closed.
    for (label, mut ev) in [
        (
            "file_in_commits",
            make_ev(&["valid_fn"], &["a.txt"], &[], &[]),
        ),
        ("non_string_commit", json!({ "commits": [123] })),
        ("scalar_symbols", json!({ "cited_symbols": "valid_fn" })),
    ] {
        if label != "file_in_commits" {
            let mut base = make_ev(&[], &[], &[], &[]);
            for (k, v) in ev.as_object().unwrap() {
                base[k] = v.clone();
            }
            ev = base;
        }
        let mut req = pass_req(
            rid.as_str(),
            "design.synthesize",
            "arch",
            Some(syn_c.claim_revision),
            true,
        );
        req.custom_evidence = Some(ev);
        assert_eq!(
            submit_req(&eng, req).unwrap_err().code,
            ErrorCode::ClaimHeld,
            "{label}"
        );
    }

    // F4: stale claim_revision must not be masked by CLAIM_HELD.
    let mut stale_req = pass_req(
        rid.as_str(),
        "design.synthesize",
        "arch",
        Some(syn_c.claim_revision + 99),
        true,
    );
    stale_req.custom_evidence = Some(make_ev(&["missing_fn"], &[], &[], &[]));
    assert_eq!(
        submit_req(&eng, stale_req).unwrap_err().code,
        ErrorCode::StaleClaimRevision
    );

    // Grounded row passes submit (including real blackboard `#<id>` citation).
    let commit_cite = format!("commit:{head}");
    let mut ok_req = pass_req(
        rid.as_str(),
        "design.synthesize",
        "arch",
        Some(syn_c.claim_revision),
        true,
    );
    ok_req.custom_evidence = Some(make_ev(
        &["valid_fn"],
        &[&commit_cite],
        &["a.txt:L1-L2"],
        &[&bb_ok],
    ));
    submit_req(&eng, ok_req).unwrap();

    // Advance past design.review to verify-level collection grounding (F7).
    let rev_c = claim_node(
        &eng,
        rid.as_str(),
        "design.review",
        "rev",
        None,
        false,
        false,
        None,
    )
    .unwrap();
    submit_req(
        &eng,
        pass_req(
            rid.as_str(),
            "design.review",
            "rev",
            Some(rev_c.claim_revision),
            true,
        ),
    )
    .unwrap();
    let b_c = claim_node(
        &eng,
        rid.as_str(),
        "t1.build",
        "b1",
        None,
        false,
        false,
        None,
    )
    .unwrap();

    // Undeclared `notes` collection skips citation grounding through `verify`.
    fs::write(
        root.join("docs/notes/N-1.md"),
        "---\nid: N-1\ntitle: Note\nspec: notes\nstatus: active\n---\n### note: n1\n```yaml\nrefs: [missing_note_sym]\n```\n",
    )
    .unwrap();
    let v_notes = verify_node(
        &eng,
        rid.as_str(),
        "t1.build",
        "b1",
        None,
        Some(b_c.claim_revision),
    )
    .unwrap();
    assert!(
        v_notes.passed,
        "undeclared collection must skip: {v_notes:?}"
    );

    // Declared `incidents` collection quarantines unresolved citation through `verify`.
    fs::write(
        root.join("docs/incidents/INC-1.md"),
        "---\nid: INC-1\ntitle: Incident\nspec: incidents\nstatus: active\n---\n### entry: e1\n```yaml\nrefs: [missing_inc_sym]\n```\n",
    )
    .unwrap();
    let err = verify_node(
        &eng,
        rid.as_str(),
        "t1.build",
        "b1",
        None,
        Some(b_c.claim_revision),
    )
    .unwrap_err();
    assert!(
        err.code == ErrorCode::GateVerificationFailed && err.message.contains("CLAIM_HELD"),
        "expected CLAIM_HELD failure for declared collection: {err}"
    );
    fs::remove_file(root.join("docs/incidents/INC-1.md")).unwrap();

    // R2-01: schema-declared citation_fields on projected `tasks` items are grounded through `verify`.
    fs::write(
        root.join("docs/task_cites/TC-1.md"),
        "---\nid: TC-1\ntitle: TaskCite\nspec: task_cites\nstatus: active\n---\n### task: t1\n```yaml\nrefs: [missing_task_sym]\n```\n",
    )
    .unwrap();
    let err_task = verify_node(
        &eng,
        rid.as_str(),
        "t1.build",
        "b1",
        None,
        Some(b_c.claim_revision),
    )
    .unwrap_err();
    assert!(
        err_task.code == ErrorCode::GateVerificationFailed
            && err_task.message.contains("CLAIM_HELD"),
        "expected CLAIM_HELD failure for tasks citation_fields: {err_task}"
    );
}
