//! Git-style sibling binary delegation for `cas`, `gw`, `up`, `workspace`, `memory`, and `ui`.

use acdd_core::errors::{AcddError, ErrorCode};
use clap::Subcommand;
use std::path::{Path, PathBuf};
use std::process::Command as ProcessCommand;

/// Flattened delegation subcommands forwarded to sibling workspace binaries.
#[derive(Subcommand, Debug)]
pub enum DelegateCommand {
    /// Delegate to sibling binary `acdd-cas`.
    #[command(disable_help_flag = true, disable_version_flag = true)]
    Cas {
        /// Raw arguments forwarded verbatim to `acdd-cas`.
        #[arg(trailing_var_arg = true, allow_hyphen_values = true)]
        args: Vec<String>,
    },
    /// Delegate to sibling binary `acdd-gw`.
    #[command(disable_help_flag = true, disable_version_flag = true)]
    Gw {
        /// Raw arguments forwarded verbatim to `acdd-gw`.
        #[arg(trailing_var_arg = true, allow_hyphen_values = true)]
        args: Vec<String>,
    },
    /// Delegate `up` to sibling binary `acdd-gw`.
    #[command(disable_help_flag = true, disable_version_flag = true)]
    Up {
        /// Raw arguments forwarded to `acdd-gw up`.
        #[arg(trailing_var_arg = true, allow_hyphen_values = true)]
        args: Vec<String>,
    },
    /// Delegate `workspace` to sibling binary `acdd-gw`.
    #[command(disable_help_flag = true, disable_version_flag = true)]
    Workspace {
        /// Raw arguments forwarded to `acdd-gw workspace`.
        #[arg(trailing_var_arg = true, allow_hyphen_values = true)]
        args: Vec<String>,
    },
    /// Delegate `memory` to sibling binary `acdd-gw`.
    #[command(disable_help_flag = true, disable_version_flag = true)]
    Memory {
        /// Raw arguments forwarded to `acdd-gw memory`.
        #[arg(trailing_var_arg = true, allow_hyphen_values = true)]
        args: Vec<String>,
    },
    /// Delegate to sibling binary `acdd-ui`.
    #[command(disable_help_flag = true, disable_version_flag = true)]
    Ui {
        /// Raw arguments forwarded verbatim to `acdd-ui`.
        #[arg(trailing_var_arg = true, allow_hyphen_values = true)]
        args: Vec<String>,
    },
}

/// Closed command-to-binary delegation table: `(subcommand, binary, forward_subcommand_name)`.
pub(crate) const DELEGATION_TABLE: &[(&str, &str, bool)] = &[
    ("cas", "acdd-cas", false),
    ("gw", "acdd-gw", false),
    ("up", "acdd-gw", true),
    ("workspace", "acdd-gw", true),
    ("memory", "acdd-gw", true),
    ("ui", "acdd-ui", false),
];

impl DelegateCommand {
    /// Return `(subcommand_name, raw_args)` for this delegated invocation.
    pub(crate) fn parts(&self) -> (&'static str, &[String]) {
        match self {
            Self::Cas { args } => ("cas", args),
            Self::Gw { args } => ("gw", args),
            Self::Up { args } => ("up", args),
            Self::Workspace { args } => ("workspace", args),
            Self::Memory { args } => ("memory", args),
            Self::Ui { args } => ("ui", args),
        }
    }
}

/// Look up the target sibling binary and whether to prepend the subcommand name.
pub(crate) fn lookup_target(subcommand: &str) -> Option<(&'static str, bool)> {
    DELEGATION_TABLE
        .iter()
        .find(|&&(name, _, _)| name == subcommand)
        .map(|&(_, binary, prepend)| (binary, prepend))
}

/// Resolve `binary` beside `current_exe_dir` before searching `path_env`.
pub(crate) fn resolve_sibling_binary(
    binary: &str,
    current_exe_dir: Option<&Path>,
    path_env: Option<&std::ffi::OsStr>,
) -> Result<PathBuf, AcddError> {
    let filename = format!("{binary}{}", std::env::consts::EXE_SUFFIX);
    let has_exec = |candidate: &Path| {
        let Ok(meta) = std::fs::metadata(candidate) else {
            return false;
        };
        if !meta.is_file() {
            return false;
        }
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            meta.permissions().mode() & 0o111 != 0
        }
        #[cfg(not(unix))]
        {
            true
        }
    };
    if let Some(dir) = current_exe_dir.filter(|d| d.is_absolute()) {
        let candidate = dir.join(&filename);
        if has_exec(&candidate) {
            return Ok(candidate);
        }
    }
    if let Some(paths) = path_env {
        for dir in std::env::split_paths(paths) {
            if dir.as_os_str().is_empty() || !dir.is_absolute() {
                continue;
            }
            let candidate = dir.join(&filename);
            if has_exec(&candidate) {
                return Ok(candidate);
            }
        }
    }
    Err(AcddError::new(
        ErrorCode::SiblingBinaryMissing,
        format!("sibling binary '{binary}' was not found beside the current executable or on PATH"),
    )
    .with_hint(format!(
        "install '{filename}' next to `acdd` or ensure it is executable on PATH"
    )))
}

/// Check `argv[1]` against `DELEGATION_TABLE` before Clap parses global flags.
pub(crate) fn try_delegate_from_env() -> Option<anyhow::Result<i32>> {
    let mut args = std::env::args_os();
    let _program = args.next()?;
    let first = args.next()?;
    let subcommand = first.to_str()?;
    lookup_target(subcommand)?;
    let rest: Vec<std::ffi::OsString> = args.collect();
    Some(dispatch_raw(subcommand, &rest))
}

/// Execute a delegated sibling binary with verbatim `OsString` arguments and return its exit code.
pub(crate) fn dispatch_raw(
    subcommand: &str,
    raw_args: &[std::ffi::OsString],
) -> anyhow::Result<i32> {
    let (binary, prepend_subcommand) = lookup_target(subcommand).ok_or_else(|| {
        AcddError::new(
            ErrorCode::SiblingBinaryMissing,
            format!("no sibling binary configured for subcommand '{subcommand}'"),
        )
    })?;
    let current_dir = std::env::current_exe()
        .ok()
        .and_then(|exe| exe.parent().map(Path::to_path_buf));
    let resolved = resolve_sibling_binary(
        binary,
        current_dir.as_deref(),
        std::env::var_os("PATH").as_deref(),
    )?;
    let mut cmd = ProcessCommand::new(&resolved);
    if prepend_subcommand {
        cmd.arg(subcommand);
    }
    cmd.args(raw_args);
    let status = cmd.status().map_err(|err| {
        AcddError::new(
            ErrorCode::SiblingBinaryMissing,
            format!(
                "failed to execute sibling binary '{}': {err}",
                resolved.display()
            ),
        )
    })?;
    #[cfg(unix)]
    {
        use std::os::unix::process::ExitStatusExt;
        Ok(status
            .code()
            .or_else(|| status.signal().map(|sig| 128 + sig))
            .unwrap_or(1))
    }
    #[cfg(not(unix))]
    {
        Ok(status.code().unwrap_or(1))
    }
}

/// Execute a parsed [`DelegateCommand`] via [`dispatch_raw`].
pub(crate) fn dispatch(command: &DelegateCommand) -> anyhow::Result<i32> {
    let (subcommand, raw_args) = command.parts();
    let os_args: Vec<std::ffi::OsString> = raw_args.iter().map(std::ffi::OsString::from).collect();
    dispatch_raw(subcommand, &os_args)
}
