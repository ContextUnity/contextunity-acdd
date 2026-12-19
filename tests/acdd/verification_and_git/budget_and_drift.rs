use super::super::support::{base_engine_config, git_cmd, init_git_repo_on_branch, TestProvider};
use super::baseline_tree;
use super::review_signals::{claim, findings, submit, submit_req};
use crate::common::Workspace;
use acdd_core::config::Adapter;
use acdd_core::errors::ErrorCode;
use acdd_core::path_policy::WorkspacePathPolicy;
use acdd_core::ports::BudgetFactsReq;
use acdd_state::context::BudgetStatus;
use acdd_state::git_ops::snapshot::current_scope_tree;
use acdd_state::types::{
    BlackboardTopic, FindingSeverity, NodeStatus, RejectionKind, SubmitAction,
};
use acdd_state::usecases::dto::{BlackboardPostReq, RunReq, StartReq, SubmitReq, VerifyReq};
use acdd_state::usecases::{StateCommand, StateCommandOutput, StateEngine};
use contextunity_acdd::state_bridge::services::build_domain_providers;
use serde_json::{json, Value};
use std::fs;

/// `tasks` swarm (build -> review -> rearchitect/deliver) plus `finish`, shared by both drift workflows.
const DRIFT_TASKS_AND_FINISH: &str = r#"  - id: tasks
    swarm:
      over: spec.tasks
      gates:
        - id: build
          agent: builder
          proof: none
          save: readonly
          pass: review
        - id: review
          agent: independent_reviewer
          proof: drift_review
          independent_from: [build]
          need: [build]
          pass: deliver
          fail:
            architectural_drift:
              to: rearchitect
              reset_context: true
            defect: build
        - id: rearchitect
          agent: architect
          proof: none
          pass: build
        - id: deliver
          need: [build, review]
  - id: finish
    need: [tasks.deliver]
    save: commit
"#;

const DRIFT_WORKFLOW_HEAD: &str = r#"version: 2
inherit: code
git: { isolation: in_place, worktrees: manual }
limits: { max_review_cycles: 2 }
commands:
  test:
    command: "true"
    test_filter: "--filter {test}"
  build_check: { command: "true" }
  verify_all: { command: "true" }
proofs:
  drift_review:
    rejection_kinds: [architectural_drift, defect]
    schema: { type: object }
gates:
  - id: blueprint_synthesis
    gates:
      - id: synthesize
        agent: architect
        proof: blueprint
        pass: review
      - id: review
        agent: independent_reviewer
        proof: none
        independent_from: [synthesize]
"#;

/// In-place run of `AC-DRIFT` with a blueprint `max_net_loc` of 2, claimed at `t1.build` with an
/// overrunning working tree.
struct Drift {
    _ws: Workspace,
    engine: StateEngine,
    rid: String,
    build_rev: u32,
    build_budget: Option<BudgetStatus>,
    review_slice: Option<Value>,
}

