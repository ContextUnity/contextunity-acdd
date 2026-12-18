use super::provenance::{
    is_trivial_trait_mapper, load_shadowed_paths, load_standard_mapper_method_ids,
};
use super::types::{
    effective_restriction, effective_stmt_hash, owner_reachable, path_matches_probe,
    DuplicateCandidate, DuplicateGroup, DuplicateLocation, DuplicateScanRequest, LiveDuplicateFile,
    MatchType, ReuseHint, SymbolDuplicateReport,
};
use crate::db::test_scope::{load_test_line_spans, node_test_spans, FileRoles};
use crate::models::{
    details::NodeDetailKey,
    tags::{EdgeKind, NodeKind},
    StatementFingerprint,
};
use acdd_core::file_roles::{is_test_line, TestLineSpans};
use anyhow::Result;
use rusqlite::Connection;
use sha2::{Digest, Sha256};
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};

fn lcs_statement_len(
    a: &[StatementFingerprint],
    b: &[StatementFingerprint],
    use_skeleton: bool,
) -> usize {
    let (short, long) = if a.len() <= b.len() { (a, b) } else { (b, a) };
    let mut prev = vec![0usize; short.len() + 1];
    let mut curr = vec![0usize; short.len() + 1];
    for x in long {
        let xh = effective_stmt_hash(x, use_skeleton);
        for (j, y) in short.iter().enumerate() {
            curr[j + 1] =
                if xh == effective_stmt_hash(y, use_skeleton) && x.token_count == y.token_count {
                    prev[j] + 1
                } else {
                    curr[j].max(prev[j + 1])
                };
        }
        std::mem::swap(&mut prev, &mut curr);
        curr.fill(0);
    }
    prev[short.len()]
}

fn jaccard_statement_similarity(
    a: &[StatementFingerprint],
    b: &[StatementFingerprint],
    use_skeleton: bool,
) -> f64 {
    let mut counts: HashMap<(u64, usize), usize> = HashMap::with_capacity(a.len());
    for s in a {
        *counts
            .entry((effective_stmt_hash(s, use_skeleton), s.token_count))
            .or_default() += 1;
    }
    let mut intersection = 0usize;
    for s in b {
        if let Some(rem) = counts.get_mut(&(effective_stmt_hash(s, use_skeleton), s.token_count)) {
            if *rem > 0 {
                *rem -= 1;
                intersection += 1;
            }
        }
    }
    let union = a.len() + b.len() - intersection;
    if union == 0 {
        0.0
    } else {
        intersection as f64 / union as f64
    }
}

fn compute_statement_similarity(
    a: &[StatementFingerprint],
    b: &[StatementFingerprint],
    use_skeleton: bool,
    min_ratio: f64,
) -> f64 {
    if a.is_empty() || b.is_empty() {
        return 0.0;
    }
    let max_len = a.len().max(b.len());
    let min_len = a.len().min(b.len());
    if (min_len as f64) < min_ratio * max_len as f64 {
        return 0.0;
    }
    let score = |skeleton: bool| {
        let lcs_ratio = lcs_statement_len(a, b, skeleton) as f64 / max_len as f64;
        0.5 * lcs_ratio + 0.5 * jaccard_statement_similarity(a, b, skeleton)
    };
    let exact = score(false);
    use_skeleton
        .then(|| score(true))
        .map_or(exact, |s| s.max(exact))
}

fn hash_statement_slice(stmts: &[StatementFingerprint]) -> [u8; 32] {
    let mut hasher = Sha256::new();
    for stmt in stmts {
        hasher.update(stmt.hash.to_le_bytes());
        hasher.update(stmt.token_count.to_le_bytes());
    }
    hasher.finalize().into()
}

#[derive(Clone, Copy)]
struct StmtSpan {
    candidate_idx: usize,
    stmt_start: usize,
    stmt_end: usize,
}

fn non_overlapping_window_occs(occs: &[(usize, usize)], window_size: usize) -> Vec<(usize, usize)> {
    let mut by_candidate: BTreeMap<usize, Vec<usize>> = BTreeMap::new();
    for &(candidate_idx, stmt_start) in occs {
        by_candidate
            .entry(candidate_idx)
            .or_default()
            .push(stmt_start);
    }
    let mut selected = Vec::new();
    for (candidate_idx, mut starts) in by_candidate {
        starts.sort_unstable();
        let mut sym_selected: Vec<usize> = Vec::new();
        for start in starts {
            if sym_selected
                .iter()
                .any(|&s| start.abs_diff(s) < window_size)
            {
                continue;
            }
            sym_selected.push(start);
        }
        for start in sym_selected {
            selected.push((candidate_idx, start));
        }
    }
    selected
}

