//! Language-agnostic universal design-depth evaluators (`pass_through` and `test_only_param`).

use super::super::types::{
    manifest_package_scope, IndexedEdge, IndexedNode, LintIndexData, LintViolation,
};
use super::common::{is_node_excluded, is_source_language, push_violation};
use crate::ast::fingerprints::CallSite;
use crate::languages::dependency_registry::DependencyRegistry;
use crate::models::details::NodeDetailKey;
use crate::models::tags::EdgeKind;
use acdd_lint::{ArchitectureConfig, BuiltinRuleId, RuleOption};
use rusqlite::Connection;
use serde_json::Value;
use std::collections::{HashMap, HashSet};

struct CallableSigInfo {
    cognitive_complexity: usize,
    params: Vec<String>,
    /// Identifiers the parameters bind, from the profile's AST binding owner; empty when it publishes none.
    param_bindings: Vec<String>,
    /// Calls of the callable's body, from the extraction walk.
    sites: Vec<CallSite>,
    /// Lines of body calls the extraction walk matched but could not record.
    unrecorded_lines: Vec<usize>,
    /// The callable made more calls than the extraction cap records, so its sites are not evidence.
    sites_unknown: bool,
}

/// The typed detail `key` of a callable, or its default when absent or malformed.
fn typed<T: serde::de::DeserializeOwned + Default>(details: &Value, key: &str) -> T {
    details
        .get(key)
        .and_then(|value| T::deserialize(value).ok())
        .unwrap_or_default()
}

fn load_callable_sig_info(conn: &Connection) -> HashMap<i64, CallableSigInfo> {
    let mut out = HashMap::new();
    let Ok(mut stmt) = conn.prepare(
        "SELECT node_hash, details FROM nodes WHERE generated = 0 AND kind IN ('function', 'method')",
    ) else {
        return out;
    };
    let Ok(mut rows) = stmt.query([]) else {
        return out;
    };
    while let Ok(Some(row)) = rows.next() {
        if let (Ok(hash), Ok(raw)) = (row.get::<_, i64>(0), row.get::<_, String>(1)) {
            if let Ok(details) = serde_json::from_str::<Value>(&raw) {
                let cc = details
                    .get("cognitive_complexity")
                    .and_then(Value::as_u64)
                    .map_or(0, crate::models::json_usize);
                out.insert(
                    hash,
                    CallableSigInfo {
                        cognitive_complexity: cc,
                        params: typed(&details, NodeDetailKey::PARAMS),
                        param_bindings: typed(&details, NodeDetailKey::PARAM_BINDINGS),
                        sites: typed(&details, NodeDetailKey::CALL_SITES),
                        unrecorded_lines: typed(&details, NodeDetailKey::CALL_SITES_UNRECORDED),
                        sites_unknown: details.get(NodeDetailKey::CALL_SITES_TRUNCATED).is_some(),
                    },
                );
            }
        }
    }
    out
}

/// The `(path, line)` spots where the resolved edge `pair` was observed.
fn pair_spots(index: &LintIndexData, pair: (i64, i64)) -> &[(String, usize)] {
    index
        .call_occurrences
        .as_ref()
        .and_then(|occurrences| occurrences.get(&pair))
        .map_or(&[][..], Vec::as_slice)
}

/// The calls `caller` makes to `callee` at each `(path, line)` spot where the resolved edge was observed. A
/// spot holding a call the extraction walk could not record is `None`: its call may be the one reaching
/// `callee`, so no site there is evidence. A spot with several same-name sites cannot tell which one reaches
/// `callee`, so both consumers treat it as ambiguous evidence that proves nothing.
fn pair_sites<'a>(
    index: &'a LintIndexData,
    caller: &'a CallableSigInfo,
    pair: (i64, i64),
    callee: &'a str,
) -> impl Iterator<Item = (&'a str, usize, Option<Vec<&'a CallSite>>)> {
    pair_spots(index, pair).iter().map(move |(path, line)| {
        let sites = caller.sites.iter();
        let sites = sites.filter(|site| site.line == *line && site.callee == callee);
        let recorded = !caller.unrecorded_lines.contains(line);
        (path.as_str(), *line, recorded.then(|| sites.collect()))
    })
}

fn sorted_prod_callables<'a>(
    index: &LintIndexData,
    nodes: &'a HashMap<i64, IndexedNode>,
) -> Vec<&'a IndexedNode> {
    let mut out: Vec<&IndexedNode> = nodes
        .values()
        .filter(|n| {
            matches!(n.kind.as_str(), "function" | "method")
                && !is_node_excluded(index, n)
                && index.scope.in_scope(&n.path)
                && index.file_language(&n.path).is_some_and(is_source_language)
        })
        .collect();
    out.sort_by(|a, b| {
        a.path
            .cmp(&b.path)
            .then_with(|| a.line.cmp(&b.line))
            .then_with(|| a.id.cmp(&b.id))
    });
    out
}

