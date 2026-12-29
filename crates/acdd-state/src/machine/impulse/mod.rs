//! Pure deterministic `Impulse` transition reducer (`INV-STATE-IMPULSE-SINGLE-REDUCER`).
//!
//! Reduces ordered [`TransitionEventEnvelope`] slices into a single [`TransitionPlan`] with zero I/O.
//! All live `claim`, `extend-scope`, `verify`, and `submit` transitions flow through
//! [`reduce_live_transition`], which delegates semantic state mutations exclusively to [`reduce_events`].

use crate::types::{
    ArtifactKind, NodeStatus, NodeStatusPatch, PatchField, RunGraphSnapshot, RunStatus,
    StoragePreconditions, TerminalStatus, TransitionEvent, TransitionEventEnvelope, TransitionPlan,
};
use acdd_core::contracts::ids::{NodeId, RunId, WorkerId};
use std::collections::BTreeMap;

/// Pure result of dispatching a live gate transition through `machine::impulse`.
#[derive(Debug, Clone)]
pub(crate) struct ImpulseTransition {
    /// Storage transition plan applied atomically inside `StateTx`.
    pub(crate) plan: TransitionPlan,
    /// Unstamped domain events derived from the transition for post-commit outbox/telemetry.
    pub(crate) events: Vec<TransitionEvent>,
}

/// Upsert-merge helper ensuring one [`NodeStatusPatch`] per `node_id` in `plan.node_patches`.
fn upsert_patch<'a>(
    plan: &'a mut TransitionPlan,
    node_id: &NodeId,
    new_status: NodeStatus,
) -> &'a mut NodeStatusPatch {
    if let Some(pos) = plan.node_patches.iter().position(|p| p.node_id == *node_id) {
        let patch = &mut plan.node_patches[pos];
        patch.new_status = new_status;
        return patch;
    }
    plan.node_patches
        .push(NodeStatusPatch::status_only(node_id.as_str(), new_status));
    plan.node_patches
        .last_mut()
        .expect("just pushed NodeStatusPatch")
}

/// Reduce an ordered batch of [`TransitionEventEnvelope`] records into a deterministic
/// [`TransitionPlan`] without mutating the input snapshot or performing any I/O.
///
/// Multiple events targeting the same `node_id` merge into a single [`NodeStatusPatch`].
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
    };
    for env in events {
        match &env.event {
            TransitionEvent::Claimed {
                node_id,
                claim_revision,
                worker_id,
                ..
            } => {
                let patch = upsert_patch(&mut plan, node_id, NodeStatus::InProgress);
                patch.claim_revision = Some(*claim_revision);
                patch.worker_id = PatchField::Set(worker_id.clone());
                plan.bump_run_generation = true;
            }
            TransitionEvent::ScopeAutoAdmitted { node_id, paths } => {
                if let Some(node) = snapshot.nodes.iter().find(|n| n.node_id == *node_id) {
                    let patch = upsert_patch(&mut plan, node_id, node.status);
                    let mut extended = patch
                        .extended_scope
                        .clone()
                        .unwrap_or_else(|| node.extended_scope.clone());
                    for p in paths {
                        if !extended.iter().any(|e| e.path == *p) {
                            extended.push(acdd_core::spec::ExtendedScopeEntry {
                                path: p.clone(),
                                reason: "auto:lazy_scope".to_owned(),
                            });
                        }
                    }
                    patch.extended_scope = Some(extended);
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
                upsert_patch(&mut plan, node_id, *new_status);
                plan.bump_run_generation = true;
            }
            TransitionEvent::BarrierParked { node_id, .. } => {
                upsert_patch(&mut plan, node_id, NodeStatus::Pending);
            }
            TransitionEvent::Exhausted { node_id, attempts } => {
                let patch = upsert_patch(&mut plan, node_id, NodeStatus::Escalated);
                patch.attempt = Some(*attempts);
                plan.bump_run_generation = true;
            }
            TransitionEvent::Settled {
                node_id,
                final_status,
            } => {
                upsert_patch(&mut plan, node_id, *final_status);
                plan.bump_run_generation = true;
            }
            TransitionEvent::RunCompleted { terminal_status } => {
                plan.new_run_status = Some(match terminal_status {
                    TerminalStatus::Completed => RunStatus::Completed,
                    TerminalStatus::Cleared => RunStatus::Cancelled,
                });
                plan.bump_run_generation = true;
            }
        }
    }
    plan
}

