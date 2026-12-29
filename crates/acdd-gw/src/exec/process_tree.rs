//! Process-tree discovery and termination for timed-out, cancelled, or completed sandboxed
//! commands.
//!
//! Targets the wrapper's shared process group (`killpg`) and discovers descendant PIDs via
//! `/bin/ps`, propagating enumeration failures instead of reporting a silent success.

use std::collections::{BTreeMap, VecDeque};
use std::time::{Duration, Instant};

fn descendants_from_edges(root_pid: u32, edges: &[(u32, u32)]) -> Vec<u32> {
    let mut children: BTreeMap<u32, Vec<u32>> = BTreeMap::new();
    for &(pid, ppid) in edges {
        children.entry(ppid).or_default().push(pid);
    }
    let mut visited = Vec::new();
    let mut queue = VecDeque::from([root_pid]);
    while let Some(cur) = queue.pop_front() {
        if let Some(kids) = children.get(&cur) {
            for &kid in kids {
                if kid != root_pid && !visited.contains(&kid) {
                    visited.push(kid);
                    queue.push_back(kid);
                }
            }
        }
    }
    // Reverse BFS so leaves are signaled before intermediate parents.
    visited.reverse();
    visited
}

#[cfg(unix)]
fn read_process_edges() -> Result<(u32, Vec<(u32, u32)>), String> {
    let child = std::process::Command::new("/bin/ps")
        .args(["-axo", "pid=,ppid="])
        .stdout(std::process::Stdio::piped())
        .spawn()
        .map_err(|e| format!("spawn /bin/ps failed: {e}"))?;
    let ps_pid = child.id();
    let out = child
        .wait_with_output()
        .map_err(|e| format!("wait /bin/ps failed: {e}"))?;
    if !out.status.success() {
        return Err(format!("/bin/ps exited with status {}", out.status));
    }
    let edges = String::from_utf8_lossy(&out.stdout)
        .lines()
        .filter_map(|line| {
            let mut it = line.split_whitespace();
            let pid = it.next()?.parse::<u32>().ok()?;
            let ppid = it.next()?.parse::<u32>().ok()?;
            (pid != ps_pid).then_some((pid, ppid))
        })
        .collect();
    Ok((ps_pid, edges))
}

#[cfg(unix)]
fn send_signal(pid: i32, sig: i32) {
    // SAFETY: `libc::kill` takes plain integer pid and signal number arguments.
    unsafe {
        let _ = libc::kill(pid, sig);
    }
}

#[cfg(unix)]
fn pid_alive(pid: u32) -> bool {
    let Ok(raw) = i32::try_from(pid) else {
        return false;
    };
    // SAFETY: signal 0 checks process existence without delivering a signal.
    unsafe { libc::kill(raw, 0) == 0 }
}

#[cfg(unix)]
fn pgid_alive(pgid: Option<u32>) -> bool {
    let Some(g) = pgid.and_then(|g| i32::try_from(g).ok()) else {
        return false;
    };
    // SAFETY: signal 0 checks process-group existence without delivering a signal.
    unsafe { libc::kill(-g, 0) == 0 }
}

#[cfg(unix)]
fn reap_zombies_nonblocking() -> bool {
    let mut reaped = false;
    let mut status: libc::c_int = 0;
    loop {
        // SAFETY: `waitpid(-1, &mut status, WNOHANG)` only reaps already-exited children.
        let pid = unsafe { libc::waitpid(-1, &mut status, libc::WNOHANG) };
        if pid > 0 {
            reaped = true;
        } else {
            break;
        }
    }
    reaped
}

/// Enable `PR_SET_CHILD_SUBREAPER` on Linux so orphaned grandchildren reparent to this process.
#[cfg(target_os = "linux")]
pub(crate) fn enable_subreaper() {
    // SAFETY: PR_SET_CHILD_SUBREAPER takes scalar arguments and has no memory side effects.
    unsafe {
        let _ = libc::prctl(libc::PR_SET_CHILD_SUBREAPER, 1, 0, 0, 0);
    }
}

