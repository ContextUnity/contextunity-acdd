//! Active (non-archive) workspace spec scanning.

use super::confined::read_confined_utf8;
use crate::schema::resolve_spec_schema;
use crate::spec::{parse_spec_for_roadmap, parse_spec_with_collections, SpecDocument};
use acdd_core::config::SpecConfig;
use acdd_core::errors::{
    AcddError, ErrorCode, DIAG_ITEM_DEPENDENCY_UNKNOWN, DIAG_SPEC_CONFINEMENT,
    DIAG_SPEC_FIELD_UNKNOWN, DIAG_SPEC_ITEM_UNKNOWN,
};
use acdd_core::format::hash::sha256_bytes;
use acdd_core::path_policy::should_skip_walk_dir;
use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::Path;

/// Validated specification document discovered inside a configured collection.
#[derive(Debug, Clone)]
pub struct CollectedWorkspaceSpec {
    /// Normalized workspace-relative path.
    pub rel_path: String,
    /// Owning collection key, if matched.
    pub collection_key: Option<String>,
    /// Owning collection configuration, if matched.
    pub collection: Option<SpecConfig>,
    /// Parsed specification document.
    pub doc: SpecDocument,
}

/// Non-fatal or structural scan error collected during workspace spec scanning.
#[derive(Debug, Clone)]
pub struct WorkspaceSpecScanError {
    /// Machine error code.
    pub code: ErrorCode,
    /// Stable diagnostic string code.
    pub diag_code: &'static str,
    /// Workspace-relative file or collection path.
    pub path: String,
    /// Human-readable diagnostic message.
    pub message: String,
}

/// Result of scanning all active spec collections under a workspace root.
#[derive(Debug, Clone)]
pub struct WorkspaceSpecScan {
    /// Successfully parsed specification documents.
    pub specs: Vec<CollectedWorkspaceSpec>,
    /// Collection or parse errors encountered during scanning.
    pub errors: Vec<WorkspaceSpecScanError>,
}

fn is_gitignored(rel: &str, gitignored: &BTreeSet<String>) -> bool {
    if gitignored.contains(rel) {
        return true;
    }
    let mut cur = rel;
    while let Some((parent, _)) = cur.rsplit_once('/') {
        if gitignored.contains(parent) {
            return true;
        }
        cur = parent;
    }
    false
}

/// Scan all active non-archive spec documents across `collections`, skipping gitignored paths.
pub fn collect_workspace_specs(
    root: &Path,
    collections: &BTreeMap<String, SpecConfig>,
) -> WorkspaceSpecScan {
    collect_workspace_specs_cached_inner(root, collections, &mut BTreeMap::new(), true, false)
}

/// Scan all active non-archive spec documents across `collections`, including gitignored paths
/// (used by citation verification for gitignored retrospective collections).
pub fn collect_workspace_specs_including_gitignored(
    root: &Path,
    collections: &BTreeMap<String, SpecConfig>,
) -> WorkspaceSpecScan {
    collect_workspace_specs_cached_inner(root, collections, &mut BTreeMap::new(), true, true)
}

fn static_diag_code(err: &AcddError) -> &'static str {
    match err.diag_code.as_deref() {
        Some(DIAG_SPEC_FIELD_UNKNOWN) => DIAG_SPEC_FIELD_UNKNOWN,
        Some(DIAG_SPEC_ITEM_UNKNOWN) => DIAG_SPEC_ITEM_UNKNOWN,
        Some(DIAG_ITEM_DEPENDENCY_UNKNOWN) => DIAG_ITEM_DEPENDENCY_UNKNOWN,
        Some(DIAG_SPEC_CONFINEMENT) => DIAG_SPEC_CONFINEMENT,
        _ => err.code.as_str(),
    }
}

pub(crate) fn collect_workspace_specs_for_roadmap(
    root: &Path,
    collections: &BTreeMap<String, SpecConfig>,
    parsed: &mut BTreeMap<[u8; 32], Result<SpecDocument, AcddError>>,
) -> WorkspaceSpecScan {
    collect_workspace_specs_cached_inner(root, collections, parsed, false, false)
}

