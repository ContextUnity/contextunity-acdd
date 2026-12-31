//! Duplicate lint findings (`duplicates.*`) projected from `spectrum::traversal::duplicates`, plus `duplicates.parallel_helper`.

use crate::languages::dependency_registry::DependencyRegistry;
use crate::lint_contract::{
    ArchitectureConfig, BuiltinRuleId, LintCategory, LintSeverity, RuleOption,
};
use crate::models::tags::EdgeKind;
use crate::spectrum::lint::design_depth::common::{
    is_conventional_callable, is_node_excluded, is_source_language, push_violation,
};
use crate::spectrum::lint::design_depth::universal::load_callable_sig_info;
use crate::spectrum::lint::types::{LintDiffContext, LintIndexData, LintScope, LintViolation};
use crate::spectrum::traversal::duplicates::{
    changed_candidates_vs_baseline, collect_symbol_duplicates, format_duplicate_suggestion,
    DuplicateLocation, DuplicateScanRequest, DuplicateThresholds, MatchType, ReuseHint,
    SymbolDuplicateReport,
};
use crate::store::lattice::LintLattice;
use anyhow::Result;
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::path::Path;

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

fn package_root_of(path: &str) -> &str {
    if let Some(rest) = path.strip_prefix("crates/") {
        if let Some(end) = rest.find('/') {
            return &path[.."crates/".len() + end];
        }
        return path;
    }
    path.split('/').next().unwrap_or("")
}

fn format_reuse_hint_message(hint: &ReuseHint, cross_package: bool) -> String {
    let sig_note = if hint.owner_signature.is_empty() {
        String::new()
    } else {
        format!(" — `{}`", hint.owner_signature)
    };
    let label = if cross_package {
        "cross-package reuse_hint"
    } else {
        "reuse_hint"
    };
    format!(
        "{label} ({:.0}% similar): '{}' resembles '{}' at {}:{} ({} inbound callers){sig_note}",
        hint.similarity * 100.0,
        hint.probe_name,
        hint.owner_name,
        hint.owner_path,
        hint.owner_line,
        hint.inbound_callers,
    )
}

pub(crate) fn collect_duplicate_violations(
    conn: &dyn LintLattice,
    scope: &LintScope,
    diff: Option<&LintDiffContext<'_>>,
    workspace_root: Option<&Path>,
    reuse_hints_only: bool,
    (thresholds, registry): (DuplicateThresholds, Option<&DependencyRegistry>),
    violations: &mut Vec<LintViolation>,
) -> Result<Vec<String>> {
    let sql_scope = scope.exact_prefix().unwrap_or("");
    let explicit_diff = diff.filter(|d| !d.diff_paths.is_empty());
    let probe_paths = explicit_diff
        .map(|d| d.diff_paths)
        .or_else(|| (!scope.paths.is_empty()).then_some(scope.paths.as_slice()));
    let scan = |tests_only| {
        let request = DuplicateScanRequest {
            scope: sql_scope,
            probe_paths,
            thresholds,
            tests_only,
            registry,
        };
        collect_symbol_duplicates(conn, &request)
    };
    let report = scan(false)?;
    if !reuse_hints_only {
        let project = |report: &SymbolDuplicateReport, out: &mut Vec<LintViolation>| {
            project_groups(report, scope, diff, workspace_root, out);
        };
        project(&report, violations);
        // The test-role pool pairs tests only with tests; findings the scope pass already reported stay single.
        let mut test_pool = Vec::new();
        project(&scan(true)?, &mut test_pool);
        let key = |v: &LintViolation| (v.rule_id.clone(), v.path.clone(), v.line);
        let seen: HashSet<_> = violations.iter().map(key).collect();
        violations.extend(test_pool.into_iter().filter(|v| !seen.contains(&key(v))));
    }
    let mut diff_reuse_hints = Vec::new();
    for hint in &report.reuse_hints {
        let cross_package = package_root_of(&hint.probe_path) != package_root_of(&hint.owner_path);
        let message = format_reuse_hint_message(hint, cross_package);
        if explicit_diff.is_some() {
            diff_reuse_hints.push(format!(
                "[xray.reuse_hint] {}:{}: {message}",
                hint.probe_path, hint.probe_line
            ));
        }
        let suggestion = if cross_package {
            format!(
                "Consider reusing '{}' from '{}' ({}:{}) instead of duplicating across packages.",
                hint.owner_name,
                package_root_of(&hint.owner_path),
                hint.owner_path,
                hint.owner_line
            )
        } else {
            format!(
                "Consider reusing '{}' ({}:{}) instead of re-implementing.",
                hint.owner_name, hint.owner_path, hint.owner_line
            )
        };
        violations.push(LintViolation {
            category: LintCategory::Duplicates,
            rule_id: LintViolation::static_rule_id(BuiltinRuleId::DuplicatesReuseHint.as_str()),
            severity: LintSeverity::Warn,
            path: hint.probe_path.clone(),
            line: Some(hint.probe_line),
            column: None,
            message,
            invariant: None,
            rule_source: None,
            symbol: Some(hint.probe_name.clone()),
            target: Some(hint.owner_path.clone()),
            suggestion: Some(suggestion.clone()),
            fix: Some(suggestion),
            escalated: false,
            ..Default::default()
        });
    }
    Ok(diff_reuse_hints)
}

