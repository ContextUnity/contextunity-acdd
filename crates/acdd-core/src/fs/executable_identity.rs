use super::path_primitives::{normalize_path, path_error, same_file_identity};
use std::{
    fs,
    path::{Path, PathBuf},
};

fn live_executable_path(exe: PathBuf) -> PathBuf {
    #[cfg(target_os = "linux")]
    {
        use std::os::unix::ffi::{OsStrExt, OsStringExt};
        if let Some(stripped) = exe.as_os_str().as_bytes().strip_suffix(b" (deleted)") {
            return PathBuf::from(std::ffi::OsString::from_vec(stripped.to_vec()));
        }
    }
    exe
}

/// Outcome of verifying a long-lived process against the current executable on disk.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ExecutableDrift {
    /// On-disk binary still matches startup executable bytes/identity.
    Current,
    /// On-disk binary was replaced with different contents at `live_path`.
    Replaced { live_path: PathBuf },
    /// On-disk executable path no longer exists at `live_path`.
    Missing { live_path: PathBuf },
}

/// Startup identity snapshot of a running binary used to detect in-place upgrades or unlinks.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ExecutableIdentity {
    /// Live path captured at startup (normalized without Linux ` (deleted)` suffix).
    pub path: PathBuf,
    /// SHA-256 digest of the executable bytes at startup.
    pub digest: [u8; 32],
    /// File length at startup.
    pub len: u64,
}

fn canonicalize_parent_preserving_leaf(path: &Path) -> PathBuf {
    let norm = normalize_path(path);
    let Some(file_name) = norm.file_name() else {
        return norm;
    };
    match norm.parent().filter(|p| !p.as_os_str().is_empty()) {
        Some(parent) => match super::path_identity::canonicalize_path(parent) {
            Ok(canon_parent) => canon_parent.join(file_name),
            Err(_) => norm,
        },
        None => norm,
    }
}

fn is_executable_file(path: &Path) -> bool {
    let Ok(meta) = fs::metadata(path) else {
        return false;
    };
    if !meta.is_file() {
        return false;
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        (meta.permissions().mode() & 0o111) != 0
    }
    #[cfg(not(unix))]
    {
        true
    }
}

#[cfg(unix)]
type ExeStamp = (u64, u64, u64, i64, i64, i64, i64);
#[cfg(not(unix))]
type ExeStamp = (u64, std::time::SystemTime);

fn hash_open_file_identity(
    path: &Path,
    file: &mut fs::File,
    meta: &fs::Metadata,
) -> std::io::Result<(u64, [u8; 32])> {
    use std::sync::{Arc, Mutex, OnceLock, PoisonError};
    type Cache = Mutex<Vec<((PathBuf, ExeStamp), Arc<Mutex<Option<[u8; 32]>>>)>>;
    static CACHE: OnceLock<Cache> = OnceLock::new();
    let len = meta.len();
    if len < 64 * 1024 {
        return Ok((len, crate::format::hash::sha256_reader(file)?));
    }
    // Racy-timestamp guard (cf. git's racy-clean): a same-length in-place rewrite within the
    // same coarse timestamp tick as the hash would be indistinguishable, so never cache a
    // file whose change time is within 2s of now.
    #[cfg(unix)]
    let changed = {
        use std::os::unix::fs::MetadataExt;
        std::time::UNIX_EPOCH
            + std::time::Duration::new(meta.ctime().max(meta.mtime()).max(0).unsigned_abs(), 0)
    };
    #[cfg(not(unix))]
    let Ok(changed) = meta.modified() else {
        return Ok((len, crate::format::hash::sha256_reader(file)?));
    };
    if std::time::SystemTime::now()
        .duration_since(changed)
        .map_or(true, |age| age < std::time::Duration::from_secs(2))
    {
        return Ok((len, crate::format::hash::sha256_reader(file)?));
    }
    #[cfg(unix)]
    let stamp = {
        use std::os::unix::fs::MetadataExt;
        (
            len,
            meta.dev(),
            meta.ino(),
            meta.mtime(),
            meta.mtime_nsec(),
            meta.ctime(),
            meta.ctime_nsec(),
        )
    };
    #[cfg(not(unix))]
    let Ok(stamp) = meta.modified().map(|m| (len, m)) else {
        return Ok((len, crate::format::hash::sha256_reader(file)?));
    };
    let key = (path.to_path_buf(), stamp);
    let mut guard = CACHE
        .get_or_init(Default::default)
        .lock()
        .unwrap_or_else(PoisonError::into_inner);
    let slot = if let Some((_, existing)) = guard.iter().find(|(entry, _)| entry == &key) {
        Arc::clone(existing)
    } else {
        if guard.len() >= 8 {
            guard.remove(0);
        }
        let created = Default::default();
        guard.push((key, Arc::clone(&created)));
        created
    };
    drop(guard);
    let mut digest = slot.lock().unwrap_or_else(PoisonError::into_inner);
    if let Some(cached) = *digest {
        return Ok((len, cached));
    }
    let computed = crate::format::hash::sha256_reader(file)?;
    *digest = Some(computed);
    Ok((len, computed))
}

