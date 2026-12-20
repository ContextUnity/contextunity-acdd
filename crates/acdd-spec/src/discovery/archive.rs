//! Archived spec collection from Git `HEAD` or confined disk.

use super::confined::read_confined_utf8;
use super::repos::is_git_repo;
use crate::schema::resolve_spec_schema;
use crate::spec::{parse_spec_for_roadmap, SpecDocument, SpecStatus};
use acdd_core::config::SpecConfig;
use acdd_core::errors::{AcddError, ErrorCode};
use acdd_core::fs::confined_io::checked_child;
use acdd_core::git::{
    list_git_tree_entries_multi, read_git_blobs_utf8_batch, resolve_git_tree_oid, GitTreeEntry,
};
use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::{Path, PathBuf};

/// Return `(col_name, rel_path, SpecDocument)` entries plus non-fatal I/O warnings.
pub type CollectedArchiveScan = (Vec<(String, String, SpecDocument)>, Vec<String>);

/// Return `true` when `doc` represents a completed archive specification.
pub(crate) fn is_completed_archive_doc(doc: &SpecDocument) -> bool {
    doc.status == SpecStatus::Completed
        && doc
            .closure
            .as_ref()
            .is_none_or(|c| c.status == SpecStatus::Completed)
}

fn literal_git_prefix(pat: &str) -> String {
    let mut prefix_parts = Vec::new();
    for seg in pat.split('/') {
        if seg.contains('*') || seg.contains('?') || seg.contains('{') || seg.contains('[') {
            break;
        }
        prefix_parts.push(seg);
    }
    prefix_parts.join("/")
}

fn probe_disk_archive_dirs(
    ws_path: &Path,
    col: &SpecConfig,
    warnings: &mut Vec<String>,
) -> Result<Vec<(String, PathBuf)>, AcddError> {
    let resolved_dirs = col.resolve_dirs(ws_path).map_err(|err| {
        AcddError::new(
            ErrorCode::SpecSchemaInvalid,
            format!("spec collection failed confinement check: {err}"),
        )
    })?;
    let mut out = Vec::new();
    for dir in resolved_dirs {
        let Ok(rel_dir) = dir.strip_prefix(ws_path) else {
            continue;
        };
        let arch_rel_join = rel_dir.join("archive");
        match fs::symlink_metadata(ws_path.join(&arch_rel_join)) {
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => continue,
            Err(err) => {
                warnings.push(format!(
                    "{}: unable to stat archive directory: {err}",
                    arch_rel_join.display()
                ));
                continue;
            }
            Ok(_) => {}
        }
        let arch_dir = checked_child(ws_path, &arch_rel_join).map_err(|err| {
            AcddError::new(
                ErrorCode::SpecSchemaInvalid,
                format!(
                    "archive directory '{}' failed confinement check: {err}",
                    arch_rel_join.display()
                ),
            )
        })?;
        if !arch_dir.is_dir() {
            continue;
        }
        let read_dir = match fs::read_dir(&arch_dir) {
            Ok(rd) => rd,
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => continue,
            Err(err) => {
                warnings.push(format!(
                    "{}: unable to read archive directory: {err}",
                    arch_rel_join.display()
                ));
                continue;
            }
        };
        let mut entries = Vec::new();
        for item in read_dir {
            let entry = item.map_err(|err| {
                AcddError::new(
                    ErrorCode::SpecSchemaInvalid,
                    format!(
                        "{}: unable to read archive entry: {err}",
                        arch_rel_join.display()
                    ),
                )
            })?;
            entries.push(entry);
        }
        entries.sort_by_key(|e| e.file_name());
        for entry in entries {
            let p = entry.path();
            let ft = entry.file_type().map_err(|err| {
                AcddError::new(
                    ErrorCode::SpecSchemaInvalid,
                    format!("archive entry '{}' file_type failed: {err}", p.display()),
                )
            })?;
            if ft.is_symlink() {
                return Err(AcddError::new(
                    ErrorCode::SpecSchemaInvalid,
                    format!("archive entry '{}' must not be a symlink", p.display()),
                ));
            }
            let Ok(rel_native) = p.strip_prefix(ws_path) else {
                continue;
            };
            let checked = checked_child(ws_path, rel_native).map_err(|err| {
                AcddError::new(
                    ErrorCode::SpecSchemaInvalid,
                    format!(
                        "archive entry '{}' failed confinement check: {err}",
                        rel_native.display()
                    ),
                )
            })?;
            let Some(rel_utf8) = rel_native.to_str() else {
                return Err(AcddError::new(
                    ErrorCode::SpecSchemaInvalid,
                    format!(
                        "archive entry '{}' is not valid UTF-8",
                        rel_native.display()
                    ),
                ));
            };
            let rel_posix = rel_utf8.replace('\\', "/");
            if !col.is_direct_archive_file(&rel_posix) {
                continue;
            }
            out.push((rel_posix, checked));
        }
    }
    Ok(out)
}