struct PreparedDupCandidate {
    body_hash: Option<[u8; 32]>,
    statements: Vec<StatementFingerprint>,
}

fn dedup_sort_and_count_locations(
    candidates: &[DuplicateCandidate],
    mut raw: Vec<DuplicateLocation>,
    counted_duplicate_locations: &mut HashSet<(String, usize)>,
) -> Option<(Vec<DuplicateLocation>, usize)> {
    let mut unique = Vec::new();
    let mut seen = HashSet::new();
    for loc in raw.drain(..) {
        if seen.insert((candidates[loc.candidate_idx].path.as_str(), loc.line)) {
            unique.push(loc);
        }
    }
    if unique.len() < 2 {
        return None;
    }
    unique.sort_by(|a, b| {
        candidates[a.candidate_idx]
            .path
            .cmp(&candidates[b.candidate_idx].path)
            .then_with(|| a.line.cmp(&b.line))
    });
    let dup_count = unique[1..]
        .iter()
        .filter(|loc| {
            counted_duplicate_locations
                .insert((candidates[loc.candidate_idx].path.clone(), loc.line))
        })
        .count();
    Some((unique, dup_count))
}

fn push_symbol_group(
    candidates: &[DuplicateCandidate],
    indices: &[usize],
    match_type: MatchType,
    counted_duplicate_locations: &mut HashSet<(String, usize)>,
    whole_symbol_duplicate_members: &mut HashSet<usize>,
    result_groups: &mut Vec<DuplicateGroup>,
) {
    let raw: Vec<DuplicateLocation> = indices
        .iter()
        .map(|&i| DuplicateLocation {
            candidate_idx: i,
            line: candidates[i].line,
            end_line: candidates[i].end_line,
        })
        .collect();
    let Some((locations, dup_line_locations)) =
        dedup_sort_and_count_locations(candidates, raw, counted_duplicate_locations)
    else {
        return;
    };
    let rep_idx = locations[0].candidate_idx;
    let first = &candidates[rep_idx];
    let line_count = first.end_line.saturating_sub(first.line) + 1;
    for loc in &locations {
        whole_symbol_duplicate_members.insert(loc.candidate_idx);
    }
    result_groups.push(DuplicateGroup {
        rep_idx,
        line_count,
        match_type,
        locations,
        duplicated_lines: line_count * dup_line_locations,
    });
}

type V1SkeletonMap = HashMap<String, Vec<(String, Vec<u64>)>>;

fn load_cached_statement_skeletons(
    conn: &Connection,
    needed_paths: &HashSet<String>,
    fp_by_node: &mut HashMap<(String, String), Vec<StatementFingerprint>>,
) -> (HashSet<String>, V1SkeletonMap) {
    let mut resolved_v2: HashSet<String> = HashSet::new();
    let mut v1_skeletons: V1SkeletonMap = HashMap::new();
    let Ok(mut skel_stmt) = conn.prepare("SELECT path, skeleton_blob FROM statement_skeletons")
    else {
        return (resolved_v2, v1_skeletons);
    };
    let Ok(mut skel_rows) = skel_stmt.query([]) else {
        return (resolved_v2, v1_skeletons);
    };
    while let Ok(Some(row)) = skel_rows.next() {
        let Some(path) = row
            .get::<_, String>(0)
            .ok()
            .filter(|p| needed_paths.contains(p))
        else {
            continue;
        };
        let Ok(blob) = row.get::<_, Vec<u8>>(1) else {
            continue;
        };
        if let Some(decoded) = crate::typed_facts::decode_statement_skeleton_tuples(&blob) {
            for (node_id, stmts) in decoded {
                fp_by_node.insert((path.clone(), node_id), stmts);
            }
            resolved_v2.insert(path);
        } else if let Some(decoded) = crate::typed_facts::decode_statement_skeletons(&blob) {
            v1_skeletons.insert(path, decoded);
        }
    }
    (resolved_v2, v1_skeletons)
}

