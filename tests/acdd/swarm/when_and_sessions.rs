use super::{setup_swarm_test_repo, swarm_claim_cmd, swarm_pass_cmd};
use acdd_core::config::load_adapter;
use acdd_core::contracts::ids::{RunId, WorkerId};
use acdd_core::fs::temp::ScopedTempDir;
use acdd_core::ports::CompositeDomainProvider;
use acdd_core::spec::InvariantsState;
use acdd_core::{AgentReuseMode, AgentReusePolicy};
use acdd_state::context::render_claim_prompt_markdown;
use acdd_state::harness::RunHarness;
use acdd_state::runner::waves::{
    evaluate_node_agent_reuse, parse_usage_input_tokens, SessionAction,
};
use acdd_state::store::sqlite::SqliteStateBackend;
use acdd_state::store::traits::StateReader;
use acdd_state::types::{
    GateNodeRecord, IsolationMode, NodeKind, NodeStatus, RunStatus, SubmitAction,
};
use acdd_state::usecases::dto::{
    ClaimReq, RunReq, StartReq, StateCommand, StateCommandOutput, SubmitReq,
};
use acdd_state::usecases::StateEngine;
use acdd_state::workflow::AgentDef;
use contextunity_acdd::state_bridge::build_domain_providers;
use serde_json::json;
use std::collections::BTreeMap;
use std::fs;
use std::sync::Arc;

