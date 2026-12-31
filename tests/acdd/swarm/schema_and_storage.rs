use super::{swarm_claim_cmd, swarm_pass_cmd, swarm_reject_cmd};
use acdd::state_bridge::build_domain_providers;
use acdd_core::config::load_adapter;
use acdd_core::contracts::ids::RunId;
use acdd_core::contracts::swarm::NamespaceRoot;
use acdd_core::errors::ErrorCode;
use acdd_core::fs::temp::ScopedTempDir;
use acdd_core::{
    AgentReuseMode, AgentReusePolicy, BlackboardRecipient, BlackboardWaitReq, GateMode, SwarmDef,
    SwarmPulseResp, SwarmSupervisorDef, WithSource,
};
use acdd_state::store::sqlite::{schema, SqliteStateBackend};
use acdd_state::workflow::schema::SavePolicy;
use acdd_state::workflow::{
    resolve_workflow_from_str_with_dirs, resolve_workflow_ref_with_dirs, validate_workflow,
    RoleExecutionMode, WorkflowValidationOptions,
};
use serde_json::json;
use std::fs;
use std::path::Path;

#[test]
fn embedded_and_repo_workflows_parse_and_validate_under_v2_swarm_schema() {
    let repo_root = Path::new(env!("CARGO_MANIFEST_DIR"));
    let adapter = load_adapter(repo_root, None).expect("load repo adapter");
    let providers =
        build_domain_providers(repo_root, &adapter, None, Vec::new()).expect("build providers");
    let opts = WorkflowValidationOptions {
        domain_providers: Some(&providers),
        acdd_modules: Some(&adapter.modules),
        spec_collections: Some(&adapter.specs),
        require_bound_commands: false,
    };

    for builtin in ["base", "code", "documentation", "debloat"] {
        let resolved = resolve_workflow_ref_with_dirs(builtin, None, None, None)
            .unwrap_or_else(|e| panic!("embedded workflow '{builtin}' must resolve: {e}"));
        validate_workflow(&resolved, &opts)
            .unwrap_or_else(|e| panic!("embedded workflow '{builtin}' must validate: {e}"));
    }

    let code = resolve_workflow_ref_with_dirs("code", None, None, None).unwrap();
    let tasks_gate = code
        .gates
        .iter()
        .find(|g| g.id == "tasks")
        .expect("code.tasks swarm container");
    let swarm = tasks_gate.swarm.as_ref().expect("tasks.swarm");
    assert_eq!(
        swarm.over,
        WithSource::Expr("spec.tasks | blueprint.tasks".to_owned())
    );
    assert!(code.gates.iter().any(|g| {
        g.id == "handoff" && matches!(&g.save, SavePolicy::Handoff(h) if h.archive && h.prune)
    }));

    for rel in [
        ".acdd/workflows/default.yaml",
        ".acdd/workflows/hotfix.yaml",
    ] {
        let resolved = resolve_workflow_ref_with_dirs(rel, Some(repo_root), None, None)
            .unwrap_or_else(|e| panic!("repo workflow '{rel}' must resolve: {e}"));
        validate_workflow(&resolved, &opts)
            .unwrap_or_else(|e| panic!("repo workflow '{rel}' must validate: {e}"));
    }

    let default_wf =
        resolve_workflow_ref_with_dirs(".acdd/workflows/default.yaml", Some(repo_root), None, None)
            .unwrap();
    assert_eq!(
        default_wf.agents["coordinator"].mode,
        RoleExecutionMode::Subagent
    );
    assert_eq!(
        default_wf.agents["coordinator"].reuse.policy,
        AgentReuseMode::Always
    );
    assert_eq!(
        default_wf.agents["builder"].reuse,
        AgentReusePolicy {
            policy: AgentReuseMode::OnReject,
            max_reuses: Some(1),
            max_context_tokens: Some(200_000),
        }
    );
}

