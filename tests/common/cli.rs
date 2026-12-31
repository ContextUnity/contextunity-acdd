use super::Workspace;
use std::{
    ffi::OsString,
    path::{Path, PathBuf},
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
        let workers = std::thread::available_parallelism().map_or(4, |n| n.get().clamp(2, 6));
        tokio::runtime::Builder::new_multi_thread()
            .worker_threads(workers)
            .enable_all()
            .build()
            .expect("build tokio runtime for in-process CLI")
    });
    let mut stdout = Vec::new();
    let (status, out, stderr) =
        match runtime.block_on(acdd::cli::run_argv_with_writer(argv, &mut stdout)) {
            Ok(()) => (exit_status_from_code(0), stdout, Vec::new()),
            Err(error) => {
                if let Some(clap_err) = error.downcast_ref::<clap::Error>() {
                    let msg = clap_err.to_string().into_bytes();
                    let (out, err) = if clap_err.use_stderr() {
                        (stdout, msg)
                    } else {
                        (msg, Vec::new())
                    };
                    (exit_status_from_code(clap_err.exit_code()), out, err)
                } else {
                    let code = error
                        .chain()
                        .find_map(|cause| cause.downcast_ref::<acdd_core::errors::AcddError>())
                        .map_or(1, |err| err.exit_code());
                    (
                        exit_status_from_code(code),
                        stdout,
                        format!("{error:#}\n").into_bytes(),
                    )
                }
            }
        };
    Output {
        status,
        stdout: out,
        stderr,
    }
}

fn run_in_process(argv: &[&str]) -> Output {
    if tokio::runtime::Handle::try_current().is_ok() {
        std::thread::scope(|s| s.spawn(|| run_in_process_blocking(argv)).join().unwrap())
    } else {
        run_in_process_blocking(argv)
    }
}

fn has_ambient_acdd_or_git_env() -> bool {
    [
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
    ]
    .iter()
    .any(|var| std::env::var_os(var).is_some())
}

fn parse_cli_invocation<'a>(args: &[&'a str]) -> (Option<&'a str>, bool, Vec<&'a str>) {
    let (mut root, mut custom, mut pos, mut i) = (None, false, Vec::new(), 0);
    while i < args.len() {
        let arg = args[i];
        if arg == "--" {
            pos.extend_from_slice(&args[i + 1..]);
            break;
        }
        if matches!(arg, "-C" | "--root") {
            root = args.get(i + 1).copied();
            i += 2;
        } else if let Some(val) = arg.strip_prefix("--root=") {
            root = Some(val);
            i += 1;
        } else if matches!(arg, "--db" | "--config") {
            custom = true;
            i += 2;
        } else if arg.starts_with("--db=") || arg.starts_with("--config=") {
            custom = true;
            i += 1;
        } else if matches!(arg, "--state-db" | "--workflow" | "--format") {
            i += 2;
        } else {
            if !arg.starts_with('-') {
                pos.push(arg);
            }
            i += 1;
        }
    }
    (root, custom, pos)
}

fn codemap_is_readonly_matched(root: &Path) -> bool {
    let db = acdd_core::config::resolve_code_db_path(root, None);
    let Ok(session) =
        acdd_code::reader::codemap::LockedCodeMapSession::open_strict_readonly_snapshot(
            &db, root, None,
        )
    else {
        return false;
    };
    let reader = session.reader();
    let Ok(algorithm) = reader.metadata_value("commitment_algorithm") else {
        return false;
    };
    if algorithm != acdd_code::store::commitments::ALGORITHM {
        return false;
    }
    let config = root.join(acdd_core::config::ACDD_CONFIG_FILE);
    let selected_config = config.is_file().then_some(config.as_path());
    let (Ok(selected), Ok(persisted)) = (
        acdd_code::scanner::load_adapter_with_lint(root, selected_config),
        reader.read_policy(root),
    ) else {
        return false;
    };
    selected.digest == persisted.digest
        && selected.adapter_path == persisted.adapter_path
        && selected.linked_workspaces == persisted.linked_workspaces
}

fn is_delta_read_mode(args: &[&str]) -> bool {
    args.windows(2).any(|w| w == ["--mode", "delta"]) || args.contains(&"--mode=delta")
}

