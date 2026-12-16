use super::Workspace;
use std::{
    ffi::OsString,
    process::{Command, ExitStatus, Output},
};

#[cfg(unix)]
fn exit_status_from_code(code: i32) -> ExitStatus {
    use std::os::unix::process::ExitStatusExt;
    ExitStatus::from_raw(code << 8)
}

#[cfg(windows)]
fn exit_status_from_code(code: i32) -> ExitStatus {
    use std::os::windows::process::ExitStatusExt;
    ExitStatus::from_raw(code as u32)
}

fn run_in_process_blocking(argv: &[&str]) -> Output {
    static CLI_RUNTIME: std::sync::OnceLock<tokio::runtime::Runtime> = std::sync::OnceLock::new();
    let runtime = CLI_RUNTIME.get_or_init(|| {
        tokio::runtime::Builder::new_multi_thread()
            .worker_threads(1)
            .enable_all()
            .build()
            .expect("build tokio runtime for in-process CLI")
    });
    let mut stdout = Vec::new();
    let result = runtime.block_on(contextunity_acdd::cli::run_argv_with_writer(
        argv,
        &mut stdout,
    ));
    match result {
        Ok(()) => Output {
            status: exit_status_from_code(0),
            stdout,
            stderr: Vec::new(),
        },
        Err(error) => {
            if let Some(clap_error) = error.downcast_ref::<clap::Error>() {
                let code = clap_error.exit_code();
                let rendered = clap_error.to_string().into_bytes();
                let (out, err) = if clap_error.use_stderr() {
                    (stdout, rendered)
                } else {
                    (rendered, Vec::new())
                };
                Output {
                    status: exit_status_from_code(code),
                    stdout: out,
                    stderr: err,
                }
            } else if let Some(acdd_error) = acdd_core::errors::AcddError::from_anyhow(&error) {
                Output {
                    status: exit_status_from_code(acdd_error.exit_code()),
                    stdout,
                    stderr: format!("{error:#}\n").into_bytes(),
                }
            } else {
                Output {
                    status: exit_status_from_code(1),
                    stdout,
                    stderr: format!("{error:#}\n").into_bytes(),
                }
            }
        }
    }
}

fn run_in_process(argv: &[&str]) -> Output {
    if tokio::runtime::Handle::try_current().is_ok() {
        std::thread::scope(|scope| {
            scope
                .spawn(|| run_in_process_blocking(argv))
                .join()
                .expect("in-process CLI thread")
        })
    } else {
        run_in_process_blocking(argv)
    }
}

fn has_ambient_acdd_or_git_env() -> bool {
    const AMBIENT_VARS: [&str; 12] = [
        "ACDD_RUN",
        "ACDD_WORKSPACE_ROOT",
        "ACDD_WORKTREE",
        "ACDD_STATE_DB",
        "ACDD_DB",
        "ACDD_CONFIG",
        "ACDD_WORKFLOW",
        "ACDD_EXTRACTION_CACHE_DIR",
        "GIT_DIR",
        "GIT_WORK_TREE",
        "GIT_INDEX_FILE",
        "GIT_COMMON_DIR",
    ];
    AMBIENT_VARS
        .iter()
        .any(|var| std::env::var_os(var).is_some())
}

/// Executes `acdd` against `workspace`, running in-process when the environment is clean
/// and falling back to an env-isolated subprocess when ambient `ACDD_*` or `GIT_*` overrides exist.
pub fn run_cli(workspace: &Workspace, args: &[&str]) -> Output {
    if has_ambient_acdd_or_git_env() {
        return super::isolate_acdd_env(
            Command::new(env!("CARGO_BIN_EXE_acdd"))
                .arg("--root")
                .arg(workspace.root())
                .env(
                    "ACDD_EXTRACTION_CACHE_DIR",
                    workspace.path(".acdd/extraction-cache"),
                )
                .args(args),
        )
        .output()
        .expect("could not run acdd");
    }
    let root = workspace.root().to_string_lossy().into_owned();
    let mut argv = Vec::with_capacity(args.len() + 3);
    argv.push("acdd");
    argv.push("--root");
    argv.push(&root);
    argv.extend_from_slice(args);
    run_in_process(&argv)
}

pub fn run_cli_json(workspace: &Workspace, args: &[&str]) -> Output {
    let mut json_args = vec!["--format", "json"];
    json_args.extend_from_slice(args);
    run_cli(workspace, &json_args)
}

/// Executes `acdd` with an explicit root flag and `&[&str]` arguments,
/// using the same clean-env in-process / ambient-env subprocess policy as [`run_cli_args`].
pub fn run_acdd_with_root(root_flag: &str, root: &std::path::Path, args: &[&str]) -> Output {
    let mut full_args = Vec::with_capacity(args.len() + 2);
    full_args.push(OsString::from(root_flag));
    full_args.push(root.as_os_str().to_os_string());
    full_args.extend(args.iter().map(OsString::from));
    run_cli_args(&full_args)
}

pub fn run_cli_args(args: &[OsString]) -> Output {
    if !has_ambient_acdd_or_git_env() {
        if let Some(utf8_args) = args
            .iter()
            .map(|arg| arg.to_str())
            .collect::<Option<Vec<_>>>()
        {
            let mut argv = Vec::with_capacity(utf8_args.len() + 1);
            argv.push("acdd");
            argv.extend_from_slice(&utf8_args);
            return run_in_process(&argv);
        }
    }
    super::isolate_acdd_env(Command::new(env!("CARGO_BIN_EXE_acdd")).args(args))
        .output()
        .expect("could not run acdd")
}
