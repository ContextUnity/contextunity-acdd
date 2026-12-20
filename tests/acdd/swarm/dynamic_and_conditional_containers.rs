use super::{
    setup_swarm_test_repo, start_in_mem_run, swarm_claim_cmd, swarm_pass_cmd, swarm_reject_cmd,
};
use acdd_core::contracts::ids::{NodeCursor, RunId, RunName, TaskRef, WorkerId};
use acdd_core::fs::temp::ScopedTempDir;
use acdd_core::ports::CompositeDomainProvider;
use acdd_core::WithSource;
use acdd_state::harness::RunHarness;
use acdd_state::machine::graph::{is_post_task_root_node, is_pre_task_root_node};
use acdd_state::types::{
    ArtifactKind, IsolationMode, NodeKind, NodeStatus, RunGraphSnapshot, RunStatus, SubmitAction,
};
use acdd_state::usecases::dto::{StartReq, StateCommand, StateCommandOutput, SubmitReq, SyncReq};
use acdd_state::usecases::StateEngineConfig;
use serde_json::json;

#[test]
fn dynamic_swarm_materialization_seq_order_and_count_isolation() {
    let (tmp, cfg, provider) = setup_swarm_test_repo("wave3-r2-seq-order");
    let root = tmp.path();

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

    // `over: { count: 1 }` must NOT greedily capture `spec.tasks` even when spec declares tasks.
    let mut count_prof = RunHarness::canonical_machine_profile(IsolationMode::InPlace);
    count_prof.gates.retain(|g| g.swarm.is_some());
    count_prof.gates[0].swarm.as_mut().unwrap().over = WithSource::Count { count: 1 };
    let snap_count = acdd_state::machine::build_initial_run_graph(
        &count_prof,
        &acdd_state::machine::BuildGraphInput {
            run_id: RunId::new("run-count-2a").unwrap(),
            run_name: RunName::new("count-2a").unwrap(),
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
            trace_id: "1".repeat(32).parse().expect("valid trace id"),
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
            .any(|n| n.node_id.as_str().starts_with("task:0:") && n.status == NodeStatus::Ready),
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
        .find(|n| n.node_id.as_str() == "root:final_gate")
        .unwrap();
    let s1_gate = snap_after_plan
        .nodes
        .iter()
        .find(|n| n.node_id.as_str() == "task:s1:check")
        .unwrap();
    let s0_task = snap_after_plan
        .nodes
        .iter()
        .find(|n| n.node_id.as_str() == "task:s0")
        .unwrap();
    let s1_task = snap_after_plan
        .nodes
        .iter()
        .find(|n| n.node_id.as_str() == "task:s1")
        .unwrap();
    assert!(
        final_node.seq_order > s1_gate.seq_order,
        "final_gate seq_order ({}) must exceed dynamic shard seq_order ({})",
        final_node.seq_order,
        s1_gate.seq_order
    );
    assert!(is_post_task_root_node(&snap_after_plan, final_node));
    assert_eq!(s0_task.status, NodeStatus::Completed);
    assert_eq!(s1_task.status, NodeStatus::Ready);
    assert_eq!(s1_gate.status, NodeStatus::Ready);
    assert!(snap_after_plan
        .dependencies
        .iter()
        .any(|d| d.task_ref.as_str() == "s1" && d.depends_on_ref.as_str() == "s0" && d.satisfied));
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
}

#[test]
fn leaf_swarm_and_terminal_swarm_activation_contracts() {
    let (tmp, cfg, provider) = setup_swarm_test_repo("wave3-r4-leaf-term");
    let root = tmp.path();

    // 1. Leaf `swarm:` with container `pass:`/`fail:`.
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
            .find(|n| n.node_id.as_str() == "task:0:poll")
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
            .find(|n| n.node_id.as_str() == "root:triage")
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

    // 2. Pre-task `when: !spec.tasks` skip activates `swarm:` container at Start and terminal `pass: None` completes run.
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
            .find(|n| n.node_id.as_str() == "root:blueprint")
            .unwrap()
            .status,
        NodeStatus::Completed
    );
    assert_eq!(
        g2_start
            .nodes
            .iter()
            .find(|n| n.node_id.as_str() == "task:T-01:build")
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
}

struct ContainerFx {
    tmp: ScopedTempDir,
    cfg: StateEngineConfig,
    provider: CompositeDomainProvider,
}

impl ContainerFx {
    fn new() -> Self {
        let (tmp, cfg, provider) = setup_swarm_test_repo("wave3-r4-mid-container");
        Self { tmp, cfg, provider }
    }

    fn write(&self, rel: &str, content: &str) {
        std::fs::write(self.tmp.path().join(rel), content).unwrap();
    }

    /// Writes `.acdd/workflows/<file>` and starts an in-memory run on it.
    fn start(&self, file: &str, yaml: &str, goal: &str) -> (RunHarness, String) {
        let workflow = format!(".acdd/workflows/{file}");
        self.write(&workflow, yaml);
        let h = RunHarness::in_memory().unwrap();
        let run = start_in_mem_run(&h, &self.cfg, &self.provider, &workflow, goal)
            .as_str()
            .to_owned();
        (h, run)
    }

    fn exec(&self, h: &RunHarness, cmd: StateCommand) -> StateCommandOutput {
        h.execute(&self.cfg, &self.provider, cmd).unwrap()
    }

    fn claim(&self, h: &RunHarness, run: &str, cursor: &str, worker: &str) -> StateCommandOutput {
        self.exec(h, swarm_claim_cmd(run, Some(cursor), worker))
    }

    fn claim_pass(&self, h: &RunHarness, run: &str, cursor: &str, worker: &str) {
        self.claim(h, run, cursor, worker);
        self.exec(h, swarm_pass_cmd(run, cursor, worker));
    }
}

fn run_graph(h: &RunHarness, run: &str) -> RunGraphSnapshot {
    h.reader()
        .load_run_graph(&RunId::new(run).unwrap())
        .unwrap()
        .unwrap()
}

fn node_status(g: &RunGraphSnapshot, node_id: &str) -> NodeStatus {
    g.nodes
        .iter()
        .find(|n| n.node_id.as_str() == node_id)
        .unwrap()
        .status
}

fn assert_nodes_status(
    g: &RunGraphSnapshot,
    ids: &[&str],
    expected: NodeStatus,
    (prefix, suffix): (&str, &str),
) {
    for nid in ids {
        assert_eq!(node_status(g, nid), expected, "{prefix} {nid} {suffix}");
    }
}

#[test]
fn skipped_container_descendants_complete_at_start_and_mid_run() {
    // `Container` skipped via `when:` at Start and mid-run `cascade_next_activation` settles all descendants.
    let fx = ContainerFx::new();
    let (h3, run3) = fx.start(
        "skip_container.yaml",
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
        "skip-box",
    );
    assert_nodes_status(
        &run_graph(&h3, &run3),
        &["root:pre_box", "root:pre_box.s1", "root:pre_box.s2"],
        NodeStatus::Completed,
        ("skipped Start container descendant", "must be Completed"),
    );
    fx.claim_pass(&h3, &run3, "outer.mid", "a1");
    let g3_done = run_graph(&h3, &run3);
    assert_nodes_status(
        &g3_done,
        &[
            "root:outer.post_box",
            "root:outer.post_box.c1",
            "root:outer.post_box.c2",
        ],
        NodeStatus::Completed,
        ("skipped mid-run container descendant", "must be Completed"),
    );
    assert_eq!(g3_done.run.status, RunStatus::Completed);
}

#[test]
fn nested_swarm_in_parallel_and_sequential_swarm_with_sync_rebind() {
    // Nested `swarm:` inside `mode: parallel`, sequential top-level `swarm:`, and `sync` rebind.
    let fx = ContainerFx::new();
    let (h4, run4) = fx.start(
        "nested_and_seq_swarm.yaml",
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
        "nested-seq",
    );
    let g4_start = run_graph(&h4, &run4);
    let find = |node_id: &str| {
        g4_start
            .nodes
            .iter()
            .find(|n| n.node_id.as_str() == node_id)
            .unwrap()
    };
    let inner_node = find("root:outer_par.inner_swarm");
    let inner_shard_gate = find("task:0:inner_swarm");
    let post_node = find("root:post_gate");
    assert!(!is_post_task_root_node(&g4_start, inner_node));
    assert!(!is_post_task_root_node(&g4_start, inner_shard_gate));
    let peer_node = find("root:outer_par.peer_gate");
    assert!(
        !is_pre_task_root_node(&g4_start, peer_node)
            && !is_post_task_root_node(&g4_start, peer_node),
        "sibling RootGate inside a container must never be classified as top-level pre/post-task"
    );
    assert!(
        is_post_task_root_node(&g4_start, post_node),
        "post_gate after nested swarm TaskGate must be recognized as post-task root"
    );

    fx.exec(
        &h4,
        StateCommand::Sync(SyncReq {
            run: Some(run4.clone()),
            rebind_workflow: true,
            rebind_base: false,
        }),
    );
    let StateCommandOutput::Claim(c4_inner) = fx.claim(&h4, &run4, "0.inner_swarm", "agent_a")
    else {
        panic!("expected Claim");
    };
    assert_eq!(c4_inner.node_cursor.to_string(), "0.inner_swarm");
    fx.exec(&h4, swarm_pass_cmd(&run4, "0.inner_swarm", "agent_a"));
    fx.claim_pass(&h4, &run4, "outer_par.peer_gate", "agent_b");
    let g4_mid = run_graph(&h4, &run4);
    assert_eq!(
        node_status(&g4_mid, "root:outer_par"),
        NodeStatus::Completed,
        "outer_par must complete once nested swarm and peer_gate complete"
    );
    let second_shard_gate = g4_mid
        .nodes
        .iter()
        .find(|n| {
            n.kind == NodeKind::Gate && n.task_ref.is_some() && n.gate_id.as_str() == "second_swarm"
        })
        .expect("sequential second_swarm must materialize and activate");
    assert_eq!(second_shard_gate.status, NodeStatus::Ready);
    let second_cursor = NodeCursor::from_node_id(second_shard_gate.node_id.as_str())
        .unwrap()
        .to_string();
    fx.claim_pass(&h4, &run4, &second_cursor, "agent_b");
    fx.claim_pass(&h4, &run4, "post_gate", "agent_a");
    assert_eq!(run_graph(&h4, &run4).run.status, RunStatus::Completed);
}

#[test]
fn static_spec_tasks_swarm_activates_after_pre_gate() {
    // Static `spec.tasks` swarm activation.
    let fx = ContainerFx::new();
    fx.write(
        "docs/milestones/AC-997.md",
        r#"---
id: AC-997
title: Spec tasks with max_concurrency
status: active
---

### task: T-01
```yaml
scope: [src/lib.rs]
```

### task: T-02
```yaml
scope: [src/lib.rs]
```
"#,
    );
    fx.write(
        ".acdd/workflows/r6_mid_container_and_static_swarm.yaml",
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
    );
    let h9 = RunHarness::in_memory().unwrap();
    let StateCommandOutput::Start(s9) = fx.exec(
        &h9,
        StateCommand::Start(StartReq {
            spec_path: Some("docs/milestones/AC-997.md".to_owned()),
            workflow: Some(".acdd/workflows/r6_mid_container_and_static_swarm.yaml".to_owned()),
            in_place: true,
            ..Default::default()
        }),
    ) else {
        panic!("expected Start");
    };
    let run9 = s9.run.run_id.as_str().to_owned();
    fx.claim_pass(&h9, &run9, "pre_gate", "a1");
    let g9_mid = run_graph(&h9, &run9);
    assert_eq!(
        node_status(&g9_mid, "task:T-01:build"),
        NodeStatus::Ready,
        "passing pre_gate must activate static_tasks and unlock T-01.build"
    );
    assert_eq!(node_status(&g9_mid, "task:T-02:build"), NodeStatus::Pending);
}

#[test]
fn mid_run_container_activation_readies_parallel_children() {
    // Mid-run non-swarm Container activation.
    let fx = ContainerFx::new();
    let (h10, run10) = fx.start(
        "r6_mid_container_when.yaml",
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
        "r6-mid-box",
    );
    fx.claim_pass(&h10, &run10, "outer.gate0", "a1");
    assert_nodes_status(
        &run_graph(&h10, &run10),
        &[
            "root:outer.mid_box",
            "root:outer.mid_box.c1",
            "root:outer.mid_box.c2",
        ],
        NodeStatus::Ready,
        (
            "mid-run activated Container",
            "and its parallel children must be Ready",
        ),
    );
}

#[test]
fn parallel_barrier_fires_when_final_sibling_skips_via_when() {
    // Final active sibling inside `mode: parallel` skipping via `when:` triggers barrier when parked sibling exists.
    let fx = ContainerFx::new();
    let (h11, run11) = fx.start(
        "r6_par_when_barrier.yaml",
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
        "r6-par-barrier",
    );
    fx.claim(&h11, &run11, "par.b1", "a1");
    fx.claim(&h11, &run11, "par.b2", "a2");
    fx.exec(&h11, swarm_reject_cmd(&run11, "par.b1", "a1"));
    fx.exec(&h11, swarm_pass_cmd(&run11, "par.b2", "a2"));
    let g11_after = run_graph(&h11, &run11);
    assert_eq!(
        node_status(&g11_after, "root:par.b1"),
        NodeStatus::Ready,
        "parallel barrier must fire and reset par.b1 to Ready when final active sibling skips via when:"
    );
    assert!(
        g11_after
            .artifacts
            .iter()
            .any(|a| a.node_id.as_str() == "root:par" && a.kind == ArtifactKind::Findings),
        "consolidated Findings artifact must be emitted on root:par"
    );
}
