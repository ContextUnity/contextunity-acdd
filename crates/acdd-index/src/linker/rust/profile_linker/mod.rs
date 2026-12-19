use crate::interner::{LinkerInterner, SymbolId};
use crate::languages::{
    dependency_registry::DependencyRegistry,
    profile::member_index::{LanguageMemberIndex, LanguageMemberResult},
};
use crate::models::{Facts, Node};
use crate::semantic::types::primitives::TypeExpr;
use hashbrown::{HashMap, HashSet};

use super::forwarding::{resolve_qualified_path, RustForwarding};

mod deref_targets;
mod name_resolution;
mod trait_visibility;
use deref_targets::resolve_deref_targets;
pub(super) use name_resolution::required_full_facts;
use name_resolution::{
    resolve_type, resolve_visible_macro, RustMemberBuildEnv, RustMemberBuildTables,
    RUST_ALIAS_DEPTH,
};
use trait_visibility::collect_file_visible_traits;

#[derive(Hash)]
struct MemberLookup<'a>(&'a str, &'a str, bool);
impl hashbrown::Equivalent<(&str, &str, bool)> for MemberLookup<'_> {
    fn equivalent(&self, key: &(&str, &str, bool)) -> bool {
        self.0 == key.0 && self.1 == key.1 && self.2 == key.2
    }
}
#[derive(Hash)]
struct TraitLookup<'a>(&'a str, &'a str, bool, &'a str);
impl hashbrown::Equivalent<(&str, &str, bool, &str)> for TraitLookup<'_> {
    fn equivalent(&self, key: &(&str, &str, bool, &str)) -> bool {
        self.0 == key.0 && self.1 == key.1 && self.2 == key.2 && self.3 == key.3
    }
}
#[derive(Hash)]
struct DynamicLookup<'a>(&'a str, &'a str);
impl hashbrown::Equivalent<(&str, &str)> for DynamicLookup<'_> {
    fn equivalent(&self, key: &(&str, &str)) -> bool {
        self.0 == key.0 && self.1 == key.1
    }
}

type TraitImplMap<'a> = HashMap<(&'a str, &'a str, bool), Vec<(&'a Node, &'a Node)>>;

type BuiltinTraitLookup<'a> = (&'static str, &'a str, bool, &'a str);
type BuiltinTraitImplMap<'a> = HashMap<(&'static str, &'a str, bool), Vec<(&'a Node, &'a Node)>>;

pub(crate) struct RustMembers<'a> {
    deref_targets: HashMap<&'a str, &'a Node>,
    inherent: HashMap<(&'a str, &'a str, bool), Vec<&'a Node>>,
    trait_members: HashMap<(&'a str, &'a str, bool, &'a str), Vec<&'a Node>>,
    builtin_trait_members: HashMap<BuiltinTraitLookup<'a>, Vec<&'a Node>>,
    receivers_by_method: HashMap<&'a str, &'a Node>,
    dynamic_declarations: HashMap<(&'a str, &'a str), &'a Node>,
    trait_associated: HashMap<(&'a str, &'a str), &'a Node>,
    dynamic_implementors: HashMap<(&'a str, &'a str), Vec<&'a Node>>,
    display_impls: HashSet<&'a str>,
}

fn builtin_receiver_key(annotation: &TypeExpr) -> Option<&'static str> {
    let base = match annotation {
        TypeExpr::Applied { base, .. } if base == "[]" => return Some("Slice"),
        TypeExpr::Path { segments, .. } => segments.last()?.as_str(),
        _ => return None,
    };
    match base {
        "str" => Some("str"),
        "bool" => Some("bool"),
        "char" => Some("char"),
        "u8" => Some("u8"),
        "u16" => Some("u16"),
        "u32" => Some("u32"),
        "u64" => Some("u64"),
        "u128" => Some("u128"),
        "usize" => Some("usize"),
        "i8" => Some("i8"),
        "i16" => Some("i16"),
        "i32" => Some("i32"),
        "i64" => Some("i64"),
        "i128" => Some("i128"),
        "isize" => Some("isize"),
        "f32" => Some("f32"),
        "f64" => Some("f64"),
        "Vec" => Some("Vec"),
        "String" => Some("String"),
        "Option" => Some("Option"),
        "Result" => Some("Result"),
        "Box" => Some("Box"),
        "Arc" => Some("Arc"),
        "Rc" => Some("Rc"),
        "Cow" => Some("Cow"),
        "HashMap" => Some("HashMap"),
        "HashSet" => Some("HashSet"),
        "BTreeMap" => Some("BTreeMap"),
        "BTreeSet" => Some("BTreeSet"),
        "VecDeque" => Some("VecDeque"),
        "Path" => Some("Path"),
        "PathBuf" => Some("PathBuf"),
        _ => None,
    }
}

