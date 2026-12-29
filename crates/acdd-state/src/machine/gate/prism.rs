//! `Prism` gate optic: cumulative build/review rejection cycle count per task (`INV-CUMULATIVE-REVIEW-LOOP`).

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
    let task_node_ids: BTreeSet<&str> = snapshot
        .nodes
        .iter()
        .filter(|n| {
            matches!(n.kind, NodeKind::Gate | NodeKind::Container)
                && n.task_ref == shard_root.task_ref
        })
        .map(|n| n.node_id.as_str())
        .collect();
    let count = snapshot
        .artifacts
        .iter()
        .filter(|a| {
            a.kind == ArtifactKind::Findings
                && task_node_ids.contains(a.node_id.as_str())
                && !crate::machine::submit::parse_findings_artifact(&a.payload_json)
                    .is_some_and(|f| f.barrier_pending)
        })
        .count();
    Some(ReviewCycles {
        count: u32::try_from(count).unwrap_or(u32::MAX),
        limit,
    })
}