#[test]
fn agent_reuse_policy_and_usage_input_tokens_matrix() {
    assert_eq!(
        parse_usage_input_tokens(r#"{"usage":{"input_tokens":42000}}"#),
        Some(42_000)
    );
    assert_eq!(
        parse_usage_input_tokens("log line\n{\"usage\":{\"input_tokens\":125000}}\n"),
        Some(125_000)
    );
    assert_eq!(parse_usage_input_tokens("plain text output"), None);

    let matrix = [
        (
            "never policy forces fresh",
            AgentReusePolicy {
                policy: AgentReuseMode::Never,
                max_reuses: Some(5),
                max_context_tokens: Some(100_000),
            },
            Some("sess-1"),
            0,
            Some(1_000),
            false,
            true,
            SessionAction::Fresh,
        ),
        (
            "on_reject without prior rejection forces fresh",
            AgentReusePolicy {
                policy: AgentReuseMode::OnReject,
                max_reuses: Some(5),
                max_context_tokens: Some(100_000),
            },
            Some("sess-1"),
            0,
            Some(1_000),
            false,
            false,
            SessionAction::Fresh,
        ),
        (
            "on_reject with prior rejection reuses session",
            AgentReusePolicy {
                policy: AgentReuseMode::OnReject,
                max_reuses: Some(5),
                max_context_tokens: Some(100_000),
            },
            Some("sess-1"),
            0,
            Some(1_000),
            false,
            true,
            SessionAction::Reuse,
        ),
        (
            "architectural_drift reset forces fresh",
            AgentReusePolicy {
                policy: AgentReuseMode::Always,
                max_reuses: Some(5),
                max_context_tokens: Some(100_000),
            },
            Some("sess-1"),
            0,
            Some(1_000),
            true,
            false,
            SessionAction::Fresh,
        ),
        (
            "reuse_count >= max_reuses forces fresh",
            AgentReusePolicy {
                policy: AgentReuseMode::OnReject,
                max_reuses: Some(2),
                max_context_tokens: Some(100_000),
            },
            Some("sess-1"),
            2,
            Some(1_000),
            false,
            true,
            SessionAction::Fresh,
        ),
        (
            "last_context_tokens > max_context_tokens forces fresh",
            AgentReusePolicy {
                policy: AgentReuseMode::Always,
                max_reuses: Some(5),
                max_context_tokens: Some(100_000),
            },
            Some("sess-1"),
            1,
            Some(125_000),
            false,
            false,
            SessionAction::Fresh,
        ),
        (
            "absent token telemetry falls back to max_reuses and reuses within bound",
            AgentReusePolicy {
                policy: AgentReuseMode::Always,
                max_reuses: Some(3),
                max_context_tokens: Some(100_000),
            },
            Some("sess-1"),
            1,
            None,
            false,
            false,
            SessionAction::Reuse,
        ),
    ];

    for (label, policy, prior, reuse_count, tokens, reset_req, has_prior_rej, expected) in matrix {
        let mut agents = BTreeMap::new();
        agents.insert(
            "worker".to_owned(),
            AgentDef {
                reuse: policy,
                ..AgentDef::default()
            },
        );
        let node = GateNodeRecord {
            run_id: RunId::new("run-1").unwrap(),
            node_id: acdd_core::contracts::ids::NodeId::new("root:work").unwrap(),
            parent_id: None,
            kind: NodeKind::Gate,
            task_ref: None,
            gate_id: acdd_core::contracts::ids::NodeGateId::new("work").unwrap(),
            seq_order: 0,
            status: NodeStatus::Ready,
            node_version: 1,
            isolation: IsolationMode::InPlace,
            attempt: 0,
            cycle_count: 0,
            max_attempts: 3,
            claim_revision: 1,
            contract_revision: 1,
            worker_id: None,
            session_fingerprint: None,
            branch: None,
            worktree: None,
            baseline_commit: None,
            claim_tree: None,
            accepted_tree: None,
            accepted_definition_digest: None,
            tags: Vec::new(),
            invariants: InvariantsState::default(),
            scope: Vec::new(),
            extended_scope: Vec::new(),
            active_span_id: None,
            last_session_id: prior.map(|s| acdd_core::contracts::ids::SessionId::new(s).unwrap()),
            reuse_count,
            last_context_tokens: tokens,
        };
        let decision =
            evaluate_node_agent_reuse(&agents, Some("worker"), &node, reset_req, has_prior_rej)
                .expect("worker agent must resolve");
        assert_eq!(decision.action, expected, "{label}: {decision:?}");
        if expected == SessionAction::Fresh {
            assert!(decision.session_id.is_none(), "{label}");
            assert_eq!(decision.next_reuse_count, 0, "{label}");
        } else {
            assert_eq!(
                decision.session_id.as_ref().map(|s| s.as_str()),
                prior,
                "{label}"
            );
            assert_eq!(decision.next_reuse_count, reuse_count + 1, "{label}");
        }
    }
}

#[test]
fn run_command_persists_token_telemetry_and_rotates_sessions_with_claim_resp() {
    use super::super::support::{base_engine_config, git_cmd, init_git_repo_on_branch};
    use crate::common::Workspace;

    let acdd_bin = env!("CARGO_BIN_EXE_acdd");

    // Part A: Full `StateCommand::Run` loop exercises `usage.input_tokens` parsing -> `gate_nodes`
    // persistence -> reuse within `max_context_tokens` -> rotation to Fresh when exceeded.
    {
        let ws = Workspace::new();
        init_git_repo_on_branch(ws.root(), "dev");
        ws.write(".gitignore", ".acdd/\n");
        ws.write(
            ".acdd/runner-builder.sh",
            &format!(
                "#!/bin/sh\nset -eu\ncat >/dev/null\nprintf '%s\\n' \"$ACDD_AGENT_SESSION_ID\" >> .acdd/sessions.log\nif [ ! -f .acdd/b1 ]; then\n  : > .acdd/b1\n  TOKENS=12000\nelif [ ! -f .acdd/b2 ]; then\n  : > .acdd/b2\n  TOKENS=65000\nelse\n  TOKENS=5000\nfi\n'{acdd_bin}' submit \"$ACDD_NODE_CURSOR\" --run \"$ACDD_RUN_ID\" --action pass --worker \"$ACDD_WORKER_ID\" --claim-revision \"$ACDD_CLAIM_REVISION\" >/dev/null\nprintf '{{\"usage\":{{\"input_tokens\":%s}}}}\\n' \"$TOKENS\"\n"
            ),
        );
        ws.write(
            ".acdd/runner-review.sh",
            &format!(
                "#!/bin/sh\nset -eu\ncat >/dev/null\nif [ ! -f .acdd/r1 ]; then\n  : > .acdd/r1\n  exec '{acdd_bin}' submit \"$ACDD_NODE_CURSOR\" --run \"$ACDD_RUN_ID\" --action reject --worker \"$ACDD_WORKER_ID\" --claim-revision \"$ACDD_CLAIM_REVISION\" --findings '{{\"kind\":\"defect\",\"summary\":\"r1\",\"items\":[{{\"severity\":\"low\",\"path\":\"src/lib.rs\",\"message\":\"m1\",\"remediation\":\"f1\"}}]}}'\nfi\nif [ ! -f .acdd/r2 ]; then\n  : > .acdd/r2\n  exec '{acdd_bin}' submit \"$ACDD_NODE_CURSOR\" --run \"$ACDD_RUN_ID\" --action reject --worker \"$ACDD_WORKER_ID\" --claim-revision \"$ACDD_CLAIM_REVISION\" --findings '{{\"kind\":\"defect\",\"summary\":\"r2\",\"items\":[{{\"severity\":\"low\",\"path\":\"src/lib.rs\",\"message\":\"m2\",\"remediation\":\"f2\"}}]}}'\nfi\nexec '{acdd_bin}' submit \"$ACDD_NODE_CURSOR\" --run \"$ACDD_RUN_ID\" --action pass --worker \"$ACDD_WORKER_ID\" --claim-revision \"$ACDD_CLAIM_REVISION\"\n"
            ),
        );
        ws.write(
            ".acdd/workflows/telemetry-run.yaml",
            r#"version: 2
inherit: none
git: { isolation: in_place, worktrees: manual }
agents:
  builder:
    mode: subagent
    reuse:
      policy: always
      max_reuses: 2
      max_context_tokens: 50000
    runner: "sh .acdd/runner-builder.sh"
  reviewer:
    mode: subagent
    reuse: never
    runner: "sh .acdd/runner-review.sh"
gates:
  - id: build
    agent: builder
    proof: none
    save: none
    max_attempts: 6
    pass: review
  - id: review
    agent: reviewer
    proof: none
    save: none
    independent_from: [build]
    need: [build]
    max_attempts: 6
    pass: finish
    fail: build
  - id: finish
    need: [review]
    proof: none
    save: none
"#,
        );
        git_cmd(ws.root(), &["add", "."]);
        git_cmd(ws.root(), &["commit", "-m", "seed telemetry run"]);

        let adapter = load_adapter(ws.root(), None).unwrap();
        let providers = build_domain_providers(
            ws.root(),
            &adapter,
            &crate::common::lint_of(ws.root(), &adapter),
            None,
            Vec::new(),
        )
        .unwrap();
        let mut cfg = base_engine_config(ws.root());
        let state_db_path = ws.root().join(".acdd/state.db");
        cfg.state_db_override = Some(state_db_path.clone());
        let engine = StateEngine::open(cfg, providers).unwrap();
        let StateCommandOutput::Start(start) = engine
            .execute(StateCommand::Start(StartReq {
                goal: Some("telemetry rotation".to_owned()),
                workflow: Some(".acdd/workflows/telemetry-run.yaml".to_owned()),
                in_place: true,
                ..StartReq::default()
            }))
            .unwrap()
        else {
            panic!("expected StartResp");
        };
        let run_id = start.run.run_id;
        let StateCommandOutput::Run(_) = engine
            .execute(StateCommand::Run(RunReq {
                run: Some(run_id.to_string()),
                ..RunReq::default()
            }))
            .unwrap()
        else {
            panic!("expected RunResp");
        };

        let sessions: Vec<String> = fs::read_to_string(ws.root().join(".acdd/sessions.log"))
            .unwrap()
            .lines()
            .map(str::to_owned)
            .collect();
        assert_eq!(sessions.len(), 3, "expected 3 build attempts: {sessions:?}");
        assert_eq!(
            sessions[0], sessions[1],
            "attempt 2 (12000 <= 50000) must reuse session"
        );
        assert_ne!(
            sessions[1], sessions[2],
            "attempt 3 (65000 > 50000) must rotate to fresh"
        );

        let backend = SqliteStateBackend::open(&state_db_path).unwrap();
        let snap = backend.load_run_graph(&run_id).unwrap().unwrap();
        assert_eq!(snap.run.status, RunStatus::Completed);
        let build_node = snap
            .nodes
            .iter()
            .find(|n| n.node_id.as_str() == "root:build")
            .unwrap();
        assert_eq!(
            build_node.last_session_id.as_ref().map(|s| s.as_str()),
            Some(sessions[2].as_str())
        );
        assert_eq!(build_node.reuse_count, 0);
        assert_eq!(build_node.last_context_tokens, Some(5000));
    }

    // Part B: After `StateCommand::Run` persists `gate_nodes` telemetry, `StateCommand::Claim`
    // surfaces `ClaimResp.session_action == Some(SessionAction::Reuse)` and `session_reason`.
    {
        let ws = Workspace::new();
        init_git_repo_on_branch(ws.root(), "dev");
        ws.write(".gitignore", ".acdd/\n");
        ws.write(
            ".acdd/runner-builder.sh",
            &format!(
                "#!/bin/sh\nset -eu\ncat >/dev/null\n'{acdd_bin}' submit \"$ACDD_NODE_CURSOR\" --run \"$ACDD_RUN_ID\" --action pass --worker \"$ACDD_WORKER_ID\" --claim-revision \"$ACDD_CLAIM_REVISION\" >/dev/null\nprintf '{{\"usage\":{{\"input_tokens\":12000}}}}\\n'\n"
            ),
        );
        ws.write(
            ".acdd/runner-review.sh",
            &format!(
                "#!/bin/sh\nset -eu\ncat >/dev/null\n'{acdd_bin}' submit \"$ACDD_NODE_CURSOR\" --run \"$ACDD_RUN_ID\" --action reject --worker \"$ACDD_WORKER_ID\" --claim-revision \"$ACDD_CLAIM_REVISION\" --findings '{{\"kind\":\"defect\",\"summary\":\"minor\",\"items\":[{{\"severity\":\"low\",\"path\":\"src/lib.rs\",\"message\":\"m\",\"remediation\":\"f\"}}]}}' >/dev/null\nexit 1\n"
            ),
        );
        ws.write(
            ".acdd/workflows/claim-telemetry.yaml",
            r#"version: 2
inherit: none
git: { isolation: in_place, worktrees: manual }
agents:
  builder:
    mode: subagent
    reuse:
      policy: always
      max_reuses: 2
      max_context_tokens: 50000
    runner: "sh .acdd/runner-builder.sh"
  reviewer:
    mode: subagent
    reuse: never
    runner: "sh .acdd/runner-review.sh"
gates:
  - id: build
    agent: builder
    proof: none
    save: none
    max_attempts: 4
    pass: review
  - id: review
    agent: reviewer
    proof: none
    save: none
    independent_from: [build]
    need: [build]
    max_attempts: 4
    pass: finish
    fail: build
  - id: finish
    need: [review]
    proof: none
    save: none
"#,
        );
        git_cmd(ws.root(), &["add", "."]);
        git_cmd(ws.root(), &["commit", "-m", "seed claim telemetry"]);

        let adapter = load_adapter(ws.root(), None).unwrap();
        let providers = build_domain_providers(
            ws.root(),
            &adapter,
            &crate::common::lint_of(ws.root(), &adapter),
            None,
            Vec::new(),
        )
        .unwrap();
        let mut cfg = base_engine_config(ws.root());
        cfg.state_db_override = Some(ws.root().join(".acdd/state.db"));
        let engine = StateEngine::open(cfg, providers).unwrap();
        let StateCommandOutput::Start(start) = engine
            .execute(StateCommand::Start(StartReq {
                goal: Some("claim session_action".to_owned()),
                workflow: Some(".acdd/workflows/claim-telemetry.yaml".to_owned()),
                in_place: true,
                ..StartReq::default()
            }))
            .unwrap()
        else {
            panic!("expected StartResp");
        };
        let run_id_str = start.run.run_id.to_string();
        #[expect(
            clippy::let_underscore_must_use,
            reason = "the run pauses after the review rejection; the reclaim below asserts the persisted state"
        )]
        // allow-discard: run pauses on review rejection; reclaim assertions below verify state
        let _ = engine.execute(StateCommand::Run(RunReq {
            run: Some(run_id_str.clone()),
            ..RunReq::default()
        }));

        let StateCommandOutput::Claim(reclaim) = engine
            .execute(StateCommand::Claim(ClaimReq {
                run: Some(run_id_str),
                node: Some("build".to_owned()),
                worker_id: WorkerId::new("b-2").unwrap(),
                force: false,
                worktree: None,
                session_fingerprint: None,
                detail: acdd_core::response::Detail::Compact,
                steal_remote: false,
            }))
            .unwrap()
        else {
            panic!("expected ClaimResp");
        };
        assert_eq!(reclaim.session_action, Some(SessionAction::Reuse));
        assert!(
            reclaim
                .session_reason
                .as_deref()
                .is_some_and(|r| r.contains("reuse")),
            "expected reuse reason, got: {:?}",
            reclaim.session_reason
        );
    }
}