fn drift_fixture() -> Drift {
    let ws = Workspace::new();
    init_git_repo_on_branch(ws.root(), "dev");
    ws.write(".gitignore", ".acdd/\n");
    ws.write("tests/t1_seam.rs", "#[test] fn seam_ok() {}\n");
    ws.write("src/lib.rs", "pub fn base() -> i32 { 1 }\n");
    ws.write(
        "docs/milestones/AC-DRIFT.md",
        "---\nid: AC-DRIFT\ntitle: Drift Seam\nstatus: planned\n---\n# Drift\n\n### task: t1\n```yaml\ntask_ref: t1\ntarget: Exercise max_net_loc and architectural_drift seams\nscope: [src/lib.rs, tests/t1_seam.rs]\n```\n",
    );
    ws.write(
        ".acdd/workflows/drift.yaml",
        &format!("{DRIFT_WORKFLOW_HEAD}{DRIFT_TASKS_AND_FINISH}"),
    );
    git_cmd(ws.root(), &["add", "."]);
    git_cmd(ws.root(), &["commit", "-m", "seed drift spec"]);

    let engine = StateEngine::open(
        base_engine_config(ws.root()),
        TestProvider::full_composite(),
    )
    .unwrap();
    let StateCommandOutput::Start(start) = engine
        .execute(StateCommand::Start(StartReq {
            spec_path: Some("docs/milestones/AC-DRIFT.md".to_owned()),
            workflow: Some(".acdd/workflows/drift.yaml".to_owned()),
            in_place: true,
            ..StartReq::default()
        }))
        .unwrap()
    else {
        panic!("expected StartResp");
    };
    let rid = start.run.run_id.to_string();

    let c_syn = claim(&engine, &rid, "blueprint_synthesis.synthesize", "w-arch");
    let synthesize = SubmitReq {
        claim_revision: Some(c_syn.claim_revision),
        custom_evidence: Some(json!({
            "cited_invariants": ["INV-SINGLE-OWNER"],
            "cited_symbols": ["base"],
            "global_negative_boundaries": ["none"],
            "blackboard_decision_id": "bb-01",
            "rejected_alternatives": [{
                "option": "duplicate helper",
                "steelman_strength": "keeps change local",
                "killer_evidence": "INV-SINGLE-OWNER",
                "revisit_when": "owners diverge"
            }],
            "tasks": {
                "t1": {
                    "layer": "core",
                    "summary": "extend base cleanly",
                    "exported_interfaces": ["base"],
                    "negative_boundaries": ["no shadow helpers"],
                    "canonical_owners": ["src/lib.rs::base"],
                    "mechanism_rules": ["stay within max_net_loc unless escalated"],
                    "consumers": ["src/lib.rs::base — extend cleanly"],
                    "edge_cases": ["net prod delta > max_net_loc -> fail closed"],
                    "reference_patterns": ["src/lib.rs::base"],
                    "max_net_loc": 2,
                    "incoming_seams": [],
                    "outgoing_seams": []
                }
            }
        })),
        ..submit_req(
            &rid,
            "blueprint_synthesis.synthesize",
            "w-arch",
            SubmitAction::Pass,
        )
    };
    submit(&engine, synthesize).unwrap();
    let c_syn_rev = claim(&engine, &rid, "blueprint_synthesis.review", "w-rev");
    let review_pass = SubmitReq {
        claim_revision: Some(c_syn_rev.claim_revision),
        ..submit_req(
            &rid,
            "blueprint_synthesis.review",
            "w-rev",
            SubmitAction::Pass,
        )
    };
    submit(&engine, review_pass).unwrap();

    let c_b1 = claim(&engine, &rid, "t1.build", "w-build");
    ws.write(
        "tests/t1_seam.rs",
        &(0..8)
            .map(|i| format!("#[test] fn seam_{i}() {{}}\n"))
            .collect::<String>(),
    );
    ws.write(
        "src/lib.rs",
        "pub fn base() -> i32 { 1 }\npub fn a() {}\npub fn b() {}\npub fn c() {}\npub fn d() {}\n",
    );
    Drift {
        _ws: ws,
        engine,
        rid,
        build_rev: c_b1.claim_revision,
        build_budget: c_b1.budget,
        review_slice: c_syn_rev.pre_task_slice.clone(),
    }
}

impl Drift {
    fn build_pass(&self) -> SubmitReq {
        SubmitReq {
            claim_revision: Some(self.build_rev),
            ..submit_req(&self.rid, "t1.build", "w-build", SubmitAction::Pass)
        }
    }

    fn post_decision(&self, author: &str, payload: &str) {
        self.engine
            .execute(StateCommand::BlackboardPost(BlackboardPostReq {
                run: Some(self.rid.clone()),
                node: Some("t1.build".to_owned()),
                recipient_node: None,
                subtask_ref: None,
                gate: Some("build".to_owned()),
                author: author.to_owned(),
                topic: BlackboardTopic::Decisions,
                payload: payload.to_owned(),
            }))
            .unwrap();
    }

    /// Live budget on the `VerifyResp` of the current build claim.
    fn verify_budget(&self) -> Option<BudgetStatus> {
        let StateCommandOutput::Verify(resp) = self
            .engine
            .execute(StateCommand::Verify(VerifyReq {
                run: Some(self.rid.clone()),
                node: "t1.build".to_owned(),
                worker_id: Some("w-build".parse().unwrap()),
                test_target: None,
                claim_revision: Some(self.build_rev),
                worktree: None,
            }))
            .unwrap()
        else {
            panic!("expected VerifyResp");
        };
        resp.budget
    }

    fn approve_budget_as_architect(&self) {
        self.post_decision(
            "architect",
            "{\"approved_max_net_loc\": 4, \"reason\": \"justified helper expansion\"}",
        );
    }
}

