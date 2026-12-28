use anyhow::{bail, Result};
use serde_json::Value;

#[cfg(any(target_os = "linux", target_os = "macos"))]
/// Sends SIGHUP to matching servers and returns their process IDs.
pub(crate) fn run() -> Result<Value> {
    let executable = std::env::current_exe()?;
    // SAFETY: geteuid has no pointer arguments or caller preconditions.
    let uid = unsafe { libc::geteuid() };
    let mut signaled = Vec::new();
    for pid in matching_servers(&executable, uid)? {
        // SAFETY: discovery admitted this PID through executable, user and CLI checks.
        if unsafe { libc::kill(pid, libc::SIGHUP) } == 0 {
            signaled.push(pid);
        } else {
            let error = std::io::Error::last_os_error();
            if error.raw_os_error() != Some(libc::ESRCH) {
                return Err(error.into());
            }
        }
    }
    if signaled.is_empty() {
        bail!("no running acdd MCP server found for this executable and user");
    }
    Ok(serde_json::json!({"signaled_pids": signaled}))
}

#[cfg(any(target_os = "linux", target_os = "macos"))]
fn server_invocation(argv: Vec<std::ffi::OsString>) -> bool {
    use clap::Parser;
    !argv.is_empty()
        && super::commands::Cli::try_parse_from(argv)
            .is_ok_and(|cli| matches!(cli.command, None | Some(super::commands::Command::Serve)))
}

#[cfg(target_os = "linux")]
fn matching_servers(executable: &std::path::Path, uid: libc::uid_t) -> Result<Vec<i32>> {
    use std::os::unix::fs::MetadataExt;

    let current_meta = std::fs::metadata("/proc/self/exe")?;
    let current_image = (current_meta.dev(), current_meta.ino());
    let mut matches = Vec::new();
    for entry in std::fs::read_dir("/proc")? {
        let entry = entry?;
        if let Some(pid) = linux_matching_server_pid(&entry, executable, uid, current_image) {
            matches.push(pid);
        }
    }
    Ok(matches)
}

#[cfg(target_os = "linux")]
fn linux_matching_server_pid(
    entry: &std::fs::DirEntry,
    executable: &std::path::Path,
    uid: libc::uid_t,
    current_image: (u64, u64),
) -> Option<i32> {
    use std::os::unix::{
        ffi::{OsStrExt, OsStringExt},
        fs::MetadataExt,
    };

    let identity = |metadata: &std::fs::Metadata| (metadata.dev(), metadata.ino());
    let pid = entry.file_name().to_str()?.parse::<i32>().ok()?;
    if i32::try_from(std::process::id()) == Ok(pid) {
        return None;
    }
    let proc = entry.path();
    if std::fs::metadata(&proc).ok()?.uid() != uid {
        return None;
    }
    let executable_link = proc.join("exe");
    let target = std::fs::read_link(&executable_link).ok()?;
    let direct_path = target.as_os_str().as_bytes() == executable.as_os_str().as_bytes();
    if !direct_path
        && target.as_os_str().as_bytes().strip_suffix(b" (deleted)")
            != Some(executable.as_os_str().as_bytes())
    {
        return None;
    }
    let image = std::fs::metadata(&executable_link).ok()?;
    let image_identity = identity(&image);
    if direct_path {
        if image_identity != current_image {
            return None;
        }
    } else {
        if image.dev() != current_image.0 {
            return None;
        }
        // d_path's deletion marker is ambiguous with literal filenames.
        // A live literal path identifying this image cannot establish a
        // deleted installed dentry. Other retained hardlinks are harmless.
        match std::fs::metadata(&target) {
            Ok(literal) if identity(&literal) != image_identity => {}
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
            _ => return None,
        }
    }
    let cmdline = std::fs::read(proc.join("cmdline")).ok()?;
    let cmdline = cmdline.strip_suffix(b"\0")?;
    if !server_invocation(
        cmdline
            .split(|byte| *byte == 0)
            .map(|arg| std::ffi::OsString::from_vec(arg.to_vec()))
            .collect(),
    ) {
        return None;
    }
    if std::fs::read_link(&executable_link).ok().as_ref() != Some(&target)
        || std::fs::metadata(&executable_link)
            .ok()
            .as_ref()
            .map(identity)
            != Some(image_identity)
    {
        return None;
    }
    Some(pid)
}