#[test]
fn swarm_over_coalescing_when_filtering_and_claim_resp_inputs_matrix() {
    let tmp = ScopedTempDir::create("contextunity-test-swarm-coalesce").unwrap();
    let root = tmp.path();
    super::super::support::init_git_repo_on_branch(root, "main");
    fs::create_dir_all(root.join(".acdd/workflows")).unwrap();
    fs::create_dir_all(root.join("docs/milestones")).unwrap();

    // 1. Pipe-chain fallback (`spec.tasks | blueprint.tasks`), root-gate `when: "!spec.tasks"`,
    //    and `ClaimResp.contract["inputs"]` propagation.
    let wf_yaml = r#"
version: 2
agents:
  architect: { mode: inline }
  builder: { mode: inline }
proofs:
  blueprint:
    schema:
      type: object
      required: [tasks]
      properties:
        tasks:
          type: object
          minProperties: 1
gates:
  - id: blueprint
    agent: architect
    when: "!spec.tasks"
    proof: blueprint
    save: none
  - id: implement
    save: none
    swarm:
      over: spec.tasks | blueprint.tasks
      max_concurrency: 2
      gates:
        - { id: build, agent: builder, save: none }
    pass: done
  - id: done
    agent: builder
    save: none
"#;
    fs::write(root.join(".acdd/workflows/coalesce.yaml"), wf_yaml).unwrap();
    let empty_spec = r#"---
id: AC-991
title: Empty tasks fallback
doc_type: contract
status: planned
---
# Empty tasks
"#;
    fs::write(root.join("docs/milestones/AC-991.md"), empty_spec).unwrap();

    let h = RunHarness::in_memory().unwrap();
    let cfg = super::super::support::base_engine_config(root);
    let provider = CompositeDomainProvider::default();

    let StateCommandOutput::Start(start_out) = h
        .execute(
            &cfg,
            &provider,
            StateCommand::Start(StartReq {
                spec_path: Some("docs/milestones/AC-991.md".to_owned()),
                workflow: Some(".acdd/workflows/coalesce.yaml".to_owned()),
                in_place: true,
                ..Default::default()
            }),
        )
        .unwrap()
    else {
        panic!("expected Start output");
    };
    let run_id = start_out.run.run_id.to_string();
    h.execute(
        &cfg,
        &provider,
        swarm_claim_cmd(&run_id, Some("blueprint"), "arch"),
    )
    .unwrap();
    let pass_bp = h
        .execute(
            &cfg,
            &provider,
            StateCommand::Submit(Box::new(SubmitReq {
                run: Some(run_id.clone()),
                node: "blueprint".to_owned(),
                worker_id: "arch".parse().unwrap(),
                action: SubmitAction::Pass,
                claim_revision: None,
                test_target: None,
                rejection_findings: None,
                custom_evidence: Some(json!({
                    "tasks": {
                        "shard-a": { "summary": "first shard", "scope": ["src/a.rs"] },
                        "shard-b": { "summary": "second shard", "scope": ["src/b.rs"], "depends_on": ["shard-a"] }
                    }
                })),
                verified_invariants: Vec::new(),
                summary: Some("blueprint tasks".to_owned()),
                allow_main: false,
                worktree: None,
            })),
        )
        .unwrap();
    let StateCommandOutput::Submit(sub_resp) = pass_bp else {
        panic!("expected Submit output");
    };
    assert!(
        sub_resp
            .unblocked_nodes
            .iter()
            .any(|c| c == "shard-a.build"),
        "expected shard-a.build unblocked, got {:?}",
        sub_resp.unblocked_nodes
    );
    assert!(
        !sub_resp
            .unblocked_nodes
            .iter()
            .any(|c| c == "shard-b.build"),
        "shard-b.build depends_on shard-a so must stay Pending"
    );

    let StateCommandOutput::Claim(claim_a) = h
        .execute(
            &cfg,
            &provider,
            swarm_claim_cmd(&run_id, Some("shard-a.build"), "b1"),
        )
        .unwrap()
    else {
        panic!("expected Claim output");
    };
    assert_eq!(
        claim_a.inputs.as_ref().unwrap()["item"]["summary"],
        json!("first shard")
    );
    let md = render_claim_prompt_markdown(&claim_a, None);
    assert!(
        md.contains("## Inputs"),
        "expected ## Inputs section:\n{md}"
    );
    assert!(md.contains("first shard"));

    h.execute(
        &cfg,
        &provider,
        swarm_pass_cmd(&run_id, "shard-a.build", "b1"),
    )
    .unwrap();
    let StateCommandOutput::Claim(claim_b) = h
        .execute(
            &cfg,
            &provider,
            swarm_claim_cmd(&run_id, Some("shard-b.build"), "b2"),
        )
        .unwrap()
    else {
        panic!("expected Claim output");
    };
    assert_eq!(
        claim_b.inputs.as_ref().unwrap()["item"]["summary"],
        json!("second shard")
    );

    // 2. `{ items, args }` with `when: "item.is_new & !item.muted"` + empty fallback closes container.
    let wf_items = r#"
version: 2
agents:
  triager: { mode: inline }
  publisher: { mode: inline }
gates:
  - id: triage
    agent: triager
    when: "item.is_new & !item.muted"
    save: none
    swarm:
      over:
        items:
          - { id: "msg-1", is_new: true, muted: false }
          - { id: "msg-2", is_new: true, muted: true }
          - { id: "msg-3", is_new: false, muted: false }
        args: { channel: "alerts" }
    pass: empty_swarm
  - id: empty_swarm
    agent: triager
    save: none
    swarm:
      over: [spec.missing, input.missing]
    pass: publish
  - id: publish
    agent: publisher
    save: none
"#;
    fs::write(root.join(".acdd/workflows/items.yaml"), wf_items).unwrap();
    let engine =
        StateEngine::open(cfg.clone(), Arc::new(CompositeDomainProvider::default())).unwrap();
    let StateCommandOutput::Start(start_items) = engine
        .execute(StateCommand::Start(StartReq {
            goal: Some("triage items".to_owned()),
            workflow: Some(".acdd/workflows/items.yaml".to_owned()),
            in_place: true,
            inputs: Some(json!({ "channels": ["telegram"] })),
            event: Some(json!({ "is_push": true })),
            ..Default::default()
        }))
        .unwrap()
    else {
        panic!("expected Start output");
    };
    assert_eq!(start_items.ready_nodes, vec!["msg-1.triage".to_owned()]);

    // 3. Oversized `inputs` payload omits `"inputs"` into `omitted_sections` per ADR-0006.
    let tight_tmp = ScopedTempDir::create("contextunity-test-swarm-tight").unwrap();
    let tight_root = tight_tmp.path();
    fs::create_dir_all(tight_root.join(".acdd/workflows")).unwrap();
    let mut tight_cfg = super::super::support::base_engine_config(tight_root);
    tight_cfg.response_policy.max_output_bytes = 2500;
    let tight_engine =
        StateEngine::open(tight_cfg, Arc::new(CompositeDomainProvider::default())).unwrap();
    let big_blob = "x".repeat(4000);
    let big_items = format!(
        r#"
version: 2
agents:
  triager: {{ mode: inline }}
gates:
  - id: triage
    agent: triager
    save: none
    swarm:
      over:
        items:
          - {{ id: "big-1", blob: "{big_blob}" }}
"#
    );
    fs::write(tight_root.join(".acdd/workflows/big.yaml"), big_items).unwrap();
    let StateCommandOutput::Start(big_start) = tight_engine
        .execute(StateCommand::Start(StartReq {
            goal: Some("oversized inputs".to_owned()),
            workflow: Some(".acdd/workflows/big.yaml".to_owned()),
            in_place: true,
            ..Default::default()
        }))
        .unwrap()
    else {
        panic!("expected Start output");
    };
    let StateCommandOutput::Claim(big_claim) = tight_engine
        .execute(swarm_claim_cmd(
            big_start.run.run_id.as_str(),
            Some("big-1.triage"),
            "w1",
        ))
        .unwrap()
    else {
        panic!("expected Claim output");
    };
    assert!(
        big_claim.omitted_sections.iter().any(|s| s == "inputs"),
        "expected 'inputs' in omitted_sections, got {:?}",
        big_claim.omitted_sections
    );

    // 4. `over: spec.tasks | input.tasks` on a 0-task spec falls back to `input.tasks`,
    //    and declared `spec.tasks` support `when: item.*` (true & false) + `ClaimResp.inputs`.
    let fallback_wf = r#"
version: 2
tags: [code]
agents:
  worker: { mode: inline }
gates:
  - id: tasks
    swarm:
      over: spec.tasks | input.tasks
      gates:
        - id: check
          agent: worker
          when: 'item.task_ref | item.is_fallback'
          save: none
        - id: skipped_gate
          agent: worker
          when: 'item.missing_flag'
          save: none
"#;
    fs::write(root.join(".acdd/workflows/spec_or_input.yaml"), fallback_wf).unwrap();
    let h4 = RunHarness::in_memory().unwrap();
    let StateCommandOutput::Start(fb_start) = h4
        .execute(
            &cfg,
            &provider,
            StateCommand::Start(StartReq {
                spec_path: Some("docs/milestones/AC-991.md".to_owned()),
                workflow: Some(".acdd/workflows/spec_or_input.yaml".to_owned()),
                in_place: true,
                inputs: Some(json!({
                    "tasks": [{ "id": "fallback-1", "is_fallback": true }]
                })),
                ..Default::default()
            }),
        )
        .expect("empty spec.tasks with populated input.tasks must fall back cleanly")
    else {
        panic!("expected Start output");
    };
    let fb_claim = match h4
        .execute(
            &cfg,
            &provider,
            swarm_claim_cmd(fb_start.run.run_id.as_str(), Some("fallback-1.check"), "w1"),
        )
        .unwrap()
    {
        StateCommandOutput::Claim(c) => c,
        other => panic!("expected Claim: {other:?}"),
    };
    assert_eq!(
        fb_claim.inputs.as_ref().unwrap()["item"]["id"],
        json!("fallback-1")
    );

    let declared_spec = r#"---
id: AC-993
title: Declared spec tasks with item when
doc_type: contract
status: planned
---
# Declared

### task: alpha
```yaml
scope: [src/a.rs]
tags: [code]
```

### task: beta
```yaml
scope: [src/b.rs]
tags: [code]
```
"#;
    fs::write(root.join("docs/milestones/AC-993.md"), declared_spec).unwrap();
    let h5 = RunHarness::in_memory().unwrap();
    let StateCommandOutput::Start(dec_start) = h5
        .execute(
            &cfg,
            &provider,
            StateCommand::Start(StartReq {
                spec_path: Some("docs/milestones/AC-993.md".to_owned()),
                workflow: Some(".acdd/workflows/spec_or_input.yaml".to_owned()),
                in_place: true,
                ..Default::default()
            }),
        )
        .expect("declared spec.tasks with item.task_ref when: must succeed")
    else {
        panic!("expected Start output");
    };
    assert!(
        h5.execute(
            &cfg,
            &provider,
            swarm_claim_cmd(
                dec_start.run.run_id.as_str(),
                Some("alpha.skipped_gate"),
                "w1"
            ),
        )
        .is_err(),
        "alpha.skipped_gate must be filtered out when item.missing_flag is false"
    );
    let StateCommandOutput::Claim(alpha_claim) = h5
        .execute(
            &cfg,
            &provider,
            swarm_claim_cmd(dec_start.run.run_id.as_str(), Some("alpha.check"), "w1"),
        )
        .unwrap()
    else {
        panic!("expected Claim output");
    };
    assert_eq!(
        alpha_claim.inputs.as_ref().unwrap()["item"]["task_ref"],
        json!("alpha"),
        "declared spec.tasks shard must propagate item into ClaimResp.inputs"
    );
}

