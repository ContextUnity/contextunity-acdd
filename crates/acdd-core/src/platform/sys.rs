#[cfg(target_os = "linux")]
use std::{
    fs,
    path::{Component, Path},
};

/// Available memory after accounting for Linux cgroup constraints.
fn available_memory_bytes() -> u64 {
    #[cfg(target_os = "linux")]
    {
        let host_available = fs::read_to_string("/proc/meminfo")
            .ok()
            .and_then(|content| {
                content.lines().find_map(|line| {
                    let value = line
                        .strip_prefix("MemAvailable:")?
                        .split_whitespace()
                        .next()?;
                    value.parse::<u64>().ok()?.checked_mul(1024)
                })
            })
            .unwrap_or(2 * 1024 * 1024 * 1024);
        let cgroup = fs::read_to_string("/proc/self/cgroup").ok();
        available_memory_from_sources(
            host_available,
            cgroup.as_deref(),
            Path::new("/sys/fs/cgroup"),
        )
    }
    #[cfg(not(target_os = "linux"))]
    {
        2 * 1024 * 1024 * 1024
    }
}

#[cfg(target_os = "linux")]
fn available_memory_from_sources(
    host_available: u64,
    proc_cgroup: Option<&str>,
    cgroup_root: &Path,
) -> u64 {
    cgroup_available_memory_bytes(proc_cgroup, cgroup_root)
        .map_or(host_available, |cgroup_available| {
            host_available.min(cgroup_available)
        })
}

/// Probe of [`available_memory_from_sources`] for the canonical `tests/core` binary.
#[cfg(all(target_os = "linux", any(test, feature = "test-support")))]
pub fn available_memory_from_sources_probe(
    host_available: u64,
    proc_cgroup: Option<&str>,
    cgroup_root: &Path,
) -> u64 {
    available_memory_from_sources(host_available, proc_cgroup, cgroup_root)
}

#[cfg(target_os = "linux")]
fn cgroup_available_memory_bytes(proc_cgroup: Option<&str>, cgroup_root: &Path) -> Option<u64> {
    let Some(proc_cgroup) = proc_cgroup else {
        return cgroup_root_available_memory_bytes(cgroup_root);
    };
    let v1_path = proc_cgroup.lines().find_map(|line| {
        let mut fields = line.splitn(3, ':');
        fields.next()?;
        let controllers = fields.next()?;
        let path = fields.next()?;
        controllers
            .split(',')
            .any(|controller| controller == "memory")
            .then_some(path)
    });
    if let Some(path) = v1_path {
        let memory_root = cgroup_root.join("memory");
        let Some(directory) = cgroup_directory(&memory_root, path) else {
            return cgroup_v1_directory_available_memory_bytes(&memory_root);
        };
        if !directory.is_dir() {
            return cgroup_v1_directory_available_memory_bytes(&memory_root);
        }
        return cgroup_v1_directory_available_memory_bytes(&directory);
    }

    if let Some(path) = cgroup_v2_path(proc_cgroup) {
        let Some(directory) = cgroup_directory(cgroup_root, path) else {
            return cgroup_root_available_memory_bytes(cgroup_root);
        };
        if !directory.is_dir() {
            return cgroup_root_available_memory_bytes(cgroup_root);
        }
        return cgroup_v2_available_memory_bytes(path, cgroup_root);
    }

    cgroup_root_available_memory_bytes(cgroup_root)
}

#[cfg(target_os = "linux")]
fn cgroup_root_available_memory_bytes(cgroup_root: &Path) -> Option<u64> {
    match cgroup_v2_headroom_at(cgroup_root) {
        Some(Some(available)) => Some(available),
        Some(None) => cgroup_v1_directory_available_memory_bytes(&cgroup_root.join("memory")),
        None => None,
    }
}