#[cfg(target_os = "macos")]
fn darwin_list_all_pids() -> Result<Vec<i32>> {
    use std::{mem::size_of, ptr};
    // libproc counts PIDs, not bytes, for this convenience entry point.
    // SAFETY: a null output buffer requests the required process count.
    let count = unsafe { libc::proc_listallpids(ptr::null_mut(), 0) };
    if count <= 0 {
        return Err(std::io::Error::last_os_error().into());
    }
    let mut pids = vec![0i32; usize::try_from(count)?];
    loop {
        let bytes = i32::try_from(
            pids.len()
                .checked_mul(size_of::<i32>())
                .ok_or_else(|| anyhow::anyhow!("process inventory size overflow"))?,
        )?;
        // SAFETY: pids is initialized and writable for exactly bytes bytes.
        let count = unsafe { libc::proc_listallpids(pids.as_mut_ptr().cast(), bytes) };
        if count <= 0 {
            return Err(std::io::Error::last_os_error().into());
        }
        let count = usize::try_from(count)?;
        if count < pids.len() {
            pids.truncate(count);
            return Ok(pids);
        }
        let capacity = pids
            .len()
            .checked_mul(2)
            .ok_or_else(|| anyhow::anyhow!("process inventory size overflow"))?;
        pids.resize(capacity, 0);
    }
}

#[cfg(target_os = "macos")]
fn darwin_pid_matches(
    pid: i32,
    uid: libc::uid_t,
    executable: &std::path::Path,
    canonical_executable: &std::path::Path,
    executable_device: Option<u64>,
    path: &mut [u8],
    arguments: &mut [u8],
) -> bool {
    use std::{
        mem::{size_of, MaybeUninit},
        os::unix::ffi::OsStrExt,
        ptr,
    };
    let Ok(bsdinfo_size) = i32::try_from(size_of::<libc::proc_bsdinfo>()) else {
        return false;
    };
    let mut info = MaybeUninit::<libc::proc_bsdinfo>::uninit();
    // SAFETY: info provides enough writable storage for the requested BSD info.
    let copied = unsafe {
        libc::proc_pidinfo(
            pid,
            libc::PROC_PIDTBSDINFO,
            0,
            info.as_mut_ptr().cast(),
            bsdinfo_size,
        )
    };
    if copied != bsdinfo_size {
        return false;
    }
    // SAFETY: proc_pidinfo reported a complete initialized proc_bsdinfo value.
    let info = unsafe { info.assume_init() };
    if info.pbi_uid != uid {
        return false;
    }
    path.fill(0);
    let Ok(path_capacity) = u32::try_from(path.len()) else {
        return false;
    };
    // SAFETY: path is writable for its advertised length.
    let copied = unsafe { libc::proc_pidpath(pid, path.as_mut_ptr().cast(), path_capacity) };
    let proc_path = if copied > 0 {
        let Some(end) = path.iter().position(|byte| *byte == 0) else {
            return false;
        };
        Some(std::path::Path::new(std::ffi::OsStr::from_bytes(
            &path[..end],
        )))
    } else {
        let error = std::io::Error::last_os_error();
        if matches!(
            error.raw_os_error(),
            Some(libc::EPERM | libc::EACCES | libc::ESRCH)
        ) {
            return false;
        }
        // Replacing an installed binary with mv unlinks the running server's
        // text vnode; vn_getpath returns ENOENT so verify KERN_PROCARGS2 instead.
        None
    };
    let mut mib = [libc::CTL_KERN, libc::KERN_PROCARGS2, pid];
    let mut length = arguments.len();
    // SAFETY: arguments is writable for length bytes; mib has three elements.
    if unsafe {
        libc::sysctl(
            mib.as_mut_ptr(),
            3,
            arguments.as_mut_ptr().cast(),
            &mut length,
            ptr::null_mut(),
            0,
        )
    } != 0
        || length > arguments.len()
    {
        return false;
    }
    let Some((saved_exec_path, argv)) = darwin_proc_args(&arguments[..length]) else {
        return false;
    };
    darwin_executable_matches(
        proc_path,
        &saved_exec_path,
        executable,
        canonical_executable,
        executable_device,
    ) && server_invocation(argv)
}

