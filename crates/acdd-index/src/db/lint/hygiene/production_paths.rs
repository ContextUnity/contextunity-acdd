//! Test-to-production reach rules: `syntax.special_case` and `syntax.test_without_production_path`.

use super::integrity_rules::{helper_facts, report};
use crate::ast::visitor::integrity_facts::TestFacts;
use crate::ast::visitor::special_case::{
    config_values, production_literals, scan_production, EnvMatchers,
};
use crate::db::lint::syntax::is_callable;
use crate::db::lint::types::{
    read_staged_blobs, ArchSourceProvider, IndexedNode, LintIndexData, LintViolation,
};
use crate::db::source::VerifiedSourceCache;
use crate::db::traversal::liveness::{Liveness, LivenessEdgeKind};
use crate::languages::profile::language_profile::ProfileFlags;
use crate::models::tags::{CoverageStatus, NodeKind};
use acdd_core::contracts::facts::{FileRole, NodeDetailKey, TestRole, UnresolvedReason};
use acdd_lint::{ArchitectureConfig, BuiltinRuleId, RuleOption};
use anyhow::Result;
use rusqlite::Connection;
use std::borrow::Cow;
use std::collections::{BTreeSet, HashMap, HashSet};
use std::path::Path;

/// What a test's closure over confirmed call and reference edges reaches.
#[derive(Default)]
struct Closure {
    production: Vec<i64>,
    harness: bool,
    unknown: bool,
}

/// Confirmed reach graph backed by cached [`Liveness`], uncertain call sites, and indexed nodes.
struct ReachGraph<'i> {
    index: &'i LintIndexData,
    nodes: &'i HashMap<i64, IndexedNode>,
    liveness: &'i Liveness,
    unresolved_sites: HashSet<i64>,
    diverged: HashSet<String>,
}

fn under_root(path: &str, root: &str) -> bool {
    let root = root.trim_end_matches('/');
    path == root
        || path
            .strip_prefix(root)
            .is_some_and(|rest| rest.starts_with('/'))
}

impl ReachGraph<'_> {
    fn is_production(&self, n: &IndexedNode) -> bool {
        !n.is_test && self.index.file_role(&n.path) == FileRole::Production
    }

    fn is_unknown(&self, n: &IndexedNode) -> bool {
        let trunc = [
            NodeDetailKey::CallSitesTruncated,
            NodeDetailKey::CallSitesUnrecorded,
        ];
        self.unresolved_sites.contains(&n.hash) || n.details_keys.iter().any(|k| trunc.contains(k))
    }

    /// Production callables, harness roots, and unknowns in the closure of `start`.
    fn reach(&self, start: i64, harness_roots: &[String]) -> Closure {
        let stop = (!self.diverged.is_empty()).then_some(&self.diverged);
        let closure = self.liveness.reach_from_seed(
            start,
            LivenessEdgeKind::mask_calls_or_refs(),
            false,
            None,
            stop,
            &mut HashSet::new(),
        );
        let mut r = Closure {
            unknown: closure.has_possible,
            ..Closure::default()
        };
        for hash in std::iter::once(start).chain(closure.reached) {
            let Some(n) = self.nodes.get(&hash) else {
                r.unknown = true;
                continue;
            };
            if self.diverged.contains(&n.path) {
                r.unknown = true;
                continue;
            }
            r.unknown |= self.is_unknown(n);
            r.harness |= harness_roots
                .iter()
                .any(|rt| under_root(&n.path, rt) || n.qualname == *rt || n.name == *rt);
            if self.is_production(n) {
                r.production.push(hash);
            }
        }
        r
    }
}

