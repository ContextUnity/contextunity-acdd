//! Canonical Markdown link, anchor, symbol-claim, and broken doc-edge checks for `evaluate_edit_pulse`.

use super::types::{EditPulseFinding, LiveCodeFile, LiveDocFile, PRIORITY_DOC_LINK};
use crate::models::tags::{EdgeKind, NodeKind};
use crate::spectrum::lint::docs_lint::{
    collect_claim_refs_from_details, is_document_link_target, load_symbol_claim_targets_for_paths,
    match_symbol_claim, SymbolClaimRef, SymbolClaimTargets, TargetCandidateNode,
};
use crate::store::schema::not_archived_sql;
use anyhow::Result;
use rusqlite::Connection;
use serde_json::Value;
use std::collections::{BTreeSet, HashMap, HashSet};
use std::path::Path;

fn live_target_candidates(file: &LiveCodeFile) -> Vec<TargetCandidateNode> {
    file.typed
        .facts
        .nodes
        .iter()
        .filter(|n| {
            !matches!(
                n.kind,
                NodeKind::Document | NodeKind::Invariant | NodeKind::Module | NodeKind::Impl
            )
        })
        .map(|n| TargetCandidateNode {
            id: n.id.clone(),
            name: n.name.clone(),
            qualname: n.qualname.clone(),
            line: n.line.max(1),
            end_line: n.end_line.max(n.line).max(1),
        })
        .collect()
}

pub(super) fn evaluate_live_docs(
    root: &Path,
    conn: Option<&Connection>,
    live_docs: &[LiveDocFile],
    live_code: &[LiveCodeFile],
    suppressed_paths: &HashSet<String>,
    out: &mut Vec<EditPulseFinding>,
) -> Result<()> {
    let live_doc_map: HashMap<&str, &LiveDocFile> =
        live_docs.iter().map(|d| (d.path.as_str(), d)).collect();
    let live_code_map: HashMap<&str, &LiveCodeFile> =
        live_code.iter().map(|c| (c.path.as_str(), c)).collect();

    if !live_docs.is_empty() {
        check_markdown_citations_and_claims(
            root,
            conn,
            live_docs,
            &live_doc_map,
            &live_code_map,
            suppressed_paths,
            out,
        )?;
    }
    if !live_code.is_empty() {
        if let Some(conn) = conn {
            check_broken_incoming_doc_edges(conn, live_code, &live_doc_map, out)?;
        }
    }
    Ok(())
}

struct PendingAnchorCheck<'a> {
    doc_path: &'a str,
    line: usize,
    target: &'a str,
    resolved_path: String,
    anchor: String,
}

enum CitationStatus {
    Valid,
    BrokenLink,
    BrokenAnchor,
    /// Target file exists outside the live set; its anchor is checked in one batch later.
    PendingAnchor {
        resolved_path: String,
        anchor: String,
    },
}

fn resolve_citation(
    root: &Path,
    doc_path: &str,
    target: &str,
    live_doc_map: &HashMap<&str, &LiveDocFile>,
) -> CitationStatus {
    if !is_document_link_target(target) {
        let raw_path = target.split('#').next().unwrap_or_default().trim();
        if raw_path.is_empty()
            || raw_path.starts_with('/')
            || raw_path.contains('\\')
            || raw_path.contains('?')
        {
            return CitationStatus::BrokenLink;
        }
        let base_dir = Path::new(doc_path).parent().unwrap_or(Path::new(""));
        let joined = acdd_core::fs::normalize_path(&base_dir.join(raw_path));
        return if acdd_core::fs::confined_io::checked_child(root, &joined).is_ok_and(|p| p.exists())
        {
            CitationStatus::Valid
        } else {
            CitationStatus::BrokenLink
        };
    }
    let Some((resolved_path, anchor)) = crate::docs::resolve_document_target(doc_path, target)
    else {
        return CitationStatus::BrokenLink;
    };
    if let Some(target_doc) = live_doc_map.get(resolved_path.as_ref()) {
        return if anchor.is_empty() || target_doc.anchors.contains(&anchor) {
            CitationStatus::Valid
        } else {
            CitationStatus::BrokenAnchor
        };
    }
    if !acdd_core::fs::confined_io::checked_child(root, Path::new(resolved_path.as_ref()))
        .is_ok_and(|p| p.is_file())
    {
        return CitationStatus::BrokenLink;
    }
    if anchor.is_empty() {
        return CitationStatus::Valid;
    }
    CitationStatus::PendingAnchor {
        resolved_path: resolved_path.into_owned(),
        anchor,
    }
}

