//! Batched Git blob readers (`cat-file --batch`) and worktree-against-rev file diffs.

use super::error::{GitError, Result};
use super::exec::run_git_raw;
use super::history::parse_ls_tree_z_record;
use super::repo::validate_git_rev;
use crate::contracts::ids::GitOid;
use std::path::Path;

/// Reads a Git blob at `{rev}:{rel_path}` as UTF-8 text.
///
/// Returns `Ok(None)` when the path is absent in `rev` or resolves to a non-blob object
/// (such as a tree, commit, or submodule). Returns `Err` when `rev` or `rel_path` is invalid,
/// `git` cannot run in `worktree`, or the blob bytes are not valid UTF-8.
pub fn read_git_blob_utf8(worktree: &Path, rev: &str, rel_path: &str) -> Result<Option<String>> {
    let spec = rev_path_spec(rev, rel_path)?;
    if spec.contains('\n') {
        return Err(GitError::msg(format!(
            "invalid relative git path '{rel_path}'"
        )));
    }
    // Newline-delimited `cat-file --batch` (no `-Z`) keeps Git 2.30 compatibility.
    let mut blobs = read_git_blob_specs_batch(worktree, &[&spec], false, &[])?;
    let blob = blobs.pop().expect("one spec yields one result");
    blob.map_err(|e| GitError::msg(format!("git blob '{spec}' is not valid UTF-8: {e}")))
}

/// `{rev}:./{path}` object spec for a validated revision and the literal (untrimmed) workspace-relative path.
fn rev_path_spec(rev: &str, path: &str) -> Result<String> {
    // An empty revision names the index (stage 0).
    let rev = if rev.is_empty() {
        ""
    } else {
        validate_git_rev(rev)?
    };
    let path = crate::path_policy::normalize_rel_path_exact(path)
        .ok_or_else(|| GitError::msg(format!("invalid relative git path '{path}'")))?;
    Ok(format!("{rev}:./{path}"))
}

/// Reads Git blobs in input order, preserving UTF-8 errors for individual objects.
pub fn read_git_blobs_utf8_batch(
    worktree: &Path,
    oids: &[&str],
) -> Result<Vec<std::result::Result<Option<String>, std::string::FromUtf8Error>>> {
    for oid in oids {
        if oid.is_empty() || !oid.bytes().all(|b| b.is_ascii_hexdigit()) {
            return Err(GitError::msg(format!("invalid git blob oid '{oid}'")));
        }
    }
    read_git_blob_specs_batch(worktree, oids, false, &[])
}

/// Reads blobs at revision/path pairs in one batch (with extra Git `env`, e.g. alternate objects) while preserving individual UTF-8 errors.
pub fn read_git_blobs_at_paths_batch(
    worktree: &Path,
    paths: &[(&str, &str)],
    env: &[(&str, &str)],
) -> Result<Vec<Result<Option<String>>>> {
    let specs: Vec<Result<String>> = paths
        .iter()
        .map(|&(rev, path)| rev_path_spec(rev, path))
        .collect();
    let refs: Vec<_> = specs
        .iter()
        .filter_map(|spec| spec.as_deref().ok())
        .collect();
    let mut blobs = read_git_blob_specs_batch(worktree, &refs, true, env)?.into_iter();
    Ok(specs
        .into_iter()
        .map(|spec| match spec {
            Ok(_) => blobs
                .next()
                .expect("batch preserves input length")
                .map_err(GitError::from),
            Err(err) => Err(err),
        })
        .collect())
}