/// Reports the `enabled` reach rules over the indexed graph and source files.
pub(in crate::db::lint) fn collect_production_path_violations(
    conn: &Connection,
    index: &mut LintIndexData,
    arch: &ArchitectureConfig,
    (sources, staged, enabled): (&ArchSourceProvider<'_>, bool, &[BuiltinRuleId]),
    violations: &mut Vec<LintViolation>,
) -> Result<()> {
    index.ensure_nodes(conn)?;
    let want_unreached = enabled.contains(&BuiltinRuleId::SyntaxTestWithoutProductionPath);
    if want_unreached {
        index.ensure_edges(conn)?;
    }
    let liveness = index.liveness(conn)?;
    let Some(nodes) = &index.nodes else {
        return Ok(());
    };
    let graph = ReachGraph {
        index,
        nodes,
        liveness,
        unresolved_sites: if want_unreached {
            unresolved_call_sites(conn)?
        } else {
            HashSet::new()
        },
        diverged: if staged {
            staged_diverged(sources.root(), nodes)
        } else {
            HashSet::new()
        },
    };
    if enabled.contains(&BuiltinRuleId::SyntaxSpecialCase) {
        special_case(conn, &graph, sources, staged, violations)?;
    }
    if want_unreached {
        let roots = arch
            .settings
            .rule(BuiltinRuleId::SyntaxTestWithoutProductionPath)
            .names(RuleOption::HarnessRoots);
        test_without_production_path(&graph, roots, sources, staged, violations);
    }
    Ok(())
}

/// Callable hashes with an unresolved, ambiguous, or dynamic-loader call site (excluding import-resolution rows).
fn unresolved_call_sites(conn: &Connection) -> Result<HashSet<i64>> {
    let loaders = crate::db::traversal::dead_tails::dynamic_loader_spellings()
        .into_iter()
        .map(|s| format!("'{s}'"))
        .collect::<Vec<_>>()
        .join(", ");
    let loader_clause = if loaders.is_empty() {
        String::new()
    } else {
        format!(" OR x.expression IN ({loaders})")
    };
    let mut stmt = conn.prepare(&format!(
        "SELECT DISTINCT n.node_hash
         FROM resolution_coverage c
         JOIN nodes n ON n.path_id = c.path_id
         LEFT JOIN coverage_expressions x ON x.expression_id = c.expression_id
         WHERE ((c.status IN ('{}', '{}')
                 AND c.reason_id NOT IN ({}, {}, {}))
                {loader_clause})
           AND c.line BETWEEN n.line AND MAX(n.line, n.end_line)",
        CoverageStatus::Unresolved.as_str(),
        CoverageStatus::Ambiguous.as_str(),
        UnresolvedReason::MissingIndexedImport.id(),
        UnresolvedReason::AliasTargetMissing.id(),
        UnresolvedReason::TypeOnlyImport.id(),
    ))?;
    let rows = stmt.query_map([], |r| r.get::<_, i64>(0))?;
    rows.collect::<rusqlite::Result<_>>().map_err(Into::into)
}

fn flag(n: &IndexedNode, rule: BuiltinRuleId, msg: String, out: &mut Vec<LintViolation>) {
    report(
        out,
        rule,
        (&(n.path.clone(), n.qualname.clone()), n.line),
        msg,
    );
}

/// Verified source reader: staged runs read the index snapshot in one batch; live runs use `VerifiedSourceCache`.
struct SourceReader<'a> {
    sources: &'a ArchSourceProvider<'a>,
    cache: VerifiedSourceCache,
    staged: Option<HashMap<String, Result<Option<String>, ()>>>,
}

impl<'a> SourceReader<'a> {
    fn new(sources: &'a ArchSourceProvider<'a>, staged: bool, paths: &[&str]) -> Self {
        let staged = staged.then(|| sources.root()).flatten().map(|root| {
            read_staged_blobs(root, paths)
                .into_iter()
                .map(|(k, v)| (k.to_owned(), v))
                .collect()
        });
        Self {
            sources,
            cache: VerifiedSourceCache::new(),
            staged,
        }
    }

    fn read<'s>(
        &'s mut self,
        conn: &Connection,
        index: &LintIndexData,
        path: &str,
    ) -> Option<Cow<'s, str>> {
        if let Some(blobs) = &self.staged {
            return blobs
                .get(path)?
                .as_ref()
                .ok()?
                .as_deref()
                .map(Cow::Borrowed);
        }
        if matches!(self.sources, ArchSourceProvider::Disk(None)) {
            return None;
        }
        let read = self.sources.read_source(conn, &mut self.cache, index, path);
        // allow-discard: unreadable/unverified source returns None to skip scanning
        read.ok()
    }
}