#[cfg(target_os = "macos")]
fn macos_running_vnode_stat() -> std::io::Result<libc::vinfo_stat> {
    #[repr(C)]
    #[derive(Copy, Clone)]
    struct ProcRegionInfo {
        pri_protection: u32,
        pri_max_protection: u32,
        pri_inheritance: u32,
        pri_flags: u32,
        pri_offset: u64,
        pri_behavior: u32,
        pri_user_wired_count: u32,
        pri_user_tag: u32,
        pri_pages_resident: u32,
        pri_pages_shared_now_private: u32,
        pri_pages_swapped_out: u32,
        pri_pages_dirtied: u32,
        pri_ref_count: u32,
        pri_shadow_depth: u32,
        pri_share_mode: u32,
        pri_private_pages_resident: u32,
        pri_shared_pages_resident: u32,
        pri_obj_id: u32,
        pri_depth: u32,
        pri_address: u64,
        pri_size: u64,
    }
    #[repr(C)]
    #[derive(Copy, Clone)]
    struct ProcRegionWithPathInfo {
        prp_prinfo: ProcRegionInfo,
        prp_vip: libc::vnode_info_path,
    }
    const PROC_PIDREGIONPATHINFO: libc::c_int = 8;
    extern "C" {
        fn _dyld_get_image_header(image_index: u32) -> *const libc::c_void;
    }

    let mut info = std::mem::MaybeUninit::<ProcRegionWithPathInfo>::zeroed();
    let expected = libc::c_int::try_from(std::mem::size_of::<ProcRegionWithPathInfo>())
        .map_err(|_| path_error("proc region info exceeds c_int"))?;
    // SAFETY: `_dyld_get_image_header(0)` returns the main executable Mach-O header pointer mapped in-process,
    // and `proc_pidinfo` writes at most `expected` bytes into `info`.
    let written = unsafe {
        let header = _dyld_get_image_header(0);
        if header.is_null() {
            return Err(path_error("missing dyld main executable image header"));
        }
        libc::proc_pidinfo(
            libc::getpid(),
            PROC_PIDREGIONPATHINFO,
            header as u64,
            info.as_mut_ptr().cast::<libc::c_void>(),
            expected,
        )
    };
    if written != expected {
        return Err(std::io::Error::last_os_error());
    }
    // SAFETY: `proc_pidinfo` populated the full `ProcRegionWithPathInfo` struct.
    Ok(unsafe { info.assume_init() }.prp_vip.vip_vi.vi_stat)
}

