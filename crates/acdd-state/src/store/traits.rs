//! Portable storage traits (`StateBackend`, `StateReader`, `StateTx`) decoupling state logic from SQLite.

use crate::machine::SyncPlan;
use crate::types::{
    ActiveWorkerClaim, ArtifactKind, BlackboardListReq, BlackboardPage, BlackboardRecord,
    BlackboardStatusPatch, ClaimInsertInput, GateArtifactRecord, GateClaimRecord, GateNodeRecord,
    GateTraceRecord, ListRunsPage, ListRunsReq, NodeStatus, ObservabilitySnapshot,
    RunGraphSnapshot, RunRecord, RunTombstoneRecord, StoragePreconditions, SubtaskRecord,
    TraceFinishInput, TraceStartInput, TransitionPlan,
};
use acdd_core::config::SpecConfig;
use acdd_core::contracts::ids::RunId;
use acdd_core::errors::{AcddError, ErrorCode};
use std::collections::BTreeMap;
use std::path::PathBuf;

/// Driver-agnostic configuration options for opening a [`StateBackend`].
#[derive(Debug, Clone)]
pub struct StateBackendOptions {
    /// Filesystem path to `state.sqlite`.
    pub db_path: PathBuf,
    /// Optional backup/lock directory (`<git_common_dir>/acdd`).
    pub backup_dir: Option<PathBuf>,
    /// Optional primary workspace root for restore reconciliation against `<collection>/archive/*.md`.
    pub workspace_root: Option<PathBuf>,
    /// Configured `specs.*.path` relative paths used during archive restore reconciliation.
    pub spec_collection_paths: Vec<String>,
    /// Configured `specs:` registry used to parse custom Specs during archive restore reconciliation.
    pub spec_collections: BTreeMap<String, SpecConfig>,
    /// Marks custom test / `--state-db` paths so automatic `state.bak.sqlite` backup is skipped.
    pub is_custom_db: bool,
}

impl StateBackendOptions {
    /// Construct options for a custom/standalone database path with automatic backup disabled.
    #[cfg(any(test, feature = "test-support"))]
    pub fn custom(db_path: impl Into<PathBuf>) -> Self {
        Self {
            db_path: db_path.into(),
            backup_dir: None,
            workspace_root: None,
            spec_collection_paths: Vec::new(),
            spec_collections: BTreeMap::new(),
            is_custom_db: true,
        }
    }
}

/// Restored active run metadata handed off from backup restore to lifecycle reconciliation.
#[derive(Debug, Clone)]
pub(crate) struct RestoredActiveRun {
    pub run_id: acdd_core::contracts::ids::RunId,
    pub run_name: String,
    pub collection: Option<String>,
    pub workspace: String,
    pub profile_id: acdd_core::contracts::ids::ProfileId,
    pub spec_path: Option<String>,
    pub spec_id: Option<acdd_core::contracts::ids::SpecId>,
    pub is_ephemeral: bool,
    pub generation: i64,
    pub target_base: Option<String>,
    pub target_base_commit: Option<String>,
    pub branch: Option<String>,
    pub worktree: Option<String>,
    pub task_worktrees_and_branches: Vec<(Option<String>, Option<String>)>,
}

/// Persisted swarm runtime inputs, triggering event, per-shard inputs, and supervisor intervention counts.
#[derive(Debug, Clone, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct SwarmRuntimeState {
    /// Run-level `input.*` payload persisted on `runs.inputs_json`.
    pub run_inputs: Option<serde_json::Value>,
    /// Run-level `event.*` payload persisted on `runs.event_json`.
    pub run_event: Option<serde_json::Value>,
    /// Per-node `inputs` payloads (`gate_nodes.inputs_json`) keyed by `node_id`.
    pub node_inputs: std::collections::BTreeMap<String, serde_json::Value>,
    /// Persistent `swarm.supervisor` intervention counts (`gate_nodes.supervisor_interventions`) keyed by container `node_id`.
    pub supervisor_interventions: std::collections::BTreeMap<String, u32>,
}

/// Scope filter for recipient-aware commit/change notifications.
#[derive(Debug, Clone, PartialEq, Eq, Default, serde::Serialize, serde::Deserialize)]
pub enum WaitTarget {
    /// Wake on any committed state change in the store.
    #[default]
    AnyStateChange,
    /// Wake only when a committed blackboard entry matches this run/thread/recipient filter.
    Blackboard {
        /// Target run ID.
        run_id: RunId,
        /// Optional thread ID filter.
        thread_id: Option<acdd_core::contracts::ids::ThreadId>,
        /// Optional canonical `@mention` recipient filter (matches exact or `@all`).
        recipient: Option<String>,
        /// When `recipient` is `None`, require non-empty `mentions`.
        mentions_only: bool,
    },
}

