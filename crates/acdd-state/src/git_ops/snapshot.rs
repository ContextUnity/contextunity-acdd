//! Temporary `GIT_INDEX_FILE` scoped trees, candidate hashing, and diffing.

use super::exec::{
    collect_included_z_paths, create_scoped_temp_dir, run_git_checked, run_git_checked_with_env,
    run_git_stdout,
};
use crate::types::IsolationMode;
use acdd_core::contracts::ids::{CommitOid, RunId, TaskRef, TreeOid};
use acdd_core::errors::{AcddError, ErrorCode};
use acdd_core::fs::ScopedTempDir;
use acdd_core::fs::{atomic_replace, checked_child, open_confined};
use acdd_core::path_policy::{
    is_under_dir_case_insensitive, normalize_rel_path, WorkspacePathPolicy,
};
use std::collections::{BTreeMap, BTreeSet};
use std::fs::{self, OpenOptions};
use std::io::Read;
use std::path::{Path, PathBuf};

const BINARY_SNIFF_BYTES: usize = 8192;

/// Isolated temporary Git index file (`GIT_INDEX_FILE`) leaving `.git/index` untouched.
#[derive(Debug)]
pub struct TemporaryGitIndex {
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

    fn with_object_dir(mut self, obj_dir: &Path, real_objects: &Path) -> Self {
        self.object_dir = Some((
            obj_dir.to_string_lossy().into_owned(),
            format_git_alternate_object_dir(real_objects),
        ));
        self
    }

