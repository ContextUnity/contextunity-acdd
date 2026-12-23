use super::types::{DanglingCall, DeadTailsGraph};
use crate::db::reader::sql::UNRESOLVED_DEPENDENCIES_SQL;
use crate::models::tags::CoverageStatus;
use anyhow::Result;
use rusqlite::Connection;
use std::collections::{BTreeSet, HashMap, HashSet, VecDeque};

fn build_siblings_by_qualname(graph: &DeadTailsGraph) -> HashMap<(&str, &str), Vec<i64>> {
    let mut siblings_by_qualname: HashMap<(&str, &str), Vec<i64>> = HashMap::new();
    for &nh in &graph.candidates {
        if let Some(node) = graph.nodes.get(&nh).filter(|n| !n.qualname.is_empty()) {
            siblings_by_qualname
                .entry((node.path.as_str(), node.qualname.as_str()))
                .or_default()
                .push(nh);
        }
    }
    siblings_by_qualname
}

fn enqueue_qualname_siblings(
    graph: &DeadTailsGraph,
    siblings_by_qualname: &HashMap<(&str, &str), Vec<i64>>,
    (node_hash, parent_hash, next_dist, zero_cost): (i64, i64, usize, bool),
    dist: &mut HashMap<i64, usize>,
    parents: &mut HashMap<i64, i64>,
    queue: &mut VecDeque<(usize, i64)>,
) {
    let Some(node) = graph.nodes.get(&node_hash) else {
        return;
    };
    let Some(siblings) = siblings_by_qualname.get(&(node.path.as_str(), node.qualname.as_str()))
    else {
        return;
    };
    for &sib in siblings {
        if dist.get(&sib).is_none_or(|&d| next_dist < d) {
            dist.insert(sib, next_dist);
            if sib != parent_hash {
                parents.insert(sib, parent_hash);
            }
            if zero_cost {
                queue.push_front((next_dist, sib));
            } else {
                queue.push_back((next_dist, sib));
            }
        }
    }
}

pub(super) fn compute_prod_live(
    graph: &DeadTailsGraph,
    roots: &HashSet<i64>,
) -> (HashSet<i64>, HashMap<i64, i64>) {
    let siblings_by_qualname = build_siblings_by_qualname(graph);
    let mut dist: HashMap<i64, usize> = roots.iter().map(|&r| (r, 0)).collect();
    let mut parents: HashMap<i64, i64> = HashMap::new();
    let mut queue: VecDeque<(usize, i64)> = roots.iter().map(|&r| (0, r)).collect();

    while let Some((du, u)) = queue.pop_front() {
        if dist.get(&u).is_some_and(|&best| du > best) {
            continue;
        }
        enqueue_qualname_siblings(
            graph,
            &siblings_by_qualname,
            (u, u, du, true),
            &mut dist,
            &mut parents,
            &mut queue,
        );
        for &v in graph.fwd.get(&u).into_iter().flatten() {
            let next_dist = du + 1;
            if graph.candidates.contains(&v) {
                if dist.get(&v).is_none_or(|&d| next_dist < d) {
                    dist.insert(v, next_dist);
                    parents.insert(v, u);
                    queue.push_back((next_dist, v));
                }
            } else {
                enqueue_qualname_siblings(
                    graph,
                    &siblings_by_qualname,
                    (v, u, next_dist, false),
                    &mut dist,
                    &mut parents,
                    &mut queue,
                );
            }
        }
    }

    (dist.into_keys().collect(), parents)
}

fn record_test_reachable(
    graph: &DeadTailsGraph,
    filter: Option<&HashSet<i64>>,
    seed: i64,
    targets: &[i64],
    global_seen: &mut HashSet<i64>,
    callers_of: &mut HashMap<i64, Vec<i64>>,
) {
    let allowed = |nh: &i64| filter.is_none_or(|d| d.contains(nh));
    let mut local_seen = HashSet::new();
    let seen = if filter.is_some() {
        &mut local_seen
    } else {
        global_seen
    };
    let mut queue = VecDeque::new();
    for &target in targets {
        if allowed(&target) && seen.insert(target) {
            queue.push_back(target);
        }
    }
    while let Some(u) = queue.pop_front() {
        callers_of.entry(u).or_default().push(seed);
        for &v in graph.fwd.get(&u).into_iter().flatten() {
            if allowed(&v) && seen.insert(v) {
                queue.push_back(v);
            }
        }
    }
}

pub(super) fn collect_test_reachability(
    graph: &DeadTailsGraph,
    filter: Option<&HashSet<i64>>,
) -> HashMap<i64, Vec<i64>> {
    let mut callers_of: HashMap<i64, Vec<i64>> = HashMap::new();
    let mut global_seen: HashSet<i64> = HashSet::new();
    for (&seed, node) in &graph.nodes {
        if !node.is_test_ctx {
            continue;
        }
        let Some(targets) = graph.fwd.get(&seed) else {
            continue;
        };
        record_test_reachable(
            graph,
            filter,
            seed,
            targets,
            &mut global_seen,
            &mut callers_of,
        );
    }
    callers_of
}

