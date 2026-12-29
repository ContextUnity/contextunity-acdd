//! Pure deterministic macOS Seatbelt (SBPL) profile generator and path escaper.

use super::super::policy::{
    SandboxChildOutput, SandboxCommand, SandboxGitEntryKind, SandboxNetworkMode, SandboxPolicy,
};
use acdd_core::errors::{AcddError, ErrorCode};
use std::collections::BTreeSet;
use std::ffi::OsString;
use std::path::Path;

const SYSTEM_READ_SUBPATHS: &[&str] = &[
    "/System",
    "/usr",
    "/bin",
    "/sbin",
    "/Library",
    "/opt/homebrew",
    "/dev",
    "/private/etc",
    "/private/var/select",
    "/private/var/db/dyld",
    "/private/var/db/timezone",
    "/Applications",
];

fn push_subpath_rule(out: &mut String, verb: &str, path: &str) {
    out.push_str(verb);
    out.push_str(" (subpath \"");
    out.push_str(path);
    out.push_str("\"))\n");
}

/// Render a deterministic, injection-safe SBPL profile confining `policy`.
///
/// Emits deny-after-allow rules for `<worktree>/.git` (directory or linked gitfile + resolved
/// gitdir), workspace secrets, home credential directories, and `net: none` egress.
pub(crate) fn render_seatbelt_profile(
    policy: &SandboxPolicy,
    scratch_dir: Option<&Path>,
) -> Result<String, AcddError> {
    let worktree = normalize_and_escape(&policy.worktree_root, "worktree_root")?;
    let target = normalize_and_escape(&policy.worktree_root.join("target"), "target")?;

    let mut out = String::with_capacity(2048);
    out.push_str("(version 1)\n(deny default)\n");
    out.push_str("(allow process-exec)\n(allow process-fork)\n");
    out.push_str("(allow signal (target same-sandbox))\n");
    out.push_str("(allow sysctl-read)\n(allow mach-lookup)\n(allow ipc-posix-shm)\n");
    out.push_str("(allow file-ioctl)\n(allow file-read-metadata)\n");
    out.push_str("(allow file-read* (literal \"/\"))\n");

    match policy.network {
        SandboxNetworkMode::None => out.push_str("(deny network*)\n"),
    }

    for sys in SYSTEM_READ_SUBPATHS {
        push_subpath_rule(&mut out, "(allow file-read*", sys);
    }
    let mut ro_prefixes = BTreeSet::new();
    for prefix in &policy.ro_toolchain_prefixes {
        ro_prefixes.insert(normalize_and_escape(prefix, "ro_toolchain_prefix")?);
    }
    for escaped in ro_prefixes {
        push_subpath_rule(&mut out, "(allow file-read*", &escaped);
    }

    push_subpath_rule(&mut out, "(allow file-read* file-write*", &worktree);
    push_subpath_rule(&mut out, "(allow file-read* file-write*", &target);
    if let Some(scratch) = scratch_dir {
        let escaped = normalize_and_escape(scratch, "scratch_dir")?;
        push_subpath_rule(&mut out, "(allow file-read* file-write*", &escaped);
    }
    out.push_str("(allow file-write* (literal \"/dev/null\") (literal \"/dev/zero\"))\n");

    // Deny-after-allow (SBPL last-match-wins) for `.git` and every sensitive path.
    let mut denied = BTreeSet::new();
    denied.insert(normalize_and_escape(
        &policy.worktree_root.join(".git"),
        "worktree .git",
    )?);
    if let SandboxGitEntryKind::LinkedGitFile { ref gitdir } = policy.exclusions.git_entry {
        denied.insert(normalize_and_escape(gitdir, "linked gitdir")?);
    }
    for path in &policy.exclusions.denied_paths {
        denied.insert(normalize_and_escape(path, "denied_path")?);
    }
    for escaped in denied {
        out.push_str("(deny file-read* file-write* (literal \"");
        out.push_str(&escaped);
        out.push_str("\") (subpath \"");
        out.push_str(&escaped);
        out.push_str("\"))\n");
    }

    out.push_str(
        "(deny file-read* file-write* (regex #\"/\\.env(\\.[^/]+)?$\"))\n\
         (deny file-read* file-write* (regex #\"/\\.acdd/state\\.sqlite(-wal|-shm|-journal)?$\"))\n\
         (deny file-read* file-write* (regex #\"/\\.acdd/run(/|$)\"))\n\
         (deny file-read* file-write* (regex #\"/\\.cargo/credentials[^/]*$\"))\n\
         (deny file-read* file-write* (regex #\"/\\.ssh(/|$)\"))\n",
    );

    Ok(out)
}

/// Canonicalize macOS `/var`, `/tmp`, and `/etc` prefixes and escape for SBPL double-quoted strings.
fn normalize_and_escape(path: &Path, label: &str) -> Result<String, AcddError> {
    let raw = path.to_str().ok_or_else(|| {
        AcddError::new(
            ErrorCode::GuardIsolationUnavailable,
            format!("non-UTF-8 sandbox path for {label}: {}", path.display()),
        )
    })?;
    if raw.is_empty() || !raw.starts_with('/') {
        return Err(AcddError::new(
            ErrorCode::GuardIsolationUnavailable,
            format!("sandbox path for {label} must be absolute: '{raw}'"),
        ));
    }
    if raw.bytes().any(|b| b < 0x20 || b == 0x7f) {
        return Err(AcddError::new(
            ErrorCode::GuardIsolationUnavailable,
            format!("sandbox path for {label} contains forbidden control character"),
        ));
    }
    let normalized = normalize_macos_root(raw);
    let mut escaped = String::with_capacity(normalized.len());
    for ch in normalized.chars() {
        match ch {
            '\\' => escaped.push_str("\\\\"),
            '"' => escaped.push_str("\\\""),
            other => escaped.push(other),
        }
    }
    Ok(escaped)
}

fn normalize_macos_root(raw: &str) -> String {
    let trimmed = if raw.len() > 1 {
        raw.trim_end_matches('/')
    } else {
        raw
    };
    let trimmed = if trimmed.is_empty() { "/" } else { trimmed };
    for prefix in ["/var", "/tmp", "/etc"] {
        if trimmed == prefix {
            return format!("/private{trimmed}");
        }
        if let Some(rest) = trimmed.strip_prefix(prefix) {
            if rest.starts_with('/') {
                return format!("/private{trimmed}");
            }
        }
    }
    trimmed.to_owned()
}

/// Build `/usr/bin/sandbox-exec` argv with an explicit `--` option terminator.
pub(crate) fn build_sandbox_exec_args(profile_path: &Path, cmd: &SandboxCommand) -> Vec<OsString> {
    let mut args = Vec::with_capacity(cmd.args.len() + 4);
    args.push(OsString::from("-f"));
    args.push(profile_path.as_os_str().to_owned());
    args.push(OsString::from("--"));
    args.push(OsString::from(&cmd.program));
    args.extend(cmd.args.iter().map(OsString::from));
    args
}

/// Distinguish `/usr/bin/sandbox-exec` initialization failures from a child process exit status.
pub(crate) fn classify_sandbox_exec_outcome(
    exit_code: i32,
    stderr_text: &str,
) -> Result<SandboxChildOutput, AcddError> {
    if exit_code != 0 && stderr_text.trim_start().starts_with("sandbox-exec:") {
        return Err(AcddError::new(
            ErrorCode::GuardIsolationUnavailable,
            format!(
                "sandbox-exec failed to initialize profile (exit {exit_code}): {}",
                stderr_text.trim()
            ),
        ));
    }
    Ok(SandboxChildOutput { exit_code })
}