#[test]
fn blueprint_max_net_loc_overrun_fails_closed_unless_architect_escalates() {
    let mut d = drift_fixture();
    assert!(
        d.review_slice
            .as_ref()
            .and_then(|s| s.pointer("/predecessor_proofs/synthesize/tasks/t1/summary"))
            .is_some(),
        "blueprint_synthesis.review must receive synthesize blueprint proof in pre_task_slice: {:?}",
        d.review_slice
    );
    let budget_err = submit(&d.engine, d.build_pass()).unwrap_err();
    assert_eq!(budget_err.code, ErrorCode::GateVerificationFailed);
    assert!(
        budget_err.message.contains("max_net_loc"),
        "unexpected budget error: {budget_err}"
    );
    // Claim, verify, and submit share one budget derivation; the latest numeric approval governs `remaining`.
    let budget = |max_net_loc, approved, net_loc, remaining| {
        Some(BudgetStatus {
            max_net_loc,
            approved,
            net_loc,
            remaining,
        })
    };
    // Verify reports the live overrun: +4 production lines against max_net_loc 2.
    assert_eq!(d.verify_budget(), budget(Some(2), None, 4, Some(-2)));

    d.post_decision("w-build", "Budget exception denied.");
    assert_eq!(
        submit(&d.engine, d.build_pass()).unwrap_err().code,
        ErrorCode::GateVerificationFailed
    );
    d.post_decision(
        "w-build",
        "{\"approved_max_net_loc\": 10, \"reason\": \"self-approved attempt\"}",
    );
    let self_override_err = submit(&d.engine, d.build_pass()).unwrap_err();
    assert_eq!(self_override_err.code, ErrorCode::GateVerificationFailed);
    assert!(
        self_override_err
            .message
            .contains("cannot be self-approved"),
        "unexpected self-override error: {self_override_err}"
    );

    d.approve_budget_as_architect();
    assert_eq!(d.build_budget, budget(Some(2), None, 0, Some(2)));
    let reclaimed = claim(&d.engine, &d.rid, "t1.build", "w-build");
    assert_eq!(reclaimed.budget, budget(Some(2), Some(4), 0, Some(4)));
    let md = acdd_state::context::render_claim_prompt_markdown(&reclaimed, None);
    assert!(
        md.contains("- Budget: net_loc `0` | max_net_loc `2` | approved `4` | remaining `4`"),
        "{md}"
    );
    d.build_rev = reclaimed.claim_revision;
    assert_eq!(d.verify_budget(), budget(Some(2), Some(4), 4, Some(0)));
    // An `i64::MAX` approval never overflows `remaining`, for growing and shrinking production deltas alike.
    d.post_decision(
        "architect",
        &format!("{{\"approved_max_net_loc\": {}}}", i64::MAX),
    );
    let max = Some(i64::MAX);
    assert_eq!(
        d.verify_budget(),
        budget(Some(2), max, 4, Some(i64::MAX - 4))
    );
    d._ws.write("src/lib.rs", "");
    assert_eq!(d.verify_budget(), budget(Some(2), max, -1, max));
    submit(&d.engine, d.build_pass()).unwrap();
}

#[test]
fn architectural_drift_rejection_routes_through_rearchitect_and_resets_builder_context() {
    let d = drift_fixture();
    let (engine, rid) = (&d.engine, d.rid.as_str());
    d.approve_budget_as_architect();
    submit(engine, d.build_pass()).unwrap();

    let c_rev = claim(engine, rid, "t1.review", "w-rev");
    let drift = SubmitReq {
        claim_revision: Some(c_rev.claim_revision),
        rejection_findings: Some(findings(
            RejectionKind::architectural_drift(),
            FindingSeverity::High,
            "src/lib.rs",
            "shadow helpers bypass canonical owner",
            "duplicated helper",
            "route via rearchitect",
        )),
        ..submit_req(rid, "t1.review", "w-rev", SubmitAction::Reject)
    };
    submit(engine, drift).unwrap();

    let c_rearch = claim(engine, rid, "t1.rearchitect", "w-arch");
    let rearch_pass = SubmitReq {
        claim_revision: Some(c_rearch.claim_revision),
        ..submit_req(rid, "t1.rearchitect", "w-arch", SubmitAction::Pass)
    };
    submit(engine, rearch_pass).unwrap();

    let c_b2 = claim(engine, rid, "t1.build", "w-build");
    assert!(
        c_b2.context_reset_required,
        "t1.build claim after rearchitect must require builder context reset"
    );
    let rebuild_pass = SubmitReq {
        claim_revision: Some(c_b2.claim_revision),
        ..d.build_pass()
    };
    submit(engine, rebuild_pass).unwrap();
    let c_rev2 = claim(engine, rid, "t1.review", "w-rev");
    assert_eq!(
        c_rev2.review_cycles.map(|c| (c.count, c.limit)),
        Some((1, 2))
    );
    let defect = SubmitReq {
        claim_revision: Some(c_rev2.claim_revision),
        rejection_findings: Some(findings(
            RejectionKind::defect(),
            FindingSeverity::Low,
            "src/lib.rs",
            "still incomplete",
            "incomplete",
            "finish",
        )),
        ..submit_req(rid, "t1.review", "w-rev", SubmitAction::Reject)
    };
    let StateCommandOutput::Submit(rejected) = submit(engine, defect).unwrap() else {
        panic!("expected SubmitResp");
    };
    assert_eq!(rejected.new_node_status, NodeStatus::Escalated);
}

