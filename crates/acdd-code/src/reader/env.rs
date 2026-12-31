//! Shared read environment, typed read errors, and active-node context.

use super::shields;
use crate::reader::codemap::CodeMapReader;
use crate::scanner::Adapter;
use std::path::Path;

/// Typed signal for a single line exceeding the inline read cap (`LINE_TOO_LONG` on the wire).
#[derive(Debug)]
pub(super) struct LineTooLong(pub(super) String);

impl std::fmt::Display for LineTooLong {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(
            f,
            "LINE_TOO_LONG: {}; use detail=\"full\" (48 KiB) or mode=\"search\" with a pattern",
            self.0
        )
    }
}

impl std::error::Error for LineTooLong {}

/// Active `in_progress` node context resolved read-only from `state.sqlite` for `acdd_read`.
pub struct ActiveNodeContext {
    /// Active run identifier.
    pub run_id: acdd_core::contracts::ids::RunId,
    /// Active node cursor (`<gate>` or `<task_ref>.<gate>`).
    pub node_cursor: acdd_core::contracts::ids::NodeCursor,
    /// Whether the active node is a root gate (unscoped root gates default to `**`).
    pub is_root_gate: bool,
    /// Whether the active node uses in-place isolation (`claim_tree` precedes `baseline_commit`).
    pub is_in_place: bool,
    /// Baseline commit OID, if present on the active node.
    pub baseline_commit: Option<String>,
    /// Claim tree OID, if present on the active node.
    pub claim_tree: Option<String>,
    /// Effective admitted write scope for the node's container.
    pub admitted_scope: Vec<String>,
    /// Declarative protected path globs from the resolved gate profile.
    pub protected_paths: Vec<String>,
    /// Canonical workspace path policy incorporating engine-managed specs and DB paths.
    pub path_policy: acdd_core::path_policy::WorkspacePathPolicy,
    /// Whether the active gate configures a registered command.
    pub has_command: bool,
}

/// Borrowed graph, scope, and preload state one read evaluates against.
#[derive(Clone, Copy)]
pub(super) struct ReadEnv<'e> {
    pub(super) root: &'e Path,
    pub(super) adapter: &'e Adapter,
    pub(super) lint: &'e crate::lint_contract::ArchitectureConfig,
    pub(super) conn: Option<&'e CodeMapReader>,
    pub(super) node_ctx: Option<&'e ActiveNodeContext>,
    pub(super) preloaded: Option<&'e shields::PreloadedReadData>,
    pub(super) targets: Option<&'e shields::PreloadedTargets>,
}
