//! Shared lifecycle infrastructure: lock ordering, path policies, profile/spec resolution,
//! cross-workspace dependency queries, PID liveness checks, and tombstone cleanup recovery.

mod archive_reconcile;
mod cleanup;
mod io;
mod profile_gate;
mod repo_lock;
mod runs;
mod specs;
mod workspace;

pub use acdd_core::spec::{next_spec_id_for_prefix, read_confined_utf8};
pub(crate) use archive_reconcile::reconcile_restored_runs_with_archives;
pub(super) use cleanup::cleanup_tombstone;
pub(crate) use cleanup::{
    build_tombstone_cleanup_manifest_from_snapshot, resume_pending_tombstone_cleanups_dyn,
};
#[cfg(any(test, feature = "test-support"))]
pub use io::prune_old_run_trace_dirs;
pub use io::{
    append_trace_event, current_session_fingerprint, is_local_pid_alive, list_all_runs,
    list_all_tombstones, prune_old_run_trace_dirs_for_state_db,
};

/// Parameters for refreshing or clearing `active-claim.json` in `publish_post_commit_telemetry`.
pub(crate) struct ClaimMirrorUpdate<'a> {
    pub(crate) worktree: &'a std::path::Path,
    pub(crate) snapshot: Option<&'a crate::observability::ActiveClaimSnapshot>,
    pub(crate) expected: Option<(&'a acdd_core::contracts::ids::NodeCursor, u32)>,
}

fn read_post_commit_graph_and_seq(
    backend: &dyn crate::store::traits::StateBackend,
    fallback_graph: &crate::types::RunGraphSnapshot,
    warnings: &mut Option<&mut Vec<String>>,
) -> (Option<crate::types::RunGraphSnapshot>, u64) {
    match backend.load_run_graph_with_seq(&fallback_graph.run.run_id) {
        Ok(pair) => pair,
        Err(err) => {
            record_warning(warnings, "post-commit graph+seq read failed", err);
            (None, fallback_graph.run.generation)
        }
    }
}

fn record_warning(
    warnings: &mut Option<&mut Vec<String>>,
    label: &str,
    err: acdd_core::errors::AcddError,
) {
    if let Some(ws) = warnings.as_deref_mut() {
        ws.push(format!("{label}: {err}"));
    }
}

/// Refresh or clear `active-claim.json`, publish atomic post-commit telemetry snapshots, and
/// notify the passive [`crate::observability::OutboxTap`] even on the committed-graph path.
pub(crate) fn publish_post_commit_telemetry(
    backend: &dyn crate::store::traits::StateBackend,
    primary_worktree: &std::path::Path,
    claim: Option<ClaimMirrorUpdate<'_>>,
    fallback_graph: &crate::types::RunGraphSnapshot,
    outbox: Option<&dyn crate::observability::OutboxTap>,
    events: impl FnOnce(
        u64,
        &crate::types::RunGraphSnapshot,
    ) -> Vec<crate::types::TransitionEventEnvelope>,
    mut warnings: Option<&mut Vec<String>>,
) {
    if let Some(c) = claim {
        if c.snapshot.is_some() || c.expected.is_some() {
            if let Err(err) = crate::observability::TelemetryTap
                .write_active_claim(c.worktree, c.snapshot, c.expected)
            {
                record_warning(&mut warnings, "post-commit active-claim update failed", err);
            }
        }
    }
    let (post_graph, seq) = read_post_commit_graph_and_seq(backend, fallback_graph, &mut warnings);
    let seq_base = post_graph.as_ref().unwrap_or(fallback_graph);
    let built = events(seq, seq_base);
    if let Some(ref pg) = post_graph {
        if let Err(err) =
            crate::observability::TelemetryTap.publish_committed_graph(primary_worktree, pg, seq)
        {
            record_warning(&mut warnings, "post-commit telemetry snapshot failed", err);
        }
        if let Some(tap) = outbox.filter(|_| !built.is_empty()) {
            if let Err(err) = tap.on_events(&built) {
                record_warning(&mut warnings, "post-commit outbox tap failed", err);
            }
        }
    } else if let Err(err) = crate::observability::TelemetryTap.observe_events(
        primary_worktree,
        fallback_graph,
        &built,
        outbox,
    ) {
        record_warning(&mut warnings, "post-commit telemetry snapshot failed", err);
    }
}
pub(crate) use profile_gate::apply_effective_isolation;
pub use profile_gate::{
    effective_modules_for_profile, ensure_blackboard_enabled, ensure_state_enabled,
    validate_profile_fail_closed,
};
pub(super) use repo_lock::snapshot_worktree_layout;
pub use repo_lock::{acquire_repo_lock, resolve_repo_layout_optional};
pub(crate) use repo_lock::{
    with_repo_lock_and_maintenance, with_repo_lock_and_maintenance_unchecked,
};
pub use runs::{
    collect_integration_inputs, compute_unintegrated_tasks, load_active_run_graph,
    resolve_active_run, resolve_run_optional, LoadedRunGraph,
};
pub use specs::{
    auto_select_context_cursor, parse_cursor_for_snapshot, parse_profile_from_run,
    to_machine_profile,
};
pub(crate) use specs::{compute_archive_relpath, owning_collection_for};
pub use workspace::{
    build_path_policy, checkout_config, primary_workspace_root, resolve_bound_node_worktree,
    resolve_node_worktree, resolve_source_checkout,
};
#[cfg(test)]
mod tests {
    use super::io::current_host_id;
    use super::*;
    use crate::harness::RunHarness;
    use acdd_core::config::WORKTREES_DIR;

