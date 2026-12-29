//! macOS Seatbelt sandbox backend shell (upgraded with SBPL/sandbox-exec in Wave 2B).

#[cfg(target_os = "macos")]
use super::policy::{
    SandboxBackendKind, SandboxChildOutput, SandboxCommand, SandboxPolicy, SandboxProvider,
};
#[cfg(target_os = "macos")]
use super::probe::{probe_host_sandbox, SandboxCapabilities};
#[cfg(target_os = "macos")]
use acdd_core::errors::{AcddError, ErrorCode};

/// Minimal fail-closed Wave 1 macOS Seatbelt sandbox provider.
#[cfg(target_os = "macos")]
pub(crate) struct SeatbeltSandboxBackend;

#[cfg(target_os = "macos")]
impl SandboxProvider for SeatbeltSandboxBackend {
    fn kind(&self) -> SandboxBackendKind {
        SandboxBackendKind::Macos
    }

    fn probe(&self) -> SandboxCapabilities {
        probe_host_sandbox()
    }

    fn spawn(
        &self,
        policy: &SandboxPolicy,
        cmd: &SandboxCommand,
    ) -> Result<SandboxChildOutput, AcddError> {
        let _validation = policy.validate_against(&self.probe())?;
        Err(AcddError::new(
            ErrorCode::GuardIsolationUnavailable,
            format!(
                "macos seatbelt execution ({:?}) is not yet enabled for '{}' ({} args, {} env) in '{}'",
                self.kind(),
                cmd.program,
                cmd.args.len(),
                cmd.env.len(),
                policy.worktree_root.display()
            ),
        )
        .with_hint("Wave 2B (seatbelt-sandbox-backend) enables macOS sandbox-exec execution"))
    }
}
