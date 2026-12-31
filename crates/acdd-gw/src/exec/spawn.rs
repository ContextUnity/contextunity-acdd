//! Confined subprocess launcher (`env_clear`, allowlist, per-child secrets, `setpgid`).

use acdd_core::errors::{AcddError, ErrorCode};
use std::collections::BTreeMap;
use std::process::{Child, Command, Stdio};
use zeroize::Zeroizing;

const BASE_ENV: &[&str] = &[
    "PATH",
    "HOME",
    "USER",
    "LOGNAME",
    "LANG",
    "LC_ALL",
    "TERM",
    "TMPDIR",
    "XDG_RUNTIME_DIR",
    "XDG_CONFIG_HOME",
    "XDG_DATA_HOME",
    "GNUPGHOME",
    "PASSWORD_STORE_DIR",
];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum StdioMode {
    Inherited,
    Piped,
}

pub(crate) fn spawn_with_secrets(
    program: &str,
    args: &[String],
    secrets: &BTreeMap<String, Zeroizing<String>>,
    stdio: StdioMode,
) -> Result<Child, AcddError> {
    let mut cmd = Command::new(program);
    cmd.args(args).env_clear();
    for &k in BASE_ENV {
        if let Some(v) = std::env::var_os(k) {
            cmd.env(k, v);
        }
    }
    for (k, v) in secrets {
        cmd.env(k, v.as_str());
    }
    let mk = || match stdio {
        StdioMode::Inherited => Stdio::inherit(),
        StdioMode::Piped => Stdio::piped(),
    };
    cmd.stdin(mk()).stdout(mk()).stderr(mk());
    #[cfg(unix)]
    {
        use std::os::unix::process::CommandExt;
        // SAFETY: `setpgid(0, 0)` is async-signal-safe and isolates child pgrp.
        unsafe {
            cmd.pre_exec(|| match libc::setpgid(0, 0) {
                0 => Ok(()),
                _ => Err(std::io::Error::last_os_error()),
            });
        }
    }
    cmd.spawn().map_err(|e| {
        AcddError::new(
            ErrorCode::GuardIsolationUnavailable,
            format!("spawn '{program}': {e}"),
        )
    })
}