/// Return immutable object IDs for revision/path pairs in a single Git process.
pub fn git_object_ids_at_paths_batch(
    worktree: &Path,
    paths: &[(&str, &str)],
) -> Result<Vec<Option<String>>> {
    if paths.is_empty() {
        return Ok(Vec::new());
    }
    let mut input = Vec::new();
    for &(rev, path) in paths {
        input.extend_from_slice(rev_path_spec(rev, path)?.as_bytes());
        input.push(0);
    }
    let out = run_git_raw(
        worktree,
        &["cat-file", "--batch-check", "-Z"],
        None,
        &[],
        Some(&input),
    )?;
    if !out.status.success() {
        return Err(GitError::msg(format!(
            "git cat-file --batch-check failed: {}",
            String::from_utf8_lossy(&out.stderr)
        )));
    }
    let records: Vec<_> = out
        .stdout
        .split(|&b| b == 0)
        .filter(|s| !s.is_empty())
        .collect();
    if records.len() != paths.len() {
        return Err(GitError::msg(
            "git batch-check returned an unexpected number of records",
        ));
    }
    records
        .into_iter()
        .map(|record| {
            if record.ends_with(b" missing") {
                return Ok(None);
            }
            let oid = record
                .split(|&b| b == b' ')
                .next()
                .ok_or_else(|| GitError::msg("missing Git object ID"))?;
            let oid = std::str::from_utf8(oid)?;
            let validated = GitOid::new(oid).map_err(|_| GitError::msg("invalid Git object ID"))?;
            Ok(Some(validated.as_str().to_owned()))
        })
        .collect()
}

impl super::GitWorktree {
    /// Reads raw blob bytes for `oids` in one `git cat-file --batch` call with optional index and env overrides.
    pub fn read_blobs_bytes_batch(
        &self,
        oids: &[&str],
        index_file: Option<&Path>,
        env: &[(&str, &str)],
    ) -> Result<Vec<Option<Vec<u8>>>> {
        read_git_blob_bytes_batch(&self.root, oids, false, index_file, env)
    }
}

fn read_git_blob_bytes_batch(
    worktree: &Path,
    oids: &[&str],
    nul: bool,
    index_file: Option<&Path>,
    env: &[(&str, &str)],
) -> Result<Vec<Option<Vec<u8>>>> {
    if oids.is_empty() {
        return Ok(Vec::new());
    }
    let (delim, delim_slice, args): (u8, &[u8], &[&str]) = if nul {
        (0, b"\0", &["cat-file", "--batch", "-Z"])
    } else {
        (b'\n', b"\n", &["cat-file", "--batch"])
    };
    let mut stdin_bytes = Vec::new();
    for oid in oids {
        stdin_bytes.extend_from_slice(oid.as_bytes());
        stdin_bytes.push(delim);
    }
    let output = super::exec::run_git_bounded_with_token(
        worktree,
        args,
        super::exec::GitExecOpts {
            index_file,
            extra_env: env,
            stdin_bytes: Some(&stdin_bytes),
            read_only: true,
            ..super::exec::GitExecOpts::default()
        },
    )?;
    if !output.status.success() {
        return Err(GitError::msg(format!(
            "git cat-file --batch failed: stderr: {}; stdout: {}",
            String::from_utf8_lossy(&output.stderr),
            String::from_utf8_lossy(&output.stdout)
        )));
    }
    let mut remaining = output.stdout.as_slice();
    let mut results = Vec::with_capacity(oids.len());
    for _ in oids {
        let header_end = remaining
            .iter()
            .position(|&b| b == delim)
            .ok_or_else(|| GitError::msg("missing git batch header newline"))?;
        let header = std::str::from_utf8(&remaining[..header_end])
            .map_err(|e| GitError::msg(format!("invalid git batch header: {e}")))?;
        remaining = &remaining[header_end + 1..];
        if header.ends_with(" missing") {
            results.push(None);
            continue;
        }
        let mut parts = header.split_whitespace();
        parts
            .next()
            .ok_or_else(|| GitError::msg("missing git batch object"))?;
        let kind = parts
            .next()
            .ok_or_else(|| GitError::msg("missing git batch object kind"))?;
        let size: usize = parts
            .next()
            .ok_or_else(|| GitError::msg("missing git batch object size"))?
            .parse()
            .map_err(|e| GitError::msg(format!("invalid git batch object size: {e}")))?;
        let data = remaining
            .get(..size)
            .ok_or_else(|| GitError::msg("truncated git batch object"))?;
        results.push((kind == "blob").then(|| data.to_vec()));
        remaining = remaining
            .get(size..)
            .and_then(|rest| rest.strip_prefix(delim_slice))
            .ok_or_else(|| GitError::msg("missing git batch object terminator"))?;
    }
    Ok(results)
}

fn read_git_blob_specs_batch(
    worktree: &Path,
    oids: &[&str],
    nul: bool,
    env: &[(&str, &str)],
) -> Result<Vec<std::result::Result<Option<String>, std::string::FromUtf8Error>>> {
    Ok(read_git_blob_bytes_batch(worktree, oids, nul, None, env)?
        .into_iter()
        .map(|opt| match opt {
            Some(bytes) => String::from_utf8(bytes).map(Some),
            None => Ok(None),
        })
        .collect())
}