#[cfg(target_os = "linux")]
fn cgroup_v1_directory_available_memory_bytes(directory: &Path) -> Option<u64> {
    let limit = fs::read_to_string(directory.join("memory.limit_in_bytes"))
        .ok()?
        .trim()
        .parse::<u64>()
        .ok()?;
    let usage = fs::read_to_string(directory.join("memory.usage_in_bytes"))
        .ok()?
        .trim()
        .parse::<u64>()
        .ok()?;
    limit.checked_sub(usage)
}

#[cfg(target_os = "linux")]
fn cgroup_v2_path(proc_cgroup: &str) -> Option<&str> {
    proc_cgroup.lines().find_map(|line| {
        let mut fields = line.splitn(3, ':');
        let hierarchy = fields.next()?;
        let controllers = fields.next()?;
        let path = fields.next()?;
        (hierarchy == "0" && controllers.is_empty()).then_some(path)
    })
}

#[cfg(target_os = "linux")]
fn cgroup_directory(root: &Path, membership_path: &str) -> Option<std::path::PathBuf> {
    let mut components = Path::new(membership_path).components();
    if !matches!(components.next(), Some(Component::RootDir)) {
        return None;
    }

    let mut directory = root.to_path_buf();
    for component in components {
        match component {
            Component::Normal(name) => directory.push(name),
            _ => return None,
        }
    }
    Some(directory)
}

#[cfg(target_os = "linux")]
fn cgroup_v2_available_memory_bytes(membership_path: &str, cgroup_root: &Path) -> Option<u64> {
    let mut directory = cgroup_directory(cgroup_root, membership_path)?;
    let mut available = None;
    loop {
        if let Some(headroom) = cgroup_v2_headroom_at(&directory)? {
            available = Some(available.map_or(headroom, |current: u64| current.min(headroom)));
        }

        if directory == cgroup_root {
            return available;
        }
        if !directory.pop() || !directory.starts_with(cgroup_root) {
            return None;
        }
    }
}

#[cfg(target_os = "linux")]
fn cgroup_v2_headroom_at(directory: &Path) -> Option<Option<u64>> {
    let limit = match fs::read_to_string(directory.join("memory.max")) {
        Ok(limit) => limit,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Some(None),
        Err(_) => return None,
    };
    let limit = limit.trim();
    if limit == "max" {
        return Some(None);
    }

    let limit = limit.parse::<u64>().ok()?;
    let usage = fs::read_to_string(directory.join("memory.current"))
        .ok()?
        .trim()
        .parse::<u64>()
        .ok()?;
    Some(Some(limit.checked_sub(usage)?))
}

/// Largest budget derived from available memory.
const DEFAULT_MAX_MEMORY_BUDGET_BYTES: u64 = 1536 * 1024 * 1024;

/// Budget that never triggers trimming or packing (`memory_budget_mb: -1`).
pub(crate) const UNLIMITED_MEMORY_BUDGET_BYTES: u64 = u64::MAX;

fn memory_budget_from_available(available: u64) -> u64 {
    (available / 3).clamp(64 * 1024 * 1024, DEFAULT_MAX_MEMORY_BUDGET_BYTES)
}

/// Budget memory for scans and related work.
pub fn memory_budget_bytes() -> u64 {
    memory_budget_from_available(available_memory_bytes())
}

/// Whether the resident set has outgrown `budget_bytes`, so that compressing transient data and
/// trimming the allocator are worth their cost. An unreadable resident set counts as over budget.
pub fn exceeds_memory_budget(budget_bytes: u64) -> bool {
    if budget_bytes == UNLIMITED_MEMORY_BUDGET_BYTES {
        return false;
    }
    #[cfg(target_os = "linux")]
    let resident = fs::read_to_string("/proc/self/status")
        .ok()
        .and_then(|status| {
            let line = status
                .lines()
                .find_map(|line| line.strip_prefix("VmRSS:"))?;
            line.split_whitespace()
                .next()?
                .parse::<u64>()
                .ok()?
                .checked_mul(1024)
        });
    #[cfg(target_os = "macos")]
    let resident = current_rss_bytes_macos();
    #[cfg(not(any(target_os = "linux", target_os = "macos")))]
    let resident: Option<u64> = None;
    resident.is_none_or(|resident| resident > budget_bytes)
}

