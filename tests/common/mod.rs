//! Shared support for root `acdd` integration tests.
//!
//! Pure code-plane helpers live in `crates/acdd-code/tests/common/` and are transitionally
//! re-exported here until Wave 5 migrates host tests off `acdd-code`.

#[path = "../../crates/acdd-code/tests/common/mod.rs"]
mod code_common;
pub use code_common::*;

#[cfg(feature = "test-support")]
pub mod cli;
#[cfg(feature = "test-support")]
pub mod mcp_client;
#[cfg(feature = "test-support")]
pub mod mcp_harness;

/// Kills and reaps a test child during teardown; a child that already exited is not an error.
pub fn kill_and_reap(child: &mut std::process::Child) {
    #[expect(
        clippy::let_underscore_must_use,
        reason = "kill fails harmlessly when the child already exited; wait below reaps it either way"
    )]
    let _ = child.kill();
    #[expect(
        clippy::let_underscore_must_use,
        reason = "teardown reap only; the exit status of a killed child carries no test signal"
    )]
    let _ = child.wait();
}

/// Converts a child PID to the signed `pid_t` that process-group signals take.
#[cfg(unix)]
pub fn child_pid(child: &std::process::Child) -> libc::pid_t {
    libc::pid_t::try_from(child.id()).expect("child PID fits in pid_t")
}
