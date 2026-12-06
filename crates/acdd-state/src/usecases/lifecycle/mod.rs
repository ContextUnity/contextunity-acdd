//! Shared lifecycle infrastructure: lock ordering, path policies, profile/spec resolution,
//! cross-workspace dependency queries, PID liveness checks, and tombstone cleanup recovery.

mod cleanup;
mod io;
mod runs;
mod specs;
mod workspace;

pub use acdd_spec::{next_spec_id_for_prefix, read_confined_utf8};
pub(crate) use io::combine_check_observations;
#[cfg(any(test, feature = "test-support"))]
pub use io::prune_old_run_trace_dirs;
pub use io::{
    append_trace_event, current_session_fingerprint, is_local_pid_alive, list_all_runs,
    prune_old_run_trace_dirs_for_state_db,
};
pub(super) use runs::cleanup_tombstone;
pub(crate) use runs::{
    build_tombstone_cleanup_manifest_from_snapshot, is_managed_run_branch,
    resume_pending_tombstone_cleanups_dyn,
};
pub use runs::{
    collect_integration_inputs, compute_unintegrated_tasks, generate_run_id, list_all_tombstones,
    load_active_run_graph, resolve_active_run, resolve_run_optional, LoadedRunGraph,
};
pub(crate) use specs::auto_select_ready_cursor_in;
pub use specs::{
    auto_select_context_cursor, auto_select_ready_cursor, effective_spec_collections,
    parse_cursor_for_snapshot, parse_profile_from_run, to_machine_profile,
};
pub(crate) use specs::{
    compute_archive_relpath, owning_collection_for, parse_spec_in_collections,
    reconcile_restored_runs_with_archives,
};
pub(super) use workspace::snapshot_worktree_layout;
pub use workspace::{
    acquire_repo_lock, build_path_policy, checkout_config, effective_modules_for_profile,
    ensure_blackboard_enabled, ensure_state_enabled, primary_workspace_root,
    resolve_bound_node_worktree, resolve_node_worktree, resolve_repo_layout_optional,
    resolve_source_checkout, validate_profile_fail_closed,
};
pub(crate) use workspace::{
    apply_effective_isolation, with_repo_lock_and_maintenance,
    with_repo_lock_and_maintenance_unchecked,
};

#[cfg(test)]
mod tests {
    use super::io::current_host_id;
    use super::*;
    use crate::harness::RunHarness;
    use crate::types::NodeKind;
    use acdd_core::config::{default_specs, WORKTREES_DIR};
    use acdd_core::response::ResponsePolicy;
    use acdd_core::subsystems::SubsystemRegistry;
    use std::collections::BTreeMap;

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
            if node.kind == NodeKind::Task {
                node.branch = Some("task/AC-001-t1".to_owned());
                node.worktree = Some(
                    root.join(WORKTREES_DIR)
                        .join("AC-001-t1")
                        .to_string_lossy()
                        .into_owned(),
                );
            }
        }
        let cfg = crate::usecases::config::StateEngineConfig {
            workspace_root: root.to_path_buf(),
            worktree: root.to_path_buf(),
            state_db_override: None,
            code_db_path: None,
            spec_collections: default_specs(),
            workflows_dirs: Vec::new(),
            linked_workspaces: BTreeMap::new(),
            modules: SubsystemRegistry::default(),
            response_policy: ResponsePolicy::default(),
            retain_traces: 10,
            max_snapshot_file_bytes: None,
            allowed_binary_extensions: None,
            claim_envelope_budget: None,
        };

        // 1. Manual worktrees profile never populates worktrees/branches into cleanup_manifest.
        let manual_manifest = build_tombstone_cleanup_manifest_from_snapshot(&cfg, &graph, root);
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
                .find(|n| n.kind == NodeKind::Task)
                .unwrap()
                .clone()
        });
        let manifest = build_tombstone_cleanup_manifest_from_snapshot(&cfg, &managed_graph, root);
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