fn is_admitted_git_collection_root(col: &SpecConfig, root_bytes: &[u8]) -> Result<bool, AcddError> {
    if root_bytes.is_empty()
        || root_bytes
            .split(|&b| b == b'/')
            .any(|seg| seg.is_empty() || seg == b"." || seg == b".." || seg.contains(&b'\\'))
    {
        return Ok(false);
    }
    match std::str::from_utf8(root_bytes) {
        Ok(root_str) => Ok(col.is_direct_archive_file(&format!("{root_str}/archive/_probe.md"))),
        Err(_) => {
            let lossy_root = String::from_utf8_lossy(root_bytes);
            if col.is_direct_archive_file(&format!("{lossy_root}/archive/_probe.md")) {
                Err(AcddError::new(
                    ErrorCode::SpecSchemaInvalid,
                    format!(
                        "committed Git archive directory '{lossy_root}/archive' is not valid UTF-8"
                    ),
                ))
            } else {
                Ok(false)
            }
        }
    }
}

fn list_collection_git_entries(
    ws_path: &Path,
    collections: &BTreeMap<String, SpecConfig>,
    disk_only: bool,
    head_oid: Option<&str>,
) -> Result<Option<Vec<GitTreeEntry>>, AcddError> {
    let in_git = !disk_only && (head_oid.is_some() || is_git_repo(ws_path));
    if !in_git {
        return Ok(None);
    }
    let tree_oid = match head_oid {
        Some(oid) => oid.to_owned(),
        None => resolve_git_tree_oid(ws_path, "HEAD")?,
    };
    let mut prefixes = Vec::new();
    for col in collections.values() {
        for pat in col.patterns() {
            let is_literal = !pat.contains(['*', '?', '{', '[']);
            let tree_prefix = if is_literal {
                pat.to_owned()
            } else {
                literal_git_prefix(pat)
            };
            if !prefixes.contains(&tree_prefix) {
                prefixes.push(tree_prefix);
            }
        }
    }
    let prefix_refs: Vec<&str> = prefixes.iter().map(String::as_str).collect();
    Ok(Some(list_git_tree_entries_multi(
        ws_path,
        &tree_oid,
        &prefix_refs,
    )?))
}

fn validate_and_collect_git_archive_entry(
    col_name: &str,
    col: &SpecConfig,
    entry: &GitTreeEntry,
    seen_paths: &mut BTreeSet<String>,
    git_entries: &mut Vec<(String, String, String)>,
) -> Result<(), AcddError> {
    let Some(slash_pos) = entry.raw_path.iter().rposition(|&b| b == b'/') else {
        return Ok(());
    };
    let (parent_bytes, file_bytes) = (
        &entry.raw_path[..slash_pos],
        &entry.raw_path[slash_pos + 1..],
    );
    if file_bytes == b"archive" {
        if is_admitted_git_collection_root(col, parent_bytes)? && entry.mode == "120000" {
            let raw_lossy = String::from_utf8_lossy(&entry.raw_path);
            return Err(AcddError::new(
                ErrorCode::SpecSchemaInvalid,
                format!("archive directory '{raw_lossy}' in Git tree must not be a symlink"),
            ));
        }
        return Ok(());
    }
    if !parent_bytes.ends_with(b"/archive") {
        return Ok(());
    }
    let root_bytes = &parent_bytes[..parent_bytes.len() - b"/archive".len()];
    if !is_admitted_git_collection_root(col, root_bytes)? {
        return Ok(());
    }
    let Ok(file_str) = std::str::from_utf8(file_bytes) else {
        if file_bytes.ends_with(b".md") || entry.mode == "120000" {
            return Err(AcddError::new(
                ErrorCode::SpecSchemaInvalid,
                format!(
                    "committed Git archive entry '{}' is not valid UTF-8",
                    String::from_utf8_lossy(&entry.raw_path)
                ),
            ));
        }
        return Ok(());
    };
    let raw_str = std::str::from_utf8(&entry.raw_path).map_err(|_| {
        AcddError::new(
            ErrorCode::SpecSchemaInvalid,
            format!(
                "committed Git archive entry '{}' is not valid UTF-8",
                String::from_utf8_lossy(&entry.raw_path)
            ),
        )
    })?;
    if entry.mode == "120000"
        && (file_str.trim_end().ends_with(".md")
            || (file_str.contains('\\') && file_str.ends_with(".md")))
    {
        return Err(AcddError::new(
            ErrorCode::SpecSchemaInvalid,
            format!("archive entry '{raw_str}' in Git tree must not be a symlink"),
        ));
    }
    if file_str.contains('\\') && file_str.ends_with(".md") {
        return Err(AcddError::new(
            ErrorCode::SpecSchemaInvalid,
            format!(
                "archive entry '{raw_str}' in Git tree has invalid or unsupported path characters"
            ),
        ));
    }
    if col.is_direct_archive_file(raw_str) && seen_paths.insert(raw_str.to_owned()) {
        git_entries.push((col_name.to_owned(), raw_str.to_owned(), entry.oid.clone()));
    }
    Ok(())
}