/// Ignore `SIGTERM` in the `--sandbox-child` wrapper so `SIGKILL` escalation can kill trap-TERM children.
#[cfg(unix)]
pub(crate) fn ignore_sigterm() {
    // SAFETY: `signal(SIGTERM, SIG_IGN)` only updates signal disposition for this process.
    unsafe {
        let _ = libc::signal(libc::SIGTERM, libc::SIG_IGN);
    }
}

/// Terminate `owner_pid`'s descendants (and optional `pgid`), optionally reaping zombies.
#[cfg(unix)]
pub(crate) fn kill_process_tree(
    owner_pid: u32,
    pgid: Option<u32>,
    grace: Duration,
    reap_zombies: bool,
) -> Result<(), String> {
    kill_targets(owner_pid, pgid, grace, reap_zombies)
}

#[cfg(unix)]
fn signal_all(targets: &[u32], pgid: Option<u32>, sig: i32) {
    for &pid in targets {
        if let Ok(p) = i32::try_from(pid) {
            send_signal(p, sig);
        }
    }
    if let Some(g) = pgid.and_then(|g| i32::try_from(g).ok()) {
        send_signal(-g, sig);
    }
}

#[cfg(unix)]
fn refresh_descendants(owner_pid: u32, targets: &mut Vec<u32>, enum_err: &mut Option<String>) {
    match read_process_edges() {
        Ok((_ps_pid, edges)) => {
            for pid in descendants_from_edges(owner_pid, &edges) {
                if !targets.contains(&pid) {
                    targets.push(pid);
                }
            }
        }
        Err(e) => {
            let _ = enum_err.get_or_insert(e);
        }
    }
}

#[cfg(unix)]
fn any_target_alive(targets: &[u32], pgid: Option<u32>) -> bool {
    targets.iter().any(|&p| pid_alive(p)) || pgid_alive(pgid)
}

#[cfg(unix)]
fn kill_targets(
    owner_pid: u32,
    pgid: Option<u32>,
    grace: Duration,
    reap_zombies: bool,
) -> Result<(), String> {
    let mut enum_err = None;
    let mut targets = Vec::new();
    refresh_descendants(owner_pid, &mut targets, &mut enum_err);
    if owner_pid != std::process::id() {
        targets.push(owner_pid);
    }
    if targets.is_empty() && pgid.is_none() {
        if reap_zombies {
            reap_zombies_nonblocking();
        }
        return enum_err.map_or(Ok(()), Err);
    }
    signal_all(&targets, pgid, libc::SIGTERM);
    let deadline = Instant::now() + grace;
    while Instant::now() < deadline && any_target_alive(&targets, pgid) {
        if reap_zombies {
            reap_zombies_nonblocking();
        }
        std::thread::sleep(Duration::from_millis(10));
    }
    // Freeze, re-scan, then SIGKILL so fork-loops cannot outrun discovery.
    refresh_descendants(owner_pid, &mut targets, &mut enum_err);
    signal_all(&targets, pgid, libc::SIGSTOP);
    refresh_descendants(owner_pid, &mut targets, &mut enum_err);
    signal_all(&targets, pgid, libc::SIGKILL);
    if reap_zombies {
        for _ in 0..20 {
            let reaped = reap_zombies_nonblocking();
            if !reaped && !any_target_alive(&targets, pgid) {
                break;
            }
            std::thread::sleep(Duration::from_millis(15));
        }
        let before_rescan = targets.len();
        refresh_descendants(owner_pid, &mut targets, &mut enum_err);
        if targets.len() > before_rescan {
            signal_all(&targets, pgid, libc::SIGKILL);
            return Err("process-tree descendants forked during SIGKILL escalation".to_owned());
        }
        if any_target_alive(&targets, pgid) {
            return Err("process-tree targets survived SIGKILL escalation".to_owned());
        }
    }
    enum_err.map_or(Ok(()), Err)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn descendants_and_edge_ordering() {
        let edges = vec![(10, 1), (20, 10), (30, 10), (40, 20), (50, 99)];
        assert_eq!(descendants_from_edges(10, &edges), vec![40, 30, 20]);
    }
}
