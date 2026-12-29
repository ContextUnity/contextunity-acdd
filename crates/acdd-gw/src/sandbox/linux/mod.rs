//! Linux kernel sandbox backend (`namespaces -> PR_SET_PDEATHSIG -> Landlock -> rlimits -> seccomp`).

mod landlock;
mod namespaces;
mod rlimits;
mod seccomp;
#[cfg(test)]
mod tests;

#[cfg(target_os = "linux")]
use super::policy::{
    SandboxBackendKind, SandboxChildOutput, SandboxCommand, SandboxPolicy, SandboxProvider,
    SandboxValidation,
};
#[cfg(target_os = "linux")]
use super::probe::{
    probe_host_sandbox, LandlockAbiVersion, SandboxCapabilities, SeccompStatus, UserNsStatus,
};
#[cfg(target_os = "linux")]
use acdd_core::errors::{AcddError, ErrorCode};
#[cfg(target_os = "linux")]
use std::os::unix::io::AsRawFd;
#[cfg(target_os = "linux")]
use std::os::unix::process::CommandExt;
#[cfg(target_os = "linux")]
use std::process::Command;

#[cfg(target_os = "linux")]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(u8)]
pub(super) enum PreExecStage {
    Namespaces = 2,
    Landlock = 3,
    Rlimits = 4,
    Seccomp = 5,
}

#[cfg(target_os = "linux")]
impl PreExecStage {
    fn from_byte(b: u8) -> &'static str {
        match b {
            2 => "namespaces",
            3 => "landlock",
            4 => "rlimits",
            5 => "seccomp",
            _ => "unknown",
        }
    }
}

#[cfg(target_os = "linux")]
fn linux_err(msg: impl Into<String>) -> AcddError {
    AcddError::new(ErrorCode::GuardIsolationUnavailable, msg)
}

#[cfg(target_os = "linux")]
pub(super) fn check_syscall(rc: libc::c_long, fallback: i32) -> Result<(), i32> {
    if rc == 0 {
        Ok(())
    } else {
        Err(std::io::Error::last_os_error()
            .raw_os_error()
            .unwrap_or(fallback))
    }
}

#[cfg(target_os = "linux")]
fn set_no_new_privs() -> Result<(), i32> {
    // SAFETY: PR_SET_NO_NEW_PRIVS takes scalar arguments and is required before Landlock/seccomp.
    check_syscall(
        libc::c_long::from(unsafe { libc::prctl(libc::PR_SET_NO_NEW_PRIVS, 1, 0, 0, 0) }),
        libc::EPERM,
    )
}

#[cfg(target_os = "linux")]
struct PreExecPlan {
    require_all: bool,
    ll_raw_fd: Option<libc::c_int>,
    rlimit_plan: rlimits::RlimitPlan,
    use_seccomp: bool,
    seccomp_prog: Vec<seccomp::SockFilter>,
}

#[cfg(target_os = "linux")]
fn apply_pre_exec(plan: &PreExecPlan) -> Result<(), (PreExecStage, i32)> {
    // SAFETY: PR_SET_PDEATHSIG takes scalar args and ensures PID 1 dies if the wrapper is SIGKILLed.
    check_syscall(
        libc::c_long::from(unsafe { libc::prctl(libc::PR_SET_PDEATHSIG, libc::SIGKILL, 0, 0, 0) }),
        libc::EINVAL,
    )
    .map_err(|e| (PreExecStage::Namespaces, e))?;
    // SAFETY: `signal(SIGTERM, SIG_DFL)` is async-signal-safe in pre_exec.
    unsafe {
        let _ = libc::signal(libc::SIGTERM, libc::SIG_DFL);
    }
    if plan.ll_raw_fd.is_some() || plan.use_seccomp {
        set_no_new_privs().map_err(|e| (PreExecStage::Landlock, e))?;
    }
    if let Some(fd) = plan.ll_raw_fd {
        landlock::apply_landlock(fd).map_err(|e| (PreExecStage::Landlock, e))?;
    } else if plan.require_all {
        return Err((PreExecStage::Landlock, libc::EOPNOTSUPP));
    }
    rlimits::apply_rlimits(&plan.rlimit_plan).map_err(|e| (PreExecStage::Rlimits, e))?;
    if plan.use_seccomp {
        seccomp::apply_seccomp(&plan.seccomp_prog).map_err(|e| (PreExecStage::Seccomp, e))?;
    } else if plan.require_all {
        return Err((PreExecStage::Seccomp, libc::EOPNOTSUPP));
    }
    Ok(())
}

#[cfg(target_os = "linux")]
fn write_stage_err(fd: libc::c_int, stage: PreExecStage, errno: i32) {
    let mut pkt = [0u8; 5];
    pkt[0] = stage as u8;
    pkt[1..5].copy_from_slice(&errno.to_le_bytes());
    // SAFETY: fd is the child's O_CLOEXEC error pipe write end; pkt is stack-local.
    unsafe {
        let _ = libc::write(fd, pkt.as_ptr().cast::<libc::c_void>(), pkt.len());
    }
}

