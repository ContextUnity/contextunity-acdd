//! Parallel container admission, sliding-window promotion, and consolidated barrier failure.

mod barrier;
mod findings;
mod helpers;
mod propagation;
mod task_unlock;

pub(crate) use barrier::finalize_parallel_barrier_failure;
pub(super) use barrier::{compute_reset_gate_id, is_forward_remediation_route, resolve_fail_route};
pub(in crate::machine) use barrier::{reset_reentry_before_anchor, ResolvedFailRoute};
pub(super) use findings::{build_findings_artifact, BarrierPendingState, FindingsMeta};
pub(crate) use findings::{has_barrier_pending_siblings, parse_findings_artifact};
pub(crate) use helpers::{
    activate_node_and_parallel_children, has_in_progress_sibling_branch, is_branch_in_progress,
    promote_parallel_window, resolve_parallel_parent, shares_parallel_ancestor,
    subtree_activation_limit,
};
pub(super) use helpers::{activate_pass_chain, PassChainOutcome};
pub(super) use propagation::{
    propagate_container_completion, settle_parallel_node, PropagationOutcome,
};
pub(crate) use task_unlock::unblock_newly_ready_tasks;
pub(super) use task_unlock::{close_shard_root, make_gate_artifact};
