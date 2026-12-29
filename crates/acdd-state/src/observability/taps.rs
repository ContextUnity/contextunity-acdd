//! Typed trace records, passive `OutboxTap`, and atomic monotonic `TelemetryTap` snapshots.

use crate::runner::waves::SessionAction;
use crate::types::{NodeStatus, RunGraphSnapshot, TransitionEventEnvelope};
use acdd_core::config::ACDD_DIR;
use acdd_core::contracts::ids::{CommitOid, NodeCursor, ProfileId, RunId, WorkerId};
use acdd_core::contracts::limits::sqlite::STATE_BUSY_TIMEOUT_MS;
use acdd_core::errors::{AcddError, ErrorCode};
use acdd_core::fs::confined_dir::ConfinedDir;
use acdd_core::fs::confined_io::checked_child;
use acdd_core::platform::lock::{acquire_ranked, LockRank};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::io::ErrorKind;
use std::path::Path;
use std::time::Duration;

/// Current schema version for trace JSONL and snapshot JSON files.
pub const STATE_SNAPSHOT_SCHEMA_VERSION: u32 = 1;

/// Closed event payload written to `.acdd/run/<run_id>/traces.jsonl`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum TraceEventKind {
    /// Emitted after a new run graph is created.
    RunStart {
        /// Run name.
        run_name: String,
        /// Resolved workflow profile ID.
        profile_id: ProfileId,
        /// Run isolation mode.
        isolation: String,
        /// Whether the run is ephemeral.
        is_ephemeral: bool,
    },
    /// Emitted after a gate claim succeeds.
    GateClaim {
        /// Claimed node cursor.
        node_cursor: NodeCursor,
        /// Claim revision.
        claim_revision: u32,
        /// Claiming worker identity.
        worker_id: WorkerId,
        /// Bound worktree path.
        worktree: String,
        /// Session reuse action label.
        session_action: Option<SessionAction>,
        /// Optional session reuse reason.
        session_reason: Option<String>,
    },
    /// Emitted after verification completes.
    GateVerify {
        /// Verified node cursor.
        node_cursor: NodeCursor,
        /// Claim revision verified.
        claim_revision: u32,
        /// RFC-8785 execution digest.
        execution_digest: String,
        /// Resulting trace status label.
        trace_status: String,
    },
    /// Emitted after a gate submit passes.
    GateSubmitPass {
        /// Submitted node cursor.
        node_cursor: NodeCursor,
        /// Claim revision submitted.
        claim_revision: u32,
        /// Resulting commit OID, if committed.
        committed_oid: Option<CommitOid>,
        /// Archive path written, if any.
        archive_path: Option<String>,
        /// Report path written, if any.
        report_path: Option<String>,
    },
    /// Emitted after a gate submit rejects.
    GateSubmitReject {
        /// Rejected node cursor.
        node_cursor: NodeCursor,
        /// Updated node status label.
        new_node_status: String,
    },
}

/// Versioned trace record appended to `.acdd/run/<run_id>/traces.jsonl`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct TraceRecord {
    /// Trace record schema version.
    pub schema_version: u32,
    /// Owning run identifier.
    pub run_id: RunId,
    /// Optional UTC ISO-8601 timestamp.
    pub timestamp: Option<String>,
    /// Typed event payload.
    pub event: TraceEventKind,
}

impl TraceRecord {
    /// Construct a `schema_version = 1` [`TraceRecord`].
    pub fn new(run_id: RunId, timestamp: Option<String>, event: TraceEventKind) -> Self {
        Self {
            schema_version: STATE_SNAPSHOT_SCHEMA_VERSION,
            run_id,
            timestamp,
            event,
        }
    }
}

/// Compact metrics snapshot published atomically to `.acdd/state-metrics.json`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct StateMetricsSnapshot {
    /// Snapshot schema version.
    pub schema_version: u32,
    /// Monotonic snapshot write sequence.
    pub write_seq: u64,
    /// Owning run identifier.
    pub run_id: RunId,
    /// Node counts grouped by status.
    pub nodes_by_status: BTreeMap<String, usize>,
    /// Active claim count.
    pub active_claims: usize,
}

