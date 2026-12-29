//! Pure `CompletedRunDigest`, typed `RunTombstoneSummary`, and `RunTombstoneMetrics` builders.

use crate::types::{
    ClaimOutcome, CompletedRunDigest, IsolationMode, NodeStatus, RunGraphSnapshot,
    RunTombstoneRecord, TerminalStatus,
};
use acdd_core::contracts::ids::{CommitOid, ProfileId, RunId, RunName, SpecId};
use acdd_core::errors::AcddError;
use acdd_core::format::json::canonical_json_string;
use acdd_core::spec::{ClosureSummary, InvariantsState};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};

/// Schema version for [`RunTombstoneSummary`] and [`RunTombstoneMetrics`].
const TOMBSTONE_SCHEMA_VERSION: u32 = 1;

/// Typed `run_tombstones.summary_json` payload (`schema_version = 1`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct RunTombstoneSummary {
    /// Summary payload schema version.
    pub schema_version: u32,
    /// Closed run identifier.
    pub run_id: RunId,
    /// Closed run name.
    pub run_name: RunName,
    /// Spec collection name, if non-ephemeral.
    pub collection: Option<String>,
    /// Source specification ID, if present.
    pub spec_id: Option<SpecId>,
    /// Run or specification title.
    pub title: String,
    /// Workflow profile identifier.
    pub profile_id: ProfileId,
    /// Whether the run was ephemeral (`--goal`).
    pub is_ephemeral: bool,
    /// Run isolation mode.
    pub isolation: IsolationMode,
    /// Terminal disposition (`completed` or `cleared`).
    pub terminal_status: TerminalStatus,
    /// Archive file path relative to workspace, if archived.
    pub archive_path: Option<String>,
    /// Closing commit OID, if committed.
    pub closed_commit: Option<CommitOid>,
    /// UTC ISO-8601 closure timestamp.
    pub closed_at: String,
    /// Total shard-root task count.
    pub tasks_total: usize,
    /// Completed task count.
    pub tasks_completed: usize,
    /// Cancelled task count.
    pub tasks_cancelled: usize,
    /// Number of recorded task receipts.
    pub task_receipts_count: usize,
    /// Aggregated applicable and verified invariants.
    pub verified_invariants: InvariantsState,
    /// Number of recorded decisions.
    pub decisions_count: usize,
    /// Number of deferred findings.
    pub deferred_findings_count: usize,
    /// Optional closure review summary.
    pub review_summary: Option<String>,
}

/// Typed `run_tombstones.metrics_json` payload (`schema_version = 1`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct RunTombstoneMetrics {
    /// Metrics payload schema version.
    pub schema_version: u32,
    /// Total gate nodes in the closed run.
    pub nodes_total: usize,
    /// Node counts grouped by status.
    pub nodes_by_status: BTreeMap<String, usize>,
    /// Total claims recorded.
    pub claims_total: usize,
    /// Claim counts grouped by outcome.
    pub claims_by_outcome: BTreeMap<String, usize>,
    /// Total rejected claims.
    pub rejections_total: usize,
    /// Total verification traces recorded.
    pub traces_total: usize,
    /// Trace counts grouped by status.
    pub traces_by_status: BTreeMap<String, usize>,
    /// Total subtasks recorded.
    pub subtasks_total: usize,
    /// Total gate artifacts recorded.
    pub artifacts_total: usize,
    /// Root-level fail-route cycle count.
    pub root_cycle_count: u32,
    /// Final optimistic-concurrency generation counter.
    pub generation: u64,
}

