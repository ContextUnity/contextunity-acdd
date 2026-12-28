//! Gate-def lookup, relative gate targets, `container_scope`, and preconditions.

use super::nav::{ancestors, collect_descendant_nodes, find_shard_root};
use crate::machine::inputs::{MachineGateDef, MachineProfileInput};
use crate::types::{
    GateNodeRecord, NodeKind, RunGraphSnapshot, StoragePreconditions, SubtaskRecord,
};
use acdd_core::contracts::ids::{GateId, NodeCursor, TaskRef};
use acdd_core::errors::{AcddError, ErrorCode};
use std::collections::BTreeSet;

/// Resolve a relative gate reference (`pass:` or `fail:` route target) by searching
/// immediate `parent_id` siblings first, then walking ancestor levels upward.
pub(crate) fn resolve_relative_gate_target<'a>(
    snapshot: &'a RunGraphSnapshot,
    from: &GateNodeRecord,
    target_gate_id: &str,
) -> Option<&'a GateNodeRecord> {
    let mut cur = Some(from);
    while let Some(node) = cur {
        if let Some(found) = snapshot
            .nodes
            .iter()
            .find(|n| n.parent_id == node.parent_id && n.gate_id.as_str() == target_gate_id)
        {
            return Some(found);
        }
        cur = node
            .parent_id
            .as_ref()
            .and_then(|pid| snapshot.nodes.iter().find(|n| n.node_id == *pid));
    }
    None
}

fn resolve_enclosing_swarm_gate_def<'a>(
    snapshot: &RunGraphSnapshot,
    profile: &'a MachineProfileInput,
    node: &GateNodeRecord,
    gates: &[GateId],
) -> Result<Option<&'a MachineGateDef>, AcddError> {
    let Some(root) = find_shard_root(snapshot, node) else {
        return Ok(None);
    };
    let Some(pid) = root.parent_id.as_ref() else {
        return Ok(None);
    };
    let swarm_container = snapshot
        .nodes
        .iter()
        .find(|n| n.node_id == *pid)
        .ok_or_else(|| {
            AcddError::new(
                ErrorCode::WorkflowSchemaInvalid,
                format!(
                    "shard '{}' references missing enclosing swarm parent '{pid}'",
                    root.node_id
                ),
            )
        })?;
    let container_def = resolve_gate_def_in_snapshot(snapshot, profile, swarm_container)?;
    let Some(sw) = container_def.swarm.as_ref() else {
        return Ok(None);
    };
    if sw.gates.is_empty() && gates.len() == 1 && gates[0] == container_def.id {
        return Ok(Some(container_def));
    }
    Ok(find_root_gate_def(&sw.gates, gates))
}

fn resolve_task_gate_def_in_snapshot<'a>(
    snapshot: &RunGraphSnapshot,
    profile: &'a MachineProfileInput,
    node: &GateNodeRecord,
    gates: &[GateId],
) -> Result<&'a MachineGateDef, AcddError> {
    if let Some(found) = resolve_enclosing_swarm_gate_def(snapshot, profile, node, gates)? {
        return Ok(found);
    }
    let mut matches = Vec::new();
    collect_swarm_path_matches(&profile.gates, gates, &mut matches);
    match matches.as_slice() {
        [only] => Ok(only),
        found => Err(AcddError::new(
            ErrorCode::WorkflowSchemaInvalid,
            format!(
                "{} shard gate definitions for '{}' in profile '{}'",
                if found.is_empty() { "no" } else { "ambiguous" },
                node.node_id,
                profile.profile_id
            ),
        )),
    }
}

/// Resolve the `MachineGateDef` corresponding to `node` using `snapshot` `parent_id` links
/// for arbitrarily nested root, shard, and nested `swarm:` trees.
pub fn resolve_gate_def_in_snapshot<'a>(
    snapshot: &RunGraphSnapshot,
    profile: &'a MachineProfileInput,
    node: &GateNodeRecord,
) -> Result<&'a MachineGateDef, AcddError> {
    if node.is_shard_root() {
        return Err(AcddError::new(
            ErrorCode::WorkflowSchemaInvalid,
            format!(
                "shard container '{}' has no single gate definition",
                node.node_id
            ),
        ));
    }
    if node.kind == NodeKind::Container && node.node_id.as_str().starts_with("tasks#") {
        if let Some(found) = profile
            .gates
            .iter()
            .find(|g| g.id.as_str() == node.gate_id.as_str())
        {
            return Ok(found);
        }
    }
    match NodeCursor::from_node_id(node.node_id.as_str()) {
        Ok(NodeCursor::Root(gates)) => {
            find_root_gate_def(&profile.gates, &gates).ok_or_else(|| {
                AcddError::new(
                    ErrorCode::WorkflowSchemaInvalid,
                    format!(
                        "no gate definition for root node '{}' in profile '{}'",
                        node.node_id, profile.profile_id
                    ),
                )
            })
        }
        Ok(NodeCursor::Task { gates, .. }) => {
            resolve_task_gate_def_in_snapshot(snapshot, profile, node, &gates)
        }
        Err(err) => Err(err.into()),
    }
}