    fn git_checked(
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

pub(super) fn list_stage_entries(
    worktree: &Path,
    index_file: Option<&Path>,
) -> Result<BTreeMap<String, (String, String)>, AcddError> {
    let out = run_git_checked(
        worktree,
        &["ls-files", "--cached", "--stage", "-z"],
        index_file,
        None,
        ErrorCode::ExternalGitDrift,
    )?;
    let mut entries = BTreeMap::new();
    for record in out.stdout.split(|b| *b == 0).filter(|r| !r.is_empty()) {
        let Some((mode, oid, _stage, raw_path)) = acdd_core::git::parse_ls_tree_z_record(record)
        else {
            continue;
        };
        let path_raw = String::from_utf8_lossy(raw_path);
        if let Some(norm) = normalize_rel_path(&path_raw) {
            entries.insert(norm, (mode, oid));
        }
    }
    Ok(entries)
}

pub(super) fn list_untracked_entries(worktree: &Path) -> Result<Vec<String>, AcddError> {
    let out = run_git_checked(
        worktree,
        &["ls-files", "--others", "--exclude-standard", "-z"],
        None,
        None,
        ErrorCode::ExternalGitDrift,
    )?;
    let mut paths = Vec::new();
    for record in out.stdout.split(|b| *b == 0).filter(|r| !r.is_empty()) {
        let raw = String::from_utf8_lossy(record);
        paths.push(raw.into_owned());
    }
    Ok(paths)
}

fn candidate_drift(path: &str, reason: &str) -> AcddError {
    AcddError::new(
        ErrorCode::ExternalGitDrift,
        format!("candidate '{path}': {reason}"),
    )
}

fn check_blob_size(path: &str, size: u64, policy: &WorkspacePathPolicy) -> Result<(), AcddError> {
    if let Some(limit) = policy.max_snapshot_file_bytes.filter(|&l| size > l) {
        return Err(candidate_drift(
            path,
            &format!("file exceeds {limit} byte snapshot/commit limit"),
        ));
    }
    Ok(())
}

pub(super) fn guard_candidate_path(
    worktree: &Path,
    rel_path: &str,
    index_mode: Option<&str>,
    path_policy: &WorkspacePathPolicy,
) -> Result<(), AcddError> {
    let relative = Path::new(rel_path);
    let invalid = |msg| candidate_drift(rel_path, msg);
    if index_mode == Some("160000") {
        return Err(invalid("submodule gitlink is not permitted"));
    }
    let metadata = match worktree.join(relative).symlink_metadata() {
        Ok(meta) => Some(meta),
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => None,
        Err(err) => return Err(snapshot_path_error(rel_path, err)),
    };
    let skip_leaf = !metadata.as_ref().is_some_and(fs::Metadata::is_dir);
    for prefix in relative
        .ancestors()
        .skip(usize::from(skip_leaf))
        .take_while(|p| !p.as_os_str().is_empty())
    {
        match worktree.join(prefix).join(".git").symlink_metadata() {
            Ok(_) => return Err(invalid("nested git repository/submodule is not permitted")),
            Err(err)
                if matches!(
                    err.kind(),
                    std::io::ErrorKind::NotFound | std::io::ErrorKind::NotADirectory
                ) => {}
            Err(err) => return Err(snapshot_path_error(rel_path, err)),
        }
    }
    let Some(metadata) = metadata.filter(fs::Metadata::is_file) else {
        return Ok(());
    };
    checked_child(worktree, relative).map_err(|err| snapshot_path_error(rel_path, err))?;
    check_blob_size(rel_path, metadata.len(), path_policy)?;
    if !path_policy.is_binary_extension_allowed(rel_path) {
        let mut file = open_confined(worktree, relative, OpenOptions::new().read(true))
            .map_err(|err| snapshot_path_error(rel_path, err))?;
        let mut buf = [0; BINARY_SNIFF_BYTES];
        let size = file
            .read(&mut buf)
            .map_err(|err| snapshot_path_error(rel_path, err))?;
        if buf[..size].contains(&0) {
            return Err(invalid("binary file contains NUL bytes"));
        }
    }
    Ok(())
}

pub(super) fn collect_literal_scope_paths(
    worktree: &Path,
    scope: &[String],
    candidates: &mut BTreeMap<String, Option<String>>,
) {
    for pattern in scope {
        if pattern.contains('*') || pattern.contains('?') {
            continue;
        }
        let Some(norm) = normalize_rel_path(pattern) else {
            continue;
        };
        if !candidates.contains_key(&norm) && fs::symlink_metadata(worktree.join(&norm)).is_ok() {
            candidates.entry(norm).or_insert(None);
        }
    }
}

/// Compute the deterministic `TreeOid` over `scope` (or full `is_candidate_included`) in `worktree`.
pub fn current_scope_tree(
    worktree: &Path,
    scope: Option<&[String]>,
    path_policy: &WorkspacePathPolicy,
) -> Result<TreeOid, AcddError> {
    current_scope_tree_in(worktree, scope, path_policy, None)
}

fn current_scope_tree_in(
    worktree: &Path,
    scope: Option<&[String]>,
    path_policy: &WorkspacePathPolicy,
    object_dir: Option<(&Path, &Path)>,
) -> Result<TreeOid, AcddError> {
    let candidates = collect_scope_candidates(worktree, scope, path_policy)?;
    let mut existing_paths = Vec::new();
    for (norm, index_mode) in candidates {
        if !path_policy.is_candidate_included(&norm)
            || scope.is_some_and(|s| !path_policy.is_scope_admitted(&norm, s))
        {
            continue;
        }
        guard_candidate_path(worktree, &norm, index_mode.as_deref(), path_policy)?;
        if fs::symlink_metadata(worktree.join(&norm)).is_ok_and(|meta| !meta.is_dir()) {
            existing_paths.push(norm);
        }
    }

    let (mut temp_index, _dir) = TemporaryGitIndex::create_temp(worktree)?;
    if let Some((o, a)) = object_dir {
        temp_index = temp_index.with_object_dir(o, a);
    }
    temp_index.read_tree("--empty")?;
    temp_index.update_paths(&["add", "-f", "--"], &existing_paths)?;
    temp_index.write_tree()
}

fn collect_scope_candidates(
    worktree: &Path,
    scope: Option<&[String]>,
    path_policy: &WorkspacePathPolicy,
) -> Result<BTreeMap<String, Option<String>>, AcddError> {
    let staged = list_stage_entries(worktree, None)?;
    let untracked = list_untracked_entries(worktree)?;

    let mut candidates: BTreeMap<String, Option<String>> = staged
        .into_iter()
        .map(|(path, (mode, _oid))| (path, Some(mode)))
        .collect();
    for raw in untracked {
        let is_dir_entry = raw.ends_with('/');
        let Some(norm) = normalize_rel_path(raw.trim_end_matches('/')) else {
            continue;
        };
        if is_dir_entry && worktree.join(&norm).join(".git").exists() {
            let admitted = path_policy.is_candidate_included(&norm)
                && scope.is_none_or(|s| path_policy.is_scope_admitted(&norm, s));
            if admitted {
                return Err(AcddError::new(
                    ErrorCode::ExternalGitDrift,
                    format!(
                        "nested git repository/submodule '{norm}' is not permitted in snapshot/commit scope"
                    ),
                ));
            }
            continue;
        }
        candidates.entry(norm).or_insert(None);
    }
    if let Some(scope_patterns) = scope {
        collect_literal_scope_paths(worktree, scope_patterns, &mut candidates);
    }
    Ok(candidates)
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

fn sniff_pending_base_binaries(
    idx: &TemporaryGitIndex,
    blobs: &[(String, String)],
) -> Result<(), AcddError> {
    if blobs.is_empty() {
        return Ok(());
    }
    let stdin: Vec<u8> = blobs
        .iter()
        .flat_map(|(oid, _)| oid.bytes().chain(std::iter::once(b'\n')))
        .collect();
    let out = idx.git_checked(&["cat-file", "--batch"], Some(&stdin))?;
    let mut pos = 0usize;
    for (_, path) in blobs {
        let data = out.stdout[pos..]
            .iter()
            .position(|&b| b == b'\n')
            .and_then(|nl| {
                let sz = std::str::from_utf8(&out.stdout[pos..pos + nl])
                    .ok()?
                    .rsplit(' ')
                    .next()?
                    .parse::<usize>()
                    .ok()?;
                pos += nl + 1;
                let end = pos.checked_add(sz).filter(|&e| e <= out.stdout.len())?;
                let slice = &out.stdout[pos..pos + sz.min(BINARY_SNIFF_BYTES)];
                pos = (end + 1).min(out.stdout.len());
                Some(slice)
            })
            .ok_or_else(|| candidate_drift(path, "invalid git cat-file stream"))?;
        if data.contains(&0) {
            return Err(candidate_drift(path, "binary file contains NUL bytes"));
        }
    }
    Ok(())
}

/// Compute a read-only candidate snapshot preview in `git_cwd` using an isolated temporary
/// `GIT_OBJECT_DIRECTORY` (`temp_dir/objects`) without writing into `real_objects`.
pub fn preview_scope_tree(
    git_cwd: &Path,
    real_objects: &Path,
    copy_src: &Path,
    spec_path: Option<&str>,
    pending_base: Option<&str>,
    path_policy: &WorkspacePathPolicy,
) -> Result<(TreeOid, Option<CommitOid>, ScopedTempDir), AcddError> {
    let temp_dir = create_scoped_temp_dir("acdd-preview-obj")?;
    let obj_dir = temp_dir.path().join("objects");
    fs::create_dir_all(&obj_dir).map_err(|e| snapshot_path_error(obj_dir.display(), e))?;
    let (tree, baseline) = if let Some(base) = pending_base {
        let (tree, commit) = preview_pending_base_tree(
            git_cwd,
            real_objects,
            copy_src,
            spec_path,
            base,
            path_policy,
            temp_dir.path(),
        )?;
        (tree, Some(commit))
    } else {
        (
            current_scope_tree_in(git_cwd, None, path_policy, Some((&obj_dir, real_objects)))?,
            super::commit::current_head_commit(git_cwd).ok(),
        )
    };
    Ok((tree, baseline, temp_dir))
}

fn resolve_spec_copy_path(
    copy_src: &Path,
    spec_path: Option<&str>,
    path_policy: &WorkspacePathPolicy,
) -> Result<Option<String>, AcddError> {
    let Some(n) = spec_path
        .and_then(normalize_rel_path)
        .filter(|n| path_policy.is_candidate_included(n))
    else {
        return Ok(None);
    };
    match fs::symlink_metadata(copy_src.join(&n)) {
        Ok(m) if m.file_type().is_symlink() => Err(AcddError::new(
            ErrorCode::ExternalGitDrift,
            format!("refusing to copy symlink '{n}' into managed worktree"),
        )),
        Ok(m) if m.is_file() => Ok(Some(n)),
        Ok(_) => Ok(None),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(snapshot_path_error(&n, e)),
    }
}

fn parse_ls_tree_record(rec: &[u8]) -> Option<(&str, &str, &str, &[u8])> {
    let tab = rec.iter().position(|&b| b == b'\t')?;
    let mut parts = std::str::from_utf8(&rec[..tab]).ok()?.split_whitespace();
    let (mode, _kind, oid, size_s) = (parts.next()?, parts.next()?, parts.next()?, parts.next()?);
    Some((mode, oid, size_s, &rec[tab + 1..]))
}

fn preview_pending_base_tree(
    git_cwd: &Path,
    real_objects: &Path,
    copy_src: &Path,
    spec_path: Option<&str>,
    base: &str,
    path_policy: &WorkspacePathPolicy,
    temp_root: &Path,
) -> Result<(TreeOid, CommitOid), AcddError> {
    let oid = run_git_stdout(
        git_cwd,
        &["rev-parse", "--verify", &format!("{base}^{{commit}}")],
        None,
        ErrorCode::ExternalGitDrift,
    )?;
    let commit = CommitOid::new(oid)?;
    let obj_dir = temp_root.join("objects");
    let idx = TemporaryGitIndex::new(git_cwd, temp_root.join("index"))
        .with_object_dir(&obj_dir, real_objects);
    let tree_ref = format!("{}^{{tree}}", commit.as_str());
    idx.read_tree(&tree_ref)?;
    let tree_list = idx.git_checked(&["ls-tree", "-r", "-l", "-z", &tree_ref], None)?;
    let spec_copy = resolve_spec_copy_path(copy_src, spec_path, path_policy)?;
    let mut excl = Vec::new();
    let mut sniff_blobs = Vec::new();
    for rec in tree_list
        .stdout
        .split(|b| *b == 0)
        .filter(|r| !r.is_empty())
    {
        let Some((mode, oid, size_s, raw)) = parse_ls_tree_record(rec) else {
            continue;
        };
        let Some(n) = std::str::from_utf8(raw)
            .ok()
            .and_then(normalize_rel_path)
            .filter(|n| path_policy.is_candidate_included(n))
        else {
            excl.extend_from_slice(b":(literal)");
            excl.extend_from_slice(raw);
            excl.push(0);
            continue;
        };
        if mode == "160000" {
            return Err(candidate_drift(&n, "submodule gitlink is not permitted"));
        }
        if !mode.starts_with("100") || spec_copy.as_deref() == Some(n.as_str()) {
            continue;
        }
        let size = size_s.parse::<u64>().unwrap_or(0);
        check_blob_size(&n, size, path_policy)?;
        if size > 0 && !path_policy.is_binary_extension_allowed(&n) {
            sniff_blobs.push((oid.to_owned(), n));
        }
    }
    sniff_pending_base_binaries(&idx, &sniff_blobs)?;
    if !excl.is_empty() {
        let rm_args = [
            "rm",
            "--cached",
            "--quiet",
            "--ignore-unmatch",
            "--pathspec-from-file=-",
            "--pathspec-file-nul",
        ];
        idx.git_checked(&rm_args, Some(&excl))?;
    }
    if let Some(norm) = spec_copy {
        guard_candidate_path(copy_src, &norm, None, path_policy)?;
        let wt_arg = format!("--work-tree={}", copy_src.display());
        idx.update_paths(&[&wt_arg, "add", "-f", "--"], &[norm])?;
    }
    Ok((idx.write_tree()?, commit))
}

pub(crate) fn snapshot_prefix(run: &RunId, task: Option<&TaskRef>) -> String {
    let mut prefix = format!("refs/acdd/snapshots/{run}/");
    if let Some(task) = task {
        prefix.push_str(&format!("{task}/"));
    }
    prefix
}

pub(crate) fn validate_snapshot_label(raw: &str) -> Result<(), AcddError> {
    ((1..=64).contains(&raw.len())
        && raw != "_adhoc"
        && !raw.starts_with('.')
        && !raw.ends_with('.')
        && !raw.ends_with(".lock")
        && !raw.contains("..")
        && raw
            .bytes()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, b'.' | b'_' | b'-')))
    .then_some(())
    .ok_or_else(|| {
        AcddError::new(
            ErrorCode::WorkflowSchemaInvalid,
            format!("invalid snapshot name '{raw}'"),
        )
    })
}

pub(crate) fn parse_older_than(raw: &str) -> Result<u64, AcddError> {
    let bad = || {
        AcddError::new(
            ErrorCode::WorkflowSchemaInvalid,
            format!("invalid duration '{raw}'"),
        )
    };
    let (n, unit) = (!raw.is_empty() && raw.is_ascii())
        .then(|| raw.split_at(raw.len() - 1))
        .ok_or_else(bad)?;
    let mult = match unit {
        "s" => 1,
        "m" => 60,
        "h" => 3600,
        "d" => 86400,
        "w" => 604800,
        _ => return Err(bad()),
    };
    n.parse::<u64>()
        .ok()
        .filter(|v| *v > 0)
        .and_then(|v| v.checked_mul(mult))
        .ok_or_else(bad)
}

pub(crate) fn list_snapshot_refs(
    worktree: &Path,
    prefix: &str,
) -> Result<Vec<(String, i64)>, AcddError> {
    Ok(run_git_stdout(
        worktree,
        &[
            "for-each-ref",
            "--format=%(refname)%09%(committerdate:unix)",
            prefix,
        ],
        None,
        ErrorCode::ExternalGitDrift,
    )?
    .lines()
    .filter(|line| !line.is_empty())
    .map(|line| {
        let (name, ts) = line.split_once('\t').unwrap_or((line, "0"));
        (name.to_owned(), ts.parse().unwrap_or(0))
    })
    .collect())
}

pub(crate) fn parse_canonical_revision(name: &str, prefix: &str) -> Option<u32> {
    let rest = name.strip_prefix(prefix)?;
    let num = rest.strip_prefix('r')?;
    num.parse::<u32>().ok().filter(|v| v.to_string() == num)
}

pub(crate) fn save_task_snapshot(
    worktree: &Path,
    reference: &str,
    tree: &TreeOid,
    create_only: bool,
) -> Result<(), AcddError> {
    let code = ErrorCode::ExternalGitDrift;
    let commit = run_git_stdout(
        worktree,
        &[
            "-c",
            "user.name=acdd-agent",
            "-c",
            "user.email=acdd@contextunity.local",
            "commit-tree",
            tree.as_str(),
            "--no-gpg-sign",
            "-m",
            reference,
        ],
        None,
        code,
    )?;
    let zero = "0".repeat(commit.trim().len());
    let args = if create_only {
        vec!["update-ref", "--no-deref", reference, &commit, &zero]
    } else {
        vec!["update-ref", "--no-deref", reference, &commit]
    };
    run_git_checked(worktree, &args, None, None, code).map(|_| ())
}

pub(crate) fn restore_task_snapshot(
    worktree: &Path,
    prefix: &str,
    revision: Option<u32>,
    scope: Option<&[String]>,
    policy: &WorkspacePathPolicy,
) -> Result<String, AcddError> {
    let code = ErrorCode::ExternalGitDrift;
    let reference = if let Some(rev) = revision {
        format!("{prefix}r{rev}")
    } else {
        list_snapshot_refs(worktree, prefix)?
            .into_iter()
            .filter_map(|(name, _)| parse_canonical_revision(&name, prefix).map(|r| (r, name)))
            .max_by_key(|(rev, _)| *rev)
            .map(|(_, name)| name)
            .unwrap_or_default()
    };
    if reference.is_empty() {
        return Err(AcddError::new(
            code,
            format!("no snapshot ref found under {prefix}"),
        ));
    }
    let tree = run_git_stdout(
        worktree,
        &["rev-parse", "--verify", &format!("{reference}^{{tree}}")],
        None,
        code,
    )?;
    let current = current_scope_tree(worktree, scope, policy)?;
    let args = [
        "diff-tree",
        "-r",
        "--no-renames",
        "--raw",
        "-z",
        current.as_str(),
        &tree,
    ];
    let diff = run_git_checked(worktree, &args, None, None, code)?;
    let (index, backup_dir) = TemporaryGitIndex::create_temp(worktree)?;
    index.read_tree(&tree)?;
    let mut plan = SnapshotRestorePlan::default();
    let mut records = diff
        .stdout
        .split(|b| *b == 0)
        .filter(|record| !record.is_empty());
    while let Some(header) = records.next() {
        let raw = records
            .next()
            .and_then(|p| std::str::from_utf8(p).ok())
            .ok_or_else(|| AcddError::new(code, "snapshot path must be UTF-8"))?;
        stage_snapshot_restore_entry(
            worktree,
            scope,
            policy,
            backup_dir.path(),
            header,
            raw,
            &mut plan,
        )?;
    }
    let result = if plan.writes.is_empty() {
        Ok(())
    } else {
        let args = ["checkout-index", "--force", "-z", "--stdin"];
        run_git_checked(
            worktree,
            &args,
            Some(&index.index_path),
            Some(&plan.writes),
            code,
        )
        .map(|_| ())
    }
    .and_then(|()| {
        plan.removals
            .iter()
            .try_for_each(|rel| remove_confined_file(worktree, rel))
    });
    if let Err(error) = result {
        let failures = rollback_snapshot_restore(worktree, plan.originals, &plan.absent_dirs);
        return Err(AcddError {
            message: format!("{}{failures}", error.message),
            ..error
        });
    }
    Ok(reference)
}

#[derive(Default)]
struct SnapshotRestorePlan<'a> {
    writes: Vec<u8>,
    removals: Vec<String>,
    originals: Vec<(&'a str, Option<PathBuf>)>,
    absent_dirs: BTreeSet<PathBuf>,
}

fn stage_snapshot_restore_entry<'a>(
    worktree: &Path,
    scope: Option<&[String]>,
    policy: &WorkspacePathPolicy,
    backup_dir: &Path,
    header: &[u8],
    raw: &'a str,
    plan: &mut SnapshotRestorePlan<'a>,
) -> Result<(), AcddError> {
    let code = ErrorCode::ExternalGitDrift;
    if normalize_rel_path(raw).as_deref() != Some(raw) {
        return Err(AcddError::new(
            code,
            format!("snapshot path '{raw}' is not normalized"),
        ));
    }
    if !policy.is_candidate_included(raw)
        || is_under_dir_case_insensitive(raw, ".acdd")
        || scope.is_some_and(|scope| !policy.is_scope_admitted(raw, scope))
    {
        return Ok(());
    }
    let path =
        checked_child(worktree, Path::new(raw)).map_err(|err| snapshot_path_error(raw, err))?;
    guard_candidate_path(worktree, raw, None, policy)?;
    let dest_meta = match fs::symlink_metadata(&path) {
        Ok(meta) => Some(meta),
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => None,
        Err(err) => return Err(snapshot_path_error(raw, err)),
    };
    if dest_meta.as_ref().is_some_and(|m| !m.is_file()) {
        return Err(AcddError::new(
            code,
            format!("snapshot destination '{raw}' is not a regular file"),
        ));
    }
    match header.split(|b| *b == b' ').nth(1) {
        Some(b"000000") if dest_meta.is_some() => plan.removals.push(raw.to_owned()),
        Some(b"000000") => return Ok(()),
        Some(b"100644" | b"100755") => {
            plan.writes.extend_from_slice(raw.as_bytes());
            plan.writes.push(0);
        }
        _ => {
            return Err(AcddError::new(
                code,
                format!("snapshot entry '{raw}' is not a regular file"),
            ))
        }
    }
    let backup = if dest_meta.is_some() {
        let backup = backup_dir.join(plan.originals.len().to_string());
        fs::copy(&path, &backup).map_err(|err| snapshot_path_error(raw, err))?;
        Some(backup)
    } else {
        plan.absent_dirs.extend(
            path.ancestors()
                .skip(1)
                .take_while(|p| !p.exists())
                .map(Path::to_path_buf),
        );
        None
    };
    plan.originals.push((raw, backup));
    Ok(())
}

