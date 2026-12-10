//! Deterministic intra-file domain cohesion analyzer over stored `code-map.sqlite` graph facts.
//!
//! Ownership edges (`contains`, `implements`, same-qualname impl blocks) contract into nominal
//! units, facade hubs are discounted, and each file is classified from its remaining clusters.

use super::common::{
    is_symbol_kind, load_nodes, page_slice, resolve_indexed_scope, NodeSummary, NODE_COLS,
};
use crate::db::{
    paging::{self, QueryBudget},
    reader::selectors::path_bounds,
};
use crate::models::tags::EdgeKind;
use acdd_core::{
    lint::{ComplexityLimits, DEFAULT_COGNITIVE_COMPLEXITY_LIMIT},
    response::QueryOptions,
};
use anyhow::Result;
use petgraph::unionfind::UnionFind;
use rusqlite::Connection;
use serde::Serialize;
use serde_json::{json, Value};
use std::{
    cmp::Reverse,
    collections::{BTreeMap, BTreeSet, HashMap},
};

const MAX_TOP_CALLABLES: usize = 5;
const MAX_PLAN_SYMBOLS: usize = 6;
/// A cluster is a domain only when it owns at least this share of the file's unit lines.
const MIN_CLUSTER_SHARE_PERCENT: usize = 15;

/// Closed file-domain outcome; `Cohesive` is the residual when neither split condition holds.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum FileDomainClassification {
    MultiDomain,
    OversizedCallables,
    Cohesive,
}

impl FileDomainClassification {
    pub(crate) const fn as_str(self) -> &'static str {
        match self {
            Self::MultiDomain => "multi_domain",
            Self::OversizedCallables => "oversized_callables",
            Self::Cohesive => "cohesive",
        }
    }
}

/// Non-trivial symbol cluster; `symbols` lists unit labels, largest first.
#[derive(Debug, Serialize)]
struct DomainCluster {
    lines: usize,
    symbols: Vec<String>,
}

#[derive(Debug, Serialize)]
struct ComplexCallable {
    name: String,
    cognitive_complexity: usize,
}

/// Per-file classification with the clusters, hubs, and callables backing it.
#[derive(Debug, Serialize)]
pub(crate) struct FileDomainReport {
    path: String,
    pub(crate) classification: FileDomainClassification,
    prod_lines: usize,
    clusters: Vec<DomainCluster>,
    hubs: Vec<String>,
    top_callables: Vec<ComplexCallable>,
    pub(crate) split_plan: Vec<String>,
}

type UnitEdges = BTreeSet<(usize, usize)>;

/// Connected components over `ids` ignoring `removed`; returns `(label per symbol, size per label)`.
fn partition(
    n: usize,
    ids: &[usize],
    deps: &UnitEdges,
    removed: &BTreeSet<usize>,
) -> (Vec<usize>, HashMap<usize, usize>) {
    let mut uf = UnionFind::new(n);
    for &(a, b) in deps
        .iter()
        .filter(|(a, b)| !removed.contains(a) && !removed.contains(b))
    {
        uf.union(a, b);
    }
    let labels = uf.into_labeling();
    let mut sizes = HashMap::new();
    for &u in ids.iter().filter(|u| !removed.contains(u)) {
        *sizes.entry(labels[u]).or_insert(0) += 1;
    }
    (labels, sizes)
}

