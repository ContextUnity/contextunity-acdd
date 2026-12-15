//! Language-agnostic universal design-depth evaluators (`pass_through` and `test_only_param`).

use super::super::types::{
    manifest_package_scope, ArchSourceProvider, IndexedEdge, IndexedNode, LintIndexData,
    LintViolation,
};
use super::common::{is_node_excluded, is_source_language, push_violation};
use crate::db::source::VerifiedSourceCache;
use crate::languages::dependency_registry::DependencyRegistry;
use crate::models::details::NodeDetailKey;
use crate::models::tags::EdgeKind;
use acdd_core::lint::{ArchitectureConfig, BuiltinRuleId, RuleOption};
use rusqlite::Connection;
use serde_json::Value;
use std::collections::{BTreeMap, HashMap, HashSet};

struct CallableSigInfo {
    cognitive_complexity: usize,
    params: Vec<String>,
    /// Extracted per-callee argument counts of the callable's own calls (straight-line callables only).
    call_arity: HashMap<String, usize>,
}

struct CallArgs {
    positional_count: usize,
    keyword_names: HashSet<String>,
}

impl CallArgs {
    fn passes(&self, idx: usize, name: &str) -> bool {
        idx < self.positional_count || self.keyword_names.contains(name)
    }
}

fn load_callable_sig_info(conn: &Connection) -> HashMap<i64, CallableSigInfo> {
    let mut out = HashMap::new();
    let Ok(mut stmt) = conn.prepare(
        "SELECT node_hash, details FROM nodes WHERE is_test = 0 AND generated = 0 AND kind IN ('function', 'method')",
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
                let params = details
                    .get(NodeDetailKey::PARAMS)
                    .and_then(Value::as_array)
                    .map(|names| {
                        names
                            .iter()
                            .filter_map(Value::as_str)
                            .map(str::to_owned)
                            .collect()
                    })
                    .unwrap_or_default();
                let call_arity = details
                    .get(NodeDetailKey::CALL_ARITY)
                    .and_then(Value::as_object)
                    .map(|calls| {
                        calls
                            .iter()
                            .filter_map(|(name, n)| {
                                Some((name.clone(), crate::models::json_usize(n.as_u64()?)))
                            })
                            .collect()
                    })
                    .unwrap_or_default();
                out.insert(
                    hash,
                    CallableSigInfo {
                        cognitive_complexity: cc,
                        params,
                        call_arity,
                    },
                );
            }
        }
    }
    out
}

/// Scan balanced `(...)` starting at `open_idx`, returning `(close_idx, top_level_comma_slices)`.
fn scan_paren_args(text: &str, open_idx: usize) -> Option<(usize, Vec<&str>)> {
    let mut depth = 0usize;
    let mut bracket_depth = 0usize;
    let mut start = open_idx + 1;
    let mut parts = Vec::new();
    let mut in_str: Option<char> = None;
    let mut escape = false;
    for (offset, ch) in text[open_idx..].char_indices() {
        let abs = open_idx + offset;
        if let Some(q) = in_str {
            let closes = !escape && ch == q;
            escape = !escape && ch == '\\';
            if closes {
                in_str = None;
            }
            continue;
        }
        match ch {
            '"' | '\'' | '`' => in_str = Some(ch),
            '[' | '{' | '<' => bracket_depth += 1,
            ']' | '}' | '>' => bracket_depth = bracket_depth.saturating_sub(1),
            '(' => depth += 1,
            ')' => {
                depth = depth.saturating_sub(1);
                if depth == 0 {
                    if start < abs {
                        parts.push(&text[start..abs]);
                    }
                    return Some((abs, parts));
                }
            }
            ',' if depth == 1 && bracket_depth == 0 => {
                parts.push(&text[start..abs]);
                start = abs + 1;
            }
            _ => {}
        }
    }
    None
}

fn find_call_open_paren(line: &str, callee_name: &str) -> Option<usize> {
    let mut from = 0usize;
    while let Some(found) = line[from..].find(callee_name) {
        let abs = from + found;
        let before_ok = abs == 0
            || !line[..abs]
                .chars()
                .next_back()
                .is_some_and(|c| c.is_alphanumeric() || c == '_');
        let after = &line[abs + callee_name.len()..];
        let trimmed = after.trim_start();
        if before_ok && trimmed.starts_with('(') {
            return Some(abs + callee_name.len() + (after.len() - trimmed.len()));
        }
        from = abs + callee_name.len();
    }
    None
}

