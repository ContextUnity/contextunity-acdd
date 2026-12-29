//! Linux sandbox backend shell (upgraded with Landlock/namespaces/seccomp/rlimits in Wave 2A).

#[cfg(target_os = "linux")]
use super::policy::{
    SandboxBackendKind, SandboxChildOutput, SandboxCommand, SandboxPolicy, SandboxProvider,
};
#[cfg(target_os = "linux")]
use super::probe::{probe_host_sandbox, SandboxCapabilities};
#[cfg(target_os = "linux")]
use acdd_core::errors::{AcddError, ErrorCode};

/// Minimal fail-closed Wave 1 Linux sandbox provider.
#[cfg(target_os = "linux")]
pub(crate) struct LinuxSandboxBackend;

#[cfg(target_os = "linux")]
impl SandboxProvider for LinuxSandboxBackend {
    fn kind(&self) -> SandboxBackendKind {
        SandboxBackendKind::Linux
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
                "linux sandbox execution ({:?}) is not yet enabled for '{}' ({} args, {} env) in '{}'",
                self.kind(),
                cmd.program,
                cmd.args.len(),
                cmd.env.len(),
                policy.worktree_root.display()
            ),
        )
        .with_hint("Wave 2A (landlock-namespace-sandbox-backend) enables Linux process execution"))
    }
}