#[cfg(target_os = "macos")]
fn matching_servers(executable: &std::path::Path, uid: libc::uid_t) -> Result<Vec<i32>> {
    use std::{mem::size_of, os::unix::fs::MetadataExt, ptr};

    let pids = darwin_list_all_pids()?;
    let mut argmax: libc::c_int = 0;
    let mut length = size_of::<libc::c_int>();
    let mut mib = [libc::CTL_KERN, libc::KERN_ARGMAX];
    // SAFETY: mib and both output pointers refer to correctly sized live objects.
    if unsafe {
        libc::sysctl(
            mib.as_mut_ptr(),
            2,
            (&mut argmax as *mut libc::c_int).cast(),
            &mut length,
            ptr::null_mut(),
            0,
        )
    } != 0
        || argmax <= 0
        || length != size_of::<libc::c_int>()
    {
        bail!(
            "cannot obtain macOS process argument limit: {}",
            std::io::Error::last_os_error()
        );
    }
    let canonical_executable =
        acdd_core::fs::path_identity::resolve_path_with_existing_prefix(executable);
    let executable_device = std::fs::metadata(&canonical_executable)
        .ok()
        .map(|meta| meta.dev());
    let mut arguments = vec![0u8; usize::try_from(argmax)?];
    let mut path = vec![0u8; usize::try_from(libc::PROC_PIDPATHINFO_MAXSIZE)?];
    let own_pid = i32::try_from(std::process::id())?;
    let mut matches = Vec::new();
    for pid in pids {
        if pid > 0
            && pid != own_pid
            && darwin_pid_matches(
                pid,
                uid,
                executable,
                &canonical_executable,
                executable_device,
                &mut path,
                &mut arguments,
            )
        {
            matches.push(pid);
        }
    }
    Ok(matches)
}

#[cfg(any(target_os = "macos", all(unix, any(test, feature = "test-support"))))]
fn darwin_executable_matches(
    proc_path: Option<&std::path::Path>,
    saved_exec_path: &std::path::Path,
    executable: &std::path::Path,
    canonical_executable: &std::path::Path,
    executable_device: Option<u64>,
) -> bool {
    use std::os::unix::fs::MetadataExt;
    if let Some(proc_path) = proc_path {
        if executable_matches(proc_path, executable, canonical_executable) {
            return true;
        }
        // If another hardlink to the replaced text vnode exists on the same
        // filesystem, proc_pidpath may resolve to that link instead of the
        // replaced install path.
        let same_device_retained_link = executable_device
            .is_some_and(|dev| std::fs::metadata(proc_path).is_ok_and(|meta| meta.dev() == dev));
        if !same_device_retained_link {
            return false;
        }
    }
    executable_matches(saved_exec_path, executable, canonical_executable)
}

#[cfg(any(target_os = "macos", all(unix, any(test, feature = "test-support"))))]
fn executable_matches(
    proc_path: &std::path::Path,
    executable: &std::path::Path,
    canonical_executable: &std::path::Path,
) -> bool {
    use std::os::unix::ffi::OsStrExt;
    proc_path.as_os_str().as_bytes() == executable.as_os_str().as_bytes()
        || acdd_core::fs::path_identity::resolve_path_with_existing_prefix(proc_path)
            == canonical_executable
}

#[cfg(any(target_os = "macos", all(test, unix)))]
fn darwin_proc_args(bytes: &[u8]) -> Option<(std::path::PathBuf, Vec<std::ffi::OsString>)> {
    use std::os::unix::ffi::OsStringExt;
    // KERN_PROCARGS2: native argc, saved executable path, NUL padding, argc
    // NUL-terminated arguments, then environment. Never parse environment as argv.
    let (count, mut strings) = bytes.split_at_checked(std::mem::size_of::<i32>())?;
    let count = usize::try_from(i32::from_ne_bytes(count.try_into().ok()?)).ok()?;
    if count == 0 || count > strings.len() {
        return None;
    }
    let exec_end = strings.iter().position(|byte| *byte == 0)?;
    if exec_end == 0 {
        return None;
    }
    let saved_exec_path =
        std::path::PathBuf::from(std::ffi::OsString::from_vec(strings[..exec_end].to_vec()));
    strings = &strings[exec_end + 1..];
    let first = strings.iter().position(|byte| *byte != 0)?;
    strings = &strings[first..];
    let mut argv = Vec::with_capacity(count);
    for _ in 0..count {
        let end = strings.iter().position(|byte| *byte == 0)?;
        argv.push(std::ffi::OsString::from_vec(strings[..end].to_vec()));
        strings = &strings[end + 1..];
    }
    Some((saved_exec_path, argv))
}