/// Run snapshot published atomically to `.acdd/state-snapshot.json` under `LockRank::StateSnapshot`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct StateRunSnapshot {
    /// Snapshot schema version.
    pub schema_version: u32,
    /// Monotonic snapshot write sequence.
    pub write_seq: u64,
    /// Owning run identifier.
    pub run_id: RunId,
    /// Current run status label.
    pub run_status: String,
    /// Optimistic-concurrency generation counter.
    pub generation: u64,
}

/// Active claim mirror written to a worktree's `.acdd/run/active-claim.json`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ActiveClaimSnapshot {
    /// Snapshot schema version.
    pub schema_version: u32,
    /// Owning run identifier.
    pub run_id: RunId,
    /// Claimed node cursor.
    pub node_cursor: NodeCursor,
    /// Claim revision.
    pub claim_revision: u32,
    /// Claiming worker identity.
    pub worker_id: WorkerId,
    /// Admitted scope globs/paths.
    pub scope: Vec<String>,
}

/// Passive post-commit observer receiving ordered committed [`TransitionEventEnvelope`] slices.
pub trait OutboxTap: Send + Sync {
    /// Observe a committed batch of transition event envelopes without mutating state.
    fn on_events(&self, events: &[TransitionEventEnvelope]) -> Result<(), AcddError>;
}

/// Production passive [`OutboxTap`] appending `schema_version = 1` [`TransitionEventEnvelope`]
/// JSONL records to `.acdd/run/<run_id>/events.jsonl` under `LockRank::Traces` (`0o600`).
#[cfg(feature = "store-sqlite")]
pub struct EventLogOutboxTap {
    primary_worktree: std::path::PathBuf,
}

#[cfg(feature = "store-sqlite")]
impl EventLogOutboxTap {
    /// Construct an [`EventLogOutboxTap`] rooted at `primary_worktree`.
    pub fn new(primary_worktree: impl Into<std::path::PathBuf>) -> Self {
        Self {
            primary_worktree: primary_worktree.into(),
        }
    }
}

#[cfg(feature = "store-sqlite")]
impl OutboxTap for EventLogOutboxTap {
    fn on_events(&self, events: &[TransitionEventEnvelope]) -> Result<(), AcddError> {
        use std::io::Write;
        if events.is_empty() {
            return Ok(());
        }
        let run_id = &events[0].run_id;
        let lock_path = self.primary_worktree.join(ACDD_DIR).join("traces.lock");
        let _guard = acquire_ranked(
            LockRank::Traces,
            &lock_path,
            Duration::from_millis(STATE_BUSY_TIMEOUT_MS),
            Duration::from_millis(25),
        )
        .map_err(|err| {
            AcddError::new(
                ErrorCode::BackendConflict,
                format!("failed to acquire traces.lock: {err}"),
            )
        })?;
        let dir = ConfinedDir::open(&self.primary_worktree).map_err(|e| {
            TelemetryTap::storage_err(format!("open primary for events.jsonl: {e}"))
        })?;
        let parent_rel = format!("{ACDD_DIR}/run/{}", run_id.as_str());
        dir.ensure_dir(&parent_rel)
            .map_err(|e| TelemetryTap::storage_err(format!("create {parent_rel}: {e}")))?;
        let mut buf = String::new();
        for env in events {
            let line = serde_json::to_string(env).map_err(|e| {
                TelemetryTap::storage_err(format!("serialize transition event envelope: {e}"))
            })?;
            buf.push_str(&line);
            buf.push('\n');
        }
        let rel = std::path::Path::new(ACDD_DIR)
            .join("run")
            .join(run_id.as_str())
            .join("events.jsonl");
        let mut opts = std::fs::OpenOptions::new();
        opts.create(true).append(true);
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt;
            opts.mode(0o600);
        }
        let mut file =
            acdd_core::fs::confined_io::open_confined(&self.primary_worktree, &rel, &mut opts)
                .map_err(|e| TelemetryTap::storage_err(format!("open events.jsonl: {e}")))?;
        file.write_all(buf.as_bytes())
            .map_err(|e| TelemetryTap::storage_err(format!("append transition events: {e}")))?;
        Ok(())
    }
}

/// Confined, monotonic post-commit telemetry snapshot publisher (zero `unsafe`).
#[derive(Debug, Default, Clone, Copy)]
pub struct TelemetryTap;

