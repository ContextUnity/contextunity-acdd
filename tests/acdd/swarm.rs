use acdd_core::config::load_adapter;
use acdd_core::contracts::ids::{RunId, TaskRef};
use acdd_core::contracts::swarm::NamespaceRoot;
use acdd_core::errors::ErrorCode;
use acdd_core::format::sha256_hex;
use acdd_core::fs::ScopedTempDir;
use acdd_core::path_policy::WorkspacePathPolicy;
use acdd_core::{
    AgentReuseMode, AgentReusePolicy, BlackboardRecipient, BlackboardWaitReq, GateMode, SwarmDef,
    SwarmPulseResp, SwarmSupervisorDef, WithSource,
};
use acdd_state::git_ops::commit::{
    archive_spec_with_git, create_scoped_commit_with_expected, current_head_commit,
    ArchiveCommitReq, ScopedCommitReq,
};
use acdd_state::git_ops::integrate::{
    integrate_task_branch, repack_run_worktree, verify_tasks_integrated_with_mode,
    IntegrateTaskReq, RepackWorktreeReq, TaskIntegrationCheckInput,
};
use acdd_state::git_ops::snapshot::current_scope_tree;
use acdd_state::git_ops::worktree::{
    create_managed_worktree, create_task_worktree, CreateWorktreeReq,
};
use acdd_state::store::sqlite::{schema, SqliteStateBackend};
use acdd_state::workflow::schema::{HandoffRepackMode, HandoffScopeMode, SavePolicy};
use acdd_state::workflow::{
    resolve_workflow_from_str_with_dirs, resolve_workflow_ref_with_dirs, validate_workflow,
    RoleExecutionMode, WorkflowValidationOptions,
};
use contextunity_acdd::state_bridge::build_domain_providers;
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

#[test]
fn sqlite_v3_to_v4_migration_is_idempotent_and_preserves_existing_rows() {
    let tmp = ScopedTempDir::create("acdd-swarm-v4-mig").expect("tempdir");
    let db_path = tmp.path().join("state.sqlite");

    // Seed a v3 database by opening v4 backend, then downgrading schema_version to 3 and
    // stripping v4 columns? Even simpler: seed v1 + v2 + v3 directly, insert a v3 blackboard
    // row and gate_node row, then reopen with SqliteStateBackend::open to prove v3 -> v4.
    {
        let conn = rusqlite::Connection::open(&db_path).expect("open seed db");
        conn.execute_batch(schema::SCHEMA_V1_SQL)
            .expect("apply v1 sql");
        conn.execute_batch(
            "INSERT INTO _sqlite_meta (id, schema_version, write_seq, last_backup_seq) VALUES (1, 3, 7, 0);
             ALTER TABLE runs ADD COLUMN spec_id TEXT;
             ALTER TABLE runs ADD COLUMN attached_specs_json TEXT NOT NULL DEFAULT '[]' CHECK (json_valid(attached_specs_json));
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
        )
        .expect("seed v3 state");
    }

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
    drop(backend2);

    let conn = rusqlite::Connection::open(&db_path).expect("inspect v4 schema");
    let bb_cols: Vec<String> = conn
        .prepare("PRAGMA table_info(blackboard)")
        .unwrap()
        .query_map([], |r| r.get(1))
        .unwrap()
        .map(Result::unwrap)
        .collect();
    for col in ["mentions_json", "thread_id", "seq"] {
        assert!(bb_cols.iter().any(|c| c == col), "missing blackboard.{col}");
    }

    let gn_cols: Vec<String> = conn
        .prepare("PRAGMA table_info(gate_nodes)")
        .unwrap()
        .query_map([], |r| r.get(1))
        .unwrap()
        .map(Result::unwrap)
        .collect();
    for col in ["last_session_id", "reuse_count", "last_context_tokens"] {
        assert!(gn_cols.iter().any(|c| c == col), "missing gate_nodes.{col}");
    }

    let (payload, mentions, seq): (String, String, i64) = conn
        .query_row(
            "SELECT payload, mentions_json, seq FROM blackboard WHERE run_id = 'run-v3'",
            [],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
        )
        .expect("preserved v3 blackboard row");
    assert_eq!(payload, "v3 note");
    assert_eq!(mentions, "[]");
    assert!(seq >= 1);
}

#[test]
fn handoff_scope_mode_and_worktree_repack_matrix() {
    let tmp = ScopedTempDir::create("acdd-swarm-repack").expect("tempdir");
    let primary = tmp.path().join("primary");
    fs::create_dir_all(&primary).unwrap();
    super::support::init_git_repo_on_branch(&primary, "main");
    fs::create_dir_all(primary.join("src")).unwrap();
    fs::write(primary.join("src/lib.rs"), "pub fn base() {}\n").unwrap();
    super::support::git_cmd(&primary, &["add", "src/lib.rs"]);
    super::support::git_cmd(&primary, &["commit", "-m", "seed src"]);
    let main_base = current_head_commit(&primary).unwrap();

    // 1. Fail closed when repack is invoked on primary main checkout without allow_main.
    let main_repack_err = repack_run_worktree(&RepackWorktreeReq {
        worktree: primary.clone(),
        base_commit: main_base.clone(),
        mode: HandoffRepackMode::Squash,
        allow_main: false,
        squash_message: None,
    })
    .unwrap_err();
    assert_eq!(main_repack_err.code, ErrorCode::MainBranchProtected);

    let run_wt = create_managed_worktree(
        &CreateWorktreeReq {
            primary_worktree: primary.clone(),
            worktree_path: tmp.path().join("run-wt"),
            branch_name: "milestone/ac005-repack".to_owned(),
            base_ref: "main".to_owned(),
            copy_uncommitted_paths: vec![],
        },
        None,
    )
    .expect("create run worktree");

    let run_id = RunId::new("run-repack-01").unwrap();
    let policy = WorkspacePathPolicy::default();

    // Integrate two tasks into run_wt.
    let mut check_inputs = Vec::new();
    for (idx, task_name) in ["t1", "t2"].iter().enumerate() {
        let task_wt = create_task_worktree(
            &CreateWorktreeReq {
                primary_worktree: primary.clone(),
                worktree_path: tmp.path().join(format!("wt-{task_name}")),
                branch_name: format!("task/{task_name}"),
                base_ref: "milestone/ac005-repack".to_owned(),
                copy_uncommitted_paths: vec![],
            },
            None,
        )
        .expect("task wt");
        let initial_claim_tree = current_scope_tree(&task_wt.worktree, None, &policy).unwrap();
        let rel = format!("src/{task_name}.rs");
        fs::write(
            task_wt.worktree.join(&rel),
            format!("pub fn f_{idx}() -> usize {{ {idx} }}\n"),
        )
        .unwrap();
        let accepted_tree = current_scope_tree(&task_wt.worktree, None, &policy).unwrap();
        create_scoped_commit_with_expected(
            &ScopedCommitReq {
                worktree: task_wt.worktree.clone(),
                run_id: run_id.clone(),
                node_id: format!("task:{task_name}:deliver"),
                claim_revision: 1,
                base_head: task_wt.head_commit.clone(),
                admitted_scope: vec!["src/**".to_owned()],
                path_policy: policy.clone(),
                message: format!("deliver {task_name}"),
                allow_main: false,
            },
            None,
        )
        .unwrap();

        let task_ref = TaskRef::new(*task_name).unwrap();
        integrate_task_branch(&IntegrateTaskReq {
            target_worktree: run_wt.worktree.clone(),
            source_worktree: Some(task_wt.worktree.clone()),
            source_branch: format!("task/{task_name}"),
            run_id: run_id.clone(),
            task_ref: task_ref.clone(),
            accepted_tree: accepted_tree.clone(),
            allow_main: false,
        })
        .unwrap();

        check_inputs.push(TaskIntegrationCheckInput {
            task_ref,
            initial_claim_tree,
            accepted_tree,
            admitted_scope: vec!["src/**".to_owned()],
            downstream_tasks: vec![],
        });
    }

    // Add a pre-handoff polish commit touching src/t1.rs in run_wt.
    fs::write(
        run_wt.worktree.join("src/t1.rs"),
        "pub fn f_0() -> usize { 42 }\n",
    )
    .unwrap();
    super::support::git_cmd(&run_wt.worktree, &["add", "src/t1.rs"]);
    super::support::git_cmd(
        &run_wt.worktree,
        &["commit", "-m", "acdd(polish): refine t1"],
    );

    // scope_mode: lazy absorbs polish cleanly; strict rejects; off skips.
    assert!(verify_tasks_integrated_with_mode(
        &run_id,
        &run_wt.worktree,
        &check_inputs,
        HandoffScopeMode::Lazy
    )
    .unwrap()
    .is_empty());
    assert_eq!(
        verify_tasks_integrated_with_mode(
            &run_id,
            &run_wt.worktree,
            &check_inputs,
            HandoffScopeMode::Strict
        )
        .unwrap(),
        vec![TaskRef::new("t1").unwrap()]
    );
    assert!(verify_tasks_integrated_with_mode(
        &run_id,
        &run_wt.worktree,
        &check_inputs,
        HandoffScopeMode::Off
    )
    .unwrap()
    .is_empty());

    // Dirty worktree fails closed on repack.
    fs::write(run_wt.worktree.join("src/dirty.rs"), "// dirty\n").unwrap();
    let dirty_err = repack_run_worktree(&RepackWorktreeReq {
        worktree: run_wt.worktree.clone(),
        base_commit: run_wt.head_commit.clone(),
        mode: HandoffRepackMode::Squash,
        allow_main: false,
        squash_message: None,
    })
    .unwrap_err();
    assert_eq!(dirty_err.code, ErrorCode::ExternalGitDrift);
    fs::remove_file(run_wt.worktree.join("src/dirty.rs")).unwrap();

    // Repack squash preserves T_final and Acdd-Integrated trailers.
    let expected_tree = current_scope_tree(&run_wt.worktree, None, &policy).unwrap();
    let repack_resp = repack_run_worktree(&RepackWorktreeReq {
        worktree: run_wt.worktree.clone(),
        base_commit: run_wt.head_commit.clone(),
        mode: HandoffRepackMode::Squash,
        allow_main: false,
        squash_message: None,
    })
    .expect("repack squash");
    assert_eq!(repack_resp.commit_count, 1);
    assert_eq!(repack_resp.final_tree, expected_tree);
    let squashed_msg = super::support::git_cmd(
        &run_wt.worktree,
        &["show", "-s", "--format=%B", repack_resp.head_after.as_str()],
    );
    assert!(squashed_msg.contains("Acdd-Integrated: run-repack-01/t1/"));
    assert!(squashed_msg.contains("Acdd-Integrated: run-repack-01/t2/"));

    // 2. Ephemeral `save.handoff { commit_scope: true, repack: squash }`: drift fails closed; handoff & retry succeed.
    fs::create_dir_all(primary.join(".acdd/workflows")).unwrap();
    fs::write(primary.join(".acdd/workflows/er.yaml"), "version: 2\ninherit: none\ngit: { isolation: worktree, worktrees: manual }\nagents: { a1: { mode: inline } }\ngates:\n  - { id: handoff, agent: a1, save: { handoff: { commit_scope: true, repack: squash } } }\n").unwrap();
    let gcmd = |d: &std::path::Path, a: &[&str]| super::support::git_cmd(d, a);
    gcmd(&primary, &["add", ".acdd/workflows/er.yaml"]);
    gcmd(&primary, &["commit", "-m", "add er"]);
    let ad = load_adapter(&primary, None).unwrap();
    let pv = build_domain_providers(&primary, &ad, None, vec![]).unwrap();
    let eng =
        acdd_state::usecases::StateEngine::open(super::support::base_engine_config(&primary), pv)
            .unwrap();
    let cr = CreateWorktreeReq {
        primary_worktree: primary,
        worktree_path: tmp.path().join("ewt"),
        branch_name: "milestone/er".into(),
        base_ref: "main".into(),
        copy_uncommitted_paths: vec![],
    };
    let wt = create_managed_worktree(&cr, None).unwrap();
    use acdd_state::usecases::dto::{StartReq, StateCommand as Cmd, StateCommandOutput as Out};
    let start_ep = |g: &str| {
        let Out::Start(st) = eng
            .execute(Cmd::Start(StartReq {
                goal: Some(g.into()),
                workflow: Some(".acdd/workflows/er.yaml".into()),
                worktree_path: Some(wt.worktree.clone()),
                target_base: Some("main".into()),
                ..Default::default()
            }))
            .unwrap()
        else {
            unreachable!()
        };
        st.run.run_id
    };
    let claim_sub = |rid: &RunId| {
        let r = rid.as_str().to_owned();
        let (Cmd::Claim(mut cl), Cmd::Submit(mut sb)) = (
            swarm_claim_cmd(&r, Some("handoff"), "a1"),
            swarm_pass_cmd(&r, "handoff", "a1"),
        ) else {
            unreachable!()
        };
        (cl.worktree, sb.worktree) = (Some(wt.worktree.clone()), Some(wt.worktree.clone()));
        eng.execute(Cmd::Claim(cl)).unwrap();
        sb
    };
    let rid0 = start_ep("e-0");
    for f in ["c1.rs", "c2.rs"] {
        fs::write(wt.worktree.join(format!("src/{f}")), "// r\n").unwrap();
        gcmd(&wt.worktree, &["add", &format!("src/{f}")]);
        gcmd(&wt.worktree, &["commit", "-m", f]);
    }
    let sb0 = claim_sub(&rid0);
    let head0 = current_head_commit(&wt.worktree).unwrap();
    gcmd(&wt.worktree, &["commit", "--allow-empty", "-m", "ext"]);
    let revs = || gcmd(&wt.worktree, &["rev-list", "--count", "main..HEAD"]);
    let n0 = revs();
    assert_eq!(
        eng.execute(Cmd::Submit(sb0.clone())).unwrap_err().code,
        ErrorCode::ExternalGitDrift
    );
    assert_eq!(revs(), n0);
    gcmd(&wt.worktree, &["reset", "--hard", head0.as_str()]);
    let Out::Submit(sub0) = eng.execute(Cmd::Submit(sb0)).unwrap() else {
        unreachable!()
    };
    let oid = sub0.committed_oid.unwrap();
    assert!(
        gcmd(&wt.worktree, &["rev-parse", &format!("{oid}^")]).trim() != head0.as_str()
            && revs().trim() == "2"
    );

    let rid1 = start_ep("e-1");
    let sb1 = claim_sub(&rid1);
    let pre = create_scoped_commit_with_expected(
        &ScopedCommitReq {
            worktree: wt.worktree,
            run_id: rid1,
            node_id: "root:handoff".into(),
            claim_revision: 1,
            base_head: oid,
            admitted_scope: vec!["**".into()],
            path_policy: policy,
            message: "acdd(root:handoff): crash-retry".into(),
            allow_main: false,
        },
        None,
    )
    .unwrap()
    .committed_oid
    .unwrap();
    let Out::Submit(sub1) = eng.execute(Cmd::Submit(sb1)).unwrap() else {
        unreachable!()
    };
    assert_eq!(sub1.committed_oid, Some(pre));
}

#[test]
fn archive_spec_rewrites_relative_links_atomically_and_fails_closed_on_broken_links() {
    let tmp = ScopedTempDir::create("acdd-swarm-archive-links").expect("tempdir");
    let primary = tmp.path().join("primary");
    fs::create_dir_all(&primary).unwrap();
    super::support::init_git_repo_on_branch(&primary, "main");
    fs::create_dir_all(primary.join("docs/milestones")).unwrap();
    fs::write(primary.join("docs/bar.md"), "# Bar\n").unwrap();
    fs::write(primary.join("docs/milestones/foo.md"), "# Foo\n").unwrap();
    fs::write(
        primary.join("ROADMAP.md"),
        "# Roadmap\n- [AC-005](docs/milestones/AC-005.md)\n",
    )
    .unwrap();
    fs::write(
        primary.join("docs/milestones/AC-006.md"),
        "# AC-006\nDepends on [AC-005](AC-005.md).\n",
    )
    .unwrap();
    let fenced = "~~~\n[missing](does-not-exist.md)\n~~~\n````\n```\n[gone](gone.md)\n````\n";
    let spec_md = &format!("# AC-005\nSee [foo](foo.md) and [bar](../bar.md).\n{fenced}");
    fs::write(primary.join("docs/milestones/AC-005.md"), spec_md).unwrap();
    super::support::git_cmd(&primary, &["add", "."]);
    super::support::git_cmd(&primary, &["commit", "-m", "seed docs"]);

    let run_wt = create_managed_worktree(
        &CreateWorktreeReq {
            primary_worktree: primary.clone(),
            worktree_path: tmp.path().join("run-wt"),
            branch_name: "milestone/ac005-arch".to_owned(),
            base_ref: "main".to_owned(),
            copy_uncommitted_paths: vec![],
        },
        None,
    )
    .unwrap();
    let run_id = RunId::new("run-arch-01").unwrap();

    // 1. Broken relative link aborts handoff before mutating disk or creating a commit.
    let broken_md = "# AC-005\nBroken [missing](does-not-exist.md).\n";
    let head_before = current_head_commit(&run_wt.worktree).unwrap();
    let err = archive_spec_with_git(&ArchiveCommitReq {
        worktree: run_wt.worktree.clone(),
        run_id: run_id.clone(),
        node_id: "root:handoff".to_owned(),
        claim_revision: 1,
        run_base_head: Some(run_wt.head_commit.clone()),
        spec_relpath: "docs/milestones/AC-005.md".to_owned(),
        archive_relpath: "docs/milestones/archive/AC-005.md".to_owned(),
        rendered_archive_markdown: broken_md.to_owned(),
        rendered_archive_digest: sha256_hex(broken_md.as_bytes()),
        should_commit: true,
        allow_main: false,
        commit_message: "archive AC-005".to_owned(),
    })
    .unwrap_err();
    assert_eq!(err.code, ErrorCode::ExternalGitDrift);
    assert_eq!(current_head_commit(&run_wt.worktree).unwrap(), head_before);
    assert!(!run_wt
        .worktree
        .join("docs/milestones/archive/AC-005.md")
        .exists());

    // 2. Valid relative links rewrite atomically in archived spec, ROADMAP.md, and active milestones.
    let resp = archive_spec_with_git(&ArchiveCommitReq {
        worktree: run_wt.worktree.clone(),
        run_id,
        node_id: "root:handoff".to_owned(),
        claim_revision: 1,
        run_base_head: Some(run_wt.head_commit),
        spec_relpath: "docs/milestones/AC-005.md".to_owned(),
        archive_relpath: "docs/milestones/archive/AC-005.md".to_owned(),
        rendered_archive_markdown: spec_md.to_owned(),
        rendered_archive_digest: sha256_hex(spec_md.as_bytes()),
        should_commit: true,
        allow_main: false,
        commit_message: "archive AC-005".to_owned(),
    })
    .expect("archive with link rewrite");
    assert!(resp.committed_oid.is_some());
    assert!(!run_wt.worktree.join("docs/milestones/AC-005.md").exists());

    let archived =
        fs::read_to_string(run_wt.worktree.join("docs/milestones/archive/AC-005.md")).unwrap();
    assert!(archived.contains("[foo](../foo.md)"), "{archived}");
    assert!(archived.contains("[bar](../../bar.md)"), "{archived}");
    assert!(
        archived.ends_with(fenced),
        "fenced links stay verbatim: {archived}"
    );

    let roadmap = fs::read_to_string(run_wt.worktree.join("ROADMAP.md")).unwrap();
    assert!(
        roadmap.contains("(docs/milestones/archive/AC-005.md)"),
        "{roadmap}"
    );

    let sibling = fs::read_to_string(run_wt.worktree.join("docs/milestones/AC-006.md")).unwrap();
    assert!(sibling.contains("(archive/AC-005.md)"), "{sibling}");
}