fn collect_rust_member_tables<'a>(all: &'a dyn crate::FactsLookup) -> RustMemberBuildTables<'a> {
    let profile_paths: Vec<&str> = all.iter_facts().map(|(path, _)| path).collect();
    let mut by_qual = HashMap::<&str, Vec<&Node>>::new();
    let mut by_id = HashMap::<&str, &Node>::new();
    let mut modules_by_ns = HashMap::<&str, Vec<&Node>>::new();
    let mut traits_by_parent_qual = HashMap::<&str, Vec<&Node>>::new();
    for node in all
        .values_facts()
        .flat_map(|facts| &facts.nodes)
        .filter(|node| node.language == crate::models::tags::LanguageId::Rust)
    {
        by_qual.entry(&node.qualname).or_default().push(node);
        by_id.insert(node.id.as_str(), node);
        if node.kind == crate::models::tags::NodeKind::Module {
            modules_by_ns.entry(&node.qualname).or_default().push(node);
            let stripped = node
                .qualname
                .strip_suffix(".lib")
                .or_else(|| node.qualname.strip_suffix(".main"))
                .or_else(|| node.qualname.strip_suffix(".mod"));
            if let Some(stripped) = stripped {
                modules_by_ns.entry(stripped).or_default().push(node);
            }
        } else if node.kind == crate::models::tags::NodeKind::Trait {
            if let Some((parent_qual, _)) = node.qualname.rsplit_once('.') {
                traits_by_parent_qual
                    .entry(parent_qual)
                    .or_default()
                    .push(node);
            }
        }
    }
    RustMemberBuildTables {
        by_qual,
        by_id,
        modules_by_ns,
        traits_by_parent_qual,
        profile_paths,
    }
}

type ImplReceiverMap<'a> = HashMap<&'a str, (&'a Node, bool, Option<&'a Node>)>;
type BuiltinImplReceiverMap<'a> = HashMap<&'a str, (&'static str, &'a Node)>;

fn collect_trait_decl_tables<'a>(
    all: &'a dyn crate::FactsLookup,
    tables: &RustMemberBuildTables<'a>,
    index: &mut RustMembers<'a>,
    trait_defaults: &mut HashMap<&'a str, Vec<&'a Node>>,
    trait_methods: &mut HashMap<&'a str, Vec<&'a Node>>,
) {
    for facts in all.values_facts() {
        for edge in facts.edges.iter().filter(|edge| edge.kind == "contains") {
            let (Some(owner), Some(method)) = (
                tables.by_id.get(edge.src.as_str()),
                tables.by_id.get(edge.dst.as_str()),
            ) else {
                continue;
            };
            if owner.kind != crate::models::tags::NodeKind::Trait
                || method.kind != crate::models::tags::NodeKind::Method
            {
                continue;
            }
            if method.detail_entry(crate::models::details::NodeDetailKey::UNPROVEN_BOUNDS) != true {
                trait_methods
                    .entry(owner.id.as_str())
                    .or_default()
                    .push(method);
                if method.detail_entry(crate::models::details::NodeDetailKey::TRAIT_DEFAULT) == true
                {
                    trait_defaults
                        .entry(owner.id.as_str())
                        .or_default()
                        .push(method);
                }
            }
            if method.detail_entry(crate::models::details::NodeDetailKey::IS_STATIC) == true {
                index
                    .trait_associated
                    .insert((owner.id.as_str(), method.name.as_str()), method);
            } else {
                index
                    .dynamic_declarations
                    .insert((owner.id.as_str(), method.name.as_str()), method);
            }
        }
    }
}