#[test]
fn trailing_when_skip_and_deferred_static_spec_tasks_contracts() {
    let (tmp, cfg, provider) = setup_swarm_test_repo("wave3-r2-r4-when-defer");
    let root = tmp.path();

    // 1. Downstream `when:` gate retained as Pending, trailing skip transitions run to Completed.
    std::fs::write(
        root.join("docs/milestones/AC-994.md"),
        "---\nid: AC-994\ntitle: Trailing Skip\nstatus: active\n---\n",
    )
    .unwrap();
    std::fs::write(
        root.join(".acdd/workflows/skip.yaml"),
        r#"version: 2
agents:
  a1: { mode: inline }
  a2: { mode: inline }
proofs:
  g1_out:
    schema:
      type: object
      properties:
        enable_g2:
          type: boolean
gates:
  - id: g1
    agent: a1
    save: none
    proof: g1_out
    pass: g2
  - id: g2
    agent: a2
    when: "g1.enable_g2"
    save: handoff
"#,
    )
    .unwrap();
    let h2 = RunHarness::in_memory().unwrap();
    let StateCommandOutput::Start(s2) = h2
        .execute(
            &cfg,
            &provider,
            StateCommand::Start(StartReq {
                spec_path: Some("docs/milestones/AC-994.md".to_owned()),
                workflow: Some(".acdd/workflows/skip.yaml".to_owned()),
                in_place: true,
                ..Default::default()
            }),
        )
        .unwrap()
    else {
        panic!("expected Start");
    };
    let run2 = s2.run.run_id.to_string();
    let snap2_init = h2
        .reader()
        .load_run_graph(&RunId::new(&run2).unwrap())
        .unwrap()
        .unwrap();
    assert_eq!(
        snap2_init
            .nodes
            .iter()
            .find(|n| n.node_id.as_str() == "root:g2")
            .map(|n| n.status),
        Some(NodeStatus::Pending),
        "conditional downstream root gate must be retained as Pending"
    );
    h2.execute(&cfg, &provider, swarm_claim_cmd(&run2, Some("g1"), "a1"))
        .unwrap();
    h2.execute(
        &cfg,
        &provider,
        StateCommand::Submit(Box::new(SubmitReq {
            run: Some(run2.clone()),
            node: "g1".to_owned(),
            action: SubmitAction::Pass,
            worker_id: WorkerId::new("a1").unwrap(),
            claim_revision: None,
            test_target: None,
            summary: Some("disable g2".to_owned()),
            rejection_findings: None,
            custom_evidence: Some(json!({ "enable_g2": false })),
            verified_invariants: Vec::new(),
            allow_main: false,
            worktree: None,
        })),
    )
    .unwrap();
    let snap2_done = h2
        .reader()
        .load_run_graph(&RunId::new(&run2).unwrap())
        .unwrap()
        .unwrap();
    assert_eq!(
        snap2_done.run.status,
        RunStatus::Completed,
        "skipping trailing root gate must complete the run"
    );

    // 2. `ClaimResp.inputs` byte accounting & reclaim under tight response_hard_cap.
    let h4 = RunHarness::in_memory().unwrap();
    let StateCommandOutput::Start(s4) = h4
        .execute(
            &cfg,
            &provider,
            StateCommand::Start(StartReq {
                spec_path: Some("docs/milestones/AC-994.md".to_owned()),
                workflow: Some(".acdd/workflows/skip.yaml".to_owned()),
                inputs: Some(json!({ "payload": "x".repeat(40_000) })),
                in_place: true,
                ..Default::default()
            }),
        )
        .unwrap()
    else {
        panic!("expected Start");
    };
    let StateCommandOutput::Claim(resp_tight) = h4
        .execute(
            &cfg,
            &provider,
            swarm_claim_cmd(s4.run.run_id.as_ref(), Some("g1"), "a1"),
        )
        .unwrap()
    else {
        panic!("expected Claim");
    };
    assert!(
        resp_tight.inputs.is_none(),
        "oversized inputs must be omitted/reclaimed under hard cap"
    );
    assert!(
        resp_tight.omitted_sections.iter().any(|s| s == "inputs"),
        "omitted inputs must be recorded in omitted_sections"
    );

    // 3. Deferred `when:` on static `spec.tasks` containers + mutually exclusive deferred containers.
    std::fs::write(
        root.join("docs/milestones/AC-997.md"),
        "---\nid: AC-997\ntitle: Deferred Spec Tasks\nstatus: active\n---\n### task: T-01\n```yaml\nscope: [src/lib.rs]\n```\n",
    )
    .unwrap();
    let start_and_pass_pre =
        |wf_rel: &str, flag_key: &str, flag_val: bool| -> (RunHarness, RunId) {
            let h_run = RunHarness::in_memory().unwrap();
            let StateCommandOutput::Start(s_run) = h_run
                .execute(
                    &cfg,
                    &provider,
                    StateCommand::Start(StartReq {
                        spec_path: Some("docs/milestones/AC-997.md".to_owned()),
                        workflow: Some(wf_rel.to_owned()),
                        in_place: true,
                        ..Default::default()
                    }),
                )
                .unwrap()
            else {
                panic!("expected Start");
            };
            let run_str = s_run.run.run_id.as_str().to_owned();
            h_run
                .execute(
                    &cfg,
                    &provider,
                    swarm_claim_cmd(&run_str, Some("pre"), "a1"),
                )
                .unwrap();
            let mut pass_cmd = swarm_pass_cmd(&run_str, "pre", "a1");
            if let StateCommand::Submit(ref mut req) = pass_cmd {
                req.custom_evidence = Some(json!({ flag_key: flag_val }));
            }
            h_run.execute(&cfg, &provider, pass_cmd).unwrap();
            (h_run, s_run.run.run_id)
        };
    for run_tasks_flag in [false, true] {
        let wf_name = if run_tasks_flag {
            "r8_defer_when_true"
        } else {
            "r8_defer_when_false"
        };
        let wf_rel = format!(".acdd/workflows/{wf_name}.yaml");
        std::fs::write(
            root.join(&wf_rel),
            r#"version: 2
agents:
  a1: { mode: inline }
proofs:
  pre_out:
    schema:
      type: object
      properties:
        run_tasks:
          type: boolean
      required: [run_tasks]
gates:
  - id: pre
    agent: a1
    save: none
    proof: pre_out
  - id: tasks
    swarm:
      over: spec.tasks
      gates:
        - id: build
          agent: a1
          save: none
    when: "pre.run_tasks"
"#,
        )
        .unwrap();
        let (h_defer, run_defer_id) = start_and_pass_pre(&wf_rel, "run_tasks", run_tasks_flag);
        let g_defer = h_defer
            .reader()
            .load_run_graph(&run_defer_id)
            .unwrap()
            .unwrap();
        if run_tasks_flag {
            assert_eq!(
                g_defer
                    .nodes
                    .iter()
                    .find(|n| n.node_id.as_str() == "task:T-01:build")
                    .unwrap()
                    .status,
                NodeStatus::Ready
            );
        } else {
            assert_eq!(
                g_defer
                    .nodes
                    .iter()
                    .find(|n| n.node_id.as_str() == "tasks#0")
                    .unwrap()
                    .status,
                NodeStatus::Completed
            );
            assert_eq!(g_defer.run.status, RunStatus::Completed);
        }
    }

    std::fs::write(
        root.join(".acdd/workflows/r9_mutex_deferred.yaml"),
        r#"version: 2
agents:
  a1: { mode: inline }
proofs:
  pre_out:
    schema:
      type: object
      properties:
        use_alt:
          type: boolean
gates:
  - id: pre
    agent: a1
    save: none
    proof: pre_out
  - id: primary_tasks
    swarm:
      over: spec.tasks
      gates:
        - id: build
          agent: a1
          save: none
    when: "!pre.use_alt & spec.tasks"
  - id: alt_tasks
    swarm:
      over: spec.tasks
      gates:
        - id: alt_build
          agent: a1
          save: none
          when: "input.flag | !event.ignored"
    when: "pre.use_alt & spec.tasks"
"#,
    )
    .unwrap();
    let (h_mutex, run_mutex_id) =
        start_and_pass_pre(".acdd/workflows/r9_mutex_deferred.yaml", "use_alt", true);
    let g_mutex = h_mutex
        .reader()
        .load_run_graph(&run_mutex_id)
        .unwrap()
        .unwrap();
    assert_eq!(
        g_mutex
            .nodes
            .iter()
            .find(|n| n.node_id.as_str() == "tasks#0")
            .unwrap()
            .status,
        NodeStatus::Completed
    );
    assert_eq!(
        g_mutex
            .nodes
            .iter()
            .find(|n| n.node_id.as_str() == "task:T-01:alt_build")
            .unwrap()
            .status,
        NodeStatus::Ready
    );
}
