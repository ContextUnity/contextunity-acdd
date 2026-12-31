//! Git change view capture: diff parsing, postimage verification, and the snapshot fingerprint.

use crate::models::tags::NodeKind;
use crate::store::{
    commitments::{read_metadata, MetadataKey, MAX_QUERY_RESULT_BYTES},
    source,
};
use acdd_core::{config, git, path_policy::WorkspacePathPolicy};
use anyhow::{bail, Context, Result};
use rusqlite::{Connection, OptionalExtension};
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::path::{Component, Path};

const MAX_CHANGE_FILES: usize = 100;
const MAX_GIT_DIFF_BYTES: usize = MAX_QUERY_RESULT_BYTES;

#[derive(Clone, Debug)]
pub(super) struct ChangedRange {
    pub(super) path: String,
    pub(super) start: usize,
    pub(super) end: usize,
}

#[derive(Clone, Debug)]
struct ParsedHunk {
    added_range: Option<(usize, usize)>,
    deleted_only: bool,
}

struct HunkState {
    added_range: Option<(usize, usize)>,
    removed: bool,
    added: bool,
    old_remaining: usize,
    new_remaining: usize,
}

#[derive(Clone, Debug)]
pub(super) struct ChangedFile {
    pub(super) status: String,
    pub(super) path: String,
    pub(super) old_path: Option<String>,
    pub(super) ranges: Vec<ChangedRange>,
}

pub(super) struct ChangeSnapshot {
    pub(super) mode: String,
    pub(super) files: Vec<ChangedFile>,
    pub(super) ranges: Vec<ChangedRange>,
    pub(super) unmapped: Vec<Value>,
    pub(super) fingerprint: String,
    pub(super) exposure: source::PathExposureFilter,
}

fn append_fingerprint(hasher: &mut Sha256, bytes: &[u8]) {
    hasher.update((bytes.len() as u64).to_le_bytes());
    hasher.update(bytes);
}

fn git_bytes(root: &Path, args: &[String], context: &str) -> Result<Vec<u8>> {
    let args = args.iter().map(String::as_str).collect::<Vec<_>>();
    let output = git::git_command(root, &args)?;
    if !output.status.success() {
        bail!(
            "Git {context} failed: {}",
            String::from_utf8_lossy(&output.stderr).trim()
        );
    }
    Ok(output.stdout)
}

fn git_diff_prefix(mode: &str, base_oid: Option<&str>) -> Vec<String> {
    let mut args = vec!["diff".to_owned()];
    if let Some(oid) = base_oid {
        args.push(oid.to_owned());
        return args;
    }
    match mode {
        "staged" => args.push("--cached".to_owned()),
        "head" => args.push("HEAD".to_owned()),
        _ => {}
    }
    args
}

fn valid_workspace_path(value: &str) -> bool {
    !value.is_empty()
        && config::safe_relative(Path::new(value))
        && Path::new(value)
            .components()
            .all(|component| matches!(component, Component::Normal(_)))
}

fn path_is_within(path: &str, scope: Option<&str>) -> bool {
    scope.is_none_or(|scope| path == scope || path.starts_with(&format!("{scope}/")))
}

fn next_nul_field<'a>(bytes: &'a [u8], offset: &mut usize) -> Option<&'a [u8]> {
    if *offset >= bytes.len() {
        return None;
    }
    let rest = &bytes[*offset..];
    let length = rest
        .iter()
        .position(|byte| *byte == 0)
        .unwrap_or(rest.len());
    *offset += length.saturating_add(1);
    Some(&rest[..length])
}

fn parse_name_status(bytes: &[u8]) -> Result<Vec<(String, String, Option<String>)>> {
    let mut offset = 0;
    let mut changes = Vec::new();
    while let Some(status) = next_nul_field(bytes, &mut offset) {
        if status.is_empty() {
            continue;
        }
        let status = std::str::from_utf8(status).context("Git returned a non-UTF-8 status")?;
        let first = next_nul_field(bytes, &mut offset)
            .context("Git returned an incomplete NUL-delimited change status")?;
        if status.starts_with('R') || status.starts_with('C') {
            let second = next_nul_field(bytes, &mut offset)
                .context("Git returned an incomplete rename status")?;
            let old_path = std::str::from_utf8(first)
                .context("Git change paths must be valid UTF-8")?
                .to_owned();
            let path = std::str::from_utf8(second)
                .context("Git change paths must be valid UTF-8")?
                .to_owned();
            changes.push((status.to_owned(), path, Some(old_path)));
        } else {
            let path = std::str::from_utf8(first)
                .context("Git change paths must be valid UTF-8")?
                .to_owned();
            changes.push((status.to_owned(), path, None));
        }
    }
    Ok(changes)
}