/// Active subscription handle returned by [`StateReader::subscribe_wait`].
pub trait WaitHandle: Send {
    /// Block until a matching commit notification arrives or `timeout` elapses.
    fn wait(&self, timeout: std::time::Duration) -> bool;
}

struct FallbackWaitHandle;

impl WaitHandle for FallbackWaitHandle {
    fn wait(&self, timeout: std::time::Duration) -> bool {
        if !timeout.is_zero() {
            std::thread::sleep(timeout.min(std::time::Duration::from_millis(50)));
        }
        false
    }
}

/// Read-only query interface over persisted runs, nodes, claims, traces, artifacts, and tombstones.
///
/// Implementations on disk MUST open read-only (`SQLITE_OPEN_READ_ONLY` + `PRAGMA query_only = ON`)
/// and return empty/absent results without creating missing database files.
pub trait StateReader: Send + Sync {
    /// Load task-node statuses for all active runs in one read.
    fn load_task_statuses(&self) -> Result<Vec<(RunId, String, NodeStatus)>, AcddError>;

    /// Load the complete graph snapshot (`runs`, `gate_nodes`, `task_dependencies`, `subtasks`,
    /// `gate_claims`, `gate_traces`, `gate_artifacts`) for `run_id`.
    fn load_run_graph(&self, run_id: &RunId) -> Result<Option<RunGraphSnapshot>, AcddError>;

    /// Load the run graph snapshot and the store-wide monotonic `write_seq` from one committed read
    /// snapshot so telemetry publishers never stamp an older graph with a newer `write_seq`.
    fn load_run_graph_with_seq(
        &self,
        run_id: &RunId,
    ) -> Result<(Option<RunGraphSnapshot>, u64), AcddError>;

    /// List runs (and optionally tombstones) with bounded pagination and optional generation pinning.
    fn list_runs(&self, req: &ListRunsReq) -> Result<ListRunsPage, AcddError>;

    /// Resolve the single active `Run` bound to `worktree`, if any.
    fn resolve_active_run_by_worktree(
        &self,
        worktree: &str,
    ) -> Result<Option<RunRecord>, AcddError>;

    /// Load all active `in_progress` gate claims owned by `worker_id` across active runs in one query.
    fn active_worker_claims(
        &self,
        worker_id: &acdd_core::contracts::ids::WorkerId,
    ) -> Result<Vec<ActiveWorkerClaim>, AcddError>;

    /// Load a single `gate_nodes` row by `(run_id, node_id)`.
    fn load_node(&self, run_id: &RunId, node_id: &str)
        -> Result<Option<GateNodeRecord>, AcddError>;

    /// Load the most recent `gate_claims` row (`MAX(claim_revision)`) for `(run_id, node_id)`.
    fn latest_claim(
        &self,
        run_id: &RunId,
        node_id: &str,
    ) -> Result<Option<GateClaimRecord>, AcddError>;

    /// Load the most recent `gate_traces` row (`MAX(trace_row_id)`) for `(run_id, node_id, claim_revision)`.
    fn latest_trace(
        &self,
        run_id: &RunId,
        node_id: &str,
        claim_revision: u32,
    ) -> Result<Option<GateTraceRecord>, AcddError>;

    /// Load a specific artifact by `(run_id, node_id, claim_revision, kind)`.
    fn load_artifact(
        &self,
        run_id: &RunId,
        node_id: &str,
        claim_revision: u32,
        kind: ArtifactKind,
    ) -> Result<Option<GateArtifactRecord>, AcddError>;

    /// List paginated blackboard entries for `run_id`.
    fn list_blackboard(
        &self,
        run_id: &RunId,
        req: &BlackboardListReq,
    ) -> Result<BlackboardPage, AcddError>;

    /// Load a closed run tombstone by `run_id`.
    fn load_tombstone(&self, run_id: &RunId) -> Result<Option<RunTombstoneRecord>, AcddError>;

    /// Return the highest sequential spec number recorded in `runs`/`run_tombstones` for `(collection, prefix)`.
    fn max_spec_number(&self, collection: &str, prefix: &str) -> Result<Option<u32>, AcddError>;