fn load_fallback_local_facts_fingerprints(
    conn: &Connection,
    needed_paths: &HashSet<String>,
    resolved_v2: &HashSet<String>,
    v1_skeletons: &mut V1SkeletonMap,
    fp_by_node: &mut HashMap<(String, String), Vec<StatementFingerprint>>,
) -> Result<()> {
    let mut stmt = conn.prepare("SELECT path, facts_blob FROM local_facts")?;
    let mut rows = stmt.query([])?;
    while let Some(row) = rows.next()? {
        let path: String = row.get(0)?;
        if !needed_paths.contains(&path) || resolved_v2.contains(&path) {
            continue;
        }
        let Ok(typed) = crate::typed_facts::decode_facts(&row.get::<_, Vec<u8>>(1)?) else {
            continue;
        };
        for entry in typed.facts.statement_fingerprints {
            fp_by_node.insert((path.clone(), entry.node_id), entry.statements);
        }
        for (node_id, skel_hashes) in v1_skeletons.remove(&path).into_iter().flatten() {
            let Some(stmts) = fp_by_node.get_mut(&(path.clone(), node_id)) else {
                continue;
            };
            for (stmt, skel) in stmts.iter_mut().zip(skel_hashes) {
                stmt.skeleton_hash = skel;
            }
        }
    }
    Ok(())
}

fn load_statement_fingerprints_for_paths(
    conn: &Connection,
    needed_paths: &HashSet<String>,
) -> Result<HashMap<(String, String), Vec<StatementFingerprint>>> {
    let mut fp_by_node: HashMap<(String, String), Vec<StatementFingerprint>> = HashMap::new();
    if needed_paths.is_empty() {
        return Ok(fp_by_node);
    }
    let (resolved_v2, mut v1_skeletons) =
        load_cached_statement_skeletons(conn, needed_paths, &mut fp_by_node);
    // Fall back to Zstd `local_facts` decompression only for paths missing v2 skeletons
    // (cold/synthetic DBs or pre-UX-005 v1 rows).
    if resolved_v2.len() < needed_paths.len() {
        load_fallback_local_facts_fingerprints(
            conn,
            needed_paths,
            &resolved_v2,
            &mut v1_skeletons,
            &mut fp_by_node,
        )?;
    }
    Ok(fp_by_node)
}

fn collect_block_window_buckets(
    raw_candidates: &[DuplicateCandidate],
    prepared: &[PreparedDupCandidate],
    whole_symbol_duplicate_members: &HashSet<usize>,
    window_size: usize,
) -> BTreeMap<Vec<usize>, Vec<Vec<StmtSpan>>> {
    let mut block_hashes: BTreeMap<[u8; 32], Vec<(usize, usize)>> = BTreeMap::new();
    for (idx, p) in prepared.iter().enumerate() {
        if p.statements.len() < window_size {
            continue;
        }
        for w_start in 0..=p.statements.len().saturating_sub(window_size) {
            let hash = hash_statement_slice(&p.statements[w_start..w_start + window_size]);
            block_hashes.entry(hash).or_default().push((idx, w_start));
        }
    }

    let mut buckets: BTreeMap<Vec<usize>, Vec<Vec<StmtSpan>>> = BTreeMap::new();
    for (_hash, occs) in block_hashes {
        let filtered = non_overlapping_window_occs(&occs, window_size);
        if filtered.len() < 2
            || filtered
                .iter()
                .all(|(idx, _)| whole_symbol_duplicate_members.contains(idx))
        {
            continue;
        }
        let mut seen_locs: HashSet<(&str, usize)> = HashSet::new();
        let mut spans: Vec<StmtSpan> = Vec::with_capacity(filtered.len());
        for (candidate_idx, stmt_start) in filtered {
            let path = raw_candidates[candidate_idx].path.as_str();
            let line = prepared[candidate_idx].statements[stmt_start].line;
            if seen_locs.insert((path, line)) {
                spans.push(StmtSpan {
                    candidate_idx,
                    stmt_start,
                    stmt_end: stmt_start + window_size,
                });
            }
        }
        if spans.len() < 2 {
            continue;
        }
        spans.sort_by(|a, b| {
            a.candidate_idx
                .cmp(&b.candidate_idx)
                .then_with(|| a.stmt_start.cmp(&b.stmt_start))
        });
        let cand_key: Vec<usize> = spans.iter().map(|s| s.candidate_idx).collect();
        buckets.entry(cand_key).or_default().push(spans);
    }
    buckets
}

