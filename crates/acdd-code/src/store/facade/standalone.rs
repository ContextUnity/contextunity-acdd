//! Read-only metadata verifier for standalone linked-worktree `code-map.sqlite` databases.

use crate::languages::dependency_registry::DependencyRegistry;
use crate::scanner::load_adapter_with_lint;
use crate::store::commitments::MetadataKey;
use crate::store::reader::{open_raw_confined_readonly, read_policy, validate_database_header};
use acdd_core::config::ENGINE_SCHEMA_VERSION;
use acdd_core::fs::database_path::confined_database_open_path;
use acdd_core::fs::path_identity::canonicalize_macos_var;
use acdd_core::fs::workspace_paths::canonical_root;
use anyhow::Result;
use std::path::Path;

/// Returns `true` when `db_path` is a regular, non-symlink, confined standalone code-map database
/// whose persisted root, schema/semantics/capability, adapter policy, and manifest digest match
/// `worktree_root`'s live inputs. Missing files return `false` with zero SQLite/manifest I/O.
pub(super) fn is_matching_standalone_worktree_db(worktree_root: &Path, db_path: &Path) -> bool {
    let Ok(meta) = std::fs::symlink_metadata(db_path) else {
        return false;
    };
    if !meta.is_file() || meta.file_type().is_symlink() {
        return false;
    }
    // allow-discard: any confinement, corrupt DB, or policy error fails closed to overlay mode
    standalone_db_matches(worktree_root, db_path).unwrap_or(false)
}

fn standalone_db_matches(worktree_root: &Path, db_path: &Path) -> Result<bool> {
    let wt_canon = canonical_root(worktree_root)?;
    let confined = confined_database_open_path(db_path)?;
    validate_database_header(&confined)?;
    let conn = open_raw_confined_readonly(&confined)?;
    let has_meta: bool = conn.query_row(
        "SELECT EXISTS(SELECT 1 FROM sqlite_schema WHERE type='table' AND name='metadata')",
        [],
        |r| r.get(0),
    )?;
    if !has_meta {
        return Ok(false);
    }
    let meta = |key| crate::store::commitments::read_metadata_optional(&conn, key);
    let Some(stored_root) = meta(MetadataKey::WorkspaceRoot)? else {
        return Ok(false);
    };
    if canonicalize_macos_var(Path::new(&stored_root)) != wt_canon {
        return Ok(false);
    }
    if !meta(MetadataKey::SchemaVersion)?
        .as_deref()
        .is_some_and(|raw| crate::store::schema::schema_version_matches(raw, ENGINE_SCHEMA_VERSION))
        || meta(MetadataKey::IndexerEngine)?.as_deref() != Some("contextunity-acdd-rust")
        || meta(MetadataKey::IndexSemanticsVersion)?.as_deref()
            != Some(crate::models::INDEX_SEMANTICS_VERSION)
        || meta(MetadataKey::CompiledCapability)?.as_deref()
            != Some(crate::store::commitments::compiled_capability().as_str())
    {
        return Ok(false);
    }
    let persisted = read_policy(&wt_canon, &conn)?;
    let current = load_adapter_with_lint(&wt_canon, persisted.adapter_path.as_deref())?;
    if current.digest != persisted.digest
        || current.linked_workspaces != persisted.linked_workspaces
    {
        return Ok(false);
    }
    let live_manifests =
        DependencyRegistry::try_collect_with_scan_config(&wt_canon, Some(&current))?;
    Ok(meta(MetadataKey::ManifestDigest)?.as_deref() == Some(live_manifests.digest()))
}
