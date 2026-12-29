//! Gate command execution, role runner spawning, and topological wave orchestration.

pub mod command;
mod process;
pub mod spawner;
pub mod waves;

#[cfg(feature = "store-sqlite")]
pub(crate) use command::render_deduped_segments;
pub use command::{execute_gate_commands, CommandExecReq};
#[cfg(feature = "store-sqlite")]
pub(crate) use process::next_attempt_log_relpath;
pub use spawner::{
    spawn_role_runner_borrowed, verify_runner_submitted, RoleSpawnBorrow, RoleSpawnOutcome,
};
pub use waves::WaveExecutionReport;