fn rollback_snapshot_restore(
    worktree: &Path,
    originals: Vec<(&str, Option<PathBuf>)>,
    absent_dirs: &BTreeSet<PathBuf>,
) -> String {
    let mut failures = String::new();
    for (raw, backup) in originals {
        if let Err(err) = rollback_snapshot_path(worktree, raw, backup.as_deref()) {
            failures.push_str(&format!(". Rollback of '{raw}' failed: {err}"));
        }
    }
    for dir in absent_dirs.iter().rev().filter(|dir| dir.exists()) {
        if let Err(err) = fs::remove_dir(dir) {
            failures.push_str(&format!(". Rollback of '{}' failed: {err}", dir.display()));
        }
    }
    failures
}

fn rollback_snapshot_path(worktree: &Path, raw: &str, backup: Option<&Path>) -> anyhow::Result<()> {
    let path = checked_child(worktree, Path::new(raw))?;
    if let Some(backup) = backup {
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent)?;
        }
        let bytes = fs::read(backup)?;
        let permissions = fs::metadata(backup)?.permissions();
        if !fs::read(&path).is_ok_and(|actual| actual == bytes) {
            atomic_replace(&path, &bytes)?;
        }
        if fs::metadata(&path)?.permissions() != permissions {
            fs::set_permissions(&path, permissions)?;
        }
    } else if path.exists() {
        fs::remove_file(path)?;
    }
    Ok(())
}