fn collect_file_impl_receivers<'a>(
    facts: &'a Facts,
    tables: &RustMemberBuildTables<'a>,
    forwarding: &RustForwarding<'a>,
    dependencies: &DependencyRegistry,
    index: &mut RustMembers<'a>,
) -> (ImplReceiverMap<'a>, BuiltinImplReceiverMap<'a>) {
    let mut impl_receivers = HashMap::new();
    let mut builtin_impl_receivers = HashMap::new();
    for owner in facts.nodes.iter().filter(|node| {
        node.kind == crate::models::tags::NodeKind::Impl
            && (node.detail_entry(crate::models::details::NodeDetailKey::GENERIC_IMPL) != true
                || node.detail_entry(crate::models::details::NodeDetailKey::UNIFORM_GENERIC_IMPL)
                    == true)
    }) {
        let receiver = owner.receiver_type();
        let local_receiver = receiver
            .as_ref()
            .and_then(|annotation| {
                let TypeExpr::Path {
                    segments,
                    reference: false,
                    ..
                } = &annotation.expr
                else {
                    return None;
                };
                let uniform = owner
                    .detail_entry(crate::models::details::NodeDetailKey::UNIFORM_GENERIC_IMPL)
                    == true;
                if !uniform && super::linker_impl::typing::has_generic_args(&annotation.expr) {
                    return None;
                }
                resolve_type(
                    facts,
                    owner,
                    &segments.join("::"),
                    tables,
                    forwarding,
                    dependencies,
                )
            })
            .filter(|node| matches!(node.kind.as_str(), "struct" | "enum"));
        let impl_trait = owner.type_annotation(crate::models::details::NodeDetailKey::IMPL_TRAIT);
        let trait_path = impl_trait.as_ref().and_then(|a| match &a.expr {
            crate::semantic::types::primitives::TypeExpr::Path { segments, .. } => {
                Some(segments.iter().map(String::as_str).collect::<Vec<_>>())
            }
            _ => None,
        });
        let trait_node = trait_path.as_deref().and_then(|segments| {
            resolve_type(
                facts,
                owner,
                &segments.join("::"),
                tables,
                forwarding,
                dependencies,
            )
            .filter(|node| node.kind == crate::models::tags::NodeKind::Trait)
        });
        let Some(receiver) = local_receiver else {
            if let (Some(builtin_key), Some(trait_node)) = (
                receiver
                    .as_ref()
                    .and_then(|a| builtin_receiver_key(&a.expr)),
                trait_node,
            ) {
                builtin_impl_receivers.insert(owner.id.as_str(), (builtin_key, trait_node));
            }
            continue;
        };
        if trait_path
            .as_deref()
            .is_some_and(|path| matches!(path.last(), Some(&("Display" | "ToString"))))
        {
            index.display_impls.insert(receiver.id.as_str());
        }
        let prelude_default = matches!(
            trait_path.as_deref(),
            Some(["Default"] | ["std" | "core", "default", "Default"])
        );
        let has_impl_trait = impl_trait.is_some() && !prelude_default;
        impl_receivers.insert(owner.id.as_str(), (receiver, has_impl_trait, trait_node));
    }
    (impl_receivers, builtin_impl_receivers)
}

fn is_rust_member_pair(owner: &Node, method: &Node) -> bool {
    match owner.kind {
        crate::models::tags::NodeKind::Impl => {
            matches!(method.kind.as_str(), "method" | "constant" | "type")
        }
        crate::models::tags::NodeKind::Struct | crate::models::tags::NodeKind::Enum => {
            matches!(method.kind.as_str(), "method" | "constant")
        }
        crate::models::tags::NodeKind::Trait => {
            method.kind == crate::models::tags::NodeKind::Method
        }
        _ => false,
    }
}