impl TelemetryTap {
    fn storage_err(msg: impl Into<String>) -> AcddError {
        AcddError::new(ErrorCode::StorageError, msg.into())
    }

    /// Atomically publish `snapshot` and `metrics` under `LockRank::StateSnapshot`.
    ///
    /// Returns `Ok(false)` (skipping overwrite) when persisted `write_seq >= snapshot.write_seq`.
    /// Missing or corrupt existing snapshot files are replaced with valid `schema_version = 1` JSON.
    pub fn publish_run_snapshot(
        &self,
        primary_worktree: &Path,
        snapshot: &StateRunSnapshot,
        metrics: &StateMetricsSnapshot,
    ) -> Result<bool, AcddError> {
        let dir = ConfinedDir::open(primary_worktree)
            .map_err(|e| Self::storage_err(format!("open primary worktree for telemetry: {e}")))?;
        dir.ensure_dir(ACDD_DIR)
            .map_err(|e| Self::storage_err(format!("ensure .acdd dir for telemetry: {e}")))?;
        let lock_path = dir
            .lock_file(format!("{ACDD_DIR}/state-snapshot.lock"))
            .map_err(|e| Self::storage_err(format!("resolve state-snapshot.lock: {e}")))?;
        let _guard = acquire_ranked(
            LockRank::StateSnapshot,
            &lock_path,
            Duration::from_millis(STATE_BUSY_TIMEOUT_MS),
            Duration::from_millis(10),
        )
        .map_err(|e| {
            AcddError::new(
                ErrorCode::BackendConflict,
                format!("acquire state-snapshot.lock: {e}"),
            )
        })?;

        let snap_rel = format!("{ACDD_DIR}/state-snapshot.json");
        let metrics_rel = format!("{ACDD_DIR}/state-metrics.json");
        let snap_seq = dir
            .read_utf8(&snap_rel)
            .ok()
            .and_then(|raw| serde_json::from_str::<StateRunSnapshot>(&raw).ok())
            .map(|existing| existing.write_seq);
        let metrics_seq = dir
            .read_utf8(&metrics_rel)
            .ok()
            .and_then(|raw| serde_json::from_str::<StateMetricsSnapshot>(&raw).ok())
            .map(|existing| existing.write_seq);
        let seq = snapshot.write_seq;
        if snap_seq.is_some_and(|s| s > seq)
            || metrics_seq.is_some_and(|m| m > seq)
            || (snap_seq == Some(seq) && metrics_seq == Some(seq))
        {
            return Ok(false);
        }

        if metrics_seq != Some(seq) {
            let metrics_bytes = serde_json::to_vec(metrics)
                .map_err(|e| Self::storage_err(format!("serialize state-metrics.json: {e}")))?;
            dir.atomic_write(&metrics_rel, &metrics_bytes, 0o600)
                .map_err(|e| Self::storage_err(format!("write state-metrics.json: {e}")))?;
        }
        if snap_seq != Some(seq) {
            let snap_bytes = serde_json::to_vec(snapshot)
                .map_err(|e| Self::storage_err(format!("serialize state-snapshot.json: {e}")))?;
            dir.atomic_write(&snap_rel, &snap_bytes, 0o600)
                .map_err(|e| Self::storage_err(format!("write state-snapshot.json: {e}")))?;
        }
        Ok(true)
    }

    /// Idempotently add `.acdd/run/` to `<git_common_dir>/info/exclude` so the active-claim
    /// mirror never makes task worktrees dirty for `clear` or `repack`.
    pub fn ensure_git_info_exclude(&self, git_common_dir: &Path) -> Result<(), AcddError> {
        const ENTRY: &str = ".acdd/run/";
        let dir = ConfinedDir::open(git_common_dir)
            .map_err(|e| Self::storage_err(format!("open git common dir for exclude: {e}")))?;
        dir.ensure_dir("info")
            .map_err(|e| Self::storage_err(format!("ensure git info dir: {e}")))?;
        let existing = match dir.read_utf8("info/exclude") {
            Ok(s) => s,
            Err(e) if e.kind() == ErrorKind::NotFound => String::new(),
            Err(e) => return Err(Self::storage_err(format!("read info/exclude: {e}"))),
        };
        if existing.lines().any(|l| l.trim() == ENTRY) {
            return Ok(());
        }
        let mut updated = existing;
        if !updated.is_empty() && !updated.ends_with('\n') {
            updated.push('\n');
        }
        updated.push_str(ENTRY);
        updated.push('\n');
        dir.atomic_write("info/exclude", updated.as_bytes(), 0o644)
            .map_err(|e| Self::storage_err(format!("write info/exclude: {e}")))?;
        Ok(())
    }

