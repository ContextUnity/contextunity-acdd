use super::{
    complete_sub_container, setup_swarm_test_repo, start_in_mem_run, swarm_claim_cmd,
    swarm_pass_cmd, swarm_reject_cmd,
};
use acdd_core::contracts::ids::{NodeCursor, RunId};
use acdd_core::errors::ErrorCode;
use acdd_core::fs::temp::ScopedTempDir;
use acdd_core::ports::CompositeDomainProvider;
use acdd_state::harness::RunHarness;
use acdd_state::machine::schedule::compute_schedule_with_specs;
use acdd_state::types::{ClaimOutcome, NodeKind, NodeStatus, RunStatus, ValidatedObservations};
use acdd_state::usecases::dto::StateCommandOutput;
use std::fs;

#[test]
fn nested_container_barrier_reset_and_multilevel_completion() {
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
    let cfg = super::super::support::base_engine_config(&root);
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
    complete_sub_container(&harness, &cfg, &provider, &run_str, "");

    // Fail `checks.a` and `checks.b` -> `checks` barrier fires, resetting `checks.sub` and children.
    for (cursor, worker) in [("checks.a", "wa"), ("checks.b", "wb")] {
        harness
            .execute(
                &cfg,
                &provider,
                swarm_claim_cmd(&run_str, Some(cursor), worker),
            )
            .unwrap();
    }
    for (cursor, worker) in [("checks.a", "wa"), ("checks.b", "wb")] {
        harness
            .execute(&cfg, &provider, swarm_reject_cmd(&run_str, cursor, worker))
            .unwrap();
    }

    let snap = harness.reader().load_run_graph(&run_id).unwrap().unwrap();
    assert_eq!(
        snap.nodes
            .iter()
            .find(|n| n.node_id.as_str() == "root:checks.sub")
            .unwrap()
            .status,
        NodeStatus::Ready
    );
    assert_eq!(
        snap.nodes
            .iter()
            .find(|n| n.node_id.as_str() == "root:checks.sub.x")
            .unwrap()
            .status,
        NodeStatus::Ready
    );
    assert_eq!(
        snap.nodes
            .iter()
            .find(|n| n.node_id.as_str() == "root:checks.sub.y")
            .unwrap()
            .status,
        NodeStatus::Pending
    );

    // Round 2: pass `checks.a`, `checks.b`, `checks.sub.x`, then `checks.sub.y` -> multi-level completion.
    for (cursor, worker) in [("checks.a", "wa2"), ("checks.b", "wb2")] {
        harness
            .execute(
                &cfg,
                &provider,
                swarm_claim_cmd(&run_str, Some(cursor), worker),
            )
            .unwrap();
        harness
            .execute(&cfg, &provider, swarm_pass_cmd(&run_str, cursor, worker))
            .unwrap();
    }
    complete_sub_container(&harness, &cfg, &provider, &run_str, "2");

    let snap_done = harness.reader().load_run_graph(&run_id).unwrap().unwrap();
    for (node_id, expected) in [
        ("root:checks.sub", NodeStatus::Completed),
        ("root:checks", NodeStatus::Completed),
        ("root:done", NodeStatus::Ready),
    ] {
        assert_eq!(
            snap_done
                .nodes
                .iter()
                .find(|n| n.node_id.as_str() == node_id)
                .unwrap()
                .status,
            expected,
            "{node_id}"
        );
    }
}

