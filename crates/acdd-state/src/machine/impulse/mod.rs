//! Pure deterministic `Impulse` transition reducer (`INV-STATE-IMPULSE-SINGLE-REDUCER`).
//!
//! Reduces ordered [`TransitionEventEnvelope`] slices into a single [`TransitionPlan`] with zero I/O.

use crate::types::{
    NodeStatus, NodeStatusPatch, RunGraphSnapshot, RunStatus, StoragePreconditions, TerminalStatus,
    TransitionEvent, TransitionEventEnvelope, TransitionPlan,
};

/// Reduce an ordered batch of committed [`TransitionEventEnvelope`] records into a deterministic
/// [`TransitionPlan`] without mutating the input snapshot or performing any I/O.
pub fn reduce_events(
    snapshot: &RunGraphSnapshot,
    events: &[TransitionEventEnvelope],
) -> TransitionPlan {
    let mut plan = TransitionPlan {
        preconditions: StoragePreconditions {
            expected_run_generation: snapshot.run.generation,
            expected_node_versions: Vec::new(),
            expected_claim_revision: None,
            expected_contract_revision: None,
            expected_worker_id: None,
            required_predecessor_trees: Vec::new(),
        },
        bump_run_generation: false,
        new_run_status: None,
        new_root_cycle_count: None,
        completed_at: None,
        node_patches: Vec::new(),
        dependency_patches: Vec::new(),
        claim_patches: Vec::new(),
        new_artifacts: Vec::new(),
        new_blackboard: Vec::new(),
        blackboard_patches: Vec::new(),
        new_subtasks: Vec::new(),
        significant_transition: false,
    };
    for env in events {
        match &env.event {
            TransitionEvent::Claimed {
                node_id,
                claim_revision,
                worker_id,
                ..
            } => {
                let mut patch =
                    NodeStatusPatch::status_only(node_id.as_str(), NodeStatus::InProgress);
                patch.claim_revision = Some(*claim_revision);
                patch.worker_id = Some(Some(worker_id.clone()));
                plan.node_patches.push(patch);
                plan.bump_run_generation = true;
                plan.significant_transition = true;
            }
            TransitionEvent::ScopeAutoAdmitted { node_id, paths } => {
                if let Some(node) = snapshot.nodes.iter().find(|n| n.node_id == *node_id) {
                    let mut patch = NodeStatusPatch::status_only(node_id.as_str(), node.status);
                    let mut extended = node.extended_scope.clone();
                    for p in paths {
                        if !extended.iter().any(|e| e.path == *p) {
                            extended.push(acdd_core::spec::ExtendedScopeEntry {
                                path: p.clone(),
                                reason: "auto:lazy_scope".to_owned(),
                            });
                        }
                    }
                    patch.extended_scope = Some(extended);
                    plan.node_patches.push(patch);
                }
            }
            TransitionEvent::Verified { .. } => {
                // Verification traces are recorded in `gate_traces`; node status stays intact.
            }
            TransitionEvent::Passed {
                node_id,
                new_status,
                ..
            }
            | TransitionEvent::Rejected {
                node_id,
                new_status,
                ..
            } => {
                plan.node_patches
                    .push(NodeStatusPatch::status_only(node_id.as_str(), *new_status));
                plan.bump_run_generation = true;
                plan.significant_transition = true;
            }
            TransitionEvent::BarrierParked { node_id, .. } => {
                plan.node_patches.push(NodeStatusPatch::status_only(
                    node_id.as_str(),
                    NodeStatus::Pending,
                ));
            }
            TransitionEvent::Exhausted { node_id, attempts } => {
                let mut patch =
                    NodeStatusPatch::status_only(node_id.as_str(), NodeStatus::Escalated);
                patch.attempt = Some(*attempts);
                plan.node_patches.push(patch);
                plan.bump_run_generation = true;
                plan.significant_transition = true;
            }
            TransitionEvent::Settled {
                node_id,
                final_status,
            } => {
                plan.node_patches.push(NodeStatusPatch::status_only(
                    node_id.as_str(),
                    *final_status,
                ));
                plan.bump_run_generation = true;
                plan.significant_transition = true;
            }
            TransitionEvent::RunCompleted { terminal_status } => {
                plan.new_run_status = Some(match terminal_status {
                    TerminalStatus::Completed => RunStatus::Completed,
                    TerminalStatus::Cleared => RunStatus::Cancelled,
                });
                plan.bump_run_generation = true;
                plan.significant_transition = true;
            }
        }
    }
    plan
}
