//! Patch accumulation and graph traversal helpers for pure `sync` planning.

use crate::machine::graph::{
    active_claim_for_node, is_swarm_container_node, resolve_gate_def_in_snapshot,
    sw_over_spec_tasks,
};
use crate::machine::inputs::{MachineGateDef, MachineProfileInput};
use crate::machine::schedule::is_dep_satisfied_against_statuses;
use crate::machine::tree::nav::collect_descendant_nodes;
use crate::types::{
    ClaimOutcome, ClaimOutcomePatch, GateNodeRecord, NodeStatus, NodeStatusPatch, RunGraphSnapshot,
    TaskDependencyRecord, ValidatedObservations,
};
use crate::workflow::when::WhenExpr;
use acdd_core::contracts::ids::TaskRef;
use acdd_core::errors::{AcddError, ErrorCode};
use acdd_core::spec::InvariantsState;
use std::collections::{BTreeMap, BTreeSet};

/// Accumulates deduplicated node patches keyed by `node_id` plus CAS `watch_ids`.
pub(super) struct PatchAccumulator<'a> {
    pub(super) patches: Vec<NodeStatusPatch>,
    index_by_id: BTreeMap<String, usize>,
    pub(super) watch_ids: BTreeSet<&'a str>,
}

impl<'a> PatchAccumulator<'a> {
    pub(super) fn new() -> Self {
        Self {
            patches: Vec::new(),
            index_by_id: BTreeMap::new(),
            watch_ids: BTreeSet::new(),
        }
    }

    pub(super) fn upsert(
        &mut self,
        node: &'a GateNodeRecord,
        mutate: impl FnOnce(&mut NodeStatusPatch),
    ) {
        self.watch_ids.insert(node.node_id.as_str());
        let idx = *self
            .index_by_id
            .entry(node.node_id.as_str().to_owned())
            .or_insert_with(|| {
                let idx = self.patches.len();
                self.patches.push(NodeStatusPatch::status_only(
                    node.node_id.as_str(),
                    node.status,
                ));
                idx
            });
        mutate(&mut self.patches[idx]);
    }

    pub(super) fn effective_status(&self, node: &GateNodeRecord) -> NodeStatus {
        self.index_by_id
            .get(node.node_id.as_str())
            .map_or(node.status, |&i| self.patches[i].new_status)
    }

    pub(super) fn status(
        &self,
        snap: &'a RunGraphSnapshot,
        added: &[GateNodeRecord],
        id: &str,
    ) -> Option<NodeStatus> {
        snap.nodes
            .iter()
            .find(|n| n.node_id.as_str() == id)
            .map(|n| self.effective_status(n))
            .or_else(|| {
                added
                    .iter()
                    .find(|n| n.node_id.as_str() == id)
                    .map(|n| n.status)
            })
    }

    pub(super) fn set_status(
        &mut self,
        snap: &'a RunGraphSnapshot,
        added: &mut [GateNodeRecord],
        id: &str,
        status: NodeStatus,
    ) {
        if let Some(n) = snap.nodes.iter().find(|n| n.node_id.as_str() == id) {
            self.upsert(n, |patch| patch.new_status = status);
        } else if let Some(n) = added.iter_mut().find(|n| n.node_id.as_str() == id) {
            n.status = status;
        }
    }

    /// Reconciles `node` to `status`, carrying the target `template`'s tags and scope.
    pub(super) fn upsert_reconciled_node(
        &mut self,
        node: &'a GateNodeRecord,
        status: NodeStatus,
        template: &GateNodeRecord,
        invariants: &InvariantsState,
    ) {
        self.upsert(node, |patch| {
            patch.new_status = status;
            patch.tags = Some(template.tags.clone());
            patch.scope = Some(template.scope.clone());
            patch.invariants = Some(invariants.clone());
        });
    }