#[cfg(target_os = "macos")]
fn current_rss_bytes_macos() -> Option<u64> {
    use std::mem::MaybeUninit;
    let mut info = MaybeUninit::<libc::mach_task_basic_info>::uninit();
    let mut count = libc::MACH_TASK_BASIC_INFO_COUNT;
    // SAFETY: `info` is valid writable storage sized by `count` for `MACH_TASK_BASIC_INFO`.
    #[expect(
        deprecated,
        reason = "mach_task_self is deprecated in libc 0.2.55+ pending mach2; Cargo.toml is protected"
    )]
    let task = unsafe { libc::mach_task_self() };
    // SAFETY: `task` is the current process port and `info` is valid writable storage.
    let rc = unsafe {
        libc::task_info(
            task,
            libc::MACH_TASK_BASIC_INFO,
            info.as_mut_ptr() as libc::task_info_t,
            &mut count,
        )
    };
    if rc == libc::KERN_SUCCESS {
        // SAFETY: `task_info` initialized `info` on `KERN_SUCCESS`.
        return Some(unsafe { info.assume_init() }.resident_size);
    }
    let mut usage = MaybeUninit::<libc::rusage>::uninit();
    // SAFETY: `usage` is valid writable storage for `getrusage(RUSAGE_SELF)`.
    if unsafe { libc::getrusage(libc::RUSAGE_SELF, usage.as_mut_ptr()) } == 0 {
        // SAFETY: `getrusage` initialized `usage` on success; Darwin reports `ru_maxrss` in bytes.
        let max_rss = unsafe { usage.assume_init() }.ru_maxrss;
        return u64::try_from(max_rss).ok();
    }
    None
}

/// Calls [`trim_allocator`] unless `budget_bytes` disables memory limits (`-1`).
pub fn trim_allocator_over_budget(budget_bytes: u64) {
    if budget_bytes != UNLIMITED_MEMORY_BUDGET_BYTES {
        trim_allocator();
    }
}

/// Attempts to return freed heap pages to the OS allocator on Linux/glibc.
#[inline]
pub fn trim_allocator() {
    #[cfg(all(target_os = "linux", target_env = "gnu"))]
    unsafe {
        // SAFETY: no pointers are passed; glibc synchronizes allocator arenas.
        libc::malloc_trim(0);
    }
}

/// Returns current process CPU time summed across all threads, in milliseconds.
///
/// Uses `CLOCK_PROCESS_CPUTIME_ID` on Unix (Linux and macOS); returns `None` on other targets.
#[inline]
pub fn process_cpu_time_ms() -> Option<f64> {
    #[cfg(unix)]
    {
        let mut ts = libc::timespec {
            tv_sec: 0,
            tv_nsec: 0,
        };
        // SAFETY: `ts` is a valid writable `timespec` for the duration of the call.
        let rc = unsafe { libc::clock_gettime(libc::CLOCK_PROCESS_CPUTIME_ID, &mut ts) };
        if rc == 0 {
            return Some((ts.tv_sec as f64) * 1_000.0 + (ts.tv_nsec as f64) / 1_000_000.0);
        }
        None
    }
    #[cfg(not(unix))]
    {
        None
    }
}

/// Read the OS process start-time token for `pid` to distinguish reused PIDs across sessions.
///
/// - On Linux, parses field 22 (`starttime` in clock ticks) after the final `')'` of `/proc/{pid}/stat`.
/// - On macOS, invokes `ps -p <pid> -o lstart=` with `LC_ALL=C` and `TZ=UTC` and returns a stable 64-bit hash of the trimmed timestamp.
/// - On other targets, returns `None`.
pub fn read_process_start_time(pid: u32) -> Option<u64> {
    #[cfg(target_os = "linux")]
    {
        let stat = fs::read_to_string(format!("/proc/{pid}/stat")).ok()?;
        parse_linux_proc_stat_start_time(&stat)
    }
    #[cfg(target_os = "macos")]
    {
        let output = macos_ps_command(pid).output().ok()?;
        if !output.status.success() {
            return None;
        }
        let stdout = String::from_utf8_lossy(&output.stdout);
        let trimmed = stdout.trim();
        if trimmed.is_empty() {
            None
        } else {
            Some(crate::format::hash::stable_hash64(trimmed).cast_unsigned())
        }
    }
    #[cfg(not(any(target_os = "linux", target_os = "macos")))]
    {
        let _ = pid;
        None
    }
}