    fn clear_active_claim_confined(
        worktree: &Path,
        dir: &ConfinedDir,
        rel: &str,
        expected_claim: Option<(&NodeCursor, u32)>,
    ) -> Result<(), AcddError> {
        for ancestor in [ACDD_DIR, ".acdd/run", rel] {
            let p = checked_child(worktree, Path::new(ancestor))
                .map_err(|e| Self::storage_err(format!("confine {ancestor}: {e}")))?;
            match std::fs::symlink_metadata(&p) {
                Ok(meta) if meta.file_type().is_symlink() => {
                    return Err(Self::storage_err(format!(
                        "refusing to delete active-claim through symlink: {}",
                        p.display()
                    )));
                }
                Ok(_) => {}
                Err(e) if e.kind() == ErrorKind::NotFound => return Ok(()),
                Err(e) => {
                    return Err(Self::storage_err(format!(
                        "stat {ancestor} for active-claim clear: {e}"
                    )));
                }
            }
        }
        if let Some((exp_cursor, exp_rev)) = expected_claim {
            let raw = match dir.read_utf8(rel) {
                Ok(raw) => raw,
                Err(e) if e.kind() == ErrorKind::NotFound => return Ok(()),
                Err(e) => {
                    return Err(Self::storage_err(format!("read active-claim.json: {e}")));
                }
            };
            if let Ok(stored) = serde_json::from_str::<ActiveClaimSnapshot>(&raw) {
                if stored.node_cursor != *exp_cursor || stored.claim_revision != exp_rev {
                    return Ok(());
                }
            }
        }
        let target = checked_child(worktree, Path::new(rel))
            .map_err(|e| Self::storage_err(format!("confine active-claim.json: {e}")))?;
        match std::fs::remove_file(&target) {
            Ok(()) => Ok(()),
            Err(e) if e.kind() == ErrorKind::NotFound => Ok(()),
            Err(e) => Err(Self::storage_err(format!("remove active-claim.json: {e}"))),
        }
    }

    /// Atomically update or clear `<worktree>/.acdd/run/active-claim.json` without traversing
    /// symlinks. When `claim` is `None` and `expected_claim` is `Some`, only removes the file if
    /// the stored `(node_cursor, claim_revision)` matches.
    pub fn write_active_claim(
        &self,
        worktree: &Path,
        claim: Option<&ActiveClaimSnapshot>,
        expected_claim: Option<(&NodeCursor, u32)>,
    ) -> Result<(), AcddError> {
        let dir = ConfinedDir::open(worktree)
            .map_err(|e| Self::storage_err(format!("open worktree for active-claim: {e}")))?;
        let rel = format!("{ACDD_DIR}/run/active-claim.json");
        match claim {
            Some(c) => {
                if let Some((exp_cursor, exp_rev)) = expected_claim {
                    let stored_matches = match dir.read_utf8(&rel) {
                        Ok(raw) => {
                            serde_json::from_str::<ActiveClaimSnapshot>(&raw).is_ok_and(|s| {
                                s.node_cursor == *exp_cursor && s.claim_revision == exp_rev
                            })
                        }
                        Err(e) if e.kind() == ErrorKind::NotFound => true,
                        Err(e) => {
                            return Err(Self::storage_err(format!("read active-claim.json: {e}")));
                        }
                    };
                    if !stored_matches {
                        return Ok(());
                    }
                }
                dir.ensure_dir(format!("{ACDD_DIR}/run"))
                    .map_err(|e| Self::storage_err(format!("ensure .acdd/run dir: {e}")))?;
                let bytes = serde_json::to_vec(c)
                    .map_err(|e| Self::storage_err(format!("serialize active-claim.json: {e}")))?;
                dir.atomic_write(&rel, &bytes, 0o600)
                    .map_err(|e| Self::storage_err(format!("write active-claim.json: {e}")))?;
                Ok(())
            }
            None => Self::clear_active_claim_confined(worktree, &dir, &rel, expected_claim),
        }
    }

