use crate::spectrum::traversal::dead_tails::DeadTailsNode;
use anyhow::Result;
use rusqlite::Connection;
use serde_json::Value;
use std::collections::{HashMap, HashSet, VecDeque};

pub(crate) fn load_node_signatures(conn: &Connection) -> Result<HashMap<i64, String>> {
    let mut sigs = HashMap::new();
    let mut stmt = conn.prepare(
        "SELECT node_hash, details FROM nodes
         WHERE is_test = 0 AND details != '{}'",
    )?;
    let mut rows = stmt.query([])?;
    while let Some(row) = rows.next()? {
        let (hash, raw): (i64, String) = (row.get(0)?, row.get(1)?);
        let Ok(v) = serde_json::from_str::<Value>(&raw) else {
            continue;
        };
        let mut text = String::new();
        for key in ["signature", "return_type", "alias_target", "receiver_type"] {
            let field = v.get(key);
            if let Some(s) = field.and_then(|f| f.as_str().or_else(|| f["text"].as_str())) {
                text.push_str(s);
                text.push(' ');
            }
        }
        if let Some(params) = v.get("param_types").and_then(Value::as_object) {
            for val in params.values().filter_map(|p| p["text"].as_str()) {
                text.push_str(val);
                text.push(' ');
            }
        }
        if !text.is_empty() {
            sigs.insert(hash, text);
        }
    }
    Ok(sigs)
}

pub(crate) fn is_prod_type_decl(n: &DeadTailsNode) -> bool {
    !n.is_test_ctx && matches!(n.kind.as_str(), "struct" | "enum" | "type" | "trait")
}

fn expand_same_file_type_refs(
    nodes: &HashMap<i64, DeadTailsNode>,
    same_file_refs: &HashMap<i64, Vec<i64>>,
    live_nodes: &mut HashSet<i64>,
) {
    let mut queue: VecDeque<i64> = live_nodes.iter().copied().collect();
    while let Some(src) = queue.pop_front() {
        for &dst in same_file_refs.get(&src).into_iter().flatten() {
            if nodes.get(&dst).is_some_and(is_prod_type_decl) && live_nodes.insert(dst) {
                queue.push_back(dst);
            }
        }
    }
}

fn expand_signature_type_refs_in_file(
    sigs_by_hash: &HashMap<i64, String>,
    type_nodes: &[&DeadTailsNode],
    mut stack: Vec<i64>,
    live_nodes: &mut HashSet<i64>,
) {
    while let Some(src) = stack.pop() {
        let Some(sig) = sigs_by_hash.get(&src) else {
            continue;
        };
        for candidate in type_nodes {
            if !live_nodes.contains(&candidate.hash)
                && sig
                    .split(|c: char| !c.is_ascii_alphanumeric() && c != '_')
                    .any(|tok| tok == candidate.name)
                && live_nodes.insert(candidate.hash)
            {
                stack.push(candidate.hash);
            }
        }
    }
}

pub(crate) fn mark_signature_reachable_types(
    sigs_by_hash: &HashMap<i64, String>,
    nodes: &HashMap<i64, DeadTailsNode>,
    same_file_refs: &HashMap<i64, Vec<i64>>,
    live_nodes: &mut HashSet<i64>,
) {
    expand_same_file_type_refs(nodes, same_file_refs, live_nodes);
    let mut type_nodes_by_path: HashMap<&str, Vec<&DeadTailsNode>> = HashMap::new();
    for node in nodes.values().filter(|n| is_prod_type_decl(n)) {
        type_nodes_by_path
            .entry(node.path.as_str())
            .or_default()
            .push(node);
    }
    let mut live_by_path: HashMap<&str, Vec<i64>> = HashMap::new();
    for &h in live_nodes.iter() {
        if let Some(n) = nodes.get(&h) {
            live_by_path.entry(n.path.as_str()).or_default().push(h);
        }
    }
    for (path, type_nodes) in type_nodes_by_path {
        let stack = live_by_path.get(path).cloned().unwrap_or_default();
        expand_signature_type_refs_in_file(sigs_by_hash, &type_nodes, stack, live_nodes);
    }
}

/// Marks production types named in the signature of any `live` node, in any file, as live (transitively).
pub(crate) fn mark_signature_types_across_files(
    sigs_by_hash: &HashMap<i64, String>,
    nodes: &HashMap<i64, DeadTailsNode>,
    live_nodes: &mut HashSet<i64>,
) {
    let mut types_by_name: HashMap<&str, Vec<i64>> = HashMap::new();
    for node in nodes.values().filter(|n| is_prod_type_decl(n)) {
        types_by_name
            .entry(node.name.as_str())
            .or_default()
            .push(node.hash);
    }
    let mut children: HashMap<&str, Vec<i64>> = HashMap::new();
    for node in nodes
        .values()
        .filter(|n| n.flags.is_public && !n.is_test_ctx)
    {
        if let Some((parent, _)) = node.qualname.rsplit_once('.') {
            children.entry(parent).or_default().push(node.hash);
        }
    }
    let mut stack: Vec<i64> = live_nodes.iter().copied().collect();
    while let Some(src) = stack.pop() {
        if let Some(owner) = nodes.get(&src) {
            stack.extend(children.get(owner.qualname.as_str()).into_iter().flatten());
        }
        let Some(sig) = sigs_by_hash.get(&src) else {
            continue;
        };
        for tok in sig.split(|c: char| !c.is_ascii_alphanumeric() && c != '_') {
            for &hash in types_by_name.get(tok).into_iter().flatten() {
                if live_nodes.insert(hash) {
                    stack.push(hash);
                }
            }
        }
    }
}