fn collect_workspace_specs_cached_inner(
    root: &Path,
    collections: &BTreeMap<String, SpecConfig>,
    parsed: &mut BTreeMap<[u8; 32], Result<SpecDocument, AcddError>>,
    strict_dep_syntax: bool,
    include_gitignored: bool,
) -> WorkspaceSpecScan {
    struct SpecWalkCtx<'a> {
        root: &'a Path,
        col_name: &'a str,
        col: &'a SpecConfig,
        collections: &'a BTreeMap<String, SpecConfig>,
        schema_digest: &'a [u8; 32],
        strict_dep_syntax: bool,
        ignored_names: &'a BTreeSet<String>,
        gitignored: &'a BTreeSet<String>,
    }

    fn scan_spec_file_entry(
        ctx: &SpecWalkCtx<'_>,
        rel_str: String,
        found: &mut BTreeMap<String, CollectedWorkspaceSpec>,
        errors: &mut Vec<WorkspaceSpecScanError>,
        parsed: &mut BTreeMap<[u8; 32], Result<SpecDocument, AcddError>>,
    ) {
        let content = match read_confined_utf8(ctx.root, &rel_str) {
            Ok(content) => content,
            Err(err) => {
                errors.push(WorkspaceSpecScanError {
                    code: ErrorCode::SpecSchemaInvalid,
                    diag_code: match static_diag_code(&err) {
                        DIAG_SPEC_CONFINEMENT => DIAG_SPEC_CONFINEMENT,
                        _ => "VALIDATION_IO",
                    },
                    path: rel_str,
                    message: format!("unable to read spec manifest: {err}"),
                });
                return;
            }
        };
        let content_hash = sha256_bytes(content.as_bytes());
        let mut combined = [0u8; 64];
        combined[..32].copy_from_slice(&content_hash);
        combined[32..].copy_from_slice(ctx.schema_digest);
        let cache_key = sha256_bytes(&combined);
        let doc_res = parsed
            .entry(cache_key)
            .or_insert_with(|| {
                if ctx.strict_dep_syntax {
                    parse_spec_with_collections(
                        &content,
                        Some((ctx.col_name, ctx.col)),
                        ctx.collections,
                    )
                } else {
                    parse_spec_for_roadmap(
                        &content,
                        None,
                        Some((ctx.col_name, ctx.col)),
                        ctx.collections,
                    )
                }
            })
            .clone();
        match doc_res {
            Ok(doc) => {
                found.insert(
                    rel_str.clone(),
                    CollectedWorkspaceSpec {
                        rel_path: rel_str,
                        collection_key: Some(ctx.col_name.to_owned()),
                        collection: Some(ctx.col.clone()),
                        doc,
                    },
                );
            }
            Err(err) => {
                errors.push(WorkspaceSpecScanError {
                    code: err.code,
                    diag_code: static_diag_code(&err),
                    path: rel_str,
                    message: err.to_string(),
                });
            }
        }
    }

    fn walk(
        ctx: &SpecWalkCtx<'_>,
        dir: &Path,
        found: &mut BTreeMap<String, CollectedWorkspaceSpec>,
        errors: &mut Vec<WorkspaceSpecScanError>,
        parsed: &mut BTreeMap<[u8; 32], Result<SpecDocument, AcddError>>,
    ) {
        let dir_rel = || {
            dir.strip_prefix(ctx.root)
                .map(|r| r.to_string_lossy().replace('\\', "/"))
                .unwrap_or_else(|_| dir.to_string_lossy().replace('\\', "/"))
        };
        let entries_iter = match fs::read_dir(dir) {
            Ok(iter) => iter,
            Err(err) => {
                errors.push(WorkspaceSpecScanError {
                    code: ErrorCode::SpecSchemaInvalid,
                    diag_code: "VALIDATION_IO",
                    path: dir_rel(),
                    message: format!("unable to read spec directory: {err}"),
                });
                return;
            }
        };
        let mut entries = Vec::new();
        for item in entries_iter {
            match item {
                Ok(entry) => entries.push(entry),
                Err(err) => errors.push(WorkspaceSpecScanError {
                    code: ErrorCode::SpecSchemaInvalid,
                    diag_code: "VALIDATION_IO",
                    path: dir_rel(),
                    message: format!("unable to read spec directory entry: {err}"),
                }),
            }
        }
        entries.sort_by_key(|e| e.file_name());
        for entry in entries {
            let path = entry.path();
            let rel_str = path
                .strip_prefix(ctx.root)
                .map(|r| r.to_string_lossy().replace('\\', "/"))
                .unwrap_or_else(|_| path.to_string_lossy().replace('\\', "/"));
            if is_gitignored(&rel_str, ctx.gitignored) {
                continue;
            }
            let ft = match entry.file_type() {
                Ok(ft) => ft,
                Err(err) => {
                    errors.push(WorkspaceSpecScanError {
                        code: ErrorCode::SpecSchemaInvalid,
                        diag_code: "VALIDATION_IO",
                        path: rel_str,
                        message: format!("unable to inspect spec collection entry: {err}"),
                    });
                    continue;
                }
            };
            if ft.is_symlink() {
                errors.push(WorkspaceSpecScanError {
                    code: ErrorCode::SpecSchemaInvalid,
                    diag_code: DIAG_SPEC_CONFINEMENT,
                    path: rel_str.clone(),
                    message: format!("spec collection entry '{rel_str}' must not be a symlink"),
                });
                continue;
            }
            if ft.is_dir() {
                let parent = dir.file_name().and_then(|name| name.to_str());
                if entry.file_name().to_str().is_none_or(|name| {
                    !ctx.col.is_ignored_dir_name(name)
                        && !should_skip_walk_dir(parent, name, ctx.ignored_names)
                }) {
                    walk(ctx, &path, found, errors, parsed);
                }
                continue;
            }
            let Some(name) = entry.file_name().to_str().map(str::to_owned) else {
                continue;
            };
            if !ft.is_file() || !name.ends_with(".md") || ctx.col.is_ignored_entry_name(&name) {
                continue;
            }
            scan_spec_file_entry(ctx, rel_str, found, errors, parsed);
        }
    }

    let mut found = BTreeMap::new();
    let mut errors = Vec::new();
    let collections_bytes = serde_json::to_vec(collections).unwrap_or_default();
    let ignored_names = acdd_core::config::load_checkout_adapter(root)
        .map(|adapter| adapter.ignored_names)
        .unwrap_or_default();
    let gitignored = if include_gitignored {
        BTreeSet::new()
    } else {
        acdd_core::git::collect_gitignored_paths(root)
    };
    for (col_name, col) in collections {
        if let Err(err) = resolve_spec_schema(None, Some((col_name, col)), collections) {
            errors.push(WorkspaceSpecScanError {
                code: err.code,
                diag_code: static_diag_code(&err),
                path: format!("specs.{col_name}"),
                message: err.to_string(),
            });
            continue;
        }
        let mut key_bytes = Vec::with_capacity(col_name.len() + 1 + collections_bytes.len());
        key_bytes.extend_from_slice(col_name.as_bytes());
        key_bytes.push(0);
        key_bytes.extend_from_slice(&collections_bytes);
        let schema_digest = sha256_bytes(&key_bytes);

        let dirs = match col.resolve_dirs(root) {
            Ok(d) => d,
            Err(err) => {
                let label = col.patterns().join(", ");
                errors.push(WorkspaceSpecScanError {
                    code: ErrorCode::SpecSchemaInvalid,
                    diag_code: DIAG_SPEC_CONFINEMENT,
                    path: label.clone(),
                    message: format!("spec collection '{label}' failed confinement check: {err}"),
                });
                continue;
            }
        };
        let ctx = SpecWalkCtx {
            root,
            col_name,
            col,
            collections,
            schema_digest: &schema_digest,
            strict_dep_syntax,
            ignored_names: &ignored_names,
            gitignored: &gitignored,
        };
        for dir in dirs {
            let dir_rel = dir
                .strip_prefix(root)
                .map(|r| r.to_string_lossy().replace('\\', "/"))
                .unwrap_or_else(|_| dir.to_string_lossy().replace('\\', "/"));
            if !dir_rel.is_empty() && is_gitignored(&dir_rel, &gitignored) {
                continue;
            }
            walk(&ctx, &dir, &mut found, &mut errors, parsed);
        }
    }
    WorkspaceSpecScan {
        specs: found.into_values().collect(),
        errors,
    }
}

#[cfg(test)]
mod tests {
    use super::is_gitignored;
    use std::collections::BTreeSet;

    #[test]
    fn is_gitignored_matches_exact_and_descendants_without_prefix_leak() {
        let ignored = BTreeSet::from([
            "docs/memories/.retro".to_owned(),
            "docs/plans/local.md".to_owned(),
        ]);
        assert!(is_gitignored("docs/memories/.retro", &ignored));
        assert!(is_gitignored("docs/memories/.retro/default", &ignored));
        assert!(is_gitignored(
            "docs/memories/.retro/default/LN-006.md",
            &ignored
        ));
        assert!(is_gitignored("docs/plans/local.md", &ignored));
        assert!(!is_gitignored("docs/memories/.retro_other/a.md", &ignored));
        assert!(!is_gitignored(
            "docs/memories/git-and-worktrees.md",
            &ignored
        ));
    }
}
