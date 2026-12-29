//! Private user/net/mount namespace setup and bounded `.git`/secret over-mounts.

use crate::sandbox::policy::{SandboxGitEntryKind, SandboxPolicy};
use std::path::{Path, PathBuf};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum OvermountKind {
    Directory,
    File,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct OvermountEntry {
    pub path: PathBuf,
    pub kind: OvermountKind,
}

/// Pure classifier matching `.git` directory vs linked gitfile and secret file vs directory.
pub(super) fn classify_overmount_kind(
    path: &Path,
    worktree_root: &Path,
    git_entry: &SandboxGitEntryKind,
    is_dir_hint: Option<bool>,
) -> Option<OvermountKind> {
    if path == worktree_root.join(".git") {
        return match git_entry {
            SandboxGitEntryKind::Directory => Some(OvermountKind::Directory),
            SandboxGitEntryKind::LinkedGitFile { .. } => Some(OvermountKind::File),
            SandboxGitEntryKind::Absent => None,
        };
    }
    if let SandboxGitEntryKind::LinkedGitFile { gitdir } = git_entry {
        if path == gitdir {
            return Some(OvermountKind::Directory);
        }
    }
    is_dir_hint.map(|d| {
        if d {
            OvermountKind::Directory
        } else {
            OvermountKind::File
        }
    })
}

pub(super) fn build_overmount_plan(policy: &SandboxPolicy) -> Vec<OvermountEntry> {
    policy
        .exclusions
        .overmount_targets
        .iter()
        .filter_map(|p| {
            let is_dir = std::fs::symlink_metadata(p).ok().map(|m| m.is_dir());
            classify_overmount_kind(
                p,
                &policy.worktree_root,
                &policy.exclusions.git_entry,
                is_dir,
            )
            .map(|kind| OvermountEntry {
                path: p.clone(),
                kind,
            })
        })
        .collect()
}

#[cfg(target_os = "linux")]
pub(super) struct PreparedOvermount {
    target: std::ffi::CString,
    kind: OvermountKind,
}

#[cfg(target_os = "linux")]
pub(super) fn prepare_overmounts(
    plan: &[OvermountEntry],
) -> Result<Vec<PreparedOvermount>, acdd_core::errors::AcddError> {
    use acdd_core::errors::{AcddError, ErrorCode};
    use std::os::unix::ffi::OsStrExt;
    plan.iter()
        .map(|entry| {
            let target =
                std::ffi::CString::new(entry.path.as_os_str().as_bytes()).map_err(|_| {
                    AcddError::new(
                        ErrorCode::GuardIsolationUnavailable,
                        format!("NUL byte in overmount path '{}'", entry.path.display()),
                    )
                })?;
            Ok(PreparedOvermount {
                target,
                kind: entry.kind,
            })
        })
        .collect()
}

#[cfg(target_os = "linux")]
pub(super) fn prepare_id_maps() -> (Vec<u8>, Vec<u8>) {
    // SAFETY: getuid and getgid are read-only syscalls with no pointers.
    let (uid, gid) = unsafe { (libc::getuid(), libc::getgid()) };
    let (mut ubuf, mut gbuf) = ([0u8; 32], [0u8; 32]);
    let u = crate::sandbox::probe::format_id_map(uid, &mut ubuf);
    let g = crate::sandbox::probe::format_id_map(gid, &mut gbuf);
    (u.to_vec(), g.to_vec())
}

#[cfg(target_os = "linux")]
pub(super) const SANDBOX_CLONE_FLAGS: libc::c_int =
    libc::CLONE_NEWUSER | libc::CLONE_NEWNET | libc::CLONE_NEWNS | libc::CLONE_NEWPID;

#[cfg(target_os = "linux")]
pub(super) fn apply_namespaces(
    uid_map: &[u8],
    gid_map: &[u8],
    overmounts: &[PreparedOvermount],
) -> Result<(), (super::PreExecStage, i32)> {
    use crate::sandbox::probe::write_proc_bytes;
    let ns_err = |e| (super::PreExecStage::Namespaces, e);
    let last_errno = || {
        std::io::Error::last_os_error()
            .raw_os_error()
            .unwrap_or(libc::EINVAL)
    };
    // SAFETY: Called in the single-threaded --sandbox-child wrapper before spawning PID 1.
    if unsafe { libc::unshare(SANDBOX_CLONE_FLAGS) } != 0 {
        return Err(ns_err(last_errno()));
    }
    write_proc_bytes(b"/proc/self/setgroups\0", b"deny").map_err(ns_err)?;
    write_proc_bytes(b"/proc/self/uid_map\0", uid_map).map_err(ns_err)?;
    write_proc_bytes(b"/proc/self/gid_map\0", gid_map).map_err(ns_err)?;
    // SAFETY: Static NUL-terminated path; disables mount propagation back to host.
    if unsafe {
        libc::mount(
            std::ptr::null(),
            c"/".as_ptr(),
            std::ptr::null(),
            libc::MS_REC | libc::MS_PRIVATE,
            std::ptr::null(),
        )
    } != 0
    {
        return Err(ns_err(last_errno()));
    }
    for m in overmounts {
        let rc = match m.kind {
            // SAFETY: Pre-allocated CString target and static NUL-terminated tmpfs args.
            OvermountKind::Directory => unsafe {
                libc::mount(
                    c"tmpfs".as_ptr(),
                    m.target.as_ptr(),
                    c"tmpfs".as_ptr(),
                    libc::MS_RDONLY | libc::MS_NOSUID | libc::MS_NODEV | libc::MS_NOEXEC,
                    c"size=0,mode=0000".as_ptr().cast::<libc::c_void>(),
                )
            },
            // SAFETY: Pre-allocated CString target bind-mounted over /dev/null.
            OvermountKind::File => unsafe {
                libc::mount(
                    c"/dev/null".as_ptr(),
                    m.target.as_ptr(),
                    std::ptr::null(),
                    libc::MS_BIND,
                    std::ptr::null(),
                )
            },
        };
        if rc != 0 {
            return Err(ns_err(last_errno()));
        }
    }
    Ok(())
}
