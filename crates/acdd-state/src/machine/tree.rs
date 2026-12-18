//! Pure `parent_id` tree queries, `container_scope`, gate-def lookup, and preconditions.

use crate::machine::inputs::{MachineGateDef, MachineProfileInput};
use crate::types::{
    GateNodeRecord, IsolationMode, NodeKind, NodeStatus, NodeStatusPatch, RunGraphSnapshot,
    StoragePreconditions, SubtaskRecord, TaskDependencyRecord, TransitionPlan,
};
use acdd_core::contracts::ids::{CommitOid, GateId, NodeCursor, RunId, TaskRef};
use acdd_core::errors::{AcddError, ErrorCode};
use acdd_spec::{ExtendedScopeEntry, InvariantsState};
use serde_json::Value;
use std::collections::BTreeSet;

pub use crate::machine::inputs::effective_task_tags;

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
                .push((node.node_id.clone(), input.clone()));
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
    pub node_id: String,
    pub parent_id: Option<String>,
    pub kind: NodeKind,
    pub gate_id: String,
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

pub(crate) fn shares_parallel_ancestor(
    snapshot: &RunGraphSnapshot,
    profile: &MachineProfileInput,
    a: &GateNodeRecord,
    b: &GateNodeRecord,
) -> bool {
    ancestors(snapshot, a).skip(1).any(|p| {
        resolve_gate_def_in_snapshot(snapshot, profile, p)
            .is_ok_and(|g| g.mode == acdd_core::GateMode::Parallel || g.swarm.is_some())
            && ancestors(snapshot, b)
                .skip(1)
                .any(|bp| bp.node_id == p.node_id)
    })
}

/// Find a node record in `snapshot` by canonical `node_id`.
pub fn find_node<'a>(
    snapshot: &'a RunGraphSnapshot,
    node_id: &str,
) -> Result<&'a GateNodeRecord, AcddError> {
    snapshot
        .nodes
        .iter()
        .find(|n| n.node_id == node_id)
        .ok_or_else(|| {
            AcddError::new(
                ErrorCode::WorkflowSchemaInvalid,
                format!(
                    "node '{node_id}' does not exist in run '{}'",
                    snapshot.run.run_id
                ),
            )
        })
}

pub(crate) fn ancestors<'a>(
    snapshot: &'a RunGraphSnapshot,
    start: &'a GateNodeRecord,
) -> impl Iterator<Item = &'a GateNodeRecord> {
    std::iter::successors(Some(start), |cur| {
        cur.parent_id
            .as_deref()
            .and_then(|pid| snapshot.nodes.iter().find(|n| n.node_id == pid))
    })
}

/// Return the owning shard-root container (`kind == Container && task_ref.is_some() && gate_id == "__task__"`)
/// for `node` by walking `parent_id` upward (returning `Some(node)` if `node` is already a shard-root).
pub fn find_shard_root<'a>(
    snapshot: &'a RunGraphSnapshot,
    node: &'a GateNodeRecord,
) -> Option<&'a GateNodeRecord> {
    node.task_ref.as_ref()?;
    ancestors(snapshot, node).find(|n| n.is_shard_root())
}

/// Return all enclosing `swarm:` containers from `node` outward to root (nearest first).
pub(crate) fn enclosing_swarm_containers<'a>(
    snapshot: &'a RunGraphSnapshot,
    node: &'a GateNodeRecord,
) -> Vec<&'a GateNodeRecord> {
    ancestors(snapshot, node)
        .filter(|n| is_swarm_container_node(snapshot, n))
        .collect()
}

/// Collect all shard-root containers (`kind == Container && task_ref.is_some() && gate_id == "__task__"`)
/// along `node`'s `parent_id` ancestor chain (innermost first).
pub(crate) fn collect_shard_root_ancestors<'a>(
    snapshot: &'a RunGraphSnapshot,
    node: &'a GateNodeRecord,
) -> Vec<&'a GateNodeRecord> {
    if node.task_ref.is_none() {
        return Vec::new();
    }
    ancestors(snapshot, node)
        .filter(|n| n.is_shard_root())
        .collect()
}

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
            .find(|n| n.parent_id == node.parent_id && n.gate_id == target_gate_id)
        {
            return Some(found);
        }
        cur = node
            .parent_id
            .as_deref()
            .and_then(|pid| snapshot.nodes.iter().find(|n| n.node_id == pid));
    }
    None
}