fn merge_adjacent_window_groups(
    mut group_list: Vec<Vec<StmtSpan>>,
    window_size: usize,
) -> Vec<Vec<StmtSpan>> {
    group_list.sort_by(|a, b| {
        a.iter()
            .map(|s| s.stmt_start)
            .cmp(b.iter().map(|s| s.stmt_start))
    });
    let mut merged: Vec<Vec<StmtSpan>> = Vec::new();
    for next in group_list {
        if let Some(prev) = merged.iter_mut().find(|prev| {
            prev.len() == next.len()
                && prev
                    .iter()
                    .zip(&next)
                    .all(|(p, n)| n.stmt_start == p.stmt_end - window_size + 1)
        }) {
            for p in prev.iter_mut() {
                p.stmt_end += 1;
            }
        } else {
            merged.push(next);
        }
    }
    merged
}

fn coalesce_block_window_matches(
    raw_candidates: &[DuplicateCandidate],
    prepared: &[PreparedDupCandidate],
    whole_symbol_duplicate_members: &HashSet<usize>,
    window_size: usize,
    counted_duplicate_locations: &mut HashSet<(String, usize)>,
    result_groups: &mut Vec<DuplicateGroup>,
) {
    let buckets = collect_block_window_buckets(
        raw_candidates,
        prepared,
        whole_symbol_duplicate_members,
        window_size,
    );
    for (_, group_list) in buckets {
        for spans in merge_adjacent_window_groups(group_list, window_size) {
            let raw_locs = spans
                .into_iter()
                .map(|span| {
                    let stmts = &prepared[span.candidate_idx].statements;
                    DuplicateLocation {
                        candidate_idx: span.candidate_idx,
                        line: stmts[span.stmt_start].line,
                        end_line: stmts[span.stmt_end - 1].end_line,
                    }
                })
                .collect();
            let Some((locations, dup_line_locations)) = dedup_sort_and_count_locations(
                raw_candidates,
                raw_locs,
                counted_duplicate_locations,
            ) else {
                continue;
            };
            let line_count = locations[0]
                .end_line
                .saturating_sub(locations[0].line)
                .saturating_add(1);
            result_groups.push(DuplicateGroup {
                rep_idx: locations[0].candidate_idx,
                line_count,
                match_type: MatchType::Block,
                locations,
                duplicated_lines: line_count * dup_line_locations,
            });
        }
    }
}

type StatementOverlapIndex = HashMap<(u64, usize), Vec<usize>>;

fn build_statement_overlap_index(
    prepared: &[PreparedDupCandidate],
) -> (StatementOverlapIndex, Vec<usize>) {
    let mut stmt_index: StatementOverlapIndex = HashMap::new();
    let mut similar_pool: Vec<usize> = Vec::new();
    for (idx, p) in prepared.iter().enumerate() {
        if p.body_hash.is_none() {
            continue;
        }
        similar_pool.push(idx);
        let keys: HashSet<_> = p
            .statements
            .iter()
            .map(|s| (effective_stmt_hash(s, true), s.token_count))
            .collect();
        for key in keys {
            stmt_index.entry(key).or_default().push(idx);
        }
    }
    (stmt_index, similar_pool)
}

fn score_similar_peers(
    rep_idx: usize,
    raw_candidates: &[DuplicateCandidate],
    prepared: &[PreparedDupCandidate],
    stmt_index: &HashMap<(u64, usize), Vec<usize>>,
    clustered: &HashSet<usize>,
    min_ratio: f64,
) -> Vec<(usize, f64)> {
    let rep_stmts = &prepared[rep_idx].statements;
    let rep_trivial = is_trivial_trait_mapper(
        raw_candidates[rep_idx].is_standard_mapper_impl,
        rep_stmts.len(),
    );
    let mut overlap_counts: HashMap<usize, usize> = HashMap::new();
    let mut skipped_common = 0usize;
    for s in rep_stmts {
        let Some(cands) = stmt_index.get(&(effective_stmt_hash(s, true), s.token_count)) else {
            continue;
        };
        if cands.len() > 64 {
            skipped_common += 1;
            continue;
        }
        for &cand_idx in cands {
            if cand_idx != rep_idx && !clustered.contains(&cand_idx) {
                *overlap_counts.entry(cand_idx).or_default() += 1;
            }
        }
    }
    let mut scored: Vec<(usize, f64)> = overlap_counts
        .into_iter()
        .filter(|&(cand_idx, shared)| {
            let max_len = rep_stmts.len().max(prepared[cand_idx].statements.len());
            (shared + skipped_common) as f64 >= min_ratio * max_len as f64
        })
        .map(|(cand_idx, _)| {
            let cand_stmts = &prepared[cand_idx].statements;
            let use_skeleton = !rep_trivial
                && !is_trivial_trait_mapper(
                    raw_candidates[cand_idx].is_standard_mapper_impl,
                    cand_stmts.len(),
                );
            let sim = compute_statement_similarity(rep_stmts, cand_stmts, use_skeleton, min_ratio);
            (cand_idx, sim)
        })
        .collect();
    scored.sort_unstable_by_key(|s| s.0);
    scored
}

