//! Trait implementation tables: inherited defaults, macro-generated impls, and the closed
//! implementor sets `dyn Trait` calls dispatch to.

use super::name_resolution::{
    resolve_type, resolve_visible_macro, RustMemberBuildEnv, RustMemberBuildTables,
};
use crate::languages::dependency_registry::DependencyRegistry;
use crate::linker::rust::forwarding::resolve_qualified_path;
use crate::models::Node;
use hashbrown::{HashMap, HashSet};

pub(super) type TraitImplMap<'a> = HashMap<(&'a str, &'a str, bool), Vec<(&'a Node, &'a Node)>>;
pub(super) type BuiltinTraitImplMap<'a> =
    HashMap<(&'static str, &'a str, bool), Vec<(&'a Node, &'a Node)>>;
pub(super) type ImplReceiverMap<'a> = HashMap<&'a str, (&'a Node, bool, Option<&'a Node>)>;
pub(super) type BuiltinImplReceiverMap<'a> = HashMap<&'a str, (&'static str, &'a Node)>;

/// Completes every impl (including impls on primitive and std receivers) with the trait default
/// bodies it inherits, so those bodies are its members.
pub(super) fn collect_missing_trait_defaults<'a>(
    (impl_receivers, builtin_impl_receivers): (&ImplReceiverMap<'a>, &BuiltinImplReceiverMap<'a>),
    implemented: &HashMap<&str, HashSet<(&str, bool)>>,
    trait_defaults: &HashMap<&'a str, Vec<&'a Node>>,
    (traits, builtin_traits): (&mut TraitImplMap<'a>, &mut BuiltinTraitImplMap<'a>),
) {
    let inherited = |owner_id: &str, trait_node: &Node| {
        let implemented = implemented.get(owner_id);
        trait_defaults
            .get(trait_node.id.as_str())
            .into_iter()
            .flatten()
            .filter_map(move |&method| {
                let associated =
                    method.detail_entry(crate::models::details::NodeDetailKey::IS_STATIC) == true;
                (!implemented
                    .is_some_and(|methods| methods.contains(&(method.name.as_str(), associated))))
                .then_some((method, associated))
            })
    };
    for (owner_id, (receiver, _, trait_node)) in impl_receivers {
        let Some(trait_node) = trait_node else {
            continue;
        };
        for (method, associated) in inherited(owner_id, trait_node) {
            traits
                .entry((receiver.id.as_str(), method.name.as_str(), associated))
                .or_default()
                .push((method, *trait_node));
        }
    }
    for (owner_id, (builtin_key, trait_node)) in builtin_impl_receivers {
        for (method, associated) in inherited(owner_id, trait_node) {
            builtin_traits
                .entry((*builtin_key, method.name.as_str(), associated))
                .or_default()
                .push((method, *trait_node));
        }
    }
}

/// Adds the trait members of macro-generated impls (`my_macro!(Type)` over a body
/// `impl Trait for $ty`) to `traits`; their bodies are opaque, so each implemented trait's
/// `dyn` implementor set (`impl_counts`) becomes unenumerable.
pub(super) fn apply_macro_type_invocations<'a>(
    all: &'a dyn crate::FactsLookup,
    env: &RustMemberBuildEnv<'a, '_>,
    trait_methods: &HashMap<&'a str, Vec<&'a Node>>,
    (traits, impl_counts): (&mut TraitImplMap<'a>, &mut HashMap<&'a str, Option<usize>>),
) {
    let RustMemberBuildEnv {
        tables,
        forwarding,
        dependencies,
        ..
    } = *env;
    let (macro_traits, crate_exported_macros) =
        collect_macro_trait_tables(all, tables, dependencies);
    for facts in all.values_facts() {
        for owner_mod in facts
            .nodes
            .iter()
            .filter(|node| matches!(node.kind.as_str(), "module" | "module_declaration"))
        {
            let Some(invocations) = owner_mod
                .detail_entry(crate::models::details::NodeDetailKey::RUST_MACRO_TYPE_INVOCATIONS)
                .as_array()
            else {
                continue;
            };
            for pair in invocations {
                let Some([macro_raw, target_name]) = pair
                    .as_array()
                    .and_then(|arr| Some([arr.first()?.as_str()?, arr.get(1)?.as_str()?]))
                else {
                    continue;
                };
                let Some(macro_node) = resolve_visible_macro(
                    facts,
                    owner_mod,
                    macro_raw,
                    tables,
                    forwarding,
                    &crate_exported_macros,
                    dependencies,
                ) else {
                    continue;
                };
                let Some(trait_nodes) = macro_traits.get(macro_node.id.as_str()) else {
                    continue;
                };
                for trait_node in trait_nodes {
                    impl_counts.insert(trait_node.id.as_str(), None);
                }
                let Some(receiver) = resolve_type(
                    facts,
                    owner_mod,
                    target_name,
                    tables,
                    forwarding,
                    dependencies,
                )
                .filter(|node| matches!(node.kind.as_str(), "struct" | "enum")) else {
                    continue;
                };
                for &trait_node in trait_nodes {
                    for &method in trait_methods
                        .get(trait_node.id.as_str())
                        .into_iter()
                        .flatten()
                    {
                        let associated = method
                            .detail_entry(crate::models::details::NodeDetailKey::IS_STATIC)
                            == true;
                        traits
                            .entry((receiver.id.as_str(), method.name.as_str(), associated))
                            .or_default()
                            .push((method, trait_node));
                    }
                }
            }
        }
    }
}