/// Projects the clone groups of `report` that touch `scope` into lint findings; members changed in the diff escalate.
fn project_groups(
    report: &SymbolDuplicateReport,
    scope: &LintScope,
    diff: Option<&LintDiffContext<'_>>,
    workspace_root: Option<&Path>,
    violations: &mut Vec<LintViolation>,
) {
    let explicit_diff = diff.filter(|d| !d.diff_paths.is_empty());
    let changed_members: HashSet<usize> = match explicit_diff {
        Some(d) => changed_candidates_vs_baseline(
            report,
            d.diff_paths,
            d.baseline_ref.unwrap_or("HEAD"),
            workspace_root,
        ),
        None => HashSet::new(),
    };
    for g in &report.groups {
        let rep = &report.candidates[g.rep_idx];
        let loc_paths: Vec<&str> = g
            .locations
            .iter()
            .map(|l| report.candidates[l.candidate_idx].path.as_str())
            .collect();
        let any_in_scope = loc_paths.iter().any(|p| scope.in_scope(p));
        if !any_in_scope {
            continue;
        }
        let first_loc = g
            .locations
            .iter()
            .copied()
            .find(|l| scope.in_scope(&report.candidates[l.candidate_idx].path))
            .or_else(|| g.locations.first().copied())
            .unwrap_or(DuplicateLocation {
                candidate_idx: g.rep_idx,
                line: rep.line,
                end_line: rep.end_line,
            });
        let first_path = &report.candidates[first_loc.candidate_idx].path;
        let suggestion = format_duplicate_suggestion(&rep.name, &report.candidates, &g.locations);
        let has_changed_member = explicit_diff.is_some()
            && g.locations
                .iter()
                .any(|l| changed_members.contains(&l.candidate_idx));
        let escalated =
            has_changed_member && matches!(g.match_type, MatchType::Exact | MatchType::Similar);
        violations.push(LintViolation {
            category: LintCategory::Duplicates,
            rule_id: LintViolation::static_rule_id(match_rule_id(g.match_type).as_str()),
            severity: if escalated {
                LintSeverity::Error
            } else {
                LintSeverity::Warn
            },
            path: first_path.clone(),
            line: Some(first_loc.line),
            column: None,
            message: format!(
                "{} duplicate of '{}' ({} lines across {} locations)",
                g.match_type.as_str(),
                rep.name,
                g.line_count,
                g.locations.len()
            ),
            invariant: None,
            rule_source: None,
            symbol: Some(rep.name.clone()),
            target: None,
            suggestion: Some(suggestion),
            fix: None,
            escalated,
            duplicated_lines: Some(g.duplicated_lines),
            ..Default::default()
        });
    }
}