/// Build `(CompletedRunDigest, summary_json, metrics_json)` for a completed or cleared run.
pub fn build_completed_run_digest(
    graph: &RunGraphSnapshot,
    tombstone_seed: &RunTombstoneRecord,
    closure: Option<&ClosureSummary>,
) -> Result<(CompletedRunDigest, String, String), AcddError> {
    let closed_commit = tombstone_seed
        .closed_commit
        .clone()
        .or_else(|| closure.and_then(|c| c.closed_commit.clone()));

    let digest = CompletedRunDigest {
        run_id: tombstone_seed.run_id.clone(),
        run_name: tombstone_seed.run_name.clone(),
        collection: tombstone_seed.collection.clone(),
        spec_id: tombstone_seed.spec_id.clone(),
        title: tombstone_seed.title.clone(),
        terminal_status: tombstone_seed.terminal_status,
        archive_path: tombstone_seed.archive_path.clone(),
        closed_commit: closed_commit.clone(),
        closed_at: tombstone_seed.closed_at.clone(),
    };

    let task_nodes: Vec<_> = graph.nodes.iter().filter(|n| n.is_shard_root()).collect();
    let tasks_completed = task_nodes
        .iter()
        .filter(|n| n.status == NodeStatus::Completed)
        .count();
    let tasks_cancelled = task_nodes
        .iter()
        .filter(|n| n.status == NodeStatus::Cancelled)
        .count();

    let (verified_invariants, decisions_count, deferred_findings_count, review_summary) =
        if let Some(c) = closure {
            (
                c.rollup.verified_invariants.clone(),
                c.rollup.decisions.len(),
                c.rollup.deferred_findings.len(),
                c.rollup.review_summary.clone(),
            )
        } else {
            let mut applicable = BTreeSet::new();
            let mut verified = BTreeSet::new();
            for node in &graph.nodes {
                applicable.extend(node.invariants.applicable.iter().cloned());
                verified.extend(node.invariants.verified.iter().cloned());
            }
            (
                InvariantsState {
                    applicable: applicable.into_iter().collect(),
                    verified: verified.into_iter().collect(),
                },
                0usize,
                0usize,
                None,
            )
        };

    let summary = RunTombstoneSummary {
        schema_version: TOMBSTONE_SCHEMA_VERSION,
        run_id: digest.run_id.clone(),
        run_name: digest.run_name.clone(),
        collection: digest.collection.clone(),
        spec_id: digest.spec_id.clone(),
        title: digest.title.clone(),
        profile_id: tombstone_seed.profile_id.clone(),
        is_ephemeral: tombstone_seed.is_ephemeral,
        isolation: graph.run.isolation,
        terminal_status: digest.terminal_status,
        archive_path: digest.archive_path.clone(),
        closed_commit: digest.closed_commit.clone(),
        closed_at: digest.closed_at.clone(),
        tasks_total: task_nodes.len(),
        tasks_completed,
        tasks_cancelled,
        task_receipts_count: closure.map_or(0, |c| c.task_receipts.len()),
        verified_invariants,
        decisions_count,
        deferred_findings_count,
        review_summary,
    };

    let mut nodes_by_status: BTreeMap<String, usize> = BTreeMap::new();
    for node in &graph.nodes {
        *nodes_by_status
            .entry(node.status.as_str().to_owned())
            .or_insert(0) += 1;
    }

    let mut claims_by_outcome: BTreeMap<String, usize> = BTreeMap::new();
    let mut rejections_total = 0usize;
    for claim in &graph.claims {
        *claims_by_outcome
            .entry(claim.outcome.as_str().to_owned())
            .or_insert(0) += 1;
        if claim.outcome == ClaimOutcome::Rejected {
            rejections_total += 1;
        }
    }

    let mut traces_by_status: BTreeMap<String, usize> = BTreeMap::new();
    for trace in &graph.traces {
        *traces_by_status
            .entry(trace.status.as_str().to_owned())
            .or_insert(0) += 1;
    }

    let metrics = RunTombstoneMetrics {
        schema_version: TOMBSTONE_SCHEMA_VERSION,
        nodes_total: graph.nodes.len(),
        nodes_by_status,
        claims_total: graph.claims.len(),
        claims_by_outcome,
        rejections_total,
        traces_total: graph.traces.len(),
        traces_by_status,
        subtasks_total: graph.subtasks.len(),
        artifacts_total: graph.artifacts.len(),
        root_cycle_count: graph.run.root_cycle_count,
        generation: graph.run.generation,
    };

    let summary_val = serde_json::to_value(&summary).map_err(|e| {
        AcddError::new(
            acdd_core::errors::ErrorCode::StorageError,
            format!("serialize tombstone summary: {e}"),
        )
    })?;
    let metrics_val = serde_json::to_value(&metrics).map_err(|e| {
        AcddError::new(
            acdd_core::errors::ErrorCode::StorageError,
            format!("serialize tombstone metrics: {e}"),
        )
    })?;
    Ok((
        digest,
        canonical_json_string(&summary_val),
        canonical_json_string(&metrics_val),
    ))
}
