//! Archived spec collection from Git `HEAD` or confined disk.

use super::confined::read_confined_utf8;
use super::repos::is_git_repo;
use crate::config::SpecConfig;
use crate::errors::{AcddError, ErrorCode};
use crate::fs::confined_io::checked_child;
use crate::git::{
    list_git_tree_entries_multi, read_git_blobs_utf8_batch, resolve_git_tree_oid, GitTreeEntry,
};
use crate::spec::document::{parse_spec_for_roadmap, SpecDocument, SpecStatus};
use crate::spec::schema::resolve_spec_schema;
use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::{Path, PathBuf};

/// Placement of an archived specification inside a collection's `archive/` directory.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) enum ArchivePlacement {
    /// Direct child of `<collection>/archive/*.md`.
    Direct,
    /// Direct child of `<collection>/archive/superseded/*.md`.
    Superseded,
}

/// Discovered archived specification with its structural [`ArchivePlacement`].
#[derive(Debug, Clone)]
pub(crate) struct ArchivedSpec {
    pub(crate) col_name: String,
    pub(crate) rel_path: String,
    pub(crate) placement: ArchivePlacement,
    pub(crate) doc: SpecDocument,
}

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
) -> Result<Vec<(String, PathBuf, ArchivePlacement)>, AcddError> {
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
        collect_disk_archive_dir(
            ws_path,
            col,
            &arch_dir,
            &arch_rel_join,
            ArchivePlacement::Direct,
            warnings,
            &mut out,
        )?;
    }
    Ok(out)
}