/// Collect all descendant nodes of `root_id` across `snapshot` and `added` in order.
pub(crate) fn collect_descendant_nodes_with_added<'a>(
    snapshot: &'a RunGraphSnapshot,
    added: &'a [GateNodeRecord],
    root_id: &str,
) -> Vec<&'a GateNodeRecord> {
    let mut out = Vec::new();
    let mut seen: BTreeSet<&str> = BTreeSet::new();
    let mut frontier = vec![root_id];
    while let Some(pid) = frontier.pop() {
        for n in snapshot.nodes.iter().chain(added.iter()) {
            if n.parent_id.as_deref() == Some(pid) && seen.insert(n.node_id.as_str()) {
                out.push(n);
                frontier.push(n.node_id.as_str());
            }
        }
    }
    out
}

/// Collect all descendant nodes of `root_id` in snapshot order.
pub(crate) fn collect_descendant_nodes<'a>(
    snapshot: &'a RunGraphSnapshot,
    root_id: &str,
) -> Vec<&'a GateNodeRecord> {
    collect_descendant_nodes_with_added(snapshot, &[], root_id)
}

/// Construct a [`NodeStatusPatch`] that clears active claim ownership (and optionally accepted tree/digest).
pub(crate) fn clear_claim_patch(
    node_id: &str,
    status: NodeStatus,
    clear_accepted: bool,
) -> NodeStatusPatch {
    let mut patch = NodeStatusPatch::status_only(node_id, status);
    if clear_accepted {
        patch.accepted_tree = Some(None);
        patch.accepted_definition_digest = Some(None);
    }
    patch.worker_id = Some(None);
    patch.session_fingerprint = Some(None);
    patch.active_span_id = Some(None);
    patch
}

/// Effective post-transition status of `node_id` given pending `patches`.
pub(crate) fn effective_node_status(
    snapshot: &RunGraphSnapshot,
    patches: &[NodeStatusPatch],
    node_id: &str,
) -> Option<NodeStatus> {
    if let Some(patch) = patches.iter().rev().find(|p| p.node_id == node_id) {
        return Some(patch.new_status);
    }
    snapshot
        .nodes
        .iter()
        .find(|n| n.node_id == node_id)
        .map(|n| n.status)
}

/// Watches `node_id` and merges `patch` into `plan`, or only sets its status for `status_only`.
pub(crate) fn upsert_patch<'a>(
    watch_ids: &mut Vec<&'a str>,
    plan: &mut TransitionPlan,
    node_id: &'a str,
    patch: NodeStatusPatch,
    status_only: Option<NodeStatus>,
) {
    if !watch_ids.contains(&node_id) {
        watch_ids.push(node_id);
    }
    match status_only {
        Some(status) => plan.set_node_status(node_id, status),
        None => plan.merge_node_patch(patch),
    }
}

pub(crate) fn reset_subtree<'a>(
    snapshot: &'a RunGraphSnapshot,
    node: &'a GateNodeRecord,
    status: NodeStatus,
    clear_claims: bool,
    exclude_id: Option<&str>,
    watch_ids: &mut Vec<&'a str>,
    plan: &mut TransitionPlan,
) {
    if is_precompleted_skip(snapshot, &plan.node_patches, node)
        || effective_node_status(snapshot, &plan.node_patches, &node.node_id)
            == Some(NodeStatus::Cancelled)
    {
        return;
    }
    let id = node.node_id.as_str();
    if exclude_id != Some(id) {
        let patch = if clear_claims {
            clear_claim_patch(id, status, true)
        } else {
            let mut p = NodeStatusPatch::status_only(id, status);
            p.accepted_tree = Some(None);
            p.accepted_definition_digest = Some(None);
            p
        };
        upsert_patch(watch_ids, plan, id, patch, None);
    }
    if node.kind == NodeKind::Container {
        for c in snapshot
            .nodes
            .iter()
            .filter(|n| n.parent_id.as_deref() == Some(id))
        {
            reset_subtree(
                snapshot,
                c,
                NodeStatus::Pending,
                clear_claims,
                exclude_id,
                watch_ids,
                plan,
            );
        }
    }
}