#[test]
fn legacy_and_invalid_swarm_schemas_fail_closed_matrix() {
    let opts = WorkflowValidationOptions {
        domain_providers: None,
        acdd_modules: None,
        spec_collections: None,
        require_bound_commands: false,
    };

    // Root-gate `when:` restriction is lifted (both workflow validation and machine graph).
    let root_when_yaml = "version: 2\ngates:\n  - id: g1\n    when: default\n    save: handoff\n";
    let root_when =
        resolve_workflow_from_str_with_dirs(root_when_yaml, "root-when", None, None, None, None)
            .expect("root gate when: must resolve");
    validate_workflow(&root_when, &opts).expect("root gate when: must validate");
    assert!(matches!(root_when.gates[0].save, SavePolicy::Handoff(_)));

    let mut machine_prof = acdd_state::harness::RunHarness::canonical_machine_profile(
        acdd_state::types::IsolationMode::InPlace,
    );
    machine_prof.gates.last_mut().unwrap().when = Some("default".to_owned());
    let snap = acdd_state::machine::build_initial_run_graph(
        &machine_prof,
        &acdd_state::machine::BuildGraphInput {
            run_id: acdd_core::contracts::ids::RunId::new("run-root-when").unwrap(),
            run_name: acdd_core::contracts::ids::RunName::new("AC-ROOT-WHEN").unwrap(),
            collection: None,
            workspace: "/repo".to_owned(),
            spec_path: None,
            is_ephemeral: true,
            target_base: None,
            target_base_commit: None,
            branch: None,
            worktree: None,
            trace_id: "1".repeat(32).parse().expect("valid trace id"),
            created_at: "2026-01-01T00:00:00Z".to_owned(),
            spec: acdd_state::machine::MachineSpecInput {
                tasks: Vec::new(),
                spec_digest: "d".to_owned(),
            },
        },
    )
    .expect("machine graph must admit root gate when:");
    assert!(snap
        .nodes
        .iter()
        .any(|n| n.node_id.as_str() == "root:handoff"));

    let cases: &[(&str, &str)] = &[
        (
            "legacy - tasks:",
            "version: 2\ngates:\n  - tasks:\n      gates:\n        - id: build\n",
        ),
        (
            "legacy roles:",
            "version: 2\nroles:\n  builder: {}\ngates: []\n",
        ),
        (
            "legacy gate role:",
            "version: 2\nagents:\n  builder: {}\ngates:\n  - id: b\n    role: builder\n",
        ),
        (
            "legacy observer: true",
            "version: 2\ngates:\n  - id: b\n    observer: true\n",
        ),
        (
            "legacy receipt: true",
            "version: 2\ngates:\n  - id: b\n    receipt: true\n",
        ),
        (
            "legacy save.post",
            "version: 2\ngates:\n  - id: b\n    save: { post: commit }\n",
        ),
        (
            "both swarm and gates",
            "version: 2\ngates:\n  - id: s\n    gates:\n      - id: a\n    swarm:\n      over: spec.tasks\n",
        ),
        (
            "with on swarm container",
            "version: 2\ngates:\n  - id: s\n    with: { foo: 1 }\n    swarm:\n      over: spec.tasks\n",
        ),
        (
            "mode parallel on leaf",
            "version: 2\ngates:\n  - id: b\n    mode: parallel\n",
        ),
        (
            "swarm max_concurrency 0",
            "version: 2\ngates:\n  - id: s\n    swarm:\n      over: spec.tasks\n      max_concurrency: 0\n",
        ),
        (
            "unknown supervisor agent",
            "version: 2\ngates:\n  - id: s\n    swarm:\n      over: spec.tasks\n      supervisor:\n        agent: ghost\n        wake_on: stuck\n",
        ),
        (
            "unknown coordinator agent",
            "version: 2\ngates:\n  - id: s\n    coordinator: ghost\n    gates:\n      - id: a\n",
        ),
    ];

    for (label, yaml) in cases {
        let res = resolve_workflow_from_str_with_dirs(yaml, label, None, None, None, None)
            .and_then(|wf| validate_workflow(&wf, &opts));
        let err = res.expect_err(&format!("{label} must fail closed"));
        assert_eq!(
            err.code,
            ErrorCode::WorkflowSchemaInvalid,
            "{label}: got {err}"
        );
    }
}