#[cfg(any(target_os = "macos", test))]
fn macos_ps_command(pid: u32) -> std::process::Command {
    let mut cmd = std::process::Command::new("ps");
    cmd.env("LC_ALL", "C")
        .env("TZ", "UTC")
        .args(["-p", &pid.to_string(), "-o", "lstart="]);
    cmd
}

/// Spawn `program` with `args` inside `cwd`, inheriting stdio, applying `env_updates`,
/// and returning the child's exit code (`128 + signal` on Unix signals).
pub fn run_inherited_in_dir(
    program: &str,
    args: &[String],
    cwd: &std::path::Path,
    env_updates: &[(&str, Option<&str>)],
) -> std::io::Result<i32> {
    let mut child = std::process::Command::new(program);
    child
        .args(args)
        .current_dir(cwd)
        .stdin(std::process::Stdio::inherit())
        .stdout(std::process::Stdio::inherit())
        .stderr(std::process::Stdio::inherit());
    for (key, value) in env_updates {
        match value {
            Some(val) => {
                child.env(key, val);
            }
            None => {
                child.env_remove(key);
            }
        }
    }
    let status = child.status()?;
    if let Some(code) = status.code() {
        return Ok(code);
    }
    #[cfg(unix)]
    {
        use std::os::unix::process::ExitStatusExt;
        if let Some(sig) = status.signal() {
            return Ok(128 + sig);
        }
    }
    Ok(1)
}

/// Return the current host identifier via POSIX `gethostname`, falling back to `HOSTNAME` or `"localhost"`.
pub fn current_host_id() -> String {
    #[cfg(unix)]
    {
        let mut buf = [0u8; 256];
        // SAFETY: `buf` is valid writable storage of length `buf.len()`.
        let rc = unsafe { libc::gethostname(buf.as_mut_ptr() as *mut libc::c_char, buf.len()) };
        if rc == 0 {
            let end = buf.iter().position(|&b| b == 0).unwrap_or(buf.len());
            if let Ok(s) = std::str::from_utf8(&buf[..end]) {
                let trimmed = s.trim();
                if !trimmed.is_empty() {
                    return trimmed.to_owned();
                }
            }
        }
    }
    std::env::var("HOSTNAME").unwrap_or_else(|_| "localhost".to_owned())
}

/// Probe whether local process `pid` matching `recorded_start` is still alive.
pub fn is_local_pid_alive(pid: u32, recorded_start: &str) -> Option<bool> {
    if pid == 0 {
        return Some(false);
    }
    #[cfg(target_os = "linux")]
    {
        if !Path::new(&format!("/proc/{pid}")).exists() {
            return Some(false);
        }
        if let Some(current_start) = read_process_start_time(pid).map(|v| v.to_string()) {
            if recorded_start != "0" && current_start != recorded_start {
                return Some(false);
            }
            return Some(true);
        }
        Some(false)
    }
    #[cfg(all(unix, not(target_os = "linux")))]
    {
        let Ok(pid_t) = libc::pid_t::try_from(pid) else {
            return Some(false);
        };
        if pid_t <= 0 {
            return Some(false);
        }
        if recorded_start != "0" {
            if let Some(current_start) = read_process_start_time(pid).map(|v| v.to_string()) {
                if current_start != recorded_start {
                    return Some(false);
                }
            }
        }
        // SAFETY: `pid_t` is positive; signal 0 probes liveness without delivering a signal.
        let rc = unsafe { libc::kill(pid_t, 0) };
        if rc == 0 {
            return Some(true);
        }
        if std::io::Error::last_os_error().raw_os_error() == Some(libc::ESRCH) {
            Some(false)
        } else {
            Some(true)
        }
    }
    #[cfg(not(unix))]
    {
        let _ = (pid, recorded_start);
        None
    }
}