    #[test]
    fn cleanup_manifest_and_pid_guard_invariants() {
        // Read-only root: the crate's own `Cargo.toml` stands in for an existing spec file.
        const SPEC: &str = "Cargo.toml";
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR"));
        let mut graph = RunHarness::build_sample_graph(
            "run-life-1",
            "AC-001",
            root.to_str().unwrap(),
            None,
            &["t1"],
        )
        .expect("build sample graph");
        graph.run.collection = Some("milestones".to_owned());
        graph.run.spec_path = Some(SPEC.to_owned());
        graph.run.branch = Some("feature/user-owned".to_owned());
        for node in &mut graph.nodes {
            if node.is_shard_root() {
                node.branch = Some("task/AC-001-t1".to_owned());
                node.worktree = Some(
                    root.join(WORKTREES_DIR)
                        .join("AC-001-t1")
                        .to_string_lossy()
                        .into_owned(),
                );
            }
        }

        // 1. Manual worktrees profile never populates worktrees/branches into cleanup_manifest.
        let manual_manifest = build_tombstone_cleanup_manifest_from_snapshot(&graph, root);
        assert!(manual_manifest
            .iter()
            .any(|e| e.kind == "spec_file" && e.path_or_ref == SPEC));
        assert!(!manual_manifest
            .iter()
            .any(|e| matches!(e.kind.as_str(), "worktree" | "branch")));

        // 2. Managed worktrees profile includes ONLY ACDD-managed `.worktrees/<run>-...` and `task/<run>-...`.
        let mut managed_graph = graph.clone();
        managed_graph.run.profile_json =
            r#"{"version":2,"git":{"worktrees":"managed"}}"#.to_owned();
        managed_graph.run.worktree = Some(
            root.join(WORKTREES_DIR)
                .join("AC-001")
                .to_string_lossy()
                .into_owned(),
        );
        managed_graph.nodes.push(crate::types::GateNodeRecord {
            worktree: Some(root.join("../manual-wt").to_string_lossy().into_owned()),
            branch: Some("feature/manual-branch".to_owned()),
            ..managed_graph
                .nodes
                .iter()
                .find(|n| n.is_shard_root())
                .unwrap()
                .clone()
        });
        let manifest = build_tombstone_cleanup_manifest_from_snapshot(&managed_graph, root);
        assert!(manifest
            .iter()
            .any(|e| e.kind == "spec_file" && e.path_or_ref == SPEC));
        assert!(manifest
            .iter()
            .any(|e| e.kind == "branch" && e.path_or_ref == "task/AC-001-t1"));
        let expected_t1_wt = format!("{WORKTREES_DIR}/AC-001-t1");
        let expected_run_wt = format!("{WORKTREES_DIR}/AC-001");
        assert!(manifest
            .iter()
            .any(|e| e.kind == "worktree" && e.path_or_ref.ends_with(&expected_t1_wt)));
        assert!(manifest
            .iter()
            .any(|e| e.kind == "worktree" && e.path_or_ref.ends_with(&expected_run_wt)));
        assert!(!manifest.iter().any(
            |e| e.path_or_ref.contains("manual-wt") || e.path_or_ref == "feature/manual-branch"
        ));
        assert!(
            !manifest.iter().any(|e| e.kind == "snapshot_ref"),
            "cleanup_manifest must not emit dead snapshot_ref entries: {manifest:?}"
        );
        assert!(
            !manifest
                .iter()
                .any(|e| e.path_or_ref == "feature/user-owned"),
            "cleanup_manifest must never include user/run branch: {manifest:?}"
        );
        assert!(
            !manifest.iter().any(|e| e.kind == "run_ref"),
            "cleanup_manifest must not emit dead run_ref entries: {manifest:?}"
        );

        // 3. `is_local_pid_alive` guards `pid == 0` and overflowing/negative `pid_t` values.
        let host = current_host_id();
        for bad_fp in [
            format!("{host}:0:0"),
            format!("{host}:{}:0", u32::MAX),
            format!("{host}:{}:0", (i32::MAX as u32) + 1),
        ] {
            assert_eq!(
                is_local_pid_alive(Some(&bad_fp)),
                Some(false),
                "is_local_pid_alive must reject unsafe pid in '{bad_fp}'"
            );
        }
    }
}