/// Facade hubs: fan-out dominant units whose removal separates >= 2 non-trivial clusters.
fn find_hubs(n: usize, ids: &[usize], deps: &UnitEdges) -> BTreeSet<usize> {
    let (mut out, mut inn) = (HashMap::new(), HashMap::new());
    for &(a, b) in deps {
        *out.entry(a).or_insert(0) += 1;
        *inn.entry(b).or_insert(0) += 1;
    }
    let degree = |m: &HashMap<usize, usize>, u: usize| m.get(&u).copied().unwrap_or(0);
    let mut candidates: Vec<usize> = ids
        .iter()
        .copied()
        .filter(|&u| degree(&out, u) >= 2 && degree(&out, u) > degree(&inn, u))
        .collect();
    candidates.sort_by_key(|&u| (Reverse(degree(&out, u)), u));
    let mut hubs = BTreeSet::new();
    for h in candidates {
        hubs.insert(h);
        let (labels, sizes) = partition(n, ids, deps, &hubs);
        let separated: BTreeSet<usize> = deps
            .iter()
            .filter_map(|&(a, b)| (a == h).then_some(b).or((b == h).then_some(a)))
            .map(|v| labels[v])
            .filter(|l| sizes.get(l).is_some_and(|&s| s >= 2))
            .collect();
        if separated.len() < 2 {
            hubs.remove(&h);
        }
    }
    hubs
}

/// Lines covered by the union of the symbols' ranges (a type and a distant impl skip what lies between).
fn covered_lines<'a>(symbols: impl Iterator<Item = &'a NodeSummary>) -> usize {
    let mut ranges: Vec<(i64, i64)> = symbols.map(|n| (n.line, n.end_line)).collect();
    ranges.sort_unstable();
    let mut reached = i64::MIN;
    let covered = ranges.into_iter().map(|(start, end)| {
        let fresh = end - start.max(reached.saturating_add(1)) + 1;
        reached = reached.max(end);
        fresh.max(0)
    });
    usize::try_from(covered.sum::<i64>()).unwrap_or(0)
}

fn analyze_file(
    path: &str,
    nodes: &[NodeSummary],
    edges: &[(i64, i64, String)],
    complexity_limit: usize,
) -> FileDomainReport {
    let syms: Vec<&NodeSummary> = nodes.iter().filter(|n| is_symbol_kind(&n.kind)).collect();
    let index: HashMap<i64, usize> = syms.iter().enumerate().map(|(i, n)| (n.hash, i)).collect();
    let mut uf = UnionFind::new(syms.len());
    let mut first_by_name: HashMap<&str, usize> = HashMap::new();
    for (i, n) in syms.iter().enumerate() {
        uf.union(*first_by_name.entry(&n.qualname).or_insert(i), i);
    }
    let owned = [EdgeKind::Contains, EdgeKind::Implements].map(|k| k.as_str());
    let dep = [EdgeKind::Calls, EdgeKind::References, EdgeKind::Mutates].map(|k| k.as_str());
    let mut raw_deps = Vec::new();
    for (src, dst, kind) in edges {
        let (Some(&s), Some(&d)) = (index.get(src), index.get(dst)) else {
            continue;
        };
        if owned.contains(&kind.as_str()) {
            uf.union(s, d);
        } else if dep.contains(&kind.as_str()) {
            raw_deps.push((s, d));
        }
    }
    let unit = uf.into_labeling();
    let deps: UnitEdges = raw_deps
        .into_iter()
        .map(|(s, d)| (unit[s], unit[d]))
        .filter(|(a, b)| a != b)
        .collect();
    let mut members: BTreeMap<usize, Vec<&NodeSummary>> = BTreeMap::new();
    for (i, n) in syms.iter().enumerate() {
        members.entry(unit[i]).or_default().push(n);
    }
    let ids: Vec<usize> = members.keys().copied().collect();
    let label = |u: &usize| {
        let largest = members[u].iter().max_by_key(|n| (n.loc(), Reverse(n.line)));
        largest.map_or_else(String::new, |n| n.name.clone())
    };

    let hubs = find_hubs(syms.len(), &ids, &deps);
    let (labels, sizes) = partition(syms.len(), &ids, &deps, &hubs);
    let mut grouped: BTreeMap<usize, Vec<(usize, String)>> = BTreeMap::new();
    for u in ids
        .iter()
        .filter(|u| !hubs.contains(u) && sizes[&labels[**u]] >= 2)
    {
        grouped
            .entry(labels[*u])
            .or_default()
            .push((covered_lines(members[u].iter().copied()), label(u)));
    }
    let total_lines = covered_lines(syms.iter().copied());
    let mut clusters: Vec<DomainCluster> = grouped
        .into_values()
        .map(|mut parts| {
            parts.sort_by(|a, b| b.cmp(a));
            DomainCluster {
                lines: parts.iter().map(|p| p.0).sum(),
                symbols: parts.into_iter().map(|p| p.1).collect(),
            }
        })
        .filter(|c| c.lines * 100 >= total_lines * MIN_CLUSTER_SHARE_PERCENT)
        .collect();
    clusters.sort_by(|a, b| (Reverse(a.lines), &a.symbols).cmp(&(Reverse(b.lines), &b.symbols)));
    let mut top_callables: Vec<ComplexCallable> = syms
        .iter()
        .filter_map(|n| {
            let cc = n.cognitive_complexity.filter(|&c| c > complexity_limit)?;
            Some(ComplexCallable {
                name: n.qualname.clone(),
                cognitive_complexity: cc,
            })
        })
        .collect();
    top_callables.sort_by(|a, b| {
        (Reverse(a.cognitive_complexity), &a.name).cmp(&(Reverse(b.cognitive_complexity), &b.name))
    });
    top_callables.truncate(MAX_TOP_CALLABLES);

    let classification = if clusters.len() >= 2 {
        FileDomainClassification::MultiDomain
    } else if top_callables.is_empty() {
        FileDomainClassification::Cohesive
    } else {
        FileDomainClassification::OversizedCallables
    };
    let hubs: Vec<String> = hubs.iter().map(label).collect();
    FileDomainReport {
        path: path.to_owned(),
        classification,
        prod_lines: syms
            .iter()
            .map(|n| n.end_line)
            .max()
            .map_or(0, |l| l.max(0) as usize),
        split_plan: split_plan(classification, &clusters, &hubs, &top_callables),
        clusters,
        hubs,
        top_callables,
    }
}