fn enclosing<'i>(cbs: &[&'i IndexedNode], line: usize) -> Option<&'i IndexedNode> {
    cbs.iter()
        .filter(|n| n.line <= line && line <= n.end_line.max(n.line))
        .min_by_key(|n| n.end_line.saturating_sub(n.line))
        .copied()
}

type CandMap<'g> = HashMap<i64, Vec<(String, &'g str)>>;

type StagedTests = HashMap<(String, String), (Vec<String>, bool)>;

fn staged_diverged(root: Option<&Path>, nodes: &HashMap<i64, IndexedNode>) -> HashSet<String> {
    let Some(root) = root else {
        return HashSet::new();
    };
    let paths: Vec<&str> = nodes
        .values()
        .map(|n| n.path.as_str())
        .collect::<BTreeSet<_>>()
        .into_iter()
        .collect();
    read_staged_blobs(root, &paths)
        .into_iter()
        .filter(|(p, r)| {
            let worktree = acdd_core::fs::confined_io::read_confined_utf8(root, Path::new(p));
            // allow-discard: unreadable worktree file counts as diverged from staged blob
            let worktree = worktree.ok();
            !r.as_ref()
                .is_ok_and(|s| s.as_deref() == worktree.as_deref())
        })
        .map(|(p, _)| p.to_owned())
        .collect()
}

fn load_staged_tests(
    sources: &ArchSourceProvider<'_>,
    tests: &[&IndexedNode],
    diverged: &HashSet<String>,
) -> StagedTests {
    let Some(root) = sources.root() else {
        return HashMap::new();
    };
    let paths: Vec<&str> = tests
        .iter()
        .map(|t| t.path.as_str())
        .collect::<BTreeSet<_>>()
        .into_iter()
        .collect();
    let mut out = HashMap::new();
    for (path, res) in read_staged_blobs(root, &paths) {
        if diverged.contains(path) {
            continue;
        }
        let Ok(Some(src)) = res else { continue };
        let Some(lang) = crate::languages::for_path(Path::new(path)) else {
            continue;
        };
        let Ok(typed) = crate::ast::extract_typed(path, lang.id(), &src) else {
            continue;
        };
        for n in typed.facts.nodes {
            let lits = n
                .details
                .get(NodeDetailKey::TestFacts.as_str())
                .and_then(|v| serde_json::from_value::<TestFacts>(v.clone()).ok())
                .map(|tf| tf.literals)
                .unwrap_or_default();
            let has_calls = n
                .details
                .get(NodeDetailKey::CallSites.as_str())
                .and_then(|v| v.as_array())
                .is_some_and(|a| !a.is_empty());
            out.insert((path.to_owned(), n.qualname), (lits, has_calls));
        }
    }
    out
}

fn record_test_literals<'g>(
    graph: &'g ReachGraph<'_>,
    test: &'g IndexedNode,
    lits: &[String],
    cands: &mut CandMap<'g>,
) {
    if lits.is_empty() {
        return;
    }
    for h in graph.reach(test.hash, &[]).production {
        let n = &graph.nodes[&h];
        if graph.index.scope.in_scope(&n.path) && NodeKind::parse(&n.kind).is_some_and(is_callable)
        {
            let entry = cands.entry(h).or_default();
            for l in lits {
                if !entry.iter().any(|(existing, _)| existing == l) {
                    entry.push((l.clone(), test.qualname.as_str()));
                }
            }
        }
    }
}

