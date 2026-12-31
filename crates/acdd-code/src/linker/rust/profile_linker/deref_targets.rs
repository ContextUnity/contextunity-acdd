//! Deref-trait target resolution for Rust member tables.

use super::name_resolution::{resolve_type, RustMemberBuildEnv, RUST_ALIAS_DEPTH};

use crate::models::{Facts, Node};
use hashbrown::{HashMap, HashSet};
use rayon::prelude::*;

fn resolve_deref_impl_target<'a>(
    facts: &'a Facts,
    module: &'a Node,
    owner: &'a Node,
    env: &RustMemberBuildEnv<'a, '_>,
) -> Option<(&'a Node, Option<&'a Node>)> {
    let RustMemberBuildEnv {
        tables,
        interner,
        flows,
        forwarding,
        dependencies,
    } = *env;
    let (trait_name, absolute_trait) = resolve_deref_trait_name(facts, module, owner)?;
    let receiver = owner
        .receiver_type_text()
        .and_then(|name| resolve_type(facts, owner, name, tables, forwarding, dependencies))
        .filter(|node| {
            node.kind == crate::models::tags::NodeKind::Struct
                && node.detail_entry(crate::models::details::NodeDetailKey::DEREF_UNPROVEN) != true
        })?;
    let head = trait_name.split("::").next().unwrap_or_default();
    let shadowed = forwarding
        .visible_bindings(module, &module.qualname)
        .any(|(name, _)| name == head)
        || facts
            .nodes
            .iter()
            .any(|node| node.qualname == format!("{}.{}", module.qualname, head))
        || facts.references.iter().any(|reference| {
            reference.kind == "imports"
                && reference.alias.as_deref() == Some(head)
                && (reference.source == module.id || reference.source == owner.id)
        });
    if !((!shadowed || absolute_trait)
        && owner.detail_entry(crate::models::details::NodeDetailKey::GENERIC_IMPL) != true
        && owner.detail_entry(crate::models::details::NodeDetailKey::DEREF_UNPROVEN) != true)
    {
        return Some((receiver, None));
    }
    let targets: Vec<_> = facts
        .edges
        .iter()
        .filter(|edge| edge.kind == "contains" && edge.src == owner.id)
        .filter_map(|edge| tables.by_id.get(edge.dst.as_str()).copied())
        .filter(|node| node.kind == crate::models::tags::NodeKind::Type && node.name == "Target")
        .collect();
    let [target] = targets.as_slice() else {
        return Some((receiver, None));
    };
    let alias =
        if target.detail_entry(crate::models::details::NodeDetailKey::DEREF_UNPROVEN) == true {
            None
        } else if let Some(flows) = flows {
            let state = interner
                .lookup_symbol(&target.id)
                .and_then(|target_id| flows.get(&target_id).copied());
            match state {
                Some(crate::semantic::typed_facts::FlowState::Valid { facts, .. }) => {
                    facts.alias_type.clone()
                }
                _ => None,
            }
        } else {
            // allow-discard: corrupt/absent value flow yields None
            crate::semantic::types::model::ValueFlowFacts::deserialize_for_scope(
                target.detail_entry(crate::models::details::NodeDetailKey::VALUE_FLOW),
                false,
            )
            .ok()
            .and_then(|facts| facts.alias_type.clone())
        };
    let resolved = match alias {
        Some(crate::semantic::types::primitives::TypeExpr::Named { name }) => {
            resolve_type(facts, target, &name, tables, forwarding, dependencies).filter(|node| {
                node.kind == crate::models::tags::NodeKind::Struct
                    && node.detail_entry(crate::models::details::NodeDetailKey::DEREF_UNPROVEN)
                        != true
            })
        }
        _ => None,
    };
    Some((receiver, resolved))
}

fn resolve_deref_trait_name<'a>(
    facts: &'a Facts,
    module: &Node,
    owner: &'a Node,
) -> Option<(&'a str, bool)> {
    let trait_name = owner.impl_trait_text()?;
    let absolute_trait = trait_name.starts_with("::");
    let bare_trait_name = !trait_name.contains("::");
    let trait_name = trait_name.trim_start_matches("::");
    if matches!(trait_name, "std::ops::Deref" | "core::ops::Deref") {
        return Some((trait_name, absolute_trait));
    }
    if !bare_trait_name {
        return None;
    }
    let imports: Vec<_> = facts
        .references
        .iter()
        .filter(|reference| {
            reference.kind == "imports"
                && reference.alias.as_deref() == Some(trait_name)
                && (reference.source == module.id || reference.source == owner.id)
        })
        .collect();
    let [import] = imports.as_slice() else {
        return None;
    };
    if facts
        .nodes
        .iter()
        .any(|node| node.qualname == format!("{}.{}", module.qualname, trait_name))
    {
        return None;
    }
    let target = import.module.as_deref().unwrap_or(&import.expression);
    let abs = target.starts_with("::");
    let target = target.trim_start_matches("::");
    matches!(target, "std::ops::Deref" | "core::ops::Deref").then_some((target, abs))
}

pub(super) fn resolve_deref_targets<'a>(
    all: &'a (dyn crate::FactsLookup + Sync),
    env: &RustMemberBuildEnv<'a, '_>,
) -> HashMap<&'a str, &'a Node> {
    let files: Vec<_> = all.values_facts().collect();
    let found: Vec<_> = files
        .par_iter()
        .flat_map_iter(|facts| {
            let module = facts.nodes.iter().find(|node| {
                node.kind == crate::models::tags::NodeKind::Module
                    && node.language == crate::models::tags::LanguageId::Rust
            });
            module.into_iter().flat_map(move |module| {
                (facts.nodes.iter())
                    .filter(|node| node.kind == crate::models::tags::NodeKind::Impl)
                    .filter_map(move |owner| resolve_deref_impl_target(facts, module, owner, env))
            })
        })
        .collect();
    let mut deref_candidates = HashMap::<&str, Option<&Node>>::new();
    for (receiver, target) in found {
        deref_candidates
            .entry(receiver.id.as_str())
            .and_modify(|candidate| *candidate = None)
            .or_insert(target);
    }
    let mut targets: HashMap<&str, &Node> = deref_candidates
        .into_iter()
        .filter_map(|(receiver, target)| target.map(|target| (receiver, target)))
        .collect();
    let invalid: Vec<_> = targets
        .keys()
        .copied()
        .filter(|receiver| {
            let mut seen = HashSet::new();
            let mut current = *receiver;
            for _ in 0..RUST_ALIAS_DEPTH {
                if !seen.insert(current) {
                    return true;
                }
                let Some(target) = targets.get(current) else {
                    return false;
                };
                current = target.id.as_str();
            }
            true
        })
        .collect();
    for receiver in invalid {
        targets.remove(receiver);
    }
    targets
}
