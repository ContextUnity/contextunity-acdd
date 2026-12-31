//! Shared support for root `acdd` integration tests (zero `acdd_code`/`rusqlite`/`tree_sitter` coupling).

pub mod assertions;
pub mod workspace;

pub use workspace::Workspace;

#[cfg(feature = "test-support")]
pub mod cli;
#[cfg(feature = "test-support")]
pub mod mcp_client;
#[cfg(feature = "test-support")]
pub mod mcp_harness;

/// Locates the sibling `acdd-code` binary next to the compiled `acdd` test binary.
pub fn acdd_code_bin() -> std::path::PathBuf {
    #[cfg(windows)]
    const NAME: &str = "acdd-code.exe";
    #[cfg(not(windows))]
    const NAME: &str = "acdd-code";

    let exe = std::env::current_exe().expect("current_exe");
    if let Some(dir) = exe.parent() {
        let direct = dir.join(NAME);
        if direct.is_file() {
            return direct;
        }
        if dir.file_name().and_then(std::ffi::OsStr::to_str) == Some("deps") {
            if let Some(parent) = dir.parent() {
                let sibling = parent.join(NAME);
                if sibling.is_file() {
                    return sibling;
                }
            }
        }
    }
    let manifest_dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR"));
    let debug = manifest_dir.join("target/debug").join(NAME);
    if debug.is_file() {
        return debug;
    }
    std::path::PathBuf::from(NAME)
}

/// Removes a file that a test step may or may not have created; any other failure fails the test.
pub fn remove_file_if_exists(path: impl AsRef<std::path::Path>) {
    let path = path.as_ref();
    if let Err(error) = std::fs::remove_file(path) {
        assert_eq!(
            error.kind(),
            std::io::ErrorKind::NotFound,
            "could not remove {}: {error}",
            path.display()
        );
    }
}

/// Removes a directory tree that a test step may or may not have created.
pub fn remove_dir_all_if_exists(path: impl AsRef<std::path::Path>) {
    let path = path.as_ref();
    if let Err(error) = std::fs::remove_dir_all(path) {
        assert_eq!(
            error.kind(),
            std::io::ErrorKind::NotFound,
            "could not remove {}: {error}",
            path.display()
        );
    }
}

/// Removes all entries inside a directory without deleting the directory itself.
pub fn clear_dir_contents(dir: impl AsRef<std::path::Path>) {
    let dir = dir.as_ref();
    if !dir.exists() {
        return;
    }
    for entry in std::fs::read_dir(dir).expect("read_dir") {
        let path = entry.expect("dir entry").path();
        if path.is_dir() {
            std::fs::remove_dir_all(&path).expect("remove_dir_all");
        } else {
            std::fs::remove_file(&path).expect("remove_file");
        }
    }
}

/// Writes a batch of UTF-8 relative files under `root`.
pub fn write_files(root: &std::path::Path, files: &[(&str, &str)]) {
    for (rel, content) in files {
        let target = root.join(rel);
        if let Some(parent) = target.parent() {
            std::fs::create_dir_all(parent).expect("create_dir_all");
        }
        std::fs::write(&target, content).expect("write");
    }
}

/// Removes ambient `ACDD_*` and `GIT_*` environment variables not explicitly configured on `command`.
pub fn isolate_acdd_env(command: &mut std::process::Command) -> &mut std::process::Command {
    let keep: std::collections::BTreeSet<_> =
        command.get_envs().map(|(k, _)| k.to_os_string()).collect();
    std::env::vars_os()
        .map(|(k, _)| k)
        .filter(|k| {
            !keep.contains(k)
                && matches!(
                    k.to_str(),
                    Some(s) if s.starts_with("ACDD_") || s.starts_with("GIT_")
                )
        })
        .for_each(|k| {
            command.env_remove(k);
        });
    command
}

/// Kills and reaps a test child during teardown; a child that already exited is not an error.
pub fn kill_and_reap(child: &mut std::process::Child) {
    #[expect(
        clippy::let_underscore_must_use,
        reason = "kill fails harmlessly when the child already exited; wait below reaps it either way"
    )]
    let _ = child.kill();
    #[expect(
        clippy::let_underscore_must_use,
        reason = "teardown reap only; the exit status of a killed child carries no test signal"
    )]
    let _ = child.wait();
}

/// Converts a child PID to the signed `pid_t` that process-group signals take.
#[cfg(unix)]
pub fn child_pid(child: &std::process::Child) -> libc::pid_t {
    libc::pid_t::try_from(child.id()).expect("child PID fits in pid_t")
}