/// Return `true` when effective status is `Completed` or `Cancelled`.
pub(crate) fn is_terminal_eff(
    snapshot: &RunGraphSnapshot,
    patches: &[NodeStatusPatch],
    node_id: &str,
) -> bool {
    matches!(
        effective_node_status(snapshot, patches, node_id),
        Some(NodeStatus::Completed | NodeStatus::Cancelled)
    )
}

/// Return `true` when `node` was pre-completed via `when: false` (or as an all-skipped container)
/// rather than executed via a claim or normal container completion.
pub(crate) fn is_precompleted_skip(
    snapshot: &RunGraphSnapshot,
    patches: &[NodeStatusPatch],
    node: &GateNodeRecord,
) -> bool {
    !node.is_shard_root()
        && effective_node_status(snapshot, patches, &node.node_id) == Some(NodeStatus::Completed)
        && node.claim_revision == 0
        && node.accepted_tree.is_none()
        && !patches.iter().rev().any(|p| {
            p.node_id == node.node_id && p.accepted_tree.as_ref().is_some_and(Option::is_some)
        })
}

/// Return `true` when `container` progresses its direct children linearly (`mode: linear` or shard root).
pub(crate) fn is_linear_container(
    snapshot: &RunGraphSnapshot,
    profile: &MachineProfileInput,
    container: &GateNodeRecord,
) -> bool {
    !is_swarm_container_node(snapshot, container)
        && (container.is_shard_root()
            || resolve_gate_def_in_snapshot(snapshot, profile, container)
                .is_ok_and(|g| g.mode == acdd_core::GateMode::Linear))
}

/// Return `true` when `candidate` is a recovery sibling in a linear container
/// (targeted by an earlier sibling's `fail:` route without any `pass:` targeting it).
pub(crate) fn is_recovery_gate_sibling(
    snapshot: &RunGraphSnapshot,
    profile: &MachineProfileInput,
    candidate: &GateNodeRecord,
) -> bool {
    if candidate.parent_id.is_none()
        && !is_pre_task_root_node(snapshot, candidate)
        && !is_post_task_root_node(snapshot, candidate)
    {
        return false;
    }
    if resolve_gate_def_in_snapshot(snapshot, profile, candidate).is_err() {
        return false;
    }
    let mut siblings: Vec<&GateNodeRecord> = snapshot
        .nodes
        .iter()
        .filter(|n| {
            n.parent_id == candidate.parent_id
                && (candidate.parent_id.is_some()
                    || (is_pre_task_root_node(snapshot, n)
                        == is_pre_task_root_node(snapshot, candidate)
                        && is_post_task_root_node(snapshot, n)
                            == is_post_task_root_node(snapshot, candidate)))
        })
        .collect();
    siblings.sort_by_key(|n| n.seq_order);
    let Some(cand_idx) = siblings.iter().position(|n| n.node_id == candidate.node_id) else {
        return false;
    };
    let sibling_targets_candidate = |sib: &GateNodeRecord, on_fail: bool| -> bool {
        std::iter::once(sib)
            .chain(collect_descendant_nodes(snapshot, &sib.node_id))
            .any(|from_node| {
                let Ok(def) = resolve_gate_def_in_snapshot(snapshot, profile, from_node) else {
                    return false;
                };
                let selectors: Vec<&str> = if on_fail {
                    def.fail.as_ref().map(|f| f.targets()).unwrap_or_default()
                } else {
                    def.pass.as_deref().into_iter().collect()
                };
                selectors.into_iter().any(|selector_id| {
                    resolve_relative_gate_target(snapshot, from_node, selector_id)
                        .is_some_and(|target| target.node_id == candidate.node_id)
                })
            })
    };
    let targeted_by_earlier_fail = siblings[..cand_idx]
        .iter()
        .any(|s| sibling_targets_candidate(s, true));
    let targeted_by_any_pass = siblings.iter().any(|s| sibling_targets_candidate(s, false));
    targeted_by_earlier_fail && !targeted_by_any_pass
}

