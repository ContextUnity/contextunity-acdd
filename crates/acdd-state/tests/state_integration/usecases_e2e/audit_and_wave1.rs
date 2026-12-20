use super::*;
use acdd_state::usecases::StateEngineConfig;

/// Shared audit/git repo: `audit` workflow, a plan spec bound to the JSON-report workflow, and a code+docs+http provider.
struct Audit {
    _tmp: tempfile::TempDir,
    root: PathBuf,
    cfg: StateEngineConfig,
    eng: StateEngine,
    audit_profile: String,
}

fn audit_fixture() -> Audit {
    let audit_tmp = make_temp_dir("audit-report-e2e");
    let audit_root = audit_tmp.path();
    let _ = init_git_repo(audit_root, "main");
    fs::create_dir_all(audit_root.join("docs/plans")).unwrap();
    let audit_p = write_profile(
        audit_root,
        "audit.yaml",
        r#"version: 2
inherit: base
git: { isolation: in_place, worktrees: manual }
save: none
agents:
  auditor: { mode: subagent, reuse: on_reject }
  independent_reviewer: { mode: subagent, reuse: never }
proofs:
  recon_map:
    description: "Attack surface, entrypoints, sensitive sinks, and invariants in scope"
    schema:
      type: object
      required: [scope_summary, entrypoints, sensitive_sinks, invariants_in_play]
      properties:
        scope_summary: { type: string }
        entrypoints: { type: array, items: { type: string } }
        sensitive_sinks: { type: array, items: { type: string } }
        invariants_in_play: { type: array, items: { type: string } }
  candidate_findings:
    description: "Grounded candidate findings"
    schema:
      type: object
      required: [summary, candidates]
      properties:
        summary: { type: string }
        candidates: { type: array, items: { type: object } }
  audit_report:
    description: "Triaged audit report"
    schema:
      type: object
      required: [summary]
      properties:
        summary: { type: string }
        confirmed_findings: { type: array, items: { type: object } }
contours:
  claims: { description: "Claims", criteria: ["Verify"] }
  correctness: { description: "Correctness", criteria: ["Verify"] }
  security: { description: "Security", criteria: ["Verify"] }
  architecture: { description: "Architecture", criteria: ["Verify"] }
  administration: { description: "Administration", criteria: ["Verify"] }
gates:
  - id: recon
    agent: auditor
    proof: recon_map
    context: [paths.instructions, docs.invariants]
    save: { readonly: { immutable: true } }
    pass: analyze
  - id: analyze
    agent: auditor
    proof: candidate_findings
    contours: [correctness, security, architecture]
    context: [paths.instructions, docs.invariants]
    save: { readonly: { immutable: true } }
    pass: triage
  - id: triage
    agent: independent_reviewer
    proof: audit_report
    contours: [claims, security, architecture, administration]
    independent_from: [analyze]
    need: [recon, analyze]
    context: [paths.instructions, docs.invariants]
    save: { readonly: { immutable: true, report: ".acdd/reports/{run_name}.md" } }
    fail: analyze
"#,
    );
    let plan_commit_p = write_profile(
        audit_root,
        "audit_json.yaml",
        "version: 2\ninherit: .acdd/workflows/audit.yaml\ngit: { isolation: worktree, worktrees: managed }\nsave: commit\ngates_patch:\n  - id: triage\n    save:\n      commit:\n        report: \".acdd/reports/{spec_id}-{gate_id}.json\"\n",
    );
    fs::write(
        audit_root.join("docs/plans/PLAN-001.md"),
        format!("---\nid: PLAN-001\ntitle: In-Place Audit Plan\nstatus: planned\nworkflow: {plan_commit_p}\n---\nAudit auth boundaries.\n"),
    )
    .unwrap();
    let mut audit_cfg = base_config(audit_root);
    audit_cfg.spec_collections.insert(
        "plans".to_owned(),
        acdd_core::config::SpecConfig {
            path: Some("docs/plans".to_owned()),
            prefixes: vec!["PLAN".to_owned()],
            ..Default::default()
        },
    );
    let (audit_http, _) = build_provider_with_mock(&audit_cfg.modules);
    let audit_prov = std::sync::Arc::new(
        acdd_core::ports::CompositeDomainProvider::with_module_flags(
            vec![
                std::sync::Arc::new(StubDomainProvider::new(
                    "code",
                    acdd_core::ports::DomainCapabilities {
                        context: vec![
                            acdd_core::ports::ContextCapability::simple("symbols"),
                            acdd_core::ports::ContextCapability::simple("tests"),
                            acdd_core::ports::ContextCapability::simple("external_callers"),
                            acdd_core::ports::ContextCapability::simple("review_signals"),
                        ],
                        ..acdd_core::ports::DomainCapabilities::default()
                    },
                )),
                std::sync::Arc::new(StubDomainProvider::new(
                    "docs",
                    acdd_core::ports::DomainCapabilities {
                        context: vec![
                            acdd_core::ports::ContextCapability::simple("invariants"),
                            acdd_core::ports::ContextCapability::simple("workspace_config"),
                        ],
                        supports_collection_context: true,
                        ..acdd_core::ports::DomainCapabilities::default()
                    },
                )),
                audit_http as std::sync::Arc<dyn acdd_core::ports::DomainProvider>,
            ],
            BTreeMap::from([
                ("code".to_owned(), true),
                ("docs".to_owned(), true),
                ("http".to_owned(), true),
            ]),
        )
        .unwrap(),
    );
    let eng = StateEngine::open(audit_cfg.clone(), audit_prov).unwrap();
    Audit {
        root: audit_root.to_path_buf(),
        _tmp: audit_tmp,
        cfg: audit_cfg,
        eng,
        audit_profile: audit_p,
    }
}

