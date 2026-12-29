//! Temporary `GIT_INDEX_FILE` isolation, confined file removal, and path error helpers.

use super::exec::{create_scoped_temp_dir, run_git_checked_with_env};
use acdd_core::contracts::ids::TreeOid;
use acdd_core::errors::{AcddError, ErrorCode};
use acdd_core::fs::confined_io::checked_child;
use acdd_core::fs::temp::ScopedTempDir;
use std::fs;
use std::path::{Path, PathBuf};

/// Isolated temporary Git index file (`GIT_INDEX_FILE`) leaving `.git/index` untouched.
#[derive(Debug)]
pub(crate) struct TemporaryGitIndex {
    /// Path to the temporary index file.
    pub index_path: PathBuf,
    /// Worktree root bound to this temporary index.
    pub worktree: PathBuf,
    object_dir: Option<(String, String)>,
}

impl Drop for TemporaryGitIndex {
    fn drop(&mut self) {
        #[expect(clippy::let_underscore_must_use, reason = "Drop cannot propagate")]
        let _ = fs::remove_file(&self.index_path);
    }
}

impl TemporaryGitIndex {
    /// Allocate a new temporary index file path for `worktree`.
    pub fn new(worktree: impl Into<PathBuf>, index_path: impl Into<PathBuf>) -> Self {
        Self {
            index_path: index_path.into(),
            worktree: worktree.into(),
            object_dir: None,
        }
    }

    pub(super) fn create_temp(worktree: &Path) -> Result<(Self, ScopedTempDir), AcddError> {
        let dir = create_scoped_temp_dir("acdd-idx")?;
        let index_path = dir.path().join("index");
        Ok((Self::new(worktree.to_path_buf(), index_path), dir))
    }

    pub(super) fn with_object_dir(mut self, obj_dir: &Path, real_objects: &Path) -> Self {
        self.object_dir = Some((
            obj_dir.to_string_lossy().into_owned(),
            format_git_alternate_object_dir(real_objects),
        ));
        self
    }

    pub(super) fn object_dir_env(&self) -> Vec<(String, String)> {
        self.object_dir
            .as_ref()
            .map(|(o, a)| {
                vec![
                    ("GIT_OBJECT_DIRECTORY".to_owned(), o.clone()),
                    ("GIT_ALTERNATE_OBJECT_DIRECTORIES".to_owned(), a.clone()),
                ]
            })
            .unwrap_or_default()
    }

    pub(super) fn git_checked(
        &self,
        args: &[&str],
        stdin_bytes: Option<&[u8]>,
    ) -> Result<std::process::Output, AcddError> {
        let env = self.object_dir.as_ref().map(|(o, a)| {
            [
                ("GIT_OBJECT_DIRECTORY", o.as_str()),
                ("GIT_ALTERNATE_OBJECT_DIRECTORIES", a.as_str()),
            ]
        });
        run_git_checked_with_env(
            &self.worktree,
            args,
            Some(&self.index_path),
            env.as_ref().map_or(&[][..], |e| &e[..]),
            stdin_bytes,
            ErrorCode::ExternalGitDrift,
        )
    }

    /// Populate this temporary index from `tree_or_head` (`git read-tree`).
    pub fn read_tree(&self, tree_or_head: &str) -> Result<(), AcddError> {
        if let Some(parent) = self.index_path.parent() {
            fs::create_dir_all(parent).map_err(|e| snapshot_path_error(parent.display(), e))?;
        }
        // Git rejects a 0-byte existing file in GIT_INDEX_FILE; ensure clean start.
        if fs::symlink_metadata(&self.index_path).is_ok_and(|m| m.len() == 0) {
            fs::remove_file(&self.index_path)
                .map_err(|e| snapshot_path_error(self.index_path.display(), e))?;
        }
        let args = if tree_or_head == "--empty" {
            ["read-tree", "--empty"]
        } else {
            ["read-tree", tree_or_head]
        };
        self.git_checked(&args, None).map(|_| ())
    }

    /// Write the current temporary index contents to a Git tree object (`git write-tree`).
    pub fn write_tree(&self) -> Result<TreeOid, AcddError> {
        let out = self.git_checked(&["write-tree"], None)?;
        TreeOid::new(String::from_utf8_lossy(&out.stdout).trim()).map_err(AcddError::from)
    }

    pub(super) fn update_paths(
        &self,
        prefix_args: &[&str],
        paths: &[String],
    ) -> Result<(), AcddError> {
        for chunk in paths.chunks(200) {
            let mut args: Vec<String> = prefix_args.iter().map(|s| (*s).to_owned()).collect();
            args.extend(chunk.iter().map(|p| format!(":(literal){p}")));
            let arg_refs: Vec<&str> = args.iter().map(String::as_str).collect();
            self.git_checked(&arg_refs, None)?;
        }
        Ok(())
    }

    pub(super) fn remove_paths(&self, paths: &[String]) -> Result<(), AcddError> {
        self.update_paths(
            &["rm", "--cached", "--quiet", "--ignore-unmatch", "--"],
            paths,
        )
    }
}

/// Format a single path for `GIT_ALTERNATE_OBJECT_DIRECTORIES` per `git(1)` quoting rules.
pub(crate) fn format_git_alternate_object_dir(path: &Path) -> String {
    let raw = path.to_string_lossy();
    if raw.contains([if cfg!(windows) { ';' } else { ':' }, '"']) {
        format!("\"{}\"", raw.replace('\\', "\\\\").replace('"', "\\\""))
    } else {
        raw.into_owned()
    }
}

pub(super) fn snapshot_path_error(path: impl std::fmt::Display, err: std::io::Error) -> AcddError {
    AcddError::new(
        ErrorCode::ExternalGitDrift,
        format!("cannot update '{path}': {err}"),
    )
}

pub(crate) fn remove_confined_file(worktree: &Path, rel_path: &str) -> Result<(), AcddError> {
    let target = checked_child(worktree, Path::new(rel_path))
        .map_err(|err| snapshot_path_error(rel_path, err))?;
    match fs::remove_file(&target) {
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => return Ok(()),
        result => result.map_err(|err| snapshot_path_error(rel_path, err))?,
    }
    for dir in target
        .ancestors()
        .skip(1)
        .take_while(|dir| *dir != worktree && dir.starts_with(worktree))
    {
        if fs::remove_dir(dir).is_err() {
            break;
        }
    }
    Ok(())
}