/// Computes a unified diff (`-U{context_lines}`) for a confined relative path against `baseline_rev`.
///
/// Supports tracked changes, untracked live files (absent or present in `baseline_rev`),
/// deleted files, and executable mode changes (`100644`/`100755`) without `/tmp` collisions.
pub fn diff_worktree_file_against_rev(
    worktree: &Path,
    baseline_rev: &str,
    rel_path: &str,
    context_lines: usize,
) -> Result<String> {
    let rev = validate_git_rev(baseline_rev)?;
    let norm_rel = crate::path_policy::normalize_rel_path_exact(rel_path)
        .ok_or_else(|| GitError::msg(format!("invalid relative delta path '{rel_path}'")))?;
    let live_path = crate::fs::confined_io::checked_child(worktree, Path::new(&norm_rel))?;

    let tree_spec = format!("{rev}^{{tree}}");
    let tree_out = run_git_raw(
        worktree,
        &["rev-parse", "--verify", &tree_spec],
        None,
        &[],
        None,
    )?;
    if !tree_out.status.success() {
        return Err(GitError::msg(format!(
            "delta baseline must resolve to a valid git commit or tree: {}",
            super::exec::format_git_failure(
                &["rev-parse", "--verify", &tree_spec],
                worktree,
                &tree_out
            )
        )));
    }
    let tree_oid = String::from_utf8_lossy(&tree_out.stdout).trim().to_owned();
    let unified_arg = format!("--unified={context_lines}");

    let live_meta = match std::fs::symlink_metadata(&live_path) {
        Ok(meta) => {
            if meta.file_type().is_symlink() || !meta.is_file() {
                return Err(GitError::msg(format!(
                    "delta path '{}' must name a regular file",
                    live_path.display()
                )));
            }
            Some(meta)
        }
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => None,
        Err(err) => return Err(err.into()),
    };

    let is_untracked = if live_meta.is_some() {
        let untracked = run_git_raw(
            worktree,
            &[
                "--literal-pathspecs",
                "ls-files",
                "--others",
                "--exclude-standard",
                "--",
                &norm_rel,
            ],
            None,
            &[],
            None,
        )?;
        if !untracked.status.success() {
            return Err(GitError::msg(format!(
                "git ls-files failed in '{}': {}",
                worktree.display(),
                String::from_utf8_lossy(&untracked.stderr).trim()
            )));
        }
        !untracked.stdout.is_empty()
    } else {
        false
    };

    if !is_untracked {
        let out = run_git_raw(
            worktree,
            &[
                "--no-pager",
                "--literal-pathspecs",
                "diff",
                "--no-ext-diff",
                "--no-textconv",
                &unified_arg,
                &tree_oid,
                "--",
                &norm_rel,
            ],
            None,
            &[],
            None,
        )?;
        if !out.status.success() {
            return Err(GitError::msg(format!(
                "git delta failed in '{}': {}",
                worktree.display(),
                String::from_utf8_lossy(&out.stderr).trim()
            )));
        }
        return String::from_utf8(out.stdout).map_err(|e| {
            GitError::msg(format!(
                "git delta output for '{norm_rel}' is not valid UTF-8: {e}"
            ))
        });
    }

    let live_meta = live_meta.expect("untracked file must exist on disk");
    let abs_str = live_path
        .to_str()
        .ok_or_else(|| GitError::msg("delta file path is not valid UTF-8"))?;
    let baseline_entry = baseline_blob_entry(worktree, &tree_oid, &norm_rel)?;
    let Some((baseline_mode, blob_oid)) = baseline_entry else {
        let out = run_no_index_diff(worktree, &unified_arg, None, abs_str)?;
        return String::from_utf8(out).map_err(|e| {
            GitError::msg(format!(
                "git untracked delta output for '{norm_rel}' is not valid UTF-8: {e}"
            ))
        });
    };

    let baseline_blob = run_git_raw(worktree, &["cat-file", "blob", &blob_oid], None, &[], None)?;
    if !baseline_blob.status.success() {
        return Err(GitError::msg(format!(
            "git cat-file baseline blob failed: {}",
            String::from_utf8_lossy(&baseline_blob.stderr).trim()
        )));
    }
    let current_bytes = std::fs::read(&live_path)?;
    #[cfg(unix)]
    let live_mode = {
        use std::os::unix::fs::PermissionsExt;
        if live_meta.permissions().mode() & 0o111 != 0 {
            "100755"
        } else {
            "100644"
        }
    };
    #[cfg(not(unix))]
    let live_mode = {
        let _ = live_meta;
        baseline_mode.as_str()
    };
    let mode_changed =
        baseline_mode != live_mode && matches!(baseline_mode.as_str(), "100644" | "100755");
    if current_bytes == baseline_blob.stdout {
        return Ok(if mode_changed {
            format!("diff --git a/{norm_rel} b/{norm_rel}\nold mode {baseline_mode}\nnew mode {live_mode}\n")
        } else {
            String::new()
        });
    }

    let tmp_dir = crate::fs::temp::ScopedTempDir::create("contextunity-delta")?;
    let tmp_path = tmp_dir.write_private_file("baseline", &baseline_blob.stdout)?;
    let tmp_str = tmp_path
        .to_str()
        .ok_or_else(|| GitError::msg("temp delta path is not UTF-8"))?;
    let raw = run_no_index_diff(worktree, &unified_arg, Some(tmp_str), abs_str)?;
    let text = String::from_utf8(raw).map_err(|e| {
        GitError::msg(format!(
            "git baseline untracked delta output for '{norm_rel}' is not valid UTF-8: {e}"
        ))
    })?;
    Ok(normalize_no_index_mode_headers(
        &text,
        &baseline_mode,
        live_mode,
        mode_changed,
    ))
}

