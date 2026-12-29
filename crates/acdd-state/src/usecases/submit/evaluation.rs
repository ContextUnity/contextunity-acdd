use crate::git_ops::worktree::RepoWorktreeLayout;
use crate::machine::{MachineProfileInput, SubmitEvaluation, SubmitInput, SwarmSubmitEvaluation};
use crate::observability::{OutboxTap, TraceEventKind, TraceRecord};
use crate::store::traits::{exec_tx_with, StateBackend};
use crate::types::{
    NodeKind, NodeStatus, RunGraphSnapshot, SubmitAction, TransitionPlan, ValidatedObservations,
};
use crate::usecases::config::StateEngineConfig;
use crate::usecases::dto::{SubmitReq, SubmitResp};
use crate::usecases::lifecycle::{
    append_trace_event, primary_workspace_root, resolve_bound_node_worktree,
};
use acdd_core::contracts::ids::NodeCursor;
use acdd_core::errors::AcddError;
use acdd_core::platform::clock::Clock;
use acdd_core::BlackboardRecipient;

pub(super) fn handle_reject(
    (config, backend, clock): (&StateEngineConfig, &dyn StateBackend, &dyn Clock),
    trace_layout: Option<&RepoWorktreeLayout>,
    snapshot: &RunGraphSnapshot,
    machine_profile: &MachineProfileInput,
    cursor: &NodeCursor,
    req: SubmitReq,
    outbox: Option<&dyn OutboxTap>,
) -> Result<SubmitResp, AcddError> {
    let node_id = cursor.to_node_id()?;
    if let Some(node) = snapshot
        .nodes
        .iter()
        .find(|n| n.node_id.as_str() == node_id)
    {
        resolve_bound_node_worktree(config, snapshot, node, req.worktree.as_deref())?;
    }
    let obs = ValidatedObservations {
        now_utc: clock.now_utc_iso_ms(),
        ..ValidatedObservations::default()
    };
    let input = SubmitInput {
        node_cursor: cursor.clone(),
        action: SubmitAction::Reject,
        worker_id: req.worker_id,
        claim_revision: req.claim_revision,
        expected_execution_digest: None,
        rejection_findings: req.rejection_findings,
        custom_evidence: req.custom_evidence,
        verified_invariants: Vec::new(),
        snapshot_commit: None,
        summary: req.summary,
    };

    let (raw_plan, swarm_eval) = prepare_submit_with_swarm_or_mark_stale(
        config,
        backend,
        snapshot,
        machine_profile,
        &obs,
        &input,
    )?
    .finalize_with_commit_oid(None)?;
    let primary_node_id = acdd_core::contracts::ids::NodeId::new(node_id.as_str())?;
    let claimed_rev = snapshot
        .nodes
        .iter()
        .find(|n| n.node_id == primary_node_id)
        .map_or(0, |n| n.claim_revision);
    let impulse = crate::machine::impulse::reduce_submit(
        snapshot,
        &primary_node_id,
        claimed_rev,
        false,
        raw_plan,
    );
    let plan = impulse.plan;
    let reject_events = impulse.events;

    exec_tx_with(backend, |tx| {
        apply_swarm_plan_tx(
            tx,
            &snapshot.run.run_id,
            &snapshot.run.spec_digest,
            &plan,
            &swarm_eval,
        )
    })?;

    let new_node_status = plan
        .node_patches
        .iter()
        .find(|p| p.node_id.as_str() == node_id)
        .map(|p| p.new_status)
        .unwrap_or(NodeStatus::Pending);
    let unblocked_nodes = collect_unblocked_cursors(&plan, &node_id);

    let primary = primary_workspace_root(config);
    let mut warnings = Vec::new();
    if let Err(err) = append_trace_event(
        trace_layout,
        &primary,
        &snapshot.run.run_id,
        &TraceRecord::new(
            snapshot.run.run_id.clone(),
            Some(obs.now_utc.clone()),
            TraceEventKind::GateSubmitReject {
                node_cursor: cursor.clone(),
                new_node_status: new_node_status.as_str().to_owned(),
            },
        ),
    ) {
        warnings.push(format!("post-commit trace event append failed: {err}"));
    }
    if let Some(node) = snapshot
        .nodes
        .iter()
        .find(|n| n.node_id.as_str() == node_id)
    {
        let claim_update = match resolve_bound_node_worktree(config, snapshot, node, None) {
            Ok(wt) => Some((wt, node.claim_revision)),
            Err(err) => {
                warnings.push(format!(
                    "post-commit active-claim worktree lookup failed: {err}"
                ));
                None
            }
        };
        let (wt_buf, expected) = match claim_update {
            Some((wt, rev)) => (Some(wt), Some((cursor, rev))),
            None => (None, None),
        };
        let claim_opt =
            wt_buf
                .as_deref()
                .map(|worktree| crate::usecases::lifecycle::ClaimMirrorUpdate {
                    worktree,
                    snapshot: None,
                    expected,
                });
        crate::usecases::lifecycle::publish_post_commit_telemetry(
            backend,
            &primary,
            claim_opt,
            snapshot,
            outbox,
            |store_seq, _| {
                crate::machine::impulse::stamp_envelopes(
                    &snapshot.run.run_id,
                    store_seq,
                    &reject_events,
                )
            },
            Some(&mut warnings),
        );
    }

    Ok(SubmitResp {
        run_id: snapshot.run.run_id.clone(),
        node_cursor: cursor.clone(),
        action: SubmitAction::Reject,
        new_node_status,
        run_status: snapshot.run.status,
        committed_oid: None,
        receipt: None,
        archive_path: None,
        report_path: None,
        unblocked_nodes,
        warnings,
    })
}
pub(super) fn prepare_submit_with_swarm_or_mark_stale(
    config: &StateEngineConfig,
    backend: &dyn StateBackend,
    snapshot: &RunGraphSnapshot,
    machine_profile: &MachineProfileInput,
    obs: &ValidatedObservations,
    input: &SubmitInput,
) -> Result<crate::machine::submit::PreparedSubmit, AcddError> {
    let swarm_state = backend.load_swarm_runtime_state(&snapshot.run.run_id)?;
    let parsed_spec = snapshot.run.spec_path.as_ref().and_then(|_| {
        let doc = crate::context::slices::read_spec_readonly(config, &snapshot.run)?;
        let json = crate::machine::swarm::spec_to_json(&doc);
        // allow-discard: optional spec_tasks enrichment when spec lacks task table
        let machine_spec = crate::usecases::commands::common::build_machine_spec_input(
            &doc,
            &snapshot.run.workspace,
            &snapshot.run.run_id,
            config,
        )
        .ok();
        Some((json, machine_spec))
    });
    let diff_json = crate::machine::swarm::SwarmEvalContext::diff_json(&obs.changed_paths);
    let swarm_ctx = crate::machine::swarm::SwarmEvalContext {
        spec_json: parsed_spec.as_ref().map(|(j, _)| j),
        spec_tasks: parsed_spec
            .as_ref()
            .and_then(|(_, m)| m.as_ref().map(|s| s.tasks.as_slice())),
        created_at: Some(&obs.now_utc),
        run_inputs: swarm_state.run_inputs.as_ref(),
        run_event: swarm_state.run_event.as_ref(),
        diff_json: Some(&diff_json),
        node_inputs: Some(&swarm_state.node_inputs),
        supervisor_interventions: Some(&swarm_state.supervisor_interventions),
    };
    let outcome =
        crate::machine::submit::prepare_submit(snapshot, machine_profile, obs, input, &swarm_ctx)?;
    match outcome {
        crate::machine::submit::PrepareSubmitOutcome::Prepared(mut prepared) => {
            let settled_notes =
                collect_container_settled_notes(snapshot, &prepared.plan, &obs.now_utc);
            for note in settled_notes {
                prepared.plan.push_blackboard(note);
            }
            Ok(*prepared)
        }
        crate::machine::submit::PrepareSubmitOutcome::Stale(stale) => match *stale {
            SubmitEvaluation::MarkStaleAndReject {
                stale_node_ids,
                preconditions,
                error,
            } => {
                exec_tx_with(backend, |tx| {
                    tx.mark_nodes_stale(
                        &snapshot.run.run_id,
                        &preconditions,
                        &stale_node_ids,
                        &obs.now_utc,
                    )
                })?;
                Err(error)
            }
            SubmitEvaluation::Apply(_) => unreachable!("stale outcome must be MarkStaleAndReject"),
        },
    }
}