fn push_hunk(hunks: &mut Vec<ParsedHunk>, current: &mut Option<HunkState>) {
    if let Some(state) = current.take() {
        hunks.push(ParsedHunk {
            added_range: state.added.then_some(state.added_range).flatten(),
            deleted_only: state.removed && !state.added,
        });
    }
}

fn parse_hunk_ranges(patch: &[u8]) -> Vec<ParsedHunk> {
    let mut hunks = Vec::new();
    let mut current: Option<HunkState> = None;
    let text = String::from_utf8_lossy(patch);
    for line in text.lines() {
        if let Some(header) = line.strip_prefix("@@ -") {
            push_hunk(&mut hunks, &mut current);
            let Some((old_range, new_range)) = header.split_once(" +") else {
                continue;
            };
            let old_range = old_range.split_whitespace().next().unwrap_or_default();
            let (_, old_count) = old_range.split_once(',').unwrap_or((old_range, "1"));
            let Ok(old_remaining) = old_count.parse::<usize>() else {
                continue;
            };
            let new_range = new_range.split_whitespace().next().unwrap_or_default();
            let (start, count) = new_range
                .split_once(',')
                .map_or((new_range, "1"), |(start, count)| (start, count));
            let (Ok(start), Ok(new_remaining)) = (start.parse::<usize>(), count.parse::<usize>())
            else {
                continue;
            };
            current = Some(HunkState {
                added_range: if new_remaining > 0 {
                    start.checked_add(new_remaining - 1).map(|end| (start, end))
                } else {
                    None
                },
                removed: false,
                added: false,
                old_remaining,
                new_remaining,
            });
            if old_remaining == 0 && new_remaining == 0 {
                push_hunk(&mut hunks, &mut current);
            }
            continue;
        }
        if let Some(state) = current.as_mut() {
            match line.as_bytes().first() {
                Some(b'+') => {
                    state.added = true;
                    state.new_remaining = state.new_remaining.saturating_sub(1);
                }
                Some(b'-') => {
                    state.removed = true;
                    state.old_remaining = state.old_remaining.saturating_sub(1);
                }
                Some(b' ') => {
                    state.old_remaining = state.old_remaining.saturating_sub(1);
                    state.new_remaining = state.new_remaining.saturating_sub(1);
                }
                _ => {}
            }
            if state.old_remaining == 0 && state.new_remaining == 0 {
                push_hunk(&mut hunks, &mut current);
            }
        }
    }
    push_hunk(&mut hunks, &mut current);
    hunks
}

fn unmapped_change(path: &str, reason: &str, old_path: Option<&str>) -> Value {
    let mut item = json!({"path":path,"reason":reason});
    if let Some(old_path) = old_path {
        item["old_path"] = json!(old_path);
    }
    item
}

fn indexed_file_digest(conn: &Connection, path: &str) -> Result<Option<String>> {
    Ok(conn
        .query_row(
            "SELECT digest FROM files WHERE path=?1 AND status='indexed'",
            [path],
            |row| row.get(0),
        )
        .optional()?)
}

fn range_has_indexed_symbol(
    conn: &Connection,
    path: &str,
    start: usize,
    end: usize,
) -> Result<bool> {
    let found: i64 = conn.query_row(
        &format!(
            "SELECT EXISTS(SELECT 1 FROM nodes n JOIN path_dictionary p ON p.path_id=n.path_id WHERE p.path=?1 AND n.kind NOT IN('{module}','file') AND n.line<=?3 AND n.end_line>=?2)",
            module = NodeKind::Module.as_str(),
        ),
        rusqlite::params![path, i64::try_from(start)?, i64::try_from(end)?],
        |row| row.get(0),
    )?;
    Ok(found != 0)
}