fn baseline_blob_entry(
    worktree: &Path,
    tree_oid: &str,
    norm_rel: &str,
) -> Result<Option<(String, String)>> {
    let out = run_git_raw(
        worktree,
        &[
            "--literal-pathspecs",
            "ls-tree",
            "-z",
            tree_oid,
            "--",
            norm_rel,
        ],
        None,
        &[],
        None,
    )?;
    if !out.status.success() {
        return Ok(None);
    }
    for record in out.stdout.split(|b| *b == 0).filter(|r| !r.is_empty()) {
        if let Some((mode, kind, oid, _)) = parse_ls_tree_z_record(record) {
            if kind == "blob" {
                return Ok(Some((mode, oid)));
            }
        }
    }
    Ok(None)
}

fn run_no_index_diff(
    worktree: &Path,
    unified_arg: &str,
    baseline_tmp: Option<&str>,
    live_abs: &str,
) -> Result<Vec<u8>> {
    #[cfg(not(unix))]
    let _empty_guard = if baseline_tmp.is_none() {
        let dir = crate::fs::temp::ScopedTempDir::create("contextunity-delta")?;
        let empty = dir.write_private_file("empty", b"")?;
        Some((dir, empty))
    } else {
        None
    };
    let lhs = match baseline_tmp {
        Some(path) => path,
        None => {
            #[cfg(unix)]
            {
                "/dev/null"
            }
            #[cfg(not(unix))]
            {
                _empty_guard
                    .as_ref()
                    .and_then(|(_, p)| p.to_str())
                    .ok_or_else(|| GitError::msg("empty delta path is not UTF-8"))?
            }
        }
    };
    let out = run_git_raw(
        worktree,
        &[
            "--no-pager",
            "diff",
            "--no-index",
            "--no-ext-diff",
            "--no-textconv",
            unified_arg,
            "--",
            lhs,
            live_abs,
        ],
        None,
        &[],
        None,
    )?;
    if !matches!(out.status.code(), Some(0 | 1)) {
        return Err(GitError::msg(format!(
            "git no-index delta failed in '{}': {}",
            worktree.display(),
            String::from_utf8_lossy(&out.stderr).trim()
        )));
    }
    Ok(out.stdout)
}

