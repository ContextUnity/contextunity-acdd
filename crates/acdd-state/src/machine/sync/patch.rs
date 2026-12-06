//! Patch accumulation and graph traversal helpers for pure `sync` planning.

use crate::machine::graph::active_claim_for_node;
use crate::types::{
    ClaimOutcome, ClaimOutcomePatch, GateNodeRecord, NodeStatus, NodeStatusPatch, RunGraphSnapshot,
};
use acdd_spec::InvariantsState;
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
            .entry(node.node_id.clone())
            .or_insert_with(|| {
                let idx = self.patches.len();
                self.patches
                    .push(NodeStatusPatch::status_only(&node.node_id, node.status));
                idx
            });
        mutate(&mut self.patches[idx]);
    }

    pub(super) fn effective_status(&self, node: &GateNodeRecord) -> NodeStatus {
        self.index_by_id
            .get(&node.node_id)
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
            .find(|n| n.node_id == id)
            .map(|n| self.effective_status(n))
            .or_else(|| added.iter().find(|n| n.node_id == id).map(|n| n.status))
    }

    pub(super) fn set_status(
        &mut self,
        snap: &'a RunGraphSnapshot,
        added: &mut [GateNodeRecord],
        id: &str,
        status: NodeStatus,
    ) {
        if let Some(n) = snap.nodes.iter().find(|n| n.node_id == id) {
            self.upsert(n, |patch| patch.new_status = status);
        } else if let Some(n) = added.iter_mut().find(|n| n.node_id == id) {
            n.status = status;
        }
    }
}

pub(super) fn upsert_reconciled_node<'a>(
    acc: &mut PatchAccumulator<'a>,
    node: &'a GateNodeRecord,
    status: NodeStatus,
    template: &GateNodeRecord,
    invariants: &InvariantsState,
) {
    acc.upsert(node, |patch| {
        patch.new_status = status;
        patch.tags = Some(template.tags.clone());
        patch.scope = Some(template.scope.clone());
        patch.invariants = Some(invariants.clone());
    });
}

pub(super) fn is_active_status(status: NodeStatus) -> bool {
    matches!(
        status,
        NodeStatus::Ready | NodeStatus::InProgress | NodeStatus::Stale | NodeStatus::Escalated
    )
}

pub(super) fn cancel_node<'a>(
    snapshot: &'a RunGraphSnapshot,
    node: &'a GateNodeRecord,
    now_utc: &str,
    acc: &mut PatchAccumulator<'a>,
    claim_patches: &mut Vec<ClaimOutcomePatch>,
    metadata: Option<(&[String], &[String], &InvariantsState)>,
) {
    if matches!(node.status, NodeStatus::Completed | NodeStatus::Cancelled) {
        return;
    }
    if let Some(active) = active_claim_for_node(snapshot, &node.node_id) {
        claim_patches.push(ClaimOutcomePatch {
            node_id: node.node_id.clone(),
            claim_revision: active.claim_revision,
            outcome: ClaimOutcome::Cancelled,
            ended_at: now_utc.to_owned(),
        });
    }
    acc.upsert(node, |patch| {
        patch.new_status = NodeStatus::Cancelled;
        if let Some((tags, scope, inv)) = metadata {
            patch.tags = Some(tags.to_vec());
            patch.scope = Some(scope.to_vec());
            patch.invariants = Some(inv.clone());
        }
    });
}

pub(super) fn has_completed_or_cancelled_ancestor<'b>(
    snapshot: &'b RunGraphSnapshot,
    target_by_id: &BTreeMap<&'b str, &'b GateNodeRecord>,
    acc: &PatchAccumulator<'_>,
    mut parent_id: Option<&'b str>,
) -> bool {
    while let Some(pid) = parent_id {
        if let Some(parent) = snapshot.nodes.iter().find(|n| n.node_id == pid) {
            if matches!(
                acc.effective_status(parent),
                NodeStatus::Completed | NodeStatus::Cancelled
            ) {
                return true;
            }
            parent_id = parent.parent_id.as_deref();
        } else if let Some(t_parent) = target_by_id.get(pid) {
            parent_id = t_parent.parent_id.as_deref();
        } else {
            break;
        }
    }
    false
}

pub(super) fn collect_descendant_ids(
    snap: &RunGraphSnapshot,
    added: &[GateNodeRecord],
    root_id: &str,
) -> Vec<String> {
    let mut out = Vec::new();
    let mut seen: BTreeSet<&str> = BTreeSet::new();
    let mut frontier = vec![root_id];
    while let Some(pid) = frontier.pop() {
        for n in snap.nodes.iter().chain(added.iter()) {
            if n.parent_id.as_deref() == Some(pid) && seen.insert(n.node_id.as_str()) {
                out.push(n.node_id.clone());
                frontier.push(n.node_id.as_str());
            }
        }
    }
    out
}