#[test]
fn core_swarm_and_blackboard_dtos_roundtrip_and_parse_matrix() {
    assert_eq!(GateMode::default(), GateMode::Linear);
    assert_eq!(GateMode::Parallel.to_string(), "parallel");

    let scalar_reuse: AgentReusePolicy = serde_json::from_value(json!("on_reject")).unwrap();
    assert_eq!(scalar_reuse.policy, AgentReuseMode::OnReject);
    assert_eq!(
        serde_json::to_value(&scalar_reuse).unwrap(),
        json!("on_reject")
    );

    let bounded_reuse: AgentReusePolicy = serde_json::from_value(json!({
        "policy": "always",
        "max_reuses": 2,
        "max_context_tokens": 80000
    }))
    .unwrap();
    assert_eq!(bounded_reuse.max_reuses, Some(2));
    assert_eq!(bounded_reuse.max_context_tokens, Some(80_000));

    let branches = WithSource::parse_coalesce_branches("spec.tasks | blueprint.tasks").unwrap();
    assert_eq!(
        branches,
        vec![
            (NamespaceRoot::Spec, vec!["tasks".to_owned()]),
            (
                NamespaceRoot::Gate("blueprint".to_owned()),
                vec!["tasks".to_owned()]
            ),
        ]
    );
    assert_eq!(
        WithSource::parse_coalesce_branches("spec")
            .unwrap_err()
            .code,
        ErrorCode::WorkflowSchemaInvalid
    );

    let swarm = SwarmDef {
        over: WithSource::Count { count: 3 },
        gates: vec![json!({ "id": "work" })],
        max_concurrency: Some(2),
        supervisor: Some(SwarmSupervisorDef {
            agent: "coordinator".to_owned(),
            wake_on: vec!["stalled".to_owned()],
            interval_seconds: Some(30),
            max_interventions: Some(2),
        }),
    };
    let swarm_rt: SwarmDef = serde_json::from_value(serde_json::to_value(&swarm).unwrap()).unwrap();
    assert_eq!(swarm_rt, swarm);

    assert_eq!(
        "@coordinator".parse::<BlackboardRecipient>().unwrap(),
        BlackboardRecipient::Coordinator
    );
    assert_eq!(
        "@all".parse::<BlackboardRecipient>().unwrap(),
        BlackboardRecipient::All
    );
    assert_eq!(
        "@worker-1".parse::<BlackboardRecipient>().unwrap(),
        BlackboardRecipient::Worker("worker-1".to_owned())
    );
    assert_eq!(
        "@agent:builder".parse::<BlackboardRecipient>().unwrap(),
        BlackboardRecipient::Agent("builder".to_owned())
    );
    let list_over: WithSource =
        serde_json::from_value(json!(["spec.tasks", "blueprint.tasks"])).unwrap();
    assert_eq!(
        list_over,
        WithSource::List(vec!["spec.tasks".to_owned(), "blueprint.tasks".to_owned()])
    );

    let wait_req = BlackboardWaitReq {
        since_seq: 42,
        mentions_only: true,
        thread_id: Some(acdd_core::contracts::ids::ThreadId::new("tasks").unwrap()),
        recipient: Some(BlackboardRecipient::Coordinator),
        timeout_seconds: 15,
    };
    let wait_rt: BlackboardWaitReq =
        serde_json::from_value(serde_json::to_value(&wait_req).unwrap()).unwrap();
    assert_eq!(wait_rt, wait_req);

    let pulse = SwarmPulseResp {
        run_id: acdd_core::contracts::ids::RunId::new("r1").unwrap(),
        container: Some("tasks".to_owned()),
        active: 2,
        ready: 1,
        completed: 3,
        failed: 0,
        settled: false,
        health: Some(json!({ "ok": true })),
    };
    let pulse_rt: SwarmPulseResp =
        serde_json::from_value(serde_json::to_value(&pulse).unwrap()).unwrap();
    assert_eq!(pulse_rt, pulse);
}