fn normalize_no_index_mode_headers(
    text: &str,
    baseline_mode: &str,
    live_mode: &str,
    mode_changed: bool,
) -> String {
    let mut out = String::with_capacity(text.len() + 48);
    let mut in_header = true;
    let mut inserted = false;
    for line in text.split_inclusive('\n') {
        if in_header {
            if line.starts_with("--- ")
                || line.starts_with("@@ ")
                || line.starts_with("Binary files ")
                || line.starts_with("GIT binary patch")
            {
                if mode_changed && !inserted {
                    out.push_str(&format!("old mode {baseline_mode}\nnew mode {live_mode}\n"));
                    inserted = true;
                }
                in_header = false;
            } else if line.starts_with("old mode ") || line.starts_with("new mode ") {
                continue;
            } else if mode_changed && !inserted && line.starts_with("index ") {
                out.push_str(&format!("old mode {baseline_mode}\nnew mode {live_mode}\n"));
                inserted = true;
            }
        }
        out.push_str(line);
    }
    if mode_changed && !inserted {
        if let Some(nl) = out.find('\n') {
            out.insert_str(
                nl + 1,
                &format!("old mode {baseline_mode}\nnew mode {live_mode}\n"),
            );
        }
    }
    out
}

/// Materializes the Git tree at `rev` into a confined RAII temporary directory without mutating
/// `worktree`. Fails closed on missing/malformed refs, submodules (`160000`), non-blobs, or path
/// traversal entries. When `skip_symlinks` is `true`, symlink entries (`120000`) are skipped
/// instead of failing or creating symlinks on disk; when `false`, symlinks fail closed with
/// `BASELINE_SYMLINK_REJECTED`. Returns `(canonical_oid, ScopedTempDir)`.
pub fn materialize_git_tree(
    worktree: &Path,
    rev: &str,
    prefix: &str,
    skip_symlinks: bool,
) -> Result<(String, crate::fs::temp::ScopedTempDir)> {
    let oid = super::history::resolve_git_tree_or_commit(worktree, rev)?;
    let ls = run_git_raw(worktree, &["ls-tree", "-r", "-z", &oid], None, &[], None)?;
    if !ls.status.success() {
        return Err(GitError::msg(format!(
            "git ls-tree failed for '{rev}': {}",
            String::from_utf8_lossy(&ls.stderr).trim()
        )));
    }
    let mut entries: Vec<(String, String)> = Vec::new();
    for rec in ls.stdout.split(|&b| b == 0).filter(|r| !r.is_empty()) {
        let (mode, kind, obj_oid, raw_path) = parse_ls_tree_z_record(rec)
            .ok_or_else(|| GitError::msg("malformed git ls-tree record"))?;
        let rel = std::str::from_utf8(raw_path)
            .map_err(|e| GitError::msg(format!("non-UTF-8 path in baseline tree: {e}")))?;
        let rel_path = Path::new(rel);
        if !crate::fs::workspace_paths::is_normalized_relative(rel_path) || rel == ".git" {
            return Err(GitError::msg(format!(
                "BASELINE_PATH_REJECTED: unsafe path '{rel}' in baseline ref '{rev}'"
            )));
        }
        if mode == "120000" {
            if skip_symlinks {
                continue;
            }
            return Err(GitError::msg(format!(
                "BASELINE_SYMLINK_REJECTED: baseline ref '{rev}' contains a symlink entry"
            )));
        }
        if mode == "160000" {
            return Err(GitError::msg(format!(
                "BASELINE_SUBMODULE_REJECTED: baseline ref '{rev}' contains a submodule entry '{raw_path:?}'"
            )));
        }
        if kind != "blob" {
            return Err(GitError::msg(format!(
                "BASELINE_NON_BLOB_REJECTED: baseline ref '{rev}' contains non-blob entry ({kind})"
            )));
        }
        entries.push((rel.to_owned(), obj_oid));
    }
    let tmp = crate::fs::temp::ScopedTempDir::create(prefix)?;
    let oid_refs: Vec<&str> = entries.iter().map(|(_, o)| o.as_str()).collect();
    let blobs = read_git_blob_bytes_batch(worktree, &oid_refs, false, None, &[])?;
    for ((rel, obj_oid), blob) in entries.iter().zip(blobs) {
        let Some(bytes) = blob else {
            return Err(GitError::msg(format!(
                "BASELINE_BLOB_MISSING: baseline ref '{rev}' is missing blob '{obj_oid}' for '{rel}'"
            )));
        };
        crate::fs::atomic::write_new_confined(tmp.path(), Path::new(rel), &bytes)?;
    }
    Ok((oid, tmp))
}
