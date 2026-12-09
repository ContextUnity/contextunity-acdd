//! Language-agnostic universal design-depth evaluators (`pass_through` and `test_only_param`).

use super::super::types::{
    ArchSourceProvider, IndexedEdge, IndexedNode, LintIndexData, LintViolation,
};
use super::common::{
    is_node_excluded, is_source_language, push_violation, RULE_PASS_THROUGH, RULE_TEST_ONLY_PARAM,
};
use crate::db::source::VerifiedSourceCache;
use acdd_core::lint::DesignDepthConfig;
use rusqlite::Connection;
use serde_json::Value;
use std::collections::{BTreeMap, HashMap, HashSet};

struct CallableSigInfo {
    cognitive_complexity: usize,
    params: Vec<String>,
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
                    .unwrap_or(0) as usize;
                let params = details
                    .get("signature")
                    .and_then(Value::as_str)
                    .map(extract_param_names_from_signature)
                    .unwrap_or_default();
                out.insert(
                    hash,
                    CallableSigInfo {
                        cognitive_complexity: cc,
                        params,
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
            escape = !escape && ch == '\\';
            if !escape && ch == q {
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

fn extract_param_names_from_signature(sig: &str) -> Vec<String> {
    let Some(open) = sig.find('(') else {
        return Vec::new();
    };
    let Some((_, args)) = scan_paren_args(sig, open) else {
        return Vec::new();
    };
    args.into_iter()
        .filter_map(|raw| {
            let head = raw.trim().split([':', '=']).next()?.trim();
            let ident = head
                .trim_start_matches(['*', '&'])
                .split_whitespace()
                .last()?
                .trim_end_matches('?');
            (!ident.is_empty() && !matches!(ident, "self" | "cls" | "this"))
                .then(|| ident.to_owned())
        })
        .collect()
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
    cfg: &DesignDepthConfig,
    violations: &mut Vec<LintViolation>,
) {
    let sig_info = load_callable_sig_info(conn);
    let mut outbound_calls: HashMap<i64, HashSet<i64>> = HashMap::new();
    for edge in edges {
        if matches!(edge.kind.as_str(), "calls" | "possible_calls")
            && edge.src_hash != edge.dst_hash
        {
            outbound_calls
                .entry(edge.src_hash)
                .or_default()
                .insert(edge.dst_hash);
        }
    }
    for node in sorted_prod_callables(index, nodes) {
        if node.impl_trait.is_some()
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
        if span > cfg.pass_through_max_lines
            || info.cognitive_complexity > 0
            || info.params.is_empty()
            || callees.len() != 1
        {
            continue;
        }
        push_violation(
            violations,
            cfg,
            RULE_PASS_THROUGH,
            (node.path.clone(), Some(node.line), Some(node.id.clone()), None),
            format!("pass-through callable '{}' forwards parameters in {span} lines with a single delegation call", node.qualname),
            "Inline the pass-through wrapper into callers or deepen it with meaningful domain logic.",
        );
    }
}

struct CallSiteReader<'a> {
    conn: &'a Connection,
    sources: ArchSourceProvider<'a>,
    cache: BTreeMap<String, Option<String>>,
    verified: VerifiedSourceCache,
}

impl<'a> CallSiteReader<'a> {
    fn new(conn: &'a Connection, sources: ArchSourceProvider<'a>) -> Self {
        Self {
            conn,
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
                            .read_source(self.conn, &mut self.verified, path)
                            .ok()
                            .map(|c| c.into_owned())
                    })
                    .flatten()
            })
            .as_deref()?;
        parse_call_args_on_line(src, line, callee_name)
    }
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
        let is_test = index.is_test_location(&edge.path, edge.line)
            || nodes.get(&edge.src_hash).is_some_and(|s| s.is_test);
        let parsed = reader.read_call_args(&edge.path, edge.line, callee_name)?;
        if is_test {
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
    cfg: &DesignDepthConfig,
    sources: ArchSourceProvider<'_>,
    violations: &mut Vec<LintViolation>,
) {
    let sig_info = load_callable_sig_info(conn);
    let mut incoming: HashMap<i64, Vec<&IndexedEdge>> = HashMap::new();
    for edge in edges {
        if matches!(edge.kind.as_str(), "calls" | "possible_calls")
            && edge.src_hash != edge.dst_hash
        {
            incoming.entry(edge.dst_hash).or_default().push(edge);
        }
    }
    let mut reader = CallSiteReader::new(conn, sources);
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
                    RULE_TEST_ONLY_PARAM,
                    (node.path.clone(), Some(node.line), Some(node.id.clone()), Some(param_name.clone())),
                    format!("parameter '{param_name}' on production callable '{}' is only ever passed from test callers", node.qualname),
                    "Remove the test-only parameter or inject the test seam through an explicit production dependency/trait.",
                );
            }
        }
    }
}