fn split_plan(
    classification: FileDomainClassification,
    clusters: &[DomainCluster],
    hubs: &[String],
    callables: &[ComplexCallable],
) -> Vec<String> {
    let mut plan = Vec::new();
    if classification == FileDomainClassification::MultiDomain {
        for c in clusters {
            let shown = c.symbols.iter().take(MAX_PLAN_SYMBOLS);
            let more = if c.symbols.len() > MAX_PLAN_SYMBOLS {
                ", ..."
            } else {
                ""
            };
            plan.push(format!(
                "Extract cluster '{}' ({} symbols, {} lines: {}{more}) into its own module.",
                c.symbols[0],
                c.symbols.len(),
                c.lines,
                shown.map(String::as_str).collect::<Vec<_>>().join(", ")
            ));
        }
        if !hubs.is_empty() {
            plan.push(format!(
                "Keep facade {} in the parent module.",
                hubs.join(", ")
            ));
        }
    }
    plan.extend(callables.iter().map(|c| {
        let (name, cc) = (&c.name, c.cognitive_complexity);
        format!("Simplify '{name}' (cognitive complexity {cc}) by extracting cohesive helpers.")
    }));
    if plan.is_empty() {
        plan.push("No domain seam found; keep the file cohesive or split by size only.".to_owned());
    }
    plan
}