/// Heading slugs per non-live target path: indexed `doc_sections` first, then a confined
/// disk parse for paths the index does not know.
fn load_anchor_slugs(
    root: &Path,
    conn: Option<&Connection>,
    anchor_paths: &BTreeSet<&str>,
) -> Result<HashMap<String, HashSet<String>>> {
    let mut anchors_by_path: HashMap<String, HashSet<String>> = HashMap::new();
    if let Some(conn) = conn {
        let paths_json = serde_json::to_string(anchor_paths)?;
        let mut stmt = conn.prepare(
            "SELECT path, section_title FROM doc_sections
             WHERE path IN (SELECT value FROM json_each(?1))",
        )?;
        let mut rows = stmt.query([&paths_json])?;
        while let Some(row) = rows.next()? {
            let path: String = row.get(0)?;
            let slug = crate::docs::markdown_slug(&row.get::<_, String>(1)?);
            let set = anchors_by_path.entry(path).or_default();
            if !slug.is_empty() {
                set.insert(slug);
            }
        }
    }
    for &target_path in anchor_paths {
        if anchors_by_path.contains_key(target_path) {
            continue;
        }
        let Ok(content) =
            acdd_core::fs::confined_io::read_confined_regular_utf8(root, Path::new(target_path))
        else {
            continue;
        };
        if let Ok(sections) = // allow-discard: unparseable doc yields no anchor slugs
            crate::docs::extract_with_details_with_zones(
                target_path,
                &content,
                0.0,
                &[],
                None,
            )
        {
            let set = sections
                .into_iter()
                .map(|(sec, _)| crate::docs::markdown_slug(&sec.section_title))
                .filter(|s| !s.is_empty())
                .collect();
            anchors_by_path.insert(target_path.to_owned(), set);
        }
    }
    Ok(anchors_by_path)
}