#[test]
fn parallel_mode_admission_next_concurrency_and_consolidated_barrier_rejection() {
    use acdd_core::contracts::ids::WorkerId;
    use acdd_core::ports::CompositeDomainProvider;
    use acdd_core::response::Detail;
    use acdd_state::harness::RunHarness;
    use acdd_state::machine::compute_schedule;
    use acdd_state::types::{
        ArtifactKind, FindingItem, FindingSeverity, NodeStatus, RejectionFindings, RejectionKind,
        SubmitAction, ValidatedObservations,
    };
    use acdd_state::usecases::dto::{
        ClaimReq, StartReq, StateCommand, StateCommandOutput, SubmitReq,
    };

    let wf_window = r#"version: 2
inherit: none
agents:
  worker:
    mode: subagent
gates:
  - id: checks
    mode: parallel
    max_concurrency: 2
    gates:
      - id: a
        agent: worker
        proof: none
        save: none
      - id: b
        agent: worker
        proof: none
        save: none
      - id: c
        agent: worker
        proof: none
        save: none
    pass: done
  - id: done
    proof: none
    save: none
"#;
    let wf_fail_target = r#"version: 2
inherit: none
agents:
  worker:
    mode: subagent
proofs:
  par_review:
    rejection_kinds: [architectural_drift, defect]
    schema: { type: object }
gates:
  - id: build
    agent: worker
    proof: none
    save: none
    pass: checks
  - id: checks
    mode: parallel
    max_concurrency: 2
    fail:
      architectural_drift:
        to: build
        reset_context: true
      defect: build
    gates:
      - id: a
        agent: worker
        proof: par_review
        save: none
      - id: b
        agent: worker
        proof: par_review
        save: none
      - id: c
        agent: worker
        proof: par_review
        save: none
    pass: done
  - id: done
    proof: none
    save: none
"#;
    let wf_escalate = r#"version: 2
inherit: none
agents:
  worker:
    mode: subagent
gates:
  - id: checks
    mode: parallel
    max_concurrency: 2
    max_attempts: 2
    gates:
      - id: a
        agent: worker
        proof: none
        save: none
        max_attempts: 1
      - id: b
        agent: worker
        proof: none
        save: none
      - id: c
        agent: worker
        proof: none
        save: none
"#;

    let tmp = ScopedTempDir::create("acdd-swarm-parallel-inmem").expect("tempdir");
    let root = tmp.path().to_path_buf();
    fs::create_dir_all(root.join(".acdd/workflows")).unwrap();
    fs::write(root.join(".acdd/workflows/parallel.yaml"), wf_window).unwrap();
    fs::write(
        root.join(".acdd/workflows/parallel_fail.yaml"),
        wf_fail_target,
    )
    .unwrap();
    fs::write(
        root.join(".acdd/workflows/parallel_escalate.yaml"),
        wf_escalate,
    )
    .unwrap();

    let h = RunHarness::in_memory().unwrap();
    let cfg = super::support::base_engine_config(&root);
    let provider = CompositeDomainProvider::default();

    let claim_req = |run_id: &str, node: &str, worker: &str| {
        StateCommand::Claim(ClaimReq {
            run: Some(run_id.to_owned()),
            node: Some(node.to_owned()),
            worker_id: WorkerId::new(worker).unwrap(),
            session_fingerprint: None,
            force: false,
            steal_remote: false,
            worktree: None,
            detail: Detail::Compact,
        })
    };
    let submit_pass_with_evidence =
        |run_id: &str, node: &str, worker: &str, custom_evidence: Option<serde_json::Value>| {
            StateCommand::Submit(Box::new(SubmitReq {
                run: Some(run_id.to_owned()),
                node: node.to_owned(),
                action: SubmitAction::Pass,
                worker_id: WorkerId::new(worker).unwrap(),
                claim_revision: None,
                test_target: None,
                rejection_findings: None,
                custom_evidence,
                verified_invariants: Vec::new(),
                summary: Some("passed".to_owned()),
                allow_main: false,
                worktree: None,
            }))
        };
    let submit_pass = |run_id: &str, node: &str, worker: &str| {
        submit_pass_with_evidence(run_id, node, worker, None)
    };
    let ready_cursors = |run_id: &acdd_core::contracts::ids::RunId| -> Vec<String> {
        let snap = h.reader().load_run_graph(run_id).unwrap().unwrap();
        let sched = compute_schedule(&snap, &ValidatedObservations::default()).unwrap();
        sched
            .ready_root_nodes
            .into_iter()
            .map(|id| {
                acdd_core::contracts::ids::NodeCursor::from_node_id(&id)
                    .unwrap()
                    .to_string()
            })
            .collect()
    };

    // 1. Sliding window `max_concurrency: 2` admission and promotion.
    let run1 = match h
        .execute(
            &cfg,
            &provider,
            StateCommand::Start(StartReq {
                workflow: Some(".acdd/workflows/parallel.yaml".to_owned()),
                goal: Some("parallel window".to_owned()),
                in_place: true,
                ..Default::default()
            }),
        )
        .unwrap()
    {
        StateCommandOutput::Start(s) => s.run.run_id,
        other => panic!("unexpected start output: {other:?}"),
    };
    let run1_str = run1.to_string();
    assert_eq!(ready_cursors(&run1), vec!["checks.a", "checks.b"]);

    for (cursor, worker) in [("checks.a", "w-a"), ("checks.b", "w-b")] {
        h.execute(&cfg, &provider, claim_req(&run1_str, cursor, worker))
            .unwrap();
    }
    h.execute(&cfg, &provider, submit_pass(&run1_str, "checks.a", "w-a"))
        .unwrap();
    assert_eq!(ready_cursors(&run1), vec!["checks.c"]);

    // 2. Consolidated barrier rejection -> fail target `ClaimResp.unresolved_findings` + `context_reset_required`.
    let h2 = RunHarness::in_memory().unwrap();
    let run2 = match h2
        .execute(
            &cfg,
            &provider,
            StateCommand::Start(StartReq {
                workflow: Some(".acdd/workflows/parallel_fail.yaml".to_owned()),
                goal: Some("parallel consolidated reject".to_owned()),
                in_place: true,
                ..Default::default()
            }),
        )
        .unwrap()
    {
        StateCommandOutput::Start(s) => s.run.run_id,
        other => panic!("unexpected start output: {other:?}"),
    };
    let run2_str = run2.to_string();
    h2.execute(&cfg, &provider, claim_req(&run2_str, "build", "w-build"))
        .unwrap();
    h2.execute(&cfg, &provider, submit_pass(&run2_str, "build", "w-build"))
        .unwrap();

    for (cursor, worker) in [("checks.a", "w-a"), ("checks.b", "w-b")] {
        h2.execute(&cfg, &provider, claim_req(&run2_str, cursor, worker))
            .unwrap();
    }

    // `a` passes -> `c` is promoted from `Pending` to `Ready` and claimed.
    h2.execute(
        &cfg,
        &provider,
        submit_pass_with_evidence(&run2_str, "checks.a", "w-a", Some(serde_json::json!({}))),
    )
    .unwrap();
    h2.execute(&cfg, &provider, claim_req(&run2_str, "checks.c", "w-c"))
        .unwrap();

    // `c` rejects while `b` is still in-flight -> parked with `barrier_pending: true` (at `claim_revision == 1`).
    h2.execute(
        &cfg,
        &provider,
        StateCommand::Submit(Box::new(SubmitReq {
            run: Some(run2_str.clone()),
            node: "checks.c".to_owned(),
            action: SubmitAction::Reject,
            worker_id: WorkerId::new("w-c").unwrap(),
            claim_revision: None,
            test_target: None,
            rejection_findings: Some(RejectionFindings {
                kind: RejectionKind::defect(),
                summary: "branch c defect".to_owned(),
                blackboard_message_id: None,
                items: vec![FindingItem {
                    severity: FindingSeverity::High,
                    path: Some("src/c.rs".to_owned()),
                    message: "issue c".to_owned(),
                    remediation: "fix c".to_owned(),
                }],
            }),
            custom_evidence: None,
            verified_invariants: Vec::new(),
            summary: None,
            allow_main: false,
            worktree: None,
        })),
    )
    .unwrap();

    // `b` rejects as last in-flight sibling -> consolidated barrier fail fires.
    let b_resp = match h2
        .execute(
            &cfg,
            &provider,
            StateCommand::Submit(Box::new(SubmitReq {
                run: Some(run2_str.clone()),
                node: "checks.b".to_owned(),
                action: SubmitAction::Reject,
                worker_id: WorkerId::new("w-b").unwrap(),
                claim_revision: None,
                test_target: None,
                rejection_findings: Some(RejectionFindings {
                    kind: RejectionKind::architectural_drift(),
                    summary: "branch b drift".to_owned(),
                    blackboard_message_id: None,
                    items: vec![FindingItem {
                        severity: FindingSeverity::High,
                        path: Some("src/b.rs".to_owned()),
                        message: "issue b".to_owned(),
                        remediation: "fix b".to_owned(),
                    }],
                }),
                custom_evidence: None,
                verified_invariants: Vec::new(),
                summary: None,
                allow_main: false,
                worktree: None,
            })),
        )
        .unwrap()
    {
        StateCommandOutput::Submit(s) => s,
        other => panic!("unexpected submit output: {other:?}"),
    };
    assert_eq!(b_resp.new_node_status, NodeStatus::Pending);

    let snap = h2.reader().load_run_graph(&run2).unwrap().unwrap();
    assert_eq!(
        snap.nodes
            .iter()
            .find(|n| n.node_id == "root:build")
            .unwrap()
            .status,
        NodeStatus::Ready
    );
    let c_round2 = snap
        .nodes
        .iter()
        .find(|n| n.node_id == "root:checks.c")
        .unwrap();
    assert_eq!(c_round2.status, NodeStatus::Pending);
    assert_eq!(
        c_round2.claim_revision, 2,
        "reset must advance checks.c claim_revision past its Round-1 barrier_pending artifact"
    );
    let consolidated = snap
        .artifacts
        .iter()
        .rfind(|a| a.node_id == "root:checks" && a.kind == ArtifactKind::Findings)
        .expect("consolidated findings artifact on root:checks");
    let val: serde_json::Value = serde_json::from_str(&consolidated.payload_json).unwrap();
    assert_eq!(val["kind"], "architectural_drift");
    assert_eq!(val["reset_gate_id"], "build");
    let summary = val["summary"].as_str().unwrap();
    assert!(summary.contains("branch c defect"), "{summary}");
    assert!(summary.contains("branch b drift"), "{summary}");
    assert_eq!(val["items"].as_array().unwrap().len(), 2);

    // Re-claiming `build` surfaces consolidated `unresolved_findings`, `context_reset_required`, and `session_action`.
    let build_reclaim = match h2
        .execute(&cfg, &provider, claim_req(&run2_str, "build", "w-build-2"))
        .unwrap()
    {
        StateCommandOutput::Claim(c) => c,
        other => panic!("unexpected claim output: {other:?}"),
    };
    assert!(build_reclaim.context_reset_required);
    assert_eq!(
        build_reclaim.session_action,
        Some(acdd_state::runner::waves::SessionAction::Fresh)
    );
    let uf = build_reclaim
        .unresolved_findings
        .expect("build reclaim must receive consolidated unresolved_findings");
    let uf_summary = uf["findings"]["summary"].as_str().unwrap();
    assert!(uf_summary.contains("branch c defect"), "{uf_summary}");
    assert!(uf_summary.contains("branch b drift"), "{uf_summary}");

    // Round 2 after `build` passes: `checks.c` starts Pending (at `claim_revision == 2`),
    // Round-1 `barrier_pending` must not block `checks.c` promotion,
    // and completing `checks` must clear container `unresolved_findings` before `done` is claimed.
    h2.execute(
        &cfg,
        &provider,
        submit_pass(&run2_str, "build", "w-build-2"),
    )
    .unwrap();
    let snap_r2 = h2.reader().load_run_graph(&run2).unwrap().unwrap();
    assert_eq!(
        snap_r2
            .nodes
            .iter()
            .find(|n| n.node_id == "root:checks.c")
            .unwrap()
            .status,
        NodeStatus::Pending
    );
    for (cursor, worker) in [("checks.a", "w-a2"), ("checks.b", "w-b2")] {
        h2.execute(&cfg, &provider, claim_req(&run2_str, cursor, worker))
            .unwrap();
        h2.execute(
            &cfg,
            &provider,
            submit_pass_with_evidence(&run2_str, cursor, worker, Some(serde_json::json!({}))),
        )
        .unwrap();
    }
    h2.execute(&cfg, &provider, claim_req(&run2_str, "checks.c", "w-c2"))
        .unwrap();
    h2.execute(
        &cfg,
        &provider,
        submit_pass_with_evidence(&run2_str, "checks.c", "w-c2", Some(serde_json::json!({}))),
    )
    .unwrap();
    let done_claim = match h2
        .execute(&cfg, &provider, claim_req(&run2_str, "done", "w-done"))
        .unwrap()
    {
        StateCommandOutput::Claim(c) => c,
        other => panic!("unexpected claim output: {other:?}"),
    };
    assert!(
        done_claim.unresolved_findings.is_none(),
        "completed container findings must not leak to downstream done: {:?}",
        done_claim.unresolved_findings
    );

    // 3. Barrier `max_attempts` escalation when a parked sibling exhausted attempts and the final sibling passes.
    let h3 = RunHarness::in_memory().unwrap();
    let run3 = match h3
        .execute(
            &cfg,
            &provider,
            StateCommand::Start(StartReq {
                workflow: Some(".acdd/workflows/parallel_escalate.yaml".to_owned()),
                goal: Some("parallel escalation".to_owned()),
                in_place: true,
                ..Default::default()
            }),
        )
        .unwrap()
    {
        StateCommandOutput::Start(s) => s.run.run_id,
        other => panic!("unexpected start output: {other:?}"),
    };
    let run3_str = run3.to_string();
    for (cursor, worker) in [("checks.a", "w-a"), ("checks.b", "w-b")] {
        h3.execute(&cfg, &provider, claim_req(&run3_str, cursor, worker))
            .unwrap();
    }
    h3.execute(
        &cfg,
        &provider,
        StateCommand::Submit(Box::new(SubmitReq {
            run: Some(run3_str.clone()),
            node: "checks.a".to_owned(),
            action: SubmitAction::Reject,
            worker_id: WorkerId::new("w-a").unwrap(),
            claim_revision: None,
            test_target: None,
            rejection_findings: Some(RejectionFindings {
                kind: RejectionKind::defect(),
                summary: "exhausted branch a".to_owned(),
                blackboard_message_id: None,
                items: vec![FindingItem {
                    severity: FindingSeverity::High,
                    path: Some("src/a.rs".to_owned()),
                    message: "fatal a".to_owned(),
                    remediation: "fix a".to_owned(),
                }],
            }),
            custom_evidence: None,
            verified_invariants: Vec::new(),
            summary: None,
            allow_main: false,
            worktree: None,
        })),
    )
    .unwrap();
    h3.execute(&cfg, &provider, submit_pass(&run3_str, "checks.b", "w-b"))
        .unwrap();

    let snap3 = h3.reader().load_run_graph(&run3).unwrap().unwrap();
    let status_of = |id: &str| {
        snap3
            .nodes
            .iter()
            .find(|n| n.node_id == id)
            .map(|n| n.status)
            .unwrap()
    };
    assert_eq!(status_of("root:checks"), NodeStatus::Escalated);
    assert_eq!(status_of("root:checks.a"), NodeStatus::Escalated);
    assert_eq!(status_of("root:checks.b"), NodeStatus::Completed);
    assert_eq!(status_of("root:checks.c"), NodeStatus::Cancelled);
}

#[test]
fn parallel_barrier_declarative_priority_matrix() {
    use acdd_core::contracts::ids::WorkerId;
    use acdd_core::errors::AcddError;
    use acdd_core::ports::CompositeDomainProvider;
    use acdd_state::harness::RunHarness;
    use acdd_state::types::{
        ArtifactKind, ClaimOutcome, FindingItem, FindingSeverity, NodeStatus, RejectionFindings,
        RejectionKind, SubmitAction,
    };
    use acdd_state::usecases::dto::{StartReq, StateCommand, StateCommandOutput, SubmitReq};
    use acdd_state::usecases::StateEngineConfig;
    use std::collections::BTreeMap;

    fn pass_cmd(
        run: &str,
        node: &str,
        worker: &str,
        custom_evidence: Option<serde_json::Value>,
    ) -> StateCommand {
        StateCommand::Submit(Box::new(SubmitReq {
            run: Some(run.to_owned()),
            node: node.to_owned(),
            action: SubmitAction::Pass,
            worker_id: WorkerId::new(worker).unwrap(),
            claim_revision: None,
            test_target: None,
            rejection_findings: None,
            custom_evidence,
            verified_invariants: Vec::new(),
            summary: None,
            allow_main: false,
            worktree: None,
        }))
    }

    fn reject_cmd(run: &str, node: &str, worker: &str, kind: &str) -> StateCommand {
        StateCommand::Submit(Box::new(SubmitReq {
            run: Some(run.to_owned()),
            node: node.to_owned(),
            action: SubmitAction::Reject,
            worker_id: WorkerId::new(worker).unwrap(),
            claim_revision: None,
            test_target: None,
            rejection_findings: Some(RejectionFindings {
                kind: RejectionKind::new(kind).unwrap(),
                summary: format!("{node} {kind}"),
                blackboard_message_id: None,
                items: vec![FindingItem {
                    severity: FindingSeverity::High,
                    path: None,
                    message: "msg".to_owned(),
                    remediation: "fix".to_owned(),
                }],
            }),
            custom_evidence: None,
            verified_invariants: Vec::new(),
            summary: None,
            allow_main: false,
            worktree: None,
        }))
    }

    fn start_and_claim_checks(
        root: &Path,
        cfg: &StateEngineConfig,
        provider: &CompositeDomainProvider,
        label: &str,
        wf_rel: String,
        wf: &str,
        inputs: Option<serde_json::Value>,
    ) -> (RunHarness, RunId, String) {
        fs::write(root.join(&wf_rel), wf).unwrap();
        let h = RunHarness::in_memory().unwrap();
        let run_id = match h
            .execute(
                cfg,
                provider,
                StateCommand::Start(StartReq {
                    workflow: Some(wf_rel),
                    goal: Some(label.to_owned()),
                    in_place: true,
                    inputs,
                    ..Default::default()
                }),
            )
            .unwrap()
        {
            StateCommandOutput::Start(s) => s.run.run_id,
            other => panic!("{label}: expected Start: {other:?}"),
        };
        let rstr = run_id.to_string();
        h.execute(cfg, provider, swarm_claim_cmd(&rstr, Some("build"), "wb"))
            .unwrap();
        h.execute(cfg, provider, pass_cmd(&rstr, "build", "wb", None))
            .unwrap();
        for (br, w) in [("checks.a", "wa"), ("checks.b", "wc")] {
            h.execute(cfg, provider, swarm_claim_cmd(&rstr, Some(br), w))
                .unwrap();
        }
        (h, run_id, rstr)
    }

    fn assert_rejected_submit_unchanged(
        h: &RunHarness,
        run_id: &RunId,
        label: &str,
        err: AcddError,
    ) {
        assert_eq!(err.code, ErrorCode::WorkflowSchemaInvalid, "{label}");
        let unchanged = h.reader().load_run_graph(run_id).unwrap().unwrap();
        let node_a = unchanged
            .nodes
            .iter()
            .find(|n| n.node_id == "root:checks.a")
            .unwrap();
        assert_eq!(node_a.status, NodeStatus::InProgress, "{label}");
        assert_eq!(node_a.attempt, 0, "{label}");
        assert!(
            unchanged
                .claims
                .iter()
                .any(|c| c.node_id == "root:checks.a" && c.outcome == ClaimOutcome::Active),
            "{label}: active claim must remain intact"
        );
        assert!(
            !unchanged
                .artifacts
                .iter()
                .any(|a| a.kind == ArtifactKind::Findings),
            "{label}: invalid reject must not persist findings"
        );
    }

    let tmp = ScopedTempDir::create("acdd-swarm-par-priority").expect("tempdir");
    let root = tmp.path().to_path_buf();
    let cfg = super::support::base_engine_config(&root);
    let provider = CompositeDomainProvider::default();
    fs::create_dir_all(root.join(".acdd/workflows")).unwrap();

    // Matrix: (label, yaml_fail_block, first_reject_branch, first_kind, second_reject_branch, second_kind, expected_winning_kind, expected_ready_node, expected_reset)
    let cases = [
        (
            "arch_first_bugfix_then_arch",
            "      architecture:\n        to: rearchitect\n        reset_context: true\n      bugfix: build",
            "checks.a",
            "bugfix",
            "checks.b",
            "architecture",
            "architecture",
            "root:rearchitect",
            true,
        ),
        (
            "arch_first_arch_then_bugfix",
            "      architecture:\n        to: rearchitect\n        reset_context: true\n      bugfix: build",
            "checks.b",
            "architecture",
            "checks.a",
            "bugfix",
            "architecture",
            "root:rearchitect",
            true,
        ),
        (
            "bugfix_first_bugfix_then_arch",
            "      bugfix: build\n      architecture:\n        to: rearchitect\n        reset_context: true",
            "checks.a",
            "bugfix",
            "checks.b",
            "architecture",
            "bugfix",
            "root:build",
            false,
        ),
        (
            "bugfix_first_arch_then_bugfix",
            "      bugfix: build\n      architecture:\n        to: rearchitect\n        reset_context: true",
            "checks.b",
            "architecture",
            "checks.a",
            "bugfix",
            "bugfix",
            "root:build",
            false,
        ),
    ];

    for (
        label,
        fail_block,
        first_branch,
        first_kind,
        second_branch,
        second_kind,
        expected_kind,
        expected_ready_node,
        expected_reset,
    ) in cases
    {
        let wf_rel = format!(".acdd/workflows/{label}.yaml");
        let wf = format!(
            r#"version: 2
inherit: none
agents:
  worker: {{ mode: subagent }}
proofs:
  custom_par:
    rejection_kinds: [architecture, bugfix]
    schema: {{ type: object }}
gates:
  - id: build
    agent: worker
    proof: none
    save: none
    pass: checks
  - id: checks
    mode: parallel
    max_concurrency: 2
    fail:
{fail_block}
    gates:
      - id: a
        agent: worker
        proof: custom_par
        save: none
      - id: b
        agent: worker
        proof: custom_par
        save: none
    pass: done
  - id: rearchitect
    agent: worker
    proof: none
    save: none
    pass: build
  - id: done
    proof: none
    save: none
"#
        );
        let (h, run_id, rstr) =
            start_and_claim_checks(&root, &cfg, &provider, label, wf_rel, &wf, None);
        let workers = BTreeMap::from([("checks.a", "wa"), ("checks.b", "wc")]);
        for (br, k) in [(first_branch, first_kind), (second_branch, second_kind)] {
            h.execute(&cfg, &provider, reject_cmd(&rstr, br, workers[br], k))
                .unwrap();
        }

        let snap = h.reader().load_run_graph(&run_id).unwrap().unwrap();
        assert_eq!(
            snap.nodes
                .iter()
                .find(|n| n.node_id == expected_ready_node)
                .unwrap()
                .status,
            NodeStatus::Ready,
            "{label}: expected {expected_ready_node} to become Ready"
        );
        let art = snap
            .artifacts
            .iter()
            .rfind(|a| a.node_id == "root:checks" && a.kind == ArtifactKind::Findings)
            .unwrap();
        let val: serde_json::Value = serde_json::from_str(&art.payload_json).unwrap();
        assert_eq!(val["kind"], expected_kind, "{label}");
        assert_eq!(val["reset_worker_context"], expected_reset, "{label}");
        if expected_reset {
            assert_eq!(val["reset_gate_id"], "build", "{label}");
        } else {
            assert!(val["reset_gate_id"].is_null(), "{label}");
        }
    }

    // Mixed parent/child fail configurations: parent barrier policy governs unconditionally,
    // failing closed on undeclared kinds before parking without mutating claims, attempts, or artifacts.
    let mixed_cases = [
        (
            "mixed_parent_map_child_scalar",
            "      bugfix: build",
            "        fail: b",
            true,
        ),
        (
            "mixed_parent_scalar_child_map",
            "    fail: build",
            "        fail:\n          bugfix:\n            to: b\n            reset_context: true",
            false,
        ),
    ];
    for (label, parent_fail, child_a_fail, reject_unknown_kind) in mixed_cases {
        let wf_rel = format!(".acdd/workflows/{label}.yaml");
        let parent_fail_block = if parent_fail.trim_start().starts_with("fail:") {
            parent_fail.to_owned()
        } else {
            format!("    fail:\n{parent_fail}")
        };
        let wf = format!(
            r#"version: 2
inherit: none
agents:
  worker: {{ mode: subagent }}
proofs:
  custom_par:
    rejection_kinds: [bugfix]
    schema: {{ type: object }}
gates:
  - id: build
    agent: worker
    proof: none
    save: none
    pass: checks
  - id: checks
    mode: parallel
    max_concurrency: 2
{parent_fail_block}
    gates:
      - id: a
        agent: worker
        proof: custom_par
        save: none
{child_a_fail}
      - id: b
        agent: worker
        proof: custom_par
        save: none
    pass: done
  - id: done
    proof: none
    save: none
"#
        );
        let (h, run_id, rstr) =
            start_and_claim_checks(&root, &cfg, &provider, label, wf_rel, &wf, None);

        if reject_unknown_kind {
            let err = h
                .execute(
                    &cfg,
                    &provider,
                    reject_cmd(&rstr, "checks.a", "wa", "unknown_kind"),
                )
                .unwrap_err();
            assert_rejected_submit_unchanged(&h, &run_id, label, err);
        }

        h.execute(
            &cfg,
            &provider,
            reject_cmd(&rstr, "checks.a", "wa", "bugfix"),
        )
        .unwrap();
        h.execute(
            &cfg,
            &provider,
            pass_cmd(&rstr, "checks.b", "wc", Some(json!({}))),
        )
        .unwrap();

        let snap = h.reader().load_run_graph(&run_id).unwrap().unwrap();
        assert_eq!(
            snap.nodes
                .iter()
                .find(|n| n.node_id == "root:build")
                .unwrap()
                .status,
            NodeStatus::Ready,
            "{label}: parent fail route must activate build"
        );
        assert_eq!(
            snap.nodes
                .iter()
                .find(|n| n.node_id == "root:checks.b")
                .unwrap()
                .status,
            NodeStatus::Pending,
            "{label}: child b must reset with barrier"
        );
        let art = snap
            .artifacts
            .iter()
            .rfind(|a| a.node_id == "root:checks" && a.kind == ArtifactKind::Findings)
            .unwrap();
        let val: serde_json::Value = serde_json::from_str(&art.payload_json).unwrap();
        assert_eq!(val["kind"], "bugfix", "{label}");
        assert_eq!(val["reset_worker_context"], false, "{label}");
        assert!(val["reset_gate_id"].is_null(), "{label}");
    }

    // #1008 parallel barrier `when:`-excluded recovery targets: fallback with claim reset and no-fallback atomicity.
    for (label, has_fallback) in [
        ("when_parallel_fallback", true),
        ("when_parallel_no_fallback", false),
    ] {
        let wf_rel = format!(".acdd/workflows/{label}.yaml");
        let fallback_line = if has_fallback {
            "      bugfix: build\n"
        } else {
            ""
        };
        let wf = format!(
            r#"version: 2
inherit: none
agents:
  worker: {{ mode: subagent, reuse: on_reject }}
proofs:
  custom_par:
    rejection_kinds: [architecture, bugfix]
    schema: {{ type: object }}
gates:
  - id: build
    agent: worker
    proof: none
    save: none
    pass: checks
  - id: checks
    mode: parallel
    max_concurrency: 2
    fail:
      architecture:
        to: retry
        reset_context: true
{fallback_line}    gates:
      - id: a
        agent: worker
        proof: custom_par
        save: none
      - id: b
        agent: worker
        proof: custom_par
        save: none
    pass: done
  - id: retry
    agent: worker
    when: input.enabled
    proof: none
    save: none
    pass: done
  - id: done
    proof: none
    save: none
"#
        );
        let (h, run_id, rstr) = start_and_claim_checks(
            &root,
            &cfg,
            &provider,
            label,
            wf_rel,
            &wf,
            Some(json!({ "enabled": false })),
        );
        let rej_res = h.execute(
            &cfg,
            &provider,
            reject_cmd(&rstr, "checks.a", "wa", "architecture"),
        );
        if !has_fallback {
            let err = rej_res.expect_err(&format!(
                "{label}: no-fallback must fail closed before parking"
            ));
            assert_rejected_submit_unchanged(&h, &run_id, label, err);
            continue;
        }
        rej_res.unwrap();
        h.execute(
            &cfg,
            &provider,
            pass_cmd(&rstr, "checks.b", "wc", Some(json!({}))),
        )
        .unwrap();
        let snap = h.reader().load_run_graph(&run_id).unwrap().unwrap();
        assert_eq!(
            snap.nodes
                .iter()
                .find(|n| n.node_id == "root:build")
                .unwrap()
                .status,
            NodeStatus::Ready,
            "{label}: fallback must activate build"
        );
        assert_eq!(
            snap.nodes
                .iter()
                .find(|n| n.node_id == "root:done")
                .unwrap()
                .status,
            NodeStatus::Pending,
            "{label}: done must stay Pending"
        );
        let art = snap
            .artifacts
            .iter()
            .rfind(|a| a.node_id == "root:checks" && a.kind == ArtifactKind::Findings)
            .unwrap();
        let val: serde_json::Value = serde_json::from_str(&art.payload_json).unwrap();
        assert_eq!(val["reset_worker_context"], true, "{label}");
        assert_eq!(val["reset_gate_id"], "build", "{label}");
        let b_claim = match h
            .execute(
                &cfg,
                &provider,
                swarm_claim_cmd(&rstr, Some("build"), "wb2"),
            )
            .unwrap()
        {
            StateCommandOutput::Claim(c) => c,
            other => panic!("{label}: expected Claim: {other:?}"),
        };
        assert!(
            b_claim.context_reset_required,
            "{label}: fallback build claim must require context reset"
        );
    }
}

#[test]
fn lockfree_save_none_claims_and_cas_race_under_held_repo_lock() {
    use acdd_core::contracts::ids::WorkerId;
    use acdd_core::platform::lock::acquire_exclusive;
    use acdd_core::ports::CompositeDomainProvider;
    use acdd_core::response::Detail;
    use acdd_state::types::SubmitAction;
    use acdd_state::usecases::dto::{
        ClaimReq, StartReq, StateCommand, StateCommandOutput, SubmitReq, VerifyReq,
    };
    use acdd_state::usecases::StateEngine;
    use std::sync::Arc;

    let tmp = ScopedTempDir::create("acdd-swarm-lockfree-cas").expect("tempdir");
    let primary = tmp.path().join("primary");
    fs::create_dir_all(&primary).unwrap();
    super::support::init_git_repo_on_branch(&primary, "main");
    fs::write(primary.join("README.md"), "# Lockfree test\n").unwrap();
    super::support::git_cmd(&primary, &["add", "."]);
    super::support::git_cmd(&primary, &["commit", "-m", "seed"]);

    let wf_yaml = r#"version: 2
inherit: none
agents:
  worker:
    mode: subagent
commands:
  ok_cmd:
    command: "true"
gates:
  - id: checks
    mode: parallel
    max_concurrency: 2
    gates:
      - id: a
        agent: worker
        command: ok_cmd
        proof: command
        save: none
      - id: b
        agent: worker
        proof: none
        save: none
"#;
    fs::create_dir_all(primary.join(".acdd/workflows")).unwrap();
    fs::write(primary.join(".acdd/workflows/lockfree.yaml"), wf_yaml).unwrap();

    let config = super::support::base_engine_config(&primary);
    let engine = StateEngine::open(config, Arc::new(CompositeDomainProvider::default())).unwrap();

    let run_id = match engine
        .execute(StateCommand::Start(StartReq {
            workflow: Some(".acdd/workflows/lockfree.yaml".to_owned()),
            goal: Some("lockfree cas".to_owned()),
            in_place: true,
            ..Default::default()
        }))
        .unwrap()
    {
        StateCommandOutput::Start(s) => s.run.run_id.to_string(),
        other => panic!("unexpected start output: {other:?}"),
    };

    // Hold `.git/acdd/repo.lock` externally across all `save: none` claims, verifies, and submits.
    let _external_repo_lock = acquire_exclusive(&primary.join(".git/acdd/repo.lock")).unwrap();

    // Multi-threaded `node: None` self-claim race under SQLite CAS retry: both threads succeed on distinct shards.
    let claimed_cursors = std::thread::scope(|s| {
        let h1 = s.spawn(|| {
            engine.execute(StateCommand::Claim(ClaimReq {
                run: Some(run_id.clone()),
                node: None,
                worker_id: WorkerId::new("w-race-1").unwrap(),
                session_fingerprint: None,
                force: false,
                steal_remote: false,
                worktree: None,
                detail: Detail::Compact,
            }))
        });
        let h2 = s.spawn(|| {
            engine.execute(StateCommand::Claim(ClaimReq {
                run: Some(run_id.clone()),
                node: None,
                worker_id: WorkerId::new("w-race-2").unwrap(),
                session_fingerprint: None,
                force: false,
                steal_remote: false,
                worktree: None,
                detail: Detail::Compact,
            }))
        });
        let r1 = h1.join().unwrap().expect("thread 1 lock-free claim");
        let r2 = h2.join().unwrap().expect("thread 2 lock-free claim");
        let c1 = match r1 {
            StateCommandOutput::Claim(c) => (c.node_cursor.to_string(), c.worker_id.to_string()),
            other => panic!("unexpected output: {other:?}"),
        };
        let c2 = match r2 {
            StateCommandOutput::Claim(c) => (c.node_cursor.to_string(), c.worker_id.to_string()),
            other => panic!("unexpected output: {other:?}"),
        };
        [c1, c2]
    });
    assert_ne!(claimed_cursors[0].0, claimed_cursors[1].0);

    // Racing a third worker onto already-claimed `checks.a` fails closed without partial state.
    let loser = engine
        .execute(StateCommand::Claim(ClaimReq {
            run: Some(run_id.clone()),
            node: Some("checks.a".to_owned()),
            worker_id: WorkerId::new("w-loser").unwrap(),
            session_fingerprint: None,
            force: false,
            steal_remote: false,
            worktree: None,
            detail: Detail::Compact,
        }))
        .unwrap_err();
    assert_eq!(loser.code, ErrorCode::TaskAlreadyClaimed);

    // Non-pure `save: none` gate (`checks.a` with `command:` + `proof: command`) verifies and submits lock-free.
    let worker_a = claimed_cursors
        .iter()
        .find(|(c, _)| c == "checks.a")
        .map(|(_, w)| w.clone())
        .unwrap();
    let worker_b = claimed_cursors
        .iter()
        .find(|(c, _)| c == "checks.b")
        .map(|(_, w)| w.clone())
        .unwrap();
    engine
        .execute(StateCommand::Verify(VerifyReq {
            run: Some(run_id.clone()),
            node: "checks.a".to_owned(),
            worker_id: Some(WorkerId::new(&worker_a).unwrap()),
            test_target: None,
            claim_revision: None,
            worktree: None,
        }))
        .expect("non-pure save: none verify must succeed while repo.lock is held");

    let submit_branch = |cursor: &'static str, worker: String| {
        engine.execute(StateCommand::Submit(Box::new(SubmitReq {
            run: Some(run_id.clone()),
            node: cursor.to_owned(),
            action: SubmitAction::Pass,
            worker_id: WorkerId::new(worker).unwrap(),
            claim_revision: None,
            test_target: None,
            rejection_findings: None,
            custom_evidence: None,
            verified_invariants: Vec::new(),
            summary: Some("passed lock-free".to_owned()),
            allow_main: false,
            worktree: None,
        })))
    };
    std::thread::scope(|s| {
        let sa = s.spawn(|| submit_branch("checks.a", worker_a));
        let sb = s.spawn(|| submit_branch("checks.b", worker_b));
        sa.join()
            .unwrap()
            .expect("concurrent save: none submit a must succeed under CAS retry");
        sb.join()
            .unwrap()
            .expect("concurrent save: none submit b must succeed under CAS retry");
    });
    drop(_external_repo_lock);

    // Mixed-task (`save: none` -> `save: commit`) and scoped `save: none` under `Worktree + Managed`:
    // `claim`, `verify`, and `submit` on the `save: none` gate must all succeed under a held `repo.lock`
    // without creating a worktree or computing `TreeOid` snapshots.
    let mixed_wf = r#"version: 2
