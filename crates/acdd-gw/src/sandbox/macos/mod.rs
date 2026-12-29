//! macOS Seatbelt sandbox backend (SBPL profile generator and `/usr/bin/sandbox-exec` runner).

#[cfg(any(target_os = "macos", test))]
pub(crate) mod profile;
#[cfg(target_os = "macos")]
mod runner;
#[cfg(test)]
mod tests;

#[cfg(target_os = "macos")]
use super::policy::{
    SandboxBackendKind, SandboxChildOutput, SandboxCommand, SandboxPolicy, SandboxProvider,
};
#[cfg(target_os = "macos")]
use super::probe::{probe_host_sandbox, SandboxCapabilities};
#[cfg(target_os = "macos")]
use acdd_core::errors::AcddError;

/// macOS Seatbelt sandbox provider backed by `/usr/bin/sandbox-exec`.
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
        runner::run_sandboxed(self.kind(), policy, cmd, &self.probe())
    }
}
