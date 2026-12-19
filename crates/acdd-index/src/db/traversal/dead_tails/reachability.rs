use super::types::{DanglingCall, DeadTailsGraph};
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
    node_hash: i64,
    live: &mut HashSet<i64>,
    queue: &mut VecDeque<i64>,
) {
    let Some(node) = graph.nodes.get(&node_hash) else {
        return;
    };
    let Some(siblings) = siblings_by_qualname.get(&(node.path.as_str(), node.qualname.as_str()))
    else {
        return;
    };
    for &sib in siblings {
        if live.insert(sib) {
            queue.push_back(sib);
        }
    }
}

pub(super) fn compute_prod_live(graph: &DeadTailsGraph) -> HashSet<i64> {
    let siblings_by_qualname = build_siblings_by_qualname(graph);
    let mut live: HashSet<i64> = graph.roots.iter().copied().collect();
    let mut queue: VecDeque<i64> = graph.roots.iter().copied().collect();

    while let Some(u) = queue.pop_front() {
        enqueue_qualname_siblings(graph, &siblings_by_qualname, u, &mut live, &mut queue);
        for &v in graph.fwd.get(&u).into_iter().flatten() {
            if graph.candidates.contains(&v) {
                if live.insert(v) {
                    queue.push_back(v);
                }
            } else {
                enqueue_qualname_siblings(graph, &siblings_by_qualname, v, &mut live, &mut queue);
            }
        }
    }

    live
}

fn record_test_reachable_dead(
    graph: &DeadTailsGraph,
    dead: &HashSet<i64>,
    seed: i64,
    targets: &[i64],
    callers_of: &mut HashMap<i64, Vec<i64>>,
) {
    let mut seen: HashSet<i64> = HashSet::new();
    let mut queue = VecDeque::new();
    for &target in targets {
        if dead.contains(&target) && seen.insert(target) {
            queue.push_back(target);
        }
    }
    while let Some(u) = queue.pop_front() {
        callers_of.entry(u).or_default().push(seed);
        for &v in graph.fwd.get(&u).into_iter().flatten() {
            if dead.contains(&v) && seen.insert(v) {
                queue.push_back(v);
            }
        }
    }
}

pub(super) fn collect_test_reachability(
    graph: &DeadTailsGraph,
    dead: &HashSet<i64>,
) -> HashMap<i64, Vec<i64>> {
    let mut callers_of: HashMap<i64, Vec<i64>> = HashMap::new();
    for (&seed, node) in &graph.nodes {
        if !node.is_test_ctx {
            continue;
        }
        let Some(targets) = graph.fwd.get(&seed) else {
            continue;
        };
        record_test_reachable_dead(graph, dead, seed, targets, &mut callers_of);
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
         FROM dependencies d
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