fn collect_file_impl_members<'a>(
    facts: &'a Facts,
    tables: &RustMemberBuildTables<'a>,
    (impl_receivers, builtin_impl_receivers): (&ImplReceiverMap<'a>, &BuiltinImplReceiverMap<'a>),
    trait_defaults: &HashMap<&'a str, Vec<&'a Node>>,
    index: &mut RustMembers<'a>,
    traits: &mut TraitImplMap<'a>,
    builtin_traits: &mut BuiltinTraitImplMap<'a>,
) -> Vec<(&'a Node, &'a Node, &'a Node, bool)> {
    let mut unproven_deref_members = Vec::new();
    let mut implemented = HashMap::<&str, HashSet<(&str, bool)>>::new();
    for edge in facts.edges.iter().filter(|edge| edge.kind == "contains") {
        let (Some(owner), Some(method)) = (
            tables.by_id.get(edge.src.as_str()),
            tables.by_id.get(edge.dst.as_str()),
        ) else {
            continue;
        };
        if !is_rust_member_pair(owner, method) {
            continue;
        }
        let associated = matches!(method.kind.as_str(), "constant" | "type")
            || method.detail_entry(crate::models::details::NodeDetailKey::IS_STATIC) == true;
        let (receiver, has_impl_trait, trait_node) = if owner.kind
            == crate::models::tags::NodeKind::Trait
        {
            index.receivers_by_method.insert(&method.id, *owner);
            continue;
        } else if owner.kind == crate::models::tags::NodeKind::Impl {
            if let Some(&(builtin_key, trait_node)) = builtin_impl_receivers.get(owner.id.as_str())
            {
                builtin_traits
                    .entry((builtin_key, method.name.as_str(), associated))
                    .or_default()
                    .push((method, trait_node));
                continue;
            }
            let Some(&impl_receiver) = impl_receivers.get(owner.id.as_str()) else {
                continue;
            };
            impl_receiver
        } else {
            (*owner, false, None)
        };
        index.receivers_by_method.insert(&method.id, receiver);
        let key = (receiver.id.as_str(), method.name.as_str(), associated);
        let skipped_unproven =
            method.detail_entry(crate::models::details::NodeDetailKey::UNPROVEN_BOUNDS) == true
                && handle_unproven_bounds_member(
                    (
                        owner,
                        receiver,
                        *method,
                        has_impl_trait,
                        trait_node,
                        associated,
                    ),
                    index,
                    &mut unproven_deref_members,
                );
        if skipped_unproven || (has_impl_trait && trait_node.is_none()) {
            continue;
        }
        implemented
            .entry(owner.id.as_str())
            .or_default()
            .insert((method.name.as_str(), associated));
        match trait_node {
            Some(trait_node) => traits.entry(key).or_default().push((method, trait_node)),
            None => index.inherent.entry(key).or_default().push(method),
        }
    }
    collect_missing_trait_defaults(impl_receivers, &implemented, trait_defaults, traits);
    unproven_deref_members
}

fn handle_unproven_bounds_member<'a>(
    (owner, receiver, method, has_impl_trait, trait_node, associated): (
        &'a Node,
        &'a Node,
        &'a Node,
        bool,
        Option<&'a Node>,
        bool,
    ),
    index: &mut RustMembers<'a>,
    unproven_deref_members: &mut Vec<(&'a Node, &'a Node, &'a Node, bool)>,
) -> bool {
    if index.deref_targets.contains_key(receiver.id.as_str()) {
        match trait_node {
            Some(trait_node) => {
                unproven_deref_members.push((receiver, method, trait_node, associated));
            }
            None if !has_impl_trait => {
                let key = (receiver.id.as_str(), method.name.as_str(), associated);
                index.inherent.entry(key).or_default();
            }
            None => {}
        }
        return true;
    }
    has_impl_trait
        || owner.detail_entry(crate::models::details::NodeDetailKey::GENERIC_IMPL) == true
}

