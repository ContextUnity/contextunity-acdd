//! Strictly read-only cross-worktree symbol/caller overlap and conflict slice analyzer.
//!
//! Confines scanning to active Git worktrees from [`acdd_core::git::list_owned_worktrees_info`]
//! and their `<primary>/.acdd/overlays/<slug>-<hash>.sqlite` files (`INV-CROSS-WORKTREE-SLICE-READONLY`).

use super::common::{is_symbol_kind, page_slice, GraphEdge, NodeSummary};
use crate::store::{
    commitments::MetadataKey,
    facade::overlay::{overlay_path_for_worktree, OverlayAnchor},
    lattice::{view::BudgetCheck, AnalyzeLattice, OwnedSqliteLattice},
    reader::selectors::strip_selector_uri_prefix,
};
use acdd_core::{
    config::{paths::resolve_code_db_path, ENGINE_SCHEMA_VERSION},
    fs::{
        confined_io::read_confined_regular_utf8, path_identity::canonicalize_macos_var,
        workspace_paths::canonical_root,
    },
    git::{list_owned_worktrees_info, primary_worktree_root, OwnedWorktreeInfo},
    ports::code_client::analyze::{
        WorktreeChangedFileView, WorktreeDiagnosticView, WorktreeDiffAnalyzeView,
        WorktreeDiffSummaryView, WorktreeImpactedCallerView, WorktreeModifiedSymbolView,
        WorktreeOverlapFileView, WorktreeOverlapSymbolView, WorktreeSliceView,
    },
    response::QueryOptions,
};
use anyhow::Result;
use std::{
    collections::{BTreeMap, BTreeSet},
    path::Path,
};

struct SymbolRow {
    hash: i64,
    id: String,
    kind: String,
    name: String,
    path: String,
    line: i64,
    end_line: i64,
}

struct ModifiedSymbol {
    id: String,
    kind: String,
    name: String,
    path: String,
    change: &'static str,
    primary_hash: Option<i64>,
}

struct WorktreeSlice {
    worktree_path: String,
    branch: Option<String>,
    head: Option<String>,
    overlay_status: &'static str,
    base_tree_oid: Option<OverlayAnchor>,
    changed_files: BTreeMap<String, String>,
    affected_owners: BTreeSet<String>,
    modified_symbols: Vec<ModifiedSymbol>,
}

fn load_file_symbols(conn: &dyn AnalyzeLattice, path: &str) -> Result<BTreeMap<String, SymbolRow>> {
    let mut out = BTreeMap::new();
    for (hash, id, kind, name, path, line, end_line) in conn.analyze_file_symbols(path)? {
        if is_symbol_kind(&kind) {
            out.insert(
                id.clone(),
                SymbolRow {
                    hash,
                    id,
                    kind,
                    name,
                    path,
                    line,
                    end_line,
                },
            );
        }
    }
    Ok(out)
}

fn line_slice(lines: &[&str], start: i64, end: i64) -> Option<String> {
    let (s, e) = (
        usize::try_from(start.saturating_sub(1)).ok()?,
        usize::try_from(end).ok()?.min(lines.len()),
    );
    (s < e && s < lines.len()).then(|| lines[s..e].join("\n"))
}

fn symbol_changed(
    base: &SymbolRow,
    curr: &SymbolRow,
    pl: Option<&[&str]>,
    wl: Option<&[&str]>,
) -> bool {
    base.hash != curr.hash
        || base.line != curr.line
        || base.end_line != curr.end_line
        || matches!((pl, wl), (Some(p), Some(w))
            if line_slice(p, base.line, base.end_line) != line_slice(w, curr.line, curr.end_line))
}

fn push_sym(
    out: &mut Vec<ModifiedSymbol>,
    s: &SymbolRow,
    change: &'static str,
    primary_hash: Option<i64>,
) {
    out.push(ModifiedSymbol {
        id: s.id.clone(),
        kind: s.kind.clone(),
        name: s.name.clone(),
        path: s.path.clone(),
        change,
        primary_hash,
    });
}