fn snapshot_path_error(path: impl std::fmt::Display, err: std::io::Error) -> AcddError {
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

/// Compute candidate changed paths in `worktree` according to `isolation` (`baseline_commit` vs `claim_tree`).
pub fn diff_scope_changed_paths(
    worktree: &Path,
    isolation: IsolationMode,
    baseline_commit: Option<&CommitOid>,
    claim_tree: Option<&TreeOid>,
    path_policy: &WorkspacePathPolicy,
) -> Result<Vec<String>, AcddError> {
    let mut changed = BTreeSet::new();
    match isolation {
        IsolationMode::Worktree => {
            let base = baseline_commit.ok_or_else(|| {
                AcddError::new(
                    ErrorCode::ExternalGitDrift,
                    "missing baseline_commit for worktree scope diff",
                )
            })?;
            let diff_out = run_git_checked(
                worktree,
                &["diff", "--name-only", "--no-renames", "-z", base.as_str()],
                None,
                None,
                ErrorCode::ExternalGitDrift,
            )?;
            collect_included_z_paths(&diff_out.stdout, path_policy, &mut changed);
            for raw in list_untracked_entries(worktree)? {
                if let Some(norm) = normalize_rel_path(raw.trim_end_matches('/')) {
                    if path_policy.is_candidate_included(&norm) {
                        changed.insert(norm);
                    }
                }
            }
        }
        IsolationMode::InPlace => {
            let base_tree = claim_tree.ok_or_else(|| {
                AcddError::new(
                    ErrorCode::ExternalGitDrift,
                    "missing claim_tree for in_place scope diff",
                )
            })?;
            let current_tree = current_scope_tree(worktree, None, path_policy)?;
            if current_tree != *base_tree {
                let diff_out = run_git_checked(
                    worktree,
                    &[
                        "diff-tree",
                        "--no-commit-id",
                        "--name-only",
                        "--no-renames",
                        "-r",
                        "-z",
                        base_tree.as_str(),
                        current_tree.as_str(),
                    ],
                    None,
                    None,
                    ErrorCode::ExternalGitDrift,
                )?;
                collect_included_z_paths(&diff_out.stdout, path_policy, &mut changed);
            }
        }
    }
    Ok(changed.into_iter().collect())
}

/// Read `(mode, object_id)` of `rel_path` at `tree_or_commit` (or `None` if absent).
pub fn tree_entry_at(
    worktree: &Path,
    tree_or_commit: &str,
    rel_path: &str,
) -> Result<Option<(String, String)>, AcddError> {
    let trimmed = tree_or_commit.trim();
    if trimmed.is_empty() || trimmed.starts_with('-') {
        return Err(AcddError::new(
            ErrorCode::WorkflowSchemaInvalid,
            format!("invalid tree/commit reference '{tree_or_commit}'"),
        ));
    }
    let Some(norm) = normalize_rel_path(rel_path) else {
        return Err(AcddError::new(
            ErrorCode::WorkflowSchemaInvalid,
            format!("invalid repository-relative path '{rel_path}'"),
        ));
    };
    let tree_spec = format!("{trimmed}^{{tree}}");
    run_git_stdout(
        worktree,
        &["rev-parse", "--verify", &tree_spec],
        None,
        ErrorCode::ExternalGitDrift,
    )?;
    let out = run_git_checked(
        worktree,
        &["ls-tree", "-z", "--full-tree", trimmed, "--", &norm],
        None,
        None,
        ErrorCode::ExternalGitDrift,
    )?;
    for record in out.stdout.split(|b| *b == 0).filter(|r| !r.is_empty()) {
        if let Some((mode, _kind, oid, raw_path)) = acdd_core::git::parse_ls_tree_z_record(record) {
            let path_raw = String::from_utf8_lossy(raw_path);
            if normalize_rel_path(&path_raw).as_deref() == Some(norm.as_str()) {
                return Ok(Some((mode, oid)));
            }
        }
    }
    Ok(None)
}

/// Read the Git blob OID of `rel_path` at `tree_or_commit` (or `None` if absent).
pub fn blob_oid_at(
    worktree: &Path,
    tree_or_commit: &str,
    rel_path: &str,
) -> Result<Option<String>, AcddError> {
    Ok(tree_entry_at(worktree, tree_or_commit, rel_path)?.map(|(_, oid)| oid))
}
