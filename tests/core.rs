#[path = "common/mod.rs"]
pub mod common;

#[path = "core/adapters.rs"]
mod adapters;
#[path = "core/arch_lint.rs"]
mod arch_lint;
#[path = "core/ast_contracts.rs"]
mod ast_contracts;
#[path = "core/build_query_roundtrip.rs"]
mod build_query_roundtrip;
#[path = "core/compact_schema.rs"]
mod compact_schema;
#[path = "core/config_adapters.rs"]
mod config_adapters;
#[path = "core/coverage_diagnostics.rs"]
mod coverage_diagnostics;
#[path = "core/database_guard.rs"]
mod database_guard;
#[path = "core/debug_logging.rs"]
mod debug_logging;
#[path = "core/delta_rollback.rs"]
mod delta_rollback;
#[path = "core/docs_check.rs"]
mod docs_check;
#[path = "core/edge_aggregation.rs"]
mod edge_aggregation;
#[path = "core/fact_persistence.rs"]
mod fact_persistence;
#[path = "core/file_locks.rs"]
mod file_locks;
#[path = "core/file_roles.rs"]
mod file_roles;
#[path = "core/fs_confinement.rs"]
mod fs_confinement;
#[path = "core/git_worktrees.rs"]
mod git_worktrees;
#[path = "core/markdown_structure.rs"]
mod markdown_structure;
#[cfg(target_os = "linux")]
#[path = "core/platform_memory.rs"]
mod platform_memory;
#[path = "core/reader_row_limits.rs"]
mod reader_row_limits;
#[cfg(unix)]
#[path = "core/release_packaging.rs"]
mod release_packaging;
#[cfg(unix)]
#[path = "core/reload_executable.rs"]
mod reload_executable;
#[path = "core/scanner_guard_limits.rs"]
mod scanner_guard_limits;
#[path = "core/storage_batches.rs"]
mod storage_batches;
#[path = "core/telemetry_spans.rs"]
mod telemetry_spans;
#[path = "core/typed_signals.rs"]
mod typed_signals;

mod incremental {
    #[path = "../incremental/directory_slice.rs"]
    mod directory_slice;
    #[path = "../incremental/doc_parity.rs"]
    mod doc_parity;
    #[path = "../incremental/module_scope.rs"]
    mod module_scope;
    #[path = "../incremental/resolution_identity.rs"]
    mod resolution_identity;
    #[path = "../incremental/scope.rs"]
    mod scope;
    #[path = "../incremental/single_pass_spool_and_parallel_delta.rs"]
    mod single_pass_spool_and_parallel_delta;
}
