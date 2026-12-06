//! Parallel container admission, sliding-window promotion, and consolidated barrier failure.

mod barrier;
mod helpers;
mod propagation;
mod task_unlock;

pub(crate) use barrier::finalize_parallel_barrier_failure;
pub(crate) use helpers::{
    activate_node_and_parallel_children, has_barrier_pending_siblings_pub,
    has_in_progress_sibling_branch, is_branch_in_progress, parse_findings_artifact,
    promote_parallel_window, resolve_parallel_parent, shares_parallel_ancestor,
};
pub(super) use helpers::{build_findings_artifact, has_barrier_pending_siblings};
pub(super) use propagation::{
    complete_swarm_container_and_advance, handle_root_container_completion,
};
pub(super) use task_unlock::unblock_newly_ready_tasks;
pub(crate) use task_unlock::unlock_eligible_pending_tasks_for_patches;