fn collect_missing_trait_defaults<'a>(
    impl_receivers: &ImplReceiverMap<'a>,
    implemented: &HashMap<&str, HashSet<(&str, bool)>>,
    trait_defaults: &HashMap<&'a str, Vec<&'a Node>>,
    traits: &mut TraitImplMap<'a>,
) {
    for (owner_id, (receiver, _, trait_node)) in impl_receivers {
        let Some(trait_node) = trait_node else {
            continue;
        };
        let implemented = implemented.get(owner_id);
        for method in trait_defaults
            .get(trait_node.id.as_str())
            .into_iter()
            .flatten()
        {
            let associated =
                method.detail_entry(crate::models::details::NodeDetailKey::IS_STATIC) == true;
            if !implemented
                .is_some_and(|methods| methods.contains(&(method.name.as_str(), associated)))
            {
                traits
                    .entry((receiver.id.as_str(), method.name.as_str(), associated))
                    .or_default()
                    .push((method, *trait_node));
            }
        }
    }
}

fn apply_macro_type_invocations<'a>(
    all: &'a dyn crate::FactsLookup,
    env: &RustMemberBuildEnv<'a, '_>,
    trait_methods: &HashMap<&'a str, Vec<&'a Node>>,
    traits: &mut TraitImplMap<'a>,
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

fn finalize_rust_members<'a>(
    visible_traits: &HashMap<&'a str, HashSet<&'a str>>,
    traits: &mut TraitImplMap<'a>,
    builtin_traits: &mut BuiltinTraitImplMap<'a>,
    unproven_deref_members: Vec<(&'a Node, &'a Node, &'a Node, bool)>,
    index: &mut RustMembers<'a>,
) {
    for methods in index.inherent.values_mut() {
        methods.sort_by_key(|method| &method.id);
        methods.dedup_by_key(|method| method.id.as_str());
        if methods.iter().any(|method| {
            method.detail_entry(crate::models::details::NodeDetailKey::SYNTHESIZED) != true
        }) {
            methods.retain(|method| {
                method.detail_entry(crate::models::details::NodeDetailKey::SYNTHESIZED) != true
            });
        }
        super::linker_impl::disambiguate_rust_cfg_siblings(methods);
    }
    for methods in traits.values_mut() {
        methods.sort_by_key(|(method, _)| &method.id);
        methods.dedup_by_key(|(method, _)| method.id.as_str());
    }
    for methods in builtin_traits.values_mut() {
        methods.sort_by_key(|(method, _)| &method.id);
        methods.dedup_by_key(|(method, _)| method.id.as_str());
    }
    populate_visible_trait_members(
        visible_traits,
        traits,
        builtin_traits,
        unproven_deref_members,
        index,
    );
    populate_dynamic_implementors(traits, index);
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

fn populate_visible_trait_members<'a>(
    visible_traits: &HashMap<&'a str, HashSet<&'a str>>,
    traits: &TraitImplMap<'a>,
    builtin_traits: &BuiltinTraitImplMap<'a>,
    unproven_deref_members: Vec<(&'a Node, &'a Node, &'a Node, bool)>,
    index: &mut RustMembers<'a>,
) {
    let mut trait_consumers = HashMap::<&'a str, Vec<&'a str>>::new();
    for (path, trait_ids) in visible_traits {
        for trait_id in trait_ids {
            trait_consumers.entry(trait_id).or_default().push(path);
        }
    }
    for ((receiver, member, associated), methods) in traits.iter() {
        for (method, trait_node) in methods {
            for path in trait_consumers
                .get(trait_node.id.as_str())
                .into_iter()
                .flatten()
            {
                index
                    .trait_members
                    .entry((receiver, member, *associated, path))
                    .or_default()
                    .push(method);
            }
        }
    }
    for ((receiver_key, member, associated), methods) in builtin_traits.iter() {
        for (method, trait_node) in methods {
            for path in trait_consumers
                .get(trait_node.id.as_str())
                .into_iter()
                .flatten()
            {
                index
                    .builtin_trait_members
                    .entry((*receiver_key, *member, *associated, path))
                    .or_default()
                    .push(method);
            }
        }
    }
    for (receiver, method, trait_node, associated) in unproven_deref_members {
        for path in trait_consumers
            .get(trait_node.id.as_str())
            .into_iter()
            .flatten()
        {
            index
                .trait_members
                .entry((receiver.id.as_str(), method.name.as_str(), associated, path))
                .or_default();
        }
    }
    for methods in index
        .trait_members
        .values_mut()
        .chain(index.builtin_trait_members.values_mut())
    {
        methods.sort_by_key(|method| &method.id);
        methods.dedup_by_key(|method| method.id.as_str());
        super::linker_impl::disambiguate_rust_cfg_siblings(methods);
    }
}

fn populate_dynamic_implementors<'a>(traits: &TraitImplMap<'a>, index: &mut RustMembers<'a>) {
    for ((_, member, associated), methods) in traits.iter() {
        if *associated {
            continue;
        }
        for (method, trait_node) in methods {
            let key = (trait_node.id.as_str(), *member);
            if index
                .dynamic_declarations
                .get(&key)
                .is_some_and(|declaration| declaration.id != method.id)
            {
                index
                    .dynamic_implementors
                    .entry(key)
                    .or_default()
                    .push(method);
            }
        }
    }
    for methods in index.dynamic_implementors.values_mut() {
        methods.sort_by_key(|method| &method.id);
        methods.dedup_by_key(|method| method.id.as_str());
        if methods.len() > crate::linker::value_flow::types::MAX_CANDIDATE_BRANCH_JOINS {
            methods.clear();
        }
    }
}