fn cluster_similar_candidates(
    raw_candidates: &[DuplicateCandidate],
    prepared: &[PreparedDupCandidate],
    is_probe: &[bool],
    req: &DuplicateScanRequest<'_>,
    counted_duplicate_locations: &mut HashSet<(String, usize)>,
    whole_symbol_duplicate_members: &mut HashSet<usize>,
    result_groups: &mut Vec<DuplicateGroup>,
) -> Vec<ReuseHint> {
    let (thresholds, registry) = (req.thresholds, req.registry);
    let similar_ratio = thresholds.similar_percent as f64 / 100.0;
    let hint_ratio = thresholds.hint_percent as f64 / 100.0;
    // Similarity never exceeds the shared-statement or length ratio, so the lower configured
    // threshold soundly bounds every prefilter below.
    let min_ratio = similar_ratio.min(hint_ratio);
    let (stmt_index, similar_pool) = build_statement_overlap_index(prepared);
    let mut clustered: HashSet<usize> = HashSet::new();
    let mut reuse_hints: Vec<ReuseHint> = Vec::new();
    for &rep_idx in &similar_pool {
        if !is_probe[rep_idx] || clustered.contains(&rep_idx) {
            continue;
        }
        let scored = score_similar_peers(
            rep_idx,
            raw_candidates,
            prepared,
            &stmt_index,
            &clustered,
            min_ratio,
        );
        let group: Vec<usize> = std::iter::once(rep_idx)
            .chain(scored.iter().filter(|s| s.1 >= similar_ratio).map(|s| s.0))
            .collect();
        let hint_rank = |(idx, sim): (usize, f64)| {
            (raw_candidates[idx].inbound_callers, (sim * 1000.0).floor())
        };
        let best_hint = scored
            .iter()
            .copied()
            .filter(|&(idx, sim)| {
                (hint_ratio..similar_ratio).contains(&sim)
                    && raw_candidates[idx].path != raw_candidates[rep_idx].path
                    && owner_reachable(registry, &raw_candidates[rep_idx], &raw_candidates[idx])
            })
            .reduce(|best, next| {
                if hint_rank(next) > hint_rank(best) {
                    next
                } else {
                    best
                }
            });
        let rep_hash = prepared[rep_idx].body_hash;
        if group.len() >= 2 && group.iter().any(|&m| prepared[m].body_hash != rep_hash) {
            clustered.extend(&group);
            push_symbol_group(
                raw_candidates,
                &group,
                MatchType::Similar,
                counted_duplicate_locations,
                whole_symbol_duplicate_members,
                result_groups,
            );
        } else if let Some((owner_idx, sim)) = best_hint {
            let probe = &raw_candidates[rep_idx];
            let owner = &raw_candidates[owner_idx];
            reuse_hints.push(ReuseHint {
                probe_name: probe.name.clone(),
                probe_path: probe.path.clone(),
                probe_line: probe.line,
                owner_name: owner.name.clone(),
                owner_path: owner.path.clone(),
                owner_line: owner.line,
                owner_signature: owner.signature.clone(),
                inbound_callers: owner.inbound_callers,
                similarity: sim,
            });
        }
    }
    reuse_hints
}

/// A mutual overlap is one finding: keep the direction whose owner is the better canonical owner
/// (more callers, then the earlier location).
fn drop_mirrored_hints(hints: &mut Vec<ReuseHint>) {
    let owner_rank = |h: &ReuseHint| {
        (
            h.inbound_callers,
            std::cmp::Reverse((h.owner_path.clone(), h.owner_line)),
        )
    };
    let all = hints.clone();
    hints.retain(|h| {
        all.iter()
            .filter(|m| {
                (&m.owner_path, m.owner_line) == (&h.probe_path, h.probe_line)
                    && (&m.probe_path, m.probe_line) == (&h.owner_path, h.owner_line)
            })
            .all(|m| owner_rank(h) > owner_rank(m))
    });
}

