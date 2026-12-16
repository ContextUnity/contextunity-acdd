use super::super::support::{base_engine_config, git_cmd, init_git_repo_on_branch, TestProvider};
use super::baseline_tree;
use crate::common::Workspace;
use acdd_core::config::Adapter;
use acdd_core::contracts::ids::WorkerId;
use acdd_core::errors::ErrorCode;
use acdd_core::path_policy::WorkspacePathPolicy;
use acdd_core::ports::BudgetFactsReq;
use acdd_state::git_ops::snapshot::current_scope_tree;
use acdd_state::types::{
    BlackboardTopic, FindingItem, FindingSeverity, NodeStatus, RejectionFindings, RejectionKind,
    SubmitAction,
};
use acdd_state::usecases::dto::{BlackboardPostReq, ClaimReq, RunReq, StartReq, SubmitReq};
use acdd_state::usecases::{StateCommand, StateCommandOutput, StateEngine};
use contextunity_acdd::state_bridge::services::build_domain_providers;
use std::fs;

#[test]
fn blueprint_max_net_loc_and_architectural_drift_runner_seams() {
    let providers = TestProvider::full_composite();

    // (a) `blueprint.max_net_loc` budget overrun fails closed on `tasks.build` unless escalated in `decisions`,
    // and `tasks.review` rejecting with `ArchitecturalDrift` routes through `tasks.rearchitect` -> `pass: build`
    // setting `ClaimResp.context_reset_required == true`.
    {
        let ws = Workspace::new();
        init_git_repo_on_branch(ws.root(), "dev");
        ws.write(".gitignore", ".acdd/\n");
        ws.write("tests/t1_seam.rs", "#[test] fn seam_ok() {}\n");
        ws.write(
            "docs/milestones/AC-DRIFT.md",
            "---\nid: AC-DRIFT\ntitle: Drift Seam\nstatus: planned\n---\n# Drift\n\n### task: t1\n```yaml\ntask_ref: t1\ntarget: Exercise max_net_loc and architectural_drift seams\nscope: [src/lib.rs, tests/t1_seam.rs]\n```\n",
        );
        ws.write(
            ".acdd/workflows/drift.yaml",
            r#"version: 2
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
  - id: tasks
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
"#,
        );
        git_cmd(ws.root(), &["add", "."]);
        git_cmd(ws.root(), &["commit", "-m", "seed drift spec"]);

        let engine = StateEngine::open(base_engine_config(ws.root()), providers.clone()).unwrap();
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

        let w_arch = WorkerId::new("w-arch").unwrap();
        let w_rev = WorkerId::new("w-rev").unwrap();
        let w_build = WorkerId::new("w-build").unwrap();

        let StateCommandOutput::Claim(c_syn) = engine
            .execute(StateCommand::Claim(ClaimReq {
                run: Some(rid.clone()),
                node: Some("blueprint_synthesis.synthesize".to_owned()),
                worker_id: w_arch.clone(),
                session_fingerprint: None,
                force: false,
                steal_remote: false,
                worktree: None,
                detail: Default::default(),
            }))
            .unwrap()
        else {
            panic!("expected ClaimResp");
        };
        engine
            .execute(StateCommand::Submit(Box::new(SubmitReq {
                run: Some(rid.clone()),
                node: "blueprint_synthesis.synthesize".to_owned(),
                action: SubmitAction::Pass,
                worker_id: w_arch.clone(),
                claim_revision: Some(c_syn.claim_revision),
                test_target: None,
                rejection_findings: None,
                custom_evidence: Some(serde_json::json!({
                    "cited_invariants": ["INV-SINGLE-OWNER"],
                    "cited_symbols": ["base"],
                    "global_negative_boundaries": ["none"],
                    "blackboard_decision_id": "bb-01",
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
                verified_invariants: Vec::new(),
                summary: None,
                allow_main: false,
                worktree: None,
            })))
            .unwrap();
        let StateCommandOutput::Claim(c_syn_rev) = engine
            .execute(StateCommand::Claim(ClaimReq {
                run: Some(rid.clone()),
                node: Some("blueprint_synthesis.review".to_owned()),
                worker_id: w_rev.clone(),
                session_fingerprint: None,
                force: false,
                steal_remote: false,
                worktree: None,
                detail: Default::default(),
            }))
            .unwrap()
        else {
            panic!("expected ClaimResp");
        };
        assert!(
            c_syn_rev
                .pre_task_slice
                .as_ref()
                .and_then(|s| s.pointer("/predecessor_proofs/synthesize/tasks/t1/summary"))
                .is_some(),
            "blueprint_synthesis.review must receive synthesize blueprint proof in pre_task_slice: {:?}",
            c_syn_rev.pre_task_slice
        );
        engine
            .execute(StateCommand::Submit(Box::new(SubmitReq {
                run: Some(rid.clone()),
                node: "blueprint_synthesis.review".to_owned(),
                action: SubmitAction::Pass,
                worker_id: w_rev.clone(),
                claim_revision: Some(c_syn_rev.claim_revision),
                test_target: None,
                rejection_findings: None,
                custom_evidence: None,
                verified_invariants: Vec::new(),
                summary: None,
                allow_main: false,
                worktree: None,
            })))
            .unwrap();

        let StateCommandOutput::Claim(c_b1) = engine
            .execute(StateCommand::Claim(ClaimReq {
                run: Some(rid.clone()),
                node: Some("t1.build".to_owned()),
                worker_id: w_build.clone(),
                session_fingerprint: None,
                force: false,
                steal_remote: false,
                worktree: None,
                detail: Default::default(),
            }))
            .unwrap()
        else {
            panic!("expected ClaimResp");
        };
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
        let budget_err = engine
            .execute(StateCommand::Submit(Box::new(SubmitReq {
                run: Some(rid.clone()),
                node: "t1.build".to_owned(),
                action: SubmitAction::Pass,
                worker_id: w_build.clone(),
                claim_revision: Some(c_b1.claim_revision),
                test_target: None,
                rejection_findings: None,
                custom_evidence: None,
                verified_invariants: Vec::new(),
                summary: None,
                allow_main: false,
                worktree: None,
            })))
            .unwrap_err();
        assert_eq!(budget_err.code, ErrorCode::GateVerificationFailed);
        assert!(
            budget_err.message.contains("max_net_loc"),
            "unexpected budget error: {budget_err}"
        );

        engine
            .execute(StateCommand::BlackboardPost(BlackboardPostReq {
                run: Some(rid.clone()),
                node: Some("t1.build".to_owned()),
                recipient_node: None,
                subtask_ref: None,
                gate: Some("build".to_owned()),
                author: "w-build".to_owned(),
                topic: BlackboardTopic::Decisions,
                payload: "Budget exception denied.".to_owned(),
            }))
            .unwrap();
        assert_eq!(
            engine
                .execute(StateCommand::Submit(Box::new(SubmitReq {
                    run: Some(rid.clone()),
                    node: "t1.build".to_owned(),
                    action: SubmitAction::Pass,
                    worker_id: w_build.clone(),
                    claim_revision: Some(c_b1.claim_revision),
                    test_target: None,
                    rejection_findings: None,
                    custom_evidence: None,
                    verified_invariants: Vec::new(),
                    summary: None,
                    allow_main: false,
                    worktree: None,
                })))
                .unwrap_err()
                .code,
            ErrorCode::GateVerificationFailed
        );
        engine
            .execute(StateCommand::BlackboardPost(BlackboardPostReq {
                run: Some(rid.clone()),
                node: Some("t1.build".to_owned()),
                recipient_node: None,
                subtask_ref: None,
                gate: Some("build".to_owned()),
                author: "w-build".to_owned(),
                topic: BlackboardTopic::Decisions,
                payload: "{\"approved_max_net_loc\": 10, \"reason\": \"self-approved attempt\"}"
                    .to_owned(),
            }))
            .unwrap();
        let self_override_err = engine
            .execute(StateCommand::Submit(Box::new(SubmitReq {
                run: Some(rid.clone()),
                node: "t1.build".to_owned(),
                action: SubmitAction::Pass,
                worker_id: w_build.clone(),
                claim_revision: Some(c_b1.claim_revision),
                test_target: None,
                rejection_findings: None,
                custom_evidence: None,
                verified_invariants: Vec::new(),
                summary: None,
                allow_main: false,
                worktree: None,
            })))
            .unwrap_err();
        assert_eq!(self_override_err.code, ErrorCode::GateVerificationFailed);
        assert!(
            self_override_err
                .message
                .contains("cannot be self-approved"),
            "unexpected self-override error: {self_override_err}"
        );

        engine
            .execute(StateCommand::BlackboardPost(BlackboardPostReq {
                run: Some(rid.clone()),
                node: Some("t1.build".to_owned()),
                recipient_node: None,
                subtask_ref: None,
                gate: Some("build".to_owned()),
                author: "architect".to_owned(),
                topic: BlackboardTopic::Decisions,
                payload:
                    "{\"approved_max_net_loc\": 4, \"reason\": \"justified helper expansion\"}"
                        .to_owned(),
            }))
            .unwrap();
        engine
            .execute(StateCommand::Submit(Box::new(SubmitReq {
                run: Some(rid.clone()),
                node: "t1.build".to_owned(),
                action: SubmitAction::Pass,
                worker_id: w_build.clone(),
                claim_revision: Some(c_b1.claim_revision),
                test_target: None,
                rejection_findings: None,
                custom_evidence: None,
                verified_invariants: Vec::new(),
                summary: None,
                allow_main: false,
                worktree: None,
            })))
            .unwrap();

        let StateCommandOutput::Claim(c_rev) = engine
            .execute(StateCommand::Claim(ClaimReq {
                run: Some(rid.clone()),
                node: Some("t1.review".to_owned()),
                worker_id: w_rev.clone(),
                session_fingerprint: None,
                force: false,
                steal_remote: false,
                worktree: None,
                detail: Default::default(),
            }))
            .unwrap()
        else {
            panic!("expected ClaimResp");
        };
        engine
            .execute(StateCommand::Submit(Box::new(SubmitReq {
                run: Some(rid.clone()),
                node: "t1.review".to_owned(),
                action: SubmitAction::Reject,
                worker_id: w_rev.clone(),
                claim_revision: Some(c_rev.claim_revision),
                test_target: None,
                rejection_findings: Some(RejectionFindings {
                    kind: RejectionKind::architectural_drift(),
                    summary: "shadow helpers bypass canonical owner".to_owned(),
                    blackboard_message_id: None,
                    items: vec![FindingItem {
                        severity: FindingSeverity::High,
                        path: Some("src/lib.rs".to_owned()),
                        message: "duplicated helper".to_owned(),
                        remediation: "route via rearchitect".to_owned(),
                    }],
                }),
                custom_evidence: None,
                verified_invariants: Vec::new(),
                summary: None,
                allow_main: false,
                worktree: None,
            })))
            .unwrap();

        let StateCommandOutput::Claim(c_rearch) = engine
            .execute(StateCommand::Claim(ClaimReq {
                run: Some(rid.clone()),
                node: Some("t1.rearchitect".to_owned()),
                worker_id: w_arch.clone(),
                session_fingerprint: None,
                force: false,
                steal_remote: false,
                worktree: None,
                detail: Default::default(),
            }))
            .unwrap()
        else {
            panic!("expected ClaimResp on t1.rearchitect");
        };
        engine
            .execute(StateCommand::Submit(Box::new(SubmitReq {
                run: Some(rid.clone()),
                node: "t1.rearchitect".to_owned(),
                action: SubmitAction::Pass,
                worker_id: w_arch,
                claim_revision: Some(c_rearch.claim_revision),
                test_target: None,
                rejection_findings: None,
                custom_evidence: None,
                verified_invariants: Vec::new(),
                summary: None,
                allow_main: false,
                worktree: None,
            })))
            .unwrap();

        let StateCommandOutput::Claim(c_b2) = engine
            .execute(StateCommand::Claim(ClaimReq {
                run: Some(rid.clone()),
                node: Some("t1.build".to_owned()),
                worker_id: w_build.clone(),
                session_fingerprint: None,
                force: false,
                steal_remote: false,
                worktree: None,
                detail: Default::default(),
            }))
            .unwrap()
        else {
            panic!("expected ClaimResp on t1.build after rearchitect");
        };
        assert!(
            c_b2.context_reset_required,
            "t1.build claim after rearchitect must require builder context reset"
        );

        let submit =
            |node: &str, worker: &WorkerId, rev: u32, findings: Option<RejectionFindings>| {
                engine.execute(StateCommand::Submit(Box::new(SubmitReq {
                    run: Some(rid.clone()),
                    node: node.to_owned(),
                    action: if findings.is_some() {
                        SubmitAction::Reject
                    } else {
                        SubmitAction::Pass
                    },
                    worker_id: worker.clone(),
                    claim_revision: Some(rev),
                    test_target: None,
                    rejection_findings: findings,
                    custom_evidence: None,
                    verified_invariants: Vec::new(),
                    summary: None,
                    allow_main: false,
                    worktree: None,
                })))
            };
        submit("t1.build", &w_build, c_b2.claim_revision, None).unwrap();
        let StateCommandOutput::Claim(c_rev2) = engine
            .execute(StateCommand::Claim(ClaimReq {
                run: Some(rid.clone()),
                node: Some("t1.review".to_owned()),
                worker_id: w_rev.clone(),
                session_fingerprint: None,
                force: false,
                steal_remote: false,
                worktree: None,
                detail: Default::default(),
            }))
            .unwrap()
        else {
            panic!("expected ClaimResp on t1.review after rearchitect");
        };
        assert_eq!(
            c_rev2.review_cycles.map(|c| (c.count, c.limit)),
            Some((1, 2))
        );
        let defect = RejectionFindings {
            kind: RejectionKind::defect(),
            summary: "still incomplete".to_owned(),
            blackboard_message_id: None,
            items: vec![FindingItem {
                severity: FindingSeverity::Low,
                path: Some("src/lib.rs".to_owned()),
                message: "incomplete".to_owned(),
                remediation: "finish".to_owned(),
            }],
        };
        let rejected = submit("t1.review", &w_rev, c_rev2.claim_revision, Some(defect)).unwrap();
        let StateCommandOutput::Submit(rejected) = rejected else {
            panic!("expected SubmitResp");
        };
        assert_eq!(rejected.new_node_status, NodeStatus::Escalated);
    }

    // (b) Driven via `StateCommand::Run` + `RoleDef.runner`: `defect` reuses session,
    // `ArchitecturalDrift` -> `rearchitect` rotates it and injects CONTEXT RESET banner on stdin.
    {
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
        ws.write(
            ".acdd/workflows/drift-run.yaml",
            r#"version: 2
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
  - id: tasks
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
"#,
        );
        git_cmd(ws.root(), &["add", "."]);
        git_cmd(ws.root(), &["commit", "-m", "seed runner drift spec"]);

        let engine = StateEngine::open(base_engine_config(ws.root()), providers).unwrap();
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
        let provider = build_domain_providers(repo, &adapter, None, Vec::new()).unwrap();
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