/// Overlay ONLY non-event storage/CAS fields from `storage_overlay` onto the plan reduced by
/// [`reduce_events`]. Never overwrites `new_status` or `new_run_status`.
fn reduce_live_transition(
    snapshot: &RunGraphSnapshot,
    events: Vec<TransitionEvent>,
    storage_overlay: TransitionPlan,
) -> ImpulseTransition {
    let envelopes = stamp_envelopes(&snapshot.run.run_id, 0, &events);
    let mut plan = reduce_events(snapshot, &envelopes);
    plan.preconditions = storage_overlay.preconditions;
    plan.bump_run_generation = plan.bump_run_generation || storage_overlay.bump_run_generation;
    plan.new_root_cycle_count = storage_overlay.new_root_cycle_count;
    plan.completed_at = storage_overlay.completed_at;
    plan.dependency_patches = storage_overlay.dependency_patches;
    plan.claim_patches = storage_overlay.claim_patches;
    plan.new_artifacts = storage_overlay.new_artifacts;
    plan.new_blackboard = storage_overlay.new_blackboard;
    plan.blackboard_patches = storage_overlay.blackboard_patches;
    plan.new_subtasks = storage_overlay.new_subtasks;

    for patch in &mut plan.node_patches {
        let Some(ov) = storage_overlay
            .node_patches
            .iter()
            .find(|p| p.node_id == patch.node_id)
        else {
            continue;
        };
        if patch.attempt.is_none() {
            patch.attempt = ov.attempt;
        }
        patch.cycle_count = ov.cycle_count;
        if patch.claim_revision.is_none() {
            patch.claim_revision = ov.claim_revision;
        }
        patch.contract_revision = ov.contract_revision;
        if patch.worker_id.is_unset() {
            patch.worker_id = ov.worker_id.clone();
        }
        patch.session_fingerprint = ov.session_fingerprint.clone();
        patch.branch = ov.branch.clone();
        patch.worktree = ov.worktree.clone();
        patch.baseline_commit = ov.baseline_commit.clone();
        patch.claim_tree = ov.claim_tree.clone();
        patch.accepted_tree = ov.accepted_tree.clone();
        patch.accepted_definition_digest = ov.accepted_definition_digest.clone();
        patch.tags = ov.tags.clone();
        patch.invariants = ov.invariants.clone();
        patch.scope = ov.scope.clone();
        if ov.extended_scope.is_some() {
            patch.extended_scope = ov.extended_scope.clone();
        }
        patch.active_span_id = ov.active_span_id.clone();
        patch.last_session_id = ov.last_session_id.clone();
        patch.reuse_count = ov.reuse_count;
        patch.last_context_tokens = ov.last_context_tokens.clone();
    }

    ImpulseTransition { plan, events }
}

/// Detect nodes parked at a parallel barrier from `Findings` artifacts with `barrier_pending: true`.
fn barrier_parked_nodes(plan: &TransitionPlan) -> BTreeMap<String, String> {
    let mut parked = BTreeMap::new();
    for art in &plan.new_artifacts {
        if art.kind != ArtifactKind::Findings {
            continue;
        }
        if let Ok(val) = serde_json::from_str::<serde_json::Value>(&art.payload_json) {
            if val.get("barrier_pending").and_then(|v| v.as_bool()) == Some(true) {
                let reason = val
                    .get("summary")
                    .and_then(|v| v.as_str())
                    .unwrap_or("barrier_pending")
                    .to_owned();
                parked.insert(art.node_id.as_str().to_owned(), reason);
            }
        }
    }
    parked
}

/// Emit `Exhausted`, `BarrierParked`, or `Settled` for every patched node other than `primary_node_id`.
fn push_secondary_events(
    snapshot: &RunGraphSnapshot,
    plan: &TransitionPlan,
    primary_node_id: Option<&NodeId>,
    parked: &BTreeMap<String, String>,
    events: &mut Vec<TransitionEvent>,
) {
    for patch in &plan.node_patches {
        if primary_node_id.is_some_and(|p| p == &patch.node_id) {
            continue;
        }
        if patch.new_status == NodeStatus::Escalated {
            let attempts = patch
                .attempt
                .or_else(|| {
                    snapshot
                        .nodes
                        .iter()
                        .find(|n| n.node_id == patch.node_id)
                        .map(|n| n.attempt)
                })
                .unwrap_or(0);
            events.push(TransitionEvent::Exhausted {
                node_id: patch.node_id.clone(),
                attempts,
            });
        } else if let Some(reason) = parked.get(patch.node_id.as_str()) {
            events.push(TransitionEvent::BarrierParked {
                node_id: patch.node_id.clone(),
                reason: reason.clone(),
            });
        } else {
            events.push(TransitionEvent::Settled {
                node_id: patch.node_id.clone(),
                final_status: patch.new_status,
            });
        }
    }
}

fn push_run_completed_event(plan: &TransitionPlan, events: &mut Vec<TransitionEvent>) {
    if let Some(run_status) = plan.new_run_status {
        let terminal_status = match run_status {
            RunStatus::Completed => Some(TerminalStatus::Completed),
            RunStatus::Cancelled => Some(TerminalStatus::Cleared),
            RunStatus::Active => None,
        };
        if let Some(terminal_status) = terminal_status {
            events.push(TransitionEvent::RunCompleted { terminal_status });
        }
    }
}

