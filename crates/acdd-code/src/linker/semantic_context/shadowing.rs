//! Shadowing of value names by local bindings during symbol resolution.

use crate::languages;
use crate::linker::profile::ProfileLinker;
use crate::linker::value_flow::SymbolRole;
use crate::models::Node;

pub(super) fn scope_nodes_shadow_value<'a>(
    owner: &'a Node,
    raw_name: &str,
    head: &str,
    role: SymbolRole,
    scope_nodes: Option<&Vec<&'a Node>>,
) -> bool {
    let value_shadows_role = languages::by_id(owner.language.as_str())
        .is_none_or(|profile| profile.linker().value_shadows_role(raw_name, role));
    value_shadows_role
        && scope_nodes.is_some_and(|nodes| {
            nodes
                .iter()
                .filter(|node| node.path == owner.path)
                .any(|node| node.binding_names().any(|name| name == head))
        })
}