impl<'a> RustMembers<'a> {
    pub(crate) fn build(
        all: &'a dyn crate::models::FactsLookup,
        interner: &LinkerInterner<'a>,
        flows: Option<&HashMap<SymbolId, &crate::typed_facts::FlowState>>,
        forwarding: &RustForwarding<'a>,
        dependencies: &DependencyRegistry,
    ) -> Self {
        let tables = collect_rust_member_tables(all);
        let mut index = Self {
            deref_targets: HashMap::new(),
            inherent: HashMap::new(),
            trait_members: HashMap::new(),
            builtin_trait_members: HashMap::new(),
            receivers_by_method: HashMap::new(),
            dynamic_declarations: HashMap::new(),
            trait_associated: HashMap::new(),
            dynamic_implementors: HashMap::new(),
            display_impls: HashSet::new(),
        };
        let mut traits: TraitImplMap<'a> = HashMap::new();
        let mut builtin_traits: BuiltinTraitImplMap<'a> = HashMap::new();
        let mut unproven_deref_members = Vec::new();
        let mut visible_traits: HashMap<&'a str, HashSet<&'a str>> = HashMap::new();
        let mut trait_defaults: HashMap<&'a str, Vec<&'a Node>> = HashMap::new();
        let mut trait_methods: HashMap<&'a str, Vec<&'a Node>> = HashMap::new();
        collect_trait_decl_tables(
            all,
            &tables,
            &mut index,
            &mut trait_defaults,
            &mut trait_methods,
        );
        let env = RustMemberBuildEnv {
            tables: &tables,
            interner,
            flows,
            forwarding,
            dependencies,
        };
        index.deref_targets = resolve_deref_targets(all, &env);
        for facts in all.values_facts() {
            let Some(module) = facts.nodes.iter().find(|node| {
                node.kind == crate::models::tags::NodeKind::Module
                    && node.language == crate::models::tags::LanguageId::Rust
            }) else {
                continue;
            };
            collect_file_visible_traits(
                facts,
                module,
                &tables,
                forwarding,
                dependencies,
                &mut visible_traits,
            );
            let receivers =
                collect_file_impl_receivers(facts, &tables, forwarding, dependencies, &mut index);
            unproven_deref_members.extend(collect_file_impl_members(
                facts,
                &tables,
                (&receivers.0, &receivers.1),
                &trait_defaults,
                &mut index,
                &mut traits,
                &mut builtin_traits,
            ));
        }
        apply_macro_type_invocations(all, &env, &trait_methods, &mut traits);
        finalize_rust_members(
            &visible_traits,
            &mut traits,
            &mut builtin_traits,
            unproven_deref_members,
            &mut index,
        );
        index
    }