fn verify_pending_anchors(
    root: &Path,
    conn: Option<&Connection>,
    pending_anchors: &[PendingAnchorCheck<'_>],
    out: &mut Vec<EditPulseFinding>,
) -> Result<()> {
    if pending_anchors.is_empty() {
        return Ok(());
    }
    let anchor_paths: BTreeSet<&str> = pending_anchors
        .iter()
        .map(|p| p.resolved_path.as_str())
        .collect();
    let anchors_by_path = load_anchor_slugs(root, conn, &anchor_paths)?;
    for pending in pending_anchors {
        if anchors_by_path
            .get(&pending.resolved_path)
            .is_some_and(|set| !set.contains(&pending.anchor))
        {
            out.push(EditPulseFinding::new(
                PRIORITY_DOC_LINK,
                "doc_link",
                pending.doc_path,
                pending.line,
                format!("broken doc anchor `{}`", pending.target),
            ));
        }
    }
    Ok(())
}

fn check_markdown_citations_and_claims(
    root: &Path,
    conn: Option<&Connection>,
    live_docs: &[LiveDocFile],
    live_doc_map: &HashMap<&str, &LiveDocFile>,
    live_code_map: &HashMap<&str, &LiveCodeFile>,
    suppressed_paths: &HashSet<String>,
    out: &mut Vec<EditPulseFinding>,
) -> Result<()> {
    let mut pending_anchors: Vec<PendingAnchorCheck<'_>> = Vec::new();
    let mut claims: Vec<SymbolClaimRef> = Vec::new();
    let link_finding = |doc_path: &str, line: usize, message: String| {
        EditPulseFinding::new(PRIORITY_DOC_LINK, "doc_link", doc_path, line, message)
    };

    for doc in live_docs {
        for (_sec, details) in &doc.sections {
            let section_line = details.get("line").and_then(Value::as_i64).unwrap_or(1);
            collect_claim_refs_from_details(&doc.path, section_line, details, &mut claims);
            let citations = details.get("citations").and_then(Value::as_array);
            for citation in citations.into_iter().flatten() {
                let Some(target) = citation.get("target").and_then(Value::as_str) else {
                    continue;
                };
                if target.contains("://") || target.starts_with("mailto:") {
                    continue;
                }
                let line = citation.get("line").and_then(Value::as_u64).map_or(
                    crate::models::sql_usize(section_line, 1),
                    crate::models::json_usize,
                );
                match resolve_citation(root, &doc.path, target, live_doc_map) {
                    CitationStatus::Valid => {}
                    CitationStatus::BrokenLink => out.push(link_finding(
                        &doc.path,
                        line,
                        format!("broken doc link `{target}`"),
                    )),
                    CitationStatus::BrokenAnchor => out.push(link_finding(
                        &doc.path,
                        line,
                        format!("broken doc anchor `{target}`"),
                    )),
                    CitationStatus::PendingAnchor {
                        resolved_path,
                        anchor,
                    } => pending_anchors.push(PendingAnchorCheck {
                        doc_path: &doc.path,
                        line,
                        target,
                        resolved_path,
                        anchor,
                    }),
                }
            }
        }
    }

    verify_pending_anchors(root, conn, &pending_anchors, out)?;
    check_live_symbol_claims(root, conn, &claims, live_code_map, suppressed_paths, out)
}

fn load_unindexed_disk_symbol_targets(
    root: &Path,
    missing_paths: &BTreeSet<&str>,
    indexed_code_paths: &mut HashSet<String>,
    candidates_by_path: &mut HashMap<String, Vec<TargetCandidateNode>>,
    line_count_cache: &mut HashMap<String, Option<usize>>,
) {
    for &target_path in missing_paths {
        if indexed_code_paths.contains(target_path) {
            continue;
        }
        let Some(lang) = crate::languages::for_path(Path::new(target_path)) else {
            continue;
        };
        let Ok(src) =
            acdd_core::fs::confined_io::read_confined_regular_utf8(root, Path::new(target_path))
        else {
            continue;
        };
        indexed_code_paths.insert(target_path.to_owned());
        line_count_cache.insert(target_path.to_owned(), Some(src.lines().count().max(1)));
        // allow-discard: skip unparseable unindexed file
        if let Ok(typed) = crate::ast::extract_typed(target_path, lang.id(), &src) {
            let fake = LiveCodeFile {
                path: target_path.to_owned(),
                lang: lang.id(),
                source: src,
                typed,
                file_is_test: false,
                test_spans: Vec::new(),
                unchanged_callables: None,
            };
            candidates_by_path.insert(target_path.to_owned(), live_target_candidates(&fake));
        }
    }
}

fn check_live_symbol_claims(
    root: &Path,
    conn: Option<&Connection>,
    claims: &[SymbolClaimRef],
    live_code_map: &HashMap<&str, &LiveCodeFile>,
    suppressed_paths: &HashSet<String>,
    out: &mut Vec<EditPulseFinding>,
) -> Result<()> {
    if claims.is_empty() {
        return Ok(());
    }
    let mut candidates_by_path: HashMap<String, Vec<TargetCandidateNode>> = HashMap::new();
    let mut indexed_code_paths: HashSet<String> = HashSet::new();
    let mut line_count_cache: HashMap<String, Option<usize>> = HashMap::new();

    for (path, file) in live_code_map {
        candidates_by_path.insert((*path).to_owned(), live_target_candidates(file));
        indexed_code_paths.insert((*path).to_owned());
        line_count_cache.insert((*path).to_owned(), Some(file.source.lines().count().max(1)));
    }

    let missing_paths: BTreeSet<&str> = claims
        .iter()
        .map(|c| c.target_path.as_str())
        .filter(|p| !live_code_map.contains_key(*p) && !suppressed_paths.contains(*p))
        .collect();
    if let (Some(conn), false) = (conn, missing_paths.is_empty()) {
        let SymbolClaimTargets {
            candidates_by_path: db_candidates,
            indexed_code_paths: db_indexed,
        } = load_symbol_claim_targets_for_paths(conn, &missing_paths)?;
        indexed_code_paths.extend(db_indexed);
        candidates_by_path.extend(db_candidates);
    }

    load_unindexed_disk_symbol_targets(
        root,
        &missing_paths,
        &mut indexed_code_paths,
        &mut candidates_by_path,
        &mut line_count_cache,
    );

    for claim in claims {
        let cands = candidates_by_path
            .get(&claim.target_path)
            .map(Vec::as_slice)
            .unwrap_or(&[]);
        let (matched, _) = match_symbol_claim(cands, &claim.name);
        if matched.is_empty() {
            if !indexed_code_paths.contains(&claim.target_path)
                && !claim.target_path.starts_with('[')
                && acdd_core::fs::confined_io::checked_child(root, Path::new(&claim.target_path))
                    .is_ok_and(|p| p.is_file())
            {
                continue;
            }
            out.push(EditPulseFinding::new(
                PRIORITY_DOC_LINK,
                "doc_link",
                claim.doc_path.clone(),
                claim.line,
                format!(
                    "broken symbol claim `{}` against `{}`",
                    claim.name, claim.target_path
                ),
            ));
            continue;
        }
        if claim.start_line.is_none() || claim.end_line.is_none() {
            continue;
        }
        let source_lines = *line_count_cache
            .entry(claim.target_path.clone())
            .or_insert_with(|| {
                // allow-discard: unreadable source skips line-range check
                acdd_core::fs::confined_io::read_confined_regular_utf8(
                    root,
                    Path::new(&claim.target_path),
                )
                .ok()
                .map(|src| src.lines().count().max(1))
            });
        if let Some((start, end, _)) = claim.line_range_mismatch(&matched, source_lines, true) {
            out.push(EditPulseFinding::new(
                PRIORITY_DOC_LINK,
                "doc_link",
                claim.doc_path.clone(),
                claim.line,
                format!(
                    "stale symbol line range #L{start}-L{end} for `{}` in `{}`",
                    claim.name, claim.target_path
                ),
            ));
        }
    }
    Ok(())
}

fn check_broken_incoming_doc_edges(
    conn: &Connection,
    live_code: &[LiveCodeFile],
    live_doc_map: &HashMap<&str, &LiveDocFile>,
    out: &mut Vec<EditPulseFinding>,
) -> Result<()> {
    let live_map: HashMap<&str, &LiveCodeFile> =
        live_code.iter().map(|c| (c.path.as_str(), c)).collect();
    let paths_json = serde_json::to_string(&live_code.iter().map(|c| &c.path).collect::<Vec<_>>())?;
    let mut stmt = conn.prepare(&format!(
        "SELECT tp.path, target.id, target.kind, target.qualname, target.line,
                e.kind, dp.path, doc.line
         FROM json_each(?1) req
         JOIN path_dictionary tp ON tp.path = req.value
         JOIN nodes target ON target.path_id = tp.path_id
         JOIN edges e ON e.dst_hash = target.node_hash AND e.kind IN ('{documents}', '{governs}')
         JOIN nodes doc ON doc.node_hash = e.src_hash
         JOIN path_dictionary dp ON dp.path_id = doc.path_id
         WHERE {not_archived}
         ORDER BY tp.path, target.line, dp.path, doc.line",
        documents = EdgeKind::Documents,
        not_archived = not_archived_sql("dp.path"),
        governs = EdgeKind::Governs,
    ))?;
    let rows = stmt.query_map([&paths_json], |row| {
        Ok((
            row.get::<_, String>(0)?,
            row.get::<_, String>(1)?,
            row.get::<_, String>(2)?,
            row.get::<_, String>(3)?,
            row.get::<_, i64>(4)?,
            row.get::<_, String>(5)?,
            row.get::<_, String>(6)?,
            row.get::<_, i64>(7)?,
        ))
    })?;
    for row in rows {
        let (
            target_path,
            target_id,
            target_kind,
            target_qualname,
            target_line,
            edge_kind,
            doc_path,
            doc_line,
        ) = row?;
        if live_doc_map.contains_key(doc_path.as_str()) {
            continue;
        }
        let Some(live) = live_map.get(target_path.as_str()) else {
            continue;
        };
        let still_exists = live.typed.facts.nodes.iter().any(|n| {
            n.id == target_id || (n.kind.as_str() == target_kind && n.qualname == target_qualname)
        });
        if !still_exists {
            out.push(EditPulseFinding::new(
                PRIORITY_DOC_LINK,
                "doc_link",
                target_path,
                crate::models::sql_usize(target_line, 1),
                format!(
                    "symbol `{target_qualname}` renamed or deleted; breaks `{edge_kind}` link from {doc_path}:{doc_line}"
                ),
            ));
        }
    }
    Ok(())
}
