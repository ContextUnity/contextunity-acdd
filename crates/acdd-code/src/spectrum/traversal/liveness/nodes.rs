//! Node rows of the liveness graph, with `#[cfg(test)]` module context applied.

use super::types::LivenessNode;
use crate::languages::dependency_registry::DependencyRegistry;
use crate::models::{details::NodeDetailFlags, tags::NodeKind, NodeDetailKey};
use crate::store::lattice::LatticeView;
use anyhow::Result;
use std::collections::{HashMap, HashSet};

fn is_under_cfg_test_module(qualname: &str, cfg_test_mods: &HashSet<String>) -> bool {
    if cfg_test_mods.is_empty() {
        return false;
    }
    if cfg_test_mods.contains(qualname) {
        return true;
    }
    for (idx, ch) in qualname.char_indices() {
        if ch == '.' && cfg_test_mods.contains(&qualname[..idx]) {
            return true;
        }
    }
    false
}

pub(super) struct LoadedNodes {
    pub(super) nodes: HashMap<i64, LivenessNode>,
    pub(super) node_names: HashSet<String>,
    pub(super) module_names: HashSet<String>,
}

fn normalize_rust_mod_decl_qualname(qualname: &str, path: &str) -> Option<String> {
    let suffix = if path == "lib.rs" || path.ends_with("/lib.rs") {
        "lib"
    } else if path == "main.rs" || path.ends_with("/main.rs") {
        "main"
    } else {
        return None;
    };
    if let Some(rest) = qualname
        .strip_prefix(suffix)
        .and_then(|s| s.strip_prefix('.'))
    {
        return Some(rest.to_owned());
    }
    let needle = format!(".{suffix}.");
    qualname
        .rsplit_once(&needle)
        .map(|(head, tail)| format!("{head}.{tail}"))
}

fn record_node_row_indexes(
    node: &LivenessNode,
    raw_cfg_test_decls: &mut Vec<(String, String)>,
    non_test_mod_decls: &mut HashSet<String>,
    node_names: &mut HashSet<String>,
    module_names: &mut HashSet<String>,
) {
    if node.kind == "module_declaration" {
        if node.flags.has_cfg_test {
            raw_cfg_test_decls.push((node.qualname.clone(), node.path.clone()));
        } else {
            non_test_mod_decls.insert(node.qualname.clone());
            if let Some(norm) = normalize_rust_mod_decl_qualname(&node.qualname, &node.path) {
                non_test_mod_decls.insert(norm);
            }
        }
    }
    if !matches!(
        NodeKind::parse(&node.kind),
        Some(
            NodeKind::Document
                | NodeKind::Invariant
                | NodeKind::Field
                | NodeKind::Variable
                | NodeKind::Table
                | NodeKind::Component
        )
    ) {
        node_names.insert(node.name.clone());
    }
    if node.kind == "module_declaration"
        || matches!(
            NodeKind::parse(&node.kind),
            Some(NodeKind::Module | NodeKind::Namespace)
        )
    {
        if let Some(tail) = node.qualname.rsplit('.').next().filter(|t| !t.is_empty()) {
            module_names.insert(tail.to_owned());
        }
    }
}

fn mark_cfg_test_module_nodes(
    raw_cfg_test_decls: Vec<(String, String)>,
    non_test_mod_decls: &HashSet<String>,
    nodes: &mut HashMap<i64, LivenessNode>,
) {
    let mut cfg_test_mods: HashSet<String> = HashSet::new();
    for (qn, path) in raw_cfg_test_decls {
        let norm = normalize_rust_mod_decl_qualname(&qn, &path);
        if non_test_mod_decls.contains(&qn)
            || norm
                .as_deref()
                .is_some_and(|n| non_test_mod_decls.contains(n))
        {
            continue;
        }
        cfg_test_mods.insert(qn);
        if let Some(n) = norm {
            cfg_test_mods.insert(n);
        }
    }
    if cfg_test_mods.is_empty() {
        return;
    }
    for node in nodes.values_mut() {
        if !node.is_test_ctx && is_under_cfg_test_module(&node.qualname, &cfg_test_mods) {
            node.mark_test_ctx();
        }
    }
}

pub(super) fn load_liveness_nodes(lattice: &dyn LatticeView) -> Result<LoadedNodes> {
    let mut nodes: HashMap<i64, LivenessNode> = HashMap::new();
    let mut non_test_mod_decls: HashSet<String> = HashSet::new();
    let mut raw_cfg_test_decls: Vec<(String, String)> = Vec::new();
    let mut node_names: HashSet<String> = HashSet::new();
    let mut module_names: HashSet<String> = HashSet::new();

    let mut stmt_rows = lattice.load_liveness_nodes()?;
    for row in stmt_rows.drain(..) {
        let (
            hash,
            id,
            kind,
            name,
            qualname,
            path,
            line,
            end_line,
            base_test,
            generated,
            language,
            details_raw,
        ) = (
            row.hash,
            row.id,
            row.kind,
            row.name,
            row.qualname,
            row.path,
            row.line,
            row.end_line,
            row.base_test,
            row.generated,
            row.language,
            row.details_raw,
        );

        let flags = NodeDetailFlags::from_json(&details_raw);
        let is_test_ctx = base_test || flags.has_cfg_test;
        let (bases_raw, exports_raw) =
            DependencyRegistry::parse_node_bases_and_exports(&details_raw);
        let mut syntax_bits = 0u8;
        if details_raw.contains("\"decorators\"") {
            syntax_bits |= LivenessNode::BIT_HAS_DECORATORS;
        }
        if details_raw.contains(NodeDetailKey::DEFAULT_EXPORT)
            && serde_json::from_str::<serde_json::Value>(&details_raw)
                .ok()
                .and_then(|v| v.get(NodeDetailKey::DEFAULT_EXPORT)?.as_bool())
                .unwrap_or(false)
        {
            syntax_bits |= LivenessNode::BIT_DEFAULT_EXPORT;
        }

        let node = LivenessNode {
            hash,
            id,
            kind,
            name,
            qualname,
            path,
            line,
            end_line,
            is_test_ctx,
            generated,
            language,
            flags,
            bases_raw,
            syntax_bits,
            exports_raw,
        };
        record_node_row_indexes(
            &node,
            &mut raw_cfg_test_decls,
            &mut non_test_mod_decls,
            &mut node_names,
            &mut module_names,
        );
        nodes.insert(hash, node);
    }

    mark_cfg_test_module_nodes(raw_cfg_test_decls, &non_test_mod_decls, &mut nodes);
    Ok(LoadedNodes {
        nodes,
        node_names,
        module_names,
    })
}