fn collect_container_settled_notes(
    snapshot: &RunGraphSnapshot,
    plan: &TransitionPlan,
    now_utc: &str,
) -> Vec<crate::types::BlackboardRecord> {
    let profile = crate::usecases::lifecycle::parse_profile_from_run(&snapshot.run).ok(); // allow-discard: coordinator mention enrichment is optional when run profile is absent
    let mut settled_notes = Vec::new();
    for patch in &plan.node_patches {
        if !matches!(
            patch.new_status,
            NodeStatus::Completed | NodeStatus::Escalated
        ) {
            continue;
        }
        let Some(node) = snapshot.nodes.iter().find(|n| n.node_id == patch.node_id) else {
            continue;
        };
        if node.kind != NodeKind::Container || node.node_id.as_str() == "root:tasks#0" {
            continue;
        }
        let mut mentions = vec![
            BlackboardRecipient::All.to_string(),
            format!("@{}", node.node_id),
        ];
        if let Some(ref prof) = profile {
            let (coord_agent, coord_container, _) =
                crate::usecases::swarm_ops::resolve_nearest_coordinator_and_thread(
                    snapshot,
                    prof,
                    Some(node.node_id.as_str()),
                );
            if let Some(coord) = coord_agent {
                mentions.extend(crate::machine::swarm::coordinator_mentions(
                    &coord,
                    coord_container.as_deref(),
                ));
            }
        }
        settled_notes.push(crate::types::BlackboardRecord {
            id: None,
            run_id: snapshot.run.run_id.clone(),
            node_id: Some(node.node_id.clone()),
            recipient_node_id: None,
            subtask_ref: None,
            gate: Some(node.gate_id.as_str().to_owned()),
            author: "system".to_owned(),
            topic: crate::types::BlackboardTopic::Notes,
            status: crate::types::BlackboardStatus::Open,
            payload: format!(
                "container_settled: {} status={}",
                node.node_id,
                patch.new_status.as_str()
            ),
            created_at: now_utc.to_owned(),
            mentions,
            thread_id: Some(acdd_core::contracts::ids::ThreadId::from(
                node.node_id.clone(),
            )),
            seq: 0,
        });
    }
    settled_notes
}