fn collect_candidates<'g>(
    conn: &Connection,
    graph: &'g ReachGraph<'_>,
    sources: &ArchSourceProvider<'_>,
    staged: bool,
) -> Result<CandMap<'g>> {
    let tests: Vec<&IndexedNode> = graph
        .nodes
        .values()
        .filter(|n| n.test_role == Some(TestRole::TestCase))
        .collect();
    let staged_facts = if staged {
        load_staged_tests(sources, &tests, &graph.diverged)
    } else {
        HashMap::new()
    };
    let ids: Vec<&str> = tests.iter().map(|n| n.id.as_str()).collect();
    let facts = if !staged && !ids.is_empty() {
        helper_facts(conn, &ids)?
    } else {
        HashMap::new()
    };
    let mut cands: CandMap<'g> = HashMap::new();
    for t in tests {
        if graph.diverged.contains(&t.path) {
            continue;
        }
        let lits = if staged {
            staged_facts
                .get(&(t.path.clone(), t.qualname.clone()))
                .map(|(l, _)| l.as_slice())
        } else {
            facts.get(&t.id).map(|tf| tf.literals.as_slice())
        };
        if let Some(lits) = lits {
            record_test_literals(graph, t, lits, &mut cands);
        }
    }
    Ok(cands)
}

type Match<'i> = (&'i IndexedNode, String, &'i str);