pub(crate) fn has_next_non_recovery_linear_sibling(
    snapshot: &RunGraphSnapshot,
    profile: &MachineProfileInput,
    patches: &[NodeStatusPatch],
    start: &GateNodeRecord,
) -> bool {
    let mut cur = start;
    let mut seen: BTreeSet<&str> = BTreeSet::from([start.node_id.as_str()]);
    while let Some(next) = find_next_linear_sibling(snapshot, profile, patches, cur) {
        if !seen.insert(next.node_id.as_str()) {
            return false;
        }
        if !is_precompleted_skip(snapshot, patches, next) {
            return true;
        }
        if let Some(pid) = resolve_gate_def_in_snapshot(snapshot, profile, next)
            .ok()
            .and_then(|d| d.pass.as_deref())
        {
            let Some(target) = resolve_relative_gate_target(snapshot, next, pid) else {
                return false;
            };
            if target.seq_order <= next.seq_order
                || is_recovery_gate_sibling(snapshot, profile, target)
                || !seen.insert(target.node_id.as_str())
            {
                return false;
            }
            if !is_precompleted_skip(snapshot, patches, target)
                && !is_terminal_eff(snapshot, patches, &target.node_id)
            {
                return true;
            }
            cur = target;
            continue;
        }
        cur = next;
    }
    false
}

pub(crate) fn cancel_pending_recovery_siblings_if_terminal<'a>(
    snapshot: &'a RunGraphSnapshot,
    profile: &MachineProfileInput,
    parent_node: &GateNodeRecord,
    exclude_id: &str,
    watch_ids: &mut Vec<&'a str>,
    plan: &mut TransitionPlan,
) -> bool {
    if !is_linear_container(snapshot, profile, parent_node) {
        return false;
    }
    let incomplete: Vec<&'a GateNodeRecord> = snapshot
        .nodes
        .iter()
        .filter(|n| {
            n.parent_id.as_deref() == Some(parent_node.node_id.as_str())
                && n.node_id != exclude_id
                && !is_terminal_eff(snapshot, &plan.node_patches, &n.node_id)
        })
        .collect();
    if incomplete.is_empty()
        || !incomplete.iter().all(|n| {
            effective_node_status(snapshot, &plan.node_patches, &n.node_id)
                == Some(NodeStatus::Pending)
                && is_recovery_gate_sibling(snapshot, profile, n)
        })
    {
        return false;
    }
    for n in incomplete {
        upsert_patch(
            watch_ids,
            plan,
            n.node_id.as_str(),
            NodeStatusPatch::status_only(&n.node_id, NodeStatus::Cancelled),
            Some(NodeStatus::Cancelled),
        );
    }
    true
}

pub(crate) fn find_next_linear_sibling<'a>(
    snapshot: &'a RunGraphSnapshot,
    profile: &MachineProfileInput,
    patches: &[crate::types::NodeStatusPatch],
    cur_node: &GateNodeRecord,
) -> Option<&'a GateNodeRecord> {
    let pick_next = |same: &dyn Fn(&GateNodeRecord) -> bool| {
        snapshot
            .nodes
            .iter()
            .filter(|n| {
                n.node_id != cur_node.node_id
                    && n.seq_order > cur_node.seq_order
                    && same(n)
                    && !is_recovery_gate_sibling(snapshot, profile, n)
                    && (matches!(
                        effective_node_status(snapshot, patches, &n.node_id),
                        Some(NodeStatus::Pending | NodeStatus::Stale)
                    ) || is_precompleted_skip(snapshot, patches, n))
            })
            .min_by_key(|n| n.seq_order)
    };
    if let Some(ref pid) = cur_node.parent_id {
        let parent = find_node(snapshot, pid).ok()?;
        return is_linear_container(snapshot, profile, parent)
            .then(|| pick_next(&|n| n.parent_id.as_deref() == Some(pid.as_str())))
            .flatten();
    }
    if is_pre_task_root_node(snapshot, cur_node) {
        return pick_next(&|n| is_pre_task_root_node(snapshot, n));
    }
    if is_post_task_root_node(snapshot, cur_node) {
        return pick_next(&|n| is_post_task_root_node(snapshot, n));
    }
    (is_root_region_candidate(snapshot, cur_node)
        && !snapshot
            .nodes
            .iter()
            .any(|n| is_swarm_container_node(snapshot, n) || n.task_ref.is_some()))
    .then(|| pick_next(&|n| is_root_region_candidate(snapshot, n)))
    .flatten()
}