/// Claim `node` as `worker` without a fingerprint and pass it with `evidence`.
fn claim_and_pass(
    eng: &StateEngine,
    rid: &str,
    node: &str,
    worker: &str,
    evidence: serde_json::Value,
) -> acdd_state::usecases::dto::SubmitResp {
    let claim = claim_node(eng, rid, node, worker, None, false, false, None).unwrap();
    let mut sub = pass_req(rid, node, worker, Some(claim.claim_revision), false);
    sub.custom_evidence = Some(evidence);
    submit_req(eng, sub).unwrap()
}

#[test]
fn seam_git_e2e_audit_markdown_report_and_predecessor_proofs() {
    // 7. Audit pipeline (`recon -> analyze -> triage`): predecessor_proofs propagation and `save.report` (.md).
    let Audit {
        _tmp,
        root: audit_root,
        eng: audit_eng,
        audit_profile: audit_p,
        ..
    } = audit_fixture();

    // 7a. Example `audit` workflow goal run writes Markdown report `.acdd/reports/{run_name}.md` and propagates `predecessor_proofs`.
    let a_start = start_run(
        &audit_eng,
        StartReq {
            goal: Some("Audit auth entrypoints".to_owned()),
            workflow: Some(audit_p),
            scope: vec!["src/auth.rs".to_owned()],
            run_name: Some(RunName::new("audit-md").unwrap()),
            ..StartReq::default()
        },
    )
    .unwrap();
    assert_eq!(a_start.run.isolation, IsolationMode::InPlace);
    let a_rid = a_start.run.run_id.as_str();
    let recon_c = claim_node(
        &audit_eng,
        a_rid,
        "recon",
        "auditor-1",
        Some("host-a:301:1"),
        false,
        false,
        None,
    )
    .unwrap();
    assert_eq!(recon_c.contract["owners"], json!(["src/auth.rs"]));
    let mut recon_sub = pass_req(
        a_rid,
        "recon",
        "auditor-1",
        Some(recon_c.claim_revision),
        false,
    );
    recon_sub.custom_evidence = Some(json!({
        "scope_summary": "auth endpoints",
        "entrypoints": ["login_handler"],
        "sensitive_sinks": ["sql_query"],
        "invariants_in_play": ["INV-AUTH"]
    }));
    submit_req(&audit_eng, recon_sub).unwrap();

    let analyze_c = claim_node(
        &audit_eng,
        a_rid,
        "analyze",
        "auditor-1",
        Some("host-a:301:1"),
        false,
        false,
        None,
    )
    .unwrap();
    assert_eq!(
        analyze_c
            .pre_task_slice
            .as_ref()
            .and_then(|s| s["predecessor_proofs"]["recon"]["scope_summary"].as_str()),
        Some("auth endpoints")
    );
    let mut analyze_sub = pass_req(
        a_rid,
        "analyze",
        "auditor-1",
        Some(analyze_c.claim_revision),
        false,
    );
    analyze_sub.custom_evidence = Some(json!({
        "summary": "1 candidate traced",
        "candidates": [{
            "id": "F-01", "category": "injection", "severity": "high",
            "location": "src/auth.rs:42", "trace": ["login_handler -> sql_query"],
            "violated_invariant_or_cwe": "CWE-89", "remediation": "Use bound parameters"
        }]
    }));
    submit_req(&audit_eng, analyze_sub).unwrap();

    let triage_c = claim_node(
        &audit_eng,
        a_rid,
        "triage",
        "reviewer-9",
        Some("host-a:302:1"),
        false,
        false,
        None,
    )
    .unwrap();
    assert!(triage_c
        .pre_task_slice
        .as_ref()
        .and_then(|s| s["predecessor_proofs"]["recon"].as_object())
        .is_some());
    assert!(triage_c
        .pre_task_slice
        .as_ref()
        .and_then(|s| s["predecessor_proofs"]["analyze"].as_object())
        .is_some());
    let mut triage_sub = pass_req(
        a_rid,
        "triage",
        "reviewer-9",
        Some(triage_c.claim_revision),
        false,
    );
    triage_sub.summary = Some("Audit triage finished".to_owned());
    triage_sub.custom_evidence = Some(json!({
        "verdict": "findings",
        "summary": "Confirmed F-01",
        "confirmed_findings": [{
            "id": "F-01", "category": "injection", "severity": "high",
            "location": "src/auth.rs:42", "trace": ["login_handler -> sql_query"],
            "violated_invariant_or_cwe": "CWE-89", "remediation": "Use bound parameters"
        }],
        "dismissed_count": 0
    }));
    let triage_resp = submit_req(&audit_eng, triage_sub).unwrap();
    assert_eq!(
        triage_resp.report_path.as_deref(),
        Some(".acdd/reports/audit-md.md")
    );
    let md_report = fs::read_to_string(audit_root.join(".acdd/reports/audit-md.md")).unwrap();
    assert!(
        md_report.contains("# Report: audit-md (triage)")
            && md_report.contains("Audit triage finished")
            && md_report.contains("Confirmed F-01")
            && md_report.contains("### `recon`")
    );
}