/// Single batched entry point: loads nodes and intra-file edges for `paths` once and classifies each.
/// Owns the effective cognitive-complexity limit so analyze and lint share one resolution.
pub(crate) fn classify_files(
    conn: &Connection,
    paths: &[impl AsRef<str> + Serialize],
    complexity: &ComplexityLimits,
    budget: &QueryBudget<'_>,
) -> Result<BTreeMap<String, FileDomainReport>> {
    let complexity_limit = complexity
        .max_cognitive_complexity
        .unwrap_or(DEFAULT_COGNITIVE_COMPLEXITY_LIMIT);
    let mut by_path: BTreeMap<String, Vec<NodeSummary>> = paths
        .iter()
        .map(|p| (p.as_ref().to_owned(), Vec::new()))
        .collect();
    let json_paths = serde_json::to_string(paths)?;
    let node_sql = format!(
        "SELECT {NODE_COLS} FROM json_each(?1) req JOIN path_dictionary p ON p.path=req.value \
         JOIN nodes n ON n.path_id=p.path_id WHERE n.is_test=0 AND n.generated=0 \
         AND n.kind NOT IN('document','invariant') ORDER BY p.path,n.line,n.id"
    );
    let mut file_of: HashMap<i64, String> = HashMap::new();
    for n in load_nodes(conn, &node_sql, &[&json_paths], None, true, budget)? {
        file_of.insert(n.hash, n.path.clone());
        by_path.entry(n.path.clone()).or_default().push(n);
    }
    let edge_sql = "SELECT e.src_hash,e.dst_hash,e.kind FROM json_each(?1) req \
         JOIN path_dictionary p ON p.path=req.value JOIN nodes s ON s.path_id=p.path_id \
         JOIN edges e ON e.src_hash=s.node_hash JOIN nodes d ON d.node_hash=e.dst_hash AND d.path_id=s.path_id \
         ORDER BY e.src_hash,e.dst_hash,e.kind";
    let mut edges_by_path: HashMap<&str, Vec<(i64, i64, String)>> = HashMap::new();
    let mut stmt = conn.prepare(edge_sql)?;
    for row in stmt.query_map([&json_paths], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))? {
        budget.check()?;
        let (src, dst, kind): (i64, i64, String) = row?;
        if let Some(path) = file_of.get(&src) {
            edges_by_path
                .entry(path)
                .or_default()
                .push((src, dst, kind));
        }
    }
    Ok(by_path
        .iter()
        .map(|(path, nodes)| {
            let edges = edges_by_path
                .get(path.as_str())
                .map_or(&[][..], Vec::as_slice);
            (
                path.clone(),
                analyze_file(path, nodes, edges, complexity_limit),
            )
        })
        .collect())
}

pub(super) fn analyze_file_domains(
    conn: &Connection,
    target: &str,
    options: &QueryOptions,
    budget: &QueryBudget<'_>,
) -> Result<Value> {
    budget.check()?;
    let generation = paging::generation(conn, options)?;
    let scope = resolve_indexed_scope(conn, target)?;
    let (prefix, end) = path_bounds(&scope);
    let mut stmt = conn.prepare(
        "SELECT DISTINCT p.path FROM nodes n JOIN path_dictionary p ON p.path_id=n.path_id \
         WHERE (?1='' OR p.path=?1 OR (p.path>=?2 AND p.path<?3)) AND n.is_test=0 AND n.generated=0 \
         AND n.kind NOT IN('document','invariant') ORDER BY p.path",
    )?;
    let paths = stmt
        .query_map(rusqlite::params![scope, prefix, end], |r| {
            r.get::<_, String>(0)
        })?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    let arch = crate::db::lint::load_validated_architecture_and_rules(conn)?.arch;
    let reports = classify_files(conn, &paths, &arch.complexity, budget)?;
    let exact_file = paths.len() == 1 && paths[0] == scope;
    let count = |c| reports.values().filter(|r| r.classification == c).count();
    let summary = json!({
        "files_analyzed": reports.len(),
        "multi_domain": count(FileDomainClassification::MultiDomain),
        "oversized_callables": count(FileDomainClassification::OversizedCallables),
        "cohesive": count(FileDomainClassification::Cohesive),
    });
    let mut listed: Vec<&FileDomainReport> = reports
        .values()
        .filter(|r| exact_file || r.classification != FileDomainClassification::Cohesive)
        .collect();
    listed.sort_by(|a, b| (Reverse(a.prod_lines), &a.path).cmp(&(Reverse(b.prod_lines), &b.path)));
    let items = page_slice(&listed, options)
        .iter()
        .map(|r| serde_json::to_value(r).map_err(anyhow::Error::from))
        .collect::<Result<Vec<_>>>()?;
    budget.check()?;
    Ok(json!({
        "mode": "file_domains", "target": scope, "summary": summary,
        "files": paging::value(items, listed.len(), options, &generation),
        "generation": generation,
    }))
}