    /// Reduce `events` through `machine::impulse::reduce_events`, apply the resulting plan onto
    /// the snapshot counters (post-transition state), publish monotonic snapshots, and notify an
    /// optional passive [`OutboxTap`].
    pub fn observe_events(
        &self,
        primary_worktree: &Path,
        graph: &RunGraphSnapshot,
        events: &[TransitionEventEnvelope],
        outbox: Option<&dyn OutboxTap>,
    ) -> Result<(), AcddError> {
        let plan = crate::machine::impulse::reduce_events(graph, events);
        let write_seq = events.last().map_or(graph.run.generation, |e| e.write_seq);
        let mut node_statuses: BTreeMap<&str, NodeStatus> = graph
            .nodes
            .iter()
            .map(|n| (n.node_id.as_str(), n.status))
            .collect();
        for patch in &plan.node_patches {
            node_statuses.insert(patch.node_id.as_str(), patch.new_status);
        }
        let mut nodes_by_status: BTreeMap<String, usize> = BTreeMap::new();
        for status in node_statuses.values() {
            *nodes_by_status
                .entry(status.as_str().to_owned())
                .or_insert(0) += 1;
        }
        // Canonical active claim count matches `gate_claims.outcome = 'active'`, never containers.
        let mut active_claims = graph
            .claims
            .iter()
            .filter(|c| c.outcome == crate::types::ClaimOutcome::Active)
            .count();
        for ev in events {
            if matches!(
                ev.event,
                crate::types::TransitionEvent::Passed { .. }
                    | crate::types::TransitionEvent::Rejected { .. }
                    | crate::types::TransitionEvent::Exhausted { .. }
            ) {
                active_claims = active_claims.saturating_sub(1);
            }
        }
        let generation = if plan.bump_run_generation {
            graph.run.generation.saturating_add(1)
        } else {
            graph.run.generation
        };
        let snap = StateRunSnapshot {
            schema_version: STATE_SNAPSHOT_SCHEMA_VERSION,
            write_seq,
            run_id: graph.run.run_id.clone(),
            run_status: plan
                .new_run_status
                .unwrap_or(graph.run.status)
                .as_str()
                .to_owned(),
            generation,
        };
        let metrics = StateMetricsSnapshot {
            schema_version: STATE_SNAPSHOT_SCHEMA_VERSION,
            write_seq,
            run_id: graph.run.run_id.clone(),
            nodes_by_status,
            active_claims,
        };
        self.publish_run_snapshot(primary_worktree, &snap, &metrics)?;
        if let Some(tap) = outbox {
            tap.on_events(events)?;
        }
        Ok(())
    }

    /// Publish an already-committed [`RunGraphSnapshot`] directly without re-applying transition
    /// deltas or double-bumping `generation`.
    pub fn publish_committed_graph(
        &self,
        primary_worktree: &Path,
        graph: &RunGraphSnapshot,
        write_seq: u64,
    ) -> Result<bool, AcddError> {
        let mut nodes_by_status: BTreeMap<String, usize> = BTreeMap::new();
        for node in &graph.nodes {
            *nodes_by_status
                .entry(node.status.as_str().to_owned())
                .or_insert(0) += 1;
        }
        let active_claims = graph
            .claims
            .iter()
            .filter(|c| c.outcome == crate::types::ClaimOutcome::Active)
            .count();
        let snap = StateRunSnapshot {
            schema_version: STATE_SNAPSHOT_SCHEMA_VERSION,
            write_seq,
            run_id: graph.run.run_id.clone(),
            run_status: graph.run.status.as_str().to_owned(),
            generation: graph.run.generation,
        };
        let metrics = StateMetricsSnapshot {
            schema_version: STATE_SNAPSHOT_SCHEMA_VERSION,
            write_seq,
            run_id: graph.run.run_id.clone(),
            nodes_by_status,
            active_claims,
        };
        self.publish_run_snapshot(primary_worktree, &snap, &metrics)
    }
}
