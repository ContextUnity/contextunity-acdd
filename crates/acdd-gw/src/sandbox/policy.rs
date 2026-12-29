//! Sandbox enforcement policy, secret/`.git` exclusions, env scrubbing, and capability validation.

use super::probe::{
    LandlockAbiVersion, ProbeOs, SandboxCapabilities, SeatbeltStatus, SeccompStatus, UserNsStatus,
};
use acdd_core::config::Adapter;
use acdd_core::contracts::guard::TaintClass;
use acdd_core::errors::{AcddError, ErrorCode};
use acdd_core::fs::canonicalize_path;
use acdd_core::fs::confined_dirs::check_git_entry_no_symlinks;
use acdd_core::fs::path_identity::is_case_insensitive_volume;
use acdd_core::fs::walk::{try_all_entries_unignored, PathPatterns};
use acdd_core::git::run_git_raw;
use serde::Serialize;
use std::ffi::{OsStr, OsString};
use std::fs;
use std::io::ErrorKind;
use std::path::{Path, PathBuf};
use std::str::FromStr;

pub(crate) const MAX_OVERMOUNT_TARGETS: usize = 256;

/// Host operating system backend selected by `default_sandbox_provider`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum SandboxBackendKind {
    #[cfg(target_os = "linux")]
    Linux,
    #[cfg(target_os = "macos")]
    Macos,
    #[cfg(not(any(target_os = "linux", target_os = "macos")))]
    Unsupported,
}

/// Command specification passed to a [`SandboxProvider`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct SandboxCommand {
    pub program: String,
    pub args: Vec<String>,
    pub env: Vec<(String, String)>,
}

/// Captured outcome of a completed sandboxed command.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct SandboxChildOutput {
    pub exit_code: i32,
}