#[test]
fn seam_git_e2e_in_place_neutralizes_save_commit_and_writes_json_report() {
    let Audit {
        _tmp,
        root: audit_root,
        eng: audit_eng,
        ..
    } = audit_fixture();

    // 7b. `--in-place` neutralizes `save: commit` -> `none` and materializes `.json` `save.report`.
    let p_start = start_run(
        &audit_eng,
        StartReq {
            spec_path: Some("docs/plans/PLAN-001.md".to_owned()),
            run_name: Some(RunName::new("plan-json").unwrap()),
            in_place: true,
            ..StartReq::default()
        },
    )
    .unwrap();
    assert_eq!(p_start.run.isolation, IsolationMode::InPlace);
    let resolved_plan: ResolvedWorkflow = serde_json::from_str(&p_start.run.profile_json).unwrap();
    assert_eq!(resolved_plan.git.isolation, IsolationMode::InPlace);
    assert_eq!(resolved_plan.git.worktrees, WorktreeLifecycle::Manual);
    assert_eq!(resolved_plan.save, acdd_state::types::SaveAction::None);
    assert_eq!(
        resolved_plan
            .gates
            .iter()
            .find(|g| g.id == "triage")
            .unwrap()
            .save
            .post_action(),
        acdd_state::types::SaveAction::None
    );

    let p_rid = p_start.run.run_id.as_str();
    claim_and_pass(
        &audit_eng,
        p_rid,
        "recon",
        "auditor-1",
        json!({ "scope_summary": "plan scope", "entrypoints": [], "sensitive_sinks": [], "invariants_in_play": [] }),
    );
    claim_and_pass(
        &audit_eng,
        p_rid,
        "analyze",
        "auditor-1",
        json!({ "summary": "clean", "candidates": [] }),
    );
    let pt_resp = claim_and_pass(
        &audit_eng,
        p_rid,
        "triage",
        "reviewer-9",
        json!({ "verdict": "pass", "summary": "No issues", "confirmed_findings": [], "dismissed_count": 0 }),
    );
    assert!(pt_resp.committed_oid.is_none());
    assert_eq!(
        pt_resp.report_path.as_deref(),
        Some(".acdd/reports/PLAN-001-triage.json")
    );
    let json_report: serde_json::Value = serde_json::from_str(
        &fs::read_to_string(audit_root.join(".acdd/reports/PLAN-001-triage.json")).unwrap(),
    )
    .unwrap();
    assert_eq!(json_report["spec_id"], "PLAN-001");
    assert_eq!(json_report["proof"]["verdict"], "pass");
}