fn resolve_bound_installed_path(
    reported_exe: &Path,
    running_image_path: &Path,
    arg0: Option<&std::ffi::OsStr>,
    current_dir: Option<&Path>,
    path_env: Option<&std::ffi::OsStr>,
) -> std::io::Result<PathBuf> {
    let exe_live_raw = live_executable_path(reported_exe.to_path_buf());
    let exe_live = canonicalize_parent_preserving_leaf(&exe_live_raw);
    let Some(arg0) = arg0.filter(|s| !s.is_empty()) else {
        return Err(path_error(
            "cannot bind installed executable path: empty argv[0]",
        ));
    };
    let arg0_path = Path::new(arg0);
    let has_separator = arg0_path.components().count() > 1
        || arg0_path.is_absolute()
        || arg0.to_string_lossy().contains('/')
        || arg0.to_string_lossy().contains('\\');
    let candidate = if has_separator {
        if arg0_path.is_absolute() {
            canonicalize_parent_preserving_leaf(arg0_path)
        } else {
            let cwd = current_dir.ok_or_else(|| {
                path_error("cannot resolve relative launch executable without current directory")
            })?;
            canonicalize_parent_preserving_leaf(&cwd.join(arg0_path))
        }
    } else {
        resolve_arg0_from_path_env(
            arg0,
            arg0_path,
            current_dir,
            path_env,
            reported_exe,
            &exe_live_raw,
            &exe_live,
        )?
    };

    if candidate == exe_live
        // allow-discard: fall through to inode comparison if candidate cannot be canonicalized
        || super::path_identity::canonicalize_path(&candidate)
            .ok()
            .map(|p| canonicalize_parent_preserving_leaf(&p))
            .as_ref()
            == Some(&exe_live)
        || same_file_identity(&candidate, running_image_path, true)
    {
        Ok(candidate)
    } else {
        Err(path_error(format!(
            "launch path '{}' does not match running executable '{}'",
            candidate.display(),
            exe_live.display()
        )))
    }
}

fn resolve_arg0_from_path_env(
    arg0: &std::ffi::OsStr,
    arg0_path: &Path,
    current_dir: Option<&Path>,
    path_env: Option<&std::ffi::OsStr>,
    reported_exe: &Path,
    exe_live_raw: &Path,
    exe_live: &Path,
) -> std::io::Result<PathBuf> {
    let Some(paths) = path_env else {
        return Err(std::io::Error::new(
            std::io::ErrorKind::NotFound,
            format!(
                "launch executable '{}' cannot resolve without PATH",
                arg0_path.display()
            ),
        ));
    };
    if let Some(found) = std::env::split_paths(paths)
        .filter_map(|dir| {
            if dir.as_os_str().is_empty() || dir.is_relative() {
                current_dir.map(|cwd| cwd.join(&dir).join(arg0_path))
            } else {
                Some(dir.join(arg0_path))
            }
        })
        .find(|entry| is_executable_file(entry))
    {
        return Ok(canonicalize_parent_preserving_leaf(&found));
    }
    if reported_exe != exe_live_raw && exe_live.file_name() == Some(arg0) {
        return Ok(exe_live.to_path_buf());
    }
    Err(std::io::Error::new(
        std::io::ErrorKind::NotFound,
        format!(
            "launch executable '{}' not found in PATH",
            arg0_path.display()
        ),
    ))
}

impl ExecutableIdentity {
    /// Captures running image bytes from `running_path` while recording `installed_path` for drift checks and re-exec.
    fn capture_running_and_live(
        running_path: &Path,
        installed_path: &Path,
    ) -> std::io::Result<Self> {
        let live = live_executable_path(installed_path.to_path_buf());
        let mut file = fs::File::open(running_path)?;
        let meta = file.metadata()?;
        let (len, digest) = hash_open_file_identity(running_path, &mut file, &meta)?;
        Ok(Self {
            path: live,
            digest,
            len,
        })
    }

