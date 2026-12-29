//! Process `setrlimit` clamping for `RLIMIT_CORE`, `RLIMIT_NOFILE`, `RLIMIT_FSIZE`, `RLIMIT_NPROC`.

use crate::sandbox::policy::SandboxResourceLimits;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct RlimitPlan {
    pub core_bytes: u64,
    pub nofile: u64,
    pub fsize_bytes: u64,
    pub nproc: u64,
}

/// Pure rlimit clamping converting [`SandboxResourceLimits`] into kernel bounds.
pub(super) fn build_rlimit_plan(limits: &SandboxResourceLimits) -> RlimitPlan {
    RlimitPlan {
        core_bytes: 0,
        nofile: limits.max_open_files.clamp(64, 65_536),
        fsize_bytes: limits
            .max_memory_bytes
            .clamp(16 * 1024 * 1024, 16 * 1024 * 1024 * 1024),
        nproc: limits.max_processes.clamp(16, 4_096),
    }
}

#[cfg(target_os = "linux")]
pub(super) fn apply_rlimits(plan: &RlimitPlan) -> Result<(), i32> {
    let entries = [
        (libc::RLIMIT_CORE, plan.core_bytes),
        (libc::RLIMIT_NOFILE, plan.nofile),
        (libc::RLIMIT_FSIZE, plan.fsize_bytes),
        (libc::RLIMIT_NPROC, plan.nproc),
    ];
    for (resource, val) in entries {
        let lim = libc::rlimit {
            rlim_cur: val,
            rlim_max: val,
        };
        // SAFETY: lim is a valid stack-allocated struct rlimit with cur == max.
        if unsafe { libc::setrlimit(resource, &lim) } != 0 {
            return Err(std::io::Error::last_os_error()
                .raw_os_error()
                .unwrap_or(libc::EINVAL));
        }
    }
    Ok(())
}