#[cfg(target_os = "linux")]
fn read_stage_err(fd: libc::c_int) -> Option<(&'static str, i32)> {
    let mut pkt = [0u8; 5];
    // SAFETY: fd is the parent's pipe read end; pkt is stack-local.
    let n = unsafe { libc::read(fd, pkt.as_mut_ptr().cast::<libc::c_void>(), pkt.len()) };
    if n == 5 {
        let errno = i32::from_le_bytes([pkt[1], pkt[2], pkt[3], pkt[4]]);
        Some((PreExecStage::from_byte(pkt[0]), errno))
    } else {
        None
    }
}

#[cfg(target_os = "linux")]
fn make_cloexec_pipe() -> Result<(libc::c_int, libc::c_int), AcddError> {
    let mut fds = [0 as libc::c_int; 2];
    // SAFETY: fds is a valid 2-element stack buffer for pipe2.
    if unsafe { libc::pipe2(fds.as_mut_ptr(), libc::O_CLOEXEC) } != 0 {
        return Err(linux_err(format!(
            "pipe2 failed: {}",
            std::io::Error::last_os_error()
        )));
    }
    Ok((fds[0], fds[1]))
}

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
        let caps = self.probe();
        let validation = policy.validate_against(&caps)?;
        let require_all = match &validation {
            SandboxValidation::Enforced => true,
            SandboxValidation::AdvisoryDegraded(gaps) => {
                eprintln!(
                    "acdd-gw: warning: sandbox advisory degraded mode: {}",
                    gaps.join("; ")
                );
                false
            }
        };
        let ll_plan = landlock::build_landlock_plan(policy, caps.landlock_abi);
        let ll_fd = if caps.landlock_abi != LandlockAbiVersion::Unsupported {
            landlock::prepare_landlock(&ll_plan, require_all)?
        } else {
            None
        };
        let (uid_map, gid_map) = namespaces::prepare_id_maps();
        let overmounts = namespaces::prepare_overmounts(&namespaces::build_overmount_plan(policy))?;
        if caps.userns == UserNsStatus::Available {
            namespaces::apply_namespaces(&uid_map, &gid_map, &overmounts).map_err(|(_, e)| {
                linux_err(format!(
                    "{:?} sandbox namespaces failed: errno {e} ({})",
                    self.kind(),
                    std::io::Error::from_raw_os_error(e)
                ))
            })?;
        } else if require_all {
            return Err(linux_err("user namespaces unavailable"));
        }
        let pre_exec_plan = PreExecPlan {
            require_all,
            ll_raw_fd: ll_fd.as_ref().map(AsRawFd::as_raw_fd),
            rlimit_plan: rlimits::build_rlimit_plan(&policy.resource_limits),
            use_seccomp: caps.seccomp == SeccompStatus::Available,
            seccomp_prog: seccomp::build_seccomp_filter(seccomp::host_audit_arch())
                .map_err(linux_err)?,
        };
        let (err_rd, err_wr) = make_cloexec_pipe()?;
        let mut command = Command::new(&cmd.program);
        command
            .args(&cmd.args)
            .env_clear()
            .envs(cmd.env.iter().map(|(k, v)| (k, v)))
            .current_dir(&policy.worktree_root);
        // SAFETY: All allocations (CStrings, BPF filter, Landlock fd, id maps) complete above;
        // pre_exec performs only async-signal-safe syscalls with zero heap allocation or locking.
        unsafe {
            command.pre_exec(move || {
                if let Err((stage, e)) = apply_pre_exec(&pre_exec_plan) {
                    write_stage_err(err_wr, stage, e);
                    return Err(std::io::Error::from_raw_os_error(e));
                }
                Ok(())
            });
        }
        let spawn_res = command.spawn();
        // SAFETY: err_wr is no longer needed in the parent after fork/spawn returns.
        unsafe { libc::close(err_wr) };
        let stage_err = read_stage_err(err_rd);
        // SAFETY: err_rd is closed after reading any pre-exec failure packet.
        unsafe { libc::close(err_rd) };
        let mut child = spawn_res.map_err(|e| match stage_err {
            Some((stage, errno)) => linux_err(format!(
                "{:?} sandbox pre_exec failed at {stage}: errno {errno} ({})",
                self.kind(),
                std::io::Error::from_raw_os_error(errno)
            )),
            None => linux_err(format!(
                "failed to spawn {:?} sandboxed process: {e}",
                self.kind()
            )),
        })?;
        drop(ll_fd);
        let status = child
            .wait()
            .map_err(|e| linux_err(format!("failed waiting on sandboxed child: {e}")))?;
        Ok(SandboxChildOutput {
            exit_code: status.code().unwrap_or(128),
        })
    }
}
