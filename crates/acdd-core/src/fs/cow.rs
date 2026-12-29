//! Confined copy-on-write reflink cloning with `O_NOFOLLOW` copy fallback.

use super::{
    confined_dirs::{
        ensure_confined_dir_all_abs, reject_parent_dir_components, resolve_confined_abs,
    },
    confined_io::open_regular_nofollow,
    path_primitives::{normalize_path, path_error},
};
use std::{
    fs::{self, OpenOptions},
    io::{self, Write},
    path::Path,
    sync::atomic::{AtomicU64, Ordering},
};

static COW_TEMP_NONCE: AtomicU64 = AtomicU64::new(0);

/// Mechanism used by [`clone_or_copy_confined`] to materialize the destination file.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CopyMethod {
    /// OS copy-on-write reflink (`FICLONE` on Linux, `clonefile` on macOS).
    Reflink,
    /// Full byte copy written through an `O_NOFOLLOW` file descriptor.
    Copy,
}

/// Clones regular file `src` to new file `dst` without traversing symlinks, preferring an
/// OS reflink and falling back to an `O_NOFOLLOW` copy. Fails with `AlreadyExists` if `dst` exists.
pub fn clone_or_copy_confined(src: &Path, dst: &Path) -> io::Result<CopyMethod> {
    reject_parent_dir_components(src)?;
    reject_parent_dir_components(dst)?;
    let abs_src = resolve_confined_abs(src)?;
    let abs_dst = resolve_confined_abs(&if dst.is_absolute() {
        normalize_path(dst)
    } else {
        normalize_path(&std::env::current_dir()?.join(dst))
    })?;
    let parent = abs_dst
        .parent()
        .ok_or_else(|| path_error("destination requires a parent directory"))?;
    ensure_confined_dir_all_abs(parent)?;

    let src_meta = fs::symlink_metadata(&abs_src)?;
    if src_meta.file_type().is_symlink() || !src_meta.is_file() {
        return Err(path_error("source must be a regular non-symlink file"));
    }
    if let Ok(dst_meta) = fs::symlink_metadata(&abs_dst) {
        return Err(if dst_meta.file_type().is_symlink() {
            path_error("destination must not be a symlink")
        } else {
            io::Error::new(io::ErrorKind::AlreadyExists, "destination already exists")
        });
    }
    #[cfg(target_os = "macos")]
    {
        let tmp_path = parent.join(format!(
            ".cow-{}-{}.tmp",
            std::process::id(),
            COW_TEMP_NONCE.fetch_add(1, Ordering::Relaxed)
        ));
        if try_clonefile(&abs_src, &tmp_path)? {
            let link_res = fs::hard_link(&tmp_path, &abs_dst);
            #[expect(clippy::let_underscore_must_use, reason = "best-effort cleanup")]
            let _ = fs::remove_file(&tmp_path);
            link_res?;
            return Ok(CopyMethod::Reflink);
        }
    }

    let mut src_opts = OpenOptions::new();
    src_opts.read(true);
    #[cfg(unix)]
    let extra = libc::O_NONBLOCK;
    #[cfg(not(unix))]
    let extra = 0;
    let mut src_file = open_regular_nofollow(&abs_src, &mut src_opts, extra)?;
    let tmp_path = parent.join(format!(
        ".cow-{}-{}.tmp",
        std::process::id(),
        COW_TEMP_NONCE.fetch_add(1, Ordering::Relaxed)
    ));
    let mut tmp_opts = OpenOptions::new();
    tmp_opts.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        tmp_opts.mode(0o600).custom_flags(libc::O_NOFOLLOW);
    }
    let mut tmp_file = tmp_opts.open(&tmp_path)?;
    #[cfg(target_os = "linux")]
    let (method, stage) = if try_ficlone(&src_file, &tmp_file) {
        (CopyMethod::Reflink, tmp_file.sync_all())
    } else {
        (
            CopyMethod::Copy,
            copy_and_sync(&mut src_file, &mut tmp_file),
        )
    };
    #[cfg(not(target_os = "linux"))]
    let (method, stage) = (
        CopyMethod::Copy,
        copy_and_sync(&mut src_file, &mut tmp_file),
    );
    drop(tmp_file);
    let publish = stage.and_then(|()| fs::hard_link(&tmp_path, &abs_dst));
    #[expect(clippy::let_underscore_must_use, reason = "best-effort cleanup")]
    let _ = fs::remove_file(&tmp_path);
    publish?;
    Ok(method)
}

fn copy_and_sync(src: &mut fs::File, dst: &mut fs::File) -> io::Result<()> {
    io::copy(src, dst)?;
    dst.flush()?;
    dst.sync_all()
}

#[cfg(target_os = "linux")]
fn try_ficlone(src: &fs::File, dst: &fs::File) -> bool {
    use std::os::unix::io::AsRawFd;
    const FICLONE: libc::c_ulong = 0x4004_9409;
    // SAFETY: `src` and `dst` are valid, open file descriptors owned by the caller.
    unsafe { libc::ioctl(dst.as_raw_fd(), FICLONE, src.as_raw_fd()) == 0 }
}

#[cfg(target_os = "macos")]
fn try_clonefile(src: &Path, dst: &Path) -> io::Result<bool> {
    use std::ffi::CString;
    use std::os::unix::ffi::OsStrExt;
    const CLONE_NOFOLLOW: libc::c_uint = 1;
    extern "C" {
        fn clonefile(
            src: *const libc::c_char,
            dst: *const libc::c_char,
            flags: libc::c_uint,
        ) -> libc::c_int;
    }
    let (Ok(cs), Ok(cd)) = (
        CString::new(src.as_os_str().as_bytes()),
        CString::new(dst.as_os_str().as_bytes()),
    ) else {
        return Ok(false);
    };
    // SAFETY: `cs` and `cd` are valid NUL-terminated C strings live for the syscall.
    if unsafe { clonefile(cs.as_ptr(), cd.as_ptr(), CLONE_NOFOLLOW) } == 0 {
        use std::os::unix::fs::PermissionsExt;
        let prep = fs::set_permissions(dst, fs::Permissions::from_mode(0o600))
            .and_then(|()| fs::File::open(dst))
            .and_then(|f| f.sync_all());
        if let Err(err) = prep {
            #[expect(clippy::let_underscore_must_use, reason = "best-effort cleanup")]
            let _ = fs::remove_file(dst);
            return Err(err);
        }
        return Ok(true);
    }
    let err = io::Error::last_os_error();
    if matches!(err.raw_os_error(), Some(libc::EEXIST | libc::ELOOP)) {
        return Err(err);
    }
    Ok(false)
}
