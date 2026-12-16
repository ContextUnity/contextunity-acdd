use super::{
    run_concurrent_wait, setup_swarm_test_repo, start_in_mem_run, swarm_claim_cmd, swarm_pass_cmd,
    swarm_reject_cmd,
};
use acdd_core::contracts::ids::{RunId, RunName, WorkerId};
use acdd_core::errors::ErrorCode;
use acdd_core::fs::ScopedTempDir;
use acdd_core::ports::{
    CompositeDomainProvider, DomainActionReq, DomainActionResult, DomainCapabilities,
    DomainCheckOutcome, DomainCheckReq, DomainContextReq, DomainProvider,
};
use acdd_core::{BlackboardRecipient, BlackboardWaitReq};
use acdd_state::harness::RunHarness;
use acdd_state::store::sqlite::SqliteStateReader;
use acdd_state::types::{BlackboardListReq, BlackboardTopic};
use acdd_state::usecases::dto::{
    BlackboardPostReq, BlackboardReadReq, BlackboardWaitQueryReq, ClaimReq, StartReq, StateCommand,
    StateCommandOutput, StateQuery, StateQueryOutput, SwarmClaimReq, SwarmPulseReq, SwarmWaitReq,
};
use acdd_state::usecases::StateEngine;
use acdd_state::usecases::StateQueryEngine;
use std::fs;
use std::path::Path;
use std::sync::Arc;

#[test]
fn peer_blackboard_mentions_nested_coordinator_thread_and_wait_matrix() {
    let harness = Arc::new(RunHarness::in_memory().unwrap());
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
    let cfg = super::super::support::base_engine_config(tmp.path());
    let prov =
        Arc::new(CompositeDomainProvider::with_module_flags(vec![], Default::default()).unwrap());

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
    let h_bg = Arc::clone(&harness);
    let cfg_bg = cfg.clone();
    let prov_bg = Arc::clone(&prov);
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

    // 5b. `swarm:` Container (`tasks#0`) resolves `@coordinator` and `--thread-id tasks` on wait.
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
            StateCommand::Start(StartReq {
                spec_path: None,
                spec_paths: Vec::new(),
                goal: Some("swarm container coord".to_owned()),
                run_name: Some(RunName::new("swarm-coord-bb").unwrap()),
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

    // 5c. `swarm.supervisor` wakeups emit container-scoped `@agent:<agent>@<container_node_id>`.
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

    // 6. Recipient-aware notification across separate StateEngine handles (CLI <-> MCP boundary).
    let disk_tmp = ScopedTempDir::create("contextunity-test-bb-xproc").unwrap();
    let disk_root = disk_tmp.path();
    super::super::support::init_git_repo_on_branch(disk_root, "main");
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
    let disk_cfg = super::super::support::base_engine_config(disk_root);
    let disk_prov = Arc::new(CompositeDomainProvider::default());
    let mcp_engine = StateEngine::open(disk_cfg.clone(), Arc::clone(&disk_prov)).unwrap();
    let cli_engine = StateEngine::open(disk_cfg.clone(), Arc::clone(&disk_prov)).unwrap();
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
    let mcp_reader = SqliteStateReader::new(disk_cfg.resolved_state_db_path().0);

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

    let harness = Arc::new(RunHarness::in_memory().unwrap());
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
    let cfg = super::super::support::base_engine_config(tmp_wf.path());
    let prov = Arc::new(
        CompositeDomainProvider::with_module_flags(
            vec![Arc::new(HealthProvider)],
            [("ops".to_owned(), true)].into_iter().collect(),
        )
        .unwrap(),
    );

    // 1. Read-only StateQueryEngine on missing DB does not create any file.
    let tmp = ScopedTempDir::create("acdd-swarm-ro-").unwrap();
    let ro_cfg = super::super::support::base_engine_config(tmp.path());
    let ro_engine = StateQueryEngine::open_read_only(ro_cfg, Arc::clone(&prov)).unwrap();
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

    // 3. Unmaterialized Pending swarm: container reports settled: false.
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
                        worker_id: WorkerId::new("w-cas-1").unwrap(),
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
                        worker_id: WorkerId::new("w-cas-2").unwrap(),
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

    let h_bg = Arc::clone(&harness);
    let cfg_bg = cfg.clone();
    let prov_bg = Arc::clone(&prov);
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

    // 6b. SwarmClaimReq over swarm: container.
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
                        worker_id: WorkerId::new(&worker).unwrap(),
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
    super::super::support::init_git_repo_on_branch(cli_root, "dev");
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
fn swarm_supervisor_wakes_on_escalated_not_false_wake_on_pass() {
    let (tmp, cfg, provider) = setup_swarm_test_repo("wave3-r2-sup-esc");
    let root = tmp.path();
    std::fs::write(
        root.join("docs/milestones/AC-994.md"),
        "---\nid: AC-994\ntitle: Sup Esc\nstatus: active\n---\n",
    )
    .unwrap();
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
    // Re-claiming and passing `0.build` must NOT false-wake `reject`.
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
        .list_blackboard(&RunId::new(&run3).unwrap(), &BlackboardListReq::default())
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
    // Exhaust `0.review` max_attempts=2 -> Escalated wakes supervisor.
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
        .list_blackboard(&RunId::new(&run3).unwrap(), &BlackboardListReq::default())
        .unwrap();
    let esc_wakes: Vec<_> = bb_esc
        .items
        .iter()
        .filter(|b| b.author == "swarm-supervisor")
        .collect();
    assert_eq!(esc_wakes.len(), 2);
}
