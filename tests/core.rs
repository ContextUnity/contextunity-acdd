#[path = "common/mod.rs"]
pub mod common;

#[path = "core/adapters.rs"]
mod adapters;
#[path = "core/debug_logging.rs"]
mod debug_logging;
#[path = "core/docs_check.rs"]
mod docs_check;
#[path = "core/explicit_root_cwd.rs"]
mod explicit_root_cwd;
#[path = "core/fs_confinement.rs"]
mod fs_confinement;
#[path = "core/git_worktrees.rs"]
mod git_worktrees;
#[path = "core/markdown_structure.rs"]
mod markdown_structure;
#[cfg(target_os = "linux")]
#[path = "core/platform_memory.rs"]
mod platform_memory;
#[cfg(unix)]
#[path = "core/release_packaging.rs"]
mod release_packaging;
#[cfg(unix)]
#[path = "core/reload_executable.rs"]
mod reload_executable;
#[path = "core/telemetry_spans.rs"]
mod telemetry_spans;
