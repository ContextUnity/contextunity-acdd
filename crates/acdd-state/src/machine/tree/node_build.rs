//! Subtree materialization inputs and `GateNodeRecord` construction.

use crate::types::{
    GateNodeRecord, IsolationMode, NodeKind, NodeStatus, SubtaskRecord, TaskDependencyRecord,
};
use acdd_core::contracts::ids::{CommitOid, RunId, TaskRef};
use acdd_core::spec::{ExtendedScopeEntry, InvariantsState};
use serde_json::Value;
use std::collections::BTreeSet;

pub(crate) struct SubtreeOwner<'a> {
    pub run_id: &'a RunId,
    pub task_ref: Option<&'a TaskRef>,
    pub isolation: IsolationMode,
    pub branch: Option<&'a str>,
    pub worktree: Option<&'a str>,
    pub baseline_commit: Option<&'a CommitOid>,
    pub tags: &'a [String],
    pub base_scope: &'a [String],
    pub extended_scope: &'a [ExtendedScopeEntry],
    pub invariants: &'a InvariantsState,
    pub shard_item: Option<&'a Value>,
    pub shard_input: Option<&'a Value>,
}

pub(crate) struct SubtreeEmitState<'a> {
    pub nodes: &'a mut Vec<GateNodeRecord>,
    pub dependencies: &'a mut Vec<TaskDependencyRecord>,
    pub subtasks: &'a mut Vec<SubtaskRecord>,
    pub shard_inputs: &'a mut Vec<(String, Value)>,
    pub seq_counter: &'a mut u32,
    pub existing_task_refs: &'a mut BTreeSet<String>,
}

impl SubtreeEmitState<'_> {
    /// Allocates the next `seq_order`.
    pub(crate) fn next_seq(&mut self) -> u32 {
        let seq = *self.seq_counter;
        *self.seq_counter += 1;
        seq
    }

    /// Appends `node` (and its shard input, when present) and returns its index.
    pub(crate) fn push_node(&mut self, node: GateNodeRecord, shard_input: Option<&Value>) -> usize {
        if let Some(input) = shard_input {
            self.shard_inputs
                .push((node.node_id.as_str().to_owned(), input.clone()));
        }
        self.nodes.push(node);
        self.nodes.len() - 1
    }

    /// Appends the nodes, edges, subtasks, and shard inputs of a swarm materialization.
    pub(crate) fn extend_swarm(&mut self, mat: crate::machine::swarm::SwarmMaterialization) {
        self.nodes.extend(mat.added_nodes);
        self.dependencies.extend(mat.added_dependencies);
        self.subtasks.extend(mat.added_subtasks);
        self.shard_inputs.extend(mat.shard_inputs);
    }

    /// Appends a nested swarm materialization, completing the container at `container_idx` when it is empty.
    /// Returns whether open shards were added.
    pub(crate) fn absorb_swarm(
        &mut self,
        container_idx: usize,
        mat: crate::machine::swarm::SwarmMaterialization,
    ) -> bool {
        let empty = mat.empty_container;
        self.extend_swarm(mat);
        if empty {
            self.nodes[container_idx].complete();
        }
        !empty
    }
}

/// Per-node fields of a materialized graph node; the rest is inherited from the [`SubtreeOwner`].
pub(crate) struct NodeSpec {
    pub node_id: acdd_core::contracts::ids::NodeId,
    pub parent_id: Option<acdd_core::contracts::ids::NodeId>,
    pub kind: NodeKind,
    pub gate_id: acdd_core::contracts::ids::NodeGateId,
    pub seq_order: u32,
    pub status: NodeStatus,
    pub max_attempts: u32,
    pub scope: Vec<String>,
}

pub(crate) fn make_node_record(owner: &SubtreeOwner<'_>, spec: NodeSpec) -> GateNodeRecord {
    let NodeSpec {
        node_id,
        parent_id,
        kind,
        gate_id,
        seq_order,
        status,
        max_attempts,
        scope,
    } = spec;
    GateNodeRecord {
        run_id: owner.run_id.clone(),
        node_id,
        parent_id,
        kind,
        task_ref: owner.task_ref.cloned(),
        gate_id,
        seq_order,
        status,
        node_version: 1,
        isolation: owner.isolation,
        attempt: 0,
        cycle_count: 0,
        max_attempts,
        claim_revision: 0,
        contract_revision: 1,
        worker_id: None,
        session_fingerprint: None,
        branch: owner.branch.map(str::to_owned),
        worktree: owner.worktree.map(str::to_owned),
        baseline_commit: owner.baseline_commit.cloned(),
        claim_tree: None,
        accepted_tree: None,
        accepted_definition_digest: None,
        tags: owner.tags.to_vec(),
        invariants: owner.invariants.clone(),
        scope,
        extended_scope: owner.extended_scope.to_vec(),
        active_span_id: None,
        last_session_id: None,
        reuse_count: 0,
        last_context_tokens: None,
    }
}
