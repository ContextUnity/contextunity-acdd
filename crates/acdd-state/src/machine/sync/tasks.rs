//! Task dependency and task-node reconciliation for pure `sync` planning.

use super::patch::{cancel_node, upsert_reconciled_node, PatchAccumulator};
use super::readiness::{ordered_children_ids, reconcile_ordered_sequence};
use crate::machine::schedule::is_dep_satisfied_against_statuses;
use crate::types::{
    ClaimOutcomePatch, GateNodeRecord, NodeKind, NodeStatus, RunGraphSnapshot, SubtaskRecord,
    TaskDependencyRecord, ValidatedObservations,
};
use acdd_core::ids::TaskRef;
use acdd_spec::SubtaskStatus;
use std::collections::{BTreeMap, BTreeSet};

pub(super) struct SyncPlanBuilder<'a> {
    pub(super) acc: PatchAccumulator<'a>,
    pub(super) completed_tasks: BTreeSet<&'a TaskRef>,
    pub(super) existing_by_id: BTreeMap<&'a str, &'a GateNodeRecord>,
    pub(super) target_by_id: BTreeMap<&'a str, &'a GateNodeRecord>,
    pub(super) claim_patches: Vec<ClaimOutcomePatch>,
    pub(super) new_subtasks: Vec<SubtaskRecord>,
    pub(super) added_dependencies: Vec<TaskDependencyRecord>,
    pub(super) removed_dependencies: Vec<TaskDependencyRecord>,
    pub(super) added_nodes: Vec<GateNodeRecord>,
}

impl<'a> SyncPlanBuilder<'a> {
    pub(super) fn new(snapshot: &'a RunGraphSnapshot, target: &'a RunGraphSnapshot) -> Self {
        Self {
            acc: PatchAccumulator::new(),
            completed_tasks: snapshot
                .nodes
                .iter()
                .filter(|n| n.kind == NodeKind::Task && n.status == NodeStatus::Completed)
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
            claim_patches: Vec::new(),
            new_subtasks: Vec::new(),
            added_dependencies: Vec::new(),
            removed_dependencies: Vec::new(),
            added_nodes: Vec::new(),
        }
    }
}