/// Driven via `StateCommand::Run` + `RoleDef.runner`: `defect` reuses session,
/// `ArchitecturalDrift` -> `rearchitect` rotates it and injects CONTEXT RESET banner on stdin.
#[test]
fn runner_drift_rotation_reuses_session_on_defect_and_rotates_on_architectural_drift() {
    let ws = Workspace::new();
    init_git_repo_on_branch(ws.root(), "dev");
    ws.write(".gitignore", ".acdd/\n");
    ws.write(
        "docs/milestones/AC-RUN-DRIFT.md",
        "---\nid: AC-RUN-DRIFT\ntitle: Runner Drift Rotation\nstatus: planned\n---\n# Run\n\n### task: t1\n```yaml\ntask_ref: t1\ntarget: Rotate builder session ID on architectural_drift\nscope: [src/lib.rs]\n```\n",
    );
    let acdd_bin = env!("CARGO_BIN_EXE_acdd");
    ws.write(
        ".acdd/runner-builder.sh",
        &format!(
            "#!/bin/sh\nset -eu\nPROMPT=$(cat)\nRESET=no\ncase \"$PROMPT\" in\n  *\"CONTEXT RESET REQUIRED\"*) RESET=yes ;;\nesac\nprintf 'build:%s:%s\\n' \"$ACDD_AGENT_SESSION_ID\" \"$RESET\" >> .acdd/role-sessions.log\nexec '{acdd_bin}' submit \"$ACDD_NODE_CURSOR\" --run \"$ACDD_RUN_ID\" --action pass --worker \"$ACDD_WORKER_ID\" --claim-revision \"$ACDD_CLAIM_REVISION\"\n"
        ),
    );
    ws.write(
        ".acdd/runner-review.sh",
        &format!(
            "#!/bin/sh\nset -eu\ncat >/dev/null\nif [ ! -f .acdd/defect-once ]; then\n  : > .acdd/defect-once\n  exec '{acdd_bin}' submit \"$ACDD_NODE_CURSOR\" --run \"$ACDD_RUN_ID\" --action reject --worker \"$ACDD_WORKER_ID\" --claim-revision \"$ACDD_CLAIM_REVISION\" --findings '{{\"kind\":\"defect\",\"summary\":\"minor defect\",\"items\":[{{\"severity\":\"low\",\"path\":\"src/lib.rs\",\"message\":\"typo\",\"remediation\":\"fix typo\"}}]}}'\nfi\nif [ ! -f .acdd/drift-once ]; then\n  : > .acdd/drift-once\n  exec '{acdd_bin}' submit \"$ACDD_NODE_CURSOR\" --run \"$ACDD_RUN_ID\" --action reject --worker \"$ACDD_WORKER_ID\" --claim-revision \"$ACDD_CLAIM_REVISION\" --findings '{{\"kind\":\"architectural_drift\",\"summary\":\"drift\",\"items\":[{{\"severity\":\"high\",\"path\":\"src/lib.rs\",\"message\":\"drift\",\"remediation\":\"rearchitect\"}}]}}'\nfi\nexec '{acdd_bin}' submit \"$ACDD_NODE_CURSOR\" --run \"$ACDD_RUN_ID\" --action pass --worker \"$ACDD_WORKER_ID\" --claim-revision \"$ACDD_CLAIM_REVISION\" --evidence '{{}}'\n"
        ),
    );
    ws.write(
        ".acdd/runner-arch.sh",
        &format!(
            "#!/bin/sh\nset -eu\ncat >/dev/null\nprintf 'arch:%s\\n' \"$ACDD_AGENT_SESSION_ID\" >> .acdd/role-sessions.log\nexec '{acdd_bin}' submit \"$ACDD_NODE_CURSOR\" --run \"$ACDD_RUN_ID\" --action pass --worker \"$ACDD_WORKER_ID\" --claim-revision \"$ACDD_CLAIM_REVISION\"\n"
        ),
    );
    let head = r#"version: 2
inherit: none
git: { isolation: in_place, worktrees: manual }
agents:
  builder:
    mode: subagent
    reuse: on_reject
    runner: "sh .acdd/runner-builder.sh"
  independent_reviewer:
    mode: subagent
    reuse: never
    runner: "sh .acdd/runner-review.sh"
  architect:
    mode: subagent
    runner: "sh .acdd/runner-arch.sh"
proofs:
  drift_review:
    rejection_kinds: [architectural_drift, defect]
    schema: { type: object }
gates:
"#;
    ws.write(
        ".acdd/workflows/drift-run.yaml",
        &format!("{head}{DRIFT_TASKS_AND_FINISH}"),
    );
    git_cmd(ws.root(), &["add", "."]);
    git_cmd(ws.root(), &["commit", "-m", "seed runner drift spec"]);

    let engine = StateEngine::open(
        base_engine_config(ws.root()),
        TestProvider::full_composite(),
    )
    .unwrap();
    let StateCommandOutput::Start(start) = engine
        .execute(StateCommand::Start(StartReq {
            spec_path: Some("docs/milestones/AC-RUN-DRIFT.md".to_owned()),
            workflow: Some(".acdd/workflows/drift-run.yaml".to_owned()),
            in_place: true,
            ..StartReq::default()
        }))
        .unwrap()
    else {
        panic!("expected StartResp");
    };
    let StateCommandOutput::Run(run_resp) = engine
        .execute(StateCommand::Run(RunReq {
            run: Some(start.run.run_id.to_string()),
            ..RunReq::default()
        }))
        .unwrap()
    else {
        panic!("expected RunResp");
    };
    assert_eq!(run_resp.report.halted_reason, None);

    let log = fs::read_to_string(ws.path(".acdd/role-sessions.log")).unwrap();
    let build_entries: Vec<(&str, &str)> = log
        .lines()
        .filter_map(|line| {
            let mut parts = line.split(':');
            match (parts.next(), parts.next(), parts.next()) {
                (Some("build"), Some(sid), Some(reset)) => Some((sid, reset)),
                _ => None,
            }
        })
        .collect();
    assert_eq!(
        build_entries.len(),
        3,
        "expected three builder invocations in role-sessions.log:\n{log}"
    );
    assert_eq!(build_entries[0].1, "no", "{log}");
    assert_eq!(build_entries[1].1, "no", "{log}");
    assert_eq!(build_entries[2].1, "yes", "{log}");
    assert_eq!(
        build_entries[0].0, build_entries[1].0,
        "defect rejection must reuse builder session:\n{log}"
    );
    assert_ne!(
        build_entries[1].0, build_entries[2].0,
        "architectural_drift -> rearchitect must rotate ACDD_AGENT_SESSION_ID:\n{log}"
    );
}