type MacroTraitTables<'a> = (
    HashMap<&'a str, Vec<&'a Node>>,
    HashMap<(&'a str, &'a str), Vec<&'a Node>>,
);

fn collect_macro_trait_tables<'a>(
    all: &'a dyn crate::FactsLookup,
    tables: &RustMemberBuildTables<'a>,
    dependencies: &DependencyRegistry,
) -> MacroTraitTables<'a> {
    let mut macro_traits = HashMap::<&'a str, Vec<&'a Node>>::new();
    let mut crate_exported_macros = HashMap::<(&'a str, &'a str), Vec<&'a Node>>::new();
    for node in all
        .values_facts()
        .flat_map(|facts| &facts.nodes)
        .filter(|node| {
            node.language == crate::models::tags::LanguageId::Rust
                && node.kind == crate::models::tags::NodeKind::Macro
        })
    {
        if node.detail_entry(crate::models::details::NodeDetailKey::IS_PUBLIC) == true {
            let crate_root = node
                .path
                .split_once("/src/")
                .map_or("", |(prefix, _)| prefix);
            crate_exported_macros
                .entry((crate_root, node.name.as_str()))
                .or_default()
                .push(node);
        }
        let Some(impl_traits) = node
            .detail_entry(crate::models::details::NodeDetailKey::RUST_MACRO_IMPL_TRAITS)
            .as_array()
        else {
            continue;
        };
        let mod_qual = node.qualname.rsplit_once('.').map_or("", |(q, _)| q);
        for clean in impl_traits.iter().filter_map(serde_json::Value::as_str) {
            let normalized_expr = clean
                .strip_prefix("$crate::")
                .map(|tail| format!("crate::{tail}"))
                .unwrap_or_else(|| clean.to_owned());
            let qual = resolve_qualified_path(
                &node.path,
                mod_qual,
                &normalized_expr,
                dependencies,
                &tables.profile_paths,
            );
            if let Some(candidates) = tables.by_qual.get(qual.as_str()) {
                macro_traits.entry(node.id.as_str()).or_default().extend(
                    candidates
                        .iter()
                        .copied()
                        .filter(|n| n.kind == crate::models::tags::NodeKind::Trait),
                );
            }
        }
    }
    (macro_traits, crate_exported_macros)
}

/// The closed implementor set of each `dyn Trait` method: every workspace body a call can
/// dispatch to (overrides, inherited defaults, impls on primitive and std receivers), sorted.
/// Emptied, so dispatch stays fail-closed (ADR 0010), unless every impl of the trait is
/// syntactic with an enumerated receiver (no macro-generated impl) and their number (not the
/// distinct bodies, which shared defaults merge) stays within the candidate-join bound.
pub(super) fn populate_dynamic_implementors<'a>(
    traits: &TraitImplMap<'a>,
    builtin_traits: &BuiltinTraitImplMap<'a>,
    declarations: &HashMap<(&'a str, &'a str), &'a Node>,
    impl_counts: &HashMap<&'a str, Option<usize>>,
    implementors: &mut HashMap<(&'a str, &'a str), Vec<&'a Node>>,
) {
    let impls = traits
        .iter()
        .map(|((_, member, associated), methods)| (*member, *associated, methods))
        .chain(
            builtin_traits
                .iter()
                .map(|((_, member, associated), methods)| (*member, *associated, methods)),
        );
    for (member, associated, methods) in impls {
        if associated {
            continue;
        }
        for (method, trait_node) in methods {
            let key = (trait_node.id.as_str(), member);
            if declarations.contains_key(&key) {
                implementors.entry(key).or_default().push(method);
            }
        }
    }
    for ((trait_id, _), methods) in implementors.iter_mut() {
        methods.sort_by_key(|method| &method.id);
        methods.dedup_by_key(|method| method.id.as_str());
        let closed = impl_counts
            .get(trait_id)
            .copied()
            .flatten()
            .is_some_and(|count| {
                count <= crate::linker::value_flow::types::MAX_CANDIDATE_BRANCH_JOINS
            });
        if !closed {
            methods.clear();
        }
    }
}