pub(crate) fn collect_pass_through_violations(
    conn: &Connection,
    index: &LintIndexData,
    nodes: &HashMap<i64, IndexedNode>,
    edges: &[IndexedEdge],
    cfg: &ArchitectureConfig,
    violations: &mut Vec<LintViolation>,
) {
    let sig_info = load_callable_sig_info(conn);
    let mut outbound_calls: HashMap<i64, HashMap<i64, &IndexedEdge>> = HashMap::new();
    let mut trait_members: HashSet<i64> = HashSet::new();
    let mut boundary_facades: HashSet<i64> = HashSet::new();
    let registry = index.dependency_registry(conn, None);
    for edge in edges {
        if matches!(edge.kind, EdgeKind::Calls | EdgeKind::PossibleCalls)
            && edge.src_hash != edge.dst_hash
        {
            if is_boundary_facade_call(index, nodes, registry, edge) {
                boundary_facades.insert(edge.dst_hash);
            }
            outbound_calls
                .entry(edge.src_hash)
                .or_default()
                .entry(edge.dst_hash)
                .or_insert(edge);
        } else if edge.kind == EdgeKind::Contains
            && nodes.get(&edge.src_hash).is_some_and(|owner| {
                owner.impl_trait.is_some() || matches!(owner.kind.as_str(), "trait" | "interface")
            })
        {
            trait_members.insert(edge.dst_hash);
        }
    }
    for node in sorted_prod_callables(index, nodes) {
        if node.impl_trait.is_some()
            || trait_members.contains(&node.hash)
            || boundary_facades.contains(&node.hash)
            || node.entrypoint.is_some()
            || node.decorators.iter().any(|d| {
                matches!(
                    d.as_str(),
                    "property" | "setter" | "abstractmethod" | "override"
                )
            })
        {
            continue;
        }
        let span = node.end_line.saturating_sub(node.line) + 1;
        let Some(info) = sig_info.get(&node.hash) else {
            continue;
        };
        let Some(callees) = outbound_calls.get(&node.hash) else {
            continue;
        };
        let mut delegations = callees.values();
        let (Some(call), None) = (delegations.next(), delegations.next()) else {
            continue;
        };
        if span
            > cfg
                .settings
                .rule(BuiltinRuleId::DesignDepthPassThrough)
                .limit(RuleOption::MaxLines)
            || info.cognitive_complexity > 0
            || info.params.is_empty()
            || adapts_other_package(nodes, registry, node, call)
            || info.sites_unknown
            || !nodes
                .get(&call.dst_hash)
                .is_some_and(|callee| forwards_only_params(index, info, node.hash, callee))
        {
            continue;
        }
        push_violation(
            violations,
            cfg,
            BuiltinRuleId::DesignDepthPassThrough,
            (node.path.clone(), Some(node.line), Some(node.id.clone()), None),
            format!("pass-through callable '{}' forwards parameters in {span} lines with a single delegation call", node.qualname),
            "Inline the pass-through wrapper into callers or deepen it with meaningful domain logic.",
        );
    }
}

/// Whether `wrapper` forwards to a callee owned by another manifest package, which makes it the adapter
/// between the two packages rather than a layer inside one.
fn adapts_other_package(
    nodes: &HashMap<i64, IndexedNode>,
    registry: Option<&DependencyRegistry>,
    wrapper: &IndexedNode,
    call: &IndexedEdge,
) -> bool {
    let Some(callee) = nodes.get(&call.dst_hash) else {
        return false;
    };
    let wrapper_pkg = manifest_package_scope(registry, &wrapper.language, &wrapper.path);
    let callee_pkg = manifest_package_scope(registry, &callee.language, &callee.path);
    wrapper_pkg.is_some() && callee_pkg.is_some() && wrapper_pkg != callee_pkg
}

/// Whether every argument of the wrapper's delegation call is one of the wrapper's own parameters, proven by
/// at least one recorded site, each unambiguous. Missing, unrecorded, or ambiguous (same-line, same-name)
/// evidence proves nothing, and an argument that is not a parameter fixes the delegate (forwarding into its
/// defaults does not). Parameters forward the identifiers their patterns bind, or their own names when the
/// profile publishes no bindings.
fn forwards_only_params(
    index: &LintIndexData,
    wrapper: &CallableSigInfo,
    wrapper_hash: i64,
    callee: &IndexedNode,
) -> bool {
    let bound = if wrapper.param_bindings.is_empty() {
        &wrapper.params
    } else {
        &wrapper.param_bindings
    };
    let mut proven = false;
    for (_, _, sites) in pair_sites(index, wrapper, (wrapper_hash, callee.hash), &callee.name) {
        let forwards = |site: &CallSite| {
            let mut args = site.args.iter().chain(site.keywords.iter().map(|kw| &kw.1));
            args.all(|arg| arg.as_ref().is_some_and(|arg| bound.contains(arg)))
        };
        match sites.as_deref() {
            Some([]) => {}
            Some([site]) if forwards(site) => proven = true,
            _ => return false,
        }
    }
    proven
}