/// Reduce a manual or lazy `extend-scope` transition through [`reduce_live_transition`].
pub(crate) fn reduce_scope_admission(
    snapshot: &RunGraphSnapshot,
    storage_overlay: TransitionPlan,
) -> ImpulseTransition {
    let mut events = Vec::new();
    for patch in &storage_overlay.node_patches {
        let prev_paths: Vec<&str> = snapshot
            .nodes
            .iter()
            .find(|n| n.node_id == patch.node_id)
            .map(|n| n.extended_scope.iter().map(|e| e.path.as_str()).collect())
            .unwrap_or_default();
        let paths: Vec<String> = patch
            .extended_scope
            .as_deref()
            .unwrap_or(&[])
            .iter()
            .filter(|e| !prev_paths.contains(&e.path.as_str()))
            .map(|e| e.path.clone())
            .collect();
        if !paths.is_empty() {
            events.push(TransitionEvent::ScopeAutoAdmitted {
                node_id: patch.node_id.clone(),
                paths,
            });
        }
    }
    reduce_live_transition(snapshot, events, storage_overlay)
}

/// Reduce a gate `claim` transition (plus any parent container activations) through [`reduce_live_transition`].
pub(crate) fn reduce_claim(
    snapshot: &RunGraphSnapshot,
    primary_node_id: &NodeId,
    claim_revision: u32,
    worker_id: &WorkerId,
    scope: &[String],
    storage_overlay: TransitionPlan,
) -> ImpulseTransition {
    let mut events = vec![TransitionEvent::Claimed {
        node_id: primary_node_id.clone(),
        claim_revision,
        worker_id: worker_id.clone(),
        scope: scope.to_vec(),
    }];
    let parked = barrier_parked_nodes(&storage_overlay);
    push_secondary_events(
        snapshot,
        &storage_overlay,
        Some(primary_node_id),
        &parked,
        &mut events,
    );
    reduce_live_transition(snapshot, events, storage_overlay)
}

/// Reduce a `verify` completion and optional failure transition through [`reduce_live_transition`].
pub(crate) fn reduce_verify(
    snapshot: &RunGraphSnapshot,
    node_id: &NodeId,
    claim_revision: u32,
    execution_digest: &str,
    passed: bool,
    failure_overlay: Option<TransitionPlan>,
) -> (Vec<TransitionEvent>, Option<TransitionPlan>) {
    let mut events = vec![TransitionEvent::Verified {
        node_id: node_id.clone(),
        claim_revision,
        execution_digest: execution_digest.to_owned(),
        passed,
    }];
    let Some(overlay) = failure_overlay else {
        return (events, None);
    };
    let reduced = reduce_submit(snapshot, node_id, claim_revision, false, overlay);
    events.extend(reduced.events);
    (events, Some(reduced.plan))
}

/// Reduce a `submit` (`pass` or `reject`) transition through [`reduce_live_transition`].
pub(crate) fn reduce_submit(
    snapshot: &RunGraphSnapshot,
    primary_node_id: &NodeId,
    claim_revision: u32,
    passed: bool,
    storage_overlay: TransitionPlan,
) -> ImpulseTransition {
    let parked = barrier_parked_nodes(&storage_overlay);
    let mut events = Vec::new();
    if let Some(primary_patch) = storage_overlay
        .node_patches
        .iter()
        .find(|p| p.node_id == *primary_node_id)
    {
        if passed {
            events.push(TransitionEvent::Passed {
                node_id: primary_node_id.clone(),
                claim_revision,
                new_status: primary_patch.new_status,
            });
        } else {
            events.push(TransitionEvent::Rejected {
                node_id: primary_node_id.clone(),
                claim_revision,
                new_status: primary_patch.new_status,
            });
            if primary_patch.new_status == NodeStatus::Escalated {
                let attempts = primary_patch
                    .attempt
                    .or_else(|| {
                        snapshot
                            .nodes
                            .iter()
                            .find(|n| n.node_id == *primary_node_id)
                            .map(|n| n.attempt)
                    })
                    .unwrap_or(0);
                events.push(TransitionEvent::Exhausted {
                    node_id: primary_node_id.clone(),
                    attempts,
                });
            } else if let Some(reason) = parked.get(primary_node_id.as_str()) {
                events.push(TransitionEvent::BarrierParked {
                    node_id: primary_node_id.clone(),
                    reason: reason.clone(),
                });
            }
        }
    }
    push_secondary_events(
        snapshot,
        &storage_overlay,
        Some(primary_node_id),
        &parked,
        &mut events,
    );
    push_run_completed_event(&storage_overlay, &mut events);
    reduce_live_transition(snapshot, events, storage_overlay)
}

/// Stamp unstamped [`TransitionEvent`] records with `schema_version = 1` and committed `write_seq`.
pub(crate) fn stamp_envelopes(
    run_id: &RunId,
    write_seq: u64,
    events: &[TransitionEvent],
) -> Vec<TransitionEventEnvelope> {
    events
        .iter()
        .cloned()
        .map(|ev| TransitionEventEnvelope::new(write_seq, run_id.clone(), ev))
        .collect()
}