    /// Cancels an unfinished `node` and its active claim, optionally stamping target metadata.
    pub(super) fn cancel_node(
        &mut self,
        snapshot: &'a RunGraphSnapshot,
        node: &'a GateNodeRecord,
        now_utc: &str,
        claim_patches: &mut Vec<ClaimOutcomePatch>,
        metadata: Option<(&[String], &[String], &InvariantsState)>,
    ) {
        if matches!(node.status, NodeStatus::Completed | NodeStatus::Cancelled) {
            return;
        }
        if let Some(active) = active_claim_for_node(snapshot, node.node_id.as_str()) {
            claim_patches.push(ClaimOutcomePatch {
                node_id: node.node_id.clone(),
                claim_revision: active.claim_revision,
                outcome: ClaimOutcome::Cancelled,
                ended_at: now_utc.to_owned(),
            });
        }
        self.upsert(node, |patch| {
            patch.new_status = NodeStatus::Cancelled;
            if let Some((tags, scope, inv)) = metadata {
                patch.tags = Some(tags.to_vec());
                patch.scope = Some(scope.to_vec());
                patch.invariants = Some(inv.clone());
            }
        });
    }

    /// Cancels `node` and every descendant.
    pub(super) fn cancel_subtree(
        &mut self,
        snapshot: &'a RunGraphSnapshot,
        node: &'a GateNodeRecord,
        now_utc: &str,
        claim_patches: &mut Vec<ClaimOutcomePatch>,
    ) {
        self.cancel_node(snapshot, node, now_utc, claim_patches, None);
        for child in collect_descendant_nodes(snapshot, node.node_id.as_str()) {
            self.cancel_node(snapshot, child, now_utc, claim_patches, None);
        }
    }

    /// Whether an ancestor reached from `parent_id` is completed or cancelled after the
    /// accumulated patches.
    pub(super) fn has_completed_or_cancelled_ancestor<'b>(
        &self,
        snapshot: &'b RunGraphSnapshot,
        target_by_id: &BTreeMap<&'b str, &'b GateNodeRecord>,
        mut parent_id: Option<&'b str>,
    ) -> bool {
        while let Some(pid) = parent_id {
            if let Some(parent) = snapshot.nodes.iter().find(|n| n.node_id.as_str() == pid) {
                if matches!(
                    self.effective_status(parent),
                    NodeStatus::Completed | NodeStatus::Cancelled
                ) {
                    return true;
                }
                parent_id = parent.parent_id.as_ref().map(|p| p.as_str());
            } else if let Some(t_parent) = target_by_id.get(pid) {
                parent_id = t_parent.parent_id.as_ref().map(|p| p.as_str());
            } else {
                break;
            }
        }
        false
    }
}

pub(super) fn is_target_precompleted_skip(t_node: &GateNodeRecord) -> bool {
    t_node.status == NodeStatus::Completed && t_node.claim_revision == 0
}

pub(super) fn rebind_active_subtree_err(msg: impl Into<String>) -> AcddError {
    AcddError::new(ErrorCode::WorkflowSchemaInvalid, msg).with_hint(
        "run 'acdd reopen' before rebinding active conditional or deferred swarm subtrees",
    )
}

pub(super) fn gate_has_dynamic_when(gate: &MachineGateDef) -> bool {
    gate.when
        .as_deref()
        .and_then(|w| WhenExpr::parse(w).ok()) // allow-discard: invalid `when` expr rejected by workflow validation
        .is_some_and(|e| e.references_dynamic_when())
}

pub(super) fn swarm_has_runtime_when(gates: &[MachineGateDef]) -> bool {
    gates.iter().any(|g| {
        g.when
            .as_deref()
            .and_then(|w| WhenExpr::parse(w).ok()) // allow-discard: invalid `when` expr rejected by workflow validation
            .is_some_and(|e| e.references_runtime_namespace())
            || swarm_has_runtime_when(&g.children)
    })
}