#[test]
fn sqlite_v3_to_v4_migration_is_idempotent_and_preserves_existing_rows() {
    let tmp = ScopedTempDir::create("acdd-swarm-v4-mig").expect("tempdir");
    let db_path = tmp.path().join("state.sqlite");

    crate::acdd::support::seed_legacy_state_db(
        &db_path,
        "INSERT INTO _sqlite_meta (id, schema_version, write_seq, last_backup_seq) VALUES (1, 3, 7, 0);
         ALTER TABLE runs ADD COLUMN spec_id TEXT;
         ALTER TABLE runs ADD COLUMN attached_specs_json TEXT NOT NULL DEFAULT '[]' CHECK (json_valid(attached_specs_json));
         PRAGMA user_version = 3;
         INSERT INTO runs (
             run_id, run_name, workspace, profile_id, profile_json,
             spec_digest, is_ephemeral, isolation, trace_id, status, created_at
         ) VALUES (
             'run-v3', 'run-v3', '/tmp/ws', 'code', '{}',
             'digest-v3', 0, 'in_place', 'trace-v3', 'active', '2026-01-01T00:00:00Z'
         );
         INSERT INTO gate_nodes (
             run_id, node_id, kind, gate_id, seq_order, status, isolation
         ) VALUES (
             'run-v3', 'root:build', 'root_gate', 'build', 0, 'ready', 'in_place'
         );
         INSERT INTO blackboard (
             run_id, node_id, author, topic, status, payload, created_at
         ) VALUES (
             'run-v3', 'root:build', 'worker-1', 'notes', 'open', 'v3 note', '2026-01-01T00:00:00Z'
         );",
    );

    let backend = SqliteStateBackend::open(&db_path).expect("migrate v3 -> v5");
    assert_eq!(
        backend.read_meta().expect("meta").schema_version,
        schema::CURRENT_SCHEMA_VERSION
    );
    assert_eq!(schema::CURRENT_SCHEMA_VERSION, 6);
    drop(backend);

    // Reopen idempotently at current version.
    let backend2 = SqliteStateBackend::open(&db_path).expect("idempotent v5 reopen");
    assert_eq!(
        backend2.read_meta().expect("meta2").schema_version,
        schema::CURRENT_SCHEMA_VERSION
    );

    let (bb_cols, gn_cols, payload, mentions, seq) = backend2
        .inspect_read_only(|conn| {
            let to_err = |e: Box<dyn std::error::Error>| {
                acdd_core::errors::AcddError::new(ErrorCode::StorageError, e.to_string())
            };
            let bb_cols: Vec<String> = {
                let mut stmt = conn
                    .prepare("PRAGMA table_info(blackboard)")
                    .map_err(|e| to_err(Box::new(e)))?;
                let rows = stmt
                    .query_map([], |r| r.get::<_, String>(1))
                    .map_err(|e| to_err(Box::new(e)))?;
                rows.map(|r| r.map_err(|e| to_err(Box::new(e))))
                    .collect::<Result<Vec<_>, _>>()?
            };
            let gn_cols: Vec<String> = {
                let mut stmt = conn
                    .prepare("PRAGMA table_info(gate_nodes)")
                    .map_err(|e| to_err(Box::new(e)))?;
                let rows = stmt
                    .query_map([], |r| r.get::<_, String>(1))
                    .map_err(|e| to_err(Box::new(e)))?;
                rows.map(|r| r.map_err(|e| to_err(Box::new(e))))
                    .collect::<Result<Vec<_>, _>>()?
            };
            let (payload, mentions, seq): (String, String, i64) = conn
                .query_row(
                    "SELECT payload, mentions_json, seq FROM blackboard WHERE run_id = 'run-v3'",
                    [],
                    |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
                )
                .map_err(|e| to_err(Box::new(e)))?;
            Ok((bb_cols, gn_cols, payload, mentions, seq))
        })
        .expect("inspect v4 schema");
    for col in ["mentions_json", "thread_id", "seq"] {
        assert!(bb_cols.iter().any(|c| c == col), "missing blackboard.{col}");
    }
    for col in ["last_session_id", "reuse_count", "last_context_tokens"] {
        assert!(gn_cols.iter().any(|c| c == col), "missing gate_nodes.{col}");
    }
    assert_eq!(payload, "v3 note");
    assert_eq!(mentions, "[]");
    assert!(seq >= 1);
}

