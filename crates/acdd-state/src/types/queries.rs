//! Read-only pagination requests, query pages, and observability summary DTOs.

use super::enums::{BlackboardStatus, BlackboardTopic, RunStatus, TerminalStatus};
use super::records::{BlackboardRecord, RunRecord, RunTombstoneRecord};
use acdd_core::contracts::ids::{CommitOid, RunId, RunName};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

/// Paginated query parameters for `StateReader::list_runs`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct ListRunsReq {
    /// Optional workspace filter.
    pub workspace: Option<String>,
    /// Optional active/completed/cancelled status filter.
    pub status: Option<RunStatus>,
    /// Whether to include closed runs from `run_tombstones`.
    pub include_tombstones: bool,
    /// Page size (`1..=100`, default `50`).
    pub limit: usize,
    /// Zero-based page offset.
    pub offset: usize,
    /// Optional expected `runs.generation` for stable pagination (`BackendConflict` on drift).
    pub generation: Option<u64>,
}

impl Default for ListRunsReq {
    fn default() -> Self {
        Self {
            workspace: None,
            status: None,
            include_tombstones: false,
            limit: 50,
            offset: 0,
            generation: None,
        }
    }
}

/// Paginated response returned by `StateReader::list_runs`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct ListRunsPage {
    /// Active/persisted runs in the requested page.
    pub runs: Vec<RunRecord>,
    /// Closed run tombstones if `include_tombstones == true`.
    pub tombstones: Vec<RunTombstoneRecord>,
    /// Total matching active/persisted run count.
    pub total_runs: usize,
    /// Total matching tombstone count.
    pub total_tombstones: usize,
    /// Applied page limit.
    pub limit: usize,
    /// Applied page offset.
    pub offset: usize,
}

/// Paginated query parameters for `StateReader::list_blackboard`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct BlackboardListReq {
    /// Optional filter by source `node_id`.
    pub node_id: Option<acdd_core::contracts::ids::NodeId>,
    /// Optional filter by `recipient_node_id`.
    pub recipient_node_id: Option<acdd_core::contracts::ids::NodeId>,
    /// Optional filter by topic.
    pub topic: Option<BlackboardTopic>,
    /// Optional filter by item status.
    pub status: Option<BlackboardStatus>,
    /// Page size (`1..=100`, default `50`).
    pub limit: usize,
    /// Zero-based page offset.
    pub offset: usize,
    /// Optional expected `runs.generation` for stable pagination (`BackendConflict` on drift).
    pub generation: Option<u64>,
    /// Optional thread cursor filter.
    pub thread_id: Option<acdd_core::contracts::ids::ThreadId>,
    /// Optional monotonic sequence lower bound (`seq > since_seq`).
    pub since_seq: Option<i64>,
    /// Optional `@mention` recipient filter.
    pub recipient: Option<String>,
    /// Match only entries mentioning `recipient` (or `@all`).
    pub mentions_only: bool,
}

impl Default for BlackboardListReq {
    fn default() -> Self {
        Self {
            node_id: None,
            recipient_node_id: None,
            topic: None,
            status: None,
            limit: 50,
            offset: 0,
            generation: None,
            thread_id: None,
            since_seq: None,
            recipient: None,
            mentions_only: false,
        }
    }
}

/// Paginated response returned by `StateReader::list_blackboard`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct BlackboardPage {
    /// Blackboard items in the requested page.
    pub items: Vec<BlackboardRecord>,
    /// Total matching items for the run/filter.
    pub total: usize,
    /// Run generation observed when reading the page.
    pub generation: u64,
    /// Applied page limit.
    pub limit: usize,
    /// Applied page offset.
    pub offset: usize,
}

/// Read-only aggregate metrics snapshot returned by `StateReader::observability_snapshot`.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct ObservabilitySnapshot {
    /// Number of active runs in `runs`.
    pub active_runs: usize,
    /// Number of completed runs in `run_tombstones` (plus any completed rows in `runs`).
    pub completed_runs: usize,
    /// Number of cleared runs in `run_tombstones`.
    pub cleared_runs: usize,
    /// Gate node counts keyed by `NodeStatus::as_str()`.
    pub nodes_by_status: BTreeMap<String, usize>,
    /// Number of active claims (`outcome == 'active'`).
    pub active_claims: usize,
    /// Trace counts keyed by `TraceStatus::as_str()`.
    pub traces_by_status: BTreeMap<String, usize>,
    /// Number of open blackboard items (`status == 'open'`).
    pub open_blackboard_items: usize,
}

/// Compact summary digest of a completed/cleared run stored in `run_tombstones`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct CompletedRunDigest {
    /// Closed run identifier.
    pub run_id: RunId,
    /// Closed run name.
    pub run_name: RunName,
    /// Collection name (`None` if ephemeral).
    pub collection: Option<String>,
    /// Specification document ID if applicable.
    pub spec_id: Option<acdd_core::contracts::ids::SpecId>,
    /// Run/spec title.
    pub title: String,
    /// Terminal disposition (`completed` or `cleared`).
    pub terminal_status: TerminalStatus,
    /// Archive file path relative to workspace (`None` if ephemeral or cleared).
    pub archive_path: Option<String>,
    /// Closing commit OID if committed.
    pub closed_commit: Option<CommitOid>,
    /// UTC ISO-8601 closure timestamp.
    pub closed_at: String,
}

/// Active `in_progress` gate claim summary returned by `StateReader::active_worker_claims`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ActiveWorkerClaim {
    /// Active run identifier owning the claimed gate.
    pub run_id: RunId,
    /// Claimed gate node identifier (`root:<gate>` or `task:<ref>:<gate>`).
    pub node_id: acdd_core::contracts::ids::NodeId,
    /// Effective worktree path resolved from node, parent task, or run (`None` when unset).
    pub worktree: Option<String>,
}