    /// Captures the running executable identity separately from the bound installed launch path, failing closed if unreadable or unbound.
    pub fn current() -> std::io::Result<Self> {
        #[cfg(not(any(target_os = "linux", target_os = "macos")))]
        {
            return Err(std::io::Error::new(
                std::io::ErrorKind::Unsupported,
                "cannot independently verify running executable image on this platform",
            ));
        }
        #[cfg(any(target_os = "linux", target_os = "macos"))]
        {
            let exe = std::env::current_exe()?;
            #[cfg(target_os = "linux")]
            let running_image_path = Path::new("/proc/self/exe");
            #[cfg(target_os = "macos")]
            let running_image_path = exe.as_path();

            let arg0 = std::env::args_os().next();
            let cwd = std::env::current_dir().ok();
            let path_env = std::env::var_os("PATH");
            let installed = resolve_bound_installed_path(
                &exe,
                running_image_path,
                arg0.as_deref(),
                cwd.as_deref(),
                path_env.as_deref(),
            )?;
            #[cfg(target_os = "macos")]
            {
                use std::os::unix::fs::MetadataExt;
                let running_stat = macos_running_vnode_stat()?;
                // The installed path must name the running image vnode before and after the capture.
                let ensure_running_vnode = |failure: &str| -> std::io::Result<()> {
                    let disk = fs::metadata(&installed)?;
                    if disk.dev() == u64::from(running_stat.vst_dev)
                        && disk.ino() == running_stat.vst_ino
                        && u64::try_from(running_stat.vst_size).ok() == Some(disk.len())
                    {
                        return Ok(());
                    }
                    Err(path_error(format!(
                        "installed path '{}' {failure}",
                        installed.display()
                    )))
                };
                ensure_running_vnode("does not match the running image vnode")?;
                let captured = Self::capture_running_and_live(&installed, &installed)?;
                ensure_running_vnode("changed during startup identity capture")?;
                Ok(captured)
            }
            #[cfg(target_os = "linux")]
            return Self::capture_running_and_live(running_image_path, &installed);
        }
    }

    /// Verifies whether `observed_exe` (or `self.path`) still matches this startup identity.
    pub fn check_current(&self, observed_exe: Option<&Path>) -> std::io::Result<ExecutableDrift> {
        let live_path = observed_exe
            .map(|p| live_executable_path(p.to_path_buf()))
            .unwrap_or_else(|| self.path.clone());
        let mut file = match fs::File::open(&live_path) {
            Ok(file) => file,
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => {
                return Ok(ExecutableDrift::Missing { live_path });
            }
            Err(err) => return Err(err),
        };
        let meta = file.metadata()?;
        if meta.len() != self.len {
            return Ok(ExecutableDrift::Replaced { live_path });
        }
        let digest = hash_open_file_identity(&live_path, &mut file, &meta)?.1;
        Ok(if digest == self.digest {
            ExecutableDrift::Current
        } else {
            ExecutableDrift::Replaced { live_path }
        })
    }
}

/// Probes over private executable-identity helpers for the canonical `tests/core` binary.
#[cfg(any(test, feature = "test-support"))]
pub mod test_support {
    use super::{resolve_bound_installed_path, ExecutableIdentity, Path, PathBuf};

    /// Captures an [`ExecutableIdentity`] from `running` while binding `installed`.
    pub fn capture_executable_identity(
        running: &Path,
        installed: &Path,
    ) -> std::io::Result<ExecutableIdentity> {
        ExecutableIdentity::capture_running_and_live(running, installed)
    }

    /// Resolves the installed launch path bound to the running image.
    pub fn bound_installed_path(
        reported: &Path,
        running: &Path,
        arg0: Option<&std::ffi::OsStr>,
        current_dir: Option<&Path>,
        path_env: Option<&std::ffi::OsStr>,
    ) -> std::io::Result<PathBuf> {
        resolve_bound_installed_path(reported, running, arg0, current_dir, path_env)
    }
}