fn worktree_postimage(root: &Path, adapter: &config::Adapter, path: &str) -> Result<Vec<u8>> {
    source::read_confined_source_bytes(
        root,
        adapter,
        path,
        config::MAX_FILE_BYTES,
        "change postimage unavailable",
        "change postimage exceeds the indexed file byte budget",
    )
}

fn load_change_postimage(
    root: &Path,
    adapter: &config::Adapter,
    mode: &str,
    base_oid: Option<&str>,
    status: &str,
    path: &str,
) -> Result<Option<Vec<u8>>> {
    if status.starts_with('D') {
        Ok(None)
    } else if base_oid.is_none() && mode == "staged" {
        let output = git::git_command(root, &["show", &format!(":0:{path}")])?;
        Ok(output.status.success().then_some(output.stdout))
    } else {
        Ok(worktree_postimage(root, adapter, path).ok()) // allow-discard: deleted/unreadable worktree file yields None postimage
    }
}

fn map_changed_file_ranges(
    conn: &Connection,
    file: &ChangedFile,
    patch: &[u8],
    hunks: &[ParsedHunk],
    postimage: Option<&[u8]>,
    ranges: &mut Vec<ChangedRange>,
    unmapped: &mut Vec<Value>,
) -> Result<()> {
    let indexed_digest = indexed_file_digest(conn, &file.path)?;
    if let Some(reason) = unmapped_reason(&file.status, patch, hunks, postimage, indexed_digest) {
        unmapped.push(unmapped_change(
            &file.path,
            reason,
            file.old_path.as_deref(),
        ));
        return Ok(());
    }
    let deleted = hunks.iter().filter(|hunk| hunk.deleted_only).count();
    unmapped.extend(
        (0..deleted)
            .map(|_| unmapped_change(&file.path, "deleted_range", file.old_path.as_deref())),
    );
    for range in &file.ranges {
        if range_has_indexed_symbol(conn, &range.path, range.start, range.end)? {
            ranges.push(range.clone());
            continue;
        }
        let mut item = unmapped_change(&file.path, "no_indexed_symbol", file.old_path.as_deref());
        item["start"] = json!(range.start);
        item["end"] = json!(range.end);
        unmapped.push(item);
    }
    Ok(())
}