/// OS-specific process sandbox backend.
pub(crate) trait SandboxProvider {
    fn kind(&self) -> SandboxBackendKind;
    fn probe(&self) -> SandboxCapabilities;
    fn spawn(
        &self,
        policy: &SandboxPolicy,
        cmd: &SandboxCommand,
    ) -> Result<SandboxChildOutput, AcddError>;
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(crate) enum SandboxEnforcement {
    #[default]
    Required,
    Advisory,
}

impl FromStr for SandboxEnforcement {
    type Err = AcddError;
    fn from_str(raw: &str) -> Result<Self, Self::Err> {
        match raw {
            "required" => Ok(Self::Required),
            "advisory" => Ok(Self::Advisory),
            other => Err(AcddError::new(
                ErrorCode::WorkflowSchemaInvalid,
                format!("unknown sandbox enforcement '{other}' (expected required|advisory)"),
            )),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum SandboxNetworkMode {
    None,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum SandboxGitEntryKind {
    Absent,
    Directory,
    LinkedGitFile { gitdir: PathBuf },
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct SandboxExclusions {
    pub git_entry: SandboxGitEntryKind,
    pub denied_paths: Vec<PathBuf>,
    pub overmount_targets: Vec<PathBuf>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum SandboxValidation {
    Enforced,
    AdvisoryDegraded(Vec<String>),
}

/// Resource ceilings carried in [`SandboxPolicy`] for Wave 2 OS sandbox backends.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub(crate) struct SandboxResourceLimits {
    pub timeout_ms: u64,
    pub max_stdout_bytes: usize,
    pub max_stderr_bytes: usize,
    pub max_memory_bytes: u64,
    pub max_open_files: u64,
    pub max_processes: u64,
}

impl Default for SandboxResourceLimits {
    fn default() -> Self {
        Self {
            timeout_ms: 120_000,
            max_stdout_bytes: 1024 * 1024,
            max_stderr_bytes: 1024 * 1024,
            max_memory_bytes: 4 * 1024 * 1024 * 1024,
            max_open_files: 1024,
            max_processes: 256,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct SandboxPolicy {
    pub worktree_root: PathBuf,
    pub enforcement: SandboxEnforcement,
    pub network: SandboxNetworkMode,
    pub taint: TaintClass,
    pub resource_limits: SandboxResourceLimits,
    pub ro_toolchain_prefixes: Vec<PathBuf>,
    pub exclusions: SandboxExclusions,
    pub env_allowlist: Vec<String>,
}

impl SandboxPolicy {
    /// Build a canonicalized sandbox policy rejecting symlinked `.git` and excessive over-mounts.
    pub(crate) fn build(
        worktree_root: &Path,
        enforcement: SandboxEnforcement,
        taint: TaintClass,
    ) -> Result<Self, AcddError> {
        let root = canonicalize_path(worktree_root).map_err(|e| {
            AcddError::new(
                ErrorCode::GuardIsolationUnavailable,
                format!("failed to canonicalize worktree root: {e}"),
            )
        })?;
        check_git_entry_no_symlinks(&root).map_err(|e| {
            AcddError::new(
                ErrorCode::GuardIsolationUnavailable,
                format!("refusing unsafe worktree .git entry: {e}"),
            )
        })?;
        let git_entry = classify_git_entry(&root)?;
        let home = match std::env::var_os("HOME")
            .map(PathBuf::from)
            .filter(|p| p.is_absolute())
        {
            Some(p) => match canonicalize_path(&p) {
                Ok(c) => Some(c),
                Err(e) if e.kind() == ErrorKind::NotFound => Some(p),
                Err(e) => {
                    return Err(isolation_err(format!(
                        "failed to canonicalize HOME '{}': {e}",
                        p.display()
                    )));
                }
            },
            None => None,
        };
        let rustup_env = std::env::var_os("RUSTUP_HOME");
        let cargo_env = std::env::var_os("CARGO_HOME");
        let mut denied_paths = default_denied_paths(&root, home.as_deref(), cargo_env.as_deref())?;
        let mut overmounts = Vec::new();
        if !matches!(git_entry, SandboxGitEntryKind::Absent) {
            push_overmount(&mut overmounts, root.join(".git"))?;
        }
        if let SandboxGitEntryKind::LinkedGitFile { ref gitdir } = git_entry {
            push_overmount(&mut overmounts, gitdir.clone())?;
        }
        collect_workspace_secrets(&root, &mut denied_paths, &mut overmounts)?;
        canonicalize_and_mount_denied(&mut denied_paths, &mut overmounts)?;
        let ro_toolchain_prefixes = resolve_toolchain_prefixes(
            home.as_deref(),
            rustup_env.as_deref(),
            cargo_env.as_deref(),
        )?;
        Ok(Self {
            worktree_root: root,
            enforcement,
            network: SandboxNetworkMode::None,
            taint,
            resource_limits: SandboxResourceLimits::default(),
            ro_toolchain_prefixes,
            exclusions: SandboxExclusions {
                git_entry,
                denied_paths,
                overmount_targets: overmounts,
            },
            env_allowlist: Vec::new(),
        })
    }

    /// Validate `self.enforcement` against probed kernel capabilities (fail-closed on `Required`).
    pub(crate) fn validate_against(
        &self,
        caps: &SandboxCapabilities,
    ) -> Result<SandboxValidation, AcddError> {
        let mut gaps = Vec::new();
        match caps.os {
            ProbeOs::Linux => {
                if caps.landlock_abi == LandlockAbiVersion::Unsupported {
                    gaps.push("Landlock ABI unsupported".to_owned());
                }
                if caps.userns != UserNsStatus::Available {
                    gaps.push(format!("user namespaces unavailable ({:?})", caps.userns));
                }
                if caps.seccomp != SeccompStatus::Available {
                    gaps.push("seccomp-BPF unavailable".to_owned());
                }
            }
            ProbeOs::Macos => {
                if caps.seatbelt != SeatbeltStatus::Available {
                    gaps.push("macOS /usr/bin/sandbox-exec unavailable".to_owned());
                }
            }
            #[cfg(not(any(target_os = "linux", target_os = "macos")))]
            ProbeOs::Other => gaps.push("unsupported OS sandbox platform".to_owned()),
        }
        if gaps.is_empty() {
            return Ok(SandboxValidation::Enforced);
        }
        match self.enforcement {
            SandboxEnforcement::Advisory => Ok(SandboxValidation::AdvisoryDegraded(gaps)),
            SandboxEnforcement::Required => {
                let mut err = AcddError::new(
                    ErrorCode::GuardIsolationUnavailable,
                    format!(
                        "required sandbox isolation unavailable: {}",
                        gaps.join("; ")
                    ),
                );
                if !caps.hints.is_empty() {
                    err = err.with_hint(caps.hints.join(" | "));
                }
                Err(err)
            }
        }
    }
}

fn isolation_err(msg: impl Into<String>) -> AcddError {
    AcddError::new(ErrorCode::GuardIsolationUnavailable, msg)
}

fn push_overmount(overmounts: &mut Vec<PathBuf>, path: PathBuf) -> Result<(), AcddError> {
    if overmounts.contains(&path) {
        return Ok(());
    }
    if overmounts.len() >= MAX_OVERMOUNT_TARGETS {
        return Err(isolation_err(format!(
            "sandbox over-mount target count exceeds MAX_OVERMOUNT_TARGETS ({MAX_OVERMOUNT_TARGETS})"
        )));
    }
    overmounts.push(path);
    Ok(())
}

fn classify_git_entry(root: &Path) -> Result<SandboxGitEntryKind, AcddError> {
    let git_path = root.join(".git");
    let meta = match fs::symlink_metadata(&git_path) {
        Ok(m) => m,
        Err(e) if e.kind() == ErrorKind::NotFound => return Ok(SandboxGitEntryKind::Absent),
        Err(e) => return Err(isolation_err(format!("failed to inspect .git entry: {e}"))),
    };
    if meta.file_type().is_symlink() {
        return Err(isolation_err("refusing symlinked .git entry"));
    }
    if meta.file_type().is_dir() {
        return Ok(SandboxGitEntryKind::Directory);
    }
    if !meta.file_type().is_file() {
        return Err(isolation_err(
            "unexpected non-file, non-directory .git entry",
        ));
    }
    // Delegate gitfile parsing to the canonical Git owner (scrubbed env, no duplicate parser).
    let output = run_git_raw(
        root,
        &["rev-parse", "--path-format=absolute", "--git-dir"],
        None,
        &[],
        None,
    )
    .map_err(|e| isolation_err(format!("failed to resolve linked .git entry via git: {e}")))?;
    if !output.status.success() {
        return Err(isolation_err(format!(
            "linked .git file rejected by git: {}",
            String::from_utf8_lossy(&output.stderr).trim()
        )));
    }
    let trimmed = output
        .stdout
        .strip_suffix(b"\r\n")
        .or_else(|| output.stdout.strip_suffix(b"\n"))
        .unwrap_or(&output.stdout);
    if trimmed.is_empty() {
        return Err(isolation_err(
            "git returned empty path for linked .git file",
        ));
    }
    #[cfg(unix)]
    let raw_path = {
        use std::os::unix::ffi::OsStrExt;
        PathBuf::from(OsStr::from_bytes(trimmed))
    };
    #[cfg(not(unix))]
    let raw_path = PathBuf::from(
        std::str::from_utf8(trimmed)
            .map_err(|e| isolation_err(format!("non-UTF-8 gitdir path: {e}")))?,
    );
    let gitdir = canonicalize_path(&raw_path)
        .map_err(|e| isolation_err(format!("failed to canonicalize linked gitdir: {e}")))?;
    Ok(SandboxGitEntryKind::LinkedGitFile { gitdir })
}

fn collect_workspace_secrets(
    root: &Path,
    denied_paths: &mut Vec<PathBuf>,
    overmounts: &mut Vec<PathBuf>,
) -> Result<(), AcddError> {
    let adapter = Adapter::default();
    let case_insensitive = is_case_insensitive_volume(root);
    let builtin = PathPatterns::builtin_sensitive(case_insensitive)
        .map_err(|e| isolation_err(format!("failed to compile built-in sensitive policy: {e}")))?;
    let custom = PathPatterns::gitignore(&adapter.sensitive, case_insensitive)
        .map_err(|e| isolation_err(format!("failed to compile adapter sensitive policy: {e}")))?;
    // Prune only top-level `<root>/.git` (already isolated as a whole), never nested `.git` dirs.
    for entry in
        try_all_entries_unignored(root, true, |depth, name| !(depth == 1 && name == ".git"))
    {
        let entry_path = entry
            .map_err(|e| isolation_err(format!("incomplete workspace secret discovery: {e}")))?;
        let rel = entry_path
            .strip_prefix(root)
            .map_err(|e| isolation_err(format!("secret discovery path escaped worktree: {e}")))?;
        let Some(rel_str) = rel.to_str() else {
            return Err(isolation_err(format!(
                "non-UTF-8 path encountered during secret discovery: {}",
                entry_path.display()
            )));
        };
        if builtin.check_sensitive_rel(rel_str).is_err()
            || custom.check_sensitive_rel(rel_str).is_err()
        {
            let meta = fs::symlink_metadata(&entry_path).map_err(|e| {
                isolation_err(format!(
                    "failed to inspect discovered sensitive path '{}': {e}",
                    entry_path.display()
                ))
            })?;
            if meta.file_type().is_symlink() {
                return Err(isolation_err(format!(
                    "refusing symlinked sensitive path '{}'",
                    entry_path.display()
                )));
            }
            let path = canonicalize_path(&entry_path).map_err(|e| {
                isolation_err(format!(
                    "failed to canonicalize discovered secret path '{}': {e}",
                    entry_path.display()
                ))
            })?;
            if !denied_paths.contains(&path) {
                denied_paths.push(path.clone());
            }
            push_overmount(overmounts, path)?;
        }
    }
    Ok(())
}

fn canonicalize_and_mount_denied(
    denied_paths: &mut [PathBuf],
    overmounts: &mut Vec<PathBuf>,
) -> Result<(), AcddError> {
    for path in denied_paths.iter_mut() {
        match fs::symlink_metadata(&*path) {
            Ok(_) => {
                let canon = canonicalize_path(path).map_err(|e| {
                    isolation_err(format!(
                        "failed to canonicalize denied path '{}': {e}",
                        path.display()
                    ))
                })?;
                *path = canon.clone();
                push_overmount(overmounts, canon)?;
            }
            Err(e) if e.kind() == ErrorKind::NotFound => {}
            Err(e) => {
                return Err(isolation_err(format!(
                    "failed to inspect denied path '{}': {e}",
                    path.display()
                )));
            }
        }
    }
    Ok(())
}

/// Resolve effective `(RUSTUP_HOME, CARGO_HOME)` from explicit env vars or `HOME` fallbacks.
pub(crate) fn effective_toolchain_homes(
    home: Option<&Path>,
    rustup_home: Option<&OsStr>,
    cargo_home: Option<&OsStr>,
) -> (Option<PathBuf>, Option<PathBuf>) {
    let rustup = rustup_home
        .map(PathBuf::from)
        .filter(|p| p.is_absolute())
        .or_else(|| home.map(|h| h.join(".rustup")));
    let cargo = cargo_home
        .map(PathBuf::from)
        .filter(|p| p.is_absolute())
        .or_else(|| home.map(|h| h.join(".cargo")));
    (rustup, cargo)
}

fn deny_cargo_credentials(cargo_dir: &Path, denied: &mut Vec<PathBuf>) -> Result<(), AcddError> {
    match fs::read_dir(cargo_dir) {
        Ok(entries) => {
            for entry in entries {
                let entry = entry.map_err(|e| {
                    isolation_err(format!(
                        "failed to read cargo directory '{}': {e}",
                        cargo_dir.display()
                    ))
                })?;
                if entry
                    .file_name()
                    .to_string_lossy()
                    .starts_with("credentials")
                    && !denied.contains(&entry.path())
                {
                    denied.push(entry.path());
                }
            }
        }
        Err(e) if e.kind() == ErrorKind::NotFound => {}
        Err(e) => {
            return Err(isolation_err(format!(
                "failed to inspect cargo directory '{}': {e}",
                cargo_dir.display()
            )));
        }
    }
    Ok(())
}

fn default_denied_paths(
    root: &Path,
    home: Option<&Path>,
    cargo_home: Option<&OsStr>,
) -> Result<Vec<PathBuf>, AcddError> {
    let mut denied = vec![
        root.join(".acdd/state.sqlite"),
        root.join(".acdd/state.sqlite-wal"),
        root.join(".acdd/state.sqlite-shm"),
        root.join(".acdd/run"),
    ];
    if let Some(h) = home {
        for rel in [".acdd", ".ssh", ".aws", ".gnupg"] {
            denied.push(h.join(rel));
        }
        deny_cargo_credentials(&h.join(".cargo"), &mut denied)?;
    }
    let (_, effective_cargo) = effective_toolchain_homes(home, None, cargo_home);
    if let Some(cargo_dir) = effective_cargo {
        deny_cargo_credentials(&cargo_dir, &mut denied)?;
    }
    Ok(denied)
}

fn resolve_toolchain_prefixes(
    home: Option<&Path>,
    rustup_home: Option<&OsStr>,
    cargo_home: Option<&OsStr>,
) -> Result<Vec<PathBuf>, AcddError> {
    let mut candidates = Vec::new();
    let (rustup, cargo) = effective_toolchain_homes(home, rustup_home, cargo_home);
    if let Some(rustup) = rustup {
        candidates.push(rustup);
    }
    if let Some(cargo) = cargo {
        candidates.push(cargo.join("bin"));
        candidates.push(cargo.join("registry"));
        let config_toml = cargo.join("config.toml");
        if config_toml.is_file() {
            candidates.push(config_toml);
        }
    }
    let mut out = Vec::new();
    for cand in candidates {
        match canonicalize_path(&cand) {
            Ok(canon) => {
                let exposes_home = home.is_some_and(|h| canon == h || h.starts_with(&canon));
                if (canon.is_dir() || canon.is_file()) && !exposes_home && !out.contains(&canon) {
                    out.push(canon);
                }
            }
            Err(e) if e.kind() == ErrorKind::NotFound => {}
            Err(e) => {
                return Err(isolation_err(format!(
                    "failed to canonicalize toolchain prefix '{}': {e}",
                    cand.display()
                )));
            }
        }
    }
    Ok(out)
}

const DEFAULT_ENV_ALLOWLIST: &[&str] = &[
    "PATH",
    "HOME",
    "TMPDIR",
    "TMP",
    "TEMP",
    "USER",
    "LOGNAME",
    "SHELL",
    "LANG",
    "LANGUAGE",
    "TERM",
    "COLORTERM",
    "NO_COLOR",
    "FORCE_COLOR",
    "CLICOLOR",
    "CLICOLOR_FORCE",
    "TZ",
    "RUSTUP_HOME",
    "RUSTUP_TOOLCHAIN",
    "CARGO_HOME",
    "CARGO_TARGET_DIR",
    "CARGO_TERM_COLOR",
    "CARGO_NET_OFFLINE",
    "CARGO_BUILD_JOBS",
    "RUSTC",
    "RUSTC_WRAPPER",
    "RUSTFLAGS",
    "RUSTDOCFLAGS",
    "RUST_BACKTRACE",
    "RUST_LOG",
    "CC",
    "CXX",
    "AR",
    "LD",
    "CFLAGS",
    "CXXFLAGS",
    "LDFLAGS",
];

fn is_default_allowed_env_key(key: &str) -> bool {
    DEFAULT_ENV_ALLOWLIST.contains(&key) || key.starts_with("LC_")
}

/// Keep only UTF-8 environment variables on the default safe allowlist or explicit `allowlist`.
pub(crate) fn scrub_env(
    host_env: &[(OsString, OsString)],
    allowlist: &[String],
) -> Vec<(String, String)> {
    host_env
        .iter()
        .filter_map(|(k, v)| {
            let key = k.to_str()?;
            let val = v.to_str()?;
            if is_default_allowed_env_key(key) || allowlist.iter().any(|a| a == key) {
                Some((key.to_owned(), val.to_owned()))
            } else {
                None
            }
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::sandbox::probe::{classify_probe_facts, RawProbeFacts};

    fn policy(enforcement: SandboxEnforcement) -> SandboxPolicy {
        SandboxPolicy {
            worktree_root: PathBuf::from("/repo"),
            enforcement,
            network: SandboxNetworkMode::None,
            taint: TaintClass::Trusted,
            resource_limits: SandboxResourceLimits::default(),
            ro_toolchain_prefixes: Vec::new(),
            exclusions: SandboxExclusions {
                git_entry: SandboxGitEntryKind::Absent,
                denied_paths: Vec::new(),
                overmount_targets: Vec::new(),
            },
            env_allowlist: Vec::new(),
        }
    }

    #[test]
    fn validate_against_matrix() {
        use LandlockAbiVersion::{Unsupported as NoAbi, V1, V2, V3, V4};
        use ProbeOs::{Linux, Macos};
        use SandboxEnforcement::{Advisory, Required};
        use UserNsStatus::{Available as NsOk, RestrictedByAppArmor as NsAa, Unavailable as NsNo};
        let cases = [
            (Linux, V1, NsOk, true, false, Required, true, false),
            (Linux, V2, NsOk, true, false, Required, true, false),
            (Linux, V3, NsOk, true, false, Required, true, false),
            (Linux, V4, NsOk, true, false, Required, true, false),
            (Linux, NoAbi, NsOk, true, false, Required, false, false),
            (Linux, V4, NsAa, true, false, Required, false, false),
            (Linux, V4, NsAa, true, false, Advisory, true, true),
            (Linux, V4, NsOk, false, false, Required, false, false),
            (Linux, V4, NsOk, false, false, Advisory, true, true),
            (Macos, NoAbi, NsNo, false, true, Required, true, false),
            (Macos, NoAbi, NsNo, false, false, Required, false, false),
        ];
        for (os, abi, userns, seccomp, seatbelt, enf, ok, degraded) in cases {
            let caps = classify_probe_facts(&RawProbeFacts {
                os,
                landlock_abi: abi,
                userns,
                seccomp_ok: seccomp,
                seatbelt_usable: seatbelt,
            });
            let res = policy(enf).validate_against(&caps);
            assert_eq!(res.is_ok(), ok, "{caps:?}");
            if ok {
                match res.unwrap() {
                    SandboxValidation::Enforced => assert!(!degraded, "{caps:?}"),
                    SandboxValidation::AdvisoryDegraded(gaps) => {
                        assert!(degraded && !gaps.is_empty(), "{caps:?}");
                    }
                }
            } else {
                assert_eq!(
                    res.unwrap_err().code,
                    ErrorCode::GuardIsolationUnavailable,
                    "{caps:?}"
                );
            }
        }
    }

    #[test]
    fn scrub_env_and_overmount_cap() {
        #[cfg(unix)]
        let non_utf8 = {
            use std::os::unix::ffi::OsStringExt;
            (OsString::from_vec(vec![0xff]), OsString::from("bad"))
        };
        let mut env = vec![
            (OsString::from("PATH"), OsString::from("/usr/bin")),
            (OsString::from("ANTHROPIC_API_KEY"), OsString::from("s1")),
            (OsString::from("OPENAI_API_KEY"), OsString::from("s2")),
            (OsString::from("GEMINI_API_KEY"), OsString::from("s3")),
            (
                OsString::from("AWS_SECRET_ACCESS_KEY"),
                OsString::from("s4"),
            ),
            (OsString::from("GITHUB_TOKEN"), OsString::from("s5")),
            (OsString::from("SSH_AUTH_SOCK"), OsString::from("s6")),
            (OsString::from("ACDD_RUN"), OsString::from("r1")),
            (OsString::from("ACDD_HOOKS"), OsString::from("off")),
            (
                OsString::from("FAKE_DATABASE_URL"),
                OsString::from("postgres://u:p@h/db"),
            ),
            (
                OsString::from("XDG_RUNTIME_DIR"),
                OsString::from("/run/user/1000"),
            ),
            (
                OsString::from("DBUS_SESSION_BUS_ADDRESS"),
                OsString::from("unix:path=/run/user/1000/bus"),
            ),
            (OsString::from("CARGO_REGISTRY_TOKEN"), OsString::from("t1")),
            (OsString::from("LC_ALL"), OsString::from("C.UTF-8")),
            (OsString::from("CARGO_NET_OFFLINE"), OsString::from("true")),
        ];
        #[cfg(unix)]
        env.push(non_utf8);
        let kept = scrub_env(&env, &[]);
        assert_eq!(
            kept,
            vec![
                ("PATH".to_owned(), "/usr/bin".to_owned()),
                ("LC_ALL".to_owned(), "C.UTF-8".to_owned()),
                ("CARGO_NET_OFFLINE".to_owned(), "true".to_owned()),
            ]
        );
        assert_eq!(
            scrub_env(&env, &["PATH".to_owned(), "GITHUB_TOKEN".to_owned()]).len(),
            4
        );
        let mut overmounts = Vec::new();
        for i in 0..MAX_OVERMOUNT_TARGETS {
            push_overmount(&mut overmounts, PathBuf::from(format!("/x/{i}"))).unwrap();
        }
        assert_eq!(
            push_overmount(&mut overmounts, PathBuf::from("/x/overflow"))
                .unwrap_err()
                .code,
            ErrorCode::GuardIsolationUnavailable
        );
        assert!(resolve_toolchain_prefixes(
            Some(Path::new("/home/user")),
            Some(OsStr::new("relative/rustup")),
            Some(OsStr::new("/home/user")),
        )
        .unwrap()
        .is_empty());
        assert!(SandboxResourceLimits::default().timeout_ms > 0);
    }
}
