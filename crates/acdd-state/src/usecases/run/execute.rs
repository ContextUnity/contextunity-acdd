//! Single-gate execution for `acdd run`: runner-spawned agent gates, mechanical gates,
//! post-runner completion verification, and bounded tail reading of runner logs.

use crate::context::render_claim_prompt_markdown;
use crate::machine::graph::build_preconditions;
use crate::runner::{spawn_role_runner_borrowed_inner, verify_runner_submitted, RoleSpawnBorrow};
use crate::store::traits::{exec_tx_with, StateBackend};
use crate::types::{
    ClaimOutcome, GateNodeRecord, NodeStatus, NodeStatusPatch, PatchField, RunGraphSnapshot,
    SubmitAction, TerminalStatus, TransitionPlan,
};
use crate::usecases::commands::{handle_claim_dyn, is_context_reset_required};
use crate::usecases::config::StateEngineConfig;
use crate::usecases::dto::{ClaimReq, SubmitReq, VerifyReq};
use crate::usecases::lifecycle::{parse_profile_from_run, primary_workspace_root};
use crate::usecases::queries::find_profile_gate_def_for_node_ref;
use crate::usecases::submit::handle_submit_dyn_with_clock;
use crate::usecases::verify::handle_verify_with_failure_return;
use crate::workflow::{GateDef, ResolvedWorkflow};
use acdd_core::contracts::ids::{NodeCursor, NodeId, RunId, WorkerId};
use acdd_core::errors::{AcddError, ErrorCode};
use acdd_core::fs::confined_io::open_confined_regular_readonly;
use acdd_core::platform::clock::Clock;
use acdd_core::platform::telemetry::{SpanId, TraceParent};
use acdd_core::ports::CompositeDomainProvider;
use std::collections::BTreeMap;
use std::io::{Read, Seek, SeekFrom};
use std::path::Path;

const RUNNER_LOG_TAIL_BYTES: usize = 64 * 1024;

#[derive(Debug, Default)]
pub(super) struct StepOutcome {
    pub(super) gates_completed: u32,
    pub(super) halted_reason: Option<String>,
}

pub(super) fn execute_gate_node(
    (config, clock): (&StateEngineConfig, &dyn Clock),
    backend: &dyn StateBackend,
    provider: &CompositeDomainProvider,
    snapshot: &RunGraphSnapshot,
    node: &GateNodeRecord,
    allow_main: bool,
) -> Result<StepOutcome, AcddError> {
    let profile = parse_profile_from_run(&snapshot.run)?;
    let cursor = NodeCursor::from_node_id(node.node_id.as_str())?;
    let gate_def =
        find_profile_gate_def_for_node_ref(snapshot, &profile, node).ok_or_else(|| {
            AcddError::new(
                ErrorCode::WorkflowSchemaInvalid,
                format!("no profile gate definition found for cursor `{cursor}`"),
            )
        })?;
    debug_assert!(snapshot
        .nodes
        .iter()
        .any(|candidate| candidate.node_id == node.node_id));

    if let Some(ref role_name) = gate_def.agent {
        execute_agent_gate(
            (config, clock),
            backend,
            provider,
            snapshot,
            node,
            &profile,
            gate_def,
            &cursor,
            role_name,
        )
    } else {
        execute_mechanical_gate(
            (config, clock),
            backend,
            provider,
            snapshot,
            node,
            &cursor,
            allow_main,
        )
    }
}