fn dep_satisfied_for_sync(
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

fn reconcile_task_dependencies(
    snapshot: &RunGraphSnapshot,
    target: &RunGraphSnapshot,
    obs: &ValidatedObservations,
    task_ref: &TaskRef,
    completed_tasks: &BTreeSet<&TaskRef>,
    added_dependencies: &mut Vec<TaskDependencyRecord>,
    removed_dependencies: &mut Vec<TaskDependencyRecord>,
) -> bool {
    let target_deps: Vec<&TaskDependencyRecord> = target
        .dependencies
        .iter()
        .filter(|d| &d.task_ref == task_ref)
        .collect();
    for t_dep in &target_deps {
        if !snapshot.dependencies.iter().any(|d| {
            d.task_ref == t_dep.task_ref
                && d.depends_on_workspace == t_dep.depends_on_workspace
                && d.depends_on_run_id == t_dep.depends_on_run_id
                && d.depends_on_ref == t_dep.depends_on_ref
        }) {
            let mut dep = (*t_dep).clone();
            dep.satisfied = dep_satisfied_for_sync(snapshot, completed_tasks, t_dep, obs);
            added_dependencies.push(dep);
        }
    }
    for existing_dep in snapshot
        .dependencies
        .iter()
        .filter(|d| &d.task_ref == task_ref)
    {
        if !target_deps.iter().any(|d| {
            d.depends_on_workspace == existing_dep.depends_on_workspace
                && d.depends_on_run_id == existing_dep.depends_on_run_id
                && d.depends_on_ref == existing_dep.depends_on_ref
        }) {
            removed_dependencies.push(existing_dep.clone());
        }
    }
    target_deps
        .iter()
        .all(|d| dep_satisfied_for_sync(snapshot, completed_tasks, d, obs))
}

impl<'a> SyncPlanBuilder<'a> {
    pub(super) fn reconcile_existing_task(
        &mut self,
        snapshot: &'a RunGraphSnapshot,
        target: &RunGraphSnapshot,
        obs: &ValidatedObservations,
        rebind_profile: bool,
        pre_ok: bool,
        existing_task: &'a GateNodeRecord,
    ) {
        let task_ref = existing_task
            .task_ref
            .as_ref()
            .expect("task nodes have task_ref");
        let Some(t_task) = self
            .target_by_id
            .get(existing_task.node_id.as_str())
            .copied()
        else {
            if !matches!(
                existing_task.status,
                NodeStatus::Completed | NodeStatus::Cancelled
            ) {
                cancel_node(
                    snapshot,
                    existing_task,
                    &obs.now_utc,
                    &mut self.acc,
                    &mut self.claim_patches,
                    None,
                );
                for child in snapshot
                    .nodes
                    .iter()
                    .filter(|n| n.parent_id.as_deref() == Some(existing_task.node_id.as_str()))
                {
                    cancel_node(
                        snapshot,
                        child,
                        &obs.now_utc,
                        &mut self.acc,
                        &mut self.claim_patches,
                        None,
                    );
                }
            }
            return;
        };
        if matches!(
            existing_task.status,
            NodeStatus::Completed | NodeStatus::Cancelled
        ) {
            return;
        }

        for sub in target
            .subtasks
            .iter()
            .filter(|s| s.node_id == existing_task.node_id)
        {
            let mut merged = sub.clone();
            if let Some(prev) = snapshot
                .subtasks
                .iter()
                .find(|s| s.node_id == sub.node_id && s.subtask_ref == sub.subtask_ref)
            {
                let has_prev_ev = prev
                    .evidence
                    .as_deref()
                    .is_some_and(|ev| !ev.trim().is_empty());
                if prev.status != SubtaskStatus::Pending || has_prev_ev {
                    merged.status = prev.status;
                    if has_prev_ev {
                        merged.evidence = prev.evidence.clone();
                    }
                }
            }
            self.new_subtasks.push(merged);
        }

        let remaining_deps_satisfied = reconcile_task_dependencies(
            snapshot,
            target,
            obs,
            task_ref,
            &self.completed_tasks,
            &mut self.added_dependencies,
            &mut self.removed_dependencies,
        );
        let existing_children: Vec<&GateNodeRecord> = snapshot
            .nodes
            .iter()
            .filter(|n| n.parent_id.as_deref() == Some(existing_task.node_id.as_str()))
            .collect();
        let any_child_started = existing_children.iter().any(|c| {
            c.claim_revision > 0
                || matches!(
                    c.status,
                    NodeStatus::InProgress
                        | NodeStatus::Completed
                        | NodeStatus::Stale
                        | NodeStatus::Escalated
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
        upsert_reconciled_node(&mut self.acc, existing_task, new_task_status, t_task, &inv);
        if new_task_status == NodeStatus::Ready {
            if let Some(ref pid) = existing_task.parent_id {
                if self.acc.status(snapshot, &self.added_nodes, pid) == Some(NodeStatus::Pending) {
                    self.acc
                        .set_status(snapshot, &mut self.added_nodes, pid, NodeStatus::Ready);
                }
            }
        }

        for &child in &existing_children {
            if matches!(child.status, NodeStatus::Completed | NodeStatus::Cancelled) {
                continue;
            }
            if rebind_profile && !self.target_by_id.contains_key(child.node_id.as_str()) {
                cancel_node(
                    snapshot,
                    child,
                    &obs.now_utc,
                    &mut self.acc,
                    &mut self.claim_patches,
                    Some((&t_task.tags, &t_task.scope, &inv)),
                );
            } else {
                let demoted = if new_task_status == NodeStatus::Pending
                    && child.status == NodeStatus::Ready
                    && child.claim_revision == 0
                {
                    NodeStatus::Pending
                } else {
                    child.status
                };
                let gate_template = self
                    .target_by_id
                    .get(child.node_id.as_str())
                    .copied()
                    .unwrap_or(t_task);
                upsert_reconciled_node(&mut self.acc, child, demoted, gate_template, &inv);
            }
        }

        let mut task_added_gates = Vec::new();
        if rebind_profile {
            for t_gate in target
                .nodes
                .iter()
                .filter(|n| n.parent_id.as_deref() == Some(existing_task.node_id.as_str()))
            {
                if !self.existing_by_id.contains_key(t_gate.node_id.as_str()) {
                    let mut gate = t_gate.clone();
                    gate.status = NodeStatus::Pending;
                    gate.invariants = inv.clone();
                    gate.extended_scope = existing_task.extended_scope.clone();
                    task_added_gates.push(gate);
                }
            }
        }
        if matches!(new_task_status, NodeStatus::Ready | NodeStatus::InProgress) {
            let ordered_gates =
                ordered_children_ids(&existing_task.node_id, snapshot, target, &task_added_gates);
            reconcile_ordered_sequence(
                &ordered_gates,
                rebind_profile,
                snapshot,
                target,
                &mut task_added_gates,
                &mut self.acc,
                None,
            );
        }
        self.added_nodes.extend(task_added_gates);
    }

    pub(super) fn instantiate_new_task(
        &mut self,
        snapshot: &'a RunGraphSnapshot,
        target: &RunGraphSnapshot,
        obs: &ValidatedObservations,
        pre_ok: bool,
        t_task: &GateNodeRecord,
    ) {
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
                && self.acc.status(snapshot, &self.added_nodes, block_id)
                    == Some(NodeStatus::Pending)
            {
                self.acc
                    .set_status(snapshot, &mut self.added_nodes, block_id, NodeStatus::Ready);
            }
        }
        let task_deps: Vec<&TaskDependencyRecord> = target
            .dependencies
            .iter()
            .filter(|d| &d.task_ref == tref)
            .collect();
        let deps_satisfied = pre_ok
            && task_deps
                .iter()
                .all(|d| dep_satisfied_for_sync(snapshot, &self.completed_tasks, d, obs));
        for dep in task_deps {
            let mut dep = dep.clone();
            dep.satisfied = dep_satisfied_for_sync(snapshot, &self.completed_tasks, &dep, obs);
            self.added_dependencies.push(dep);
        }
        self.new_subtasks.extend(
            target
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
        for (g_idx, t_gate) in target
            .nodes
            .iter()
            .filter(|n| n.parent_id.as_deref() == Some(t_task.node_id.as_str()))
            .enumerate()
        {
            let mut gate = t_gate.clone();
            gate.status = if deps_satisfied && g_idx == 0 {
                NodeStatus::Ready
            } else {
                NodeStatus::Pending
            };
            self.added_nodes.push(gate);
        }
    }
}
