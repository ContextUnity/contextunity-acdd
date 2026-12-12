use super::super::super::common::CODE_SEAM_DIAGNOSTIC_EDGE_LIMIT;
use super::super::common::node_matches_symbol;
use acdd_core::format::sha256_hex;
use acdd_core::fs::checked_child;
use acdd_core::ports::{DomainCheckOutcome, DomainCheckReq};
use acdd_index::db::CodeMapReader;
use acdd_index::models::tags::{EdgeKind, NodeKind};
use acdd_index::models::{Facts, Node};
use anyhow::Result;
use std::collections::{BTreeMap, BTreeSet, VecDeque};
use std::fs;
use std::path::Path;

const MAX_SEAM_HOPS: usize = 8;
const SEAM_EDGE_KINDS: &[EdgeKind] = &[
    EdgeKind::Calls,
    EdgeKind::PossibleCalls,
    EdgeKind::Imports,
    EdgeKind::Implements,
    EdgeKind::Overrides,
    EdgeKind::Inherits,
    EdgeKind::References,
    EdgeKind::Handles,
    EdgeKind::Mutates,
    EdgeKind::Decorates,
];

fn passed_seam_hop(
    dst_path: &str,
    dst_qualname: &str,
    depth: usize,
    trace: &[String],
    salt: &str,
) -> DomainCheckOutcome {
    let mut final_trace = trace.to_vec();
    final_trace.push(format!("{dst_path}::{dst_qualname}"));
    DomainCheckOutcome::Passed {
        summary: format!(
            "code.seam reached {dst_path}::{dst_qualname} in {} hop(s): {}",
            depth + 1,
            final_trace.join(" -> ")
        ),
        diagnostics: Vec::new(),
        execution_digest_salt: Some(salt.to_owned()),
    }
}

#[derive(Clone, Eq, Ord, PartialEq, PartialOrd)]
struct BfsKey {
    path: String,
    qualname: String,
}

struct BfsItem {
    key: BfsKey,
    node_id: String,
    depth: usize,
    trace: Vec<String>,
}

fn enqueue_seam_node(
    dst_path: &str,
    dst_qualname: &str,
    next_node_id: String,
    depth: usize,
    trace: &[String],
    visited: &mut BTreeSet<BfsKey>,
    queue: &mut VecDeque<BfsItem>,
) {
    let next_key = BfsKey {
        path: dst_path.to_owned(),
        qualname: dst_qualname.to_owned(),
    };
    if visited.insert(next_key.clone()) {
        let mut next_trace = trace.to_vec();
        next_trace.push(format!("{dst_path}::{dst_qualname}"));
        queue.push_back(BfsItem {
            key: next_key,
            node_id: next_node_id,
            depth: depth + 1,
            trace: next_trace,
        });
    }
}

#[allow(clippy::too_many_arguments)]
fn expand_db_seam_edges(
    req: &DomainCheckReq,
    conn: Option<&CodeMapReader>,
    cur_key: &BfsKey,
    depth: usize,
    trace: &[String],
    live_facts: &BTreeMap<String, Facts>,
    file_hashes: &BTreeMap<String, String>,
    target_symbol: Option<&str>,
    salt: &str,
    db_matches_cache: &mut BTreeMap<String, bool>,
    discovered_edges: &mut BTreeSet<String>,
    visited: &mut BTreeSet<BfsKey>,
    queue: &mut VecDeque<BfsItem>,
) -> Result<Option<DomainCheckOutcome>> {
    let Some(conn) = conn else {
        return Ok(None);
    };
    if !path_matches_code_db(
        &req.worktree,
        conn,
        &cur_key.path,
        file_hashes,
        db_matches_cache,
    ) || !checked_child(&req.worktree, Path::new(&cur_key.path)).is_ok_and(|p| p.is_file())
    {
        return Ok(None);
    }
    for db_edge in conn.seam_edges(&cur_key.path, Some(&cur_key.qualname))? {
        if !checked_child(&req.worktree, Path::new(&db_edge.dst_path)).is_ok_and(|p| p.is_file()) {
            continue;
        }
        let next_node_id = match live_facts.get(&db_edge.dst_path) {
            Some(dst_live) => {
                let Some(n) = dst_live
                    .nodes
                    .iter()
                    .find(|n| {
                        n.qualname == db_edge.dst_qualname && n.kind.as_str() == db_edge.dst_kind
                    })
                    .or_else(|| {
                        dst_live
                            .nodes
                            .iter()
                            .find(|n| n.qualname == db_edge.dst_qualname)
                    })
                else {
                    continue;
                };
                n.id.clone()
            }
            None => db_edge.dst_id,
        };
        discovered_edges.insert(format!(
            "{}::{} -{}-> {}::{}",
            cur_key.path, cur_key.qualname, db_edge.kind, db_edge.dst_path, db_edge.dst_qualname
        ));
        let bare_module_import = db_edge.kind == EdgeKind::Imports.as_str()
            && db_edge.dst_kind == NodeKind::Module.as_str()
            && target_symbol.is_none();
        if !db_edge.dst_is_test
            && !bare_module_import
            && req
                .path_policy
                .is_scope_admitted(&db_edge.dst_path, &req.admitted_scope)
            && target_symbol.is_none_or(|sym| {
                let normalized = sym.replace("::", ".");
                db_edge.dst_name == sym
                    || db_edge.dst_qualname == normalized
                    || db_edge.dst_qualname.ends_with(&format!(".{normalized}"))
            })
        {
            return Ok(Some(passed_seam_hop(
                &db_edge.dst_path,
                &db_edge.dst_qualname,
                depth,
                trace,
                salt,
            )));
        }
        enqueue_seam_node(
            &db_edge.dst_path,
            &db_edge.dst_qualname,
            next_node_id,
            depth,
            trace,
            visited,
            queue,
        );
    }
    Ok(None)
}

