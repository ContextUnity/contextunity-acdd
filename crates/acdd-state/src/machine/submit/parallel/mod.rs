//! Parallel container admission, sliding-window promotion, and consolidated barrier failure.

mod barrier;
mod helpers;
mod propagation;
mod task_unlock;

pub(crate) use barrier::finalize_parallel_barrier_failure;
pub(crate) use helpers::{
    activate_node_and_parallel_children, has_barrier_pending_siblings,
    has_in_progress_sibling_branch, is_branch_in_progress, parse_findings_artifact,
    promote_parallel_window, resolve_parallel_parent, shares_parallel_ancestor,
    subtree_activation_limit,
};
pub(super) use helpers::{
    activate_pass_chain, build_findings_artifact, compute_reset_gate_id,
    reset_reentry_before_anchor, resolve_fail_route, PassChainOutcome,
};
pub(super) use propagation::{propagate_container_completion, PropagationOutcome};
pub(crate) use task_unlock::unblock_newly_ready_tasks;
pub(super) use task_unlock::{close_shard_root, make_gate_artifact};
