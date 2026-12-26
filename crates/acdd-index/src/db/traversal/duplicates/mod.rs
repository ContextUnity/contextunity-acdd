//! Duplicate detection facts: byte-identical files, symbol clones, similar callables, and reuse hints.

mod baseline;
mod provenance;
mod similarity;
mod types;

use super::types::{normalize_scope, page_bounds};
use crate::db::commitments::{read_metadata_optional, MetadataKey};
use crate::db::paging;
use crate::db::reader::selectors as reader;
use crate::db::test_scope::FileRoles;
use crate::languages::dependency_registry::DependencyRegistry;
use acdd_core::contracts::facts::FileRole;
use acdd_core::response::QueryOptions;
use anyhow::Result;
use rusqlite::Connection;
use serde_json::{json, Value};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

#[cfg(feature = "lint")]
pub(crate) use baseline::{
    callable_baseline_set, changed_candidates_vs_baseline, BaselineCallableEntry,
};
pub(crate) use similarity::collect_symbol_duplicates;
#[cfg(feature = "lint")]
pub(crate) use similarity::collect_symbol_duplicates_with_live;
pub(crate) use types::{
    DuplicateCandidate, DuplicateLocation, DuplicateScanRequest, DuplicateThresholds,
    FileDuplicateGroup, DUPLICATE_MIN_LINES,
};
#[cfg(feature = "lint")]
pub(crate) use types::{LiveDuplicateFile, MatchType, ReuseHint, SymbolDuplicateReport};

pub(crate) fn format_duplicate_suggestion(
    name: &str,
    candidates: &[DuplicateCandidate],
    locations: &[DuplicateLocation],
) -> String {
    let best_owner = locations
        .iter()
        .map(|l| &candidates[l.candidate_idx])
        .max_by(|a, b| {
            a.inbound_callers
                .cmp(&b.inbound_callers)
                .then_with(|| a.restriction.is_none().cmp(&b.restriction.is_none()))
                .then_with(|| b.path.cmp(&a.path))
        });
    if let Some(owner) = best_owner {
        if owner.inbound_callers > 0 {
            return format!(
                "Reuse canonical owner '{}' at {}:{} ({} inbound callers) instead of duplicating '{name}'.",
                owner.name, owner.path, owner.line, owner.inbound_callers
            );
        }
        return format!(
            "Consolidate duplicate '{name}' into a shared helper (e.g. alongside '{}:{}').",
            owner.path, owner.line
        );
    }
    format!("Consolidate duplicate '{name}' into a single shared helper.")
}
pub(crate) fn collect_file_duplicates(
    conn: &Connection,
    scope: &str,
) -> Result<(Vec<FileDuplicateGroup>, u64)> {
    let include_tests = FileRoles::load(conn)?.scope_is_test(scope);
    let (lower, upper) = reader::path_bounds(scope);
    let mut stmt = conn.prepare(
        "SELECT f.digest, f.size, f.path, f.file_role
         FROM files f
         WHERE f.status = 'indexed'
           AND (?1 = '' OR f.path = ?1 OR (f.path >= ?2 AND f.path < ?3))
           AND (?4 = 1 OR f.is_test = 0)
           AND f.digest IN (
               SELECT digest FROM files
               WHERE status = 'indexed'
                 AND (?1 = '' OR path = ?1 OR (path >= ?2 AND path < ?3))
                 AND (?4 = 1 OR is_test = 0)
               GROUP BY digest HAVING count(*) > 1
           )
         ORDER BY f.size DESC, f.digest, f.path",
    )?;
    let mut groups: BTreeMap<String, (u64, Vec<String>)> = BTreeMap::new();
    let mut rows = stmt.query(rusqlite::params![
        scope,
        lower,
        upper,
        i64::from(include_tests)
    ])?;
    while let Some(row) = rows.next()? {
        let digest: String = row.get(0)?;
        let size: u64 = row.get(1)?;
        let p: String = row.get(2)?;
        let role = FileRole::parse(&row.get::<_, String>(3)?).unwrap_or_default();
        if role.is_archive() || (!include_tests && role.is_test()) {
            continue;
        }
        groups.entry(digest).or_insert((size, Vec::new())).1.push(p);
    }
    drop(rows);
    drop(stmt);

    let mut file_groups = Vec::new();
    let mut total_duplicated_bytes: u64 = 0;
    for (digest, (size_bytes, mut locations)) in groups {
        if locations.len() < 2 {
            continue;
        }
        locations.sort();
        total_duplicated_bytes += size_bytes * (locations.len() as u64 - 1);
        file_groups.push(FileDuplicateGroup {
            digest,
            size_bytes,
            locations,
        });
    }
    file_groups.sort_by(|a, b| {
        b.size_bytes
            .cmp(&a.size_bytes)
            .then_with(|| b.locations.len().cmp(&a.locations.len()))
            .then_with(|| a.digest.cmp(&b.digest))
    });
    Ok((file_groups, total_duplicated_bytes))
}