#[allow(clippy::too_many_arguments)]
pub(super) fn bfs_seam_reachability(
    req: &DomainCheckReq,
    conn: Option<&CodeMapReader>,
    live_graph: &acdd_index::models::Graph,
    live_nodes_by_id: &BTreeMap<String, &Node>,
    live_facts: &BTreeMap<String, Facts>,
    file_hashes: &BTreeMap<String, String>,
    test_starts: &[Node],
    target_symbol: Option<&str>,
    salt: &str,
    index_gen: &str,
) -> Result<DomainCheckOutcome> {
    let mut queue: VecDeque<BfsItem> = VecDeque::new();
    let mut visited: BTreeSet<BfsKey> = BTreeSet::new();
    let mut discovered_edges: BTreeSet<String> = BTreeSet::new();
    let mut db_matches_cache: BTreeMap<String, bool> = BTreeMap::new();

    for start in test_starts {
        let key = BfsKey {
            path: start.path.clone(),
            qualname: start.qualname.clone(),
        };
        if visited.insert(key.clone()) {
            let label = format!("{}::{}", start.path, start.qualname);
            queue.push_back(BfsItem {
                key,
                node_id: start.id.clone(),
                depth: 0,
                trace: vec![label],
            });
        }
    }

    while let Some(BfsItem {
        key: cur_key,
        node_id: cur_id,
        depth,
        trace,
    }) = queue.pop_front()
    {
        if depth >= MAX_SEAM_HOPS {
            continue;
        }
        for edge in live_graph
            .edges
            .iter()
            .filter(|e| e.src == cur_id && SEAM_EDGE_KINDS.iter().any(|k| k.as_str() == e.kind))
        {
            let Some(dst) = live_nodes_by_id.get(&edge.dst) else {
                continue;
            };
            discovered_edges.insert(format!(
                "{}::{} -{}-> {}::{}",
                cur_key.path, cur_key.qualname, edge.kind, dst.path, dst.qualname
            ));
            let bare_module_import = edge.kind == EdgeKind::Imports.as_str()
                && dst.kind == NodeKind::Module
                && target_symbol.is_none();
            if !dst.is_test
                && !bare_module_import
                && req
                    .path_policy
                    .is_scope_admitted(&dst.path, &req.admitted_scope)
                && target_symbol.is_none_or(|sym| node_matches_symbol(dst, sym))
            {
                return Ok(passed_seam_hop(
                    &dst.path,
                    &dst.qualname,
                    depth,
                    &trace,
                    salt,
                ));
            }
            enqueue_seam_node(
                &dst.path,
                &dst.qualname,
                dst.id.clone(),
                depth,
                &trace,
                &mut visited,
                &mut queue,
            );
        }
        if let Some(outcome) = expand_db_seam_edges(
            req,
            conn,
            &cur_key,
            depth,
            &trace,
            live_facts,
            file_hashes,
            target_symbol,
            salt,
            &mut db_matches_cache,
            &mut discovered_edges,
            &mut visited,
            &mut queue,
        )? {
            return Ok(outcome);
        }
    }

    let mut diagnostics = vec![
        format!("admitted_scope: {:?}", req.admitted_scope),
        format!("test_target: {:?}", req.test_target),
        format!("max_hops: {MAX_SEAM_HOPS}"),
        format!("index_generation: {index_gen}"),
    ];
    if !discovered_edges.is_empty() {
        diagnostics.push(format!(
            "discovered_edges: {}",
            discovered_edges
                .into_iter()
                .take(CODE_SEAM_DIAGNOSTIC_EDGE_LIMIT)
                .collect::<Vec<_>>()
                .join("; ")
        ));
    }

    Ok(DomainCheckOutcome::Failed {
        summary: format!(
            "code.seam found no call/import path (<= {MAX_SEAM_HOPS} hops) from test target to admitted_scope"
        ),
        diagnostics,
    })
}

fn path_matches_code_db(
    worktree: &Path,
    conn: &CodeMapReader,
    rel_path: &str,
    file_hashes: &BTreeMap<String, String>,
    cache: &mut BTreeMap<String, bool>,
) -> bool {
    *cache.entry(rel_path.to_owned()).or_insert_with(|| {
        conn.file_digest(rel_path).is_some_and(|expected| {
            file_hashes.get(rel_path).is_some_and(|h| h == &expected)
                || (!file_hashes.contains_key(rel_path)
                    && checked_child(worktree, Path::new(rel_path))
                        .ok()
                        .and_then(|abs| fs::read_to_string(&abs).ok())
                        .is_some_and(|src| sha256_hex(src.as_bytes()) == expected))
        })
    })
}
