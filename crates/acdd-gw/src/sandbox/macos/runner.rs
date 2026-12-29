//! macOS `/usr/bin/sandbox-exec` process runner and ephemeral 0600 profile-file guard.

use super::super::policy::{
    SandboxBackendKind, SandboxChildOutput, SandboxCommand, SandboxPolicy, SandboxValidation,
};
use super::super::probe::SandboxCapabilities;
use super::profile::{
    build_sandbox_exec_args, classify_sandbox_exec_outcome, render_seatbelt_profile,
};
use acdd_core::errors::{AcddError, ErrorCode};
use acdd_core::fs::canonicalize_path;
use acdd_core::fs::confined_io::open_confined;
use std::fs::{self, DirBuilder, OpenOptions};
use std::io::{Read, Write};
use std::os::unix::fs::{DirBuilderExt, OpenOptionsExt};
use std::os::unix::process::{CommandExt, ExitStatusExt};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicU64, Ordering};

const SANDBOX_EXEC_PATH: &str = "/usr/bin/sandbox-exec";
static NONCE: AtomicU64 = AtomicU64::new(0);

struct EphemeralSandboxDir {
    root: PathBuf,
    profile_path: PathBuf,
    scratch_dir: PathBuf,
}

impl EphemeralSandboxDir {
    fn create(policy: &SandboxPolicy) -> Result<Self, AcddError> {
        let base = resolve_tmp_base()?;
        let mut created = None;
        for _ in 0..64 {
            let seq = NONCE.fetch_add(1, Ordering::Relaxed);
            let candidate = base.join(format!("acdd-sb-{}-{seq}", std::process::id()));
            let mut builder = DirBuilder::new();
            builder.mode(0o700);
            match builder.create(&candidate) {
                Ok(()) => {
                    created = Some(candidate);
                    break;
                }
                Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => continue,
                Err(e) => {
                    return Err(seatbelt_err(format!(
                        "failed to create ephemeral sandbox dir '{}': {e}",
                        candidate.display()
                    )));
                }
            }
        }
        let root = created
            .ok_or_else(|| seatbelt_err("failed to allocate unique ephemeral sandbox directory"))?;
        let guard = Self {
            profile_path: root.join("profile.sb"),
            scratch_dir: root.join("tmp"),
            root,
        };
        let mut scratch_builder = DirBuilder::new();
        scratch_builder.mode(0o700);
        scratch_builder
            .create(&guard.scratch_dir)
            .map_err(|e| seatbelt_err(format!("failed to create sandbox scratch dir: {e}")))?;
        let profile_text = render_seatbelt_profile(policy, Some(&guard.scratch_dir))?;
        let mut opts = OpenOptions::new();
        opts.write(true).create_new(true).mode(0o600);
        open_confined(&guard.root, Path::new("profile.sb"), &mut opts)
            .and_then(|mut f| f.write_all(profile_text.as_bytes()))
            .map_err(|e| seatbelt_err(format!("failed to write confined Seatbelt profile: {e}")))?;
        Ok(guard)
    }
}

impl Drop for EphemeralSandboxDir {
    fn drop(&mut self) {
        #[expect(clippy::let_underscore_must_use, reason = "Drop cannot propagate")]
        let _ = fs::remove_file(&self.profile_path);
        // `ConfinedDir` has no remove API yet; mirror `acdd_core::fs::temp::ScopedTempDir::drop`.
        #[expect(clippy::let_underscore_must_use, reason = "Drop cannot propagate")]
        let _ = fs::remove_dir_all(&self.scratch_dir);
        #[expect(clippy::let_underscore_must_use, reason = "Drop cannot propagate")]
        let _ = fs::remove_dir(&self.root);
    }
}

fn resolve_tmp_base() -> Result<PathBuf, AcddError> {
    if let Some(raw) = std::env::var_os("TMPDIR")
        .map(PathBuf::from)
        .filter(|p| p.is_absolute())
    {
        return match canonicalize_path(&raw) {
            Ok(canon) => Ok(canon),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(PathBuf::from("/private/tmp")),
            Err(e) => Err(seatbelt_err(format!(
                "failed to canonicalize TMPDIR '{}': {e}",
                raw.display()
            ))),
        };
    }
    Ok(PathBuf::from("/private/tmp"))
}

fn seatbelt_err(msg: impl Into<String>) -> AcddError {
    AcddError::new(ErrorCode::GuardIsolationUnavailable, msg)
}

pub(super) fn run_sandboxed(
    kind: SandboxBackendKind,
    policy: &SandboxPolicy,
    cmd: &SandboxCommand,
    caps: &SandboxCapabilities,
) -> Result<SandboxChildOutput, AcddError> {
    let validation = policy.validate_against(caps)?;
    if matches!(validation, SandboxValidation::AdvisoryDegraded(_)) {
        return Err(seatbelt_err(format!(
            "advisory mode ({kind:?}): {SANDBOX_EXEC_PATH} unavailable; refusing unconfined execution of '{}'",
            cmd.program
        )));
    }
    let ephemeral = EphemeralSandboxDir::create(policy)?;
    let max_nofile = policy.resource_limits.max_open_files;

    let mut command = Command::new(SANDBOX_EXEC_PATH);
    command
        .args(build_sandbox_exec_args(&ephemeral.profile_path, cmd))
        .current_dir(&policy.worktree_root)
        .env_clear()
        .envs(cmd.env.iter().map(|(k, v)| (k.as_str(), v.as_str())))
        .env("TMPDIR", &ephemeral.scratch_dir)
        .stdin(Stdio::inherit())
        .stdout(Stdio::inherit())
        .stderr(Stdio::piped());

    // SAFETY: pre_exec runs strictly async-signal-safe setrlimit before exec;
    // the wrapper's process group is preserved so `killpg` terminates reparented descendants.
    unsafe {
        command.pre_exec(move || {
            let _ = libc::signal(libc::SIGTERM, libc::SIG_DFL);
            if max_nofile > 0 {
                let lim = libc::rlimit {
                    rlim_cur: max_nofile,
                    rlim_max: max_nofile,
                };
                if libc::setrlimit(libc::RLIMIT_NOFILE, &lim) != 0 {
                    return Err(std::io::Error::last_os_error());
                }
            }
            Ok(())
        });
    }

    let mut child = command.spawn().map_err(|e| {
        seatbelt_err(format!(
            "failed to execute {SANDBOX_EXEC_PATH} for '{}': {e}",
            cmd.program
        ))
    })?;
    let (tx, rx) = std::sync::mpsc::channel();
    if let Some(mut pipe) = child.stderr.take() {
        std::thread::spawn(move || {
            let (mut buf, mut prefix) = ([0u8; 4096], Vec::new());
            while let Ok(n) = pipe.read(&mut buf) {
                if n == 0 {
                    break;
                }
                prefix.extend_from_slice(&buf[..4096usize.saturating_sub(prefix.len()).min(n)]);
                if std::io::stderr().write_all(&buf[..n]).is_err() {
                    break;
                }
            }
            drop(tx.send(prefix));
        });
    }
    let status = child
        .wait()
        .map_err(|e| seatbelt_err(format!("failed to wait on {SANDBOX_EXEC_PATH}: {e}")))?;
    let exit_code = status
        .code()
        .or_else(|| status.signal().map(|s| 128 + s))
        .unwrap_or(1);
    let prefix = rx
        .recv_timeout(std::time::Duration::from_millis(50))
        .unwrap_or_default();
    classify_sandbox_exec_outcome(exit_code, &String::from_utf8_lossy(&prefix))
}