pub(super) fn collect_change_snapshot(
    conn: &Connection,
    root: &Path,
    mode: &str,
    path_scope: Option<&str>,
    base: Option<&str>,
    policy: Option<&WorkspacePathPolicy>,
    allow_tree_base: bool,
) -> Result<ChangeSnapshot> {
    anyhow::ensure!(
        matches!(mode, "staged" | "unstaged" | "head"),
        "changes must be staged, unstaged, or head"
    );
    if let Some(path) = path_scope {
        let valid = valid_workspace_path(path);
        anyhow::ensure!(valid, "path must be workspace-relative");
    }
    git::ensure_git_repo(root)?;
    let base_oid = base
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(|rev| {
            if allow_tree_base {
                git::resolve_git_tree_or_commit(root, rev)
            } else {
                git::resolve_git_commit(root, rev)
            }
        })
        .transpose()?;
    let adapter = config::load_adapter_index_only(root, None)?;
    let exposure = source::PathExposureFilter::new(root, &adapter, policy)?;
    let graph_generation = read_metadata(conn, MetadataKey::OutputRoot)?;
    let mut fingerprint = Sha256::new();
    fingerprint.update(b"acdd-impact-git-change-view-v2");
    append_fingerprint(&mut fingerprint, graph_generation.as_bytes());
    append_fingerprint(&mut fingerprint, mode.as_bytes());
    append_fingerprint(
        &mut fingerprint,
        base_oid.as_deref().unwrap_or("").as_bytes(),
    );
    append_fingerprint(&mut fingerprint, path_scope.unwrap_or("").as_bytes());
    append_fingerprint(&mut fingerprint, exposure.fingerprint().as_bytes());

    if base_oid.is_none() && mode == "head" && git::git_head_oid(root)?.is_none() {
        return Ok(ChangeSnapshot {
            mode: mode.to_owned(),
            files: Vec::new(),
            ranges: Vec::new(),
            unmapped: Vec::new(),
            fingerprint: hex::encode(fingerprint.finalize()),
            exposure,
        });
    }

    let mut status_args = git_diff_prefix(mode, base_oid.as_deref());
    status_args.extend([
        "--name-status".to_owned(),
        "-z".to_owned(),
        "--find-renames".to_owned(),
    ]);
    if let Some(path) = path_scope {
        status_args.push("--".to_owned());
        status_args.push(path.to_owned());
    }
    let status_bytes = git_bytes(root, &status_args, "change status")?;
    let changes: Vec<_> = parse_name_status(&status_bytes)?
        .into_iter()
        .filter(|(_, path, _)| path_is_within(path, path_scope) && exposure.is_allowed(path))
        .map(|(status, path, old_path)| {
            let safe_old = old_path.filter(|old| exposure.is_allowed(old));
            (status, path, safe_old)
        })
        .collect();
    anyhow::ensure!(
        changes.len() <= MAX_CHANGE_FILES,
        "Git change view exceeds the {MAX_CHANGE_FILES}-file work budget"
    );

    let mut files = Vec::with_capacity(changes.len());
    let mut ranges = Vec::new();
    let mut unmapped = Vec::new();
    let mut total_diff_bytes = status_bytes.len();
    for (status, path, old_path) in changes {
        let mut patch_args = git_diff_prefix(mode, base_oid.as_deref());
        patch_args.extend([
            "--unified=0".to_owned(),
            "--no-ext-diff".to_owned(),
            "--no-textconv".to_owned(),
            "--no-color".to_owned(),
            "--find-renames".to_owned(),
            "--".to_owned(),
            path.clone(),
        ]);
        let is_copy_or_rename = matches!(status.as_bytes().first(), Some(b'R' | b'C'));
        patch_args.extend(old_path.clone().filter(|_| is_copy_or_rename));
        let patch = git_bytes(root, &patch_args, "change diff")?;
        total_diff_bytes = total_diff_bytes.saturating_add(patch.len());
        anyhow::ensure!(
            total_diff_bytes <= MAX_GIT_DIFF_BYTES,
            "Git change diff exceeds the 8 MiB work budget"
        );
        let hunks = parse_hunk_ranges(&patch);
        let postimage =
            load_change_postimage(root, &adapter, mode, base_oid.as_deref(), &status, &path)?;
        for field in [status.as_bytes(), path.as_bytes()] {
            append_fingerprint(&mut fingerprint, field);
        }
        append_fingerprint(
            &mut fingerprint,
            old_path.as_deref().unwrap_or("").as_bytes(),
        );
        append_fingerprint(&mut fingerprint, &patch);
        append_fingerprint(&mut fingerprint, postimage.as_deref().unwrap_or_default());

        let file = ChangedFile {
            ranges: hunks
                .iter()
                .filter_map(|hunk| hunk.added_range)
                .map(|(start, end)| ChangedRange {
                    path: path.clone(),
                    start,
                    end,
                })
                .collect(),
            status,
            path,
            old_path,
        };
        map_changed_file_ranges(
            conn,
            &file,
            &patch,
            &hunks,
            postimage.as_deref(),
            &mut ranges,
            &mut unmapped,
        )?;
        files.push(file);
    }
    Ok(ChangeSnapshot {
        mode: mode.to_owned(),
        files,
        ranges,
        unmapped,
        fingerprint: hex::encode(fingerprint.finalize()),
        exposure,
    })
}

fn unmapped_reason(
    status: &str,
    patch: &[u8],
    hunks: &[ParsedHunk],
    postimage: Option<&[u8]>,
    indexed_digest: Option<String>,
) -> Option<&'static str> {
    let is_binary = [b"GIT binary patch".as_slice(), b"Binary files"]
        .iter()
        .any(|marker| patch.windows(marker.len()).any(|window| window == *marker));
    if status.starts_with('D') {
        Some("deleted_range")
    } else if is_binary || postimage.is_some_and(|bytes| std::str::from_utf8(bytes).is_err()) {
        Some("binary")
    } else if hunks.is_empty() {
        Some(if status.starts_with('R') {
            "rename_only"
        } else {
            "no_changed_lines"
        })
    } else if postimage.is_none() {
        Some("unavailable_postimage")
    } else if indexed_digest.is_none() {
        Some("unindexed_path")
    } else if indexed_digest != postimage.map(crate::store::commitments::hash) {
        Some("snapshot_mismatch")
    } else {
        None
    }
}
