//! Workspace component ownership graph: one component per top-level directory, owned by its
//! lexicographically first module, assigned to extracted typed facts by full and delta builds.

use crate::models::{Edge, Node};
use crate::semantic::typed_facts::TypedFacts;
use serde_json::Value;
use std::collections::{BTreeMap, BTreeSet};

/// Assigns the full-build component ownership graph to extracted typed facts.
///
/// Replaces existing component nodes and edges using the same deterministic
/// owner selection as a filesystem full build. Returns component owner paths.
pub fn components(facts: &mut BTreeMap<String, TypedFacts>) -> BTreeSet<String> {
    let owners = component_owners(facts.iter().filter_map(|(path, f)| {
        f.nodes
            .iter()
            .any(|n| n.kind == crate::models::tags::NodeKind::Module)
            .then_some(path.as_str())
    }));
    assign_components(facts, &owners);
    owners.into_values().collect()
}

pub(super) fn component_owners<'a>(
    paths: impl Iterator<Item = &'a str>,
) -> BTreeMap<String, String> {
    let mut owners: BTreeMap<String, String> = BTreeMap::new();
    for path in paths {
        let root = path.split_once('/').map_or(".", |(root, _)| root);
        owners
            .entry(root.to_owned())
            .and_modify(|owner| {
                if path < owner.as_str() {
                    *owner = path.to_owned();
                }
            })
            .or_insert_with(|| path.to_owned());
    }
    owners
}

pub(super) fn assign_file_component(
    path: &str,
    f: &mut TypedFacts,
    owners: Option<&BTreeMap<String, String>>,
) {
    f.facts
        .retain_nodes(|n| n.kind != crate::models::tags::NodeKind::Component);
    f.edges.retain(|e| !e.src.starts_with("component:"));
    if !f
        .nodes
        .iter()
        .any(|n| n.kind == crate::models::tags::NodeKind::Module)
    {
        return;
    }
    let root = path.split_once('/').map_or(".", |(root, _)| root);
    let id = format!("component:{root}");
    if owners.is_some_and(|owners| owners.get(root).map(String::as_str) == Some(path)) {
        f.nodes.push(Node {
            native_semantic: None,
            id: id.clone(),
            kind: crate::models::tags::NodeKind::Component,
            name: root.into(),
            qualname: root.into(),
            path: root.into(),
            line: 1,
            end_line: 1,
            is_test: false,
            language: crate::models::tags::LanguageId::Workspace,
            generated: false,
            details: Value::Null,
        });
    }
    f.edges.push(Edge {
        src: id,
        dst: format!("module:{path}"),
        kind: "contains".into(),
        path: path.to_owned(),
        line: 1,
        evidence: "component ownership".into(),
        confidence: "exact".into(),
        in_loop: false,
    });
}

pub(super) fn assign_components(
    facts: &mut BTreeMap<String, TypedFacts>,
    owners: &BTreeMap<String, String>,
) {
    for (path, f) in facts {
        assign_file_component(path, f, Some(owners));
    }
}