pub(crate) fn collect_symbol_duplicates(
    conn: &Connection,
    req: &DuplicateScanRequest<'_>,
) -> Result<SymbolDuplicateReport> {
    collect_symbol_duplicates_with_live(Some(conn), req, &[], &HashSet::new())
}

#[derive(Default)]
struct DuplicateCandidatePool {
    node_ids: Vec<String>,
    raw_candidates: Vec<DuplicateCandidate>,
    is_probe: Vec<bool>,
    fp_by_node: HashMap<(String, String), Vec<StatementFingerprint>>,
}

fn load_db_duplicate_candidates(
    conn: &Connection,
    req: &DuplicateScanRequest<'_>,
    include_tests: bool,
    live_paths: &HashSet<&str>,
    suppressed_paths: &HashSet<&str>,
    skip_candidate: &impl Fn(&str, usize) -> bool,
    pool: &mut DuplicateCandidatePool,
) -> Result<()> {
    let shadowed_paths = load_shadowed_paths(conn)?;
    let standard_mapper_methods = load_standard_mapper_method_ids(conn, &shadowed_paths)?;
    let mut needed_paths: HashSet<String> = HashSet::new();

    let mut stmt = conn.prepare(&format!(
        "SELECT n.id, n.name, n.qualname, n.kind, n.line, n.end_line, p.path,
                COALESCE(json_extract(n.details, '$.signature'), ''),
                (SELECT COUNT(DISTINCT e.src_hash) FROM edges e WHERE e.dst_hash = n.node_hash AND e.kind = '{calls}') AS inbound_callers,
                COALESCE(
                    json_extract(n.details, '$.{impl_trait}'),
                    (SELECT json_extract(owner.details, '$.{impl_trait}')
                     FROM edges e_own
                     JOIN nodes owner ON owner.node_hash = e_own.src_hash
                     WHERE e_own.dst_hash = n.node_hash
                       AND e_own.kind = '{contains}'
                       AND owner.kind = '{impl_kind}'
                     LIMIT 1)
                ) AS resolved_impl_trait,
                json_extract(n.details, '$.{is_public}'),
                json_extract(n.details, '$.{restricted}')
         FROM nodes n
         JOIN path_dictionary p ON p.path_id = n.path_id
         LEFT JOIN files f ON f.path = p.path
         WHERE n.kind IN ('{function}', '{method}')
           AND (?1 = 1 OR (n.is_test = 0 AND n.generated = 0 AND COALESCE(f.is_test, 0) = 0))
         ORDER BY p.path, n.line",
        impl_trait = NodeDetailKey::IMPL_TRAIT,
        is_public = NodeDetailKey::IS_PUBLIC,
        restricted = NodeDetailKey::RESTRICTED_VISIBILITY,
        calls = EdgeKind::Calls.as_str(),
        contains = EdgeKind::Contains.as_str(),
        impl_kind = NodeKind::Impl.as_str(),
        function = NodeKind::Function.as_str(),
        method = NodeKind::Method.as_str(),
    ))?;

    let mapped = stmt.query_map(rusqlite::params![i64::from(include_tests)], |row| {
        let id: String = row.get(0)?;
        let is_standard_mapper_impl = standard_mapper_methods.contains(&id);
        Ok((
            id,
            DuplicateCandidate {
                name: row.get(1)?,
                qualname: row.get(2)?,
                kind: row.get(3)?,
                line: row.get(4)?,
                end_line: row.get(5)?,
                path: row.get(6)?,
                signature: row.get(7)?,
                inbound_callers: row.get(8)?,
                impl_trait: row.get(9)?,
                restriction: effective_restriction(
                    row.get::<_, Option<bool>>(10)?.unwrap_or(false),
                    row.get::<_, Option<String>>(11)?.as_deref(),
                ),
                is_standard_mapper_impl,
            },
        ))
    })?;
    for entry in mapped {
        let (id, cand) = entry?;
        if live_paths.contains(cand.path.as_str())
            || suppressed_paths.contains(cand.path.as_str())
            || skip_candidate(&cand.path, cand.line)
        {
            continue;
        }
        let probe_hit = path_matches_probe(&cand.path, req.scope, req.probe_paths);
        needed_paths.insert(cand.path.clone());
        pool.node_ids.push(id);
        pool.is_probe.push(probe_hit);
        pool.raw_candidates.push(cand);
    }
    drop(stmt);

    pool.fp_by_node = load_statement_fingerprints_for_paths(conn, &needed_paths)?;
    Ok(())
}