fn is_dangling_internal_symbol(
    symbol: &str,
    node_names: &HashSet<String>,
    module_names: &HashSet<String>,
) -> bool {
    let Some((syntax, relative)) = crate::languages::types::token_relative_any(symbol) else {
        return false;
    };
    let rest = relative.rest;
    if rest.is_empty()
        || symbol.contains('(')
        || symbol.contains('.')
        || symbol.contains('\n')
        || symbol.contains('\r')
        || symbol.contains(' ')
    {
        return false;
    }
    let segs: Vec<&str> = syntax.segments(rest).collect();
    let (Some(&first), Some(&last)) = (segs.first(), segs.last()) else {
        return false;
    };
    let is_lower_ident = |s: &str| {
        !s.is_empty()
            && s.as_bytes()[0].is_ascii_lowercase()
            && s.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_')
    };
    if !is_lower_ident(first) || !is_lower_ident(last) {
        return false;
    }
    if segs
        .iter()
        .any(|s| s.as_bytes().first().is_some_and(u8::is_ascii_uppercase))
    {
        return false;
    }
    !node_names.contains(last) && !module_names.contains(last)
}

pub(super) fn collect_dangling_calls(
    conn: &Connection,
    scope: &str,
    lower: &str,
    upper: &str,
    graph: &DeadTailsGraph,
) -> Result<Vec<DanglingCall>> {
    let rooted = crate::languages::types::token_relative_globs()
        .iter()
        .map(|glob| format!("d.symbol GLOB '{glob}'"))
        .collect::<Vec<_>>()
        .join(" OR ");
    if rooted.is_empty() {
        return Ok(Vec::new());
    }
    let mut stmt = conn.prepare(&format!(
        "SELECT p.path, d.symbol, d.kind, d.resolution
         FROM {UNRESOLVED_DEPENDENCIES_SQL} d
         JOIN path_dictionary p ON p.path_id = d.owner_id
         WHERE d.resolution = '{unresolved}'
           AND (?1 = '' OR p.path = ?1 OR (p.path >= ?2 AND p.path < ?3))
           AND ({rooted})
           AND d.symbol NOT GLOB '*(*'
           AND d.symbol NOT GLOB '*.*'",
        unresolved = CoverageStatus::Unresolved.as_str(),
    ))?;
    let mut seen = BTreeSet::new();
    let mut rows = stmt.query(rusqlite::params![scope, lower, upper])?;
    while let Some(row) = rows.next()? {
        let path: String = row.get(0)?;
        let symbol: String = row.get(1)?;
        let kind: String = row.get(2)?;
        let resolution: String = row.get(3)?;
        if is_dangling_internal_symbol(&symbol, &graph.node_names, &graph.module_names) {
            seen.insert((path, symbol, kind, resolution));
        }
    }
    Ok(seen
        .into_iter()
        .map(|(path, symbol, kind, resolution)| DanglingCall {
            path,
            symbol,
            kind,
            resolution,
        })
        .collect())
}

#[cfg(test)]
mod tests {
    use super::super::types::{DeadTailsNode, DeadTailsReport};
    use super::*;

    fn mk(hash: i64, path: &str, q: &str, is_test_ctx: bool) -> DeadTailsNode {
        DeadTailsNode {
            hash,
            id: format!("n{hash}"),
            kind: "function".into(),
            name: q.into(),
            qualname: q.into(),
            path: path.into(),
            line: 1,
            end_line: 1,
            is_test_ctx,
            generated: false,
            language: "rust".into(),
            flags: Default::default(),
            bases_raw: None,
            exports_raw: Vec::new(),
        }
    }

    #[test]
    fn witness_path_handles_non_candidate_siblings_cycles_and_test_plus_entry() {
        let nodes = [
            (1, mk(1, "src/main.rs", "main", false)),
            (2, mk(2, "src/lib.rs", "alias", false)),
            (3, mk(3, "src/lib.rs", "alias", false)),
            (4, mk(4, "src/lib.rs", "cyc_a", false)),
            (5, mk(5, "src/lib.rs", "cyc_b", false)),
            (6, mk(6, "src/test.rs", "t_fn", true)),
            (7, mk(7, "src/lib.rs", "a", false)),
            (8, mk(8, "src/lib.rs", "sib", false)),
            (9, mk(9, "src/lib.rs", "sib", false)),
        ]
        .into_iter()
        .collect();
        let fwd = HashMap::from([
            (1, vec![2, 4, 7, 8]),
            (4, vec![5]),
            (5, vec![4]),
            (6, vec![3]),
            (7, vec![9]),
        ]);
        let graph = DeadTailsGraph {
            nodes,
            fwd,
            candidates: HashSet::from([1, 3, 4, 5, 7, 8, 9]),
            roots: HashSet::from([1]),
            entry_roots: HashSet::from([1]),
            node_names: HashSet::new(),
            module_names: HashSet::new(),
            enclosing: HashMap::new(),
        };
        let (entry_live, entry_parents) = compute_prod_live(&graph, &graph.entry_roots);
        let report = DeadTailsReport {
            nodes: graph.nodes,
            fwd: graph.fwd,
            entry_live,
            entry_parents,
            dead: HashSet::new(),
            test_callers: HashMap::new(),
            phantom_nodes: Vec::new(),
            dead_tail_nodes: Vec::new(),
            dangling: Vec::new(),
        };
        assert_eq!(
            (
                report.witness_path(3),
                report.witness_path(5),
                report.witness_path(6),
                report.witness_path(9)
            ),
            (
                Some(vec![1, 3]),
                Some(vec![1, 4, 5]),
                None,
                Some(vec![1, 8, 9])
            )
        );
    }
}