#[expect(
    clippy::too_many_arguments,
    reason = "borrows resolved gate and workflow profile from execute_gate_node"
)]
fn execute_agent_gate(
    (config, clock): (&StateEngineConfig, &dyn Clock),
    backend: &dyn StateBackend,
    provider: &CompositeDomainProvider,
    snapshot: &RunGraphSnapshot,
    node: &GateNodeRecord,
    profile: &ResolvedWorkflow,
    gate_def: &GateDef,
    cursor: &NodeCursor,
    role_name: &str,
) -> Result<StepOutcome, AcddError> {
    let role_def = profile.agents.get(role_name).ok_or_else(|| {
        AcddError::new(
            ErrorCode::WorkflowSchemaInvalid,
            format!("gate `{cursor}` references unknown agent `{role_name}`"),
        )
    })?;
    if role_def.runner.is_none() {
        return Err(AcddError::new(
            ErrorCode::WorkflowRunnerRequired,
            format!(
                "agent `{role_name}` on gate `{cursor}` has no configured `runner:` command for `acdd run`"
            ),
        ));
    }

    let container_id = node
        .parent_id
        .as_ref()
        .map_or(node.node_id.as_str(), |p| p.as_str());
    let worker_id = WorkerId::new(format!("runner-{role_name}"))?;
    let primary = primary_workspace_root(config);
    let outbox = crate::observability::EventLogOutboxTap::new(&primary);
    let claim_resp = handle_claim_dyn(
        config,
        backend,
        provider,
        ClaimReq {
            run: Some(snapshot.run.run_id.to_string()),
            node: Some(cursor.to_string()),
            worker_id: worker_id.clone(),
            session_fingerprint: None,
            force: false,
            steal_remote: false,
            worktree: None,
            detail: acdd_core::response::Detail::Compact,
        },
        clock,
        Some(&outbox),
    )?;

    let prompt_markdown =
        render_claim_prompt_markdown(&claim_resp, role_def.prompt_template.as_deref());
    let worktree = std::path::PathBuf::from(&claim_resp.worktree);
    let (state_db_path, _) = config.resolved_state_db_path();
    let trace_parent = TraceParent::new(snapshot.run.trace_id, SpanId::new()).to_string();

    let context_reset =
        claim_resp.context_reset_required || is_context_reset_required(snapshot, node, gate_def);
    let reuse_decision = crate::runner::waves::evaluate_node_agent_reuse(
        &profile.agents,
        Some(role_name),
        node,
        context_reset,
        claim_resp.unresolved_findings.is_some(),
    )
    .ok_or_else(|| {
        AcddError::new(
            ErrorCode::WorkflowSchemaInvalid,
            format!("gate `{cursor}` references unknown agent `{role_name}`"),
        )
    })?;

    let mut local_cache = BTreeMap::new();
    if role_def.reuse.policy != acdd_core::AgentReuseMode::Never
        && reuse_decision.action != crate::runner::waves::SessionAction::Fresh
    {
        if let Some(ref sid) = reuse_decision.session_id {
            local_cache.insert(
                (
                    snapshot.run.run_id.clone(),
                    container_id.to_owned(),
                    role_name.to_owned(),
                ),
                sid.as_str().to_owned(),
            );
        }
    }

    let spawn_req = RoleSpawnBorrow {
        run_id: &snapshot.run.run_id,
        node_cursor: cursor,
        node_container_id: &NodeId::new(container_id)?,
        claim_revision: claim_resp.claim_revision,
        role_name,
        role_def,
        worker_id: &worker_id,
        worktree: &worktree,
        primary_worktree: &primary,
        state_db_path: &state_db_path,
        code_db_path: config.code_db_path.as_deref(),
        trace_parent: &trace_parent,
        prompt_markdown: &prompt_markdown,
        timeout_seconds: profile.limits.max_command_timeout_seconds,
        max_log_bytes: profile.limits.max_log_bytes,
        max_line_bytes: profile.limits.max_line_bytes,
    };
    let outcome = spawn_role_runner_borrowed_inner(&spawn_req, &mut local_cache, None, clock)?;

    let log_rel = format!(
        ".acdd/run/{}/{}",
        snapshot.run.run_id.as_str(),
        outcome.log_relpath
    );
    let parsed_tokens = read_log_tail_utf8(&primary, Path::new(&log_rel), RUNNER_LOG_TAIL_BYTES)
        .as_deref()
        .and_then(crate::runner::waves::parse_usage_input_tokens);

    let completed_now = check_post_runner_completion(
        backend,
        &snapshot.run.run_id,
        node.node_id.as_str(),
        claim_resp.claim_revision,
        &outcome,
    )?;

    persist_runner_session_telemetry(
        backend,
        &snapshot.run.run_id,
        &node.node_id,
        outcome.agent_session_id,
        reuse_decision.next_reuse_count,
        parsed_tokens,
    )?;

    Ok(StepOutcome {
        gates_completed: u32::from(completed_now),
        halted_reason: None,
    })
}

fn persist_runner_session_telemetry(
    backend: &dyn StateBackend,
    run_id: &RunId,
    node_id: &NodeId,
    session_id: acdd_core::contracts::ids::SessionId,
    reuse_count: u32,
    parsed_tokens: Option<u64>,
) -> Result<(), AcddError> {
    crate::usecases::submit::retry_on_backend_conflict(|| {
        let Some(after_graph) = backend.load_run_graph(run_id)? else {
            return Ok(());
        };
        let Some(current_node) = after_graph.nodes.iter().find(|n| n.node_id == *node_id) else {
            return Ok(());
        };
        let mut patch =
            NodeStatusPatch::status_only(current_node.node_id.as_str(), current_node.status);
        patch.last_session_id = PatchField::Set(session_id.clone());
        patch.reuse_count = Some(reuse_count);
        patch.last_context_tokens = PatchField::from_option(parsed_tokens);
        let mut plan = TransitionPlan::new(build_preconditions(
            &after_graph,
            &[current_node.node_id.as_str()],
            None,
        ));
        plan.bump_run_generation = false;
        plan.node_patches.push(patch);
        exec_tx_with(backend, |tx| tx.apply_transition_plan(run_id, &plan))
    })
}