fn collect_live_duplicate_candidates(
    live_files: &[LiveDuplicateFile<'_>],
    req: &DuplicateScanRequest<'_>,
    include_tests: bool,
    skip_candidate: &impl Fn(&str, usize) -> bool,
    pool: &mut DuplicateCandidatePool,
) {
    for live in live_files {
        let method_impl_trait = super::baseline::method_impl_traits(live.typed);
        let live_fp: HashMap<&str, &[StatementFingerprint]> = live
            .typed
            .facts
            .statement_fingerprints
            .iter()
            .map(|entry| (entry.node_id.as_str(), entry.statements.as_slice()))
            .collect();
        for node in &live.typed.facts.nodes {
            if !matches!(node.kind, NodeKind::Function | NodeKind::Method)
                || (!include_tests && (node.is_test || node.generated))
                || skip_candidate(live.path, node.line)
            {
                continue;
            }
            let resolved_trait = node
                .detail_str(NodeDetailKey::IMPL_TRAIT)
                .map(str::to_owned)
                .or_else(|| {
                    method_impl_trait
                        .get(node.id.as_str())
                        .copied()
                        .map(str::to_owned)
                });
            let stmts = live_fp
                .get(node.id.as_str())
                .map(|s| s.to_vec())
                .unwrap_or_default();
            let probe_hit = path_matches_probe(live.path, req.scope, req.probe_paths)
                && !live.unchanged_callables.is_some_and(|base| {
                    super::baseline::callable_matches_baseline(
                        base,
                        &node.qualname,
                        node.kind.as_str(),
                        resolved_trait.as_deref(),
                        &stmts,
                    )
                });
            pool.fp_by_node
                .insert((live.path.to_owned(), node.id.clone()), stmts);
            pool.node_ids.push(node.id.clone());
            pool.is_probe.push(probe_hit);
            pool.raw_candidates.push(DuplicateCandidate {
                name: node.name.clone(),
                qualname: node.qualname.clone(),
                kind: node.kind.as_str().to_owned(),
                line: node.line,
                end_line: node.end_line,
                path: live.path.to_owned(),
                signature: node
                    .detail_str(NodeDetailKey::SIGNATURE)
                    .unwrap_or_default()
                    .to_owned(),
                inbound_callers: 0,
                impl_trait: resolved_trait,
                restriction: effective_restriction(
                    node.detail_bool(NodeDetailKey::IS_PUBLIC).unwrap_or(false),
                    node.detail_str(NodeDetailKey::RESTRICTED_VISIBILITY),
                ),
                is_standard_mapper_impl: false,
            });
        }
    }
}

/// Test line spans (DB plus live overlay) used to include or exclude test code; empty when tests are fully in scope.
fn scan_test_spans(
    conn: Option<&Connection>,
    needed: bool,
    live_files: &[LiveDuplicateFile<'_>],
) -> Result<TestLineSpans> {
    let mut spans = match conn {
        Some(c) if needed => load_test_line_spans(c)?,
        _ => TestLineSpans::new(),
    };
    if needed {
        for live in live_files {
            spans.insert(
                live.path.to_owned(),
                node_test_spans(&live.typed.facts.nodes),
            );
        }
    }
    Ok(spans)
}

pub(crate) fn collect_symbol_duplicates_with_live(
    conn: Option<&Connection>,
    req: &DuplicateScanRequest<'_>,
    live_files: &[LiveDuplicateFile<'_>],
    suppressed_paths: &HashSet<&str>,
) -> Result<SymbolDuplicateReport> {
    let min_stmts = req.thresholds.min_lines.max(1);
    let live_paths: HashSet<&str> = live_files.iter().map(|f| f.path).collect();
    let roles = conn.map(FileRoles::load).transpose()?.unwrap_or_default();
    let include_tests = req.tests_only
        || roles.scope_is_test(req.scope)
        || req.probe_paths.is_some_and(|paths| {
            !paths.is_empty() && paths.iter().all(|p| roles.role(p).is_test())
        });
    let test_spans = scan_test_spans(conn, req.tests_only || !include_tests, live_files)?;
    let skip_candidate = |path: &str, line: usize| {
        let role = roles.role(path);
        let spans = test_spans.get(path).map_or(&[][..], Vec::as_slice);
        let is_test = is_test_line(spans, role.is_test(), line);
        role.is_archive()
            || if req.tests_only {
                !is_test
            } else {
                !include_tests && is_test
            }
    };

    let mut pool = DuplicateCandidatePool::default();
    if let Some(conn) = conn {
        load_db_duplicate_candidates(
            conn,
            req,
            include_tests,
            &live_paths,
            suppressed_paths,
            &skip_candidate,
            &mut pool,
        )?;
    }
    collect_live_duplicate_candidates(live_files, req, include_tests, &skip_candidate, &mut pool);
    let DuplicateCandidatePool {
        node_ids,
        raw_candidates,
        is_probe,
        mut fp_by_node,
    } = pool;

    let prepared: Vec<PreparedDupCandidate> = raw_candidates
        .iter()
        .zip(node_ids)
        .map(|(raw, node_id)| {
            let statements = fp_by_node
                .remove(&(raw.path.clone(), node_id))
                .unwrap_or_default();
            let body_hash =
                (statements.len() >= min_stmts).then(|| hash_statement_slice(&statements));
            PreparedDupCandidate {
                body_hash,
                statements,
            }
        })
        .collect();

    let mut exact_groups: BTreeMap<[u8; 32], Vec<usize>> = BTreeMap::new();
    for (idx, c) in prepared.iter().enumerate() {
        if let Some(hash) = c.body_hash {
            exact_groups.entry(hash).or_default().push(idx);
        }
    }

    let mut result_groups = Vec::new();
    let mut counted_duplicate_locations: HashSet<(String, usize)> = HashSet::new();
    let mut whole_symbol_duplicate_members: HashSet<usize> = HashSet::new();

    for (_, indices) in exact_groups {
        if indices.len() >= 2 && indices.iter().any(|&i| is_probe[i]) {
            push_symbol_group(
                &raw_candidates,
                &indices,
                MatchType::Exact,
                &mut counted_duplicate_locations,
                &mut whole_symbol_duplicate_members,
                &mut result_groups,
            );
        }
    }

    let mut reuse_hints = cluster_similar_candidates(
        &raw_candidates,
        &prepared,
        &is_probe,
        req,
        &mut counted_duplicate_locations,
        &mut whole_symbol_duplicate_members,
        &mut result_groups,
    );

    coalesce_block_window_matches(
        &raw_candidates,
        &prepared,
        &whole_symbol_duplicate_members,
        min_stmts,
        &mut counted_duplicate_locations,
        &mut result_groups,
    );
    result_groups.retain(|g| g.locations.iter().any(|l| is_probe[l.candidate_idx]));

    drop_mirrored_hints(&mut reuse_hints);
    reuse_hints.sort_by(|a, b| {
        b.inbound_callers
            .cmp(&a.inbound_callers)
            .then_with(|| b.similarity.total_cmp(&a.similarity))
            .then_with(|| a.owner_path.cmp(&b.owner_path))
    });
    reuse_hints.truncate(5);

    result_groups.sort_by(|a, b| {
        b.duplicated_lines
            .cmp(&a.duplicated_lines)
            .then_with(|| b.locations.len().cmp(&a.locations.len()))
            .then_with(|| {
                raw_candidates[a.rep_idx]
                    .name
                    .cmp(&raw_candidates[b.rep_idx].name)
            })
            .then_with(|| a.match_type.cmp(&b.match_type))
            .then_with(|| {
                let path_a = a
                    .locations
                    .first()
                    .map_or("", |l| raw_candidates[l.candidate_idx].path.as_str());
                let path_b = b
                    .locations
                    .first()
                    .map_or("", |l| raw_candidates[l.candidate_idx].path.as_str());
                path_a.cmp(path_b)
            })
            .then_with(|| {
                let line_a = a.locations.first().map_or(0, |l| l.line);
                let line_b = b.locations.first().map_or(0, |l| l.line);
                line_a.cmp(&line_b)
            })
    });

    let total_duplicated_lines: usize = result_groups.iter().map(|g| g.duplicated_lines).sum();
    let candidate_statements = prepared.into_iter().map(|p| p.statements).collect();
    Ok(SymbolDuplicateReport {
        candidates: raw_candidates,
        candidate_statements,
        groups: result_groups,
        reuse_hints,
        total_duplicated_lines,
        stale_files: BTreeSet::new(),
    })
}