    pub(crate) fn lookup(
        &self,
        receiver: &Node,
        member: &str,
        associated: bool,
        caller: &Node,
    ) -> &[&'a Node] {
        if receiver.kind == crate::models::tags::NodeKind::Trait {
            let map = if associated {
                &self.trait_associated
            } else {
                &self.dynamic_declarations
            };
            return map
                .get(&DynamicLookup(receiver.id.as_str(), member))
                .map_or(&[], std::slice::from_ref);
        }
        let mut receiver_id = receiver.id.as_str();
        for _ in 0..RUST_ALIAS_DEPTH {
            if let Some(methods) = self
                .inherent
                .get(&MemberLookup(receiver_id, member, associated))
            {
                return methods;
            }
            if let Some(methods) = self.trait_members.get(&TraitLookup(
                receiver_id,
                member,
                associated,
                caller.path.as_str(),
            )) {
                return methods;
            }
            if associated {
                break;
            }
            let Some(target) = self.deref_targets.get(receiver_id) else {
                break;
            };
            receiver_id = target.id.as_str();
        }
        &[]
    }

    pub(crate) fn lookup_builtin(
        &self,
        receiver_key: &str,
        member: &str,
        associated: bool,
        caller: &Node,
    ) -> &[&'a Node] {
        self.builtin_trait_members
            .get(&TraitLookup(
                receiver_key,
                member,
                associated,
                caller.path.as_str(),
            ))
            .map_or(&[], Vec::as_slice)
    }

    pub(crate) fn deref_target(&self, receiver: &Node) -> Option<&'a Node> {
        self.deref_targets.get(receiver.id.as_str()).copied()
    }

    pub(crate) fn receiver_for(&self, method: &Node) -> Option<&'a Node> {
        self.receivers_by_method.get(method.id.as_str()).copied()
    }

    pub(crate) fn is_inherent_member(&self, method: &Node) -> bool {
        self.inherent
            .values()
            .any(|methods| methods.iter().any(|m| m.id == method.id))
    }

    pub(crate) fn has_display(&self, receiver: &Node) -> bool {
        self.display_impls.contains(receiver.id.as_str())
    }
    pub(crate) fn dynamic_dispatch<'s>(
        &'s self,
        receiver: &'s Node,
        member: &'s str,
    ) -> Option<(&'a Node, &'s [&'a Node])> {
        let key = (receiver.id.as_str(), member);
        let declaration = self.dynamic_declarations.get(&key)?;
        Some((
            *declaration,
            self.dynamic_implementors
                .get(&key)
                .map_or(&[], Vec::as_slice),
        ))
    }
}

impl LanguageMemberIndex for RustMembers<'_> {
    fn language_ids(&self) -> &'static [&'static str] {
        &["rust"]
    }

    fn lookup_member<'a>(
        &'a self,
        receiver: &Node,
        member: &str,
        associated: bool,
        caller: &Node,
    ) -> LanguageMemberResult<'a> {
        LanguageMemberResult::from_hits(self.lookup(receiver, member, associated, caller))
    }

    fn lookup_builtin<'a>(
        &'a self,
        receiver: &str,
        member: &str,
        associated: bool,
        caller: &Node,
    ) -> LanguageMemberResult<'a> {
        LanguageMemberResult::from_hits(self.lookup_builtin(receiver, member, associated, caller))
    }

    fn receiver_for(&self, method: &Node) -> Option<&Node> {
        RustMembers::receiver_for(self, method)
    }

    fn deref_target(&self, receiver: &Node) -> Option<&Node> {
        RustMembers::deref_target(self, receiver)
    }

    fn is_inherent_member(&self, method: &Node) -> bool {
        RustMembers::is_inherent_member(self, method)
    }

    fn builtin_local_member(&self, receiver: &Node, member: &str, associated: bool) -> bool {
        !associated && member == "to_string" && RustMembers::has_display(self, receiver)
    }

    fn dynamic_dispatch(&self, receiver: &Node, member: &str) -> Option<(&Node, Vec<&Node>)> {
        RustMembers::dynamic_dispatch(self, receiver, member)
            .map(|(declaration, implementors)| (declaration, implementors.to_vec()))
    }
}