#[test]
fn seam_wave1_in_place_flag_conflict_and_yaml_in_place_survives_rebind() {
    // 8. Wave 1 hardening contracts on the shared audit/git repo:
    //    (a) Conflicting `--in-place` + `--worktree` rejected;
    //    (b) YAML `git.isolation: in_place` neutralizes `save: commit` -> `none` & `sync --rebind-profile` preserves it;
    let Audit {
        _tmp,
        root: audit_root,
        cfg: audit_cfg,
        eng: audit_eng,
        ..
    } = audit_fixture();
    assert_eq!(
        start_run(
            &audit_eng,
            StartReq {
                spec_path: Some("docs/plans/PLAN-001.md".to_owned()),
                in_place: true,
                worktree: true,
                ..StartReq::default()
            }
        )
        .unwrap_err()
        .code,
        ErrorCode::WorkflowSchemaInvalid
    );

    let yaml_ip = write_profile(
        &audit_root,
        "yaml_ip.yaml",
        "version: 2\ninherit: none\ngit: { isolation: in_place, worktrees: managed }\nsave: commit\ngates:\n  - id: g1\n    proof: none\n    save: commit\n",
    );
    let yip_s = start_run(
        &audit_eng,
        StartReq {
            spec_path: Some("docs/plans/PLAN-001.md".to_owned()),
            run_name: Some(RunName::new("yaml-ip").unwrap()),
            workflow: Some(yaml_ip),
            ..StartReq::default()
        },
    )
    .unwrap();
    let yip_prof: ResolvedWorkflow = serde_json::from_str(&yip_s.run.profile_json).unwrap();
    assert_eq!(
        (
            yip_prof.git.isolation,
            yip_prof.git.worktrees,
            yip_prof.save
        ),
        (
            IsolationMode::InPlace,
            WorktreeLifecycle::Manual,
            acdd_state::types::SaveAction::None
        )
    );
    assert_eq!(
        yip_prof.gates[0].save.post_action(),
        acdd_state::types::SaveAction::None
    );
    audit_eng
        .execute(StateCommand::Sync(acdd_state::usecases::dto::SyncReq {
            run: Some(yip_s.run.run_id.to_string()),
            rebind_workflow: true,
            rebind_base: false,
        }))
        .unwrap();
    let rebound_run = reader_for(&audit_cfg)
        .load_run_graph(&yip_s.run.run_id)
        .unwrap()
        .unwrap()
        .run;
    let rebound_prof: ResolvedWorkflow = serde_json::from_str(&rebound_run.profile_json).unwrap();
    assert_eq!(
        (rebound_prof.git.isolation, rebound_prof.save),
        (IsolationMode::InPlace, acdd_state::types::SaveAction::None)
    );
    assert_eq!(
        rebound_prof.gates[0].save.post_action(),
        acdd_state::types::SaveAction::None
    );
    clear_run(&audit_eng, yip_s.run.run_id.as_str());
}

