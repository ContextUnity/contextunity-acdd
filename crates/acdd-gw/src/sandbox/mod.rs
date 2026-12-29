//! Crate-internal sandbox SPI, policy schema, kernel capability probe, and OS backends.

#[cfg(any(target_os = "linux", test))]
pub(crate) mod linux;
#[cfg(any(target_os = "macos", test))]
pub(crate) mod macos;
pub(crate) mod policy;
pub(crate) mod probe;

pub(crate) use policy::{
    scrub_env, SandboxCommand, SandboxEnforcement, SandboxPolicy, SandboxProvider,
};
pub(crate) use probe::probe_host_sandbox;

/// Return the singleton sandbox provider for the current target OS.
pub(crate) fn default_sandbox_provider() -> &'static dyn SandboxProvider {
    #[cfg(target_os = "linux")]
    {
        &linux::LinuxSandboxBackend
    }
    #[cfg(target_os = "macos")]
    {
        &macos::SeatbeltSandboxBackend
    }
    #[cfg(not(any(target_os = "linux", target_os = "macos")))]
    {
        use acdd_core::errors::{AcddError, ErrorCode};
        use policy::{SandboxBackendKind, SandboxChildOutput};
        use probe::SandboxCapabilities;
        struct UnsupportedBackend;
        impl SandboxProvider for UnsupportedBackend {
            fn kind(&self) -> SandboxBackendKind {
                SandboxBackendKind::Unsupported
            }
            fn probe(&self) -> SandboxCapabilities {
                probe_host_sandbox()
            }
            fn spawn(
                &self,
                policy: &SandboxPolicy,
                cmd: &SandboxCommand,
            ) -> Result<SandboxChildOutput, AcddError> {
                let _ = policy.validate_against(&self.probe())?;
                Err(AcddError::new(
                    ErrorCode::GuardIsolationUnavailable,
                    format!(
                        "unsupported OS sandbox backend for '{}' ({} args) in '{}'",
                        cmd.program,
                        cmd.args.len(),
                        policy.worktree_root.display()
                    ),
                ))
            }
        }
        &UnsupportedBackend
    }
}
