use acdd_core::config::load_adapter;
use acdd_core::errors::ErrorCode;
use acdd_core::format::sha256_hex;
use acdd_core::fs::ScopedTempDir;
use acdd_core::ids::{RunId, TaskRef};
use acdd_core::path_policy::WorkspacePathPolicy;
use acdd_core::swarm::{
    BlackboardRecipient, BlackboardWaitReq, NamespaceRoot, SwarmPulseResp,
};
use acdd_core::{
    AgentReuseMode, AgentReusePolicy, GateMode, SwarmDef, SwarmSupervisorDef, WithSource,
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
use acdd_state::git_ops::worktree::{create_run_worktree, create_task_worktree, CreateWorktreeReq};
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

    let backend = SqliteStateBackend::open(&db_path).expect("migrate v3 -> v4");
    assert_eq!(backend.read_meta().expect("meta").schema_version, 4);
    assert_eq!(schema::CURRENT_SCHEMA_VERSION, 4);
    drop(backend);

    // Reopen idempotently at v4.
    let backend2 = SqliteStateBackend::open(&db_path).expect("idempotent v4 reopen");
    assert_eq!(backend2.read_meta().expect("meta2").schema_version, 4);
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

    let run_wt = create_run_worktree(&CreateWorktreeReq {
        primary_worktree: primary.clone(),
        worktree_path: tmp.path().join("run-wt"),
        branch_name: "milestone/ac005-repack".to_owned(),
        base_ref: "main".to_owned(),
        copy_uncommitted_paths: vec![],
    })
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
    super::support::git_cmd(&run_wt.worktree, &["commit", "-m", "acdd(polish): refine t1"]);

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
    let spec_md = "# AC-005\nSee [foo](foo.md) and [bar](../bar.md).\n";
    fs::write(primary.join("docs/milestones/AC-005.md"), spec_md).unwrap();
    super::support::git_cmd(&primary, &["add", "."]);
    super::support::git_cmd(&primary, &["commit", "-m", "seed docs"]);

    let run_wt = create_run_worktree(&CreateWorktreeReq {
        primary_worktree: primary.clone(),
        worktree_path: tmp.path().join("run-wt"),
        branch_name: "milestone/ac005-arch".to_owned(),
        base_ref: "main".to_owned(),
        copy_uncommitted_paths: vec![],
    })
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
    assert!(!run_wt.worktree.join("docs/milestones/archive/AC-005.md").exists());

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

    let archived = fs::read_to_string(run_wt.worktree.join("docs/milestones/archive/AC-005.md")).unwrap();
    assert!(archived.contains("[foo](../foo.md)"), "{archived}");
    assert!(archived.contains("[bar](../../bar.md)"), "{archived}");

    let roadmap = fs::read_to_string(run_wt.worktree.join("ROADMAP.md")).unwrap();
    assert!(roadmap.contains("(docs/milestones/archive/AC-005.md)"), "{roadmap}");

    let sibling = fs::read_to_string(run_wt.worktree.join("docs/milestones/AC-006.md")).unwrap();
    assert!(sibling.contains("(archive/AC-005.md)"), "{sibling}");
}