fn scan_production_file<'i>(
    matchers: &mut EnvMatchers,
    (path, src, cbs, owner): (&str, &str, &[&'i IndexedNode], Option<&'i IndexedNode>),
    (cands, spans): (&CandMap<'i>, &[(usize, usize)]),
    (matched, needed, out): (
        &mut Vec<Match<'i>>,
        &mut HashSet<String>,
        &mut Vec<LintViolation>,
    ),
) -> Result<()> {
    let cand_lits: Vec<&str> = cbs
        .iter()
        .flat_map(|n| {
            cands
                .get(&n.hash)
                .into_iter()
                .flatten()
                .map(|(l, _)| l.as_str())
        })
        .collect();
    let (env_hits, dec_hits) = scan_production(matchers, path, src, &cand_lits)?;
    let rule = BuiltinRuleId::SyntaxSpecialCase;
    let mut seen = HashSet::new();
    for (line, name) in env_hits {
        if spans.iter().any(|&(s, e)| (s..=e).contains(&line)) {
            continue;
        }
        if let Some(n) = enclosing(cbs, line) {
            if seen.insert((n.hash, name.clone())) {
                flag(
                    n,
                    rule,
                    format!(
                        "production '{}' reads the test-environment flag '{name}'",
                        n.qualname
                    ),
                    out,
                );
            }
        } else if seen.insert((owner.map_or(0, |m| m.hash), name.clone())) {
            let qn = owner.map_or(path, |m| m.qualname.as_str());
            report(
                out,
                rule,
                (&(path.to_owned(), qn.to_owned()), line),
                format!("production '{qn}' reads the test-environment flag '{name}'"),
            );
        }
    }
    if cand_lits.is_empty() {
        return Ok(());
    }
    let mut seen_dec = HashSet::new();
    for (line, val) in dec_hits {
        if let Some(n) = enclosing(cbs, line) {
            if let Some((_, tq)) = cands
                .get(&n.hash)
                .and_then(|v| v.iter().find(|(l, _)| l == &val))
            {
                if seen_dec.insert((n.hash, val.clone())) {
                    needed.insert(val.clone());
                    matched.push((n, val, tq));
                }
            }
        }
    }
    Ok(())
}

type TestSpans<'a> = HashMap<&'a str, Vec<(usize, usize)>>;

fn collect_exemptions(
    (conn, graph, reader): (&Connection, &ReachGraph<'_>, &mut SourceReader<'_>),
    (cfg_paths, prod_paths, test_spans): (&[String], &BTreeSet<&str>, &TestSpans<'_>),
    (needed, owners): (&HashSet<String>, &mut HashMap<String, HashSet<String>>),
) -> HashSet<String> {
    let needed_vec: Vec<&str> = needed.iter().map(String::as_str).collect();
    let mut exempt = HashSet::new();
    for cfg in cfg_paths {
        let Some(src) = reader.read(conn, graph.index, cfg) else {
            continue;
        };
        exempt.extend(config_values(cfg, &src, &needed_vec));
    }
    for path in prod_paths {
        let rem: Vec<&str> = owners
            .iter()
            .filter(|(k, v)| !exempt.contains(*k) && v.len() <= 1)
            .map(|(k, _)| k.as_str())
            .collect();
        if rem.is_empty() {
            break;
        }
        let Some(src) = reader.read(conn, graph.index, path) else {
            continue;
        };
        let spans = test_spans.get(path).map_or(&[][..], Vec::as_slice);
        for v in production_literals(path, &src, &rem, spans) {
            if let Some(s) = owners.get_mut(&v) {
                s.insert((*path).to_owned());
            }
        }
    }
    exempt
}

fn is_config_path(path: &str) -> bool {
    crate::languages::for_path(Path::new(path))
        .is_some_and(|l| l.flags().has(ProfileFlags::CONFIG_DATA))
}

type NodeBuckets<'a> = (
    BTreeSet<&'a str>,
    BTreeSet<&'a str>,
    HashMap<&'a str, Vec<&'a IndexedNode>>,
    HashMap<&'a str, &'a IndexedNode>,
    TestSpans<'a>,
);

fn partition_nodes<'a>(graph: &'a ReachGraph<'_>) -> NodeBuckets<'a> {
    let (mut scoped, mut prod, mut cbs, mut mods, mut spans): NodeBuckets<'a> = Default::default();
    for n in graph.nodes.values() {
        if n.is_test || n.test_role.is_some() {
            spans
                .entry(&n.path)
                .or_default()
                .push((n.line, n.end_line.max(n.line)));
        }
        if !graph.is_production(n) || is_config_path(&n.path) {
            continue;
        }
        prod.insert(&n.path);
        if n.kind == "module" {
            mods.insert(&n.path, n);
        }
        if graph.index.scope.in_scope(&n.path) {
            scoped.insert(&n.path);
            if NodeKind::parse(&n.kind).is_some_and(is_callable) {
                cbs.entry(&n.path).or_default().push(n);
            }
        }
    }
    (scoped, prod, cbs, mods, spans)
}

/// Production reads of test-environment flags, and in-scope production decision literals equal to a strict-assertion
/// expected literal of a workspace test that reaches that callable (unless held in config or another production file).
fn special_case(
    conn: &Connection,
    graph: &ReachGraph<'_>,
    sources: &ArchSourceProvider<'_>,
    staged: bool,
    out: &mut Vec<LintViolation>,
) -> Result<()> {
    let cands = collect_candidates(conn, graph, sources, staged)?;
    let (scoped_paths, all_prod, cbs_by_path, mods, test_spans) = partition_nodes(graph);
    let cfg_paths: Vec<String> = graph
        .index
        .lintable_source_paths()
        .into_iter()
        .filter(|p| is_config_path(p))
        .map(str::to_owned)
        .collect();
    let mut all_paths: Vec<&str> = all_prod.iter().copied().collect();
    all_paths.extend(cfg_paths.iter().map(String::as_str));
    let mut reader = SourceReader::new(sources, staged, &all_paths);
    let mut matchers = EnvMatchers::default();
    let (mut matched, mut needed) = (Vec::new(), HashSet::new());
    for path in scoped_paths
        .into_iter()
        .filter(|p| !graph.diverged.contains(*p))
    {
        if let Some(src) = reader.read(conn, graph.index, path) {
            let cbs = cbs_by_path.get(path).map_or(&[][..], Vec::as_slice);
            let spans = test_spans.get(path).map_or(&[][..], Vec::as_slice);
            scan_production_file(
                &mut matchers,
                (path, &src, cbs, mods.get(path).copied()),
                (&cands, spans),
                (&mut matched, &mut needed, out),
            )?;
        }
    }
    if matched.is_empty() {
        return Ok(());
    }
    let mut owners: HashMap<String, HashSet<String>> = HashMap::new();
    for (n, v, _) in &matched {
        owners.entry(v.clone()).or_default().insert(n.path.clone());
    }
    let exempt = collect_exemptions(
        (conn, graph, &mut reader),
        (&cfg_paths, &all_prod, &test_spans),
        (&needed, &mut owners),
    );
    for (n, v, tq) in matched {
        if !exempt.contains(&v) && owners.get(&v).is_none_or(|s| s.len() <= 1) {
            flag(n, BuiltinRuleId::SyntaxSpecialCase, format!("production '{}' branches on {v:?}, the expected literal of strict assertions in test '{tq}'", n.qualname), out);
        }
    }
    Ok(())
}

/// Collects reverse confirmed edges and marks nodes with uncertain outgoing call edges,
/// matching `Liveness` / `ReachGraph::reach` edge semantics.
fn build_reverse_edges(
    graph: &ReachGraph<'_>,
    mark: &mut impl FnMut(i64),
) -> HashMap<i64, Vec<i64>> {
    use crate::models::tags::{EdgeConfidence, EdgeKind};
    let mut rev: HashMap<i64, Vec<i64>> = HashMap::new();
    let Some(edges) = &graph.index.edges else {
        return rev;
    };
    for e in edges {
        if e.occurrence_count <= 0
            || e.src_hash == e.dst_hash
            || !graph.nodes.contains_key(&e.src_hash)
            || !graph.nodes.contains_key(&e.dst_hash)
        {
            continue;
        }
        match e.kind {
            EdgeKind::PossibleCalls
                if matches!(
                    e.confidence,
                    EdgeConfidence::Exact | EdgeConfidence::Inferred | EdgeConfidence::Possible
                ) =>
            {
                mark(e.src_hash);
            }
            EdgeKind::Calls | EdgeKind::References
                if matches!(
                    e.confidence,
                    EdgeConfidence::Exact | EdgeConfidence::Inferred
                ) =>
            {
                rev.entry(e.dst_hash).or_default().push(e.src_hash);
            }
            _ => {}
        }
    }
    rev
}

/// Computes the O(|V|+|E|) set of nodes proven to reach a production, harness, unknown, diverged, or `Possible`-edge node.
fn proven_reached_good(graph: &ReachGraph<'_>, roots: &[String]) -> HashSet<i64> {
    let mut queue = std::collections::VecDeque::new();
    let mut reached = HashSet::new();
    let mut mark = |h: i64| {
        if reached.insert(h) {
            queue.push_back(h);
        }
    };
    for n in graph.nodes.values() {
        let is_harness = roots
            .iter()
            .any(|rt| under_root(&n.path, rt) || n.qualname == *rt || n.name == *rt);
        if graph.diverged.contains(&n.path)
            || graph.is_unknown(n)
            || is_harness
            || graph.is_production(n)
        {
            mark(n.hash);
        }
    }
    let rev = build_reverse_edges(graph, &mut mark);
    while let Some(v) = queue.pop_front() {
        for &u in rev.get(&v).into_iter().flatten() {
            let is_div = graph
                .nodes
                .get(&u)
                .is_some_and(|n| graph.diverged.contains(&n.path));
            if !is_div && reached.insert(u) {
                queue.push_back(u);
            }
        }
    }
    reached
}

/// Test cases whose closure reaches no production callable, no declared harness root, and no unknown call.
fn test_without_production_path(
    graph: &ReachGraph<'_>,
    roots: &[String],
    sources: &ArchSourceProvider<'_>,
    staged: bool,
    out: &mut Vec<LintViolation>,
) {
    let mut cases: Vec<_> = graph
        .nodes
        .values()
        .filter(|n| n.test_role == Some(TestRole::TestCase) && graph.index.scope.in_scope(&n.path))
        .collect();
    cases.sort_by(|a, b| (&a.path, a.line).cmp(&(&b.path, b.line)));
    let staged_facts = if staged {
        load_staged_tests(sources, &cases, &graph.diverged)
    } else {
        HashMap::new()
    };
    let good = proven_reached_good(graph, roots);
    for t in cases {
        if graph.diverged.contains(&t.path) {
            continue;
        }
        let staged_no_calls = staged
            && staged_facts
                .get(&(t.path.clone(), t.qualname.clone()))
                .is_some_and(|(_, has_calls)| !has_calls);
        let should_flag = if staged_no_calls {
            !graph.reach(t.hash, roots).unknown
        } else {
            !good.contains(&t.hash)
        };
        if should_flag {
            flag(
                t,
                BuiltinRuleId::SyntaxTestWithoutProductionPath,
                format!(
                    "test '{}' reaches no production callable through its call closure",
                    t.qualname
                ),
                out,
            );
        }
    }
}