inherit: none
git: { isolation: worktree, worktrees: managed }
agents:
  worker:
    mode: subagent
commands:
  ok_cmd:
    command: "true"
gates:
  - id: tasks
    swarm:
      over: input.items
      gates:
        - id: check
          agent: worker
          command: ok_cmd
          proof: command
          save: none
          scope: ["README.md"]
        - id: commit_step
          agent: worker
          need: [check]
          proof: none
          save: commit
          scope: ["README.md"]
"#;
    fs::write(
        primary.join(".acdd/workflows/mixed_lockfree.yaml"),
        mixed_wf,
    )
    .unwrap();
    super::support::git_cmd(&primary, &["add", "."]);
    super::support::git_cmd(&primary, &["commit", "-m", "mixed lockfree wf"]);

    let mixed_run = match engine
        .execute(StateCommand::Start(StartReq {
            workflow: Some(".acdd/workflows/mixed_lockfree.yaml".to_owned()),
            goal: Some("mixed lockfree".to_owned()),
            inputs: Some(serde_json::json!({ "items": [{ "id": "m1" }] })),
            ..Default::default()
        }))
        .unwrap()
    {
        StateCommandOutput::Start(s) => s.run.run_id.to_string(),
        other => panic!("unexpected start output: {other:?}"),
    };

    let _mixed_repo_lock = acquire_exclusive(&primary.join(".git/acdd/repo.lock")).unwrap();
    let StateCommandOutput::Claim(mixed_claim) = engine
        .execute(StateCommand::Claim(ClaimReq {
            run: Some(mixed_run.clone()),
            node: Some("m1.check".to_owned()),
            worker_id: WorkerId::new("w-mixed").unwrap(),
            session_fingerprint: None,
            force: false,
            steal_remote: false,
            worktree: None,
            detail: Detail::Compact,
        }))
        .expect("scoped/mixed save:none claim must succeed under held repo.lock")
    else {
        panic!("expected Claim");
    };
    assert!(
        !primary
            .join(".worktrees")
            .join(format!("{mixed_run}-m1"))
            .exists(),
        "save:none claim in mixed task must not create managed task worktree: {:?}",
        mixed_claim.worktree
    );
    engine
        .execute(StateCommand::Verify(VerifyReq {
            run: Some(mixed_run.clone()),
            node: "m1.check".to_owned(),
            worker_id: Some(WorkerId::new("w-mixed").unwrap()),
            claim_revision: None,
            test_target: None,
            worktree: None,
        }))
        .expect("scoped/mixed save:none verify must succeed under held repo.lock");
    engine
        .execute(StateCommand::Submit(Box::new(SubmitReq {
            run: Some(mixed_run),
            node: "m1.check".to_owned(),
            action: SubmitAction::Pass,
            worker_id: WorkerId::new("w-mixed").unwrap(),
            claim_revision: None,
            test_target: None,
            rejection_findings: None,
            custom_evidence: None,
            verified_invariants: Vec::new(),
            summary: Some("mixed save:none passed".to_owned()),
            allow_main: false,
            worktree: None,
        })))
        .expect("scoped/mixed save:none submit must succeed under held repo.lock");
}

#[test]
fn parallel_save_non_none_overlapping_scope_conflicts_while_disjoint_succeeds() {
    use acdd_core::contracts::ids::WorkerId;
    use acdd_core::ports::CompositeDomainProvider;
    use acdd_core::response::Detail;
    use acdd_state::harness::RunHarness;
    use acdd_state::usecases::dto::{ClaimReq, StartReq, StateCommand, StateCommandOutput};

    let make_wf = |scope_a: &str, scope_b: &str| {
        format!(
            r#"version: 2
inherit: none
agents:
  worker:
    mode: subagent
gates:
  - id: edits
    mode: parallel
    max_concurrency: 2
    gates:
      - id: a
        agent: worker
        proof: none
        save: commit
        scope: ["{scope_a}"]
      - id: b
        agent: worker
        proof: none
        save: commit
        scope: ["{scope_b}"]
"#
        )
    };

    let setup_git_harness = |wf_content: &str| {
        let h = RunHarness::on_disk(vec![]).unwrap();
        let root = h.workspace_root().unwrap().to_path_buf();
        super::support::init_git_repo_on_branch(&root, "main");
        fs::create_dir_all(root.join(".acdd/workflows")).unwrap();
        fs::write(root.join(".acdd/workflows/scope.yaml"), wf_content).unwrap();
        super::support::git_cmd(&root, &["add", "."]);
        super::support::git_cmd(&root, &["commit", "-m", "seed"]);
        let cfg = super::support::base_engine_config(&root);
        (h, cfg)
    };
    let provider = CompositeDomainProvider::default();

    let claim_req = |run_id: &str, node: &str, worker: &str| {
        StateCommand::Claim(ClaimReq {
            run: Some(run_id.to_owned()),
            node: Some(node.to_owned()),
            worker_id: WorkerId::new(worker).unwrap(),
            session_fingerprint: None,
            force: false,
            steal_remote: false,
            worktree: None,
            detail: Detail::Compact,
        })
    };

    // 1. Overlapping scopes without worktree isolation -> TASK_SCOPE_CONFLICT.
    let (h_overlap, cfg_overlap) = setup_git_harness(&make_wf("src/**", "src/api/**"));
    let run_overlap = match h_overlap
        .execute(
            &cfg_overlap,
            &provider,
            StateCommand::Start(StartReq {
                workflow: Some(".acdd/workflows/scope.yaml".to_owned()),
                goal: Some("overlap".to_owned()),
                in_place: true,
                ..Default::default()
            }),
        )
        .unwrap()
    {
        StateCommandOutput::Start(s) => s.run.run_id.to_string(),
        other => panic!("unexpected start output: {other:?}"),
    };
    h_overlap
        .execute(
            &cfg_overlap,
            &provider,
            claim_req(&run_overlap, "edits.a", "w-a"),
        )
        .unwrap();
    let err = h_overlap
        .execute(
            &cfg_overlap,
            &provider,
            claim_req(&run_overlap, "edits.b", "w-b"),
        )
        .unwrap_err();
    assert_eq!(err.code, ErrorCode::TaskScopeConflict);

    // 2. Disjoint scopes -> both parallel claims succeed.
    let (h_disjoint, cfg_disjoint) = setup_git_harness(&make_wf("src/a/**", "src/b/**"));
    let run_disjoint = match h_disjoint
        .execute(
            &cfg_disjoint,
            &provider,
            StateCommand::Start(StartReq {
                workflow: Some(".acdd/workflows/scope.yaml".to_owned()),
                goal: Some("disjoint".to_owned()),
                in_place: true,
                ..Default::default()
            }),
        )
        .unwrap()
    {
        StateCommandOutput::Start(s) => s.run.run_id.to_string(),
        other => panic!("unexpected start output: {other:?}"),
    };
    for (cursor, worker) in [("edits.a", "w-a"), ("edits.b", "w-b")] {
        h_disjoint
            .execute(
                &cfg_disjoint,
                &provider,
                claim_req(&run_disjoint, cursor, worker),
            )
            .expect("disjoint save: commit parallel claims should succeed");
    }
    let sub_a = match h_disjoint
        .execute(
            &cfg_disjoint,
            &provider,
            swarm_pass_cmd(&run_disjoint, "edits.a", "w-a"),
        )
        .expect("edits.a save: commit submit must succeed")
    {
        StateCommandOutput::Submit(s) => s,
        other => panic!("unexpected submit: {other:?}"),
    };
    assert_eq!(
        sub_a.run_status,
        acdd_state::types::RunStatus::Active,
        "child save: commit branch must not complete run while edits.b is in-flight"
    );
    let sub_b = match h_disjoint
        .execute(
            &cfg_disjoint,
            &provider,
            swarm_pass_cmd(&run_disjoint, "edits.b", "w-b"),
        )
        .expect("edits.b save: commit submit must succeed")
    {
        StateCommandOutput::Submit(s) => s,
        other => panic!("unexpected submit: {other:?}"),
    };
    assert_eq!(
        sub_b.run_status,
        acdd_state::types::RunStatus::Completed,
        "completing final branch of terminal container must complete run"
    );

    // 3. Overlapping scopes in distinct worktrees bypass TASK_SCOPE_CONFLICT.
    let (h_wt, cfg_wt) = setup_git_harness(&make_wf("src/**", "src/api/**"));
    let wt_b = h_wt.workspace_root().unwrap().join(".worktrees/wt-b");
    super::support::git_cmd(
        h_wt.workspace_root().unwrap(),
        &[
            "worktree",
            "add",
            "-b",
            "parallel/wt-b",
            wt_b.to_str().unwrap(),
        ],
    );
    let run_wt = match h_wt
        .execute(
            &cfg_wt,
            &provider,
            StateCommand::Start(StartReq {
                workflow: Some(".acdd/workflows/scope.yaml".to_owned()),
                goal: Some("distinct worktrees".to_owned()),
                in_place: false,
                ..Default::default()
            }),
        )
        .unwrap()
    {
        StateCommandOutput::Start(s) => s.run.run_id.to_string(),
        other => panic!("unexpected start output: {other:?}"),
    };
    h_wt.execute(&cfg_wt, &provider, claim_req(&run_wt, "edits.a", "w-a"))
        .unwrap();
    h_wt.execute(
        &cfg_wt,
        &provider,
        StateCommand::Claim(ClaimReq {
            run: Some(run_wt),
            node: Some("edits.b".to_owned()),
            worker_id: WorkerId::new("w-b").unwrap(),
            session_fingerprint: None,
            force: false,
            steal_remote: false,
            worktree: Some(wt_b),
            detail: Detail::Compact,
        }),
    )
    .expect("distinct worktree must bypass TASK_SCOPE_CONFLICT");
}

#[test]
fn agent_reuse_policy_and_usage_input_tokens_matrix() {
    use acdd_spec::InvariantsState;
    use acdd_state::runner::waves::{
        evaluate_node_agent_reuse, parse_usage_input_tokens, SessionAction,
    };
    use acdd_state::types::{GateNodeRecord, IsolationMode, NodeKind, NodeStatus};
    use acdd_state::workflow::AgentDef;
    use std::collections::BTreeMap;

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
            node_id: "root:work".to_owned(),
            parent_id: None,
            kind: NodeKind::Gate,
            task_ref: None,
            gate_id: "work".to_owned(),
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
            last_session_id: prior.map(str::to_owned),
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
            assert_eq!(decision.session_id.as_deref(), prior, "{label}");
            assert_eq!(decision.next_reuse_count, reuse_count + 1, "{label}");
        }
    }
}

