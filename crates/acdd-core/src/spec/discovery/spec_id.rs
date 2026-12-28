//! Collision-free sequential spec ID allocation.

use super::confined::read_confined_utf8;
use crate::config::SpecConfig;
use crate::errors::{AcddError, ErrorCode};
use crate::spec::document::{extract_spec_number, format_next_spec_id, parse_spec_with_schema};
use crate::spec::schema::{resolve_spec_schema, SpecSchemaDef};
use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};

/// Read and lexicographically sort directory entries (returns empty `Vec` on unreadable/missing dir).
fn sorted_dir_paths(dir: &Path) -> Vec<PathBuf> {
    let Ok(entries) = fs::read_dir(dir) else {
        return Vec::new();
    };
    let mut paths: Vec<PathBuf> = entries.flatten().map(|e| e.path()).collect();
    paths.sort();
    paths
}

fn max_spec_num_in_dir(
    primary: &Path,
    scan_dir: &Path,
    prefix: &str,
    schema: Option<&SpecSchemaDef>,
    max_num: &mut Option<u32>,
) {
    if fs::symlink_metadata(scan_dir).is_ok_and(|m| m.file_type().is_symlink()) {
        return;
    }
    for p in sorted_dir_paths(scan_dir) {
        if p.extension().and_then(|e| e.to_str()) != Some("md") {
            continue;
        }
        if let Some(num) = p
            .file_stem()
            .and_then(|s| s.to_str())
            .and_then(|stem| extract_spec_number(stem, prefix))
        {
            *max_num = Some(max_num.map_or(num, |cur| cur.max(num)));
        }
        let doc_num = p
            .strip_prefix(primary)
            .ok()
            .and_then(|rel| read_confined_utf8(primary, &rel.to_string_lossy()).ok()) // allow-discard: unreadable file skips doc-id scan
            .and_then(|raw| parse_spec_with_schema(&raw, schema).ok()) // allow-discard: unparseable file skips doc-id scan
            .and_then(|doc| extract_spec_number(&doc.id, prefix));
        if let Some(num) = doc_num {
            *max_num = Some(max_num.map_or(num, |cur| cur.max(num)));
        }
    }
}

/// Compute the next collision-free sequential spec ID (`<PREFIX>-<NNN>`) across `db_max` and active + `archive/` files.
pub fn next_spec_id_for_prefix(
    primary: &Path,
    collection: &str,
    col: &SpecConfig,
    prefix: &str,
    db_max: Option<u32>,
) -> Result<String, AcddError> {
    let mut max_num = db_max;
    let schema = resolve_spec_schema(None, Some((collection, col)), &BTreeMap::new()).ok(); // allow-discard: fall back to filename-based ID scan
    let resolved_dirs = col.resolve_dirs(primary).map_err(|err| {
        AcddError::new(
            ErrorCode::SpecSchemaInvalid,
            format!("failed to resolve directories for '{collection}': {err}"),
        )
    })?;
    for dir_abs in resolved_dirs {
        for scan_dir in [dir_abs.clone(), dir_abs.join("archive")] {
            max_spec_num_in_dir(primary, &scan_dir, prefix, schema.as_ref(), &mut max_num);
        }
    }
    Ok(format_next_spec_id(prefix, col.digits, max_num))
}