/// Collect every swarm-shard definition matching `path`, including nested swarms behind a direct match.
fn collect_swarm_path_matches<'a>(
    gates: &'a [MachineGateDef],
    path: &[GateId],
    out: &mut Vec<&'a MachineGateDef>,
) {
    for gate in gates {
        if let Some(ref sw) = gate.swarm {
            if sw.gates.is_empty() && path.len() == 1 && path[0] == gate.id {
                out.push(gate);
            }
            out.extend(find_root_gate_def(&sw.gates, path));
            collect_swarm_path_matches(&sw.gates, path, out);
        }
        collect_swarm_path_matches(&gate.children, path, out);
    }
}

fn find_root_gate_def<'a>(
    items: &'a [MachineGateDef],
    path: &[GateId],
) -> Option<&'a MachineGateDef> {
    let (mut gates, mut found) = (items, None);
    for gid in path {
        let gate = gates.iter().find(|g| &g.id == gid)?;
        found = Some(gate);
        gates = &gate.children;
    }
    found
}

/// Return the effective admitted scope (`scope ∪ extended_scope`) for a node.
///
/// For shard-nested gates/containers, unions the enclosing ancestor chain up to the shard-root
/// with the node's `scope ∪ extended_scope`. For a shard-root, unions its own `scope ∪ extended_scope`
/// with its descendant shard gates. For root nodes, returns the node's own `scope ∪ extended_scope`.
pub fn container_scope(snapshot: &RunGraphSnapshot, node: &GateNodeRecord) -> Vec<String> {
    let (mut combined, mut seen) = (Vec::new(), BTreeSet::new());
    let mut push_node = |src: &GateNodeRecord| {
        for s in src
            .scope
            .iter()
            .chain(src.extended_scope.iter().map(|e| &e.path))
        {
            if seen.insert(s.clone()) {
                combined.push(s.clone());
            }
        }
    };
    if node.task_ref.is_none() {
        push_node(node);
    } else if node.is_shard_root() {
        push_node(node);
        for d in collect_descendant_nodes(snapshot, node.node_id.as_str()) {
            if d.task_ref == node.task_ref {
                push_node(d);
            }
        }
    } else {
        let mut chain = Vec::new();
        for c in ancestors(snapshot, node).take_while(|p| p.task_ref == node.task_ref) {
            chain.push(c);
            if c.is_shard_root() {
                break;
            }
        }
        chain.into_iter().rev().for_each(push_node);
    }
    combined
}

/// Build `StoragePreconditions` asserting `runs.generation` and `node_version` for a set of nodes.
pub fn build_preconditions(
    snapshot: &RunGraphSnapshot,
    node_ids: &[&str],
    primary_node: Option<&GateNodeRecord>,
) -> StoragePreconditions {
    let mut preconditions = StoragePreconditions {
        expected_run_generation: snapshot.run.generation,
        expected_node_versions: Vec::new(),
        expected_claim_revision: primary_node
            .and_then(|n| (n.claim_revision > 0).then_some(n.claim_revision)),
        expected_contract_revision: primary_node.map(|n| n.contract_revision),
        expected_worker_id: primary_node.and_then(|n| n.worker_id.clone()),
        required_predecessor_trees: Vec::new(),
    };
    preconditions.expect_snapshot_versions(snapshot, node_ids);
    preconditions
}

/// Fail closed with `GateVerificationFailed` if any shard subtask is incomplete or lacks evidence.
pub(crate) fn validate_shard_subtasks_complete<'a>(
    task_ref: &TaskRef,
    subtasks: impl IntoIterator<Item = &'a SubtaskRecord>,
) -> Result<(), AcddError> {
    for sub in subtasks {
        if !matches!(
            sub.status,
            acdd_core::spec::SubtaskStatus::Completed | acdd_core::spec::SubtaskStatus::Cancelled
        ) {
            return Err(AcddError::new(
                ErrorCode::GateVerificationFailed,
                format!(
                    "cannot complete task '{task_ref}': subtask '{}' is '{}' (expected completed or cancelled)",
                    sub.subtask_ref, sub.status
                ),
            ));
        }
        if !sub
            .evidence
            .as_deref()
            .is_some_and(|e| !e.trim().is_empty())
        {
            return Err(AcddError::new(
                ErrorCode::GateVerificationFailed,
                format!(
                    "cannot complete task '{task_ref}': subtask '{}' missing non-empty evidence",
                    sub.subtask_ref
                ),
            ));
        }
    }
    Ok(())
}