/// Seed the `AC-W1` spec on the audit repo and open an engine with its own mock provider.
fn w1_engine(
    audit: &Audit,
) -> (
    Arc<MockHttpProvider>,
    StateEngine,
    Arc<acdd_core::ports::CompositeDomainProvider>,
) {
    fs::create_dir_all(audit.root.join("docs/milestones")).unwrap();
    fs::write(
        audit.root.join("docs/milestones/AC-W1.md"),
        "---\nid: AC-W1\ntitle: Wave1 Hardening\nstatus: planned\n---\n### task: t1\n```yaml\ntask_ref: t1\nscope: [src/lib.rs]\n```\n",
    )
    .unwrap();
    git_ok(&audit.root, &["add", "."]);
    git_ok(&audit.root, &["commit", "-m", "seed w1 hardening"]);
    let (mock, prov) = build_provider_with_mock(&audit.cfg.modules);
    let eng = StateEngine::open(audit.cfg.clone(), prov.clone()).unwrap();
    (mock, eng, prov)
}

#[test]
fn seam_wave1_managed_claim_rollback_plugin_worktree_clear_and_force_reclaim() {
    // (c)-(e) Managed worktree: dirty non-force clear preserves run, rejected claim leaks no worktree,
    // `--force` re-claim updates parent_task.worktree/branch, plugin tool receives task worktree,
    // and `index_generation` change invalidates the cached verify trace.
    let audit = audit_fixture();
    let (audit_root, audit_cfg) = (audit.root.clone(), audit.cfg.clone());
    let w1_p = write_profile(
        &audit_root,
        "w1_mgr.yaml",
        "version: 2\ninherit: none\ngit: { isolation: worktree, worktrees: managed }\ngates:\n  - id: tasks\n    swarm:\n      over: spec.tasks\n      gates:\n        - id: build\n          proof: none\n          checks: [{ check: http.headers }]\n          save: none\n",
    );
    let (w1_mock, w1_eng, w1_prov) = w1_engine(&audit);
    let w1_s = start_run(
        &w1_eng,
        StartReq {
            spec_path: Some("docs/milestones/AC-W1.md".to_owned()),
            run_name: Some(RunName::new("w1-mgr").unwrap()),
            workflow: Some(w1_p),
            ..StartReq::default()
        },
    )
    .unwrap();
    let w1_rid = w1_s.run.run_id.as_str();
    let mut w1_tiny = audit_cfg.clone();
    w1_tiny.response_policy.max_output_bytes = 32;
    let w1_tiny_eng = StateEngine::open(w1_tiny, w1_prov.clone()).unwrap();
    assert_eq!(
        claim_node(
            &w1_tiny_eng,
            w1_rid,
            "t1.build",
            "w-tiny",
            None,
            false,
            false,
            None
        )
        .unwrap_err()
        .code,
        ErrorCode::GuidanceBudgetExceeded
    );
    assert!(
        !audit_root.join(".worktrees/w1-mgr-t1").exists(),
        "failed claim preflight/assemble must roll back managed task worktree"
    );

    let w1_c = claim_node(&w1_eng, w1_rid, "t1.build", "w-1", None, false, false, None).unwrap();
    let task_wt_path = PathBuf::from(&w1_c.worktree);
    assert!(task_wt_path.is_dir());

    // Plugin tool with `node: Some("t1.build")` resolves task worktree rather than run.worktree.
    match w1_eng
        .execute(StateCommand::CallPluginTool(
            acdd_state::usecases::dto::CallPluginToolReq {
                tool_name: "http_probe".to_owned(),
                args: json!({ "url": "https://example.test" }),
                run: Some(w1_rid.to_owned()),
                node: Some("t1.build".to_owned()),
                worktree: None,
            },
        ))
        .unwrap()
    {
        StateCommandOutput::CallPluginTool(resp) => {
            let acdd_core::ports::DomainToolOutput::Json(val) = resp.output else {
                panic!("expected json output");
            };
            assert_eq!(val["worktree"].as_str(), Some(w1_c.worktree.as_str()));
        }
        other => panic!("unexpected CallPluginTool output: {other:?}"),
    }

    // (e) `index_generation` change between `verify` and `submit` invalidates cached trace.
    w1_mock.set_index_gen(1);
    let v_gen1 = verify_node(
        &w1_eng,
        w1_rid,
        "t1.build",
        "w-1",
        None,
        Some(w1_c.claim_revision),
    )
    .unwrap();
    w1_mock.set_index_gen(2);
    let stale = pass_req(w1_rid, "t1.build", "w-1", Some(w1_c.claim_revision), false);
    assert_eq!(
        submit_req(&w1_eng, stale).unwrap_err().code,
        ErrorCode::TaskProofUnobserved
    );
    let v_gen2 = verify_node(
        &w1_eng,
        w1_rid,
        "t1.build",
        "w-1",
        None,
        Some(w1_c.claim_revision),
    )
    .unwrap();
    assert_ne!(
        v_gen1.execution_digest, v_gen2.execution_digest,
        "changing FreshnessObservation::Passed.index_generation must change execution_digest"
    );

    // Non-force `clear` on dirty worktree fails BEFORE pruning active run or emitting a tombstone!
    fs::write(task_wt_path.join("dirty.txt"), "uncommitted\n").unwrap();
    assert_eq!(
        w1_eng
            .execute(StateCommand::Clear(acdd_state::usecases::dto::ClearReq {
                run: Some(w1_rid.to_owned()),
                reason: Some("try non-force".to_owned()),
                force: false,
                purge: false,
            }))
            .unwrap_err()
            .code,
        ErrorCode::ExternalGitDrift
    );
    assert!(
        reader_for(&audit_cfg)
            .load_run_graph(&w1_s.run.run_id)
            .unwrap()
            .is_some(),
        "rejected non-force clear must NOT prune active run"
    );
    assert!(
        reader_for(&audit_cfg)
            .load_tombstone(&w1_s.run.run_id)
            .unwrap()
            .is_none(),
        "rejected non-force clear must NOT emit a pending tombstone"
    );
    assert!(task_wt_path.join("dirty.txt").exists());

    // `--force` re-claim with alternate worktree updates `parent_task.worktree` and `parent_task.branch`.
    let alt_wt = audit_root.join("alt-task-wt");
    git_ok(
        &audit_root,
        &[
            "worktree",
            "add",
            "-b",
            "feat/alt-t1",
            alt_wt.to_str().unwrap(),
        ],
    );
    let _ = claim_node(
        &w1_eng,
        w1_rid,
        "t1.build",
        "w-1",
        None,
        true,
        false,
        Some(alt_wt.clone()),
    )
    .unwrap();
    let snap_after_force = reader_for(&audit_cfg)
        .load_run_graph(&w1_s.run.run_id)
        .unwrap()
        .unwrap();
    let parent_t1 = snap_after_force
        .nodes
        .iter()
        .find(|n| n.node_id.as_str() == "task:t1")
        .unwrap();
    assert_eq!(parent_t1.branch.as_deref(), Some("feat/alt-t1"));
    assert_eq!(
        parent_t1
            .worktree
            .as_deref()
            .map(|p| acdd_core::fs::path_identity::canonicalize_macos_var(std::path::Path::new(p))),
        Some(acdd_core::fs::path_identity::canonicalize_macos_var(
            &alt_wt
        ))
    );

    // Explicit `--force` clear cleans managed worktrees and prunes cleanly.
    clear_run(&w1_eng, w1_rid);
    git_ok(
        &audit_root,
        &["worktree", "remove", "--force", alt_wt.to_str().unwrap()],
    );
    git_ok(&audit_root, &["branch", "-D", "feat/alt-t1"]);
    #[expect(clippy::let_underscore_must_use, reason = "worktree already removed")]
    // allow-discard: worktree already removed in test teardown
    let _ = acdd_state::git_ops::worktree::remove_worktree_and_branch(
        &audit_root,
        Some(&task_wt_path),
        Some("task/w1-mgr-t1"),
        true,
    );
}

