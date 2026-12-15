//! Task dependency and task-node reconciliation for pure `sync` planning.

use super::patch::{
    dep_satisfied_for_sync, gate_has_dynamic_when, is_static_spec_swarm_materialized,
    is_target_precompleted_skip, rebind_active_subtree_err, reconcile_task_dependencies,
    PatchAccumulator,
};
use super::readiness::reconcile_container_children;
use crate::machine::graph::{
    collect_descendant_nodes, is_swarm_container_node, resolve_gate_def_in_snapshot,
};
use crate::machine::inputs::MachineProfileInput;
use crate::types::{
    ClaimOutcomePatch, GateNodeRecord, NodeKind, NodeStatus, RunGraphSnapshot, SubtaskRecord,
    TaskDependencyRecord, ValidatedObservations,
};
use acdd_core::contracts::ids::TaskRef;
use acdd_core::errors::{AcddError, ErrorCode};
use acdd_spec::SubtaskStatus;
use std::collections::{BTreeMap, BTreeSet};

pub(super) struct SyncPlanBuilder<'a> {
    /// Run graph being reconciled.
    snapshot: &'a RunGraphSnapshot,
    /// Fresh graph built from the target spec and profile.
    target: &'a RunGraphSnapshot,
    pub(super) acc: PatchAccumulator<'a>,
    pub(super) completed_tasks: BTreeSet<&'a TaskRef>,
    pub(super) existing_by_id: BTreeMap<&'a str, &'a GateNodeRecord>,
    pub(super) target_by_id: BTreeMap<&'a str, &'a GateNodeRecord>,
    pub(super) spec_tasks_empty: bool,
    pub(super) claim_patches: Vec<ClaimOutcomePatch>,
    pub(super) new_subtasks: Vec<SubtaskRecord>,
    pub(super) added_dependencies: Vec<TaskDependencyRecord>,
    pub(super) removed_dependencies: Vec<TaskDependencyRecord>,
    pub(super) added_nodes: Vec<GateNodeRecord>,
}

impl<'a> SyncPlanBuilder<'a> {
    pub(super) fn new(
        snapshot: &'a RunGraphSnapshot,
        target: &'a RunGraphSnapshot,
        spec_tasks_empty: bool,
    ) -> Self {
        Self {
            snapshot,
            target,
            acc: PatchAccumulator::new(),
            completed_tasks: snapshot
                .nodes
                .iter()
                .filter(|n| n.is_shard_root() && n.status == NodeStatus::Completed)
                .filter_map(|n| n.task_ref.as_ref())
                .collect(),
            existing_by_id: snapshot
                .nodes
                .iter()
                .map(|n| (n.node_id.as_str(), n))
                .collect(),
            target_by_id: target
                .nodes
                .iter()
                .map(|n| (n.node_id.as_str(), n))
                .collect(),
            spec_tasks_empty,
            claim_patches: Vec::new(),
            new_subtasks: Vec::new(),
            added_dependencies: Vec::new(),
            removed_dependencies: Vec::new(),
            added_nodes: Vec::new(),
        }
    }
}

