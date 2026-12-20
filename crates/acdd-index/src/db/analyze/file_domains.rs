//! Deterministic intra-file domain cohesion analyzer over stored `code-map.sqlite` graph facts.
//!
//! Ownership edges (`contains`, `implements`, same-qualname impl blocks) contract into nominal
//! units, facade hubs are discounted, and each file is classified from its remaining clusters.

use super::common::{is_symbol_kind, page_slice, resolve_indexed_scope, NodeSummary, NODE_COLS};
use crate::db::{
    paging::{self, QueryBudget},
    reader::selectors::path_bounds,
};
use crate::lint_config::LintConfig;
use crate::models::tags::EdgeKind;
use acdd_core::response::QueryOptions;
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

/// Contracted ownership units of one file with the dependency edges between them.
struct Units<'a> {
    n: usize,
    members: BTreeMap<usize, Vec<&'a NodeSummary>>,
    deps: UnitEdges,
    total_lines: usize,
}

impl Units<'_> {
    /// A component is a domain when it owns at least `MIN_CLUSTER_SHARE_PERCENT` of the file's lines.
    fn is_domain(&self, lines: usize) -> bool {
        lines * 100 >= self.total_lines * MIN_CLUSTER_SHARE_PERCENT
    }
}

/// Connected components ignoring `removed`; returns `(label per symbol, covered lines per label)`.
/// A component's lines are the union of its symbols' ranges, so overlapping units never double count.
/// A lone one-symbol unit has no cohesion to measure and reports 0 lines, while a contracted unit
/// of several symbols (a type plus its impl) is measured even without dependency edges.
fn partition(units: &Units<'_>, removed: &BTreeSet<usize>) -> (Vec<usize>, HashMap<usize, usize>) {
    let mut uf = UnionFind::new(units.n);
    for &(a, b) in units
        .deps
        .iter()
        .filter(|(a, b)| !removed.contains(a) && !removed.contains(b))
    {
        uf.union(a, b);
    }
    let labels = uf.into_labeling();
    let mut grouped: HashMap<usize, Vec<&NodeSummary>> = HashMap::new();
    for (u, syms) in units.members.iter().filter(|(u, _)| !removed.contains(u)) {
        grouped.entry(labels[*u]).or_default().extend(syms);
    }
    let lines = grouped
        .into_iter()
        .map(|(label, syms)| {
            let lines = if syms.len() < 2 {
                0
            } else {
                covered_lines(syms.into_iter())
            };
            (label, lines)
        })
        .collect();
    (labels, lines)
}

/// Facade hubs: fan-out dominant units whose removal separates >= 2 domain-sized clusters.
fn find_hubs(units: &Units<'_>) -> BTreeSet<usize> {
    let deps = &units.deps;
    let ids: Vec<usize> = units.members.keys().copied().collect();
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
        let (labels, lines) = partition(units, &hubs);
        let separated: BTreeSet<usize> = deps
            .iter()
            .filter_map(|&(a, b)| (a == h).then_some(b).or((b == h).then_some(a)))
            .map(|v| labels[v])
            .filter(|l| lines.get(l).is_some_and(|&n| units.is_domain(n)))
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
    let units = Units {
        n: syms.len(),
        members,
        deps,
        total_lines: covered_lines(syms.iter().copied()),
    };
    let label = |u: &usize| {
        let largest = units.members[u]
            .iter()
            .max_by_key(|n| (n.loc(), Reverse(n.line)));
        largest.map_or_else(String::new, |n| n.name.clone())
    };

    let hubs = find_hubs(&units);
    let (labels, lines) = partition(&units, &hubs);
    let mut grouped: BTreeMap<usize, Vec<(usize, String)>> = BTreeMap::new();
    for u in units.members.keys().filter(|u| !hubs.contains(u)) {
        grouped
            .entry(labels[*u])
            .or_default()
            .push((covered_lines(units.members[u].iter().copied()), label(u)));
    }
    let mut clusters: Vec<DomainCluster> = grouped
        .into_iter()
        .filter(|(l, _)| units.is_domain(lines[l]))
        .map(|(l, mut parts)| {
            parts.sort_by(|a, b| b.cmp(a));
            DomainCluster {
                lines: lines[&l],
                symbols: parts.into_iter().map(|p| p.1).collect(),
            }
        })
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
            .map_or(0, |l| crate::models::sql_usize(l, 0)),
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

/// Default cognitive-complexity limit; mirrors the `acdd_lint` rule default (parity-tested under `lint`).
const DEFAULT_MAX_COGNITIVE_COMPLEXITY: usize = 20;

/// The one effective cognitive-complexity limit shared by analyze and lint: the lint rule setting when the
/// `lint` feature is compiled, otherwise the rule default.
pub(crate) fn cognitive_complexity_limit(lint: Option<&LintConfig>) -> usize {
    #[cfg(feature = "lint")]
    if let Some(arch) = lint {
        let rule = arch
            .settings
            .rule(acdd_lint::BuiltinRuleId::SyntaxCognitiveComplexityExceeded);
        return rule.limit(acdd_lint::RuleOption::MaxCognitiveComplexity);
    }
    #[cfg(not(feature = "lint"))]
    let _ = lint;
    DEFAULT_MAX_COGNITIVE_COMPLEXITY
}

/// Default production-lines limit used when `feature = "lint"` is disabled; mirrors `syntax.file_prod_lines_exceeded`.
#[cfg(not(feature = "lint"))]
const DEFAULT_MAX_FILE_PROD_LINES: usize = 1000;

/// Non-lint production-lines threshold mirroring the `acdd_lint` default.
#[cfg(not(feature = "lint"))]
pub(crate) const fn file_prod_lines_limit() -> usize {
    DEFAULT_MAX_FILE_PROD_LINES
}

/// Single batched entry point: loads nodes and intra-file edges for `paths` once and classifies each.
pub(crate) fn classify_files(
    conn: &Connection,
    paths: &[impl AsRef<str> + Serialize],
    complexity_limit: usize,
    budget: &QueryBudget<'_>,
) -> Result<BTreeMap<String, FileDomainReport>> {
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
    for n in NodeSummary::load(conn, &node_sql, &[&json_paths], None, true, budget)? {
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
    lint: Option<&LintConfig>,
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
    let limit = cognitive_complexity_limit(lint);
    let reports = classify_files(conn, &paths, limit, budget)?;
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
