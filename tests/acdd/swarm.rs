use acdd_core::config::load_adapter;
use acdd_core::errors::ErrorCode;
use acdd_core::swarm::{
    BlackboardRecipient, BlackboardWaitReq, NamespaceRoot, SwarmPulseResp,
};
use acdd_core::{
    AgentReuseMode, AgentReusePolicy, GateMode, SwarmDef, SwarmSupervisorDef, WithSource,
};
use acdd_state::workflow::schema::SavePolicy;
use acdd_state::workflow::{
    resolve_workflow_from_str_with_dirs, resolve_workflow_ref_with_dirs, validate_workflow,
    RoleExecutionMode, WorkflowValidationOptions,
};
use contextunity_acdd::state_bridge::build_domain_providers;
use serde_json::json;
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

    for builtin in ["base", "code", "documentation"] {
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

    for rel in [".acdd/workflows/default.yaml", ".acdd/workflows/hotfix.yaml"] {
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
        RoleExecutionMode::Inline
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
            max_context_tokens: Some(100_000),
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
            run_id: acdd_core::ids::RunId::new("run-root-when").unwrap(),
            run_name: acdd_core::ids::RunName::new("AC-ROOT-WHEN").unwrap(),
            collection: None,
            workspace: "/repo".to_owned(),
            spec_path: None,
            is_ephemeral: true,
            target_base: None,
            target_base_commit: None,
            branch: None,
            worktree: None,
            trace_id: "t".to_owned(),
            created_at: "2026-01-01T00:00:00Z".to_owned(),
            spec: acdd_state::machine::MachineSpecInput {
                tasks: Vec::new(),
                spec_digest: "d".to_owned(),
            },
        },
    )
    .expect("machine graph must admit root gate when:");
    assert!(snap.nodes.iter().any(|n| n.node_id == "root:handoff"));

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
    assert_eq!(serde_json::to_value(&scalar_reuse).unwrap(), json!("on_reject"));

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
        WithSource::parse_coalesce_branches("spec").unwrap_err().code,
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
        thread_id: Some("tasks".to_owned()),
        recipient: Some(BlackboardRecipient::Coordinator),
        timeout_seconds: 15,
    };
    let wait_rt: BlackboardWaitReq =
        serde_json::from_value(serde_json::to_value(&wait_req).unwrap()).unwrap();
    assert_eq!(wait_rt, wait_req);

    let pulse = SwarmPulseResp {
        run_id: "r1".to_owned(),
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
