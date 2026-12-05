//! Pure cumulative build/review rejection cycle count per task (`INV-CUMULATIVE-REVIEW-LOOP`).

use crate::types::{ArtifactKind, GateNodeRecord, NodeKind, ReviewCycles, RunGraphSnapshot};
use std::collections::BTreeSet;

/// Count rejection cycles for the task owning `node` (`Task` or `TaskGate`; `None` otherwise).
///
/// Derived from persisted `findings` artifacts on the task's gates, which `reopen`, `sync`,
/// and `rearchitect` never delete, so resetting gate attempt counters cannot reset the count.
pub(crate) fn task_review_cycles(
    snapshot: &RunGraphSnapshot,
    node: &GateNodeRecord,
    limit: u32,
) -> Option<ReviewCycles> {
    let task_id = match node.kind {
        NodeKind::Task => node.node_id.as_str(),
        NodeKind::TaskGate => node.parent_id.as_deref()?,
        NodeKind::RootGate | NodeKind::Container => return None,
    };
    let gate_ids: BTreeSet<&str> = snapshot
        .nodes
        .iter()
        .filter(|n| n.parent_id.as_deref() == Some(task_id))
        .map(|n| n.node_id.as_str())
        .collect();
    let count = snapshot
        .artifacts
        .iter()
        .filter(|a| a.kind == ArtifactKind::Findings && gate_ids.contains(a.node_id.as_str()))
        .count();
    Some(ReviewCycles {
        count: u32::try_from(count).unwrap_or(u32::MAX),
        limit,
    })
}
