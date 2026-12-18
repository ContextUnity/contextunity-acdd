pub(super) use super::common::{base_config, build_provider_with_mock, git_ok, init_git_repo};
pub(super) use acdd_core::config::{load_adapter, ACDD_CONFIG_FILE};
pub(super) use acdd_core::contracts::ids::{CommitOid, RunId, TaskRef};
pub(super) use acdd_core::errors::ErrorCode;
pub(super) use acdd_core::format::hash::sha256_hex;
pub(super) use acdd_core::path_policy::{normalize_binary_extensions, WorkspacePathPolicy};
pub(super) use acdd_state::git_ops::{
    commit::*, integrate::*, ref_cleanup::*, repack::*, snapshot::*, worktree::*,
};
pub(super) use acdd_state::store::sqlite::SqliteStateReader;
pub(super) use acdd_state::types::IsolationMode;
pub(super) use acdd_state::usecases::lifecycle::build_path_policy;
pub(super) use acdd_state::usecases::{SnapshotAction, SnapshotReq, StateCommand, StateEngine};
pub(super) use std::collections::BTreeSet;
pub(super) use std::fs::{self, OpenOptions};
pub(super) use std::path::{Path, PathBuf};
pub(super) use tempfile::TempDir;

mod binary_and_failpoint;
mod integrate_and_repack;
mod worktree_and_commit;

pub(super) fn git_dir_path(worktree: &Path) -> PathBuf {
    let raw = git_ok(
        worktree,
        &["rev-parse", "--path-format=absolute", "--git-dir"],
    );
    canonicalize_macos_var(Path::new(raw.trim()))
}

pub(super) fn init_test_repo(dir: &Path) -> CommitOid {
    init_git_repo(dir, "main")
}

#[cfg(unix)]
pub(super) fn install_hook(repo: &Path, name: &str, script: &str) {
    use std::os::unix::fs::PermissionsExt;
    let hooks_dir = git_dir_path(repo).join("hooks");
    fs::create_dir_all(&hooks_dir).expect("hooks dir");
    let hook_path = hooks_dir.join(name);
    fs::write(&hook_path, script).expect("write hook");
    let mut perms = fs::metadata(&hook_path).expect("meta").permissions();
    perms.set_mode(0o755);
    fs::set_permissions(&hook_path, perms).expect("chmod");
}

pub(super) fn git_command_bytes(repo: &Path, rev: &str, rel_path: &str) -> Vec<u8> {
    let out = acdd_core::git::git_command(repo, &["show", &format!("{rev}:{rel_path}")])
        .expect("spawn git show");
    assert!(out.status.success(), "git show failed for {rev}:{rel_path}");
    out.stdout
}
