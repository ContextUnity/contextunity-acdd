//! Pure cumulative build/review rejection cycle count per task (`INV-CUMULATIVE-REVIEW-LOOP`).

use crate::types::{ArtifactKind, GateNodeRecord, NodeKind, ReviewCycles, RunGraphSnapshot};
use std::collections::BTreeSet;

/// Count rejection cycles for the task owning `node` (any node inside a shard; `None` for root).
///
/// Derived from persisted `findings` artifacts on the shard's gates, which `reopen`, `sync`,
/// and `rearchitect` never delete, so resetting gate attempt counters cannot reset the count.
pub(crate) fn task_review_cycles(
    snapshot: &RunGraphSnapshot,
    node: &GateNodeRecord,
    limit: u32,
) -> Option<ReviewCycles> {
    let shard_root = crate::machine::graph::find_shard_root(snapshot, node)?;
    let gate_ids: BTreeSet<&str> = snapshot
        .nodes
        .iter()
        .filter(|n| n.kind == NodeKind::Gate && n.task_ref == shard_root.task_ref)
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