    /// Batched maximum recorded numeric suffixes for `(collection, prefix)` pairs.
    fn max_spec_numbers(
        &self,
        keys: &[(String, String)],
    ) -> Result<std::collections::BTreeMap<(String, String), u32>, AcddError> {
        let mut out = std::collections::BTreeMap::new();
        for (collection, prefix) in keys {
            if let Some(max) = self.max_spec_number(collection, prefix)? {
                out.insert((collection.clone(), prefix.clone()), max);
            }
        }
        Ok(out)
    }

    /// Compute an aggregate read-only observability snapshot across active and closed runs.
    fn observability_snapshot(&self) -> Result<ObservabilitySnapshot, AcddError>;

    /// Load persisted `runs.inputs_json`, `runs.event_json`, `gate_nodes.inputs_json`, and
    /// `gate_nodes.supervisor_interventions` for `run_id`.
    fn load_swarm_runtime_state(&self, run_id: &RunId) -> Result<SwarmRuntimeState, AcddError>;

    /// Subscribe to recipient-aware commit/change notifications before reading state.
    fn subscribe_wait(&self, _target: WaitTarget) -> Box<dyn WaitHandle + Send> {
        Box::new(FallbackWaitHandle)
    }

    /// Wait for a commit/change notification up to `timeout` without busy-polling.
    fn wait_for_change(&self, timeout: std::time::Duration) -> bool {
        self.subscribe_wait(WaitTarget::AnyStateChange)
            .wait(timeout)
    }
}

/// Atomic transactional write interface executed inside `StateBackend::exec_tx`.
///
/// Implementations MUST NOT perform external filesystem, Git, or network I/O inside `StateTx` methods.
pub trait StateTx {
    /// Insert a newly created `Run` and all initial `gate_nodes`, `task_dependencies`, and `subtasks`.
    fn insert_run_graph(&mut self, graph: &RunGraphSnapshot) -> Result<(), AcddError>;

    /// Admit a new active claim (`gate_claims` + `gate_nodes` update) checking CAS `preconditions`.
    fn admit_claim(
        &mut self,
        run_id: &RunId,
        preconditions: &StoragePreconditions,
        claim: &ClaimInsertInput,
    ) -> Result<GateClaimRecord, AcddError>;

    /// Insert a `running` trace row verifying CAS `preconditions`.
    fn start_trace(
        &mut self,
        preconditions: &StoragePreconditions,
        input: &TraceStartInput,
    ) -> Result<GateTraceRecord, AcddError>;

    /// Finalize an existing `running` trace row (`status != Running`, non-null `finished_at`).
    fn finish_trace(&mut self, input: &TraceFinishInput) -> Result<(), AcddError>;

    /// Mark the specified nodes `stale` under CAS `preconditions` and bump `runs.generation`.
    fn mark_nodes_stale(
        &mut self,
        run_id: &RunId,
        preconditions: &StoragePreconditions,
        node_ids: &[String],
        now_utc: &str,
    ) -> Result<(), AcddError>;

    /// Atomically enforce `plan.preconditions` and apply all node, dependency, claim, artifact,
    /// blackboard, and subtask mutations in a single transaction.
    fn apply_transition_plan(
        &mut self,
        run_id: &RunId,
        plan: &TransitionPlan,
    ) -> Result<(), AcddError>;

    /// Atomically apply a `SyncPlan` (transition updates, `runs.spec_digest`/optional profile rebind,
    /// newly added `gate_nodes`, and newly added `task_dependencies`).
    fn apply_sync_plan(
        &mut self,
        run_id: &RunId,
        plan: &SyncPlan,
        new_profile: Option<(&str, &str)>,
    ) -> Result<(), AcddError>;

    /// Persist `runs.spec_id` for `run_id` inside the active transaction.
    fn update_run_spec_id(
        &mut self,
        run_id: &RunId,
        spec_id: Option<&str>,
    ) -> Result<(), AcddError>;

    /// Persist `runs.target_base_commit` for `run_id` inside the active transaction.
    fn update_run_target_base_commit(
        &mut self,
        run_id: &RunId,
        commit: &acdd_core::contracts::ids::CommitOid,
    ) -> Result<(), AcddError>;

    /// Insert a new blackboard entry and return the stored record with assigned `id`.
    fn insert_blackboard(&mut self, item: &BlackboardRecord)
        -> Result<BlackboardRecord, AcddError>;