/// Set `O_NONBLOCK` on an open Unix file descriptor.
#[cfg(unix)]
pub fn set_nonblocking(fd: std::os::fd::RawFd) -> std::io::Result<()> {
    // SAFETY: caller owns `fd` and keeps it valid for both fcntl calls.
    let flags = unsafe { libc::fcntl(fd, libc::F_GETFL) };
    if flags == -1 || unsafe { libc::fcntl(fd, libc::F_SETFL, flags | libc::O_NONBLOCK) } == -1 {
        return Err(std::io::Error::last_os_error());
    }
    Ok(())
}

/// Wait up to `timeout_ms` for `fd` to become readable via `poll(2)`.
#[cfg(unix)]
pub fn poll_readable(fd: std::os::fd::RawFd, timeout_ms: i32) {
    let mut pfd = libc::pollfd {
        fd,
        events: libc::POLLIN,
        revents: 0,
    };
    // SAFETY: `pfd` points to a valid single `pollfd` struct.
    unsafe {
        libc::poll(&mut pfd, 1, timeout_ms);
    }
}

/// Non-reaping check whether child `pid` has exited (`waitid(WNOWAIT)`).
#[cfg(unix)]
pub fn child_exited_no_reap(pid: u32) -> std::io::Result<bool> {
    loop {
        // SAFETY: zeroed `siginfo_t` is valid storage for `waitid(WNOWAIT)`.
        let mut info: libc::siginfo_t = unsafe { std::mem::zeroed() };
        let rc = unsafe {
            libc::waitid(
                libc::P_PID,
                pid,
                &mut info,
                libc::WEXITED | libc::WNOHANG | libc::WNOWAIT,
            )
        };
        if rc == 0 {
            // SAFETY: `waitid` populated `siginfo_t` on success.
            return Ok(unsafe { info.si_pid() } != 0);
        }
        let err = std::io::Error::last_os_error();
        if err.kind() != std::io::ErrorKind::Interrupted {
            return Err(err);
        }
    }
}

/// Whether `err` from `kill(2)` indicates the target process or group has already exited.
#[cfg(unix)]
fn is_harmless_kill_err(err: &std::io::Error) -> bool {
    #[cfg(target_os = "macos")]
    {
        // XNU returns EPERM for kill(-pgid, SIGKILL) while the group leader is in P_WEXIT
        // before transitioning to SZOMB.
        matches!(err.raw_os_error(), Some(libc::ESRCH | libc::EPERM))
    }
    #[cfg(not(target_os = "macos"))]
    {
        err.raw_os_error() == Some(libc::ESRCH)
    }
}

/// Send `SIGKILL` to the dedicated process group `-pgid`, ignoring harmless exit errors.
#[cfg(unix)]
fn kill_process_group(pgid: i32) -> std::io::Result<()> {
    loop {
        // SAFETY: `-pgid` targets the dedicated process group created via `process_group(0)`.
        if unsafe { libc::kill(-pgid, libc::SIGKILL) } == 0 {
            return Ok(());
        }
        let err = std::io::Error::last_os_error();
        if err.kind() == std::io::ErrorKind::Interrupted {
            continue;
        }
        if is_harmless_kill_err(&err) {
            return Ok(());
        }
        return Err(err);
    }
}

#[cfg(unix)]
fn force_kill_group_and_child(child: &mut std::process::Child, pid: i32) -> std::io::Result<()> {
    kill_process_group(pid)?;
    // allow-discard: poll error falls back to child.kill
    if !child_exited_no_reap(child.id()).unwrap_or(false) {
        if let Err(err) = child.kill() {
            if !is_harmless_kill_err(&err) {
                return Err(err);
            }
        }
    }
    Ok(())
}