/// Visit all archived specification Markdown documents across `collections` (Git `HEAD` or confined disk).
pub(crate) fn visit_archived_specs<T>(
    ws_path: &Path,
    collections: &BTreeMap<String, SpecConfig>,
    disk_only: bool,
    head_oid: Option<&str>,
    warnings: &mut Vec<String>,
    mut visitor: impl FnMut(&str, String, &str) -> Option<T>,
) -> Result<Option<T>, AcddError> {
    let all_git_entries = list_collection_git_entries(ws_path, collections, disk_only, head_oid)?;
    let mut seen_paths = BTreeSet::new();
    let mut git_entries = Vec::new();
    for (col_name, col) in collections {
        let disk_entries = probe_disk_archive_dirs(ws_path, col, warnings)?;
        if let Some(tree_entries) = all_git_entries.as_deref() {
            for entry in tree_entries {
                validate_and_collect_git_archive_entry(
                    col_name,
                    col,
                    entry,
                    &mut seen_paths,
                    &mut git_entries,
                )?;
            }
            continue;
        }

        for (rel_posix, _) in disk_entries {
            if !seen_paths.insert(rel_posix.clone()) {
                continue;
            }
            let raw = read_confined_utf8(ws_path, &rel_posix)?;
            if let Some(res) = visitor(col_name, rel_posix, &raw) {
                return Ok(Some(res));
            }
        }
    }
    if !git_entries.is_empty() {
        return visit_git_archive_blobs(ws_path, git_entries, warnings, &mut visitor);
    }
    Ok(None)
}

fn visit_git_archive_blobs<T>(
    ws_path: &Path,
    git_entries: Vec<(String, String, String)>,
    warnings: &mut Vec<String>,
    visitor: &mut impl FnMut(&str, String, &str) -> Option<T>,
) -> Result<Option<T>, AcddError> {
    let oids: Vec<_> = git_entries.iter().map(|(_, _, oid)| oid.as_str()).collect();
    let blobs = read_git_blobs_utf8_batch(ws_path, &oids)
        .map_err(|err| AcddError::new(ErrorCode::ExternalGitDrift, err.to_string()))?;
    for ((col, path, oid), blob) in git_entries.into_iter().zip(blobs) {
        match blob {
            Ok(Some(raw)) => {
                if let Some(res) = visitor(&col, path, &raw) {
                    return Ok(Some(res));
                }
            }
            Ok(None) => warnings.push(format!(
                "enumerated committed archive '{path}' blob '{oid}' disappeared from HEAD"
            )),
            Err(err) => warnings.push(format!("{path}: failed reading git blob: {err}")),
        }
    }
    Ok(None)
}

/// Collect all archived spec documents across `collections`, ignoring unparseable legacy frontmatter in archive files.
pub fn collect_archived_specs(
    ws_path: &Path,
    collections: &BTreeMap<String, SpecConfig>,
    disk_only: bool,
    head_oid: Option<&str>,
) -> Result<CollectedArchiveScan, AcddError> {
    let mut out = Vec::new();
    let mut io_warnings = Vec::new();
    visit_archived_specs(
        ws_path,
        collections,
        disk_only,
        head_oid,
        &mut io_warnings,
        |col_name, rel_posix, raw| {
            let owning = collections
                .get_key_value(col_name)
                .map(|(k, v)| (k.as_str(), v));
            let schema = owning.and_then(|o| resolve_spec_schema(None, Some(o), collections).ok()); // allow-discard: fall back to schema-less roadmap parse
                                                                                                    // allow-discard: contract ignores unparseable legacy archive frontmatter
            if let Ok(doc) = parse_spec_for_roadmap(raw, schema.as_ref(), owning, collections) {
                out.push((col_name.to_owned(), rel_posix, doc));
            }
            None::<()>
        },
    )?;
    Ok((out, io_warnings))
}
