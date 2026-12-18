use acdd_core::contracts::ids::RunId;
use acdd_core::fs::temp::ScopedTempDir;
use acdd_core::ports::CompositeDomainProvider;
use acdd_state::harness::RunHarness;
use acdd_state::usecases::dto::{StateCommand, StateCommandOutput, StateQuery, StateQueryOutput};
use acdd_state::usecases::StateEngineConfig;
use std::path::Path;

mod barriers;
mod blackboard_and_ops;
mod concurrency_and_contention;
mod dynamic_and_conditional_containers;
mod handoff_and_worktrees;
mod nested_containers;
mod schema_and_storage;
mod when_and_sessions;

pub(super) fn swarm_claim_cmd(run: &str, cursor: Option<&str>, worker: &str) -> StateCommand {
    StateCommand::Claim(acdd_state::usecases::dto::ClaimReq {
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

pub(super) fn swarm_pass_cmd(run: &str, cursor: &str, worker: &str) -> StateCommand {
    StateCommand::Submit(Box::new(acdd_state::usecases::dto::SubmitReq {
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
    }))
}

pub(super) fn swarm_reject_cmd(run: &str, cursor: &str, worker: &str) -> StateCommand {
    StateCommand::Submit(Box::new(acdd_state::usecases::dto::SubmitReq {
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
    }))
}

pub(super) fn start_in_mem_run(
    harness: &RunHarness,
    cfg: &StateEngineConfig,
    provider: &CompositeDomainProvider,
    workflow: &str,
    goal: &str,
) -> RunId {
    match harness
        .execute(
            cfg,
            provider,
            StateCommand::Start(acdd_state::usecases::dto::StartReq {
                goal: Some(goal.to_owned()),
                workflow: Some(workflow.to_owned()),
                in_place: true,
                ..Default::default()
            }),
        )
        .unwrap()
    {
        StateCommandOutput::Start(s) => s.run.run_id,
        other => panic!("unexpected start: {other:?}"),
    }
}

pub(super) fn complete_sub_container(
    harness: &RunHarness,
    cfg: &StateEngineConfig,
    provider: &CompositeDomainProvider,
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

pub(super) fn init_swarm_test_repo_at(root: &Path) -> (StateEngineConfig, CompositeDomainProvider) {
    std::fs::create_dir_all(root.join(".acdd/workflows")).unwrap();
    std::fs::create_dir_all(root.join("docs/milestones")).unwrap();
    std::fs::create_dir_all(root.join("src")).unwrap();
    std::fs::write(root.join("src/lib.rs"), "pub fn ok() {}\n").unwrap();
    super::support::init_git_repo_on_branch(root, "main");
    let cfg = super::support::base_engine_config(root);
    let provider = CompositeDomainProvider::default();
    (cfg, provider)
}

pub(super) fn setup_swarm_test_repo(
    label: &str,
) -> (ScopedTempDir, StateEngineConfig, CompositeDomainProvider) {
    let tmp = ScopedTempDir::create(label).unwrap();
    let (cfg, provider) = init_swarm_test_repo_at(tmp.path());
    (tmp, cfg, provider)
}

pub(super) fn run_concurrent_wait<F: FnOnce() + Send>(
    harness: &RunHarness,
    cfg: &StateEngineConfig,
    prov: &CompositeDomainProvider,
    query: StateQuery,
    bg: F,
) -> StateQueryOutput {
    std::thread::scope(|s| {
        s.spawn(bg);
        acdd_state::usecases::queries::execute_query(cfg, harness.reader(), prov, query).unwrap()
    })
}