pub(crate) const fn match_rule_id(match_type: MatchType) -> BuiltinRuleId {
    match match_type {
        MatchType::Exact => BuiltinRuleId::DuplicatesExact,
        MatchType::Block => BuiltinRuleId::DuplicatesBlock,
        MatchType::Similar => BuiltinRuleId::DuplicatesSimilar,
    }
}

/// `duplicates.signature_homonym`: free functions sharing the same name and non-empty parameter list across files.
pub(crate) fn collect_signature_homonym_violations(
    conn: &dyn LintLattice,
    index: &mut LintIndexData,
    cfg: &ArchitectureConfig,
    violations: &mut Vec<LintViolation>,
) -> Result<()> {
    index.ensure_nodes(conn)?;
    let liveness = index.liveness(conn)?;
    let callable_roles = liveness.callable_roles();
    let conventions = liveness.conventions();
    let nodes = index.nodes.as_ref().expect("nodes initialized");
    type SignatureGroups = BTreeMap<(String, Vec<String>), BTreeMap<String, (usize, String)>>;
    let sig_info = load_callable_sig_info(conn)?;
    let mut groups: SignatureGroups = BTreeMap::new();
    for node in nodes.values() {
        let roles = callable_roles.get(node.hash);
        let ws = crate::languages::types::workspace_path(&node.path).0;
        if node.kind != crate::models::tags::NodeKind::Function
            || node.is_test
            || node.generated
            || node.receiver_type.is_some()
            || roles.is_signature_homonym_exempt()
            || (node.is_public()
                && conventions.is_exported_entrypoint(ws, &node.name, &node.qualname))
            || is_node_excluded(index, node)
            || is_conventional_callable(node, sig_info.get(&node.hash))
            || !index
                .file_language(&node.path)
                .is_some_and(is_source_language)
        {
            continue;
        }
        let params: Vec<String> = node.params.iter().map(|p| p.trim().to_owned()).collect();
        if params.is_empty() || params.iter().any(String::is_empty) {
            continue;
        }
        groups
            .entry((node.name.clone(), params))
            .or_default()
            .entry(node.path.clone())
            .or_insert_with(|| (node.line, node.id.clone()));
    }
    let fix = BuiltinRuleId::DuplicatesSignatureHomonym.decl().fix;
    for ((name, params), by_path) in groups {
        if by_path.len() < 2 {
            continue;
        }
        let sig = format!("{name}({})", params.join(", "));
        for (path, (line, id)) in &by_path {
            if !index.scope.in_scope(path) {
                continue;
            }
            let peer = by_path.keys().find(|p| *p != path).cloned();
            let message = format!(
                "free function `{sig}` is also defined in `{}`",
                peer.as_deref().unwrap_or("")
            );
            push_violation(
                violations,
                cfg,
                BuiltinRuleId::DuplicatesSignatureHomonym,
                (path.clone(), Some(*line), Some(id.clone()), peer),
                message,
                fix,
            );
        }
    }
    Ok(())
}

/// Effective duplicate thresholds after applying the repository's lint `settings:`.
pub(crate) fn duplicate_thresholds(arch: &ArchitectureConfig) -> DuplicateThresholds {
    let similar = arch.settings.rule(BuiltinRuleId::DuplicatesSimilar);
    DuplicateThresholds {
        min_lines: similar.limit(RuleOption::MinLines),
        similar_percent: similar.limit(RuleOption::MinSimilarPercent),
        hint_percent: arch
            .settings
            .rule(BuiltinRuleId::DuplicatesReuseHint)
            .limit(RuleOption::MinSimilarPercent),
    }
}

#[cfg(test)]
#[test]
fn index_complexity_default_matches_lint_rule_default() {
    let limit = crate::spectrum::analyze::file_domains::cognitive_complexity_limit;
    assert_eq!(limit(Some(&ArchitectureConfig::default())), limit(None));
}