fn resolve_enclosing_swarm_gate_def<'a>(
    snapshot: &RunGraphSnapshot,
    profile: &'a MachineProfileInput,
    node: &GateNodeRecord,
    gates: &[GateId],
) -> Option<&'a MachineGateDef> {
    let swarm_container = find_shard_root(snapshot, node)?
        .parent_id
        .as_deref()
        .and_then(|pid| snapshot.nodes.iter().find(|n| n.node_id == pid))?;
    let container_def = resolve_gate_def_in_snapshot(snapshot, profile, swarm_container).ok()?;
    let sw = container_def.swarm.as_ref()?;
    if sw.gates.is_empty() && gates.len() == 1 && gates[0] == container_def.id {
        return Some(container_def);
    }
    find_root_gate_def(&sw.gates, gates)
}

fn resolve_task_gate_def_in_snapshot<'a>(
    snapshot: &RunGraphSnapshot,
    profile: &'a MachineProfileInput,
    node: &GateNodeRecord,
    gates: &[GateId],
) -> Result<&'a MachineGateDef, AcddError> {
    if let Some(found) = resolve_enclosing_swarm_gate_def(snapshot, profile, node, gates) {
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
    if node.kind == NodeKind::Container && node.node_id.starts_with("tasks#") {
        if let Some(found) = profile.gates.iter().find(|g| g.id.as_str() == node.gate_id) {
            return Ok(found);
        }
    }
    match NodeCursor::from_node_id(&node.node_id) {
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
        for d in collect_descendant_nodes(snapshot, &node.node_id) {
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

/// Return `true` when `node` is a `swarm:` (or legacy `tasks#<idx>`) container.
pub(crate) fn is_swarm_container_node(snapshot: &RunGraphSnapshot, node: &GateNodeRecord) -> bool {
    if node.kind != NodeKind::Container || node.is_shard_root() {
        return false;
    }
    if node.node_id.starts_with("tasks#") {
        return true;
    }
    !snapshot
        .nodes
        .iter()
        .any(|c| c.parent_id.as_deref() == Some(node.node_id.as_str()) && !c.is_shard_root())
}

fn is_root_region_candidate(snapshot: &RunGraphSnapshot, node: &GateNodeRecord) -> bool {
    let swarm_ancs: Vec<&str> = snapshot
        .nodes
        .iter()
        .filter(|n| is_swarm_container_node(snapshot, n))
        .flat_map(|n| ancestors(snapshot, n).skip(1))
        .map(|a| a.node_id.as_str())
        .collect();
    node.task_ref.is_none()
        && !is_swarm_container_node(snapshot, node)
        && !ancestors(snapshot, node).any(|a| swarm_ancs.contains(&a.node_id.as_str()))
}

/// Return `true` if `node` is a post-task root gate.
pub fn is_post_task_root_node(snapshot: &RunGraphSnapshot, node: &GateNodeRecord) -> bool {
    let max_seq = snapshot
        .nodes
        .iter()
        .filter(|n| is_swarm_container_node(snapshot, n) || n.task_ref.is_some())
        .map(|n| n.seq_order)
        .max();
    is_root_region_candidate(snapshot, node) && max_seq.is_some_and(|m| node.seq_order > m)
}

/// Return `true` if `node` is a pre-task root gate or container.
pub fn is_pre_task_root_node(snapshot: &RunGraphSnapshot, node: &GateNodeRecord) -> bool {
    let min_seq = snapshot
        .nodes
        .iter()
        .filter(|n| n.task_ref.is_none() && is_swarm_container_node(snapshot, n))
        .map(|n| n.seq_order)
        .min();
    is_root_region_candidate(snapshot, node) && min_seq.is_some_and(|m| node.seq_order < m)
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

/// Return the currently active claim record (`outcome == Active`) for `node_id`, if any.
pub fn active_claim_for_node<'a>(
    snapshot: &'a RunGraphSnapshot,
    node_id: &str,
) -> Option<&'a crate::types::GateClaimRecord> {
    snapshot
        .claims
        .iter()
        .filter(|c| c.node_id == node_id && c.outcome == crate::types::ClaimOutcome::Active)
        .max_by_key(|c| c.claim_revision)
}

/// Fail closed with `GateVerificationFailed` if any shard subtask is incomplete or lacks evidence.
pub(crate) fn validate_shard_subtasks_complete<'a>(
    task_ref: &TaskRef,
    subtasks: impl IntoIterator<Item = &'a SubtaskRecord>,
) -> Result<(), AcddError> {
    for sub in subtasks {
        if !matches!(
            sub.status,
            acdd_spec::SubtaskStatus::Completed | acdd_spec::SubtaskStatus::Cancelled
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