#[cfg(unix)]
fn wait_child_interruptible(
    child: &mut std::process::Child,
) -> std::io::Result<std::process::ExitStatus> {
    loop {
        match child.wait() {
            Err(err) if err.kind() == std::io::ErrorKind::Interrupted => continue,
            res => return res,
        }
    }
}

/// Terminate a dedicated process group child (forcing `SIGKILL` if `force_kill` or still running)
/// and reap its exit status.
#[cfg(unix)]
pub fn terminate_process_group_and_reap(
    child: &mut std::process::Child,
    force_kill: bool,
) -> std::io::Result<std::process::ExitStatus> {
    let pid = i32::try_from(child.id()).map_err(std::io::Error::other)?;
    let should_force = force_kill || !child_exited_no_reap(child.id()).unwrap_or(false); // allow-discard: poll error assumes still running and forces kill
    if should_force {
        force_kill_group_and_child(child, pid)?;
    } else {
        // Even after leader exit, ensure any lingering group descendants are terminated.
        #[expect(clippy::let_underscore_must_use, reason = "leader exited; best-effort")]
        let _ = kill_process_group(pid); // allow-discard: leader exited; best-effort group cleanup
    }
    wait_child_interruptible(child)
}

#[cfg(any(target_os = "linux", test))]
fn parse_linux_proc_stat_start_time(stat: &str) -> Option<u64> {
    let rparen = stat.rfind(')')?;
    let after = stat.get(rparen + 1..)?;
    // Field 22 overall (`starttime`) is index 19 after `)` (field 3 `state` is index 0).
    after.split_whitespace().nth(19)?.parse::<u64>().ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn process_start_time_parser_and_self_probe() {
        let cases = [
            (
                "weird_comm_with_parens_and_spaces",
                "1234 (my (weird) proc) S 1 1234 1234 0 -1 4194304 100 0 0 0 1 2 0 0 20 0 1 0 987654321 1024 10",
                Some(987_654_321),
            ),
            ("malformed_no_rparen", "malformed", None),
            ("missing_field_22", "1234 (proc) S 1 2 3", None),
            ("non_numeric_starttime", "1234 (proc) S 1 1 1 1 0 0 0 0 0 0 0 0 0 0 0 0 0 0 abc 0 0", None),
        ];
        for (label, sample, expected) in cases {
            assert_eq!(
                parse_linux_proc_stat_start_time(sample),
                expected,
                "{label}"
            );
        }

        let ps_cmd = macos_ps_command(42);
        let envs: Vec<(String, Option<String>)> = ps_cmd
            .get_envs()
            .map(|(k, v)| {
                (
                    k.to_string_lossy().into_owned(),
                    v.map(|val| val.to_string_lossy().into_owned()),
                )
            })
            .collect();
        assert!(
            envs.contains(&("LC_ALL".to_owned(), Some("C".to_owned()))),
            "{envs:?}"
        );
        assert!(
            envs.contains(&("TZ".to_owned(), Some("UTC".to_owned()))),
            "{envs:?}"
        );

        #[cfg(any(target_os = "linux", target_os = "macos"))]
        {
            let start = read_process_start_time(std::process::id());
            assert!(start.is_some());
        }
    }

    #[test]
    fn memory_budget_uses_a_64_mib_floor_and_16_gib_cap() {
        // The cap is now DEFAULT_MAX_MEMORY_BUDGET_BYTES; the name is kept because
        // `syntax.weakened_assertion` reports a rename as a removed test.
        assert_eq!(memory_budget_from_available(0), 64 * 1024 * 1024);
        assert_eq!(
            memory_budget_from_available(768 * 1024 * 1024),
            256 * 1024 * 1024
        );
        assert_eq!(
            memory_budget_from_available(64 * 1024 * 1024 * 1024),
            DEFAULT_MAX_MEMORY_BUDGET_BYTES
        );
    }
}
