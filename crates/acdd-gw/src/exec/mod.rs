//! Execution broker helpers: confined scratch directories, host `TreeOid` capture,
//! control-plane-complete guard diff collection, process-tree kill, and oneshot runner.

pub(crate) mod oneshot;
pub(crate) mod process_tree;
pub(crate) mod spawn;
pub(crate) mod tree_snapshot;