#[cfg(not(any(target_os = "linux", target_os = "macos")))]
/// Reports that local process discovery is unavailable on this platform.
pub fn run() -> Result<Value> {
    bail!("reload process discovery is supported on Linux and macOS only")
}

/// Probes over private executable-matching helpers for the canonical `tests/core` binary.
#[cfg(all(unix, any(test, feature = "test-support")))]
pub mod test_support {
    use std::path::Path;

    /// Reports the Darwin process-image match with retained same-device hardlink fallback.
    pub fn darwin_executable_matches(
        proc_path: Option<&Path>,
        saved_exec_path: &Path,
        executable: &Path,
        canonical: &Path,
        device: Option<u64>,
    ) -> bool {
        super::darwin_executable_matches(proc_path, saved_exec_path, executable, canonical, device)
    }
}

#[cfg(all(test, any(target_os = "linux", target_os = "macos")))]
mod tests {
    use super::{darwin_proc_args, server_invocation};

    fn darwin_argv(bytes: &[u8]) -> Option<Vec<std::ffi::OsString>> {
        darwin_proc_args(bytes).map(|(_, argv)| argv)
    }

    #[test]
    fn canonical_cli_grammar_selects_only_server_invocations() {
        for (args, expected) in [
            (vec!["acdd"], true),
            (vec!["acdd", "serve"], true),
            (vec!["acdd", "--root", "serve"], true),
            (vec!["acdd", "--root", "project with spaces", "serve"], true),
            (vec!["acdd", "read", "serve"], false),
            (vec!["acdd", "--help"], false),
            (vec!["acdd", "--version"], false),
            (vec!["acdd", "--root"], false),
            (vec!["acdd", "unknown-command"], false),
            (vec![], false),
        ] {
            assert_eq!(
                server_invocation(args.iter().map(|arg| (*arg).into()).collect()),
                expected,
                "{args:?}"
            );
        }
    }

    #[test]
    fn darwin_argument_boundary_respects_argc_padding_and_empty_values() {
        let mut bytes = 4i32.to_ne_bytes().to_vec();
        bytes.extend_from_slice(b"/installed/acdd\0\0\0acdd\0read\0\0serve\0ACDD_FAKE=serve\0");
        let (exec_path, args) = darwin_proc_args(&bytes).unwrap();
        assert_eq!(exec_path, std::path::Path::new("/installed/acdd"));
        assert_eq!(args, ["acdd", "read", "", "serve"]);
        assert!(!server_invocation(args));

        let mut default = 1i32.to_ne_bytes().to_vec();
        default.extend_from_slice(b"/installed/acdd\0\0acdd\0ignored-environment\0");
        assert!(server_invocation(darwin_argv(&default).unwrap()));

        for corrupt in [
            Vec::new(),
            0i32.to_ne_bytes().to_vec(),
            (-1i32).to_ne_bytes().to_vec(),
            {
                let mut b = 1i32.to_ne_bytes().to_vec();
                b.extend_from_slice(b"\0\0acdd\0");
                b
            },
            {
                let mut b = 2i32.to_ne_bytes().to_vec();
                b.extend_from_slice(b"/acdd\0\0acdd\0");
                b
            },
            {
                let mut b = 1i32.to_ne_bytes().to_vec();
                b.extend_from_slice(b"/acdd\0\0unterminated");
                b
            },
            1i32.to_ne_bytes()[..2].to_vec(),
            {
                let mut b = 1i32.to_ne_bytes().to_vec();
                b.extend_from_slice(b"/acdd");
                b
            },
            {
                let mut b = 1i32.to_ne_bytes().to_vec();
                b.extend_from_slice(b"/acdd\0\0\0");
                b
            },
        ] {
            assert!(darwin_argv(&corrupt).is_none(), "{corrupt:?}");
        }
    }

    #[test]
    fn darwin_argv_excludes_environment_from_cli_grammar() {
        let mut bytes = 2i32.to_ne_bytes().to_vec();
        bytes.extend_from_slice(b"/acdd\0\0acdd\0read\0serve\0");
        let argv = darwin_argv(&bytes).unwrap();
        assert_eq!(argv, ["acdd", "read"]);
        assert!(!server_invocation(argv));
        bytes.truncate(bytes.len() - b"serve\0".len() - 1);
        assert!(darwin_argv(&bytes).is_none());
    }
}