impl<'a> SyncPlanBuilder<'a> {
    pub(super) fn reconcile_existing_task(
        &mut self,
        current_profile: &MachineProfileInput,
        target_profile: &MachineProfileInput,
        obs: &ValidatedObservations,
        rebind_profile: bool,
        pre_ok: bool,
        existing_task: &'a GateNodeRecord,
    ) -> Result<(), AcddError> {
        let task_ref = existing_task
            .task_ref
            .as_ref()
            .expect("shard root nodes have task_ref");
        let Some(t_task) = self
            .target_by_id
            .get(existing_task.node_id.as_str())
            .copied()
        else {
            let parent_swarm = existing_task
                .parent_id
                .as_deref()
                .and_then(|pid| self.existing_by_id.get(pid).copied());
            let target_parent = parent_swarm.and_then(|p| {
                self.target_by_id
                    .get(p.node_id.as_str())
                    .copied()
                    .or_else(|| {
                        (p.parent_id.is_none() && is_swarm_container_node(self.snapshot, p))
                            .then(|| {
                                self.target.nodes.iter().find(|t| {
                                    t.parent_id.is_none()
                                        && is_swarm_container_node(self.target, t)
                                        && t.gate_id == p.gate_id
                                })
                            })
                            .flatten()
                    })
            });
            let removed_from_spec = target_parent.is_some_and(|tp| {
                is_static_spec_swarm_materialized(
                    self.target,
                    target_profile,
                    tp,
                    self.spec_tasks_empty,
                )
            });
            if removed_from_spec {
                if !matches!(
                    self.acc.effective_status(existing_task),
                    NodeStatus::Completed | NodeStatus::Cancelled
                ) {
                    self.acc.cancel_subtree(
                        self.snapshot,
                        existing_task,
                        &obs.now_utc,
                        &mut self.claim_patches,
                    );
                }
                return Ok(());
            }
            if !rebind_profile
                || matches!(
                    self.acc.effective_status(existing_task),
                    NodeStatus::Completed | NodeStatus::Cancelled
                )
            {
                return Ok(());
            }
            return Err(rebind_active_subtree_err(format!(
                "cannot rebind workflow with active runtime/deferred shard '{}'",
                existing_task.node_id
            )));
        };

        if matches!(
            existing_task.status,
            NodeStatus::Completed | NodeStatus::Cancelled
        ) {
            return Ok(());
        }

        for sub in self
            .target
            .subtasks
            .iter()
            .filter(|s| s.node_id == existing_task.node_id)
        {
            if !self
                .snapshot
                .subtasks
                .iter()
                .any(|s| s.node_id == existing_task.node_id && s.subtask_ref == sub.subtask_ref)
            {
                let mut inserted = sub.clone();
                inserted.status = SubtaskStatus::Pending;
                inserted.evidence = None;
                self.new_subtasks.push(inserted);
            }
        }

        let remaining_deps_satisfied = reconcile_task_dependencies(
            self.snapshot,
            self.target,
            obs,
            task_ref,
            &self.completed_tasks,
            &mut self.added_dependencies,
            &mut self.removed_dependencies,
        );
        let existing_descendants: Vec<&GateNodeRecord> =
            collect_descendant_nodes(self.snapshot, &existing_task.node_id)
                .into_iter()
                .filter(|n| n.task_ref.as_ref() == Some(task_ref))
                .collect();
        let any_child_started = existing_descendants.iter().any(|c| {
            c.claim_revision > 0
                || matches!(
                    c.status,
                    NodeStatus::InProgress | NodeStatus::Completed | NodeStatus::Stale
                )
        });
        let new_task_status =
            if existing_task.status == NodeStatus::Pending && pre_ok && remaining_deps_satisfied {
                NodeStatus::Ready
            } else if existing_task.status == NodeStatus::Ready
                && existing_task.claim_revision == 0
                && (!pre_ok || !remaining_deps_satisfied)
                && !any_child_started
            {
                NodeStatus::Pending
            } else {
                existing_task.status
            };

        let mut inv = existing_task.invariants.clone();
        inv.applicable = t_task.invariants.applicable.clone();
        self.acc
            .upsert_reconciled_node(existing_task, new_task_status, t_task, &inv);
        if new_task_status == NodeStatus::Ready {
            if let Some(ref pid) = existing_task.parent_id {
                if self.acc.status(self.snapshot, &self.added_nodes, pid)
                    == Some(NodeStatus::Pending)
                {
                    self.acc.set_status(
                        self.snapshot,
                        &mut self.added_nodes,
                        pid,
                        NodeStatus::Ready,
                    );
                }
            }
        }

        for &child in &existing_descendants {
            if matches!(child.status, NodeStatus::Completed | NodeStatus::Cancelled) {
                continue;
            }
            let demoted = if new_task_status == NodeStatus::Pending
                && child.status == NodeStatus::Ready
                && child.claim_revision == 0
            {
                NodeStatus::Pending
            } else {
                child.status
            };
            if rebind_profile {
                let child_is_swarm = is_swarm_container_node(self.snapshot, child);
                if child_is_swarm
                    && !self
                        .snapshot
                        .nodes
                        .iter()
                        .any(|n| n.parent_id.as_deref() == Some(child.node_id.as_str()))
                {
                    let old_def =
                        resolve_gate_def_in_snapshot(self.snapshot, current_profile, child).ok();
                    let new_def =
                        resolve_gate_def_in_snapshot(self.snapshot, target_profile, child).ok();
                    if old_def != new_def {
                        return Err(rebind_active_subtree_err(format!(
                            "cannot rebind active 0-child deferred swarm container '{}'",
                            child.node_id
                        )));
                    }
                }
                match self.target_by_id.get(child.node_id.as_str()).copied() {
                    Some(t_node)
                        if t_node.kind != child.kind
                            || is_swarm_container_node(self.target, t_node) != child_is_swarm =>
                    {
                        return Err(AcddError::new(
                            ErrorCode::WorkflowSchemaInvalid,
                            format!(
                                "cannot rebind gate '{}' across node kind change ({} -> {})",
                                child.node_id, child.kind, t_node.kind
                            ),
                        ));
                    }
                    Some(t_node) => {
                        if is_target_precompleted_skip(t_node) {
                            return Err(rebind_active_subtree_err(format!(
                                "cannot rebind non-terminal node '{}' to pre-completed skip",
                                child.node_id
                            )));
                        }
                        let old_when =
                            resolve_gate_def_in_snapshot(self.snapshot, current_profile, child)
                                .ok()
                                .and_then(|g| g.when.as_deref());
                        let new_def =
                            resolve_gate_def_in_snapshot(self.target, target_profile, t_node).ok();
                        if new_def.is_some_and(|g| {
                            gate_has_dynamic_when(g) && old_when != g.when.as_deref()
                        }) {
                            return Err(rebind_active_subtree_err(format!(
                                "cannot introduce dynamic when: on active shard node '{}'",
                                child.node_id
                            )));
                        }
                        self.acc
                            .upsert_reconciled_node(child, demoted, t_node, &inv);
                    }
                    None => self.acc.cancel_node(
                        self.snapshot,
                        child,
                        &obs.now_utc,
                        &mut self.claim_patches,
                        Some((&t_task.tags, &t_task.scope, &inv)),
                    ),
                }
            } else {
                let gate_template = self
                    .target_by_id
                    .get(child.node_id.as_str())
                    .copied()
                    .unwrap_or(t_task);
                self.acc
                    .upsert_reconciled_node(child, demoted, gate_template, &inv);
            }
        }

        let mut task_added_gates = Vec::new();
        if rebind_profile {
            for t_gate in self
                .target
                .nodes
                .iter()
                .filter(|n| n.task_ref.as_ref() == Some(task_ref) && !n.is_shard_root())
            {
                if !self.existing_by_id.contains_key(t_gate.node_id.as_str())
                    && !self.acc.has_completed_or_cancelled_ancestor(
                        self.snapshot,
                        &self.target_by_id,
                        t_gate.parent_id.as_deref(),
                    )
                {
                    if resolve_gate_def_in_snapshot(self.target, target_profile, t_gate)
                        .ok()
                        .is_some_and(gate_has_dynamic_when)
                    {
                        return Err(rebind_active_subtree_err(format!(
                            "cannot introduce dynamic when: gate '{}' on active shard '{}'",
                            t_gate.node_id, existing_task.node_id
                        )));
                    }
                    let mut gate = t_gate.clone();
                    if !is_target_precompleted_skip(t_gate) {
                        gate.status = NodeStatus::Pending;
                    }
                    gate.invariants = inv.clone();
                    gate.extended_scope = existing_task.extended_scope.clone();
                    task_added_gates.push(gate);
                }
            }
        }
        if matches!(new_task_status, NodeStatus::Ready | NodeStatus::InProgress) {
            reconcile_container_children(
                &existing_task.node_id,
                rebind_profile,
                self.snapshot,
                self.target,
                &mut task_added_gates,
                &mut self.acc,
                Some(target_profile),
            );
        }
        if rebind_profile {
            for &child in &existing_descendants {
                if child.kind == NodeKind::Container
                    && is_swarm_container_node(self.snapshot, child)
                    && child.status == NodeStatus::Pending
                    && self.acc.effective_status(child) == NodeStatus::Ready
                    && !self
                        .snapshot
                        .nodes
                        .iter()
                        .chain(task_added_gates.iter())
                        .any(|n| n.parent_id.as_deref() == Some(child.node_id.as_str()))
                {
                    return Err(rebind_active_subtree_err(format!(
                        "cannot promote 0-child deferred swarm container '{}' during rebind",
                        child.node_id
                    )));
                }
            }
        }
        self.added_nodes.extend(task_added_gates);
        Ok(())
    }