#[test]
fn swarm_validation_unknown_when_namespace_cycle_rejection_and_lazy_supervisor() {
    use acdd_state::harness::RunHarness;
    use acdd_state::usecases::StateEngine;

    let tmp = ScopedTempDir::create("contextunity-test-swarm-guards").unwrap();
    let root = tmp.path();
    fs::create_dir_all(root.join(".acdd/workflows")).unwrap();

    // 1. Unknown `when:` namespace fails closed with ACDD_WORKFLOW_SCHEMA_INVALID.
    let bad_when = r#"
version: 2
agents:
  worker: { mode: inline }
gates:
  - id: check
    agent: worker
    when: "unknown_ns.flag"
    save: none
"#;
    let resolved =
        resolve_workflow_from_str_with_dirs(bad_when, "bad_when", None, None, None, None).unwrap();
    let err = validate_workflow(&resolved, &WorkflowValidationOptions::default())
        .expect_err("unknown when: namespace must fail validation");
    assert_eq!(err.code, ErrorCode::WorkflowSchemaInvalid);

    // 1b. Closed `swarm.over` namespaces, `wake_on`, and `max_interventions >= 1` fail closed.
    for invalid_yaml in [
        r#"
version: 2
agents: { worker: { mode: inline } }
gates:
  - id: fanout
    agent: worker
    save: none
    swarm: { over: unknown_ns.items }
"#,
        r#"
version: 2
agents: { worker: { mode: inline } }
gates:
  - id: fanout
    agent: worker
    save: none
    swarm: { over: item.items }
"#,
        r#"
version: 2
agents: { worker: { mode: inline }, sup: { mode: inline } }
gates:
  - id: fanout
    agent: worker
    save: none
    swarm:
      over: { count: 1 }
      supervisor: { agent: sup, wake_on: [bogus], max_interventions: 1 }
"#,
        r#"
version: 2
agents: { worker: { mode: inline }, sup: { mode: inline } }
gates:
  - id: fanout
    agent: worker
    save: none
    swarm:
      over: { count: 1 }
      supervisor: { agent: sup, wake_on: [reject], max_interventions: 0 }
"#,
    ] {
        let res =
            resolve_workflow_from_str_with_dirs(invalid_yaml, "bad_swarm", None, None, None, None)
                .unwrap();
        let v_err = validate_workflow(&res, &WorkflowValidationOptions::default())
            .expect_err("invalid swarm schema must fail validation");
        assert_eq!(v_err.code, ErrorCode::WorkflowSchemaInvalid);
    }

    // 2. Shard `depends_on` cycle fails closed before shard materialization.
    let cycle_wf = r#"
version: 2
agents:
  worker: { mode: inline }
gates:
  - id: fanout
    agent: worker
    save: none
    swarm:
      over:
        items:
          - { id: "a", depends_on: ["b"] }
          - { id: "b", depends_on: ["a"] }
"#;
    fs::write(root.join(".acdd/workflows/cycle.yaml"), cycle_wf).unwrap();
    let cfg = super::super::support::base_engine_config(root);
    let provider = acdd_core::ports::CompositeDomainProvider::default();
    let engine = StateEngine::open(
        cfg.clone(),
        std::sync::Arc::new(acdd_core::ports::CompositeDomainProvider::default()),
    )
    .unwrap();
    let cycle_err = engine
        .execute(acdd_state::usecases::dto::StateCommand::Start(
            acdd_state::usecases::dto::StartReq {
                goal: Some("cycle".to_owned()),
                workflow: Some(".acdd/workflows/cycle.yaml".to_owned()),
                in_place: true,
                ..Default::default()
            },
        ))
        .expect_err("depends_on cycle must fail closed");
    assert_eq!(cycle_err.code, ErrorCode::WorkflowSchemaInvalid);

    // 3. Lazy `swarm.supervisor`: 0 tokens (no blackboard wake) when healthy, wakes on reject.
    let sup_wf = r#"
version: 2
inherit: base
contours:
  paths:
    description: Paths contour
    criteria:
      - Paths check
agents:
  builder: { mode: inline }
  reviewer: { mode: inline }
  sup: { mode: inline }
gates:
  - id: plan
    agent: builder
    save: none
  - id: work
    save: none
    swarm:
      over:
        count: 1
      supervisor:
        agent: sup
        wake_on: [reject, escalated]
        max_interventions: 1
      gates:
        - { id: build, agent: builder, save: none, pass: review }
        - { id: review, agent: reviewer, proof: review, contours: [paths], independent_from: [build], save: none, fail: build }
"#;
    fs::write(root.join(".acdd/workflows/sup.yaml"), sup_wf).unwrap();
    fs::create_dir_all(root.join("docs/milestones")).unwrap();
    fs::write(
        root.join("docs/milestones/AC-992.md"),
        "---\nid: AC-992\ntitle: Sup test\ndoc_type: contract\nstatus: planned\n---\n# Sup\n",
    )
    .unwrap();
    let h = RunHarness::in_memory().unwrap();
    let acdd_state::usecases::dto::StateCommandOutput::Start(sup_start) = h
        .execute(
            &cfg,
            &provider,
            acdd_state::usecases::dto::StateCommand::Start(acdd_state::usecases::dto::StartReq {
                spec_path: Some("docs/milestones/AC-992.md".to_owned()),
                workflow: Some(".acdd/workflows/sup.yaml".to_owned()),
                in_place: true,
                ..Default::default()
            }),
        )
        .unwrap()
    else {
        panic!("expected Start output");
    };
    let run_id = sup_start.run.run_id.to_string();
    h.execute(
        &cfg,
        &provider,
        swarm_claim_cmd(&run_id, Some("plan"), "b1"),
    )
    .unwrap();
    h.execute(&cfg, &provider, swarm_pass_cmd(&run_id, "plan", "b1"))
        .unwrap();
    h.execute(
        &cfg,
        &provider,
        swarm_claim_cmd(&run_id, Some("0.build"), "b1"),
    )
    .unwrap();
    h.execute(&cfg, &provider, swarm_pass_cmd(&run_id, "0.build", "b1"))
        .unwrap();
    // Healthy pass must produce 0 supervisor wakeups.
    let bb_before = h
        .reader()
        .list_blackboard(
            &RunId::new(&run_id).unwrap(),
            &acdd_state::types::BlackboardListReq::default(),
        )
        .unwrap();
    assert!(
        bb_before.items.is_empty(),
        "healthy swarm must emit 0 supervisor messages"
    );

    // Rejecting `0.review` wakes lazy supervisor once.
    h.execute(
        &cfg,
        &provider,
        swarm_claim_cmd(&run_id, Some("0.review"), "r1"),
    )
    .unwrap();
    h.execute(&cfg, &provider, swarm_reject_cmd(&run_id, "0.review", "r1"))
        .unwrap();
    let bb_after_reject = h
        .reader()
        .list_blackboard(
            &RunId::new(&run_id).unwrap(),
            &acdd_state::types::BlackboardListReq::default(),
        )
        .unwrap();
    let sup_wakes: Vec<_> = bb_after_reject
        .items
        .iter()
        .filter(|b| b.author == "swarm-supervisor")
        .collect();
    assert_eq!(
        sup_wakes.len(),
        1,
        "expected exactly 1 supervisor wakeup on reject, got {:?}",
        sup_wakes
    );
    assert!(sup_wakes[0].payload.contains("@agent:sup"));

    // Second reject respects `max_interventions: 1` (no additional supervisor wakeup).
    h.execute(
        &cfg,
        &provider,
        swarm_claim_cmd(&run_id, Some("0.build"), "b1"),
    )
    .unwrap();
    h.execute(&cfg, &provider, swarm_pass_cmd(&run_id, "0.build", "b1"))
        .unwrap();
    h.execute(
        &cfg,
        &provider,
        swarm_claim_cmd(&run_id, Some("0.review"), "r1"),
    )
    .unwrap();
    h.execute(&cfg, &provider, swarm_reject_cmd(&run_id, "0.review", "r1"))
        .unwrap();
    let bb_after_second = h
        .reader()
        .list_blackboard(
            &RunId::new(&run_id).unwrap(),
            &acdd_state::types::BlackboardListReq::default(),
        )
        .unwrap();
    assert_eq!(
        bb_after_second
            .items
            .iter()
            .filter(|b| b.author == "swarm-supervisor")
            .count(),
        1,
        "max_interventions: 1 must cap supervisor wakeups at 1"
    );
}