#[test]
fn nested_container_inflight_wait_window_promotion_barrier_and_escalation() {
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
    let cfg = super::super::support::base_engine_config(&root);
    let provider = CompositeDomainProvider::default();

    let run_id = start_in_mem_run(
        &harness,
        &cfg,
        &provider,
        ".acdd/workflows/nested-edge.yaml",
        "nested container edges",
    );
    let run_str = run_id.to_string();

    harness
        .execute(
            &cfg,
            &provider,
            swarm_claim_cmd(&run_str, Some("checks.sub.x"), "wx"),
        )
        .unwrap();
    let snap_mid = harness.reader().load_run_graph(&run_id).unwrap().unwrap();
    let sched_mid =
        compute_schedule_with_specs(&snap_mid, &ValidatedObservations::default(), None).unwrap();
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
            .find(|n| n.node_id.as_str() == "root:checks.sub.x")
            .unwrap()
            .status,
        NodeStatus::InProgress
    );
    assert_eq!(
        snap_parked
            .nodes
            .iter()
            .find(|n| n.node_id.as_str() == "root:checks.a")
            .unwrap()
            .status,
        NodeStatus::Pending
    );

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
            .find(|n| n.node_id.as_str() == "root:checks")
            .unwrap()
            .cycle_count,
        1
    );
    assert_eq!(
        snap_r2
            .nodes
            .iter()
            .find(|n| n.node_id.as_str() == "root:checks.sub")
            .unwrap()
            .status,
        NodeStatus::Ready
    );
    assert_eq!(
        snap_r2
            .nodes
            .iter()
            .find(|n| n.node_id.as_str() == "root:checks.sub.x")
            .unwrap()
            .status,
        NodeStatus::Ready
    );
    assert_eq!(
        snap_r2
            .nodes
            .iter()
            .find(|n| n.node_id.as_str() == "root:checks.a")
            .unwrap()
            .status,
        NodeStatus::Ready
    );
    assert_eq!(
        snap_r2
            .nodes
            .iter()
            .find(|n| n.node_id.as_str() == "root:checks.b")
            .unwrap()
            .status,
        NodeStatus::Pending
    );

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
            .find(|n| n.node_id.as_str() == "root:checks.sub")
            .unwrap()
            .status,
        NodeStatus::Completed
    );
    assert_eq!(
        snap_promoted
            .nodes
            .iter()
            .find(|n| n.node_id.as_str() == "root:checks.b")
            .unwrap()
            .status,
        NodeStatus::Ready
    );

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

    // Run 2: Escalation when `checks.sub` completes last after `checks.a` parked on exhausted attempt.
    let harness2 = RunHarness::in_memory().unwrap();
    let run2_id = start_in_mem_run(
        &harness2,
        &cfg,
        &provider,
        ".acdd/workflows/nested-edge.yaml",
        "nested container escalation",
    );
    let run2_str = run2_id.to_string();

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
            .find(|n| n.node_id.as_str() == "root:checks")
            .unwrap()
            .status,
        NodeStatus::Escalated
    );
    assert_eq!(
        snap_esc
            .nodes
            .iter()
            .find(|n| n.node_id.as_str() == "root:checks.sub")
            .unwrap()
            .status,
        NodeStatus::Completed
    );
    assert_eq!(
        snap_esc
            .nodes
            .iter()
            .find(|n| n.node_id.as_str() == "root:checks.b")
            .unwrap()
            .status,
        NodeStatus::Cancelled
    );
    let sched =
        compute_schedule_with_specs(&snap_esc, &ValidatedObservations::default(), None).unwrap();
    assert!(
        sched.ready_root_nodes.is_empty(),
        "escalated container must leave zero ready_root_nodes: {:?}",
        sched.ready_root_nodes
    );

    // Run 3: Escalated parallel barrier settles nested `Container` grandchildren to `Cancelled`
    // and closes active claims.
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
    for nid in ["root:checks.sub", "root:checks.sub.x", "root:checks.sub.y"] {
        assert_eq!(
            snap3
                .nodes
                .iter()
                .find(|n| n.node_id.as_str() == nid)
                .unwrap()
                .status,
            NodeStatus::Cancelled,
            "{nid}"
        );
    }
    assert!(snap3
        .claims
        .iter()
        .all(|c| c.outcome != ClaimOutcome::Active));
}

#[test]
fn nested_container_max_concurrency_and_scope_conflict_bidirectional() {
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
    super::super::support::init_git_repo_on_branch(&root, "main");
    fs::create_dir_all(root.join(".acdd/workflows")).unwrap();
    fs::write(root.join(".acdd/workflows/cap1.yaml"), wf).unwrap();
    fs::write(root.join(".acdd/workflows/cap2.yaml"), wf_cap2).unwrap();

    let h1 = RunHarness::in_memory().unwrap();
    let cfg = super::super::support::base_engine_config(&root);
    let provider = CompositeDomainProvider::default();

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
fn nested_swarm_in_parallel_detects_scope_conflict_and_promotes_top_level_swarm() {
    let (_tmp, cfg, provider) = setup_swarm_test_repo("wave3-r4-par-nested-swarm");
    let root = _tmp.path();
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
    assert_eq!(overlap_err.code, ErrorCode::TaskScopeConflict);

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
            .find(|n| n.node_id.as_str() == "root:par_box")
            .unwrap()
            .status,
        NodeStatus::Completed
    );
    let top_shard_gate = g5_mid
        .nodes
        .iter()
        .find(|n| {
            n.kind == NodeKind::Gate && n.task_ref.is_some() && n.gate_id.as_str() == "top_swarm"
        })
        .unwrap();
    let top_cursor = NodeCursor::from_node_id(top_shard_gate.node_id.as_str())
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
}