fn diff_file_symbols(
    primary_canon: &Path,
    wt_root: &Path,
    primary_conn: &dyn AnalyzeLattice,
    overlay_conn: &dyn AnalyzeLattice,
    path: &str,
    status: &str,
) -> Result<Vec<ModifiedSymbol>> {
    let primary_syms = if status == "added" {
        BTreeMap::new()
    } else {
        load_file_symbols(primary_conn, path)?
    };
    let overlay_syms = if status == "deleted" {
        BTreeMap::new()
    } else {
        load_file_symbols(overlay_conn, path)?
    };
    let (pt, wt) = if status == "modified" {
        let rel = Path::new(path);
        (
            // allow-discard: optional source fallback to structural hash/line diff when file is unreadable
            read_confined_regular_utf8(primary_canon, rel).ok(),
            // allow-discard: optional source fallback to structural hash/line diff when file is unreadable
            read_confined_regular_utf8(wt_root, rel).ok(),
        )
    } else {
        (None, None)
    };
    let (pl, wl): (Option<Vec<&str>>, Option<Vec<&str>>) = (
        pt.as_deref().map(|t| t.lines().collect()),
        wt.as_deref().map(|t| t.lines().collect()),
    );
    let mut changed = Vec::new();
    for (id, base) in &primary_syms {
        match overlay_syms.get(id) {
            None => push_sym(&mut changed, base, "removed", Some(base.hash)),
            Some(curr) if symbol_changed(base, curr, pl.as_deref(), wl.as_deref()) => {
                push_sym(&mut changed, curr, "modified", Some(base.hash))
            }
            Some(_) => {}
        }
    }
    for (id, curr) in &overlay_syms {
        if !primary_syms.contains_key(id) {
            push_sym(&mut changed, curr, "added", None);
        }
    }
    Ok(changed)
}

fn diag(code: &str, worktree: &str, message: String) -> WorktreeDiagnosticView {
    WorktreeDiagnosticView {
        code: code.to_owned(),
        worktree: worktree.to_owned(),
        message,
    }
}

fn read_overlay_slice(
    overlay_conn: &dyn AnalyzeLattice,
    primary_canon: &Path,
    primary_conn: &dyn AnalyzeLattice,
    primary_output_root: Option<&str>,
    wt_path: &Path,
    scope: &str,
    slice: &mut WorktreeSlice,
) -> Result<Option<WorktreeDiagnosticView>> {
    let wt_label = slice.worktree_path.as_str();
    let Some(base_tree_oid) = overlay_conn.analyze_overlay_meta("base_tree_oid")? else {
        anyhow::bail!("overlay_meta.base_tree_oid is missing");
    };
    let schema_version = overlay_conn
        .analyze_overlay_meta("schema_version")?
        .unwrap_or_default();
    let changed_files = overlay_conn.analyze_overlay_changed_files(scope)?;
    let affected_owners = overlay_conn.analyze_overlay_affected_owners(scope)?;
    let mut modified_symbols = Vec::new();
    for (path, status) in &changed_files {
        modified_symbols.extend(diff_file_symbols(
            primary_canon,
            wt_path,
            primary_conn,
            overlay_conn,
            path,
            status,
        )?);
    }
    modified_symbols.sort_by(|a, b| a.id.cmp(&b.id));
    let (status, status_diag) = if primary_output_root != Some(base_tree_oid.as_str()) {
        (
            "stale_anchor",
            Some(diag(
                "OVERLAY_STALE_ANCHOR",
                wt_label,
                format!(
                    "overlay base_tree_oid '{base_tree_oid}' does not match primary output_root '{}'",
                    primary_output_root.unwrap_or("<missing>")
                ),
            )),
        )
    } else if !crate::store::schema::schema_version_matches(&schema_version, ENGINE_SCHEMA_VERSION)
    {
        (
            "stale_schema",
            Some(diag(
                "OVERLAY_STALE_SCHEMA",
                wt_label,
                format!("overlay schema_version '{schema_version}' does not match '{ENGINE_SCHEMA_VERSION}'"),
            )),
        )
    } else {
        ("fresh", None)
    };
    slice.overlay_status = status;
    slice.base_tree_oid = Some(OverlayAnchor(base_tree_oid));
    slice.changed_files = changed_files;
    slice.affected_owners = affected_owners;
    slice.modified_symbols = modified_symbols;
    Ok(status_diag)
}

fn scan_linked_worktree(
    primary_canon: &Path,
    primary_conn: &dyn AnalyzeLattice,
    primary_output_root: Option<&str>,
    info: &OwnedWorktreeInfo,
    scope: &str,
    diagnostics: &mut Vec<WorktreeDiagnosticView>,
) -> Result<WorktreeSlice> {
    let wt_label = info.path.to_string_lossy().into_owned();
    let overlay_path = overlay_path_for_worktree(primary_canon, &info.path)?;
    let mut slice = WorktreeSlice {
        worktree_path: wt_label.clone(),
        branch: info.branch.clone(),
        head: info.head.clone(),
        overlay_status: "none",
        base_tree_oid: None,
        changed_files: BTreeMap::new(),
        affected_owners: BTreeSet::new(),
        modified_symbols: Vec::new(),
    };
    if !overlay_path.is_file() {
        return Ok(slice);
    }
    let res = OwnedSqliteLattice::open_readonly(&overlay_path).and_then(|conn| {
        read_overlay_slice(
            &conn,
            primary_canon,
            primary_conn,
            primary_output_root,
            &info.path,
            scope,
            &mut slice,
        )
    });
    match res {
        Ok(Some(d)) => diagnostics.push(d),
        Ok(None) => {}
        Err(err) => {
            slice.overlay_status = "unreadable";
            diagnostics.push(diag(
                "OVERLAY_UNREADABLE",
                &wt_label,
                format!("failed to read overlay: {err}"),
            ));
        }
    }
    Ok(slice)
}