#[test]
fn validate_tasks_when_item_true_false_and_first_nonempty_matrix() {
    use acdd_core::ports::CompositeDomainProvider;
    use acdd_core::spec::types::ValidateReq;
    use acdd_state::usecases::dto::{ClearReq, StartReq, StateCommand, StateCommandOutput};
    use acdd_state::usecases::{StateEngine, StateQuery, StateQueryEngine, StateQueryOutput};
    use std::sync::Arc;

    let tmp = ScopedTempDir::create("acdd-swarm-validate-when").expect("tempdir");
    let root = tmp.path();
    super::super::support::init_git_repo_on_branch(root, "main");
    fs::create_dir_all(root.join(".acdd/workflows")).unwrap();
    fs::create_dir_all(root.join("docs/plans")).unwrap();
    fs::write(
        root.join("acdd.yaml"),
        "adapter_version: 1\nspecs:\n  plans:\n    path: docs/plans/*.md\n",
    )
    .unwrap();
    fs::write(
        root.join(".acdd/workflows/item-when.yaml"),
        r#"version: 2
inherit: none
agents:
  worker:
    mode: subagent
gates:
  - id: tasks
    swarm:
      over: spec.tasks | input.tasks
      gates:
        - id: opt
          agent: worker
          proof: none
          save: none
          when: item.acceptance_criteria
"#,
    )
    .unwrap();

    fs::write(
        root.join("docs/plans/skip.md"),
        r#"---
id: PL-SKIP
title: Skip all gates
doc_type: plan
status: active
---
### task: alpha
```yaml
task_ref: alpha
target: "Empty acceptance_criteria skips child gate"
scope:
  - src/**
```
"#,
    )
    .unwrap();
    fs::write(
        root.join("docs/plans/admit.md"),
        r#"---
id: PL-ADMIT
title: Admit optional gate
doc_type: plan
status: active
---
### task: alpha
```yaml
task_ref: alpha
target: "Non-empty acceptance_criteria admits child gate"
scope:
  - src/**
acceptance_criteria:
  - ok
```
"#,
    )
    .unwrap();
    fs::write(
        root.join("docs/plans/empty.md"),
        r#"---
id: PL-EMPTY
title: Empty declared tasks
doc_type: plan
status: active
---
"#,
    )
    .unwrap();

    let cfg = super::super::support::base_engine_config(root);
    let providers = Arc::new(CompositeDomainProvider::default());
    let q_engine = StateQueryEngine::open_read_only(cfg.clone(), Arc::clone(&providers)).unwrap();
    let StateQueryOutput::Validate(val) = q_engine
        .query(StateQuery::Validate(ValidateReq {
            path: None,
            explicit_config: None,
            explicit_workflow: Some(".acdd/workflows/item-when.yaml".to_owned()),
        }))
        .unwrap()
    else {
        unreachable!();
    };
    assert!(val.valid, "validate failed: {:?}", val.diagnostics);

    let engine = StateEngine::open(cfg, providers).unwrap();
    for (spec_path, inputs, expected_node, expected_item) in [
        ("docs/plans/skip.md", None, None, None),
        (
            "docs/plans/admit.md",
            None,
            Some("alpha.opt"),
            Some(serde_json::json!(["ok"])),
        ),
        (
            "docs/plans/empty.md",
            Some(
                serde_json::json!({ "tasks": [{ "id": "fallback", "acceptance_criteria": ["ok"] }] }),
            ),
            Some("fallback.opt"),
            Some(serde_json::json!(["ok"])),
        ),
    ] {
        let StateCommandOutput::Start(started) = engine
            .execute(StateCommand::Start(StartReq {
                spec_path: Some(spec_path.to_owned()),
                workflow: Some(".acdd/workflows/item-when.yaml".to_owned()),
                in_place: true,
                inputs,
                ..Default::default()
            }))
            .unwrap_or_else(|e| panic!("start failed for {spec_path}: {e}"))
        else {
            unreachable!();
        };
        let run_id = started.run.run_id.to_string();
        match expected_node {
            None => {
                assert_eq!(
                    started.run.status,
                    acdd_state::types::RunStatus::Completed,
                    "empty acceptance_criteria should skip alpha.opt and complete run for {spec_path}"
                );
                assert!(
                    started.ready_nodes.is_empty(),
                    "skipped case must not have ready nodes: {:?}",
                    started.ready_nodes
                );
            }
            Some(cursor) => {
                assert_eq!(
                    started.run.status,
                    acdd_state::types::RunStatus::Active,
                    "non-empty acceptance_criteria should admit {cursor} for {spec_path}"
                );
                let StateCommandOutput::Claim(claimed) = engine
                    .execute(StateCommand::Claim(acdd_state::usecases::dto::ClaimReq {
                        run: Some(run_id.clone()),
                        node: Some(cursor.to_owned()),
                        worker_id: acdd_core::contracts::ids::WorkerId::new("w1").unwrap(),
                        session_fingerprint: None,
                        force: false,
                        steal_remote: false,
                        worktree: None,
                        detail: acdd_core::response::Detail::Compact,
                    }))
                    .unwrap_or_else(|e| panic!("claim {cursor} failed for {spec_path}: {e}"))
                else {
                    unreachable!();
                };
                assert_eq!(claimed.node_cursor.to_string(), cursor);
                let ac = claimed
                    .inputs
                    .as_ref()
                    .and_then(|inputs| inputs.get("item"))
                    .and_then(|item| item.get("acceptance_criteria"))
                    .cloned();
                assert_eq!(
                    ac, expected_item,
                    "claimed {cursor} should carry typed item.acceptance_criteria"
                );
            }
        }
        if started.run.status == acdd_state::types::RunStatus::Active {
            engine
                .execute(StateCommand::Clear(ClearReq {
                    run: Some(run_id),
                    reason: Some("matrix cleanup".to_owned()),
                    force: false,
                    purge: false,
                }))
                .unwrap();
        }
    }
}