/// Returns `true` when in-process `run_argv_with_writer` would discard `Ok(Some(code))` (`exec`)
/// or could invoke `default_cache_root()` (leaking extraction caches into `$XDG_CACHE_HOME`).
fn requires_subprocess_isolation(args: &[&str], workspace_root: Option<&Path>) -> bool {
    let (root, custom_db_or_config, pos) = parse_cli_invocation(args);
    let effective_root = root.map(Path::new).or(workspace_root);
    match pos.first().copied() {
        None | Some("exec" | "build" | "delta" | "serve") => true,
        Some("docs") if pos.get(1).copied() == Some("check") => false,
        Some("lint")
            if args.contains(&"--list-rules")
                || args.contains(&"--live-edit")
                || pos.get(1).copied() == Some("eval") =>
        {
            false
        }
        Some("lint") => true,
        Some("read") if is_delta_read_mode(args) => false,
        Some("read")
            if !custom_db_or_config
                && effective_root.is_some_and(|r| {
                    !acdd_core::config::resolve_code_db_path(r, None).is_file()
                })
                && !args.iter().any(|a| {
                    matches!(
                        *a,
                        "--selector" | "--symbol" | "--mode" | "search" | "outline"
                    ) || ["--selector=", "--symbol=", "--mode="]
                        .iter()
                        .any(|p| a.starts_with(p))
                }) =>
        {
            false
        }
        Some("ast" | "search" | "query" | "read" | "docs" | "analyze") => {
            custom_db_or_config || !effective_root.is_some_and(codemap_is_readonly_matched)
        }
        Some(_) => false,
    }
}

/// Runs the shipped CLI binary in a subprocess with workspace-isolated env and extraction cache.
pub fn run_cli_subprocess(workspace: &Workspace, args: &[&str]) -> Output {
    super::isolate_acdd_env(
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
    .expect("could not run acdd")
}

/// Executes `acdd` against `workspace`, running clean non-cache / matched read-only commands
/// in-process and routing cache-mutating, `exec`, or ambient-env commands to an isolated subprocess.
pub fn run_cli(workspace: &Workspace, args: &[&str]) -> Output {
    if has_ambient_acdd_or_git_env() || requires_subprocess_isolation(args, Some(workspace.root()))
    {
        return run_cli_subprocess(workspace, args);
    }
    let root = workspace.root().to_string_lossy().into_owned();
    let mut argv = vec!["acdd", "--root", &root];
    argv.extend_from_slice(args);
    run_in_process(&argv)
}

pub fn run_cli_json(workspace: &Workspace, args: &[&str]) -> Output {
    let mut json_args = vec!["--format", "json"];
    json_args.extend_from_slice(args);
    run_cli(workspace, &json_args)
}

/// Executes `acdd` with an explicit root flag and `&[&str]` arguments,
/// using the same clean-env in-process / isolated-subprocess policy as [`run_cli_args`].
pub fn run_acdd_with_root(root_flag: &str, root: &Path, args: &[&str]) -> Output {
    let mut full_args = vec![OsString::from(root_flag), root.as_os_str().to_os_string()];
    full_args.extend(args.iter().map(OsString::from));
    run_cli_args(&full_args)
}

pub fn run_cli_args(args: &[OsString]) -> Output {
    let utf8 = args.iter().map(|a| a.to_str()).collect::<Option<Vec<_>>>();
    if !has_ambient_acdd_or_git_env() {
        if let Some(ref utf8_args) = utf8 {
            if !requires_subprocess_isolation(utf8_args, None) {
                let mut argv = vec!["acdd"];
                argv.extend_from_slice(utf8_args);
                return run_in_process(&argv);
            }
        }
    }
    let explicit_root = utf8
        .as_deref()
        .and_then(|u| parse_cli_invocation(u).0)
        .map(PathBuf::from)
        .filter(|p| p.is_dir());
    let (_scratch, cache_dir) = match explicit_root {
        Some(root) => (None, root.join(".acdd/extraction-cache")),
        None => {
            let scratch = Workspace::new();
            let cache = scratch.path(".acdd/extraction-cache");
            (Some(scratch), cache)
        }
    };
    super::isolate_acdd_env(
        Command::new(env!("CARGO_BIN_EXE_acdd"))
            .env("ACDD_EXTRACTION_CACHE_DIR", &cache_dir)
            .args(args),
    )
    .output()
    .expect("could not run acdd")
}