fn collect_disk_archive_dir(
    ws_path: &Path,
    col: &SpecConfig,
    dir_path: &Path,
    rel_dir: &Path,
    placement: ArchivePlacement,
    warnings: &mut Vec<String>,
    out: &mut Vec<(String, PathBuf, ArchivePlacement)>,
) -> Result<(), AcddError> {
    let read_dir = match fs::read_dir(dir_path) {
        Ok(rd) => rd,
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => return Ok(()),
        Err(err) => {
            warnings.push(format!(
                "{}: unable to read archive directory: {err}",
                rel_dir.display()
            ));
            return Ok(());
        }
    };
    let mut entries = Vec::new();
    for item in read_dir {
        let entry = item.map_err(|err| {
            AcddError::new(
                ErrorCode::SpecSchemaInvalid,
                format!("{}: unable to read archive entry: {err}", rel_dir.display()),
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
        if placement == ArchivePlacement::Direct && ft.is_dir() && entry.file_name() == "superseded"
        {
            collect_disk_archive_dir(
                ws_path,
                col,
                &checked,
                rel_native,
                ArchivePlacement::Superseded,
                warnings,
                out,
            )?;
            continue;
        }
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
        let admitted = match placement {
            ArchivePlacement::Superseded => ft.is_file() && rel_posix.ends_with(".md"),
            ArchivePlacement::Direct => col.is_direct_archive_file(&rel_posix),
        };
        if !admitted {
            continue;
        }
        out.push((rel_posix, checked, placement));
    }
    Ok(())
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

fn reject_symlink_archive_dir(
    col: &SpecConfig,
    root_bytes: &[u8],
    entry: &GitTreeEntry,
) -> Result<(), AcddError> {
    if is_admitted_git_collection_root(col, root_bytes)? && entry.mode == "120000" {
        let raw_lossy = String::from_utf8_lossy(&entry.raw_path);
        return Err(AcddError::new(
            ErrorCode::SpecSchemaInvalid,
            format!("archive directory '{raw_lossy}' in Git tree must not be a symlink"),
        ));
    }
    Ok(())
}

fn validate_git_archive_file(
    col: &SpecConfig,
    entry: &GitTreeEntry,
    file_bytes: &[u8],
    placement: ArchivePlacement,
) -> Result<Option<String>, AcddError> {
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
        return Ok(None);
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
    let admitted = match placement {
        ArchivePlacement::Superseded => file_str.ends_with(".md") && !file_str.contains('/'),
        ArchivePlacement::Direct => col.is_direct_archive_file(raw_str),
    };
    Ok(admitted.then(|| raw_str.to_owned()))
}

fn validate_and_collect_git_archive_entry(
    col_name: &str,
    col: &SpecConfig,
    entry: &GitTreeEntry,
    seen_paths: &mut BTreeSet<String>,
    git_entries: &mut Vec<(String, String, String, ArchivePlacement)>,
) -> Result<(), AcddError> {
    let Some(slash_pos) = entry.raw_path.iter().rposition(|&b| b == b'/') else {
        return Ok(());
    };
    let (parent_bytes, file_bytes) = (
        &entry.raw_path[..slash_pos],
        &entry.raw_path[slash_pos + 1..],
    );
    if file_bytes == b"archive" {
        return reject_symlink_archive_dir(col, parent_bytes, entry);
    }
    if file_bytes == b"superseded" {
        if let Some(root_bytes) = parent_bytes.strip_suffix(b"/archive") {
            reject_symlink_archive_dir(col, root_bytes, entry)?;
        }
        return Ok(());
    }
    let (root_bytes, placement) = if let Some(root) = parent_bytes.strip_suffix(b"/archive") {
        (root, ArchivePlacement::Direct)
    } else if let Some(root) = parent_bytes.strip_suffix(b"/archive/superseded") {
        (root, ArchivePlacement::Superseded)
    } else {
        return Ok(());
    };
    if !is_admitted_git_collection_root(col, root_bytes)? {
        return Ok(());
    }
    if let Some(raw_str) = validate_git_archive_file(col, entry, file_bytes, placement)? {
        if seen_paths.insert(raw_str.clone()) {
            git_entries.push((col_name.to_owned(), raw_str, entry.oid.clone(), placement));
        }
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
    mut visitor: impl FnMut(&str, String, ArchivePlacement, &str) -> Option<T>,
) -> Result<Option<T>, AcddError> {
    let all_git_entries = list_collection_git_entries(ws_path, collections, disk_only, head_oid)?;
    let mut seen_paths = BTreeSet::new();
    let mut git_entries = Vec::new();
    for (col_name, col) in collections {
        let mut disk_entries = probe_disk_archive_dirs(ws_path, col, warnings)?;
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

        disk_entries.sort_by_key(|(_, _, placement)| *placement);
        for (rel_posix, _, placement) in disk_entries {
            if !seen_paths.insert(rel_posix.clone()) {
                continue;
            }
            let raw = read_confined_utf8(ws_path, &rel_posix)?;
            if let Some(res) = visitor(col_name, rel_posix, placement, &raw) {
                return Ok(Some(res));
            }
        }
    }
    if !git_entries.is_empty() {
        git_entries.sort_by_key(|(_, _, _, placement)| *placement);
        return visit_git_archive_blobs(ws_path, git_entries, warnings, &mut visitor);
    }
    Ok(None)
}

fn visit_git_archive_blobs<T>(
    ws_path: &Path,
    git_entries: Vec<(String, String, String, ArchivePlacement)>,
    warnings: &mut Vec<String>,
    visitor: &mut impl FnMut(&str, String, ArchivePlacement, &str) -> Option<T>,
) -> Result<Option<T>, AcddError> {
    let oids: Vec<_> = git_entries
        .iter()
        .map(|(_, _, oid, _)| oid.as_str())
        .collect();
    let blobs = read_git_blobs_utf8_batch(ws_path, &oids)
        .map_err(|err| AcddError::new(ErrorCode::ExternalGitDrift, err.to_string()))?;
    for ((col, path, oid, placement), blob) in git_entries.into_iter().zip(blobs) {
        match blob {
            Ok(Some(raw)) => {
                if let Some(res) = visitor(&col, path, placement, &raw) {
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

fn insert_archived_preferring_direct(
    out: &mut Vec<ArchivedSpec>,
    seen_ids: &mut BTreeMap<String, usize>,
    entry: ArchivedSpec,
) {
    if let Some(&idx) = seen_ids.get(&entry.doc.id) {
        if out[idx].placement == ArchivePlacement::Superseded
            && entry.placement == ArchivePlacement::Direct
        {
            out[idx] = entry;
        }
        return;
    }
    seen_ids.insert(entry.doc.id.clone(), out.len());
    out.push(entry);
}

/// Collect archived spec documents preserving each entry's structural [`ArchivePlacement`].
pub(crate) fn collect_archived_specs_with_placement(
    ws_path: &Path,
    collections: &BTreeMap<String, SpecConfig>,
    disk_only: bool,
    head_oid: Option<&str>,
) -> Result<(Vec<ArchivedSpec>, Vec<String>), AcddError> {
    let mut out = Vec::new();
    let mut seen_ids = BTreeMap::new();
    let mut io_warnings = Vec::new();
    visit_archived_specs(
        ws_path,
        collections,
        disk_only,
        head_oid,
        &mut io_warnings,
        |col_name, rel_posix, placement, raw| {
            let owning = collections
                .get_key_value(col_name)
                .map(|(k, v)| (k.as_str(), v));
            let schema = owning.and_then(|o| resolve_spec_schema(None, Some(o), collections).ok()); // allow-discard: fall back to schema-less roadmap parse
                                                                                                    // allow-discard: contract ignores unparseable legacy archive frontmatter
            if let Ok(doc) = parse_spec_for_roadmap(raw, schema.as_ref(), owning, collections) {
                insert_archived_preferring_direct(
                    &mut out,
                    &mut seen_ids,
                    ArchivedSpec {
                        col_name: col_name.to_owned(),
                        rel_path: rel_posix,
                        placement,
                        doc,
                    },
                );
            }
            None::<()>
        },
    )?;
    Ok((out, io_warnings))
}

/// Collect all archived spec documents across `collections`, ignoring unparseable legacy frontmatter in archive files.
pub fn collect_archived_specs(
    ws_path: &Path,
    collections: &BTreeMap<String, SpecConfig>,
    disk_only: bool,
    head_oid: Option<&str>,
) -> Result<CollectedArchiveScan, AcddError> {
    let (entries, io_warnings) =
        collect_archived_specs_with_placement(ws_path, collections, disk_only, head_oid)?;
    let out = entries
        .into_iter()
        .map(|entry| (entry.col_name, entry.rel_path, entry.doc))
        .collect();
    Ok((out, io_warnings))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn git_archive_entry_admits_superseded_and_rejects_symlinks_and_nested() {
        let col = SpecConfig {
            path: Some("docs/specs".to_owned()),
            ..SpecConfig::default()
        };
        let entry = |raw: &str, mode: &str| GitTreeEntry {
            mode: mode.to_owned(),
            oid: "0123456789abcdef0123456789abcdef01234567".to_owned(),
            raw_path: raw.as_bytes().to_vec(),
        };

        let mut seen = BTreeSet::new();
        let mut out = Vec::new();
        for (raw, mode, expect_ok, expect_kept) in [
            ("docs/specs/archive/SPEC-001.md", "100644", true, true),
            (
                "docs/specs/archive/superseded/SPEC-002.md",
                "100644",
                true,
                true,
            ),
            (
                "docs/specs/archive/superseded/nested/SPEC-003.md",
                "100644",
                true,
                false,
            ),
            ("docs/specs/archive/superseded", "120000", false, false),
            (
                "docs/specs/archive/superseded/SPEC-004.md",
                "120000",
                false,
                false,
            ),
        ] {
            let before = out.len();
            let res = validate_and_collect_git_archive_entry(
                "specs",
                &col,
                &entry(raw, mode),
                &mut seen,
                &mut out,
            );
            assert_eq!(res.is_ok(), expect_ok, "{raw} ({mode}): {res:?}");
            assert_eq!(
                out.len() == before + 1,
                expect_kept,
                "{raw} ({mode}) admission mismatch"
            );
        }

        let completed = parse_spec_for_roadmap(
            "---\nid: SPEC-DUP\ntitle: Done\nstatus: completed\n---\n",
            None,
            None,
            &BTreeMap::new(),
        )
        .unwrap();
        let cancelled = parse_spec_for_roadmap(
            "---\nid: SPEC-DUP\ntitle: Old\nstatus: cancelled\ncancellation_reason: superseded\n---\n",
            None,
            None,
            &BTreeMap::new(),
        )
        .unwrap();
        let mut deduped = Vec::new();
        let mut seen_ids = BTreeMap::new();
        insert_archived_preferring_direct(
            &mut deduped,
            &mut seen_ids,
            ArchivedSpec {
                col_name: "specs".to_owned(),
                rel_path: "docs/specs/archive/superseded/SPEC-DUP.md".to_owned(),
                placement: ArchivePlacement::Superseded,
                doc: cancelled,
            },
        );
        insert_archived_preferring_direct(
            &mut deduped,
            &mut seen_ids,
            ArchivedSpec {
                col_name: "specs".to_owned(),
                rel_path: "docs/specs/archive/SPEC-DUP.md".to_owned(),
                placement: ArchivePlacement::Direct,
                doc: completed,
            },
        );
        assert_eq!(deduped.len(), 1);
        assert_eq!(deduped[0].rel_path, "docs/specs/archive/SPEC-DUP.md");
        assert_eq!(deduped[0].placement, ArchivePlacement::Direct);
        assert_eq!(deduped[0].doc.status, SpecStatus::Completed);
    }
}