fn build_impacted_callers(
    primary_conn: &dyn AnalyzeLattice,
    slices: &[WorktreeSlice],
    page: &QueryOptions,
    budget: &BudgetCheck<'_>,
) -> Result<(Vec<WorktreeImpactedCallerView>, usize)> {
    let mut hash_to_info: BTreeMap<i64, (String, BTreeSet<String>)> = BTreeMap::new();
    for s in slices {
        for m in &s.modified_symbols {
            if let Some(h) = m.primary_hash {
                hash_to_info
                    .entry(h)
                    .or_insert_with(|| (m.id.clone(), BTreeSet::new()))
                    .1
                    .insert(s.worktree_path.clone());
            }
        }
    }
    if hash_to_info.is_empty() {
        return Ok((Vec::new(), 0));
    }
    let frontier: Vec<i64> = hash_to_info.keys().copied().collect();
    let edges = GraphEdge::fetch_frontier(primary_conn, &frontier, true, false, budget)?;
    let caller_hashes: Vec<i64> = edges
        .iter()
        .map(|e| e.src)
        .collect::<BTreeSet<_>>()
        .into_iter()
        .collect();
    let callers = NodeSummary::load_by_hashes(primary_conn, &caller_hashes, budget)?;
    let mut grouped: BTreeMap<String, (&NodeSummary, BTreeSet<String>, BTreeSet<String>)> =
        BTreeMap::new();
    for edge in &edges {
        if let (Some(caller), Some((target_id, wts))) =
            (callers.get(&edge.src), hash_to_info.get(&edge.dst))
        {
            let e = grouped
                .entry(caller.id.clone())
                .or_insert_with(|| (caller, BTreeSet::new(), BTreeSet::new()));
            e.1.insert(target_id.clone());
            e.2.extend(wts.iter().cloned());
        }
    }
    let mut items: Vec<WorktreeImpactedCallerView> = grouped
        .into_values()
        .map(|(c, targets, wts)| WorktreeImpactedCallerView {
            id: c.id.clone(),
            kind: c.kind.clone(),
            name: c.name.clone(),
            qualname: c.qualname.clone(),
            path: c.path.clone(),
            line: c.line,
            end_line: c.end_line,
            language: c.language.clone(),
            target_symbols: targets.into_iter().collect(),
            worktrees: wts.into_iter().collect(),
        })
        .collect();
    items.sort_by(|a, b| (&a.path, a.line, &a.id).cmp(&(&b.path, b.line, &b.id)));
    let total = items.len();
    Ok((page_slice(&items, page).to_vec(), total))
}

fn slice_payload(
    scope: &str,
    primary_root: Option<&Path>,
    base_tree_oid: Option<&str>,
    slices: &[WorktreeSlice],
    overlapping: (Vec<WorktreeOverlapFileView>, Vec<WorktreeOverlapSymbolView>),
    callers: (Vec<WorktreeImpactedCallerView>, usize),
    diagnostics: Vec<WorktreeDiagnosticView>,
) -> WorktreeDiffAnalyzeView {
    let mut files = BTreeSet::new();
    let mut syms = BTreeSet::new();
    for s in slices {
        files.extend(s.changed_files.keys().cloned());
        syms.extend(s.modified_symbols.iter().map(|m| m.id.clone()));
    }
    let overlays_scanned = slices.iter().filter(|s| s.overlay_status != "none").count();
    let stale_overlays = slices
        .iter()
        .filter(|s| matches!(s.overlay_status, "stale_anchor" | "stale_schema"))
        .count();
    let worktrees: Vec<WorktreeSliceView> = slices
        .iter()
        .map(|s| WorktreeSliceView {
            path: s.worktree_path.clone(),
            branch: s.branch.clone(),
            head: s.head.clone(),
            overlay_status: s.overlay_status.to_owned(),
            base_tree_anchor: s.base_tree_oid.as_ref().map(|a| a.as_str().to_owned()),
            changed_files: s
                .changed_files
                .iter()
                .map(|(p, st)| WorktreeChangedFileView {
                    path: p.clone(),
                    status: st.clone(),
                })
                .collect(),
            affected_owners: s.affected_owners.iter().cloned().collect(),
            modified_symbols: s
                .modified_symbols
                .iter()
                .map(|m| WorktreeModifiedSymbolView {
                    id: m.id.clone(),
                    kind: m.kind.clone(),
                    name: m.name.clone(),
                    path: m.path.clone(),
                    change: m.change.to_owned(),
                })
                .collect(),
        })
        .collect();
    WorktreeDiffAnalyzeView {
        mode: "worktree_diff".to_owned(),
        target: scope.to_owned(),
        read_only: true,
        primary_root: primary_root.map(|p| p.to_string_lossy().into_owned()),
        base_tree_anchor: base_tree_oid.map(str::to_owned),
        summary: WorktreeDiffSummaryView {
            active_worktrees: slices.len() as u64,
            overlays_scanned: overlays_scanned as u64,
            stale_overlays: stale_overlays as u64,
            changed_files: files.len() as u64,
            modified_symbols: syms.len() as u64,
            overlapping_files: overlapping.0.len() as u64,
            overlapping_symbols: overlapping.1.len() as u64,
            impacted_callers: callers.1 as u64,
            diagnostics: diagnostics.len() as u64,
        },
        worktrees,
        overlapping_files: overlapping.0,
        overlapping_symbols: overlapping.1,
        impacted_callers: callers.0,
        diagnostics,
    }
}

