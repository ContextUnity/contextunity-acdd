//! MCP server handle, workspace adapter resolution, and submodule decomposition.

mod admission;
mod code_child;
mod session;
mod types;
mod worktree;

pub(crate) use admission::CallAdmissionMeta;
pub use session::serve_with_state_config;
pub use types::Server;
pub(crate) use types::{primary_workspace_root_for, ReadKey, RequestAdapter};
