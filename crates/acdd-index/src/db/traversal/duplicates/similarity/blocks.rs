//! Statement-window (block) clones: window bucketing, adjacent-window merging and cross-bucket subsumption.

use super::super::types::{
    dedup_sort_and_count_locations, hash_statement_slice, PreparedDupCandidate,
};
use super::super::types::{DuplicateCandidate, DuplicateGroup, DuplicateLocation, MatchType};
use std::collections::{BTreeMap, HashSet};

/// Share of a location's lines that another match must cover for it to count as the same clone.
const SUBSUMED_PERCENT: usize = 80;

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

pub(super) fn coalesce_block_window_matches(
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
    let location = |span: StmtSpan| {
        let stmts = &prepared[span.candidate_idx].statements;
        DuplicateLocation {
            candidate_idx: span.candidate_idx,
            line: stmts[span.stmt_start].line,
            end_line: stmts[span.stmt_end - 1].end_line,
        }
    };
    let matches: Vec<Vec<DuplicateLocation>> = buckets
        .into_values()
        .flat_map(|group_list| merge_adjacent_window_groups(group_list, window_size))
        .map(|spans| spans.into_iter().map(location).collect())
        .collect();
    for raw_locs in drop_subsumed_matches(raw_candidates, matches) {
        let Some((locations, dup_line_locations)) =
            dedup_sort_and_count_locations(raw_candidates, raw_locs, counted_duplicate_locations)
        else {
            continue;
        };
        let line_count = span_lines(&locations[0]);
        result_groups.push(DuplicateGroup {
            rep_idx: locations[0].candidate_idx,
            line_count,
            match_type: MatchType::Block,
            locations,
            duplicated_lines: line_count * dup_line_locations,
        });
    }
}

fn span_lines(location: &DuplicateLocation) -> usize {
    location
        .end_line
        .saturating_sub(location.line)
        .saturating_add(1)
}

/// Drops a match whose every location lies at least [`SUBSUMED_PERCENT`] inside a location of the same file of a
/// larger kept match, whichever length bucket either came from.
fn drop_subsumed_matches(
    candidates: &[DuplicateCandidate],
    mut matches: Vec<Vec<DuplicateLocation>>,
) -> Vec<Vec<DuplicateLocation>> {
    let path = |l: &DuplicateLocation| candidates[l.candidate_idx].path.as_str();
    let covers = |outer: &DuplicateLocation, inner: &DuplicateLocation| {
        let overlap =
            (outer.end_line.min(inner.end_line) + 1).saturating_sub(outer.line.max(inner.line));
        path(outer) == path(inner) && overlap * 100 >= span_lines(inner) * SUBSUMED_PERCENT
    };
    // Largest first, so a covering match is kept before any window it subsumes.
    matches.sort_by_cached_key(|m| {
        let total: usize = m.iter().map(span_lines).sum();
        let first = m.first().map(|l| (path(l).to_owned(), l.line));
        (std::cmp::Reverse(total), first)
    });
    let mut kept: Vec<Vec<DuplicateLocation>> = Vec::new();
    for next in matches {
        let subsumed = kept.iter().any(|outer| {
            next.iter()
                .all(|inner| outer.iter().any(|o| covers(o, inner)))
        });
        if !subsumed {
            kept.push(next);
        }
    }
    kept
}