fn parse_call_args_on_line(
    source: &str,
    line_1based: usize,
    callee_name: &str,
) -> Option<CallArgs> {
    let line_str = source.lines().nth(line_1based.saturating_sub(1))?;
    let open_idx = find_call_open_paren(line_str, callee_name)?;
    let (_, args) = scan_paren_args(line_str, open_idx)?;
    let mut positional_count = 0usize;
    let mut keyword_names = HashSet::new();
    for arg in args {
        let trimmed = arg.trim();
        if trimmed.is_empty() {
            continue;
        }
        if let Some((lhs, rhs)) = trimmed.split_once('=') {
            let kw = lhs.trim();
            if !rhs.starts_with('=')
                && !lhs.ends_with(['!', '<', '>'])
                && !kw.is_empty()
                && kw.chars().all(|c| c.is_alphanumeric() || c == '_')
            {
                keyword_names.insert(kw.to_owned());
                continue;
            }
        }
        positional_count += 1;
    }
    Some(CallArgs {
        positional_count,
        keyword_names,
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
            || fixes_delegate_argument(nodes, info, call)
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

struct CallSiteReader<'a> {
    conn: &'a Connection,
    index: &'a LintIndexData,
    sources: ArchSourceProvider<'a>,
    cache: BTreeMap<String, Option<String>>,
    verified: VerifiedSourceCache,
}

impl<'a> CallSiteReader<'a> {
    fn new(
        conn: &'a Connection,
        index: &'a LintIndexData,
        sources: ArchSourceProvider<'a>,
    ) -> Self {
        Self {
            conn,
            index,
            sources,
            cache: BTreeMap::new(),
            verified: VerifiedSourceCache::new(),
        }
    }

    fn read_call_args(&mut self, path: &str, line: usize, callee_name: &str) -> Option<CallArgs> {
        let can_read = !matches!(self.sources, ArchSourceProvider::Disk(None));
        let src = self
            .cache
            .entry(path.to_owned())
            .or_insert_with(|| {
                can_read
                    .then(|| {
                        self.sources
                            .read_source(self.conn, &mut self.verified, self.index, path)
                            .ok()
                            .map(|c| c.into_owned())
                    })
                    .flatten()
            })
            .as_deref()?;
        parse_call_args_on_line(src, line, callee_name)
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

/// Whether the wrapper's extracted delegation call passes more arguments than the wrapper receives, so it
/// supplies a fixed value of its own. Forwarding into a delegate's omitted optional parameters fixes nothing.
fn fixes_delegate_argument(
    nodes: &HashMap<i64, IndexedNode>,
    wrapper: &CallableSigInfo,
    call: &IndexedEdge,
) -> bool {
    nodes
        .get(&call.dst_hash)
        .and_then(|callee| wrapper.call_arity.get(&callee.name))
        .is_some_and(|&arity| arity > wrapper.params.len())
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

fn collect_node_call_args(
    index: &LintIndexData,
    nodes: &HashMap<i64, IndexedNode>,
    call_edges: &[&IndexedEdge],
    callee_name: &str,
    reader: &mut CallSiteReader<'_>,
) -> Option<(Vec<CallArgs>, Vec<CallArgs>)> {
    let (mut prod_args, mut test_args) = (Vec::new(), Vec::new());
    for edge in call_edges {
        let parsed = reader.read_call_args(&edge.path, edge.line, callee_name)?;
        if is_test_call(index, nodes, edge) {
            test_args.push(parsed);
        } else {
            prod_args.push(parsed);
        }
    }
    (!prod_args.is_empty() && !test_args.is_empty()).then_some((prod_args, test_args))
}

pub(crate) fn collect_test_only_param_violations(
    conn: &Connection,
    index: &LintIndexData,
    nodes: &HashMap<i64, IndexedNode>,
    edges: &[IndexedEdge],
    cfg: &ArchitectureConfig,
    sources: ArchSourceProvider<'_>,
    violations: &mut Vec<LintViolation>,
) {
    let sig_info = load_callable_sig_info(conn);
    let mut incoming: HashMap<i64, Vec<&IndexedEdge>> = HashMap::new();
    for edge in edges {
        if matches!(edge.kind, EdgeKind::Calls | EdgeKind::PossibleCalls)
            && edge.src_hash != edge.dst_hash
        {
            incoming.entry(edge.dst_hash).or_default().push(edge);
        }
    }
    let mut reader = CallSiteReader::new(conn, index, sources);
    for node in sorted_prod_callables(index, nodes) {
        let Some(info) = sig_info.get(&node.hash).filter(|i| !i.params.is_empty()) else {
            continue;
        };
        let Some(call_edges) = incoming.get(&node.hash) else {
            continue;
        };
        let Some((prod_args, test_args)) =
            collect_node_call_args(index, nodes, call_edges, &node.name, &mut reader)
        else {
            continue;
        };
        for (idx, param_name) in info.params.iter().enumerate() {
            if test_args.iter().any(|a| a.passes(idx, param_name))
                && !prod_args.iter().any(|a| a.passes(idx, param_name))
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