    pub(super) fn instantiate_new_task(
        &mut self,
        profile: &MachineProfileInput,
        obs: &ValidatedObservations,
        pre_ok: bool,
        t_task: &GateNodeRecord,
    ) {
        if self.acc.has_completed_or_cancelled_ancestor(
            self.snapshot,
            &self.target_by_id,
            t_task.parent_id.as_deref(),
        ) {
            return;
        }
        let tref = t_task.task_ref.as_ref().expect("task nodes have task_ref");
        if let Some(ref block_id) = t_task.parent_id {
            if !self.existing_by_id.contains_key(block_id.as_str())
                && !self.added_nodes.iter().any(|n| &n.node_id == block_id)
            {
                if let Some(t_block) = self.target_by_id.get(block_id.as_str()) {
                    let mut block = (*t_block).clone();
                    block.status = if pre_ok {
                        NodeStatus::Ready
                    } else {
                        NodeStatus::Pending
                    };
                    self.added_nodes.push(block);
                }
            } else if pre_ok
                && self.acc.status(self.snapshot, &self.added_nodes, block_id)
                    == Some(NodeStatus::Pending)
            {
                self.acc.set_status(
                    self.snapshot,
                    &mut self.added_nodes,
                    block_id,
                    NodeStatus::Ready,
                );
            }
        }
        let task_deps: Vec<&TaskDependencyRecord> = self
            .target
            .dependencies
            .iter()
            .filter(|d| &d.task_ref == tref)
            .collect();
        let deps_satisfied = pre_ok
            && task_deps
                .iter()
                .all(|d| dep_satisfied_for_sync(self.snapshot, &self.completed_tasks, d, obs));
        for dep in task_deps {
            let mut dep = dep.clone();
            dep.satisfied = dep_satisfied_for_sync(self.snapshot, &self.completed_tasks, &dep, obs);
            self.added_dependencies.push(dep);
        }
        self.new_subtasks.extend(
            self.target
                .subtasks
                .iter()
                .filter(|s| s.node_id == t_task.node_id)
                .cloned(),
        );

        let mut added_task = t_task.clone();
        added_task.status = if deps_satisfied {
            NodeStatus::Ready
        } else {
            NodeStatus::Pending
        };
        self.added_nodes.push(added_task);
        let mut new_shard_children: Vec<GateNodeRecord> = self
            .target
            .nodes
            .iter()
            .filter(|n| n.task_ref.as_ref() == Some(tref) && !n.is_shard_root())
            .map(|t_gate| {
                let mut gate = t_gate.clone();
                if !is_target_precompleted_skip(t_gate) {
                    gate.status = NodeStatus::Pending;
                }
                gate
            })
            .collect();
        if deps_satisfied {
            reconcile_container_children(
                &t_task.node_id,
                false,
                self.snapshot,
                self.target,
                &mut new_shard_children,
                &mut self.acc,
                Some(profile),
            );
        }
        self.added_nodes.extend(new_shard_children);
    }
}
