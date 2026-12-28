use super::{
    init_swarm_test_repo_at, setup_swarm_test_repo, swarm_claim_cmd, swarm_pass_cmd,
    swarm_reject_cmd,
};
use acdd_core::contracts::ids::{TreeOid, WorkerId};
use acdd_core::contracts::schema::SchemaDef;
use acdd_core::errors::ErrorCode;
use acdd_core::fs::temp::ScopedTempDir;
use acdd_core::ports::{
    ActionCapability, CompositeDomainProvider, DomainActionReq, DomainActionResult,
    DomainCapabilities, DomainCheckOutcome, DomainCheckReq, DomainContextReq, DomainProvider,
};
use acdd_core::response::Detail;
use acdd_state::harness::RunHarness;
use acdd_state::types::{NodeStatus, SubmitAction};
use acdd_state::usecases::dto::{
    ClaimReq, ClearReq, NextReq, ShowReq, StartReq, StateCommand, StateCommandOutput, SubmitReq,
    VerifyReq,
};
use acdd_state::usecases::{StateEngine, StateQuery, StateQueryEngine, StateQueryOutput};
use std::fs;
use std::sync::Arc;

#[test]
fn spec_tasks_max_concurrency_preserves_subtasks_and_enforces_window() {
    let (_tmp, cfg, provider) = setup_swarm_test_repo("wave3-r4-spec-mc");
    let root = _tmp.path();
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
            .find(|n| n.node_id.as_str() == "task:T-01:build")
            .unwrap()
            .status,
        NodeStatus::Ready
    );
    assert_eq!(
        g7.nodes
            .iter()
            .find(|n| n.node_id.as_str() == "task:T-02:build")
            .unwrap()
            .status,
        NodeStatus::Pending,
        "max_concurrency=1 must keep T-02 Pending until T-01 completes"
    );
}

#[test]
fn sqlite_max_concurrency_deferred_trailing_sibling_escalation() {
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
            .find(|n| n.node_id.as_str() == "root:par")
            .unwrap()
            .status,
        NodeStatus::Escalated
    );
    assert_eq!(
        g_sql
            .nodes
            .iter()
            .find(|n| n.node_id.as_str() == "root:par.b3")
            .unwrap()
            .status,
        NodeStatus::Completed
    );
}

