//! `duplicates.parallel_helper`: production callables whose callee set strongly overlaps an existing owner's.

use crate::lint_contract::{ArchitectureConfig, BuiltinRuleId, RuleOption};
use crate::models::tags::EdgeKind;
use crate::spectrum::lint::design_depth::common::{is_node_excluded, push_violation};
use crate::spectrum::lint::types::{LintDiffContext, LintIndexData, LintViolation};
use crate::store::lattice::LintLattice;
use anyhow::Result;
use std::collections::{BTreeSet, HashMap};

/// Callees called by more callables than this are shared infrastructure and say nothing about a callable's owner.
const MAX_CALLEE_FAN_IN: usize = 8;

/// The workspace callees of every production callable that makes at least `min_callees` of them, and the inverse.
struct CalleeSets {
    callees: HashMap<i64, BTreeSet<i64>>,
    callers_of: HashMap<i64, Vec<i64>>,
}

impl CalleeSets {
    fn load(index: &LintIndexData, min_callees: usize) -> Self {
        let nodes = index.nodes.as_ref().expect("nodes initialized");
        let edges = index.edges.as_deref().expect("edges initialized");
        let callable = |hash: &i64| {
            nodes.get(hash).is_some_and(|n| {
                matches!(n.kind.as_str(), "function" | "method") && !is_node_excluded(index, n)
            })
        };
        let mut callees: HashMap<i64, BTreeSet<i64>> = HashMap::new();
        for edge in edges
            .iter()
            .filter(|e| e.kind == EdgeKind::Calls && e.is_confident())
        {
            if edge.src_hash != edge.dst_hash && callable(&edge.src_hash) {
                let set = callees.entry(edge.src_hash).or_default();
                set.insert(edge.dst_hash);
            }
        }
        let mut fan_in: HashMap<i64, usize> = HashMap::new();
        for callee in callees.values().flatten() {
            *fan_in.entry(*callee).or_default() += 1;
        }
        for set in callees.values_mut() {
            set.retain(|callee| fan_in[callee] <= MAX_CALLEE_FAN_IN);
        }
        callees.retain(|_, set| set.len() >= min_callees);
        let mut callers_of: HashMap<i64, Vec<i64>> = HashMap::new();
        for (&caller, set) in &callees {
            for &callee in set {
                callers_of.entry(callee).or_default().push(caller);
            }
        }
        Self {
            callees,
            callers_of,
        }
    }

    /// The other callables sharing at least `percent` of the larger callee set with `candidate`, with the shared count.
    fn overlapping(&self, candidate: i64, percent: usize) -> Vec<(i64, usize)> {
        let mut shared: HashMap<i64, usize> = HashMap::new();
        for callee in &self.callees[&candidate] {
            for &owner in &self.callers_of[callee] {
                *shared.entry(owner).or_default() += 1;
            }
        }
        shared
            .into_iter()
            .filter(|&(owner, count)| {
                let size = self.callees[&candidate]
                    .len()
                    .max(self.callees[&owner].len());
                owner != candidate && count * 100 >= percent * size
            })
            .collect()
    }
}

/// Reports each pair of callables sharing at least `min_similar_percent` of the larger callee set, each of them
/// calling at least `min_callees` workspace callables, once and in path order. With diff paths, the callable
/// reported is a changed one and the owner any callable that is unchanged or sorts earlier.
pub(crate) fn collect_parallel_helper_violations(
    conn: &dyn LintLattice,
    index: &mut LintIndexData,
    diff: Option<&LintDiffContext<'_>>,
    cfg: &ArchitectureConfig,
    out: &mut Vec<LintViolation>,
) -> Result<()> {
    index.ensure_nodes(conn)?;
    index.ensure_edges(conn)?;
    let rule = cfg.settings.rule(BuiltinRuleId::DuplicatesParallelHelper);
    let percent = rule.limit(RuleOption::MinSimilarPercent);
    let sets = CalleeSets::load(index, rule.limit(RuleOption::MinCallees));
    let nodes = index.nodes.as_ref().expect("nodes initialized");
    let changed = diff.map(|d| d.diff_paths).filter(|paths| !paths.is_empty());
    let in_diff = |path: &str| changed.is_none_or(|paths| paths.iter().any(|p| p == path));
    let order = |hash: i64| (nodes[&hash].path.as_str(), nodes[&hash].line, hash);
    let mut candidates: Vec<i64> = sets.callees.keys().copied().collect();
    candidates.sort_unstable_by_key(|&hash| order(hash));
    let reported =
        |hash: &i64| in_diff(&nodes[hash].path) && index.scope.in_scope(&nodes[hash].path);
    for candidate in candidates.into_iter().filter(reported) {
        let node = &nodes[&candidate];
        let mut owners = sets.overlapping(candidate, percent);
        owners.retain(|&(owner, _)| !(reported(&owner) && order(owner) > order(candidate)));
        owners.sort_unstable_by_key(|&(owner, _)| order(owner));
        for (owner, count) in owners {
            let existing = &nodes[&owner];
            let message = format!(
                "'{}' calls {count} of the {} callees '{}' ({}:{}) calls: reuse that owner instead of a parallel helper",
                node.qualname,
                sets.callees[&owner].len(),
                existing.qualname,
                existing.path,
                existing.line,
            );
            let loc = (
                node.path.clone(),
                Some(node.line),
                Some(node.qualname.clone()),
                Some(existing.qualname.clone()),
            );
            let rule = BuiltinRuleId::DuplicatesParallelHelper;
            push_violation(out, cfg, rule, loc, message, rule.decl().fix);
        }
    }
    Ok(())
}