#[test]
fn seam_wave1_multi_check_verify_submit_preserves_post_mutation_index_generation() {
    // Multi-check verify -> submit preserves post-mutation `index_generation` from later checks.
    let audit = audit_fixture();
    let (w1_mock, w1_eng, _) = w1_engine(&audit);
    let mc_p = write_profile(
        &audit.root,
        "mc_gen.yaml",
        "version: 2\ninherit: none\ngit: { isolation: in_place, worktrees: manual }\ngates:\n  - id: tasks\n    swarm:\n      over: spec.tasks\n      gates:\n        - id: build\n          proof: none\n          checks: [{ check: http.headers }, { check: http.bump_gen }]\n          save: none\n",
    );
    let mc_s = start_run(
        &w1_eng,
        StartReq {
            spec_path: Some("docs/milestones/AC-W1.md".to_owned()),
            workflow: Some(mc_p),
            in_place: true,
            ..StartReq::default()
        },
    )
    .unwrap();
    let mc_rid = mc_s.run.run_id.as_str();
    let mc_c = claim_node(
        &w1_eng, mc_rid, "t1.build", "w-mc", None, false, false, None,
    )
    .unwrap();
    w1_mock.set_index_gen(1);
    assert_eq!(w1_mock.index_gen(), 1);
    let mc_v = verify_node(
        &w1_eng,
        mc_rid,
        "t1.build",
        "w-mc",
        None,
        Some(mc_c.claim_revision),
    )
    .unwrap();
    assert!(mc_v.passed && mc_v.check_results.len() == 2);
    assert_eq!(w1_mock.index_gen(), 2);
    // Post-verify mutation must make submit recompute a newer generation and fail closed.
    w1_mock.set_index_gen(3);
    assert_eq!(
        submit_req(
            &w1_eng,
            pass_req(mc_rid, "t1.build", "w-mc", Some(mc_c.claim_revision), false)
        )
        .unwrap_err()
        .code,
        ErrorCode::TaskProofUnobserved
    );
    w1_mock.set_index_gen(2);
    let mc_sub = submit_req(
        &w1_eng,
        pass_req(mc_rid, "t1.build", "w-mc", Some(mc_c.claim_revision), false),
    )
    .unwrap();
    assert_eq!(mc_sub.new_node_status, NodeStatus::Completed);
}

