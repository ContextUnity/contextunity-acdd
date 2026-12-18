//! Git worktree, snapshot, scoped commit, integration, and stateless crash-recovery operations.

mod archive_links;
mod candidates;
pub mod commit;
mod exec;
pub mod integrate;
pub mod ref_cleanup;
pub mod repack;
pub mod snapshot;
pub(crate) mod task_snapshot;
pub(crate) mod temp_index;
pub mod worktree;