#[test]
fn run_command_persists_token_telemetry_and_rotates_sessions_with_claim_resp() {
    use super::support::{base_engine_config, git_cmd, init_git_repo_on_branch};
    use crate::common::Workspace;
    use acdd_state::runner::waves::SessionAction;
    use acdd_state::store::traits::StateReader;
    use acdd_state::types::RunStatus;
    use acdd_state::usecases::dto::{ClaimReq, RunReq, StartReq, StateCommand, StateCommandOutput};
    use acdd_state::usecases::StateEngine;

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
        let providers = build_domain_providers(ws.root(), &adapter, None, Vec::new()).unwrap();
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
            .find(|n| n.node_id == "root:build")
            .unwrap();
        assert_eq!(
            build_node.last_session_id.as_deref(),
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
        let providers = build_domain_providers(ws.root(), &adapter, None, Vec::new()).unwrap();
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
        // `Run` executes `build` (persisting token telemetry) then `review` rejects `build` back to
        // `Ready` and exits non-zero to pause before `build` attempt 2.
        #[expect(
            clippy::let_underscore_must_use,
            reason = "the run pauses after the review rejection; the reclaim below asserts the persisted state"
        )]
        let _ = engine.execute(StateCommand::Run(RunReq {
            run: Some(run_id_str.clone()),
            ..RunReq::default()
        }));

        let StateCommandOutput::Claim(reclaim) = engine
            .execute(StateCommand::Claim(ClaimReq {
                run: Some(run_id_str),
                node: Some("build".to_owned()),
                worker_id: acdd_core::contracts::ids::WorkerId::new("b-2").unwrap(),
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

fn swarm_claim_cmd(
    run: &str,
    cursor: Option<&str>,
    worker: &str,
) -> acdd_state::usecases::dto::StateCommand {
    acdd_state::usecases::dto::StateCommand::Claim(acdd_state::usecases::dto::ClaimReq {
        run: Some(run.to_owned()),
        node: cursor.map(str::to_owned),
        worker_id: acdd_core::contracts::ids::WorkerId::new(worker).unwrap(),
        force: false,
        worktree: None,
        session_fingerprint: None,
        detail: acdd_core::response::Detail::Compact,
        steal_remote: false,
    })
}

fn swarm_pass_cmd(
    run: &str,
    cursor: &str,
    worker: &str,
) -> acdd_state::usecases::dto::StateCommand {
    acdd_state::usecases::dto::StateCommand::Submit(Box::new(
        acdd_state::usecases::dto::SubmitReq {
            run: Some(run.to_owned()),
            node: cursor.to_owned(),
            action: acdd_state::types::SubmitAction::Pass,
            worker_id: acdd_core::contracts::ids::WorkerId::new(worker).unwrap(),
            claim_revision: None,
            test_target: None,
            rejection_findings: None,
            custom_evidence: None,
            verified_invariants: Vec::new(),
            summary: None,
            allow_main: false,
            worktree: None,
        },
    ))
}

fn swarm_reject_cmd(
    run: &str,
    cursor: &str,
    worker: &str,
) -> acdd_state::usecases::dto::StateCommand {
    acdd_state::usecases::dto::StateCommand::Submit(Box::new(
        acdd_state::usecases::dto::SubmitReq {
            run: Some(run.to_owned()),
            node: cursor.to_owned(),
            action: acdd_state::types::SubmitAction::Reject,
            worker_id: acdd_core::contracts::ids::WorkerId::new(worker).unwrap(),
            claim_revision: None,
            test_target: None,
            rejection_findings: Some(acdd_state::types::RejectionFindings {
                kind: acdd_state::types::RejectionKind::defect(),
                summary: format!("reject {cursor}"),
                blackboard_message_id: None,
                items: vec![acdd_state::types::FindingItem {
                    severity: acdd_state::types::FindingSeverity::High,
                    path: Some("src/lib.rs".to_owned()),
                    message: "m".to_owned(),
                    remediation: "f".to_owned(),
                }],
            }),
            custom_evidence: None,
            verified_invariants: Vec::new(),
            summary: None,
            allow_main: false,
            worktree: None,
        },
    ))
}

fn start_in_mem_run(
    harness: &acdd_state::harness::RunHarness,
    cfg: &acdd_state::usecases::StateEngineConfig,
    provider: &acdd_core::ports::CompositeDomainProvider,
    workflow: &str,
    goal: &str,
) -> RunId {
    match harness
        .execute(
            cfg,
            provider,
            acdd_state::usecases::dto::StateCommand::Start(acdd_state::usecases::dto::StartReq {
                goal: Some(goal.to_owned()),
                workflow: Some(workflow.to_owned()),
                in_place: true,
                ..Default::default()
            }),
        )
        .unwrap()
    {
        acdd_state::usecases::dto::StateCommandOutput::Start(s) => s.run.run_id,
        other => panic!("unexpected start: {other:?}"),
    }
}

fn complete_sub_container(
    harness: &acdd_state::harness::RunHarness,
    cfg: &acdd_state::usecases::StateEngineConfig,
    provider: &acdd_core::ports::CompositeDomainProvider,
    run_str: &str,
    suffix: &str,
) {
    let wx = format!("wx{suffix}");
    let wy = format!("wy{suffix}");
    harness
        .execute(
            cfg,
            provider,
            swarm_claim_cmd(run_str, Some("checks.sub.x"), &wx),
        )
        .unwrap();
    harness
        .execute(cfg, provider, swarm_pass_cmd(run_str, "checks.sub.x", &wx))
        .unwrap();
    harness
        .execute(
            cfg,
            provider,
            swarm_claim_cmd(run_str, Some("checks.sub.y"), &wy),
        )
        .unwrap();
    harness
        .execute(cfg, provider, swarm_pass_cmd(run_str, "checks.sub.y", &wy))
        .unwrap();
}

#[test]
fn nested_container_barrier_reset_and_multilevel_completion() {
    use acdd_core::ports::CompositeDomainProvider;
    use acdd_state::harness::RunHarness;
    use acdd_state::types::NodeStatus;

    let wf = r#"version: 2
inherit: none
agents:
  worker:
    mode: subagent
gates:
  - id: checks
    mode: parallel
    max_concurrency: 3
    max_attempts: 4
    pass: done
    gates:
      - id: sub
        mode: parallel
        max_concurrency: 1
        gates:
          - id: x
            agent: worker
            proof: none
            save: none
          - id: y
            agent: worker
            proof: none
            save: none
      - id: a
        agent: worker
        proof: none
        save: none
      - id: b
        agent: worker
        proof: none
        save: none
  - id: done
    need: [checks]
    proof: none
    save: none
"#;

    let tmp = ScopedTempDir::create("acdd-swarm-nested-inmem").expect("tempdir");
    let root = tmp.path().to_path_buf();
    fs::create_dir_all(root.join(".acdd/workflows")).unwrap();
    fs::write(root.join(".acdd/workflows/nested.yaml"), wf).unwrap();

    let harness = RunHarness::in_memory().unwrap();
    let cfg = super::support::base_engine_config(&root);
    let provider = CompositeDomainProvider::default();

    let run_id = start_in_mem_run(
        &harness,
        &cfg,
        &provider,
        ".acdd/workflows/nested.yaml",
        "nested container barrier",
    );
    let run_str = run_id.to_string();

    // Complete `checks.sub` (`x` then `y`) so `checks.sub` is Completed before `checks.a`/`checks.b` fail.
    harness
        .execute(
            &cfg,
            &provider,
            swarm_claim_cmd(&run_str, Some("checks.sub.x"), "wx"),
        )
        .unwrap();
    harness
        .execute(
            &cfg,
            &provider,
            swarm_pass_cmd(&run_str, "checks.sub.x", "wx"),
        )
        .unwrap();
    harness
        .execute(
            &cfg,
            &provider,
            swarm_claim_cmd(&run_str, Some("checks.sub.y"), "wy"),
        )
        .unwrap();
    harness
        .execute(
            &cfg,
            &provider,
            swarm_pass_cmd(&run_str, "checks.sub.y", "wy"),
        )
        .unwrap();

    // Fail `checks.a` and `checks.b` -> `checks` barrier fires (`target_fail_id: None`), resetting
    // `checks.sub` (`Ready`, single patch!) and recursively resetting `checks.sub.x` (`Ready`) and
    // `checks.sub.y` (`Pending`).
    harness
        .execute(
            &cfg,
            &provider,
            swarm_claim_cmd(&run_str, Some("checks.a"), "wa"),
        )
        .unwrap();
    harness
        .execute(
            &cfg,
            &provider,
            swarm_claim_cmd(&run_str, Some("checks.b"), "wb"),
        )
        .unwrap();
    harness
        .execute(
            &cfg,
            &provider,
            swarm_reject_cmd(&run_str, "checks.a", "wa"),
        )
        .unwrap();
    harness
        .execute(
            &cfg,
            &provider,
            swarm_reject_cmd(&run_str, "checks.b", "wb"),
        )
        .unwrap();

    let snap = harness.reader().load_run_graph(&run_id).unwrap().unwrap();
    assert_eq!(
        snap.nodes
            .iter()
            .find(|n| n.node_id == "root:checks.sub")
            .unwrap()
            .status,
        NodeStatus::Ready
    );
    assert_eq!(
        snap.nodes
            .iter()
            .find(|n| n.node_id == "root:checks.sub.x")
            .unwrap()
            .status,
        NodeStatus::Ready
    );
    assert_eq!(
        snap.nodes
            .iter()
            .find(|n| n.node_id == "root:checks.sub.y")
            .unwrap()
            .status,
        NodeStatus::Pending
    );

    // Round 2: pass `checks.a`, `checks.b`, `checks.sub.x`, then `checks.sub.y` (last leaf in nested
    // container, with `checks.sub.pass == None` and `checks.pass == Some("done")`) -> multi-level
    // completion must complete both `checks.sub` and `checks` and unblock `done`.
    harness
        .execute(
            &cfg,
            &provider,
            swarm_claim_cmd(&run_str, Some("checks.a"), "wa2"),
        )
        .unwrap();
    harness
        .execute(&cfg, &provider, swarm_pass_cmd(&run_str, "checks.a", "wa2"))
        .unwrap();
    harness
        .execute(
            &cfg,
            &provider,
            swarm_claim_cmd(&run_str, Some("checks.b"), "wb2"),
        )
        .unwrap();
    harness
        .execute(&cfg, &provider, swarm_pass_cmd(&run_str, "checks.b", "wb2"))
        .unwrap();
    complete_sub_container(&harness, &cfg, &provider, &run_str, "2");

    let snap_done = harness.reader().load_run_graph(&run_id).unwrap().unwrap();
    assert_eq!(
        snap_done
            .nodes
            .iter()
            .find(|n| n.node_id == "root:checks.sub")
            .unwrap()
            .status,
        NodeStatus::Completed
    );
    assert_eq!(
        snap_done
            .nodes
            .iter()
            .find(|n| n.node_id == "root:checks")
            .unwrap()
            .status,
        NodeStatus::Completed
    );
    assert_eq!(
        snap_done
            .nodes
            .iter()
            .find(|n| n.node_id == "root:done")
            .unwrap()
            .status,
        NodeStatus::Ready
    );
}

#[test]
fn save_none_task_gate_closes_container_respects_repo_lock_when_snapshot_refs_exist() {
    use super::support::{base_engine_config, git_cmd, init_git_repo_on_branch};
    use crate::common::Workspace;
    use acdd_core::contracts::ids::WorkerId;
    use acdd_core::platform::lock::acquire_exclusive;
    use acdd_core::response::Detail;
    use acdd_state::types::SubmitAction;
    use acdd_state::usecases::dto::{
        ClaimReq, StartReq, StateCommand, StateCommandOutput, SubmitReq,
    };
    use acdd_state::usecases::StateEngine;

    let run_case = |build_save: &str, expect_lock_conflict: bool| {
        let ws = Workspace::new();
        init_git_repo_on_branch(ws.root(), "dev");
        ws.write(".gitignore", ".acdd/\n");
        ws.write(
            "docs/milestones/AC-CLOSE.md",
            "---\nid: AC-CLOSE\ntitle: Close Lock\nstatus: planned\n---\n# Close\n\n### task: t1\n```yaml\ntask_ref: t1\ntarget: close lock\nscope: [src/lib.rs]\n```\n",
        );
        ws.write(
            ".acdd/workflows/close-lock.yaml",
            &format!(
                r#"version: 2
inherit: none
git: {{ isolation: in_place, worktrees: manual }}
agents:
  worker:
    mode: subagent
gates:
  - id: tasks
    swarm:
      over: spec.tasks
      gates:
        - id: build
          agent: worker
          proof: none
          save: {build_save}
          pass: deliver
        - id: deliver
          agent: worker
          need: [build]
          proof: none
          save: none
  - id: finish
    need: [tasks.deliver]
    proof: none
    save: none
"#
            ),
        );
        git_cmd(ws.root(), &["add", "."]);
        git_cmd(ws.root(), &["commit", "-m", "seed close lock"]);

        let adapter = load_adapter(ws.root(), None).unwrap();
        let providers = build_domain_providers(ws.root(), &adapter, None, Vec::new()).unwrap();
        let engine = StateEngine::open(base_engine_config(ws.root()), providers).unwrap();
        let StateCommandOutput::Start(start) = engine
            .execute(StateCommand::Start(StartReq {
                spec_path: Some("docs/milestones/AC-CLOSE.md".to_owned()),
                workflow: Some(".acdd/workflows/close-lock.yaml".to_owned()),
                in_place: true,
                ..StartReq::default()
            }))
            .unwrap()
        else {
            panic!("expected StartResp");
        };
        let run_str = start.run.run_id.to_string();

        let claim = |cursor: &str, worker: &str| {
            StateCommand::Claim(ClaimReq {
                run: Some(run_str.clone()),
                node: Some(cursor.to_owned()),
                worker_id: WorkerId::new(worker).unwrap(),
                force: false,
                worktree: None,
                session_fingerprint: None,
                detail: Detail::Compact,
                steal_remote: false,
            })
        };
        let pass = |cursor: &str, worker: &str| {
            StateCommand::Submit(Box::new(SubmitReq {
                run: Some(run_str.clone()),
                node: cursor.to_owned(),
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
            }))
        };

        engine.execute(claim("t1.build", "w1")).unwrap();
        engine.execute(pass("t1.build", "w1")).unwrap();
        engine.execute(claim("t1.deliver", "w2")).unwrap();

        let lock = acquire_exclusive(&ws.root().join(".git/acdd/repo.lock")).unwrap();
        let res = engine.execute(pass("t1.deliver", "w2"));
        res.expect("closing save: none gate must stay lock-free even when snapshot refs exist");
        drop(lock);
        if expect_lock_conflict {
            // Snapshot ref cleanup happens at the mutating (`save != none`) boundary.
            engine.execute(claim("finish", "w3")).unwrap();
            engine.execute(pass("finish", "w3")).unwrap();
        }
    };

    run_case("none", false);
    run_case("snapshot", false);
}

#[test]
fn nested_container_inflight_wait_window_promotion_barrier_and_escalation() {
    use acdd_core::ports::CompositeDomainProvider;
    use acdd_state::harness::RunHarness;
    use acdd_state::machine::compute_schedule;
    use acdd_state::types::{ClaimOutcome, NodeStatus, ValidatedObservations};
    use acdd_state::usecases::dto::StateCommandOutput;

    let wf = r#"version: 2
inherit: none
agents:
  worker:
    mode: subagent
gates:
  - id: checks
    mode: parallel
    max_concurrency: 2
    max_attempts: 2
    pass: done
    gates:
      - id: sub
        mode: parallel
        max_concurrency: 1
        gates:
          - id: x
            agent: worker
            proof: none
            save: none
          - id: y
            agent: worker
            proof: none
            save: none
      - id: a
        agent: worker
        proof: none
        save: none
        max_attempts: 2
      - id: b
        agent: worker
        proof: none
        save: none
  - id: done
    need: [checks]
    proof: none
    save: none
"#;

    let tmp = ScopedTempDir::create("acdd-swarm-nested-edge").expect("tempdir");
    let root = tmp.path().to_path_buf();
    fs::create_dir_all(root.join(".acdd/workflows")).unwrap();
    fs::write(root.join(".acdd/workflows/nested-edge.yaml"), wf).unwrap();

    let harness = RunHarness::in_memory().unwrap();
    let cfg = super::support::base_engine_config(&root);
    let provider = CompositeDomainProvider::default();

    let run_id = start_in_mem_run(
        &harness,
        &cfg,
        &provider,
        ".acdd/workflows/nested-edge.yaml",
        "nested container edges",
    );
    let run_str = run_id.to_string();

    // Round 1: `checks.sub.x` is InProgress while `checks.a` is Ready -> `compute_schedule` in
    // `InPlace` mode MUST still surface `checks.a`, and `ClaimReq { node: None }` must admit it.
    harness
        .execute(
            &cfg,
            &provider,
            swarm_claim_cmd(&run_str, Some("checks.sub.x"), "wx"),
        )
        .unwrap();
    let snap_mid = harness.reader().load_run_graph(&run_id).unwrap().unwrap();
    let sched_mid = compute_schedule(&snap_mid, &ValidatedObservations::default()).unwrap();
    assert!(
        sched_mid.ready_root_nodes.iter().any(|id| id == "root:checks.a"),
        "InPlace parallel sibling checks.a must remain ready while checks.sub.x is InProgress: {:?}",
        sched_mid.ready_root_nodes
    );
    let auto_claimed = match harness
        .execute(&cfg, &provider, swarm_claim_cmd(&run_str, None, "wa"))
        .unwrap()
    {
        StateCommandOutput::Claim(c) => c,
        other => panic!("unexpected claim: {other:?}"),
    };
    assert_eq!(auto_claimed.node_cursor.to_string(), "checks.a");

    // Rejecting `checks.a` while `checks.sub.x` is InProgress MUST park `checks.a` (`barrier_pending: true`).
    harness
        .execute(
            &cfg,
            &provider,
            swarm_reject_cmd(&run_str, "checks.a", "wa"),
        )
        .unwrap();

    let snap_parked = harness.reader().load_run_graph(&run_id).unwrap().unwrap();
    assert_eq!(
        snap_parked
            .nodes
            .iter()
            .find(|n| n.node_id == "root:checks.sub.x")
            .unwrap()
            .status,
        NodeStatus::InProgress
    );
    assert_eq!(
        snap_parked
            .nodes
            .iter()
            .find(|n| n.node_id == "root:checks.a")
            .unwrap()
            .status,
        NodeStatus::Pending
    );

    // Trailing nested `Container` (`checks.sub`) finishes after `checks.a` rejected -> fires
    // barrier reset on `checks`, resetting `checks.sub`, `checks.sub.x`, and `checks.a` to Ready.
    harness
        .execute(
            &cfg,
            &provider,
            swarm_pass_cmd(&run_str, "checks.sub.x", "wx"),
        )
        .unwrap();
    harness
        .execute(
            &cfg,
            &provider,
            swarm_claim_cmd(&run_str, Some("checks.sub.y"), "wy"),
        )
        .unwrap();
    harness
        .execute(
            &cfg,
            &provider,
            swarm_pass_cmd(&run_str, "checks.sub.y", "wy"),
        )
        .unwrap();

    let snap_r2 = harness.reader().load_run_graph(&run_id).unwrap().unwrap();
    assert_eq!(
        snap_r2
            .nodes
            .iter()
            .find(|n| n.node_id == "root:checks")
            .unwrap()
            .cycle_count,
        1
    );
    assert_eq!(
        snap_r2
            .nodes
            .iter()
            .find(|n| n.node_id == "root:checks.sub")
            .unwrap()
            .status,
        NodeStatus::Ready
    );
    assert_eq!(
        snap_r2
            .nodes
            .iter()
            .find(|n| n.node_id == "root:checks.sub.x")
            .unwrap()
            .status,
        NodeStatus::Ready
    );
    assert_eq!(
        snap_r2
            .nodes
            .iter()
            .find(|n| n.node_id == "root:checks.a")
            .unwrap()
            .status,
        NodeStatus::Ready
    );
    assert_eq!(
        snap_r2
            .nodes
            .iter()
            .find(|n| n.node_id == "root:checks.b")
            .unwrap()
            .status,
        NodeStatus::Pending
    );

    // Round 2: `checks.a` is InProgress while `checks.sub` completes -> `promote_parallel_window`
    // must promote `checks.b` from Pending to Ready!
    harness
        .execute(
            &cfg,
            &provider,
            swarm_claim_cmd(&run_str, Some("checks.a"), "wa2"),
        )
        .unwrap();
    complete_sub_container(&harness, &cfg, &provider, &run_str, "2");

    let snap_promoted = harness.reader().load_run_graph(&run_id).unwrap().unwrap();
    assert_eq!(
        snap_promoted
            .nodes
            .iter()
            .find(|n| n.node_id == "root:checks.sub")
            .unwrap()
            .status,
        NodeStatus::Completed
    );
    assert_eq!(
        snap_promoted
            .nodes
            .iter()
            .find(|n| n.node_id == "root:checks.b")
            .unwrap()
            .status,
        NodeStatus::Ready
    );

    // Finish Round 2 with `checks.a` rejecting (cycle 2 == max_attempts -> Escalated) while
    // `checks.b` passes.
    harness
        .execute(
            &cfg,
            &provider,
            swarm_claim_cmd(&run_str, Some("checks.b"), "wb2"),
        )
        .unwrap();
    harness
        .execute(
            &cfg,
            &provider,
            swarm_reject_cmd(&run_str, "checks.a", "wa2"),
        )
        .unwrap();
    harness
        .execute(&cfg, &provider, swarm_pass_cmd(&run_str, "checks.b", "wb2"))
        .unwrap();

    // Run 2: Verify escalation when `checks.sub` completes last after `checks.a` parked on its
    // exhausted attempt (`checks.sub` stays `Completed`, `checks.b` `Cancelled`, active claim on
    // `checks.b` closed with `ClaimOutcome::Cancelled`? Or `checks.a` escalates while `checks.sub.x`
    // is `InProgress`? Let's test `checks.a` rejecting on attempt 2, parking while `checks.sub.x`
    // is `InProgress`, then `checks.sub` finishes last -> `checks` escalates and keeps `checks.sub`
    // `Completed` while `checks.b` is `Cancelled`!).
    let harness2 = RunHarness::in_memory().unwrap();
    let run2_id = start_in_mem_run(
        &harness2,
        &cfg,
        &provider,
        ".acdd/workflows/nested-edge.yaml",
        "nested container escalation",
    );
    let run2_str = run2_id.to_string();

    // Round 1 of run2: `checks.a` rejects (attempt 1), `checks.sub` completes -> resets to Round 2.
    harness2
        .execute(
            &cfg,
            &provider,
            swarm_claim_cmd(&run2_str, Some("checks.sub.x"), "wx"),
        )
        .unwrap();
    harness2
        .execute(
            &cfg,
            &provider,
            swarm_claim_cmd(&run2_str, Some("checks.a"), "wa"),
        )
        .unwrap();
    harness2
        .execute(
            &cfg,
            &provider,
            swarm_reject_cmd(&run2_str, "checks.a", "wa"),
        )
        .unwrap();
    harness2
        .execute(
            &cfg,
            &provider,
            swarm_pass_cmd(&run2_str, "checks.sub.x", "wx"),
        )
        .unwrap();
    harness2
        .execute(
            &cfg,
            &provider,
            swarm_claim_cmd(&run2_str, Some("checks.sub.y"), "wy"),
        )
        .unwrap();
    harness2
        .execute(
            &cfg,
            &provider,
            swarm_pass_cmd(&run2_str, "checks.sub.y", "wy"),
        )
        .unwrap();

    // Round 2 of run2: `checks.a` rejects (`attempt 2 >= max_attempts: 2` -> parked for escalation)
    // while `checks.sub.x` is `InProgress`; then `checks.sub` finishes last -> `checks` escalates,
    // keeping `checks.sub` + `checks.sub.x` + `checks.sub.y` `Completed` and cancelling `checks.b`!
    harness2
        .execute(
            &cfg,
            &provider,
            swarm_claim_cmd(&run2_str, Some("checks.sub.x"), "wx2"),
        )
        .unwrap();
    harness2
        .execute(
            &cfg,
            &provider,
            swarm_claim_cmd(&run2_str, Some("checks.a"), "wa2"),
        )
        .unwrap();
    harness2
        .execute(
            &cfg,
            &provider,
            swarm_reject_cmd(&run2_str, "checks.a", "wa2"),
        )
        .unwrap();
    harness2
        .execute(
            &cfg,
            &provider,
            swarm_pass_cmd(&run2_str, "checks.sub.x", "wx2"),
        )
        .unwrap();
    harness2
        .execute(
            &cfg,
            &provider,
            swarm_claim_cmd(&run2_str, Some("checks.sub.y"), "wy2"),
        )
        .unwrap();
    harness2
        .execute(
            &cfg,
            &provider,
            swarm_pass_cmd(&run2_str, "checks.sub.y", "wy2"),
        )
        .unwrap();

    let snap_esc = harness2.reader().load_run_graph(&run2_id).unwrap().unwrap();
    assert_eq!(
        snap_esc
            .nodes
            .iter()
            .find(|n| n.node_id == "root:checks")
            .unwrap()
            .status,
        NodeStatus::Escalated
    );
    assert_eq!(
        snap_esc
            .nodes
            .iter()
            .find(|n| n.node_id == "root:checks.sub")
            .unwrap()
            .status,
        NodeStatus::Completed
    );
    assert_eq!(
        snap_esc
            .nodes
            .iter()
            .find(|n| n.node_id == "root:checks.b")
            .unwrap()
            .status,
        NodeStatus::Cancelled
    );
    let sched = compute_schedule(&snap_esc, &ValidatedObservations::default()).unwrap();
    assert!(
        sched.ready_root_nodes.is_empty(),
        "escalated container must leave zero ready_root_nodes: {:?}",
        sched.ready_root_nodes
    );

    // Run 3: Verify `escalated` parallel barrier settles nested `Container` grandchildren to
    // `Cancelled` AND closes active `InProgress` claims with `ClaimOutcome::Cancelled`.
    let harness3 = RunHarness::in_memory().unwrap();
    let run3_id = start_in_mem_run(
        &harness3,
        &cfg,
        &provider,
        ".acdd/workflows/nested-edge.yaml",
        "nested escalation claim cancel",
    );
    let run3_str = run3_id.to_string();
    harness3
        .execute(
            &cfg,
            &provider,
            swarm_claim_cmd(&run3_str, Some("checks.a"), "wa"),
        )
        .unwrap();
    harness3
        .execute(
            &cfg,
            &provider,
            swarm_reject_cmd(&run3_str, "checks.a", "wa"),
        )
        .unwrap();
    // `checks.a` rejected immediately (no other in-flight) -> cycle 1. Now Round 2: claim `checks.sub.x`
    // (InProgress) and `checks.a`, reject `checks.a` (parks with attempt 2 >= 2), then claim and pass
    // `checks.sub`? No, if `checks.a` rejects last when `checks.b` is InProgress and `checks.sub` is Ready:
    // Actually, in Round 2, `checks.sub.x` is InProgress, `checks.a` rejects -> parks. Wait: if `checks.b`
    // is NOT Ready, `checks.sub` must finish. What if `max_concurrency: 3`? With `max_concurrency: 3`,
    // `checks.sub.x` is `InProgress`, `checks.a` rejects (parks), `checks.b` rejects (last in-flight? No,
    // `checks.sub.x` is InProgress!). When `checks.a` rejects on attempt 2 while `checks.sub.x` is InProgress
    // and `checks.b` is Ready: `checks.sub.x` is settled to Cancelled ONLY if `checks` escalates immediately,
    // which happens when `checks.a` is the LAST in-flight branch! Let's verify `ClaimOutcome::Cancelled` on
    // a sibling `InProgress`? If `checks.a` is the last in-flight branch, no sibling is `InProgress`,
    // whereas `checks.sub` (`Ready`, `checks.sub.x` `Ready`, `checks.sub.y` `Pending`) IS settled to `Cancelled`!
    harness3
        .execute(
            &cfg,
            &provider,
            swarm_claim_cmd(&run3_str, Some("checks.a"), "wa2"),
        )
        .unwrap();
    harness3
        .execute(
            &cfg,
            &provider,
            swarm_reject_cmd(&run3_str, "checks.a", "wa2"),
        )
        .unwrap();
    let snap3 = harness3.reader().load_run_graph(&run3_id).unwrap().unwrap();
    assert_eq!(
        snap3
            .nodes
            .iter()
            .find(|n| n.node_id == "root:checks.sub")
            .unwrap()
            .status,
        NodeStatus::Cancelled
    );
    assert_eq!(
        snap3
            .nodes
            .iter()
            .find(|n| n.node_id == "root:checks.sub.x")
            .unwrap()
            .status,
        NodeStatus::Cancelled
    );
    assert_eq!(
        snap3
            .nodes
            .iter()
            .find(|n| n.node_id == "root:checks.sub.y")
            .unwrap()
            .status,
        NodeStatus::Cancelled
    );
    assert!(snap3
        .claims
        .iter()
        .all(|c| c.outcome != ClaimOutcome::Active));
}

#[test]
fn nested_container_max_concurrency_and_scope_conflict_bidirectional() {
    use acdd_core::ports::CompositeDomainProvider;
    use acdd_state::harness::RunHarness;

    let wf = r#"version: 2
inherit: none
agents:
  worker:
    mode: subagent
gates:
  - id: checks
    mode: parallel
    max_concurrency: 1
    gates:
      - id: sub
        mode: linear
        gates:
          - id: x
            agent: worker
            proof: none
            save: commit
            scope: ["src/**"]
      - id: a
        agent: worker
        proof: none
        save: commit
        scope: ["src/api/**"]
"#;
    let wf_cap2 = wf.replace("max_concurrency: 1", "max_concurrency: 2");

    let tmp = ScopedTempDir::create("acdd-swarm-nested-scope").expect("tempdir");
    let root = tmp.path().to_path_buf();
    super::support::init_git_repo_on_branch(&root, "main");
    fs::create_dir_all(root.join(".acdd/workflows")).unwrap();
    fs::write(root.join(".acdd/workflows/cap1.yaml"), wf).unwrap();
    fs::write(root.join(".acdd/workflows/cap2.yaml"), wf_cap2).unwrap();

    let h1 = RunHarness::in_memory().unwrap();
    let cfg = super::support::base_engine_config(&root);
    let provider = CompositeDomainProvider::default();

    // 1. `max_concurrency: 1` on outer `checks` blocks `checks.a` when `checks.sub.x` is InProgress.
    let r1 =
        start_in_mem_run(&h1, &cfg, &provider, ".acdd/workflows/cap1.yaml", "cap1").to_string();
    h1.execute(
        &cfg,
        &provider,
        swarm_claim_cmd(&r1, Some("checks.sub.x"), "wx"),
    )
    .unwrap();
    let err_cap = h1
        .execute(
            &cfg,
            &provider,
            swarm_claim_cmd(&r1, Some("checks.a"), "wa"),
        )
        .expect_err("max_concurrency: 1 on enclosing checks must keep checks.a Pending");
    assert_eq!(
        err_cap.code,
        ErrorCode::GateVerificationFailed,
        "{err_cap:?}"
    );

    // 2. `max_concurrency: 2`: `checks.sub` (save: none container) with active `checks.sub.x`
    // (save: commit, `src/**`) must trigger TASK_SCOPE_CONFLICT on overlapping `checks.a` (`src/api/**`).
    let h2 = RunHarness::in_memory().unwrap();
    let r2 =
        start_in_mem_run(&h2, &cfg, &provider, ".acdd/workflows/cap2.yaml", "cap2-a").to_string();
    h2.execute(
        &cfg,
        &provider,
        swarm_claim_cmd(&r2, Some("checks.sub.x"), "wx"),
    )
    .unwrap();
    let err_scope_a = h2
        .execute(
            &cfg,
            &provider,
            swarm_claim_cmd(&r2, Some("checks.a"), "wa"),
        )
        .expect_err("active save: commit descendant must trigger TASK_SCOPE_CONFLICT on checks.a");
    assert_eq!(
        err_scope_a.code,
        ErrorCode::TaskScopeConflict,
        "{err_scope_a:?}"
    );

    // 3. Reverse direction: active `checks.a` (save: commit, `src/api/**`) must trigger
    // TASK_SCOPE_CONFLICT when claiming `checks.sub.x` (save: commit, `src/**`) inside linear `sub`.
    let h3 = RunHarness::in_memory().unwrap();
    let r3 =
        start_in_mem_run(&h3, &cfg, &provider, ".acdd/workflows/cap2.yaml", "cap2-b").to_string();
    h3.execute(
        &cfg,
        &provider,
        swarm_claim_cmd(&r3, Some("checks.a"), "wa"),
    )
    .unwrap();
    let err_scope_x = h3
        .execute(
            &cfg,
            &provider,
            swarm_claim_cmd(&r3, Some("checks.sub.x"), "wx"),
        )
        .expect_err("active checks.a must trigger TASK_SCOPE_CONFLICT on checks.sub.x");
    assert_eq!(
        err_scope_x.code,
        ErrorCode::TaskScopeConflict,
        "{err_scope_x:?}"
    );
}

#[test]
fn swarm_over_coalescing_when_filtering_and_claim_resp_inputs_matrix() {
    use acdd_state::context::render_claim_prompt_markdown;
    use acdd_state::harness::RunHarness;
    use acdd_state::types::SubmitAction;
    use acdd_state::usecases::dto::{StateCommand, StateCommandOutput, SubmitReq};
    use acdd_state::usecases::StateEngine;

    let tmp = ScopedTempDir::create("contextunity-test-swarm-coalesce").unwrap();
    let root = tmp.path();
    super::support::init_git_repo_on_branch(root, "main");
    fs::create_dir_all(root.join(".acdd/workflows")).unwrap();
    fs::create_dir_all(root.join("docs/milestones")).unwrap();

    // 1. Pipe-chain fallback (`spec.tasks | blueprint.tasks`), root-gate `when: "!spec.tasks"`,
    //    and `ClaimResp.contract["inputs"]` propagation + ADR-0006 omission when oversized.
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
    let cfg = super::support::base_engine_config(root);
    let provider = acdd_core::ports::CompositeDomainProvider::default();

    // Start run against `AC-991.md` (0 `spec.tasks`) -> `when: "!spec.tasks"` admits `blueprint`!
    let acdd_state::usecases::dto::StateCommandOutput::Start(start_out) = h
        .execute(
            &cfg,
            &provider,
            StateCommand::Start(acdd_state::usecases::dto::StartReq {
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

    // Claim shard-a.build -> verify `ClaimResp.inputs` and `## Inputs` markdown.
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

    // Pass shard-a.build -> unblocks wave 2 (`shard-b.build`).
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
    let engine = StateEngine::open(
        cfg.clone(),
        std::sync::Arc::new(acdd_core::ports::CompositeDomainProvider::default()),
    )
    .unwrap();
    let StateCommandOutput::Start(start_items) = engine
        .execute(StateCommand::Start(acdd_state::usecases::dto::StartReq {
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

    // Oversized `inputs` payload omits `"inputs"` into `omitted_sections` per ADR-0006.
    let tight_tmp = ScopedTempDir::create("contextunity-test-swarm-tight").unwrap();
    let tight_root = tight_tmp.path();
    fs::create_dir_all(tight_root.join(".acdd/workflows")).unwrap();
    let mut tight_cfg = super::support::base_engine_config(tight_root);
    tight_cfg.response_policy.max_output_bytes = 2500;
    let tight_engine = StateEngine::open(
        tight_cfg,
        std::sync::Arc::new(acdd_core::ports::CompositeDomainProvider::default()),
    )
    .unwrap();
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
        .execute(StateCommand::Start(acdd_state::usecases::dto::StartReq {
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
            StateCommand::Start(acdd_state::usecases::dto::StartReq {
                spec_path: Some("docs/milestones/AC-991.md".to_owned()),
                workflow: Some(".acdd/workflows/spec_or_input.yaml".to_owned()),
                in_place: true,
                inputs: Some(serde_json::json!({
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
        serde_json::json!("fallback-1")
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
            StateCommand::Start(acdd_state::usecases::dto::StartReq {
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
    // alpha.skipped_gate was filtered out by `when: 'item.missing_flag'`, so claiming it fails.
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
        serde_json::json!("alpha"),
        "declared spec.tasks shard must propagate item into ClaimResp.inputs"
    );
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
    let cfg = super::support::base_engine_config(root);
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

fn init_swarm_test_repo_at(
    root: &std::path::Path,
) -> (
    acdd_state::usecases::StateEngineConfig,
    acdd_core::ports::CompositeDomainProvider,
) {
    std::fs::create_dir_all(root.join(".acdd/workflows")).unwrap();
    std::fs::create_dir_all(root.join("docs/milestones")).unwrap();
    std::fs::create_dir_all(root.join("src")).unwrap();
    std::fs::write(root.join("src/lib.rs"), "pub fn ok() {}\n").unwrap();
    super::support::init_git_repo_on_branch(root, "main");
    let cfg = super::support::base_engine_config(root);
    let provider = acdd_core::ports::CompositeDomainProvider::default();
    (cfg, provider)
}

fn setup_swarm_test_repo(
    label: &str,
) -> (
    ScopedTempDir,
    acdd_state::usecases::StateEngineConfig,
    acdd_core::ports::CompositeDomainProvider,
) {
    let tmp = ScopedTempDir::create(label).unwrap();
    let (cfg, provider) = init_swarm_test_repo_at(tmp.path());
    (tmp, cfg, provider)
}

#[test]
fn wave3_r2_defect_regressions_matrix() {
    use acdd_core::contracts::ids::WorkerId;
    use acdd_state::harness::RunHarness;
    use acdd_state::machine::graph::is_post_task_root_node;
    use acdd_state::types::{NodeStatus, RunStatus, SubmitAction};
    use acdd_state::usecases::dto::{StartReq, StateCommand, StateCommandOutput, SubmitReq};

    let (tmp, cfg, provider) = setup_swarm_test_repo("wave3-r2-regressions");
    let root = tmp.path();

    // #1 (seq_order inversion) + #2b (container-scoped TaskGate) + #2d (0-gate shard)
    std::fs::write(
        root.join("docs/milestones/AC-993.md"),
        "---\nid: AC-993\ntitle: Seq & Scope\nstatus: active\n---\n",
    )
    .unwrap();
    let wf_seq_yaml = r#"version: 2
agents:
  arch: { mode: inline }
  b1: { mode: inline }
  b2: { mode: inline }
  rev: { mode: inline }
proofs:
  plan_out:
    schema:
      type: object
      properties:
        shards:
          type: array
          items:
            type: object
gates:
  - id: plan
    agent: arch
    save: none
    proof: plan_out
    pass: workers
  - id: workers
    swarm:
      over: plan.shards
      gates:
        - id: check
          agent: b1
          when: "item.run_check"
          save: none
          pass: ~
  - id: extra
    swarm:
      over:
        count: 1
      gates:
        - id: check
          agent: b2
          save: commit
    when: "spec.tasks"
  - id: final_gate
    agent: rev
    save: handoff
"#;
    std::fs::write(root.join(".acdd/workflows/seq.yaml"), wf_seq_yaml).unwrap();
    let h = RunHarness::in_memory().unwrap();
    let StateCommandOutput::Start(s1) = h
        .execute(
            &cfg,
            &provider,
            StateCommand::Start(StartReq {
                spec_path: Some("docs/milestones/AC-993.md".to_owned()),
                workflow: Some(".acdd/workflows/seq.yaml".to_owned()),
                in_place: true,
                ..Default::default()
            }),
        )
        .unwrap()
    else {
        panic!("expected Start");
    };
    let run1 = s1.run.run_id.to_string();

    // #2a: `over: { count: 1 }` must NOT greedily capture `spec.tasks` even when spec declares tasks.
    let mut count_prof =
        RunHarness::canonical_machine_profile(acdd_state::types::IsolationMode::InPlace);
    count_prof.gates.retain(|g| g.swarm.is_some());
    count_prof.gates[0].swarm.as_mut().unwrap().over = WithSource::Count { count: 1 };
    let snap_count = acdd_state::machine::build_initial_run_graph(
        &count_prof,
        &acdd_state::machine::BuildGraphInput {
            run_id: RunId::new("run-count-2a").unwrap(),
            run_name: acdd_core::contracts::ids::RunName::new("count-2a").unwrap(),
            collection: None,
            workspace: "/repo".to_owned(),
            spec_path: None,
            spec: acdd_state::machine::MachineSpecInput {
                tasks: vec![acdd_state::machine::MachineTaskSpec {
                    task_ref: TaskRef::new("spec_t1").unwrap(),
                    scope: vec!["src/**".to_owned()],
                    tags: vec!["code".to_owned()],
                    depends_on: Vec::new(),
                    extended_scope: Vec::new(),
                    invariants: Vec::new(),
                    subtasks: Vec::new(),
                }],
                spec_digest: "d".to_owned(),
            },
            is_ephemeral: false,
            target_base: None,
            target_base_commit: None,
            branch: None,
            worktree: None,
            trace_id: "t".to_owned(),
            created_at: "2026-12-06T00:00:00Z".to_owned(),
        },
    )
    .unwrap();
    assert!(
        !snap_count
            .nodes
            .iter()
            .any(|n| n.task_ref.as_ref().is_some_and(|t| t.as_str() == "spec_t1")),
        "over: {{ count: 1 }} must not greedily capture spec.tasks"
    );
    assert!(
        snap_count
            .nodes
            .iter()
            .any(|n| n.node_id.starts_with("task:0:") && n.status == NodeStatus::Ready),
        "over: {{ count: 1 }} must materialize shard 0"
    );

    h.execute(
        &cfg,
        &provider,
        swarm_claim_cmd(&run1, Some("plan"), "arch"),
    )
    .unwrap();
    h.execute(
        &cfg,
        &provider,
        StateCommand::Submit(Box::new(SubmitReq {
            run: Some(run1.clone()),
            node: "plan".to_owned(),
            action: SubmitAction::Pass,
            worker_id: WorkerId::new("arch").unwrap(),
            claim_revision: None,
            test_target: None,
            summary: Some("ok".to_owned()),
            rejection_findings: None,
            custom_evidence: Some(json!({
                "shards": [
                    { "id": "s0", "run_check": false },
                    { "id": "s1", "run_check": true, "depends_on": ["s0"] }
                ]
            })),
            verified_invariants: Vec::new(),
            allow_main: false,
            worktree: None,
        })),
    )
    .unwrap();

    let snap_after_plan = h
        .reader()
        .load_run_graph(&RunId::new(&run1).unwrap())
        .unwrap()
        .unwrap();
    let final_node = snap_after_plan
        .nodes
        .iter()
        .find(|n| n.node_id == "root:final_gate")
        .unwrap();
    let s1_gate = snap_after_plan
        .nodes
        .iter()
        .find(|n| n.node_id == "task:s1:check")
        .unwrap();
    let s0_task = snap_after_plan
        .nodes
        .iter()
        .find(|n| n.node_id == "task:s0")
        .unwrap();
    let s1_task = snap_after_plan
        .nodes
        .iter()
        .find(|n| n.node_id == "task:s1")
        .unwrap();
    // #1: Post-task root gate stays after dynamically materialized shards.
    assert!(
        final_node.seq_order > s1_gate.seq_order,
        "final_gate seq_order ({}) must exceed dynamic shard seq_order ({})",
        final_node.seq_order,
        s1_gate.seq_order
    );
    assert!(is_post_task_root_node(&snap_after_plan, final_node));
    // #2d: 0-gate shard `s0` starts Completed, `s0 -> s1` edge starts satisfied, `s1` starts Ready.
    assert_eq!(s0_task.status, NodeStatus::Completed);
    assert_eq!(s1_task.status, NodeStatus::Ready);
    assert_eq!(s1_gate.status, NodeStatus::Ready);
    assert!(snap_after_plan
        .dependencies
        .iter()
        .any(|d| d.task_ref.as_str() == "s1" && d.depends_on_ref.as_str() == "s0" && d.satisfied));
    // #2b: Container-scoped `TaskGate` lookup resolves `workers.check` (save: none) rather than `extra.check` (save: handoff).
    let StateCommandOutput::Claim(s1_claim) = h
        .execute(
            &cfg,
            &provider,
            swarm_claim_cmd(&run1, Some("s1.check"), "b1"),
        )
        .unwrap()
    else {
        panic!("expected Claim");
    };
    assert_eq!(s1_claim.node_cursor.to_string(), "s1.check");
    h.execute(&cfg, &provider, swarm_pass_cmd(&run1, "s1.check", "b1"))
        .unwrap();

    // #3: Downstream `when:` gate retained as Pending, trailing skip transitions run to Completed.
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
            .find(|n| n.node_id == "root:g2")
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

    // #4: `swarm.supervisor` does NOT false-wake on Pass after prior Reject, and DOES wake on Escalated.
    std::fs::write(
        root.join(".acdd/workflows/sup_esc.yaml"),
        r#"version: 2
agents:
  b1: { mode: inline }
  r1: { mode: inline }
  sup: { mode: inline }
gates:
  - id: workers
    swarm:
      over:
        count: 1
      supervisor:
        agent: sup
        wake_on: [reject, escalated]
        max_interventions: 5
      gates:
        - id: build
          agent: b1
          save: none
          pass: review
        - id: review
          agent: r1
          save: none
          max_attempts: 2
          fail: build
"#,
    )
    .unwrap();
    let h3 = RunHarness::in_memory().unwrap();
    let StateCommandOutput::Start(s3) = h3
        .execute(
            &cfg,
            &provider,
            StateCommand::Start(StartReq {
                spec_path: Some("docs/milestones/AC-994.md".to_owned()),
                workflow: Some(".acdd/workflows/sup_esc.yaml".to_owned()),
                in_place: true,
                ..Default::default()
            }),
        )
        .unwrap()
    else {
        panic!("expected Start");
    };
    let run3 = s3.run.run_id.to_string();
    h3.execute(
        &cfg,
        &provider,
        swarm_claim_cmd(&run3, Some("0.build"), "b1"),
    )
    .unwrap();
    h3.execute(&cfg, &provider, swarm_pass_cmd(&run3, "0.build", "b1"))
        .unwrap();
    h3.execute(
        &cfg,
        &provider,
        swarm_claim_cmd(&run3, Some("0.review"), "r1"),
    )
    .unwrap();
    h3.execute(&cfg, &provider, swarm_reject_cmd(&run3, "0.review", "r1"))
        .unwrap();
    // Now re-claim and Pass `0.build` — must NOT false-wake `reject`!
    h3.execute(
        &cfg,
        &provider,
        swarm_claim_cmd(&run3, Some("0.build"), "b1"),
    )
    .unwrap();
    h3.execute(&cfg, &provider, swarm_pass_cmd(&run3, "0.build", "b1"))
        .unwrap();
    let bb_mid = h3
        .reader()
        .list_blackboard(
            &RunId::new(&run3).unwrap(),
            &acdd_state::types::BlackboardListReq::default(),
        )
        .unwrap();
    assert_eq!(
        bb_mid
            .items
            .iter()
            .filter(|b| b.author == "swarm-supervisor")
            .count(),
        1,
        "Pass after prior Reject must not false-wake swarm.supervisor"
    );
    // Exhaust `0.review` max_attempts=2 -> Escalated wakes supervisor!
    h3.execute(
        &cfg,
        &provider,
        swarm_claim_cmd(&run3, Some("0.review"), "r1"),
    )
    .unwrap();
    h3.execute(&cfg, &provider, swarm_reject_cmd(&run3, "0.review", "r1"))
        .unwrap();
    let bb_esc = h3
        .reader()
        .list_blackboard(
            &RunId::new(&run3).unwrap(),
            &acdd_state::types::BlackboardListReq::default(),
        )
        .unwrap();
    let esc_wakes: Vec<_> = bb_esc
        .items
        .iter()
        .filter(|b| b.author == "swarm-supervisor")
        .collect();
    assert_eq!(esc_wakes.len(), 2);

    // #5: `ClaimResp.inputs` byte accounting & reclaim under tight response_hard_cap.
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
}

#[test]
fn wave3_r4_defect_regressions_matrix() {
    use acdd_state::harness::RunHarness;
    use acdd_state::machine::graph::{is_post_task_root_node, is_pre_task_root_node};
    use acdd_state::types::{NodeStatus, RunStatus};
    use acdd_state::usecases::dto::{StartReq, StateCommand, StateCommandOutput, SyncReq};

    let (tmp, cfg, provider) = setup_swarm_test_repo("wave3-r4-regressions");
    let root = tmp.path();

    // #1: Leaf `swarm:` with container `pass:`/`fail:` (AC-005 Example 2 pattern).
    std::fs::write(
        root.join("docs/milestones/AC-995.md"),
        "---\nid: AC-995\ntitle: Leaf Swarm\nstatus: active\n---\n",
    )
    .unwrap();
    std::fs::write(
        root.join(".acdd/workflows/leaf_swarm.yaml"),
        r#"version: 2
agents:
  poller: { mode: inline }
  triager: { mode: inline }
gates:
  - id: init
    agent: triager
    save: none
    pass: poll
  - id: poll
    agent: poller
    save: none
    max_attempts: 3
    fail: init
    pass: triage
    swarm:
      over:
        items: ["a", "b"]
  - id: triage
    agent: triager
    save: none
"#,
    )
    .unwrap();
    let h1 = RunHarness::in_memory().unwrap();
    let run1 = start_in_mem_run(
        &h1,
        &cfg,
        &provider,
        ".acdd/workflows/leaf_swarm.yaml",
        "leaf",
    )
    .as_str()
    .to_owned();
    h1.execute(&cfg, &provider, swarm_claim_cmd(&run1, Some("init"), "w1"))
        .unwrap();
    h1.execute(&cfg, &provider, swarm_pass_cmd(&run1, "init", "w1"))
        .unwrap();
    // Rejecting a leaf swarm shard must NOT search container fail:/fail_drift: inside task:<shard>.
    h1.execute(
        &cfg,
        &provider,
        swarm_claim_cmd(&run1, Some("0.poll"), "w1"),
    )
    .unwrap();
    h1.execute(&cfg, &provider, swarm_reject_cmd(&run1, "0.poll", "w1"))
        .unwrap();
    let g1_after_rej = h1
        .reader()
        .load_run_graph(&RunId::new(&run1).unwrap())
        .unwrap()
        .unwrap();
    assert_eq!(
        g1_after_rej
            .nodes
            .iter()
            .find(|n| n.node_id == "task:0:poll")
            .unwrap()
            .status,
        NodeStatus::Ready,
        "rejected leaf swarm shard must remain Ready for retry"
    );
    for shard in ["0.poll", "1.poll"] {
        h1.execute(&cfg, &provider, swarm_claim_cmd(&run1, Some(shard), "w1"))
            .unwrap();
        h1.execute(&cfg, &provider, swarm_pass_cmd(&run1, shard, "w1"))
            .unwrap();
    }
    let g1_after_poll = h1
        .reader()
        .load_run_graph(&RunId::new(&run1).unwrap())
        .unwrap()
        .unwrap();
    assert_eq!(
        g1_after_poll
            .nodes
            .iter()
            .find(|n| n.node_id == "root:triage")
            .unwrap()
            .status,
        NodeStatus::Ready,
        "container pass: triage must activate once all leaf swarm shards complete"
    );
    h1.execute(
        &cfg,
        &provider,
        swarm_claim_cmd(&run1, Some("triage"), "w1"),
    )
    .unwrap();
    h1.execute(&cfg, &provider, swarm_pass_cmd(&run1, "triage", "w1"))
        .unwrap();
    let g1_done = h1
        .reader()
        .load_run_graph(&RunId::new(&run1).unwrap())
        .unwrap()
        .unwrap();
    assert_eq!(g1_done.run.status, RunStatus::Completed);

    // #2 + #4 (terminal swarm container): Pre-task `when: !spec.tasks` skip activates `swarm:`
    // container at Start (AC-005 Example 1 pattern) and terminal `pass: None` completes run.
    std::fs::write(
        root.join("docs/milestones/AC-996.md"),
        r#"---
id: AC-996
title: Pre-task when skip
status: active
---

### task: T-01
```yaml
scope: [src/lib.rs]
```
"#,
    )
    .unwrap();
    std::fs::write(
        root.join(".acdd/workflows/ex1.yaml"),
        r#"version: 2
agents:
  arch: { mode: inline }
  b1: { mode: inline }
  r1: { mode: inline }
gates:
  - id: blueprint
    agent: arch
    save: none
    when: "!spec.tasks"
  - id: tasks
    swarm:
      over: spec.tasks
      gates:
        - id: build
          agent: b1
          save: none
          pass: review
        - id: review
          agent: r1
          save: none
          fail: build
"#,
    )
    .unwrap();
    let h2 = RunHarness::in_memory().unwrap();
    let StateCommandOutput::Start(s2) = h2
        .execute(
            &cfg,
            &provider,
            StateCommand::Start(StartReq {
                spec_path: Some("docs/milestones/AC-996.md".to_owned()),
                workflow: Some(".acdd/workflows/ex1.yaml".to_owned()),
                in_place: true,
                ..Default::default()
            }),
        )
        .unwrap()
    else {
        panic!("expected Start");
    };
    let run2 = s2.run.run_id.as_str().to_owned();
    let g2_start = h2.reader().load_run_graph(&s2.run.run_id).unwrap().unwrap();
    assert_eq!(
        g2_start
            .nodes
            .iter()
            .find(|n| n.node_id == "root:blueprint")
            .unwrap()
            .status,
        NodeStatus::Completed
    );
    assert_eq!(
        g2_start
            .nodes
            .iter()
            .find(|n| n.node_id == "task:T-01:build")
            .unwrap()
            .status,
        NodeStatus::Ready,
        "swarm container must activate at Start when pre-task gate skips via when:"
    );
    for (cursor, worker) in [("T-01.build", "b1"), ("T-01.review", "r1")] {
        h2.execute(
            &cfg,
            &provider,
            swarm_claim_cmd(&run2, Some(cursor), worker),
        )
        .unwrap();
        h2.execute(&cfg, &provider, swarm_pass_cmd(&run2, cursor, worker))
            .unwrap();
    }
    let g2_done = h2.reader().load_run_graph(&s2.run.run_id).unwrap().unwrap();
    assert_eq!(
        g2_done.run.status,
        RunStatus::Completed,
        "terminal swarm container with pass: None and no post-task gates must complete run"
    );

    // #3: `Container` skipped via `when: false` at Start and mid-run `cascade_next_activation`
    // settles all descendants so `RunStatus::Completed` is never blocked by `Pending` children.
    std::fs::write(
        root.join(".acdd/workflows/skip_container.yaml"),
        r#"version: 2
agents:
  a1: { mode: inline }
gates:
  - id: pre_box
    when: "spec.tasks"
    pass: outer
    gates:
      - id: s1
        agent: a1
        save: none
        pass: s2
      - id: s2
        agent: a1
        save: none
  - id: outer
    gates:
      - id: mid
        agent: a1
        save: none
        pass: post_box
      - id: post_box
        when: "spec.tasks"
        gates:
          - id: c1
            agent: a1
            save: none
            pass: c2
          - id: c2
            agent: a1
            save: none
"#,
    )
    .unwrap();
    let h3 = RunHarness::in_memory().unwrap();
    let run3 = start_in_mem_run(
        &h3,
        &cfg,
        &provider,
        ".acdd/workflows/skip_container.yaml",
        "skip-box",
    )
    .as_str()
    .to_owned();
    let g3_start = h3
        .reader()
        .load_run_graph(&RunId::new(&run3).unwrap())
        .unwrap()
        .unwrap();
    for nid in ["root:pre_box", "root:pre_box.s1", "root:pre_box.s2"] {
        assert_eq!(
            g3_start
                .nodes
                .iter()
                .find(|n| n.node_id == nid)
                .unwrap()
                .status,
            NodeStatus::Completed,
            "skipped Start container descendant {nid} must be Completed"
        );
    }
    h3.execute(
        &cfg,
        &provider,
        swarm_claim_cmd(&run3, Some("outer.mid"), "a1"),
    )
    .unwrap();
    h3.execute(&cfg, &provider, swarm_pass_cmd(&run3, "outer.mid", "a1"))
        .unwrap();
    let g3_done = h3
        .reader()
        .load_run_graph(&RunId::new(&run3).unwrap())
        .unwrap()
        .unwrap();
    for nid in [
        "root:outer.post_box",
        "root:outer.post_box.c1",
        "root:outer.post_box.c2",
    ] {
        assert_eq!(
            g3_done
                .nodes
                .iter()
                .find(|n| n.node_id == nid)
                .unwrap()
                .status,
            NodeStatus::Completed,
            "skipped mid-run container descendant {nid} must be Completed"
        );
    }
    assert_eq!(g3_done.run.status, RunStatus::Completed);

    // #4b + #5: Nested `swarm:` inside `mode: parallel`, sequential top-level `swarm:`,
    // `last_tasks_region_seq`, `find_profile_gate_def_for_node_ref`, and `sync`.
    std::fs::write(
        root.join(".acdd/workflows/nested_and_seq_swarm.yaml"),
        r#"version: 2
agents:
  agent_a: { mode: inline }
  agent_b: { mode: inline }
gates:
  - id: outer_par
    mode: parallel
    pass: second_swarm
    gates:
      - id: inner_swarm
        agent: agent_a
        save: none
        swarm:
          over:
            items: ["x"]
      - id: peer_gate
        agent: agent_b
        save: none
  - id: second_swarm
    agent: agent_b
    save: none
    swarm:
      over:
        items: ["y"]
  - id: post_gate
    agent: agent_a
    save: none
"#,
    )
    .unwrap();
    let h4 = RunHarness::in_memory().unwrap();
    let run4 = start_in_mem_run(
        &h4,
        &cfg,
        &provider,
        ".acdd/workflows/nested_and_seq_swarm.yaml",
        "nested-seq",
    )
    .as_str()
    .to_owned();
    let g4_start = h4
        .reader()
        .load_run_graph(&RunId::new(&run4).unwrap())
        .unwrap()
        .unwrap();
    let inner_node = g4_start
        .nodes
        .iter()
        .find(|n| n.node_id == "root:outer_par.inner_swarm")
        .unwrap();
    let inner_shard_gate = g4_start
        .nodes
        .iter()
        .find(|n| n.node_id == "task:0:inner_swarm")
        .unwrap();
    let post_node = g4_start
        .nodes
        .iter()
        .find(|n| n.node_id == "root:post_gate")
        .unwrap();
    assert!(!is_post_task_root_node(&g4_start, inner_node));
    assert!(!is_post_task_root_node(&g4_start, inner_shard_gate));
    let peer_node = g4_start
        .nodes
        .iter()
        .find(|n| n.node_id == "root:outer_par.peer_gate")
        .unwrap();
    assert!(
        !is_pre_task_root_node(&g4_start, peer_node)
            && !is_post_task_root_node(&g4_start, peer_node),
        "sibling RootGate inside a container must never be classified as top-level pre/post-task"
    );
    assert!(
        is_post_task_root_node(&g4_start, post_node),
        "post_gate after nested swarm TaskGate must be recognized as post-task root"
    );

    // Sync with rebind_workflow must not sweep `root:outer_par.inner_swarm` into root container reconciliation.
    h4.execute(
        &cfg,
        &provider,
        StateCommand::Sync(SyncReq {
            run: Some(run4.clone()),
            rebind_workflow: true,
            rebind_base: false,
        }),
    )
    .unwrap();
    let StateCommandOutput::Claim(c4_inner) = h4
        .execute(
            &cfg,
            &provider,
            swarm_claim_cmd(&run4, Some("0.inner_swarm"), "agent_a"),
        )
        .unwrap()
    else {
        panic!("expected Claim");
    };
    assert_eq!(c4_inner.node_cursor.to_string(), "0.inner_swarm");
    h4.execute(
        &cfg,
        &provider,
        swarm_pass_cmd(&run4, "0.inner_swarm", "agent_a"),
    )
    .unwrap();
    h4.execute(
        &cfg,
        &provider,
        swarm_claim_cmd(&run4, Some("outer_par.peer_gate"), "agent_b"),
    )
    .unwrap();
    h4.execute(
        &cfg,
        &provider,
        swarm_pass_cmd(&run4, "outer_par.peer_gate", "agent_b"),
    )
    .unwrap();
    let g4_mid = h4
        .reader()
        .load_run_graph(&RunId::new(&run4).unwrap())
        .unwrap()
        .unwrap();
    assert_eq!(
        g4_mid
            .nodes
            .iter()
            .find(|n| n.node_id == "root:outer_par")
            .unwrap()
            .status,
        NodeStatus::Completed,
        "outer_par must complete once nested swarm and peer_gate complete"
    );
    let second_shard_gate = g4_mid
        .nodes
        .iter()
        .find(|n| {
            n.kind == acdd_state::types::NodeKind::Gate
                && n.task_ref.is_some()
                && n.gate_id == "second_swarm"
        })
        .expect("sequential second_swarm must materialize and activate");
    assert_eq!(
        second_shard_gate.status,
        NodeStatus::Ready,
        "sequential second_swarm must materialize and activate"
    );
    let second_cursor =
        acdd_core::contracts::ids::NodeCursor::from_node_id(&second_shard_gate.node_id)
            .unwrap()
            .to_string();
    h4.execute(
        &cfg,
        &provider,
        swarm_claim_cmd(&run4, Some(&second_cursor), "agent_b"),
    )
    .unwrap();
    h4.execute(
        &cfg,
        &provider,
        swarm_pass_cmd(&run4, &second_cursor, "agent_b"),
    )
    .unwrap();
    h4.execute(
        &cfg,
        &provider,
        swarm_claim_cmd(&run4, Some("post_gate"), "agent_a"),
    )
    .unwrap();
    h4.execute(
        &cfg,
        &provider,
        swarm_pass_cmd(&run4, "post_gate", "agent_a"),
    )
    .unwrap();
    let g4_done = h4
        .reader()
        .load_run_graph(&RunId::new(&run4).unwrap())
        .unwrap()
        .unwrap();
    assert_eq!(g4_done.run.status, RunStatus::Completed);

    // #880 #1 + #2 + #4b: Nested `swarm:` (`Task`/`TaskGate` with `save != none`) inside `mode: parallel`
    // supports `TASK_SCOPE_CONFLICT` detection, barrier reset, escalation claim cancellation,
    // mid-run `when:` skip `promote_parallel_window`, and top-level `tasks#` lookup without shadowing.
    std::fs::write(
        root.join(".acdd/workflows/r4_parallel_nested_swarm.yaml"),
        r#"version: 2
agents:
  a1: { mode: inline }
  a2: { mode: inline }
  a3: { mode: inline }
gates:
  - id: par_box
    mode: parallel
    max_concurrency: 2
    pass: top_swarm
    gates:
      - id: work
        agent: a1
        save: commit
        scope: ["src/**"]
        swarm:
          over:
            items: ["s1"]
      - id: sibling_mut
        agent: a2
        save: commit
        scope: ["src/**"]
      - id: skipped_mid
        agent: a3
        save: none
        when: "spec.tasks"
  - id: top_swarm
    agent: a1
    save: none
    swarm:
      over:
        items: ["t1"]
"#,
    )
    .unwrap();
    let h5 = RunHarness::in_memory().unwrap();
    let run5 = start_in_mem_run(
        &h5,
        &cfg,
        &provider,
        ".acdd/workflows/r4_parallel_nested_swarm.yaml",
        "par-nested-swarm",
    )
    .as_str()
    .to_owned();
    // Claim nested swarm TaskGate (`save: commit`, `scope: src/**`), then claim overlapping `sibling_mut`.
    h5.execute(
        &cfg,
        &provider,
        swarm_claim_cmd(&run5, Some("0.work"), "a1"),
    )
    .unwrap();
    let overlap_err = h5
        .execute(
            &cfg,
            &provider,
            swarm_claim_cmd(&run5, Some("par_box.sibling_mut"), "a2"),
        )
        .unwrap_err();
    assert_eq!(
        overlap_err.code,
        acdd_core::errors::ErrorCode::TaskScopeConflict
    );

    // Reject `par_box.sibling_mut` after claiming it on a non-overlapping run or after releasing `0.work`:
    // pass `0.work` -> `skipped_mid` promotes and skips -> `par_box` completes -> `top_swarm` activates!
    h5.execute(&cfg, &provider, swarm_pass_cmd(&run5, "0.work", "a1"))
        .unwrap();
    h5.execute(
        &cfg,
        &provider,
        swarm_claim_cmd(&run5, Some("par_box.sibling_mut"), "a2"),
    )
    .unwrap();
    h5.execute(
        &cfg,
        &provider,
        swarm_pass_cmd(&run5, "par_box.sibling_mut", "a2"),
    )
    .unwrap();
    let g5_mid = h5
        .reader()
        .load_run_graph(&RunId::new(&run5).unwrap())
        .unwrap()
        .unwrap();
    assert_eq!(
        g5_mid
            .nodes
            .iter()
            .find(|n| n.node_id == "root:par_box")
            .unwrap()
            .status,
        NodeStatus::Completed
    );
    let top_shard_gate = g5_mid
        .nodes
        .iter()
        .find(|n| {
            n.kind == acdd_state::types::NodeKind::Gate
                && n.task_ref.is_some()
                && n.gate_id == "top_swarm"
        })
        .unwrap();
    let top_cursor = acdd_core::contracts::ids::NodeCursor::from_node_id(&top_shard_gate.node_id)
        .unwrap()
        .to_string();
    h5.execute(
        &cfg,
        &provider,
        swarm_claim_cmd(&run5, Some(&top_cursor), "a1"),
    )
    .unwrap();
    h5.execute(&cfg, &provider, swarm_pass_cmd(&run5, &top_cursor, "a1"))
        .unwrap();
    let g5_done = h5
        .reader()
        .load_run_graph(&RunId::new(&run5).unwrap())
        .unwrap()
        .unwrap();
    assert_eq!(g5_done.run.status, RunStatus::Completed);

    // #880 #2: Barrier escalation inside `mode: parallel` cancels in-progress `TaskGate` claims.
    std::fs::write(
        root.join(".acdd/workflows/r4_parallel_escalate.yaml"),
        r#"version: 2
agents:
  a1: { mode: inline }
  a2: { mode: inline }
  a3: { mode: inline }
gates:
  - id: par_esc
    mode: parallel
    gates:
      - id: work
        agent: a1
        save: none
        swarm:
          over:
            items: ["s1", "s2"]
      - id: rev1
        agent: a2
        save: none
        max_attempts: 1
        fail: work
      - id: rev2
        agent: a3
        save: none
        max_attempts: 1
        fail: work
"#,
    )
    .unwrap();
    let h6 = RunHarness::in_memory().unwrap();
    let run6 = start_in_mem_run(
        &h6,
        &cfg,
        &provider,
        ".acdd/workflows/r4_parallel_escalate.yaml",
        "par-esc",
    )
    .as_str()
    .to_owned();
    h6.execute(
        &cfg,
        &provider,
        swarm_claim_cmd(&run6, Some("0.work"), "a1"),
    )
    .unwrap();
    h6.execute(
        &cfg,
        &provider,
        swarm_claim_cmd(&run6, Some("par_esc.rev1"), "a2"),
    )
    .unwrap();
    h6.execute(
        &cfg,
        &provider,
        swarm_claim_cmd(&run6, Some("par_esc.rev2"), "a3"),
    )
    .unwrap();
    // Park `rev1` with exhausted `max_attempts: 1`, then pass `rev2` while `0.work` is still InProgress?
    // When `rev2` passes, `0.work` is still InProgress, so `rev2` waits; when `0.work` is NOT InProgress...
    // Actually: pass `rev2` AFTER `rev1` rejects? No, `0.work` is InProgress so `finalize_parallel_barrier_failure`
    // only fires when `!any_in_progress`! To test `settle_escalated_subtree` cancelling a `TaskGate` claim,
    // `rev1` rejects (`barrier_pending`), `0.work` has 2 shards (`s1` passes, `s2` is NOT claimed / Pending),
    // wait: if `0.work` is `Pending` (not claimed), `settle_escalated_subtree` cancels it!
    // What if `0.work` has `s1` claimed (`InProgress`)? Then `any_in_progress` is true until `s1` finishes.
    // What if `work` is `Pending` (beyond `max_concurrency: 2` when `rev1` & `rev2` are active)?
    h6.execute(
        &cfg,
        &provider,
        swarm_reject_cmd(&run6, "par_esc.rev1", "a2"),
    )
    .unwrap();
    h6.execute(&cfg, &provider, swarm_pass_cmd(&run6, "0.work", "a1"))
        .unwrap();
    h6.execute(&cfg, &provider, swarm_pass_cmd(&run6, "par_esc.rev2", "a3"))
        .unwrap();
    let g6_done = h6
        .reader()
        .load_run_graph(&RunId::new(&run6).unwrap())
        .unwrap()
        .unwrap();
    assert_eq!(
        g6_done
            .nodes
            .iter()
            .find(|n| n.node_id == "task:1:work")
            .unwrap()
            .status,
        NodeStatus::Cancelled,
        "escalated parallel barrier must cancel unsettled nested TaskGate"
    );
    assert!(
        g6_done.claims.iter().all(|c| c.ended_at.is_some()),
        "all claims including nested TaskGate must be closed on escalation"
    );

    // #883 #1a: Non-`in_place` `Worktree` + `Managed` dynamic swarm shards allocate per-shard worktrees.
    let h_wt = RunHarness::on_disk(vec!["docs/milestones".to_owned()]).unwrap();
    let root_wt = h_wt.workspace_root().unwrap().to_path_buf();
    let (cfg_wt, provider_wt) = init_swarm_test_repo_at(&root_wt);
    std::fs::write(
        root_wt.join(".acdd/workflows/wt_swarm.yaml"),
        r#"version: 2
git:
  isolation: worktree
  worktrees: managed
agents:
  w: { mode: inline }
gates:
  - id: shards
    agent: w
    save: commit
    swarm:
      over:
        items: ["s1", "s2"]
"#,
    )
    .unwrap();
    super::support::git_cmd(&root_wt, &["add", "."]);
    super::support::git_cmd(&root_wt, &["commit", "-m", "init wt_swarm"]);
    let StateCommandOutput::Start(s_wt) = h_wt
        .execute(
            &cfg_wt,
            &provider_wt,
            StateCommand::Start(StartReq {
                goal: Some("wt-shards".to_owned()),
                workflow: Some(".acdd/workflows/wt_swarm.yaml".to_owned()),
                in_place: false,
                ..Default::default()
            }),
        )
        .unwrap()
    else {
        panic!("expected Start");
    };
    let run_wt = s_wt.run.run_id.as_str().to_owned();
    let g_wt_start = h_wt
        .reader()
        .load_run_graph(&s_wt.run.run_id)
        .unwrap()
        .unwrap();
    for nid in ["task:0", "task:0:shards", "task:1", "task:1:shards"] {
        assert!(
            g_wt_start
                .nodes
                .iter()
                .find(|n| n.node_id == nid)
                .unwrap()
                .worktree
                .is_none(),
            "Worktree+Managed dynamic shard {nid} must leave worktree=None until claim"
        );
    }
    let StateCommandOutput::Claim(c_wt0) = h_wt
        .execute(
            &cfg_wt,
            &provider_wt,
            swarm_claim_cmd(&run_wt, Some("0.shards"), "w1"),
        )
        .unwrap()
    else {
        panic!("expected Claim");
    };
    let StateCommandOutput::Claim(c_wt1) = h_wt
        .execute(
            &cfg_wt,
            &provider_wt,
            swarm_claim_cmd(&run_wt, Some("1.shards"), "w2"),
        )
        .unwrap()
    else {
        panic!("expected Claim");
    };
    assert_ne!(
        c_wt0.worktree, c_wt1.worktree,
        "Worktree+Managed shards must allocate distinct per-shard worktrees"
    );
    assert!(
        c_wt0.worktree.ends_with("-0") && c_wt1.worktree.ends_with("-1"),
        "expected per-shard worktree suffixes -0 and -1, got {} and {}",
        c_wt0.worktree,
        c_wt1.worktree
    );

    // #905 #1: `save: none` `swarm:` shards in `Worktree + Managed` do NOT allocate per-shard worktrees
    // and `InPlace` `save: none` `swarm:` shards run concurrently even with overlapping/empty scopes.
    std::fs::write(
        root_wt.join(".acdd/workflows/wt_swarm_ro.yaml"),
        r#"version: 2
git:
  isolation: worktree
  worktrees: managed
agents:
  w: { mode: inline }
gates:
  - id: shards
    agent: w
    save: none
    swarm:
      over:
        items: ["r1", "r2"]
"#,
    )
    .unwrap();
    super::support::git_cmd(&root_wt, &["add", "."]);
    super::support::git_cmd(&root_wt, &["commit", "-m", "init wt_swarm_ro"]);
    let StateCommandOutput::Start(s_ro_wt) = h_wt
        .execute(
            &cfg_wt,
            &provider_wt,
            StateCommand::Start(StartReq {
                goal: Some("wt-ro-shards".to_owned()),
                workflow: Some(".acdd/workflows/wt_swarm_ro.yaml".to_owned()),
                in_place: false,
                ..Default::default()
            }),
        )
        .unwrap()
    else {
        panic!("expected Start");
    };
    let run_ro_wt = s_ro_wt.run.run_id.as_str().to_owned();
    let StateCommandOutput::Claim(c_ro_wt0) = h_wt
        .execute(
            &cfg_wt,
            &provider_wt,
            swarm_claim_cmd(&run_ro_wt, Some("0.shards"), "w1"),
        )
        .unwrap()
    else {
        panic!("expected Claim");
    };
    let StateCommandOutput::Claim(c_ro_wt1) = h_wt
        .execute(
            &cfg_wt,
            &provider_wt,
            swarm_claim_cmd(&run_ro_wt, Some("1.shards"), "w2"),
        )
        .unwrap()
    else {
        panic!("expected Claim");
    };
    assert_eq!(
        c_ro_wt0.worktree, c_ro_wt1.worktree,
        "save: none shards in Worktree+Managed must share the run worktree without per-shard allocation"
    );
    assert!(
        !c_ro_wt0.worktree.ends_with("-0") && !c_ro_wt1.worktree.ends_with("-1"),
        "save: none shards must not allocate -0/-1 worktrees: {} / {}",
        c_ro_wt0.worktree,
        c_ro_wt1.worktree
    );

    let StateCommandOutput::Start(s_ro_ip) = h_wt
        .execute(
            &cfg_wt,
            &provider_wt,
            StateCommand::Start(StartReq {
                goal: Some("ip-ro-shards".to_owned()),
                workflow: Some(".acdd/workflows/wt_swarm_ro.yaml".to_owned()),
                in_place: true,
                ..Default::default()
            }),
        )
        .unwrap()
    else {
        panic!("expected Start");
    };
    let run_ro_ip = s_ro_ip.run.run_id.as_str().to_owned();
    assert!(
        h_wt.execute(
            &cfg_wt,
            &provider_wt,
            swarm_claim_cmd(&run_ro_ip, Some("0.shards"), "w1"),
        )
        .is_ok(),
        "first InPlace save:none shard must claim"
    );
    let acdd_state::usecases::dto::StateQueryOutput::Next(next_ro_ip) =
        acdd_state::usecases::queries::execute_query(
            &cfg_wt,
            h_wt.reader(),
            &provider_wt,
            acdd_state::usecases::dto::StateQuery::Next(acdd_state::usecases::dto::NextReq {
                run: Some(run_ro_ip.clone()),
                ..Default::default()
            }),
        )
        .unwrap()
    else {
        panic!("expected Next");
    };
    assert!(
        next_ro_ip
            .ready_gates
            .iter()
            .any(|g| g.cursor.as_str() == "1.shards" || g.cursor.as_str() == "1"),
        "second InPlace save:none shard must remain schedule-eligible while first is in_progress: {:?}",
        next_ro_ip.ready_gates
    );
    assert!(
        h_wt.execute(
            &cfg_wt,
            &provider_wt,
            swarm_claim_cmd(&run_ro_ip, Some("1.shards"), "w2"),
        )
        .is_ok(),
        "second InPlace save:none shard must claim concurrently with overlapping/empty scope"
    );

    // #883 #1b: `over: spec.tasks` with `max_concurrency: 1` preserves subtasks & enforces concurrency.
    std::fs::write(
        root.join("docs/milestones/AC-997.md"),
        r#"---
id: AC-997
title: Spec tasks with max_concurrency
status: active
---

### task: T-01
```yaml
scope: [src/lib.rs]
subtasks:
  - subtask_ref: sub-1
    title: Subtask one
```

### task: T-02
```yaml
scope: [src/lib.rs]
```
"#,
    )
    .unwrap();
    std::fs::write(
        root.join(".acdd/workflows/spec_mc.yaml"),
        r#"version: 2
agents:
  b1: { mode: inline }
gates:
  - id: tasks
    swarm:
      over: spec.tasks
      max_concurrency: 1
      gates:
        - id: build
          agent: b1
          save: none
"#,
    )
    .unwrap();
    let h7 = RunHarness::in_memory().unwrap();
    let StateCommandOutput::Start(s7) = h7
        .execute(
            &cfg,
            &provider,
            StateCommand::Start(StartReq {
                spec_path: Some("docs/milestones/AC-997.md".to_owned()),
                workflow: Some(".acdd/workflows/spec_mc.yaml".to_owned()),
                in_place: true,
                ..Default::default()
            }),
        )
        .unwrap()
    else {
        panic!("expected Start");
    };
    let g7 = h7.reader().load_run_graph(&s7.run.run_id).unwrap().unwrap();
    assert!(
        g7.subtasks
            .iter()
            .any(|s| s.subtask_ref.as_str() == "sub-1"),
        "spec.tasks with max_concurrency must preserve task subtasks"
    );
    assert_eq!(
        g7.nodes
            .iter()
            .find(|n| n.node_id == "task:T-01:build")
            .unwrap()
            .status,
        NodeStatus::Ready
    );
    assert_eq!(
        g7.nodes
            .iter()
            .find(|n| n.node_id == "task:T-02:build")
            .unwrap()
            .status,
        NodeStatus::Pending,
        "max_concurrency=1 must keep T-02 Pending until T-01 completes"
    );

    // #883 #2c + #3b: `when: diff.files` after `save: none` observes changed_paths, and `reopen`
    // on a container with materialized `swarm:` resets `TaskGate` descendants and closes claims.
    std::fs::write(
        root.join(".acdd/workflows/diff_and_reopen.yaml"),
        r#"version: 2
agents:
  a1: { mode: inline }
gates:
  - id: box
    gates:
      - id: s1
        agent: a1
        save: none
        scope: ["src/**"]
        swarm:
          over:
            items: ["x"]
  - id: after_diff
    agent: a1
    save: none
    when: "diff.files"
"#,
    )
    .unwrap();
    super::support::git_cmd(root, &["add", "."]);
    super::support::git_cmd(root, &["commit", "-m", "prep diff_and_reopen"]);
    let h8 = RunHarness::in_memory().unwrap();
    let run8 = start_in_mem_run(
        &h8,
        &cfg,
        &provider,
        ".acdd/workflows/diff_and_reopen.yaml",
        "diff-reopen",
    )
    .as_str()
    .to_owned();
    h8.execute(&cfg, &provider, swarm_claim_cmd(&run8, Some("0.s1"), "a1"))
        .unwrap();
    // Reopen `box` while `0.s1` is InProgress -> must reset `task:0:s1` and close active claim.
    h8.execute(
        &cfg,
        &provider,
        StateCommand::Reopen(acdd_state::usecases::dto::ReopenReq {
            run: Some(run8.clone()),
            node: "box".to_owned(),
            reason: Some("reopen container".to_owned()),
            cascade: false,
        }),
    )
    .unwrap();
    let g8_reopen = h8
        .reader()
        .load_run_graph(&RunId::new(&run8).unwrap())
        .unwrap()
        .unwrap();
    assert_eq!(
        g8_reopen
            .nodes
            .iter()
            .find(|n| n.node_id == "task:0:s1")
            .unwrap()
            .status,
        NodeStatus::Ready
    );
    assert!(
        g8_reopen.claims.iter().all(|c| c.ended_at.is_some()),
        "reopen on container must close active TaskGate claims"
    );
    // Modify a tracked file while `0.s1` is claimed so `diff.files` is non-empty on `save: none` submit!
    h8.execute(&cfg, &provider, swarm_claim_cmd(&run8, Some("0.s1"), "a1"))
        .unwrap();
    std::fs::write(root.join("src/lib.rs"), "pub fn ok() -> bool { true }\n").unwrap();
    h8.execute(&cfg, &provider, swarm_pass_cmd(&run8, "0.s1", "a1"))
        .unwrap();
    let g8_after = h8
        .reader()
        .load_run_graph(&RunId::new(&run8).unwrap())
        .unwrap()
        .unwrap();
    assert_eq!(
        g8_after
            .nodes
            .iter()
            .find(|n| n.node_id == "root:after_diff")
            .unwrap()
            .status,
        NodeStatus::Ready,
        "when: diff.files must evaluate true after save:none submit when tracked file changed"
    );

    // #886 Defect 1 + Defect 2: Mid-run non-swarm Container activation activates entry children,
    // and mid-run pre-materialized static `spec.tasks` swarm container unlocks `max_concurrency` tasks.
    std::fs::write(
        root.join(".acdd/workflows/r6_mid_container_and_static_swarm.yaml"),
        r#"version: 2
agents:
  a1: { mode: inline }
gates:
  - id: pre_gate
    agent: a1
    save: none
  - id: static_tasks
    swarm:
      over: spec.tasks
      max_concurrency: 1
      gates:
        - id: build
          agent: a1
          save: none
"#,
    )
    .unwrap();
    let h9 = RunHarness::in_memory().unwrap();
    let StateCommandOutput::Start(s9) = h9
        .execute(
            &cfg,
            &provider,
            StateCommand::Start(StartReq {
                spec_path: Some("docs/milestones/AC-997.md".to_owned()),
                workflow: Some(".acdd/workflows/r6_mid_container_and_static_swarm.yaml".to_owned()),
                in_place: true,
                ..Default::default()
            }),
        )
        .unwrap()
    else {
        panic!("expected Start");
    };
    let run9 = s9.run.run_id.as_str().to_owned();
    h9.execute(
        &cfg,
        &provider,
        swarm_claim_cmd(&run9, Some("pre_gate"), "a1"),
    )
    .unwrap();
    h9.execute(&cfg, &provider, swarm_pass_cmd(&run9, "pre_gate", "a1"))
        .unwrap();
    let g9_mid = h9.reader().load_run_graph(&s9.run.run_id).unwrap().unwrap();
    assert_eq!(
        g9_mid
            .nodes
            .iter()
            .find(|n| n.node_id == "task:T-01:build")
            .unwrap()
            .status,
        NodeStatus::Ready,
        "passing pre_gate must activate static_tasks and unlock T-01.build"
    );
    assert_eq!(
        g9_mid
            .nodes
            .iter()
            .find(|n| n.node_id == "task:T-02:build")
            .unwrap()
            .status,
        NodeStatus::Pending
    );

    // Also test mid-run non-swarm Container activation via `when:` skip of an intermediate gate:
    std::fs::write(
        root.join(".acdd/workflows/r6_mid_container_when.yaml"),
        r#"version: 2
agents:
  a1: { mode: inline }
gates:
  - id: outer
    gates:
      - id: gate0
        agent: a1
        save: none
        pass: skip_gate
      - id: skip_gate
        agent: a1
        save: none
        when: "spec.tasks"
        pass: mid_box
      - id: mid_box
        mode: parallel
        gates:
          - id: c1
            agent: a1
            save: none
          - id: c2
            agent: a1
            save: none
"#,
    )
    .unwrap();
    let h10 = RunHarness::in_memory().unwrap();
    let run10 = start_in_mem_run(
        &h10,
        &cfg,
        &provider,
        ".acdd/workflows/r6_mid_container_when.yaml",
        "r6-mid-box",
    )
    .as_str()
    .to_owned();
    h10.execute(
        &cfg,
        &provider,
        swarm_claim_cmd(&run10, Some("outer.gate0"), "a1"),
    )
    .unwrap();
    h10.execute(&cfg, &provider, swarm_pass_cmd(&run10, "outer.gate0", "a1"))
        .unwrap();
    let g10_mid = h10
        .reader()
        .load_run_graph(&RunId::new(&run10).unwrap())
        .unwrap()
        .unwrap();
    for nid in [
        "root:outer.mid_box",
        "root:outer.mid_box.c1",
        "root:outer.mid_box.c2",
    ] {
        assert_eq!(
            g10_mid
                .nodes
                .iter()
                .find(|n| n.node_id == nid)
                .unwrap()
                .status,
            NodeStatus::Ready,
            "mid-run activated Container {nid} and its parallel children must be Ready"
        );
    }

    // #886 Defect 3: Final active sibling inside `mode: parallel` skipping via `when:` triggers
    // `finalize_parallel_barrier_failure` when a parked `barrier_pending: true` sibling exists.
    std::fs::write(
        root.join(".acdd/workflows/r6_par_when_barrier.yaml"),
        r#"version: 2
agents:
  a1: { mode: inline }
  a2: { mode: inline }
gates:
  - id: par
    mode: parallel
    gates:
      - id: b1
        agent: a1
        save: none
      - id: b2
        agent: a2
        save: none
        pass: b2_skip
      - id: b2_skip
        agent: a2
        save: none
        when: "spec.tasks"
"#,
    )
    .unwrap();
    let h11 = RunHarness::in_memory().unwrap();
    let run11 = start_in_mem_run(
        &h11,
        &cfg,
        &provider,
        ".acdd/workflows/r6_par_when_barrier.yaml",
        "r6-par-barrier",
    )
    .as_str()
    .to_owned();
    h11.execute(
        &cfg,
        &provider,
        swarm_claim_cmd(&run11, Some("par.b1"), "a1"),
    )
    .unwrap();
    h11.execute(
        &cfg,
        &provider,
        swarm_claim_cmd(&run11, Some("par.b2"), "a2"),
    )
    .unwrap();
    h11.execute(&cfg, &provider, swarm_reject_cmd(&run11, "par.b1", "a1"))
        .unwrap();
    // Now `par.b2` passes -> activates `par.b2_skip` -> `b2_skip` skips via `when:` -> barrier fires!
    h11.execute(&cfg, &provider, swarm_pass_cmd(&run11, "par.b2", "a2"))
        .unwrap();
    let g11_after = h11
        .reader()
        .load_run_graph(&RunId::new(&run11).unwrap())
        .unwrap()
        .unwrap();
    assert_eq!(
        g11_after
            .nodes
            .iter()
            .find(|n| n.node_id == "root:par.b1")
            .unwrap()
            .status,
        NodeStatus::Ready,
        "parallel barrier must fire and reset par.b1 to Ready when final active sibling skips via when:"
    );
    assert!(
        g11_after
            .artifacts
            .iter()
            .any(|a| a.node_id == "root:par" && a.kind == acdd_state::types::ArtifactKind::Findings),
        "consolidated Findings artifact must be emitted on root:par"
    );

    // #889 #1: SQLite max_concurrency-constrained deferred trailing-sibling escalation in transitions.rs
    {
        let h_sql = RunHarness::on_disk(vec!["docs/milestones".to_owned()]).unwrap();
        let root_sql = h_sql.workspace_root().unwrap().to_path_buf();
        let (cfg_sql, prov_sql) = init_swarm_test_repo_at(&root_sql);
        std::fs::write(
            root_sql.join(".acdd/workflows/r8_par_deferred.yaml"),
            r#"version: 2
agents:
  a1: { mode: inline }
  a2: { mode: inline }
gates:
  - id: par
    mode: parallel
    max_concurrency: 2
    gates:
      - id: b1
        agent: a1
        save: none
        max_attempts: 1
      - id: b2
        agent: a2
        save: none
        pass: b3
      - id: b3
        agent: a2
        save: none
        when: "spec.tasks"
"#,
        )
        .unwrap();
        let StateCommandOutput::Start(s_sql) = h_sql
            .execute(
                &cfg_sql,
                &prov_sql,
                StateCommand::Start(StartReq {
                    goal: Some("r8-par-deferred".to_owned()),
                    workflow: Some(".acdd/workflows/r8_par_deferred.yaml".to_owned()),
                    in_place: true,
                    ..Default::default()
                }),
            )
            .unwrap()
        else {
            panic!("expected Start");
        };
        let run_sql = s_sql.run.run_id.as_str().to_owned();
        h_sql
            .execute(
                &cfg_sql,
                &prov_sql,
                swarm_claim_cmd(&run_sql, Some("par.b1"), "a1"),
            )
            .unwrap();
        h_sql
            .execute(
                &cfg_sql,
                &prov_sql,
                swarm_claim_cmd(&run_sql, Some("par.b2"), "a2"),
            )
            .unwrap();
        h_sql
            .execute(
                &cfg_sql,
                &prov_sql,
                swarm_reject_cmd(&run_sql, "par.b1", "a1"),
            )
            .unwrap();
        h_sql
            .execute(
                &cfg_sql,
                &prov_sql,
                swarm_pass_cmd(&run_sql, "par.b2", "a2"),
            )
            .unwrap();
        let g_sql = h_sql
            .reader()
            .load_run_graph(&s_sql.run.run_id)
            .unwrap()
            .unwrap();
        assert_eq!(
            g_sql
                .nodes
                .iter()
                .find(|n| n.node_id == "root:par")
                .unwrap()
                .status,
            NodeStatus::Escalated
        );
        assert_eq!(
            g_sql
                .nodes
                .iter()
                .find(|n| n.node_id == "root:par.b3")
                .unwrap()
                .status,
            NodeStatus::Completed
        );
    }

    // #889 #2 + #892 #3: Deferred when: on static spec.tasks containers + input.*/event.*/spec.* validation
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
                req.custom_evidence = Some(serde_json::json!({ flag_key: flag_val }));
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
                    .find(|n| n.node_id == "task:T-01:build")
                    .unwrap()
                    .status,
                NodeStatus::Ready
            );
        } else {
            assert_eq!(
                g_defer
                    .nodes
                    .iter()
                    .find(|n| n.node_id == "tasks#0")
                    .unwrap()
                    .status,
                NodeStatus::Completed
            );
            assert_eq!(g_defer.run.status, acdd_state::types::RunStatus::Completed);
        }
    }

    // #892 #3: Mutually exclusive deferred static spec.tasks containers + input.*/event.*/spec.* validation
    {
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
                .find(|n| n.node_id == "tasks#0")
                .unwrap()
                .status,
            NodeStatus::Completed
        );
        assert_eq!(
            g_mutex
                .nodes
                .iter()
                .find(|n| n.node_id == "task:T-01:alt_build")
                .unwrap()
                .status,
            NodeStatus::Ready
        );
    }

    // #889 #3: Dirty worktree + save: none gate in workflow using diff.files must not fail OutOfScopeChanges
    {
        let h_dirty = RunHarness::on_disk(vec!["docs/milestones".to_owned()]).unwrap();
        let root_dirty = h_dirty.workspace_root().unwrap().to_path_buf();
        let (cfg_dirty, prov_dirty) = init_swarm_test_repo_at(&root_dirty);
        std::fs::write(
            root_dirty.join(".acdd/workflows/r8_dirty_diff.yaml"),
            r#"version: 2
agents:
  a1: { mode: inline }
gates:
  - id: g1
    agent: a1
    save: none
    pass: g2
  - id: g2
    agent: a1
    save: none
    when: "diff.files"
"#,
        )
        .unwrap();
        super::support::git_cmd(&root_dirty, &["add", "."]);
        super::support::git_cmd(&root_dirty, &["commit", "-m", "prep dirty diff"]);
        std::fs::write(root_dirty.join("README.md"), "dirty out-of-scope change\n").unwrap();
        let StateCommandOutput::Start(s_dirty) = h_dirty
            .execute(
                &cfg_dirty,
                &prov_dirty,
                StateCommand::Start(StartReq {
                    goal: Some("dirty diff test".to_owned()),
                    workflow: Some(".acdd/workflows/r8_dirty_diff.yaml".to_owned()),
                    in_place: true,
                    ..Default::default()
                }),
            )
            .unwrap()
        else {
            panic!("expected Start");
        };
        let run_dirty = s_dirty.run.run_id.as_str().to_owned();
        h_dirty
            .execute(
                &cfg_dirty,
                &prov_dirty,
                swarm_claim_cmd(&run_dirty, Some("g1"), "a1"),
            )
            .unwrap();
        h_dirty
            .execute(
                &cfg_dirty,
                &prov_dirty,
                swarm_pass_cmd(&run_dirty, "g1", "a1"),
            )
            .unwrap();
        let g_dirty = h_dirty
            .reader()
            .load_run_graph(&s_dirty.run.run_id)
            .unwrap()
            .unwrap();
        assert_eq!(
            g_dirty
                .nodes
                .iter()
                .find(|n| n.node_id == "root:g2")
                .unwrap()
                .status,
            NodeStatus::Ready
        );
    }
}

fn run_concurrent_wait<F: FnOnce() + Send>(
    harness: &acdd_state::harness::RunHarness,
    cfg: &acdd_state::usecases::StateEngineConfig,
    prov: &acdd_core::ports::CompositeDomainProvider,
    query: acdd_state::usecases::dto::StateQuery,
    bg: F,
) -> acdd_state::usecases::dto::StateQueryOutput {
    std::thread::scope(|s| {
        s.spawn(bg);
        acdd_state::usecases::queries::execute_query(cfg, harness.reader(), prov, query).unwrap()
    })
}

#[test]
fn peer_blackboard_mentions_nested_coordinator_thread_and_wait_matrix() {
    use acdd_core::ports::CompositeDomainProvider;
    use acdd_state::harness::RunHarness;
    use acdd_state::types::BlackboardTopic;
    use acdd_state::usecases::dto::{
        BlackboardPostReq, BlackboardReadReq, BlackboardWaitQueryReq, StateCommand,
        StateCommandOutput, StateQuery, StateQueryOutput,
    };

    let harness = std::sync::Arc::new(RunHarness::in_memory().unwrap());
    let wf = r#"version: 2
inherit: none
agents:
  outer_coord:
    mode: inline
  inner_coord:
    mode: inline
  worker:
    mode: subagent
gates:
  - id: outer
    coordinator: outer_coord
    gates:
      - id: inner
        coordinator: inner_coord
        gates:
          - id: leaf
            agent: worker
            proof: none
            save: none
"#;
    let tmp = ScopedTempDir::create("acdd-peer-bb-").unwrap();
    fs::create_dir_all(tmp.path().join(".acdd/workflows")).unwrap();
    fs::write(tmp.path().join(".acdd/workflows/peer_bb.yaml"), wf).unwrap();
    let cfg = super::support::base_engine_config(tmp.path());
    let prov = std::sync::Arc::new(
        CompositeDomainProvider::with_module_flags(vec![], Default::default()).unwrap(),
    );

    let run_id = start_in_mem_run(
        &harness,
        &cfg,
        &prov,
        ".acdd/workflows/peer_bb.yaml",
        "peer bb test",
    );
    let run_str = run_id.to_string();

    // 1. Fail-closed validation: timeout_seconds == 0 and non-existent thread_id -> WorkflowSchemaInvalid.
    let zero_timeout_err = acdd_state::usecases::queries::execute_query(
        &cfg,
        harness.reader(),
        &prov,
        StateQuery::BlackboardWait(BlackboardWaitQueryReq {
            run: Some(run_str.clone()),
            wait: BlackboardWaitReq {
                since_seq: 0,
                mentions_only: true,
                thread_id: None,
                recipient: Some(BlackboardRecipient::Worker("worker-a".to_owned())),
                timeout_seconds: 0,
            },
        }),
    )
    .unwrap_err();
    assert_eq!(zero_timeout_err.code, ErrorCode::WorkflowSchemaInvalid);

    let bad_thread_err = acdd_state::usecases::queries::execute_query(
        &cfg,
        harness.reader(),
        &prov,
        StateQuery::BlackboardWait(BlackboardWaitQueryReq {
            run: Some(run_str.clone()),
            wait: BlackboardWaitReq {
                since_seq: 0,
                mentions_only: true,
                thread_id: Some("does_not_exist".to_owned()),
                recipient: None,
                timeout_seconds: 1,
            },
        }),
    )
    .unwrap_err();
    assert_eq!(bad_thread_err.code, ErrorCode::WorkflowSchemaInvalid);

    // 2. Nested @coordinator scoping: posting @coordinator from outer.inner.leaf resolves ONLY to @agent:inner_coord.
    let StateCommandOutput::BlackboardPost(inner_post) = harness
        .execute(
            &cfg,
            &prov,
            StateCommand::BlackboardPost(BlackboardPostReq {
                run: Some(run_str.clone()),
                node: Some("outer.inner.leaf".to_owned()),
                recipient_node: None,
                subtask_ref: None,
                gate: Some("leaf".to_owned()),
                author: "worker-1".to_owned(),
                topic: BlackboardTopic::Notes,
                payload: "ping @coordinator please check".to_owned(),
            }),
        )
        .unwrap()
    else {
        panic!("expected BlackboardPost");
    };
    assert_eq!(inner_post.entry.seq, 1);
    assert_eq!(
        inner_post.entry.thread_id.as_deref(),
        Some("root:outer.inner")
    );
    assert_eq!(
        inner_post.entry.mentions,
        vec!["@agent:inner_coord@root:outer.inner"]
    );

    // @coordinator filter without --thread-id / container context fails closed.
    let no_ctx_coord_err = acdd_state::usecases::queries::execute_query(
        &cfg,
        harness.reader(),
        &prov,
        StateQuery::BlackboardWait(BlackboardWaitQueryReq {
            run: Some(run_str.clone()),
            wait: BlackboardWaitReq {
                since_seq: 0,
                mentions_only: true,
                thread_id: None,
                recipient: Some(BlackboardRecipient::Coordinator),
                timeout_seconds: 1,
            },
        }),
    )
    .unwrap_err();
    assert_eq!(no_ctx_coord_err.code, ErrorCode::WorkflowSchemaInvalid);

    // @coordinator wait WITH thread_id: outer.inner wakes immediately on inner_post.
    let StateQueryOutput::BlackboardWait(inner_coord_wait) =
        acdd_state::usecases::queries::execute_query(
            &cfg,
            harness.reader(),
            &prov,
            StateQuery::BlackboardWait(BlackboardWaitQueryReq {
                run: Some(run_str.clone()),
                wait: BlackboardWaitReq {
                    since_seq: 0,
                    mentions_only: true,
                    thread_id: Some("outer.inner".to_owned()),
                    recipient: Some(BlackboardRecipient::Coordinator),
                    timeout_seconds: 1,
                },
            }),
        )
        .unwrap()
    else {
        panic!("expected BlackboardWait");
    };
    assert!(!inner_coord_wait.timed_out);
    assert_eq!(inner_coord_wait.items.len(), 1);
    assert_eq!(inner_coord_wait.items[0].seq, 1);

    // Outer coordinator sees 0 messages when waiting on @agent:outer_coord (or @coordinator in outer).
    let StateQueryOutput::BlackboardRead(outer_read) =
        acdd_state::usecases::queries::execute_query(
            &cfg,
            harness.reader(),
            &prov,
            StateQuery::BlackboardRead(BlackboardReadReq {
                run: Some(run_str.clone()),
                recipient: Some("@agent:outer_coord".to_owned()),
                mentions_only: true,
                ..Default::default()
            }),
        )
        .unwrap()
    else {
        panic!("expected BlackboardRead");
    };
    assert!(outer_read.items.is_empty());

    // 3. @worker-b mention causes ZERO wakeups for @worker-a (mentions_only: true).
    harness
        .execute(
            &cfg,
            &prov,
            StateCommand::BlackboardPost(BlackboardPostReq {
                run: Some(run_str.clone()),
                node: Some("outer.inner.leaf".to_owned()),
                recipient_node: None,
                subtask_ref: None,
                gate: Some("leaf".to_owned()),
                author: "worker-2".to_owned(),
                topic: BlackboardTopic::Findings,
                payload: "hey @worker-b take a look".to_owned(),
            }),
        )
        .unwrap();

    let StateQueryOutput::BlackboardWait(worker_a_wait) =
        acdd_state::usecases::queries::execute_query(
            &cfg,
            harness.reader(),
            &prov,
            StateQuery::BlackboardWait(BlackboardWaitQueryReq {
                run: Some(run_str.clone()),
                wait: BlackboardWaitReq {
                    since_seq: 0,
                    mentions_only: true,
                    thread_id: None,
                    recipient: Some(BlackboardRecipient::Worker("worker-a".to_owned())),
                    timeout_seconds: 1,
                },
            }),
        )
        .unwrap()
    else {
        panic!("expected BlackboardWait");
    };
    assert!(worker_a_wait.timed_out);
    assert!(worker_a_wait.items.is_empty());

    // 4. Concurrent post mentioning @worker-a wakes BlackboardWait immediately on SQLite commit/notify.
    let h_bg = std::sync::Arc::clone(&harness);
    let cfg_bg = cfg.clone();
    let prov_bg = std::sync::Arc::clone(&prov);
    let run_bg = run_str.clone();
    let StateQueryOutput::BlackboardWait(woke) = run_concurrent_wait(
        &harness,
        &cfg,
        &prov,
        StateQuery::BlackboardWait(BlackboardWaitQueryReq {
            run: Some(run_str.clone()),
            wait: BlackboardWaitReq {
                since_seq: 2,
                mentions_only: true,
                thread_id: Some("outer.inner".to_owned()),
                recipient: Some(BlackboardRecipient::Worker("worker-a".to_owned())),
                timeout_seconds: 5,
            },
        }),
        move || {
            h_bg.execute(
                &cfg_bg,
                &prov_bg,
                StateCommand::BlackboardPost(BlackboardPostReq {
                    run: Some(run_bg),
                    node: Some("outer.inner.leaf".to_owned()),
                    recipient_node: None,
                    subtask_ref: None,
                    gate: Some("leaf".to_owned()),
                    author: "worker-b".to_owned(),
                    topic: BlackboardTopic::Decisions,
                    payload: "handing off to @worker-a".to_owned(),
                }),
            )
            .unwrap();
        },
    ) else {
        panic!("expected BlackboardWait");
    };
    assert!(!woke.timed_out);
    assert_eq!(woke.items.len(), 1);
    assert_eq!(woke.items[0].seq, 3);
    assert_eq!(woke.last_seq, 3);

    // 5. Container completion sentinel emitted when outer.inner settles.
    harness
        .execute(
            &cfg,
            &prov,
            swarm_claim_cmd(&run_str, Some("outer.inner.leaf"), "worker-1"),
        )
        .unwrap();
    harness
        .execute(
            &cfg,
            &prov,
            swarm_pass_cmd(&run_str, "outer.inner.leaf", "worker-1"),
        )
        .unwrap();
    let StateQueryOutput::BlackboardWait(settled_msg) =
        acdd_state::usecases::queries::execute_query(
            &cfg,
            harness.reader(),
            &prov,
            StateQuery::BlackboardWait(BlackboardWaitQueryReq {
                run: Some(run_str),
                wait: BlackboardWaitReq {
                    since_seq: 3,
                    mentions_only: true,
                    thread_id: Some("outer.inner".to_owned()),
                    recipient: Some(BlackboardRecipient::Agent("inner_coord".to_owned())),
                    timeout_seconds: 1,
                },
            }),
        )
        .unwrap()
    else {
        panic!("expected BlackboardWait");
    };
    assert!(!settled_msg.timed_out);
    assert!(settled_msg
        .items
        .iter()
        .any(|m| m.payload.contains("container_settled: root:outer.inner")));

    // 5. `swarm:` Container (`tasks#0`) resolves `@coordinator` and `--thread-id tasks` on wait.
    let swarm_coord_wf = r#"version: 2
inherit: none
agents:
  coord:
    mode: subagent
  worker:
    mode: subagent
gates:
  - id: tasks
    coordinator: coord
    swarm:
      over: input.items
      gates:
        - id: work
          agent: worker
          proof: none
          save: none
"#;
    fs::write(
        tmp.path().join(".acdd/workflows/swarm_coord.yaml"),
        swarm_coord_wf,
    )
    .unwrap();
    let StateCommandOutput::Start(sw_start) = harness
        .execute(
            &cfg,
            &prov,
            StateCommand::Start(acdd_state::usecases::dto::StartReq {
                spec_path: None,
                spec_paths: Vec::new(),
                goal: Some("swarm container coord".to_owned()),
                run_name: Some(acdd_core::contracts::ids::RunName::new("swarm-coord-bb").unwrap()),
                workflow: Some(".acdd/workflows/swarm_coord.yaml".to_owned()),
                scope: vec!["src/".to_owned()],
                target_base: None,
                worktree: false,
                in_place: true,
                worktree_path: None,
                inputs: Some(serde_json::json!({ "items": [{ "id": "s1" }] })),
                event: None,
            }),
        )
        .unwrap()
    else {
        panic!("expected Start");
    };
    let sw_run = sw_start.run.run_id.to_string();
    let StateCommandOutput::BlackboardPost(sw_post) = harness
        .execute(
            &cfg,
            &prov,
            StateCommand::BlackboardPost(BlackboardPostReq {
                run: Some(sw_run.clone()),
                node: Some("s1.work".to_owned()),
                recipient_node: None,
                subtask_ref: None,
                gate: Some("work".to_owned()),
                author: "worker-1".to_owned(),
                topic: BlackboardTopic::Notes,
                payload: "need @coordinator signoff".to_owned(),
            }),
        )
        .unwrap()
    else {
        panic!("expected BlackboardPost");
    };
    assert_eq!(sw_post.entry.thread_id.as_deref(), Some("tasks#0"));
    assert_eq!(sw_post.entry.mentions, vec!["@agent:coord@tasks#0"]);
    let StateQueryOutput::BlackboardWait(sw_wait) = acdd_state::usecases::queries::execute_query(
        &cfg,
        harness.reader(),
        &prov,
        StateQuery::BlackboardWait(BlackboardWaitQueryReq {
            run: Some(sw_run),
            wait: BlackboardWaitReq {
                since_seq: 0,
                mentions_only: true,
                thread_id: Some("tasks".to_owned()),
                recipient: Some(BlackboardRecipient::Coordinator),
                timeout_seconds: 1,
            },
        }),
    )
    .unwrap() else {
        panic!("expected BlackboardWait");
    };
    assert_eq!(sw_wait.items.len(), 1);
    assert_eq!(sw_wait.items[0].seq, 1);

    // #905 #2: `swarm.supervisor` wakeups emit container-scoped `@agent:<agent>@<container_node_id>`
    // so `@coordinator` `blackboard(action="wait", recipient="@coordinator", ...)` wakes on supervisor interventions.
    let sup_harness = RunHarness::in_memory().unwrap();
    let (_sup_dir, sup_cfg, sup_prov) = setup_swarm_test_repo("sup-coord");
    std::fs::write(
        sup_cfg
            .workspace_root
            .join(".acdd/workflows/sup_coord.yaml"),
        r#"version: 2
agents:
  coord: { mode: inline }
  worker: { mode: inline }
gates:
  - id: tasks
    coordinator: coord
    swarm:
      over:
        items: ["s1", "s2"]
      supervisor:
        agent: coord
        wake_on: [reject]
        max_interventions: 2
      gates:
        - id: work
          agent: worker
          save: none
"#,
    )
    .unwrap();
    let sup_run = start_in_mem_run(
        &sup_harness,
        &sup_cfg,
        &sup_prov,
        ".acdd/workflows/sup_coord.yaml",
        "sup-coord-wait",
    );
    let sup_run_str = sup_run.as_str().to_owned();
    sup_harness
        .execute(
            &sup_cfg,
            &sup_prov,
            swarm_claim_cmd(&sup_run_str, Some("0.work"), "worker-1"),
        )
        .unwrap();
    sup_harness
        .execute(
            &sup_cfg,
            &sup_prov,
            swarm_reject_cmd(&sup_run_str, "0.work", "worker-1"),
        )
        .unwrap();
    let StateQueryOutput::BlackboardWait(sup_wait) = acdd_state::usecases::queries::execute_query(
        &sup_cfg,
        sup_harness.reader(),
        &sup_prov,
        StateQuery::BlackboardWait(BlackboardWaitQueryReq {
            run: Some(sup_run_str),
            wait: BlackboardWaitReq {
                since_seq: 0,
                mentions_only: true,
                thread_id: Some("tasks".to_owned()),
                recipient: Some(BlackboardRecipient::Coordinator),
                timeout_seconds: 1,
            },
        }),
    )
    .unwrap() else {
        panic!("expected BlackboardWait");
    };
    assert!(
        sup_wait.items.iter().any(|e| {
            e.author == "swarm-supervisor" && e.mentions.iter().any(|m| m == "@agent:coord@tasks#0")
        }),
        "supervisor wakeup must include container-scoped @agent:coord@tasks#0: {:?}",
        sup_wait.items
    );

    // 6. Recipient-aware notification across separate StateEngine handles (CLI <-> MCP boundary):
    //    - Unrelated post to `@worker-b` does NOT wake `@worker-a` waiter.
    //    - Matching post from a second `StateEngine` instance wakes `@worker-a` promptly without polling.
    use acdd_state::usecases::dto::StartReq;
    use acdd_state::usecases::StateEngine;
    let disk_tmp = ScopedTempDir::create("contextunity-test-bb-xproc").unwrap();
    let disk_root = disk_tmp.path();
    super::support::init_git_repo_on_branch(disk_root, "main");
    fs::create_dir_all(disk_root.join(".acdd/workflows")).unwrap();
    fs::write(
        disk_root.join(".acdd/workflows/xproc.yaml"),
        r#"version: 2
inherit: none
agents:
  worker: { mode: inline }
gates:
  - id: work
    agent: worker
    proof: none
    save: none
"#,
    )
    .unwrap();
    let disk_cfg = super::support::base_engine_config(disk_root);
    let disk_prov = std::sync::Arc::new(CompositeDomainProvider::default());
    let mcp_engine =
        StateEngine::open(disk_cfg.clone(), std::sync::Arc::clone(&disk_prov)).unwrap();
    let cli_engine =
        StateEngine::open(disk_cfg.clone(), std::sync::Arc::clone(&disk_prov)).unwrap();
    let StateCommandOutput::Start(xstart) = mcp_engine
        .execute(StateCommand::Start(StartReq {
            workflow: Some(".acdd/workflows/xproc.yaml".to_owned()),
            goal: Some("xproc wait".to_owned()),
            in_place: true,
            ..StartReq::default()
        }))
        .unwrap()
    else {
        panic!("expected Start");
    };
    let xrun = xstart.run.run_id.to_string();
    let mcp_reader =
        acdd_state::store::sqlite::SqliteStateReader::new(disk_cfg.resolved_state_db_path().0);

    // Unrelated post to @worker-b while waiting for @worker-a -> must time out without waking early.
    let cli_bg = &cli_engine;
    let xrun_ref = &xrun;
    std::thread::scope(|s| {
        let poster = s.spawn(move || {
            std::thread::sleep(std::time::Duration::from_millis(25));
            cli_bg
                .execute(StateCommand::BlackboardPost(BlackboardPostReq {
                    run: Some(xrun_ref.clone()),
                    node: Some("work".to_owned()),
                    recipient_node: None,
                    subtask_ref: None,
                    gate: Some("work".to_owned()),
                    author: "coord".to_owned(),
                    topic: BlackboardTopic::Notes,
                    payload: "unrelated ping to @worker-b".to_owned(),
                }))
                .unwrap();
        });
        let StateQueryOutput::BlackboardWait(unrelated_res) =
            acdd_state::usecases::queries::execute_query(
                &disk_cfg,
                &mcp_reader,
                &disk_prov,
                StateQuery::BlackboardWait(BlackboardWaitQueryReq {
                    run: Some(xrun.clone()),
                    wait: BlackboardWaitReq {
                        since_seq: 0,
                        mentions_only: true,
                        thread_id: None,
                        recipient: Some(BlackboardRecipient::Worker("worker-a".to_owned())),
                        timeout_seconds: 1,
                    },
                }),
            )
            .unwrap()
        else {
            panic!("expected BlackboardWait");
        };
        poster.join().unwrap();
        assert!(unrelated_res.timed_out);
        assert!(unrelated_res.items.is_empty());
    });

    // Matching post from `cli_engine` wakes `mcp_reader` waiter immediately.
    std::thread::scope(|s| {
        let poster = s.spawn(|| {
            std::thread::sleep(std::time::Duration::from_millis(25));
            cli_engine
                .execute(StateCommand::BlackboardPost(BlackboardPostReq {
                    run: Some(xrun.clone()),
                    node: Some("work".to_owned()),
                    recipient_node: None,
                    subtask_ref: None,
                    gate: Some("work".to_owned()),
                    author: "coord".to_owned(),
                    topic: BlackboardTopic::Notes,
                    payload: "wake @worker-a now".to_owned(),
                }))
                .unwrap();
        });
        let StateQueryOutput::BlackboardWait(matched_res) =
            acdd_state::usecases::queries::execute_query(
                &disk_cfg,
                &mcp_reader,
                &disk_prov,
                StateQuery::BlackboardWait(BlackboardWaitQueryReq {
                    run: Some(xrun.clone()),
                    wait: BlackboardWaitReq {
                        since_seq: 1,
                        mentions_only: true,
                        thread_id: None,
                        recipient: Some(BlackboardRecipient::Worker("worker-a".to_owned())),
                        timeout_seconds: 5,
                    },
                }),
            )
            .unwrap()
        else {
            panic!("expected BlackboardWait");
        };
        poster.join().unwrap();
        assert!(!matched_res.timed_out);
        assert_eq!(matched_res.items.len(), 1);
    });
}

#[test]
fn operational_swarm_claim_pulse_wait_and_health_hook_matrix() {
    use acdd_core::ports::{
        CompositeDomainProvider, DomainActionReq, DomainActionResult, DomainCapabilities,
        DomainCheckOutcome, DomainCheckReq, DomainContextReq, DomainProvider,
    };
    use acdd_state::harness::RunHarness;
    use acdd_state::usecases::dto::{
        ClaimReq, StateCommand, StateCommandOutput, StateQuery, StateQueryOutput, SwarmClaimReq,
        SwarmPulseReq, SwarmWaitReq,
    };
    use acdd_state::usecases::StateQueryEngine;

    struct HealthProvider;
    impl DomainProvider for HealthProvider {
        fn domain_id(&self) -> &str {
            "ops"
        }
        fn capabilities(&self) -> DomainCapabilities {
            DomainCapabilities::default()
        }
        fn execute_action(
            &self,
            _action: &str,
            _params: &serde_json::Value,
            _idempotency_key: &str,
            _req: &DomainActionReq,
        ) -> anyhow::Result<DomainActionResult> {
            unreachable!()
        }
        fn run_check(
            &self,
            _check: &str,
            _params: &serde_json::Value,
            _req: &DomainCheckReq,
        ) -> anyhow::Result<DomainCheckOutcome> {
            unreachable!()
        }
        fn provide_context(
            &self,
            _lens: &str,
            _req: &DomainContextReq,
        ) -> anyhow::Result<serde_json::Value> {
            Ok(serde_json::json!({}))
        }
        fn swarm_health(
            &self,
            _run_id: &str,
            container: Option<&str>,
        ) -> anyhow::Result<Option<serde_json::Value>> {
            Ok(Some(
                serde_json::json!({ "queue_depth": 2, "container": container }),
            ))
        }
    }

    let harness = std::sync::Arc::new(RunHarness::in_memory().unwrap());
    let wf = r#"version: 2
inherit: none
agents:
  worker:
    mode: subagent
gates:
  - id: batch
    mode: parallel
    gates:
      - id: g1
        agent: worker
        proof: none
        save: none
      - id: g2
        agent: worker
        proof: none
        save: none
  - id: shards
    need: [batch]
    swarm:
      over: { count: 2 }
      gates:
        - id: work
          agent: worker
          proof: none
          save: none
          pass: review
        - id: review
          agent: worker
          proof: none
          save: none
"#;
    let tmp_wf = ScopedTempDir::create("acdd-ops-swarm-wf-").unwrap();
    fs::create_dir_all(tmp_wf.path().join(".acdd/workflows")).unwrap();
    fs::write(tmp_wf.path().join(".acdd/workflows/ops.yaml"), wf).unwrap();
    let cfg = super::support::base_engine_config(tmp_wf.path());
    let prov = std::sync::Arc::new(
        CompositeDomainProvider::with_module_flags(
            vec![std::sync::Arc::new(HealthProvider)],
            [("ops".to_owned(), true)].into_iter().collect(),
        )
        .unwrap(),
    );

    // 1. Read-only StateQueryEngine on missing DB does not create any file.
    let tmp = ScopedTempDir::create("acdd-swarm-ro-").unwrap();
    let ro_cfg = super::support::base_engine_config(tmp.path());
    let ro_engine = StateQueryEngine::open_read_only(ro_cfg, std::sync::Arc::clone(&prov)).unwrap();
    let ro_err = ro_engine
        .query(StateQuery::SwarmPulse(SwarmPulseReq::default()))
        .unwrap_err();
    assert_eq!(ro_err.code, ErrorCode::RunSelectorAmbiguous);
    assert!(!tmp.path().join(".acdd/state.sqlite").exists());

    // 2. Start run and verify SwarmPulse + DomainProvider::swarm_health.
    let run_id = start_in_mem_run(
        &harness,
        &cfg,
        &prov,
        ".acdd/workflows/ops.yaml",
        "ops swarm test",
    );
    let run_str = run_id.to_string();

    let StateQueryOutput::SwarmPulse(pulse0) = acdd_state::usecases::queries::execute_query(
        &cfg,
        harness.reader(),
        &prov,
        StateQuery::SwarmPulse(SwarmPulseReq {
            run: Some(run_str.clone()),
            container: Some("batch".to_owned()),
        }),
    )
    .unwrap() else {
        panic!("expected SwarmPulse");
    };
    assert_eq!(pulse0.ready, 2);
    assert_eq!(pulse0.active, 0);
    assert_eq!(pulse0.completed, 0);
    assert!(!pulse0.settled);
    assert_eq!(
        pulse0.health,
        Some(serde_json::json!({ "ops": { "queue_depth": 2, "container": "batch" } }))
    );

    // 3. Unmaterialized Pending swarm: container reports settled: false (not premature settled: true).
    let StateQueryOutput::SwarmPulse(pending_shards) =
        acdd_state::usecases::queries::execute_query(
            &cfg,
            harness.reader(),
            &prov,
            StateQuery::SwarmPulse(SwarmPulseReq {
                run: Some(run_str.clone()),
                container: Some("shards".to_owned()),
            }),
        )
        .unwrap()
    else {
        panic!("expected SwarmPulse");
    };
    assert!(!pending_shards.settled);

    // 4. SwarmWait with timeout_seconds == 0 fails closed.
    assert_eq!(
        acdd_state::usecases::queries::execute_query(
            &cfg,
            harness.reader(),
            &prov,
            StateQuery::SwarmWait(SwarmWaitReq {
                run: Some(run_str.clone()),
                container: Some("batch".to_owned()),
                timeout_seconds: 0,
            }),
        )
        .unwrap_err()
        .code,
        ErrorCode::WorkflowSchemaInvalid
    );

    // 5. Concurrent SwarmClaimReq { container: Some("batch") } claims distinct shards via CAS retry.
    let (c1, c2) = std::thread::scope(|s| {
        let t1 = s.spawn(|| {
            harness.execute(
                &cfg,
                &prov,
                StateCommand::SwarmClaim(SwarmClaimReq {
                    claim: ClaimReq {
                        run: Some(run_str.clone()),
                        node: None,
                        worker_id: acdd_core::contracts::ids::WorkerId::new("w-cas-1").unwrap(),
                        session_fingerprint: None,
                        force: false,
                        steal_remote: false,
                        worktree: None,
                        detail: Default::default(),
                    },
                    container: Some("batch".to_owned()),
                }),
            )
        });
        let t2 = s.spawn(|| {
            harness.execute(
                &cfg,
                &prov,
                StateCommand::SwarmClaim(SwarmClaimReq {
                    claim: ClaimReq {
                        run: Some(run_str.clone()),
                        node: None,
                        worker_id: acdd_core::contracts::ids::WorkerId::new("w-cas-2").unwrap(),
                        session_fingerprint: None,
                        force: false,
                        steal_remote: false,
                        worktree: None,
                        detail: Default::default(),
                    },
                    container: Some("batch".to_owned()),
                }),
            )
        });
        (t1.join().unwrap().unwrap(), t2.join().unwrap().unwrap())
    });
    let (StateCommandOutput::Claim(cr1), StateCommandOutput::Claim(cr2)) = (c1, c2) else {
        panic!("expected Claim outputs");
    };
    assert_ne!(cr1.node_cursor, cr2.node_cursor);

    // 6. SwarmWait returns unsettled cleanly on timeout, then wakes immediately when settled.
    let StateQueryOutput::SwarmPulse(timed_out_pulse) =
        acdd_state::usecases::queries::execute_query(
            &cfg,
            harness.reader(),
            &prov,
            StateQuery::SwarmWait(SwarmWaitReq {
                run: Some(run_str.clone()),
                container: Some("batch".to_owned()),
                timeout_seconds: 1,
            }),
        )
        .unwrap()
    else {
        panic!("expected SwarmPulse");
    };
    assert!(!timed_out_pulse.settled);

    let h_bg = std::sync::Arc::clone(&harness);
    let cfg_bg = cfg.clone();
    let prov_bg = std::sync::Arc::clone(&prov);
    let run_bg = run_str.clone();
    let w1 = cr1.node_cursor.to_string();
    let w2 = cr2.node_cursor.to_string();
    let a1 = "w-cas-1";
    let a2 = "w-cas-2";
    let StateQueryOutput::SwarmPulse(settled_pulse) = run_concurrent_wait(
        &harness,
        &cfg,
        &prov,
        StateQuery::SwarmWait(SwarmWaitReq {
            run: Some(run_str.clone()),
            container: Some("batch".to_owned()),
            timeout_seconds: 5,
        }),
        move || {
            h_bg.execute(&cfg_bg, &prov_bg, swarm_pass_cmd(&run_bg, &w1, a1))
                .unwrap();
            h_bg.execute(&cfg_bg, &prov_bg, swarm_pass_cmd(&run_bg, &w2, a2))
                .unwrap();
        },
    ) else {
        panic!("expected SwarmPulse");
    };
    assert!(settled_pulse.settled);
    assert_eq!(settled_pulse.completed, 2);
    assert_eq!(settled_pulse.active, 0);
    assert_eq!(settled_pulse.ready, 0);

    // 6b. SwarmClaimReq over swarm: container (Task/TaskGate nodes + InProgress task downstream gate).
    let mut claimed_cursors = Vec::new();
    for idx in 1..=4 {
        let worker = format!("w-shard-{idx}");
        let StateCommandOutput::Claim(cr) = harness
            .execute(
                &cfg,
                &prov,
                StateCommand::SwarmClaim(SwarmClaimReq {
                    claim: ClaimReq {
                        run: Some(run_str.clone()),
                        node: None,
                        worker_id: acdd_core::contracts::ids::WorkerId::new(&worker).unwrap(),
                        session_fingerprint: None,
                        force: false,
                        steal_remote: false,
                        worktree: None,
                        detail: Default::default(),
                    },
                    container: Some("shards".to_owned()),
                }),
            )
            .unwrap_or_else(|e| {
                panic!("swarm claim failed at idx={idx} (claimed={claimed_cursors:?}): {e:?}")
            })
        else {
            panic!("expected Claim output for shard step {idx}");
        };
        let cursor_str = cr.node_cursor.to_string();
        claimed_cursors.push(cursor_str.clone());
        harness
            .execute(&cfg, &prov, swarm_pass_cmd(&run_str, &cursor_str, &worker))
            .unwrap();
    }
    assert_eq!(claimed_cursors.len(), 4);
    assert!(
        claimed_cursors.iter().any(|c| c.ends_with(".review")),
        "expected downstream TaskGate claim on InProgress shard tasks: {claimed_cursors:?}"
    );
    let StateQueryOutput::SwarmPulse(shards_settled) =
        acdd_state::usecases::queries::execute_query(
            &cfg,
            harness.reader(),
            &prov,
            StateQuery::SwarmPulse(SwarmPulseReq {
                run: Some(run_str.clone()),
                container: Some("shards".to_owned()),
            }),
        )
        .unwrap()
    else {
        panic!("expected SwarmPulse for shards");
    };
    assert!(shards_settled.settled, "{shards_settled:?}");
    assert_eq!(shards_settled.active, 0);
    assert_eq!(shards_settled.ready, 0);

    // 7. CLI -C <wt> swarm pulse/claim --run <run> & blackboard --action wait --timeout 1 parity.
    let run_acdd_cli = |cwd: &Path, args: &[&str]| -> std::process::Output {
        let mut cmd = std::process::Command::new(env!("CARGO_BIN_EXE_acdd"));
        crate::common::isolate_acdd_env(&mut cmd);
        cmd.current_dir(cwd)
            .args(args)
            .output()
            .expect("run acdd binary")
    };
    let cli_root = tmp_wf.path();
    super::support::init_git_repo_on_branch(cli_root, "dev");
    let cli_start = run_acdd_cli(
        cli_root,
        &[
            "start",
            "--goal",
            "cli swarm test",
            "--workflow",
            ".acdd/workflows/ops.yaml",
            "--in-place",
        ],
    );
    assert!(cli_start.status.success());
    let cli_pulse = run_acdd_cli(
        cli_root,
        &[
            "-C",
            &cli_root.display().to_string(),
            "swarm",
            "pulse",
            "--format",
            "json",
        ],
    );
    assert!(cli_pulse.status.success());
    let pulse_json: serde_json::Value = serde_json::from_slice(&cli_pulse.stdout).unwrap();
    let pulse = pulse_json.get("SwarmPulse").unwrap_or(&pulse_json);
    assert_eq!(pulse["settled"], false, "{pulse_json}");
    let cli_run_id = pulse["run_id"].as_str().unwrap().to_owned();

    let cli_claim = run_acdd_cli(
        cli_root,
        &[
            "-C",
            &cli_root.display().to_string(),
            "swarm",
            "claim",
            "--container",
            "batch",
            "--worker",
            "cli-w1",
            "--run",
            &cli_run_id,
            "--format",
            "json",
        ],
    );
    assert!(
        cli_claim.status.success(),
        "cli swarm claim failed: {}",
        String::from_utf8_lossy(&cli_claim.stderr)
    );
    let cli_bb_wait = run_acdd_cli(
        cli_root,
        &[
            "-C",
            &cli_root.display().to_string(),
            "blackboard",
            "--action",
            "wait",
            "--timeout",
            "1",
            "--run",
            &cli_run_id,
            "--format",
            "json",
        ],
    );
    assert!(cli_bb_wait.status.success());
    let bb_wait_json: serde_json::Value = serde_json::from_slice(&cli_bb_wait.stdout).unwrap();
    let bb_wait = bb_wait_json.get("BlackboardWait").unwrap_or(&bb_wait_json);
    assert_eq!(bb_wait["timed_out"], true, "{bb_wait_json}");
}

#[test]
fn validate_tasks_when_item_true_false_and_first_nonempty_matrix() {
    use acdd_core::ports::CompositeDomainProvider;
    use acdd_spec::types::ValidateReq;
    use acdd_state::usecases::dto::{ClearReq, StartReq, StateCommand, StateCommandOutput};
    use acdd_state::usecases::{StateEngine, StateQuery, StateQueryEngine, StateQueryOutput};
    use std::sync::Arc;

    let tmp = ScopedTempDir::create("acdd-swarm-validate-when").expect("tempdir");
    let root = tmp.path();
    super::support::init_git_repo_on_branch(root, "main");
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

    // Case 1: declared task with empty `acceptance_criteria` (all child gates skipped by `when: item.acceptance_criteria`)
    // passes both `validate` and `start`.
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
    // Case 2: declared task with non-empty `acceptance_criteria` admits `alpha.opt`.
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
    // Case 3: empty declared tasks with `spec.tasks | input.tasks` fallback.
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

    let cfg = super::support::base_engine_config(root);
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

#[test]
fn mixed_save_none_and_mutating_shards_share_gate_level_contention_and_need_call_zero_tree() {
    use acdd_core::contracts::ids::{TreeOid, WorkerId};
    use acdd_core::contracts::schema::SchemaDef;
    use acdd_core::errors::ErrorCode;
    use acdd_core::ports::{
        ActionCapability, CompositeDomainProvider, DomainActionReq, DomainActionResult,
        DomainCapabilities, DomainCheckOutcome, DomainCheckReq, DomainContextReq, DomainProvider,
    };
    use acdd_core::response::Detail;
    use acdd_state::types::SubmitAction;
    use acdd_state::usecases::dto::{
        ClaimReq, ClearReq, NextReq, ShowReq, StartReq, StateCommand, StateCommandOutput,
        SubmitReq, VerifyReq,
    };
    use acdd_state::usecases::{StateEngine, StateQuery, StateQueryEngine, StateQueryOutput};
    use std::sync::Arc;

    struct DummyCallProvider;
    impl DomainProvider for DummyCallProvider {
        fn domain_id(&self) -> &str {
            "dummy"
        }
        fn capabilities(&self) -> DomainCapabilities {
            DomainCapabilities {
                actions: vec![ActionCapability {
                    name: "ping".to_owned(),
                    input_schema: SchemaDef::object(),
                    mutating: false,
                    supports_result_lookup: false,
                }],
                ..Default::default()
            }
        }
        fn run_check(
            &self,
            _check: &str,
            _params: &serde_json::Value,
            _req: &DomainCheckReq,
        ) -> anyhow::Result<DomainCheckOutcome> {
            unreachable!()
        }
        fn provide_context(
            &self,
            _lens: &str,
            _req: &DomainContextReq,
        ) -> anyhow::Result<serde_json::Value> {
            unreachable!()
        }
        fn execute_action(
            &self,
            _action: &str,
            _params: &serde_json::Value,
            _idempotency_key: &str,
            _req: &DomainActionReq,
        ) -> anyhow::Result<DomainActionResult> {
            Ok(DomainActionResult {
                output: serde_json::json!({"ok": true}),
                summary: "ok".to_owned(),
            })
        }
    }

    let tmp = ScopedTempDir::create("acdd-swarm-mixed-save").expect("tempdir");
    let root = tmp.path();
    super::support::init_git_repo_on_branch(root, "main");
    fs::create_dir_all(root.join(".acdd/workflows")).unwrap();
    fs::create_dir_all(root.join("docs/plans")).unwrap();
    fs::create_dir_all(root.join("src")).unwrap();
    fs::write(root.join("src/lib.rs"), "pub fn f() {}\n").unwrap();
    fs::write(
        root.join("acdd.yaml"),
        "adapter_version: 1\nspecs:\n  plans:\n    path: docs/plans/*.md\n",
    )
    .unwrap();
    fs::write(
        root.join("docs/plans/mixed.md"),
        r#"---
id: PL-MIXED
title: Mixed shards
doc_type: plan
status: active
---
### task: alpha
```yaml
task_ref: alpha
target: "Alpha"
scope:
  - src/**
```
### task: bravo
```yaml
task_ref: bravo
target: "Bravo"
scope:
  - src/**
```
"#,
    )
    .unwrap();
    fs::write(
        root.join(".acdd/workflows/mixed.yaml"),
        r#"version: 2
inherit: none
agents:
  worker:
    mode: subagent
gates:
  - id: tasks
    swarm:
      over: spec.tasks
      max_concurrency: 2
      gates:
        - id: first
          agent: worker
          call: dummy.ping
          proof: none
          save: none
          pass: check
        - id: check
          agent: worker
          need: [first]
          proof: none
          save: none
          pass: last
        - id: last
          agent: worker
          proof: none
          save: readonly
"#,
    )
    .unwrap();
    super::support::git_cmd(root, &["add", "."]);
    super::support::git_cmd(root, &["commit", "-m", "seed"]);

    let zero_tree = TreeOid::new("0".repeat(40)).unwrap();
    let mut cfg = super::support::base_engine_config(root);
    cfg.modules.domains.insert("dummy".to_owned(), true);
    let providers = Arc::new(
        CompositeDomainProvider::with_module_flags(
            vec![Arc::new(DummyCallProvider)],
            cfg.modules.domains.clone(),
        )
        .unwrap(),
    );
    let engine = StateEngine::open(cfg.clone(), Arc::clone(&providers)).unwrap();

    // 1. InPlace: alpha claims `first` (save:none+call) and `last` (save:readonly+need).
    //    `alpha.first` stays on TreeOid::zero() across claim/verify/submit.
    //    While `alpha.last` is InProgress, `next` still surfaces `bravo.first`, and both
    //    explicit and automatic `claim` admit `bravo.first` (save:none).
    let StateCommandOutput::Start(started) = engine
        .execute(StateCommand::Start(StartReq {
            spec_path: Some("docs/plans/mixed.md".to_owned()),
            workflow: Some(".acdd/workflows/mixed.yaml".to_owned()),
            in_place: true,
            ..Default::default()
        }))
        .unwrap()
    else {
        unreachable!();
    };
    let run_id = started.run.run_id.to_string();

    let StateCommandOutput::Claim(c_af) = engine
        .execute(StateCommand::Claim(ClaimReq {
            run: Some(run_id.clone()),
            node: Some("alpha.first".to_owned()),
            worker_id: WorkerId::new("w1").unwrap(),
            session_fingerprint: None,
            force: false,
            steal_remote: false,
            worktree: None,
            detail: Detail::Compact,
        }))
        .unwrap()
    else {
        unreachable!();
    };
    assert_eq!(c_af.candidate_tree, zero_tree);
    engine
        .execute(StateCommand::Verify(VerifyReq {
            run: Some(run_id.clone()),
            node: "alpha.first".to_owned(),
            worker_id: Some(WorkerId::new("w1").unwrap()),
            test_target: None,
            claim_revision: Some(c_af.claim_revision),
            worktree: None,
        }))
        .unwrap();
    engine
        .execute(StateCommand::Submit(Box::new(SubmitReq {
            run: Some(run_id.clone()),
            node: "alpha.first".to_owned(),
            action: SubmitAction::Pass,
            worker_id: WorkerId::new("w1").unwrap(),
            claim_revision: Some(c_af.claim_revision),
            worktree: None,
            test_target: None,
            custom_evidence: None,
            rejection_findings: None,
            verified_invariants: Vec::new(),
            summary: None,
            allow_main: false,
        })))
        .unwrap();

    // Also verify `alpha.check` (save: none, need: [first]) stays on zero_tree across claim/verify/submit.
    let StateCommandOutput::Claim(c_ac) = engine
        .execute(StateCommand::Claim(ClaimReq {
            run: Some(run_id.clone()),
            node: Some("alpha.check".to_owned()),
            worker_id: WorkerId::new("w1").unwrap(),
            session_fingerprint: None,
            force: false,
            steal_remote: false,
            worktree: None,
            detail: Detail::Compact,
        }))
        .unwrap()
    else {
        unreachable!();
    };
    assert_eq!(c_ac.candidate_tree, zero_tree);
    engine
        .execute(StateCommand::Verify(VerifyReq {
            run: Some(run_id.clone()),
            node: "alpha.check".to_owned(),
            worker_id: Some(WorkerId::new("w1").unwrap()),
            test_target: None,
            claim_revision: Some(c_ac.claim_revision),
            worktree: None,
        }))
        .unwrap();
    engine
        .execute(StateCommand::Submit(Box::new(SubmitReq {
            run: Some(run_id.clone()),
            node: "alpha.check".to_owned(),
            action: SubmitAction::Pass,
            worker_id: WorkerId::new("w1").unwrap(),
            claim_revision: Some(c_ac.claim_revision),
            worktree: None,
            test_target: None,
            custom_evidence: None,
            rejection_findings: None,
            verified_invariants: Vec::new(),
            summary: None,
            allow_main: false,
        })))
        .unwrap();

    // Enter mutating `alpha.last` (save: readonly).
    engine
        .execute(StateCommand::Claim(ClaimReq {
            run: Some(run_id.clone()),
            node: Some("alpha.last".to_owned()),
            worker_id: WorkerId::new("w1").unwrap(),
            session_fingerprint: None,
            force: false,
            steal_remote: false,
            worktree: None,
            detail: Detail::Compact,
        }))
        .unwrap();

    // `next` must still surface `bravo.first` (save:none) despite overlapping `src/**`.
    let q_engine = StateQueryEngine::open_read_only(cfg.clone(), Arc::clone(&providers)).unwrap();
    let StateQueryOutput::Next(next) = q_engine
        .query(StateQuery::Next(NextReq {
            run: Some(run_id.clone()),
            limit: None,
        }))
        .unwrap()
    else {
        unreachable!();
    };
    assert!(
        next.ready_cursors.iter().any(|c| c == "bravo.first"),
        "expected bravo.first in ready_cursors, got {:?}",
        next.ready_cursors
    );

    // Automatic `claim` (node: None) admits `bravo.first`!
    let StateCommandOutput::Claim(c_bf) = engine
        .execute(StateCommand::Claim(ClaimReq {
            run: Some(run_id.clone()),
            node: None,
            worker_id: WorkerId::new("w2").unwrap(),
            session_fingerprint: None,
            force: false,
            steal_remote: false,
            worktree: None,
            detail: Detail::Compact,
        }))
        .unwrap()
    else {
        unreachable!();
    };
    assert_eq!(c_bf.node_cursor.to_string(), "bravo.first");
    assert_eq!(c_bf.candidate_tree, zero_tree);

    engine
        .execute(StateCommand::Clear(ClearReq {
            run: Some(run_id),
            reason: Some("inplace done".to_owned()),
            force: false,
            purge: false,
        }))
        .unwrap();

    // 2. Worktree + Managed: `alpha.first` (save:none) stays on shared run checkout
    //    (parent_task.worktree == None), while `alpha.last` (save:readonly) creates & binds
    //    the managed shard worktree `.worktrees/<run>-alpha`.
    let StateCommandOutput::Start(wt_started) = engine
        .execute(StateCommand::Start(StartReq {
            spec_path: Some("docs/plans/mixed.md".to_owned()),
            workflow: Some(".acdd/workflows/mixed.yaml".to_owned()),
            worktree: true,
            ..Default::default()
        }))
        .unwrap()
    else {
        unreachable!();
    };
    let wt_run = wt_started.run.run_id.to_string();
    let StateCommandOutput::Claim(wt_af) = engine
        .execute(StateCommand::Claim(ClaimReq {
            run: Some(wt_run.clone()),
            node: Some("alpha.first".to_owned()),
            worker_id: WorkerId::new("w1").unwrap(),
            session_fingerprint: None,
            force: false,
            steal_remote: false,
            worktree: None,
            detail: Detail::Compact,
        }))
        .unwrap()
    else {
        unreachable!();
    };
    assert_eq!(
        wt_af.worktree,
        wt_started.run.worktree.as_deref().unwrap(),
        "save:none must use shared run checkout"
    );
    let StateQueryOutput::Show(show_alpha) = q_engine
        .query(StateQuery::Show(ShowReq {
            run: Some(wt_run.clone()),
            node: Some("alpha".to_owned()),
            artifact: None,
            include_profile: false,
        }))
        .unwrap()
    else {
        unreachable!();
    };
    assert_eq!(
        show_alpha.node.as_ref().and_then(|n| n.worktree.as_deref()),
        None,
        "save:none must leave parent task worktree provisional (None)"
    );
    engine
        .execute(StateCommand::Verify(VerifyReq {
            run: Some(wt_run.clone()),
            node: "alpha.first".to_owned(),
            worker_id: Some(WorkerId::new("w1").unwrap()),
            test_target: None,
            claim_revision: Some(wt_af.claim_revision),
            worktree: None,
        }))
        .unwrap();
    engine
        .execute(StateCommand::Submit(Box::new(SubmitReq {
            run: Some(wt_run.clone()),
            node: "alpha.first".to_owned(),
            action: SubmitAction::Pass,
            worker_id: WorkerId::new("w1").unwrap(),
            claim_revision: Some(wt_af.claim_revision),
            worktree: None,
            test_target: None,
            custom_evidence: None,
            rejection_findings: None,
            verified_invariants: Vec::new(),
            summary: None,
            allow_main: false,
        })))
        .unwrap();
    let StateCommandOutput::Claim(wt_ac) = engine
        .execute(StateCommand::Claim(ClaimReq {
            run: Some(wt_run.clone()),
            node: Some("alpha.check".to_owned()),
            worker_id: WorkerId::new("w1").unwrap(),
            session_fingerprint: None,
            force: false,
            steal_remote: false,
            worktree: None,
            detail: Detail::Compact,
        }))
        .unwrap()
    else {
        unreachable!();
    };
    engine
        .execute(StateCommand::Verify(VerifyReq {
            run: Some(wt_run.clone()),
            node: "alpha.check".to_owned(),
            worker_id: Some(WorkerId::new("w1").unwrap()),
            test_target: None,
            claim_revision: Some(wt_ac.claim_revision),
            worktree: None,
        }))
        .unwrap();
    engine
        .execute(StateCommand::Submit(Box::new(SubmitReq {
            run: Some(wt_run.clone()),
            node: "alpha.check".to_owned(),
            action: SubmitAction::Pass,
            worker_id: WorkerId::new("w1").unwrap(),
            claim_revision: Some(wt_ac.claim_revision),
            worktree: None,
            test_target: None,
            custom_evidence: None,
            rejection_findings: None,
            verified_invariants: Vec::new(),
            summary: None,
            allow_main: false,
        })))
        .unwrap();
    let StateCommandOutput::Claim(wt_al) = engine
        .execute(StateCommand::Claim(ClaimReq {
            run: Some(wt_run.clone()),
            node: Some("alpha.last".to_owned()),
            worker_id: WorkerId::new("w1").unwrap(),
            session_fingerprint: None,
            force: false,
            steal_remote: false,
            worktree: None,
            detail: Detail::Compact,
        }))
        .unwrap()
    else {
        unreachable!();
    };
    assert!(
        wt_al.worktree.ends_with("-alpha"),
        "mutating boundary must create managed shard worktree, got {}",
        wt_al.worktree
    );
    engine
        .execute(StateCommand::Clear(ClearReq {
            run: Some(wt_run),
            reason: Some("worktree done".to_owned()),
            force: false,
            purge: false,
        }))
        .unwrap();

    // 3. Both directions of mixed `save` policies + closing `save: none` + stale predecessor rejection:
    //    `baseline` (save: readonly) -> `check` (save: none, need: [baseline]) -> `done` (closing save: none).
    fs::write(
        root.join(".acdd/workflows/mixed-inverse.yaml"),
        r#"version: 2
inherit: none
agents:
  worker:
    mode: subagent
gates:
  - id: tasks
    swarm:
      over: spec.tasks
      gates:
        - id: baseline
          agent: worker
          proof: none
          save: readonly
          pass: check
        - id: check
          agent: worker
          need: [baseline]
          proof: none
          save: none
          pass: done
        - id: done
          agent: worker
          proof: none
          save: none
"#,
    )
    .unwrap();
    super::support::git_cmd(root, &["add", ".acdd/workflows/mixed-inverse.yaml"]);
    super::support::git_cmd(root, &["commit", "-m", "add mixed-inverse workflow"]);

    let StateCommandOutput::Start(inv_started) = engine
        .execute(StateCommand::Start(StartReq {
            spec_path: Some("docs/plans/mixed.md".to_owned()),
            workflow: Some(".acdd/workflows/mixed-inverse.yaml".to_owned()),
            in_place: true,
            ..Default::default()
        }))
        .unwrap()
    else {
        unreachable!();
    };
    let inv_run = inv_started.run.run_id.to_string();

    // Claim, verify, submit `alpha.baseline` (save: readonly -> non-zero accepted_tree).
    let StateCommandOutput::Claim(c_base) = engine
        .execute(StateCommand::Claim(ClaimReq {
            run: Some(inv_run.clone()),
            node: Some("alpha.baseline".to_owned()),
            worker_id: WorkerId::new("w1").unwrap(),
            session_fingerprint: None,
            force: false,
            steal_remote: false,
            worktree: None,
            detail: Detail::Compact,
        }))
        .unwrap()
    else {
        unreachable!();
    };
    assert_ne!(c_base.candidate_tree, zero_tree);
    engine
        .execute(StateCommand::Verify(VerifyReq {
            run: Some(inv_run.clone()),
            node: "alpha.baseline".to_owned(),
            worker_id: Some(WorkerId::new("w1").unwrap()),
            test_target: None,
            claim_revision: Some(c_base.claim_revision),
            worktree: None,
        }))
        .unwrap();
    engine
        .execute(StateCommand::Submit(Box::new(SubmitReq {
            run: Some(inv_run.clone()),
            node: "alpha.baseline".to_owned(),
            action: SubmitAction::Pass,
            worker_id: WorkerId::new("w1").unwrap(),
            claim_revision: Some(c_base.claim_revision),
            worktree: None,
            test_target: None,
            custom_evidence: None,
            rejection_findings: None,
            verified_invariants: Vec::new(),
            summary: None,
            allow_main: false,
        })))
        .unwrap();

    // Claim `alpha.check` (save: none, need: [baseline]): stays on zero_tree.
    let StateCommandOutput::Claim(c_chk) = engine
        .execute(StateCommand::Claim(ClaimReq {
            run: Some(inv_run.clone()),
            node: Some("alpha.check".to_owned()),
            worker_id: WorkerId::new("w1").unwrap(),
            session_fingerprint: None,
            force: false,
            steal_remote: false,
            worktree: None,
            detail: Detail::Compact,
        }))
        .unwrap()
    else {
        unreachable!();
    };
    assert_eq!(c_chk.candidate_tree, zero_tree);
    engine
        .execute(StateCommand::Verify(VerifyReq {
            run: Some(inv_run.clone()),
            node: "alpha.check".to_owned(),
            worker_id: Some(WorkerId::new("w1").unwrap()),
            test_target: None,
            claim_revision: Some(c_chk.claim_revision),
            worktree: None,
        }))
        .unwrap();

    // Edit admitted file `src/lib.rs` after `alpha.baseline` was accepted;
    // submitting `alpha.check` (save: none) must fail closed with TaskCandidateMismatch
    // and mark `alpha.baseline` stale!
    fs::write(root.join("src/lib.rs"), "pub fn f() -> i32 { 42 }\n").unwrap();
    let stale_err = engine
        .execute(StateCommand::Submit(Box::new(SubmitReq {
            run: Some(inv_run.clone()),
            node: "alpha.check".to_owned(),
            action: SubmitAction::Pass,
            worker_id: WorkerId::new("w1").unwrap(),
            claim_revision: Some(c_chk.claim_revision),
            worktree: None,
            test_target: None,
            custom_evidence: None,
            rejection_findings: None,
            verified_invariants: Vec::new(),
            summary: None,
            allow_main: false,
        })))
        .unwrap_err();
    assert_eq!(stale_err.code, ErrorCode::TaskCandidateMismatch);

    // Restore `src/lib.rs`, reopen stale `alpha.baseline`, and re-run `alpha.baseline` -> `alpha.check` -> closing `alpha.done` (save: none).
    fs::write(root.join("src/lib.rs"), "pub fn f() {}\n").unwrap();
    engine
        .execute(StateCommand::Reopen(acdd_state::usecases::dto::ReopenReq {
            run: Some(inv_run.clone()),
            node: "alpha.baseline".to_owned(),
            reason: Some("re-baseline after restoring src/lib.rs".to_owned()),
            cascade: false,
        }))
        .unwrap();
    let StateCommandOutput::Claim(c_base2) = engine
        .execute(StateCommand::Claim(ClaimReq {
            run: Some(inv_run.clone()),
            node: Some("alpha.baseline".to_owned()),
            worker_id: WorkerId::new("w1").unwrap(),
            session_fingerprint: None,
            force: false,
            steal_remote: false,
            worktree: None,
            detail: Detail::Compact,
        }))
        .unwrap()
    else {
        unreachable!();
    };
    engine
        .execute(StateCommand::Verify(VerifyReq {
            run: Some(inv_run.clone()),
            node: "alpha.baseline".to_owned(),
            worker_id: Some(WorkerId::new("w1").unwrap()),
            test_target: None,
            claim_revision: Some(c_base2.claim_revision),
            worktree: None,
        }))
        .unwrap();
    engine
        .execute(StateCommand::Submit(Box::new(SubmitReq {
            run: Some(inv_run.clone()),
            node: "alpha.baseline".to_owned(),
            action: SubmitAction::Pass,
            worker_id: WorkerId::new("w1").unwrap(),
            claim_revision: Some(c_base2.claim_revision),
            worktree: None,
            test_target: None,
            custom_evidence: None,
            rejection_findings: None,
            verified_invariants: Vec::new(),
            summary: None,
            allow_main: false,
        })))
        .unwrap();
    let StateCommandOutput::Claim(c_chk2) = engine
        .execute(StateCommand::Claim(ClaimReq {
            run: Some(inv_run.clone()),
            node: Some("alpha.check".to_owned()),
            worker_id: WorkerId::new("w1").unwrap(),
            session_fingerprint: None,
            force: true,
            steal_remote: false,
            worktree: None,
            detail: Detail::Compact,
        }))
        .unwrap()
    else {
        unreachable!();
    };
    assert_eq!(c_chk2.candidate_tree, zero_tree);
    engine
        .execute(StateCommand::Verify(VerifyReq {
            run: Some(inv_run.clone()),
            node: "alpha.check".to_owned(),
            worker_id: Some(WorkerId::new("w1").unwrap()),
            test_target: None,
            claim_revision: Some(c_chk2.claim_revision),
            worktree: None,
        }))
        .unwrap();
    engine
        .execute(StateCommand::Submit(Box::new(SubmitReq {
            run: Some(inv_run.clone()),
            node: "alpha.check".to_owned(),
            action: SubmitAction::Pass,
            worker_id: WorkerId::new("w1").unwrap(),
            claim_revision: Some(c_chk2.claim_revision),
            worktree: None,
            test_target: None,
            custom_evidence: None,
            rejection_findings: None,
            verified_invariants: Vec::new(),
            summary: None,
            allow_main: false,
        })))
        .unwrap();
    let StateCommandOutput::Claim(c_done) = engine
        .execute(StateCommand::Claim(ClaimReq {
            run: Some(inv_run.clone()),
            node: Some("alpha.done".to_owned()),
            worker_id: WorkerId::new("w1").unwrap(),
            session_fingerprint: None,
            force: false,
            steal_remote: false,
            worktree: None,
            detail: Detail::Compact,
        }))
        .unwrap()
    else {
        unreachable!();
    };
    assert_eq!(
        c_done.candidate_tree, zero_tree,
        "closing save: none gate with mutating sibling must stay on zero_tree"
    );
    let _ = ErrorCode::TaskScopeConflict;
}