/// Whether a production call reaches an exported callee from a different manifest package, which
/// makes the callee a package boundary facade rather than a pass-through layer.
fn is_boundary_facade_call(
    index: &LintIndexData,
    nodes: &HashMap<i64, IndexedNode>,
    registry: Option<&DependencyRegistry>,
    edge: &IndexedEdge,
) -> bool {
    let (Some(callee), Some(caller)) = (nodes.get(&edge.dst_hash), nodes.get(&edge.src_hash))
    else {
        return false;
    };
    if callee.explicit_is_public != Some(true) {
        return false;
    }
    let callee_pkg = manifest_package_scope(registry, &callee.language, &callee.path);
    let caller_pkg = manifest_package_scope(registry, &caller.language, &edge.path);
    callee_pkg.is_some()
        && caller_pkg.is_some()
        && callee_pkg != caller_pkg
        && !is_test_call(index, nodes, edge)
}

/// Whether a call edge originates from test code (test location or test-marked caller).
fn is_test_call(
    index: &LintIndexData,
    nodes: &HashMap<i64, IndexedNode>,
    edge: &IndexedEdge,
) -> bool {
    index.is_test_location(&edge.path, edge.line)
        || nodes.get(&edge.src_hash).is_some_and(|s| s.is_test)
}

/// The call sites reaching `callee` from production and from test callers; `None` when a caller's sites are
/// unknown (cap exceeded) or either side has none, so no parameter can be proven test-only.
fn partition_call_sites<'a>(
    index: &'a LintIndexData,
    nodes: &HashMap<i64, IndexedNode>,
    sig_info: &'a HashMap<i64, CallableSigInfo>,
    callers: &HashSet<i64>,
    callee: &'a IndexedNode,
) -> Option<(Vec<&'a CallSite>, Vec<&'a CallSite>)> {
    let (mut prod, mut test) = (Vec::new(), Vec::new());
    for &caller in callers {
        let caller_is_test = nodes.get(&caller).is_some_and(|c| c.is_test);
        let Some(info) = sig_info.get(&caller).filter(|c| !c.sites_unknown) else {
            // An unrecorded test caller only loses its own sites; an unrecorded production one could pass anything.
            if caller_is_test {
                continue;
            }
            return None;
        };
        for (path, line, sites) in pair_sites(index, info, (caller, callee.hash), &callee.name) {
            // Ambiguous or unrecorded test-side evidence is dropped (failing toward silence); production sites only
            // suppress, and an unrecorded production call could pass anything.
            match (caller_is_test || index.is_test_location(path, line), sites) {
                (false, Some(sites)) => prod.extend(sites),
                (false, None) => return None,
                (true, Some(sites)) if sites.len() == 1 => test.extend(sites),
                (true, _) => {}
            }
        }
    }
    (!prod.is_empty() && !test.is_empty()).then_some((prod, test))
}

pub(crate) fn collect_test_only_param_violations(
    conn: &Connection,
    index: &LintIndexData,
    nodes: &HashMap<i64, IndexedNode>,
    edges: &[IndexedEdge],
    cfg: &ArchitectureConfig,
    violations: &mut Vec<LintViolation>,
) {
    let sig_info = load_callable_sig_info(conn);
    let mut incoming: HashMap<i64, HashSet<i64>> = HashMap::new();
    for edge in edges {
        if matches!(edge.kind, EdgeKind::Calls | EdgeKind::PossibleCalls)
            && edge.src_hash != edge.dst_hash
        {
            incoming
                .entry(edge.dst_hash)
                .or_default()
                .insert(edge.src_hash);
        }
    }
    for node in sorted_prod_callables(index, nodes) {
        let Some(info) = sig_info.get(&node.hash).filter(|i| !i.params.is_empty()) else {
            continue;
        };
        let Some((prod_sites, test_sites)) = incoming
            .get(&node.hash)
            .and_then(|callers| partition_call_sites(index, nodes, &sig_info, callers, node))
        else {
            continue;
        };
        for (idx, param_name) in info.params.iter().enumerate() {
            if test_sites.iter().any(|a| a.passes(idx, param_name))
                && !prod_sites.iter().any(|a| a.passes(idx, param_name))
            {
                push_violation(
                    violations,
                    cfg,
                    BuiltinRuleId::DesignDepthTestOnlyParam,
                    (node.path.clone(), Some(node.line), Some(node.id.clone()), Some(param_name.clone())),
                    format!("parameter '{param_name}' on production callable '{}' is only ever passed from test callers", node.qualname),
                    "Remove the test-only parameter or inject the test seam through an explicit production dependency/trait.",
                );
            }
        }
    }
}
