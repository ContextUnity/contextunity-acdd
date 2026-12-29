//! Host kernel sandbox capability probe and pure classification logic.

use serde::Serialize;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum ProbeOs {
    Linux,
    Macos,
    #[cfg(not(any(target_os = "linux", target_os = "macos")))]
    Other,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum LandlockAbiVersion {
    Unsupported,
    #[cfg(any(target_os = "linux", test))]
    V1,
    #[cfg(any(target_os = "linux", test))]
    V2,
    #[cfg(any(target_os = "linux", test))]
    V3,
    V4,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum UserNsStatus {
    Available,
    #[cfg(any(target_os = "linux", test))]
    RestrictedByAppArmor,
    #[cfg(any(target_os = "linux", test))]
    RestrictedBySysctl,
    Unavailable,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum SeccompStatus {
    Available,
    Unavailable,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum SeatbeltStatus {
    Available,
    Unavailable,
}

/// Raw outcome of attempting an unprivileged Linux namespace `unshare`.
#[cfg(any(target_os = "linux", test))]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum UserNsProbeOutcome {
    Available,
    Denied,
    Unsupported,
}

/// Raw OS probe observations passed into pure [`classify_probe_facts`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct RawProbeFacts {
    pub os: ProbeOs,
    pub landlock_abi: LandlockAbiVersion,
    pub userns: UserNsStatus,
    pub seccomp_ok: bool,
    pub seatbelt_usable: bool,
}

/// Classified host sandbox capabilities and actionable remediation hints.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub(crate) struct SandboxCapabilities {
    pub os: ProbeOs,
    pub landlock_abi: LandlockAbiVersion,
    pub userns: UserNsStatus,
    pub seccomp: SeccompStatus,
    pub seatbelt: SeatbeltStatus,
    pub hints: Vec<String>,
}

/// Classify Linux unprivileged namespace probe result against diagnostic sysctl flags.
///
/// Only `UserNsProbeOutcome::Denied` (`EPERM`/`EACCES`) is attributed to AppArmor or sysctl;
/// other failures (`EINVAL`, `ENOSYS`, `ENOSPC`, fork/wait failure) stay `Unavailable`.
#[cfg(any(target_os = "linux", test))]
pub(crate) fn classify_userns(
    outcome: UserNsProbeOutcome,
    apparmor_restrict: bool,
    sysctl_disabled: bool,
) -> UserNsStatus {
    match outcome {
        UserNsProbeOutcome::Available => UserNsStatus::Available,
        UserNsProbeOutcome::Denied if apparmor_restrict => UserNsStatus::RestrictedByAppArmor,
        UserNsProbeOutcome::Denied if sysctl_disabled => UserNsStatus::RestrictedBySysctl,
        UserNsProbeOutcome::Denied | UserNsProbeOutcome::Unsupported => UserNsStatus::Unavailable,
    }
}

/// Pure, deterministic classifier mapping raw OS observations to [`SandboxCapabilities`].
pub(crate) fn classify_probe_facts(facts: &RawProbeFacts) -> SandboxCapabilities {
    let mut hints = Vec::new();
    let userns = if facts.os == ProbeOs::Linux {
        match facts.userns {
            #[cfg(any(target_os = "linux", test))]
            UserNsStatus::RestrictedByAppArmor => hints.push(
                "Ubuntu 24.04 AppArmor blocks unprivileged user namespaces (apparmor_restrict_unprivileged_userns=1)"
                    .to_owned(),
            ),
            #[cfg(any(target_os = "linux", test))]
            UserNsStatus::RestrictedBySysctl => {
                hints.push("unprivileged user namespaces disabled by sysctl".to_owned());
            }
            UserNsStatus::Unavailable => {
                hints.push("unprivileged CLONE_NEWUSER|CLONE_NEWNET|CLONE_NEWNS probe failed".to_owned());
            }
            UserNsStatus::Available => {}
        }
        facts.userns
    } else {
        UserNsStatus::Unavailable
    };
    if facts.os == ProbeOs::Linux && facts.landlock_abi == LandlockAbiVersion::Unsupported {
        hints.push("Linux kernel lacks Landlock LSM (requires Linux 5.13+ ABI v1+)".to_owned());
    } else if facts.os == ProbeOs::Linux && facts.landlock_abi < LandlockAbiVersion::V4 {
        hints.push(
            "Landlock ABI v4 (Linux 6.7+) absent; network isolation relies on CLONE_NEWNET + seccomp"
                .to_owned(),
        );
    }
    let seccomp = if facts.os == ProbeOs::Linux && facts.seccomp_ok {
        SeccompStatus::Available
    } else {
        SeccompStatus::Unavailable
    };
    let seatbelt = if facts.os == ProbeOs::Macos && facts.seatbelt_usable {
        hints.push("Apple Seatbelt (sandbox-exec) is deprecated; review alternative in docs/architecture/sandbox.md".to_owned());
        SeatbeltStatus::Available
    } else {
        if facts.os == ProbeOs::Macos {
            hints.push("/usr/bin/sandbox-exec is missing or unavailable".to_owned());
        }
        SeatbeltStatus::Unavailable
    };
    SandboxCapabilities {
        os: facts.os,
        landlock_abi: facts.landlock_abi,
        userns,
        seccomp,
        seatbelt,
        hints,
    }
}

/// Probe the live host kernel for sandbox isolation prerequisites.
pub(crate) fn probe_host_sandbox() -> SandboxCapabilities {
    #[cfg(target_os = "linux")]
    let facts = linux_probe_facts();
    #[cfg(target_os = "macos")]
    let facts = RawProbeFacts {
        os: ProbeOs::Macos,
        landlock_abi: LandlockAbiVersion::Unsupported,
        userns: UserNsStatus::Unavailable,
        seccomp_ok: false,
        seatbelt_usable: probe_seatbelt_usable(),
    };
    #[cfg(not(any(target_os = "linux", target_os = "macos")))]
    let facts = RawProbeFacts {
        os: ProbeOs::Other,
        landlock_abi: LandlockAbiVersion::Unsupported,
        userns: UserNsStatus::Unavailable,
        seccomp_ok: false,
        seatbelt_usable: false,
    };
    classify_probe_facts(&facts)
}

#[cfg(target_os = "macos")]
fn probe_seatbelt_usable() -> bool {
    use std::process::{Command, Stdio};
    Command::new("/usr/bin/sandbox-exec")
        .args(["-p", "(version 1)(allow default)", "/usr/bin/true"])
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .is_ok_and(|s| s.success())
}

#[cfg(target_os = "linux")]
fn linux_probe_facts() -> RawProbeFacts {
    let read_trim = |p: &str| std::fs::read_to_string(p).ok().map(|s| s.trim().to_owned());
    let apparmor =
        read_trim("/proc/sys/kernel/apparmor_restrict_unprivileged_userns").as_deref() == Some("1");
    let sysctl_off =
        read_trim("/proc/sys/kernel/unprivileged_userns_clone").as_deref() == Some("0");
    RawProbeFacts {
        os: ProbeOs::Linux,
        landlock_abi: probe_landlock_abi(),
        userns: classify_userns(probe_unshare_userns(), apparmor, sysctl_off),
        seccomp_ok: probe_seccomp_bpf(),
        seatbelt_usable: false,
    }
}

#[cfg(target_os = "linux")]
fn probe_landlock_abi() -> LandlockAbiVersion {
    const LANDLOCK_CREATE_RULESET_VERSION: u32 = 1;
    // SAFETY: Passing NULL attr with size 0 and VERSION flag queries the kernel Landlock ABI without mutating process state.
    let abi = unsafe {
        libc::syscall(
            libc::SYS_landlock_create_ruleset,
            std::ptr::null::<libc::c_void>(),
            0usize,
            LANDLOCK_CREATE_RULESET_VERSION,
        )
    };
    match abi {
        v if v >= 4 => LandlockAbiVersion::V4,
        3 => LandlockAbiVersion::V3,
        2 => LandlockAbiVersion::V2,
        1 => LandlockAbiVersion::V1,
        _ => LandlockAbiVersion::Unsupported,
    }
}

#[cfg(target_os = "linux")]
fn waitpid_retrying(pid: libc::pid_t) -> Option<libc::c_int> {
    let mut status: libc::c_int = 0;
    loop {
        // SAFETY: pid is a valid child created by fork and status points to valid stack storage.
        let rc = unsafe { libc::waitpid(pid, &mut status, 0) };
        if rc == pid {
            return Some(status);
        }
        if rc < 0 && std::io::Error::last_os_error().raw_os_error() == Some(libc::EINTR) {
            continue;
        }
        return None;
    }
}

#[cfg(target_os = "linux")]
fn probe_seccomp_bpf() -> bool {
    const SECCOMP_GET_ACTION_AVAIL: libc::c_uint = 2;
    const SECCOMP_RET_ERRNO: u32 = 0x0005_0000;
    // SAFETY: fork creates an isolated probe child that checks NO_NEW_PRIVS and seccomp action availability before _exit.
    let pid = unsafe { libc::fork() };
    if pid < 0 {
        return false;
    }
    if pid == 0 {
        // SAFETY: Called in the probe child immediately before _exit.
        let nnp = unsafe { libc::prctl(libc::PR_SET_NO_NEW_PRIVS, 1, 0, 0, 0) };
        let mut action = SECCOMP_RET_ERRNO;
        // SAFETY: SECCOMP_GET_ACTION_AVAIL is a read-only probe reading the stack-local u32 action.
        let rc = unsafe {
            libc::syscall(
                libc::SYS_seccomp,
                SECCOMP_GET_ACTION_AVAIL,
                0 as libc::c_uint,
                &mut action as *mut u32,
            )
        };
        unsafe { libc::_exit(if nnp == 0 && rc == 0 { 0 } else { 1 }) };
    }
    waitpid_retrying(pid)
        .is_some_and(|status| libc::WIFEXITED(status) && libc::WEXITSTATUS(status) == 0)
}

#[cfg(target_os = "linux")]
pub(super) fn write_proc_bytes(path: &[u8], data: &[u8]) -> Result<(), i32> {
    // SAFETY: path is a static NUL-terminated procfs path; fd is closed before returning.
    let fd = unsafe {
        libc::open(
            path.as_ptr().cast::<libc::c_char>(),
            libc::O_WRONLY | libc::O_CLOEXEC,
        )
    };
    if fd < 0 {
        return Err(std::io::Error::last_os_error()
            .raw_os_error()
            .unwrap_or(libc::EINVAL));
    }
    // SAFETY: fd is valid and data points to valid readable stack bytes.
    let written = unsafe { libc::write(fd, data.as_ptr().cast::<libc::c_void>(), data.len()) };
    let err = if written < 0 {
        Some(
            std::io::Error::last_os_error()
                .raw_os_error()
                .unwrap_or(libc::EINVAL),
        )
    } else if usize::try_from(written).ok() != Some(data.len()) {
        Some(libc::EIO)
    } else {
        None
    };
    // SAFETY: fd is a valid open file descriptor owned by this function.
    unsafe { libc::close(fd) };
    match err {
        Some(e) => Err(e),
        None => Ok(()),
    }
}

#[cfg(target_os = "linux")]
pub(super) fn format_id_map(id: u32, buf: &mut [u8; 32]) -> &[u8] {
    buf[0] = b'0';
    buf[1] = b' ';
    let mut digits = [0u8; 10];
    let mut dlen = 0usize;
    let mut n = id;
    if n == 0 {
        digits[0] = b'0';
        dlen = 1;
    } else {
        while n > 0 {
            digits[dlen] = b'0' + u8::try_from(n % 10).unwrap_or(0);
            dlen += 1;
            n /= 10;
        }
    }
    let mut pos = 2usize;
    for i in (0..dlen).rev() {
        buf[pos] = digits[i];
        pos += 1;
    }
    buf[pos] = b' ';
    buf[pos + 1] = b'1';
    buf[pos + 2] = b'\n';
    &buf[..pos + 3]
}

#[cfg(target_os = "linux")]
fn exit_code_for_errno(errno: i32) -> i32 {
    match errno {
        libc::EPERM | libc::EACCES => 1,
        _ => 2,
    }
}

#[cfg(target_os = "linux")]
fn probe_unshare_userns() -> UserNsProbeOutcome {
    // Capture uid/gid before fork to keep the child strictly async-signal-safe.
    // SAFETY: getuid and getgid are trivial read-only syscalls with no pointers.
    let uid = unsafe { libc::getuid() };
    let gid = unsafe { libc::getgid() };
    // SAFETY: fork creates an isolated probe child that tests unshare + uid/gid map writes before _exit.
    let pid = unsafe { libc::fork() };
    if pid < 0 {
        return UserNsProbeOutcome::Unsupported;
    }
    if pid == 0 {
        // SAFETY: Called in the single-threaded probe child immediately before _exit.
        let rc = unsafe {
            libc::unshare(
                libc::CLONE_NEWUSER | libc::CLONE_NEWNET | libc::CLONE_NEWNS | libc::CLONE_NEWPID,
            )
        };
        if rc != 0 {
            let errno = std::io::Error::last_os_error()
                .raw_os_error()
                .unwrap_or(libc::EINVAL);
            unsafe { libc::_exit(exit_code_for_errno(errno)) };
        }
        // Prove the new user namespace is actually usable (defeats Ubuntu 24.04 AppArmor
        // profiles where unshare succeeds but uid_map/gid_map/setgroups writes fail with EPERM).
        let mut buf = [0u8; 32];
        let code = if let Err(e) = write_proc_bytes(b"/proc/self/setgroups\0", b"deny") {
            exit_code_for_errno(e)
        } else if let Err(e) =
            write_proc_bytes(b"/proc/self/uid_map\0", format_id_map(uid, &mut buf))
        {
            exit_code_for_errno(e)
        } else if let Err(e) =
            write_proc_bytes(b"/proc/self/gid_map\0", format_id_map(gid, &mut buf))
        {
            exit_code_for_errno(e)
        } else {
            0
        };
        unsafe { libc::_exit(code) };
    }
    let Some(status) = waitpid_retrying(pid) else {
        return UserNsProbeOutcome::Unsupported;
    };
    if !libc::WIFEXITED(status) {
        return UserNsProbeOutcome::Unsupported;
    }
    match libc::WEXITSTATUS(status) {
        0 => UserNsProbeOutcome::Available,
        1 => UserNsProbeOutcome::Denied,
        _ => UserNsProbeOutcome::Unsupported,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn classify_probe_facts_matrix() {
        assert_eq!(
            classify_userns(UserNsProbeOutcome::Available, true, true),
            UserNsStatus::Available
        );
        assert_eq!(
            classify_userns(UserNsProbeOutcome::Denied, true, false),
            UserNsStatus::RestrictedByAppArmor
        );
        assert_eq!(
            classify_userns(UserNsProbeOutcome::Denied, false, true),
            UserNsStatus::RestrictedBySysctl
        );
        assert_eq!(
            classify_userns(UserNsProbeOutcome::Denied, false, false),
            UserNsStatus::Unavailable
        );
        assert_eq!(
            classify_userns(UserNsProbeOutcome::Unsupported, true, true),
            UserNsStatus::Unavailable
        );
        let apparmor = classify_probe_facts(&RawProbeFacts {
            os: ProbeOs::Linux,
            landlock_abi: LandlockAbiVersion::V2,
            userns: UserNsStatus::RestrictedByAppArmor,
            seccomp_ok: true,
            seatbelt_usable: false,
        });
        assert!(apparmor.hints.iter().any(|h| h.contains("AppArmor")));
        let seccomp_off = classify_probe_facts(&RawProbeFacts {
            os: ProbeOs::Linux,
            landlock_abi: LandlockAbiVersion::V4,
            userns: UserNsStatus::Available,
            seccomp_ok: false,
            seatbelt_usable: false,
        });
        assert_eq!(seccomp_off.seccomp, SeccompStatus::Unavailable);
        let mac = classify_probe_facts(&RawProbeFacts {
            os: ProbeOs::Macos,
            landlock_abi: LandlockAbiVersion::Unsupported,
            userns: UserNsStatus::Unavailable,
            seccomp_ok: false,
            seatbelt_usable: true,
        });
        assert_eq!(mac.seatbelt, SeatbeltStatus::Available);
        assert!(mac.hints.iter().any(|h| h.contains("deprecated")));
        let mac_no = classify_probe_facts(&RawProbeFacts {
            os: ProbeOs::Macos,
            landlock_abi: LandlockAbiVersion::Unsupported,
            userns: UserNsStatus::Unavailable,
            seccomp_ok: false,
            seatbelt_usable: false,
        });
        assert_eq!(mac_no.seatbelt, SeatbeltStatus::Unavailable);
        let _ = probe_host_sandbox();
    }
}