#[test]
fn seam_save_none_verify_observes_changed_paths_per_check_capability() {
    // (check, declared observes_changed_paths; None = unresolved): only observing checks receive
    // the save-none changed paths at verify and submit, so only their post-verify edits go stale.
    for (check, observes) in [
        ("scan", Some(true)),
        ("headers", Some(false)),
        ("missing", None),
    ] {
        let audit = audit_fixture();
        let (mock, eng, _) = w1_engine(&audit);
        let profile = write_profile(
            &audit.root,
            "observe.yaml",
            &format!("version: 2\ninherit: none\ngit: {{ isolation: in_place, worktrees: manual }}\ngates:\n  - id: tasks\n    swarm:\n      over: spec.tasks\n      gates:\n        - id: build\n          proof: none\n          checks: [{{ check: http.{check} }}]\n          save: none\n"),
        );
        let start = start_run(
            &eng,
            StartReq {
                spec_path: Some("docs/milestones/AC-W1.md".to_owned()),
                workflow: Some(profile),
                in_place: true,
                ..StartReq::default()
            },
        );
        let Some(observes) = observes else {
            // Unresolved checks fail closed at start, before any changed-path scan.
            let code = start.unwrap_err().code;
            assert_eq!(code, ErrorCode::DomainCapabilityUnavailable);
            assert_eq!(mock.seen_check_paths(check), None);
            continue;
        };
        let start = start.unwrap();
        let rid = start.run.run_id.as_str();
        let claim = claim_node(&eng, rid, "t1.build", "w-obs", None, false, false, None).unwrap();
        let rev = Some(claim.claim_revision);
        let verify = || verify_node(&eng, rid, "t1.build", "w-obs", None, rev).unwrap();
        let submit = || submit_req(&eng, pass_req(rid, "t1.build", "w-obs", rev, false));
        fs::create_dir_all(audit.root.join("src")).unwrap();
        fs::write(audit.root.join("src/lib.rs"), "pub fn changed() {}\n").unwrap();
        assert!(verify().passed, "{check}");
        let seen = mock.seen_check_paths(check).expect("check ran");
        assert_eq!(seen.is_empty(), !observes, "{check}: {seen:?}");
        fs::write(audit.root.join("src/lib.rs"), "pub fn edited() {}\n").unwrap();
        if observes {
            assert_eq!(submit().unwrap_err().code, ErrorCode::TaskProofUnobserved);
            assert!(verify().passed, "{check}: re-verify after the edit");
        }
        assert_eq!(submit().unwrap().new_node_status, NodeStatus::Completed);
        let seen = mock.seen_check_paths(check).expect("freshness observed");
        assert_eq!(seen.is_empty(), !observes, "{check} submit: {seen:?}");
    }
}