fn execute_mechanical_gate(
    (config, clock): (&StateEngineConfig, &dyn Clock),
    backend: &dyn StateBackend,
    provider: &CompositeDomainProvider,
    snapshot: &RunGraphSnapshot,
    node: &GateNodeRecord,
    cursor: &NodeCursor,
    allow_main: bool,
) -> Result<StepOutcome, AcddError> {
    let worker_id = WorkerId::new("acdd-run-auto")?;
    let outbox = crate::observability::EventLogOutboxTap::new(primary_workspace_root(config));
    let claim_resp = handle_claim_dyn(
        config,
        backend,
        provider,
        ClaimReq {
            run: Some(snapshot.run.run_id.to_string()),
            node: Some(cursor.to_string()),
            worker_id: worker_id.clone(),
            session_fingerprint: None,
            force: false,
            steal_remote: false,
            worktree: None,
            detail: acdd_core::response::Detail::Compact,
        },
        clock,
        Some(&outbox),
    )?;

    let verify_resp = handle_verify_with_failure_return(
        config,
        backend,
        provider,
        VerifyReq {
            run: Some(snapshot.run.run_id.to_string()),
            node: cursor.to_string(),
            worker_id: Some(worker_id.clone()),
            test_target: None,
            claim_revision: Some(claim_resp.claim_revision),
            worktree: None,
        },
        true,
        Some(&outbox),
    )?;

    if !verify_resp.passed {
        let escalated = backend
            .load_run_graph(&snapshot.run.run_id)?
            .and_then(|g| g.nodes.into_iter().find(|n| n.node_id == node.node_id))
            .is_some_and(|n| n.status == NodeStatus::Escalated);
        if escalated {
            return Ok(StepOutcome {
                gates_completed: 0,
                halted_reason: Some(format!("mechanical gate `{cursor}` escalated")),
            });
        }
        // Recoverable `fail:` transition reset the target recovery gate to `Ready`;
        // continue the runner loop without crashing so the recovery gate executes.
        return Ok(StepOutcome {
            gates_completed: 0,
            halted_reason: None,
        });
    }

    let submit_resp = handle_submit_dyn_with_clock(
        config,
        backend,
        provider,
        SubmitReq {
            run: Some(snapshot.run.run_id.to_string()),
            node: cursor.to_string(),
            action: SubmitAction::Pass,
            worker_id,
            claim_revision: Some(claim_resp.claim_revision),
            test_target: None,
            rejection_findings: None,
            custom_evidence: None,
            verified_invariants: Vec::new(),
            summary: None,
            allow_main,
            worktree: None,
        },
        clock,
        Some(&outbox),
    )?;

    Ok(StepOutcome {
        gates_completed: u32::from(submit_resp.new_node_status == NodeStatus::Completed),
        halted_reason: None,
    })
}

pub(crate) fn check_post_runner_completion(
    backend: &dyn StateBackend,
    run_id: &RunId,
    node_id: &str,
    claim_revision: u32,
    outcome: &crate::runner::RoleSpawnOutcome,
) -> Result<bool, AcddError> {
    let after_graph = backend.load_run_graph(run_id)?;
    let (claim_outcome_after, completed_now) = if let Some(ref g) = after_graph {
        let outcome_after = g
            .claims
            .iter()
            .filter(|c| c.node_id.as_str() == node_id && c.claim_revision == claim_revision)
            .map(|c| c.outcome)
            .next_back();
        let done = g
            .nodes
            .iter()
            .find(|n| n.node_id.as_str() == node_id)
            .is_some_and(|n| n.status == NodeStatus::Completed);
        (outcome_after, done)
    } else if backend
        .load_tombstone(run_id)?
        .is_some_and(|t| t.terminal_status == TerminalStatus::Completed)
    {
        (Some(ClaimOutcome::Passed), true)
    } else {
        (None, false)
    };
    verify_runner_submitted(outcome, claim_outcome_after)?;
    Ok(completed_now)
}

/// Read at most the trailing `max_bytes` from a confined regular log file without loading the full log.
fn read_log_tail_utf8(root: &Path, relative: &Path, max_bytes: usize) -> Option<String> {
    // allow-discard: token telemetry is optional when log is absent or unreadable
    let mut file = open_confined_regular_readonly(root, relative).ok()?;
    let len = file.metadata().ok()?.len();
    read_tail_from_reader(&mut file, len, max_bytes)
}

fn read_tail_from_reader(
    reader: &mut (impl Read + Seek),
    len: u64,
    max_bytes: usize,
) -> Option<String> {
    let offset = len.saturating_sub(max_bytes as u64);
    reader.seek(SeekFrom::Start(offset)).ok()?;
    let mut buf = Vec::new();
    reader.take(max_bytes as u64).read_to_end(&mut buf).ok()?;
    Some(String::from_utf8_lossy(&buf).into_owned())
}

#[cfg(test)]
mod tests {
    use super::{read_tail_from_reader, RUNNER_LOG_TAIL_BYTES};
    use std::io::Cursor;

    #[test]
    fn read_log_tail_utf8_reads_bounded_tail_across_multibyte_boundary() {
        let tail = "\n{\"usage\":{\"input_tokens\":42}}\n";
        let mut data = b"H".to_vec();
        data.extend_from_slice("é".as_bytes());
        data.resize(RUNNER_LOG_TAIL_BYTES + 2 - tail.len(), b'x');
        data.extend_from_slice(tail.as_bytes());
        let len = data.len() as u64;
        let got =
            read_tail_from_reader(&mut Cursor::new(&data), len, RUNNER_LOG_TAIL_BYTES).unwrap();
        assert!(!got.starts_with('H'));
        assert_eq!(
            crate::runner::waves::parse_usage_input_tokens(&got),
            Some(42)
        );
    }
}