#[test]
fn mixed_save_none_and_mutating_shards_share_gate_level_contention_and_need_call_zero_tree() {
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
        ) -> Result<DomainCheckOutcome, acdd_core::errors::AcddError> {
            unreachable!()
        }
        fn provide_context(
            &self,
            _lens: &str,
            _req: &DomainContextReq,
        ) -> Result<serde_json::Value, acdd_core::errors::AcddError> {
            unreachable!()
        }
        fn execute_action(
            &self,
            _action: &str,
            _params: &serde_json::Value,
            _idempotency_key: &str,
            _req: &DomainActionReq,
        ) -> Result<DomainActionResult, acdd_core::errors::AcddError> {
            Ok(DomainActionResult {
                output: serde_json::json!({"ok": true}),
                summary: "ok".to_owned(),
            })
        }
    }

    let tmp = ScopedTempDir::create("acdd-swarm-mixed-save").expect("tempdir");
    let root = tmp.path();
    super::super::support::init_git_repo_on_branch(root, "main");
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
    super::super::support::git_cmd(root, &["add", "."]);
    super::super::support::git_cmd(root, &["commit", "-m", "seed"]);

    let zero_tree = TreeOid::new("0".repeat(40)).unwrap();
    let mut cfg = super::super::support::base_engine_config(root);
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

    let claim_node = |r: &str, n: &str, w: &str, force: bool| match engine
        .execute(StateCommand::Claim(ClaimReq {
            run: Some(r.to_owned()),
            node: if n.is_empty() {
                None
            } else {
                Some(n.to_owned())
            },
            worker_id: WorkerId::new(w).unwrap(),
            session_fingerprint: None,
            force,
            steal_remote: false,
            worktree: None,
            detail: Detail::Compact,
        }))
        .unwrap()
    {
        StateCommandOutput::Claim(c) => c,
        other => panic!("expected Claim: {other:?}"),
    };
    let verify_and_pass = |r: &str, n: &str, w: &str, rev: u32| {
        engine
            .execute(StateCommand::Verify(VerifyReq {
                run: Some(r.to_owned()),
                node: n.to_owned(),
                worker_id: Some(WorkerId::new(w).unwrap()),
                test_target: None,
                claim_revision: Some(rev),
                worktree: None,
            }))
            .unwrap();
        engine
            .execute(StateCommand::Submit(Box::new(SubmitReq {
                run: Some(r.to_owned()),
                node: n.to_owned(),
                action: SubmitAction::Pass,
                worker_id: WorkerId::new(w).unwrap(),
                claim_revision: Some(rev),
                worktree: None,
                test_target: None,
                custom_evidence: None,
                rejection_findings: None,
                verified_invariants: Vec::new(),
                summary: None,
                allow_main: false,
            })))
            .unwrap();
    };

    let c_af = claim_node(&run_id, "alpha.first", "w1", false);
    assert_eq!(c_af.candidate_tree, zero_tree);
    verify_and_pass(&run_id, "alpha.first", "w1", c_af.claim_revision);

    let c_ac = claim_node(&run_id, "alpha.check", "w1", false);
    assert_eq!(c_ac.candidate_tree, zero_tree);
    verify_and_pass(&run_id, "alpha.check", "w1", c_ac.claim_revision);

    let _ = claim_node(&run_id, "alpha.last", "w1", false);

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

    let c_bf = claim_node(&run_id, "", "w2", false);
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
    //    while `alpha.last` (save:readonly) creates & binds `.worktrees/<run>-alpha`.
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
    let wt_af = claim_node(&wt_run, "alpha.first", "w1", false);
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
    verify_and_pass(&wt_run, "alpha.first", "w1", wt_af.claim_revision);

    let wt_ac = claim_node(&wt_run, "alpha.check", "w1", false);
    verify_and_pass(&wt_run, "alpha.check", "w1", wt_ac.claim_revision);

    let wt_al = claim_node(&wt_run, "alpha.last", "w1", false);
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

    // 3. Both directions of mixed `save` policies + closing `save: none` + stale predecessor rejection.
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
    super::super::support::git_cmd(root, &["add", ".acdd/workflows/mixed-inverse.yaml"]);
    super::super::support::git_cmd(root, &["commit", "-m", "add mixed-inverse workflow"]);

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

    let c_base = claim_node(&inv_run, "alpha.baseline", "w1", false);
    assert_ne!(c_base.candidate_tree, zero_tree);
    verify_and_pass(&inv_run, "alpha.baseline", "w1", c_base.claim_revision);

    let c_chk = claim_node(&inv_run, "alpha.check", "w1", false);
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

    fs::write(root.join("src/lib.rs"), "pub fn f() {}\n").unwrap();
    engine
        .execute(StateCommand::Reopen(acdd_state::usecases::dto::ReopenReq {
            run: Some(inv_run.clone()),
            node: "alpha.baseline".to_owned(),
            reason: Some("re-baseline after restoring src/lib.rs".to_owned()),
            cascade: false,
        }))
        .unwrap();
    let c_base2 = claim_node(&inv_run, "alpha.baseline", "w1", false);
    verify_and_pass(&inv_run, "alpha.baseline", "w1", c_base2.claim_revision);

    let c_chk2 = claim_node(&inv_run, "alpha.check", "w1", true);
    assert_eq!(c_chk2.candidate_tree, zero_tree);
    verify_and_pass(&inv_run, "alpha.check", "w1", c_chk2.claim_revision);

    let c_done = claim_node(&inv_run, "alpha.done", "w1", false);
    assert_eq!(
        c_done.candidate_tree, zero_tree,
        "closing save: none gate with mutating sibling must stay on zero_tree"
    );
}
