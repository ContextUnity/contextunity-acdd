//! Landlock ABI v1-v4 FS/TCP plan builder and async-signal-safe `restrict_self`.

use crate::sandbox::policy::SandboxPolicy;
use crate::sandbox::probe::LandlockAbiVersion;
use std::path::PathBuf;

const SYSTEM_RO_ROOTS: &[&str] = &[
    "/usr", "/bin", "/sbin", "/lib", "/lib64", "/etc", "/proc", "/dev",
];

#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct LandlockPlan {
    pub abi: LandlockAbiVersion,
    pub ro_paths: Vec<PathBuf>,
    pub rw_paths: Vec<PathBuf>,
    pub deny_tcp: bool,
}

/// Pure ruleset plan mapping probed Landlock ABI and `SandboxPolicy` paths.
pub(super) fn build_landlock_plan(policy: &SandboxPolicy, abi: LandlockAbiVersion) -> LandlockPlan {
    let mut ro_paths: Vec<PathBuf> = SYSTEM_RO_ROOTS.iter().map(PathBuf::from).collect();
    for p in &policy.ro_toolchain_prefixes {
        if !ro_paths.contains(p) {
            ro_paths.push(p.clone());
        }
    }
    LandlockPlan {
        abi,
        ro_paths,
        rw_paths: vec![policy.worktree_root.clone()],
        deny_tcp: abi >= LandlockAbiVersion::V4,
    }
}

#[cfg(target_os = "linux")]
pub(super) fn prepare_landlock(
    plan: &LandlockPlan,
    require_all: bool,
) -> Result<Option<std::os::unix::io::OwnedFd>, acdd_core::errors::AcddError> {
    use acdd_core::errors::{AcddError, ErrorCode};
    use landlock::{
        Access, AccessFs, AccessNet, CompatLevel, Compatible, PathBeneath, PathFd, Ruleset,
        RulesetAttr, RulesetCreatedAttr, ABI,
    };
    let abi = match plan.abi {
        LandlockAbiVersion::Unsupported => return Ok(None),
        LandlockAbiVersion::V1 => ABI::V1,
        LandlockAbiVersion::V2 => ABI::V2,
        LandlockAbiVersion::V3 => ABI::V3,
        LandlockAbiVersion::V4 => ABI::V4,
    };
    let compat = if require_all {
        CompatLevel::HardRequirement
    } else {
        CompatLevel::BestEffort
    };
    let err = |m: String| AcddError::new(ErrorCode::GuardIsolationUnavailable, m);
    let mut ruleset = Ruleset::default()
        .set_compatibility(compat)
        .handle_access(AccessFs::from_all(abi))
        .map_err(|e| err(format!("landlock fs handle_access failed: {e}")))?;
    if plan.deny_tcp {
        ruleset = ruleset
            .handle_access(AccessNet::from_all(abi))
            .map_err(|e| err(format!("landlock tcp handle_access failed: {e}")))?;
    }
    let mut created = ruleset
        .create()
        .map_err(|e| err(format!("landlock create ruleset failed: {e}")))?;
    let ro_access = AccessFs::from_read(abi);
    let rw_access = AccessFs::from_all(abi);
    for (paths, access, required) in [
        (&plan.ro_paths, ro_access, false),
        (&plan.rw_paths, rw_access, true),
    ] {
        for path in paths {
            let entry_access = if !required && !path.is_dir() {
                AccessFs::ReadFile.into()
            } else {
                access
            };
            match PathFd::new(path) {
                Ok(fd) => {
                    created = created
                        .add_rule(PathBeneath::new(fd, entry_access))
                        .map_err(|e| err(format!("landlock add_rule '{}': {e}", path.display())))?;
                }
                Err(landlock::PathFdError::OpenCall { ref source, .. })
                    if !required && source.kind() == std::io::ErrorKind::NotFound => {}
                Err(e) => {
                    return Err(err(format!("landlock open '{}': {e}", path.display())));
                }
            }
        }
    }
    match PathFd::new("/dev/null") {
        Ok(null_fd) => {
            created = created
                .add_rule(PathBeneath::new(null_fd, AccessFs::WriteFile))
                .map_err(|e| err(format!("landlock add_rule '/dev/null': {e}")))?;
        }
        Err(landlock::PathFdError::OpenCall { ref source, .. })
            if source.kind() == std::io::ErrorKind::NotFound => {}
        Err(e) => {
            return Err(err(format!("landlock open '/dev/null': {e}")));
        }
    }
    Ok(Option::<std::os::unix::io::OwnedFd>::from(created))
}

#[cfg(target_os = "linux")]
pub(super) fn apply_landlock(ruleset_fd: libc::c_int) -> Result<(), i32> {
    // SAFETY: ruleset_fd is a valid Landlock ruleset fd created in the parent before fork;
    // NO_NEW_PRIVS is already set by apply_pre_exec.
    super::check_syscall(
        unsafe { libc::syscall(libc::SYS_landlock_restrict_self, ruleset_fd, 0u32) },
        libc::EINVAL,
    )
}