fn file_duplicates_paged(
    conn: &Connection,
    scope: &str,
    options: &QueryOptions,
    generation: &str,
) -> Result<Value> {
    let (file_groups, total_duplicated_bytes) = collect_file_duplicates(conn, scope)?;
    let (total, slice) = page_bounds(&file_groups, options);
    let paged_items: Vec<Value> = slice
        .iter()
        .map(|g| {
            let duplicate_count = g.locations.len();
            json!({
                "digest": g.digest,
                "size_bytes": g.size_bytes,
                "duplicate_count": duplicate_count,
                "locations": g.locations,
                "suggestion": format!(
                    "Consolidate duplicate files across {duplicate_count} locations into a single shared file or replace with re-exports."
                ),
            })
        })
        .collect();
    let page = paging::value(paged_items, total, options, generation);

    Ok(json!({
        "operation": "duplicates",
        "level": "file",
        "scope": if scope.is_empty() { None } else { Some(scope) },
        "total_duplicate_groups": total,
        "total_duplicated_bytes": total_duplicated_bytes,
        "items": page["items"],
        "total": page["total"],
        "offset": page["offset"],
        "limit": page["limit"],
        "has_more": page["has_more"],
        "next_offset": page["next_offset"],
        "generation": page["generation"],
    }))
}

/// Manifest facts of the workspace (the explicit root, else the indexed root metadata) that gate reuse hints to
/// owners the probe package can depend on; shared by lint and the duplicates query so both emit the same hints.
pub(crate) fn workspace_dependency_registry(
    conn: &Connection,
    explicit_root: Option<&Path>,
) -> Option<DependencyRegistry> {
    explicit_root
        .map(Path::to_path_buf)
        .or_else(|| {
            read_metadata_optional(conn, MetadataKey::WorkspaceRoot) // allow-discard: optional metadata fallback
                .ok()
                .flatten()
                .map(PathBuf::from)
        })
        .filter(|root| root.is_dir())
        .map(|root| DependencyRegistry::collect(Some(&root)))
}

/// Identifies duplicate files, functions, methods, and intra-function blocks with bounded paging.
pub fn duplicates_paged(
    conn: &Connection,
    target: Option<&str>,
    path: Option<&str>,
    level: Option<&str>,
    min_lines: Option<usize>,
    options: &QueryOptions,
) -> Result<Value> {
    let generation = paging::generation(conn, options)?;
    let scope_owned = normalize_scope(target, path, "target")?;
    let scope = scope_owned.as_str();

    let level_str = level.unwrap_or("symbol").trim().to_ascii_lowercase();
    anyhow::ensure!(
        level_str == "symbol" || level_str == "file",
        "invalid level '{level_str}': expected 'symbol' or 'file'"
    );

    let min_lines = min_lines.unwrap_or(DUPLICATE_MIN_LINES).max(1);
    if level_str == "file" {
        return file_duplicates_paged(conn, scope, options, &generation);
    }

    let registry = workspace_dependency_registry(conn, None);
    let report = collect_symbol_duplicates(
        conn,
        &DuplicateScanRequest {
            scope,
            probe_paths: None,
            thresholds: DuplicateThresholds {
                min_lines,
                ..Default::default()
            },
            tests_only: false,
            registry: registry.as_ref(),
        },
    )?;
    let (total, slice) = page_bounds(&report.groups, options);
    let paged_items: Vec<Value> = slice
        .iter()
        .map(|g| {
            let rep = &report.candidates[g.rep_idx];
            let locations: Vec<Value> = g
                .locations
                .iter()
                .map(|l| {
                    json!({
                        "path": report.candidates[l.candidate_idx].path,
                        "line": l.line,
                        "end_line": l.end_line,
                    })
                })
                .collect();
            let suggestion =
                format_duplicate_suggestion(&rep.name, &report.candidates, &g.locations);
            json!({
                "name": rep.name,
                "kind": rep.kind,
                "line_count": g.line_count,
                "match_type": g.match_type.as_str(),
                "locations": locations,
                "duplicate_count": g.locations.len(),
                "duplicated_lines": g.duplicated_lines,
                "suggestion": suggestion,
            })
        })
        .collect();
    let page = paging::value(paged_items, total, options, &generation);

    let mut response = json!({
        "operation": "duplicates",
        "level": "symbol",
        "scope": if scope.is_empty() { None } else { Some(scope) },
        "min_lines": min_lines,
        "total_duplicate_groups": total,
        "total_duplicated_lines": report.total_duplicated_lines,
        "items": page["items"],
        "total": page["total"],
        "offset": page["offset"],
        "limit": page["limit"],
        "has_more": page["has_more"],
        "next_offset": page["next_offset"],
        "generation": page["generation"],
    });

    if !report.reuse_hints.is_empty() {
        let hints: Vec<Value> = report
            .reuse_hints
            .iter()
            .map(|h| {
                json!({
                    "probe_name": h.probe_name,
                    "probe_path": h.probe_path,
                    "probe_line": h.probe_line,
                    "owner_name": h.owner_name,
                    "owner_path": h.owner_path,
                    "owner_line": h.owner_line,
                    "owner_signature": h.owner_signature,
                    "inbound_callers": h.inbound_callers,
                    "similarity": (h.similarity * 100.0).round() / 100.0,
                })
            })
            .collect();
        response["reuse_hints"] = json!(hints);
    }

    if !report.stale_files.is_empty() {
        response["stale_files"] = json!(report.stale_files);
    }

    Ok(response)
}