pub(super) fn apply_swarm_plan_tx(
    tx: &mut dyn crate::store::traits::StateTx,
    run_id: &acdd_core::contracts::ids::RunId,
    spec_digest: &str,
    plan: &TransitionPlan,
    swarm_eval: &SwarmSubmitEvaluation,
) -> Result<(), AcddError> {
    if !swarm_eval.added_nodes.is_empty()
        || !swarm_eval.added_dependencies.is_empty()
        || !swarm_eval.seq_order_updates.is_empty()
    {
        let sync_plan = crate::machine::SyncPlan {
            transition: plan.clone(),
            added_nodes: swarm_eval.added_nodes.clone(),
            added_dependencies: swarm_eval.added_dependencies.clone(),
            removed_dependencies: Vec::new(),
            seq_order_updates: swarm_eval.seq_order_updates.clone(),
            spec_digest: spec_digest.to_owned(),
        };
        tx.apply_sync_plan(run_id, &sync_plan, None)?;
    } else {
        tx.apply_transition_plan(run_id, plan)?;
    }
    for (nid, val) in &swarm_eval.shard_inputs {
        tx.update_node_inputs(run_id, nid, Some(val))?;
    }
    for (cid, count) in &swarm_eval.supervisor_interventions {
        tx.update_supervisor_interventions(run_id, cid, *count)?;
    }
    Ok(())
}

pub(super) fn collect_unblocked_cursors(
    plan: &TransitionPlan,
    submitted_node_id: &str,
) -> Vec<String> {
    let mut out = Vec::new();
    for patch in &plan.node_patches {
        if patch.node_id.as_str() != submitted_node_id && patch.new_status == NodeStatus::Ready {
            // allow-discard: skip unparseable unblocked cursor
            if let Ok(c) = NodeCursor::from_node_id(patch.node_id.as_str()) {
                out.push(c.to_string());
            }
        }
    }
    out
}