    /// Update the status of an existing blackboard entry scoped to `run_id`.
    fn update_blackboard_status(
        &mut self,
        run_id: &RunId,
        patch: &BlackboardStatusPatch,
    ) -> Result<(), AcddError>;

    /// Insert or update a subtask row (enforcing terminal non-empty `evidence`).
    fn upsert_subtask(&mut self, subtask: &SubtaskRecord) -> Result<(), AcddError>;

    /// Record `tombstone` in `run_tombstones` and prune the active `runs` graph atomically.
    fn archive_and_prune_run(
        &mut self,
        preconditions: &StoragePreconditions,
        tombstone: &RunTombstoneRecord,
    ) -> Result<(), AcddError>;

    /// Clear `cleanup_pending = 0` on `run_tombstones` once post-commit file/ref/worktree cleanup completes.
    fn mark_tombstone_cleaned(&mut self, run_id: &RunId) -> Result<(), AcddError>;

    /// Clear `cleanup_pending = 0` on `run_tombstones` for all `run_ids` in one transaction.
    fn mark_tombstones_cleaned(&mut self, run_ids: &[RunId]) -> Result<(), AcddError>;

    /// Delete a single cleared tombstone (`terminal_status = 'cleared'`) from `run_tombstones`.
    fn purge_cleared_tombstone(&mut self, run_id: &RunId) -> Result<(), AcddError>;

    /// Persist `runs.inputs_json` and `runs.event_json` for `run_id`.
    fn update_run_inputs_event(
        &mut self,
        run_id: &RunId,
        inputs: Option<&serde_json::Value>,
        event: Option<&serde_json::Value>,
    ) -> Result<(), AcddError>;

    /// Persist `gate_nodes.inputs_json` for `(run_id, node_id)`.
    fn update_node_inputs(
        &mut self,
        run_id: &RunId,
        node_id: &str,
        inputs: Option<&serde_json::Value>,
    ) -> Result<(), AcddError>;

    /// Persist `gate_nodes.supervisor_interventions` for `(run_id, node_id)`.
    fn update_supervisor_interventions(
        &mut self,
        run_id: &RunId,
        node_id: &str,
        count: u32,
    ) -> Result<(), AcddError>;
}

/// Execute `f` inside an atomic database transaction via an object-safe `&dyn StateBackend`
/// without monomorphizing callers over concrete backend types.
pub fn exec_tx_with<T>(
    backend: &dyn StateBackend,
    f: impl FnOnce(&mut dyn StateTx) -> Result<T, AcddError>,
) -> Result<T, AcddError> {
    let mut f_opt = Some(f);
    let mut out: Option<T> = None;
    backend.exec_tx_dyn(&mut |tx| {
        let func = f_opt.take().ok_or_else(|| {
            AcddError::new(
                ErrorCode::BackendConflict,
                "transaction closure invoked more than once",
            )
        })?;
        out = Some(func(tx)?);
        Ok(())
    })?;
    out.ok_or_else(|| {
        AcddError::new(
            ErrorCode::BackendConflict,
            "transaction completed without producing a result",
        )
    })
}

/// Full read/write storage backend supporting atomic transactions and post-commit backup maintenance.
pub trait StateBackend: StateReader + Send + Sync {
    /// Execute `f` inside an atomic database transaction, rolling back on error (object-safe).
    fn exec_tx_dyn(
        &self,
        f: &mut dyn FnMut(&mut dyn StateTx) -> Result<(), AcddError>,
    ) -> Result<(), AcddError>;

    /// Execute `f` inside an atomic database transaction, rolling back on error.
    fn exec_tx<T, F>(&self, f: F) -> Result<T, AcddError>
    where
        Self: Sized,
        F: FnOnce(&mut dyn StateTx) -> Result<T, AcddError>,
    {
        exec_tx_with(self, f)
    }

    /// Return the store-wide monotonic write sequence counter (`_sqlite_meta.write_seq`).
    fn write_seq(&self) -> Result<u64, AcddError> {
        Ok(0)
    }

    /// Perform post-commit maintenance (e.g. `<git_common_dir>/acdd/state.bak.sqlite` backup under `backup.lock`).
    ///
    /// MUST be invoked AFTER releasing `<git_common_dir>/acdd/repo.lock`.
    fn after_commit_maintenance(&self) -> Result<(), AcddError>;
}