/// Computes a strictly read-only cross-worktree overlap and conflict slice over active Git worktrees.
pub(super) fn analyze_worktree_diff(
    conn: &dyn AnalyzeLattice,
    root: &Path,
    target: &str,
    page: &QueryOptions,
    budget: &BudgetCheck<'_>,
) -> Result<WorktreeDiffAnalyzeView> {
    budget()?;
    let scope = strip_selector_uri_prefix(target.trim()).trim_end_matches('/');
    let Some(primary_raw) = primary_worktree_root(root) else {
        return Ok(slice_payload(
            scope,
            None,
            None,
            &[],
            (vec![], vec![]),
            (vec![], 0),
            vec![],
        ));
    };
    let primary_canon = canonical_root(&primary_raw)?;
    let primary_db_path = resolve_code_db_path(&primary_canon, None);
    let owned_primary_conn = primary_db_path
        .is_file()
        .then(|| OwnedSqliteLattice::open_readonly(&primary_db_path))
        .transpose()?;
    let primary_conn: &dyn AnalyzeLattice = owned_primary_conn
        .as_ref()
        .map_or(conn, |owned| owned as &dyn AnalyzeLattice);
    let primary_output_root = primary_conn.metadata_optional(MetadataKey::OutputRoot)?;
    let mut owned = list_owned_worktrees_info(&primary_canon)?;
    owned.sort_by(|a, b| a.path.cmp(&b.path));
    let (mut diagnostics, mut slices) = (Vec::new(), Vec::new());
    for info in owned
        .iter()
        .filter(|i| canonicalize_macos_var(&i.path) != primary_canon)
    {
        budget()?;
        slices.push(scan_linked_worktree(
            &primary_canon,
            primary_conn,
            primary_output_root.as_deref(),
            info,
            scope,
            &mut diagnostics,
        )?);
    }
    let mut file_owners: BTreeMap<String, BTreeMap<String, String>> = BTreeMap::new();
    let mut symbol_owners: BTreeMap<String, (&ModifiedSymbol, BTreeSet<String>)> = BTreeMap::new();
    for s in &slices {
        for (p, st) in &s.changed_files {
            file_owners
                .entry(p.clone())
                .or_default()
                .insert(s.worktree_path.clone(), st.clone());
        }
        for m in &s.modified_symbols {
            symbol_owners
                .entry(m.id.clone())
                .or_insert_with(|| (m, BTreeSet::new()))
                .1
                .insert(s.worktree_path.clone());
        }
    }
    let overlapping_files: Vec<WorktreeOverlapFileView> = file_owners
        .into_iter()
        .filter(|(_, wts)| wts.len() >= 2)
        .map(|(path, statuses)| WorktreeOverlapFileView {
            path,
            worktrees: statuses.keys().cloned().collect(),
            statuses,
        })
        .collect();
    let overlapping_symbols: Vec<WorktreeOverlapSymbolView> = symbol_owners
        .into_values()
        .filter(|(_, wts)| wts.len() >= 2)
        .map(|(m, wts)| WorktreeOverlapSymbolView {
            id: m.id.clone(),
            kind: m.kind.clone(),
            name: m.name.clone(),
            path: m.path.clone(),
            worktrees: wts.into_iter().collect(),
        })
        .collect();
    let callers = build_impacted_callers(primary_conn, &slices, page, budget)?;
    budget()?;
    Ok(slice_payload(
        scope,
        Some(&primary_canon),
        primary_output_root.as_deref(),
        &slices,
        (overlapping_files, overlapping_symbols),
        callers,
        diagnostics,
    ))
}