pub(super) fn is_deferred_swarm_def(node: &GateNodeRecord, gate: &MachineGateDef) -> bool {
    let Some(ref sw) = gate.swarm else {
        return true;
    };
    node.parent_id.is_some()
        || !sw_over_spec_tasks(&sw.over, false)
        || gate.when.is_some()
        || swarm_has_runtime_when(&sw.gates)
}

pub(super) fn is_static_spec_swarm_materialized(
    target: &RunGraphSnapshot,
    profile: &MachineProfileInput,
    target_swarm: &GateNodeRecord,
    spec_tasks_empty: bool,
) -> Result<bool, AcddError> {
    if target_swarm.parent_id.is_some() || !is_swarm_container_node(target, target_swarm) {
        return Ok(false);
    }
    let gate_def = resolve_gate_def_in_snapshot(target, profile, target_swarm)?;
    let Some(ref sw) = gate_def.swarm else {
        return Ok(false);
    };
    if !sw_over_spec_tasks(&sw.over, false) {
        return Ok(false);
    }
    if target.nodes.iter().any(|n| {
        n.parent_id.as_ref().map(|p| p.as_str()) == Some(target_swarm.node_id.as_str())
            && n.is_shard_root()
    }) {
        return Ok(true);
    }
    Ok(spec_tasks_empty && gate_def.when.is_none() && !swarm_has_runtime_when(&sw.gates))
}

pub(super) fn dep_satisfied_for_sync(
    snapshot: &RunGraphSnapshot,
    completed_tasks: &BTreeSet<&TaskRef>,
    dep: &TaskDependencyRecord,
    obs: &ValidatedObservations,
) -> bool {
    let mut probe = dep.clone();
    probe.satisfied = snapshot.dependencies.iter().any(|d| {
        d.task_ref == dep.task_ref
            && d.depends_on_workspace == dep.depends_on_workspace
            && d.depends_on_run_id == dep.depends_on_run_id
            && d.depends_on_ref == dep.depends_on_ref
            && d.satisfied
    });
    is_dep_satisfied_against_statuses(
        &snapshot.run.run_id,
        &probe,
        |r| completed_tasks.contains(r),
        obs,
    )
}

pub(super) fn reconcile_task_dependencies(
    snapshot: &RunGraphSnapshot,
    target: &RunGraphSnapshot,
    obs: &ValidatedObservations,
    task_ref: &TaskRef,
    completed_tasks: &BTreeSet<&TaskRef>,
    added_dependencies: &mut Vec<TaskDependencyRecord>,
    removed_dependencies: &mut Vec<TaskDependencyRecord>,
) -> bool {
    let existing_deps: Vec<&TaskDependencyRecord> = snapshot
        .dependencies
        .iter()
        .filter(|d| &d.task_ref == task_ref)
        .collect();
    let target_deps: Vec<&TaskDependencyRecord> = target
        .dependencies
        .iter()
        .filter(|d| &d.task_ref == task_ref)
        .collect();
    let dep_eq = |a: &TaskDependencyRecord, b: &TaskDependencyRecord| {
        a.depends_on_workspace == b.depends_on_workspace
            && a.depends_on_run_id == b.depends_on_run_id
            && a.depends_on_ref == b.depends_on_ref
    };
    for old in &existing_deps {
        if !target_deps.iter().any(|new_d| dep_eq(old, new_d)) {
            removed_dependencies.push((*old).clone());
        }
    }
    let mut remaining_deps_satisfied = true;
    for t_dep in &target_deps {
        let sat = dep_satisfied_for_sync(snapshot, completed_tasks, t_dep, obs);
        if !sat {
            remaining_deps_satisfied = false;
        }
        if !existing_deps.iter().any(|old| dep_eq(old, t_dep)) {
            let mut added = (*t_dep).clone();
            added.satisfied = sat;
            added_dependencies.push(added);
        }
    }
    remaining_deps_satisfied
}