#[test]
fn scoped_prod_net_loc_is_content_bound_and_credits_only_inline_test_lines() {
    const MODULE: &str = "#[cfg(test)]\nmod tests {\n    fn a() {}\n    fn b() {}\n}\n";
    let lib = |prod: &str, tests: &str| {
        format!("{prod}pub fn base() {{}}\n#[cfg(test)]\nmod tests {{\n{tests}}}\n")
    };
    let encoder = "src/protocol/test/encoder.rs";
    let cases = [
        (
            "replacement keeps prod lines, drops inline test lines and test-role files",
            vec![("src/lib.rs", lib("", "    fn a() {}\n"))],
            vec![
                (
                    "src/lib.rs",
                    lib(
                        "fn p1() {}\nfn p2() {}\n",
                        "    fn a() {}\n    fn n1() {}\n    fn n2() {}\n",
                    ),
                ),
                (
                    "src/foo_tests.rs",
                    "fn x() {}\nfn y() {}\nfn z() {}\n".into(),
                ),
                ("tests/it.rs", "fn t() {}\n".repeat(10)),
            ],
            2 + 3,
            2 + 2 + 3,
            false,
        ),
        (
            "user diff.noprefix keeps inline test lines excluded",
            vec![("src/lib.rs", lib("", "    fn a() {}\n"))],
            vec![(
                "src/lib.rs",
                lib("fn p1() {}\n", "    fn a() {}\n    fn n1() {}\n"),
            )],
            1,
            1 + 1,
            true,
        ),
        (
            "declared production override counts prod lines and still drops inline test lines",
            vec![(encoder, "pub fn base() {}\n".into())],
            vec![(encoder, lib("fn p1() {}\nfn p2() {}\n", "    fn a() {}\n"))],
            2,
            0,
            false,
        ),
        (
            "whole test-module deletion is not credited to production",
            vec![("src/lib.rs", format!("pub fn base() {{}}\n{MODULE}"))],
            vec![(
                "src/lib.rs",
                "pub fn base() {}\nfn p1() {}\nfn p2() {}\nfn p3() {}\n".into(),
            )],
            3,
            3 - 5,
            false,
        ),
        (
            "test-role framework path stays excluded",
            vec![("src/lib.rs", "pub fn base() {}\n".into())],
            vec![
                ("src/lib.rs", "pub fn base() {}\nfn p1() {}\n".into()),
                ("src/spec_support/h.rs", "fn h() {}\n".repeat(4)),
            ],
            1,
            1 + 4,
            false,
        ),
    ];
    for (name, before, after, bound, fallback, noprefix) in cases {
        let ws = Workspace::new();
        let repo = ws.root();
        init_git_repo_on_branch(repo, "main");
        let adapter = Adapter {
            file_roles: acdd_core::file_roles::FileRolePatterns {
                test: vec!["spec_support".into()],
                production: vec![encoder.into()],
                ..Default::default()
            },
            ..Adapter::default()
        };
        ws.write(
            "acdd.yaml",
            &format!("roots: [src, tests]\nfile_roles:\n  test: [spec_support]\n  production: [{encoder}]\n"),
        );
        if noprefix {
            git_cmd(repo, &["config", "diff.noprefix", "true"]);
        }
        for (path, content) in &before {
            ws.write(path, content);
        }
        git_cmd(repo, &["add", "."]);
        git_cmd(repo, &["commit", "-m", "baseline"]);
        let baseline = git_cmd(repo, &["rev-parse", "HEAD"]);
        for (path, content) in &after {
            ws.write(path, content);
        }
        let policy = WorkspacePathPolicy::default();
        let tree = current_scope_tree(repo, None, &policy).expect("tree");
        let provider = build_domain_providers(
            repo,
            &adapter,
            &crate::common::lint_of(repo, &adapter),
            None,
            Vec::new(),
        )
        .unwrap();
        let facts_req = BudgetFactsReq {
            worktree: repo.to_path_buf(),
            baseline: baseline.clone(),
            candidate_tree: tree.clone(),
            scope: Vec::new(),
            path_policy: policy.clone(),
            alt_object_dir: None,
        };
        let facts = provider.budget_test_facts(&facts_req).expect("facts");
        let net = |facts: Option<&acdd_core::ports::BudgetTestFacts>| {
            acdd_state::usecases::submit::compute_scoped_prod_net_loc(
                repo,
                &baseline,
                &tree,
                &[],
                &policy,
                facts,
                None,
            )
            .expect("net loc")
        };
        assert_eq!(net(Some(&facts)), bound, "{name}");
        assert_eq!(net(None), fallback, "{name} (fallback)");
        ws.write("src/lib.rs", "pub fn changed_after_the_candidate() {}\n");
        ws.build();
        let again = provider
            .budget_test_facts(&facts_req)
            .expect("facts after reindex");
        assert_eq!(net(Some(&again)), bound, "{name} (after reindex)");
        let stale = acdd_core::ports::BudgetTestFacts {
            candidate_tree: baseline_tree(repo),
            ..facts
        };
        assert_eq!(net(Some(&stale)), fallback, "{name} (stale facts)");
    }
}
