//! `handles` edges from manifest-declared entrypoint registrations to their unique callable.

use crate::models::{compact_graph::CompactGraph as Graph, Node};
use hashbrown::{HashMap, HashSet};
use std::collections::BTreeMap;

pub(in crate::linker) fn manifest_entrypoint_edges(
    all: &dyn crate::FactsLookup,
    owners: Option<&std::collections::BTreeSet<String>>,
    graph: &mut Graph,
) {
    let mut candidates: BTreeMap<(String, String), Vec<&Node>> = BTreeMap::new();
    for node in all.values_facts().flat_map(|file| &file.nodes) {
        if node.kind != crate::models::tags::NodeKind::MainRegistration {
            continue;
        }
        let Some(origin) = node
            .detail_entry(crate::models::details::NodeDetailKey::MANIFEST_ORIGIN)
            .as_str()
        else {
            continue;
        };
        let Some(name) = node
            .detail_entry(crate::models::details::NodeDetailKey::MANIFEST_NAME)
            .as_str()
        else {
            continue;
        };
        candidates
            .entry((origin.to_owned(), name.to_owned()))
            .or_default()
            .push(node);
    }
    let mut exact_calls: HashMap<&str, HashSet<&str>> = HashMap::new();
    for edge in &graph.edges {
        if edge.kind.as_str() == "calls" && edge.confidence.as_str() == "exact" {
            exact_calls
                .entry(edge.src.as_ref())
                .or_default()
                .insert(edge.dst.as_ref());
        }
    }
    let mut resolved = Vec::new();
    for registrations in candidates.values().filter(|nodes| nodes.len() == 1) {
        let registration = registrations[0];
        if owners.is_some_and(|owners| !owners.contains(&registration.path)) {
            continue;
        }
        let Some(file) = all.get_facts(&registration.path) else {
            continue;
        };
        let Some(module) = file
            .nodes
            .iter()
            .find(|node| node.kind == crate::models::tags::NodeKind::Module)
        else {
            continue;
        };
        let targets: Vec<&Node> = if let Some(callable) = registration
            .detail_entry(crate::models::details::NodeDetailKey::CALLABLE)
            .as_str()
        {
            if registration.detail_entry(crate::models::details::NodeDetailKey::DIRECT_MODULE)
                != true
            {
                continue;
            }
            let qualified = format!("{}.{}", module.qualname, callable);
            if module.rebinding_names().any(|name| name == callable)
                || file.nodes.iter().any(|node| {
                    node.kind != crate::models::tags::NodeKind::Function
                        && node.qualname == qualified
                })
                || file.references.iter().any(|reference| {
                    reference.source == module.id
                        && reference.kind == "imports"
                        && reference.alias.as_deref() == Some(callable)
                })
            {
                continue;
            }
            file.nodes
                .iter()
                .filter(|node| {
                    node.kind == crate::models::tags::NodeKind::Function
                        && node.qualname == qualified
                })
                .collect()
        } else {
            file.nodes
                .iter()
                .filter(|node| {
                    node.kind == crate::models::tags::NodeKind::Function
                        && exact_calls
                            .get(module.id.as_str())
                            .is_some_and(|calls| calls.contains(node.id.as_str()))
                })
                .collect()
        };
        if targets.len() != 1 {
            continue;
        }
        resolved.push((
            registration.path.as_str(),
            registration.id.as_str(),
            targets[0].id.as_str(),
        ));
    }
    drop(exact_calls);
    for (path, src, dst) in resolved {
        graph.push_edge(
            path,
            src,
            dst,
            crate::models::tags::EdgeKind::Handles,
            1,
            "manifest entrypoint",
        );
    }
}
