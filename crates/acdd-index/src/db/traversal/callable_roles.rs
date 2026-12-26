//! Canonical callable role classifier (`INV-CALLABLE-ROLE-SINGLE-OWNER`).

use crate::models::tags::NodeKind;
use std::collections::{HashMap, HashSet};

/// Whether `kind` declares a contract container whose members define an external interface.
pub(crate) fn is_contract_container_kind(kind: &str) -> bool {
    matches!(
        NodeKind::parse(kind),
        Some(NodeKind::Trait | NodeKind::Interface | NodeKind::Service)
    )
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[repr(u8)]
pub(crate) enum CallableRole {
    ContractDeclaration = 1 << 0,
    ContractImplementation = 1 << 1,
    WorkspaceOverride = 1 << 2,
    LanguageHook = 1 << 3,
    ExternalOverride = 1 << 4,
    FrameworkInvoked = 1 << 5,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct CallableRoleMask(u8);

impl CallableRoleMask {
    const CONTRACT: u8 =
        CallableRole::ContractDeclaration as u8 | CallableRole::ContractImplementation as u8;
    const HOOK_OR_EXT: u8 = CallableRole::LanguageHook as u8 | CallableRole::ExternalOverride as u8;

    pub(crate) const fn insert(&mut self, role: CallableRole) {
        self.0 |= role as u8;
    }

    pub(crate) const fn contains(self, role: CallableRole) -> bool {
        (self.0 & (role as u8)) != 0
    }

    pub(crate) const fn is_empty(self) -> bool {
        self.0 == 0
    }

    pub(crate) const fn is_liveness_contract_member(self) -> bool {
        (self.0 & (Self::CONTRACT | Self::HOOK_OR_EXT)) != 0
    }

    pub(crate) const fn is_pass_through_exempt(self) -> bool {
        (self.0 & (Self::CONTRACT | Self::HOOK_OR_EXT | CallableRole::WorkspaceOverride as u8)) != 0
    }

    pub(crate) const fn is_signature_homonym_exempt(self) -> bool {
        (self.0 & (Self::CONTRACT | CallableRole::LanguageHook as u8)) != 0
    }
}

#[derive(Clone, Copy)]
pub(crate) struct RoleNode<'a> {
    pub(crate) kind: &'a str,
    pub(crate) name: &'a str,
    pub(crate) language: &'a str,
    pub(crate) has_impl_trait: bool,
    pub(crate) has_trait_default: bool,
}

pub(crate) struct RoleGraph<'a> {
    pub(crate) contains_children: &'a HashMap<i64, Vec<i64>>,
    pub(crate) inherit_edges: &'a [(i64, i64)],
    pub(crate) implements_connected: &'a HashSet<i64>,
    pub(crate) direct_overrides: &'a HashSet<i64>,
    pub(crate) framework_invoked: &'a HashSet<i64>,
}

/// Precomputed callable roles keyed by `node_hash`.
#[derive(Default)]
pub(crate) struct CallableRoles {
    roles: HashMap<i64, CallableRoleMask>,
}

impl CallableRoles {
    pub(crate) fn build(nodes: &HashMap<i64, RoleNode<'_>>, graph: &RoleGraph<'_>) -> Self {
        let mut roles = HashMap::new();
        let in_class = seed_containment_roles(nodes, graph.contains_children, &mut roles);
        seed_node_roles(nodes, graph, &in_class, &mut roles);
        seed_ancestor_overrides(nodes, graph, &mut roles);
        Self { roles }
    }

    pub(crate) fn mark_external_override(&mut self, hash: i64) {
        self.roles.entry(hash).or_default().0 |= CallableRole::ExternalOverride as u8;
    }

    pub(crate) fn get(&self, hash: i64) -> CallableRoleMask {
        self.roles.get(&hash).copied().unwrap_or_default()
    }
}

fn add_role(roles: &mut HashMap<i64, CallableRoleMask>, hash: i64, role: CallableRole) {
    roles.entry(hash).or_default().0 |= role as u8;
}

fn seed_containment_roles(
    nodes: &HashMap<i64, RoleNode<'_>>,
    contains: &HashMap<i64, Vec<i64>>,
    roles: &mut HashMap<i64, CallableRoleMask>,
) -> HashSet<i64> {
    let mut in_class = HashSet::new();
    for (&owner_hash, children) in contains {
        let Some(owner) = nodes.get(&owner_hash) else {
            continue;
        };
        let is_contract = is_contract_container_kind(owner.kind);
        let is_impl_trait = owner.kind == NodeKind::Impl.as_str() && owner.has_impl_trait;
        let is_type = is_contract
            || matches!(
                NodeKind::parse(owner.kind),
                Some(NodeKind::Class | NodeKind::Struct | NodeKind::Enum | NodeKind::Impl)
            );
        for &child in children {
            if is_type {
                in_class.insert(child);
            }
            if is_contract {
                add_role(roles, child, CallableRole::ContractDeclaration);
            }
            if is_impl_trait {
                add_role(roles, child, CallableRole::ContractImplementation);
            }
        }
    }
    in_class
}

fn seed_node_roles(
    nodes: &HashMap<i64, RoleNode<'_>>,
    graph: &RoleGraph<'_>,
    in_class: &HashSet<i64>,
    roles: &mut HashMap<i64, CallableRoleMask>,
) {
    for (&hash, node) in nodes {
        let entry = roles.entry(hash).or_default();
        if node.has_impl_trait
            || node.has_trait_default
            || graph.implements_connected.contains(&hash)
        {
            entry.insert(CallableRole::ContractImplementation);
        }
        if graph.direct_overrides.contains(&hash) {
            entry.insert(CallableRole::WorkspaceOverride);
        }
        if graph.framework_invoked.contains(&hash) {
            entry.insert(CallableRole::FrameworkInvoked);
        }
        let in_cls = node.kind == NodeKind::Method.as_str() || in_class.contains(&hash);
        if crate::languages::by_id(node.language)
            .is_some_and(|p| p.is_language_hook(node.kind, node.name, in_cls))
        {
            entry.insert(CallableRole::LanguageHook);
        }
        if entry.is_empty() {
            roles.remove(&hash);
        }
    }
}

fn ancestor_member_names<'a>(
    owner: i64,
    direct: &[i64],
    nodes: &HashMap<i64, RoleNode<'a>>,
    parents: &HashMap<i64, Vec<i64>>,
    contains: &HashMap<i64, Vec<i64>>,
) -> (HashSet<&'a str>, HashSet<&'a str>) {
    let (mut seen, mut stack) = (HashSet::from([owner]), direct.to_vec());
    let (mut inherited, mut contract) = (HashSet::new(), HashSet::new());
    while let Some(anc) = stack.pop() {
        if !seen.insert(anc) {
            continue;
        }
        let is_contract = nodes
            .get(&anc)
            .is_some_and(|a| is_contract_container_kind(a.kind));
        for m in contains
            .get(&anc)
            .into_iter()
            .flatten()
            .filter_map(|h| nodes.get(h))
        {
            inherited.insert(m.name);
            if is_contract {
                contract.insert(m.name);
            }
        }
        stack.extend(parents.get(&anc).into_iter().flatten().copied());
    }
    (inherited, contract)
}

fn seed_ancestor_overrides(
    nodes: &HashMap<i64, RoleNode<'_>>,
    graph: &RoleGraph<'_>,
    roles: &mut HashMap<i64, CallableRoleMask>,
) {
    let mut parents: HashMap<i64, Vec<i64>> = HashMap::new();
    for &(child, parent) in graph.inherit_edges {
        parents.entry(child).or_default().push(parent);
    }
    for (&owner, direct) in &parents {
        let Some(children) = graph.contains_children.get(&owner) else {
            continue;
        };
        let (inherited, contract) =
            ancestor_member_names(owner, direct, nodes, &parents, graph.contains_children);
        for &m in children {
            let Some(node) = nodes.get(&m).filter(|n| inherited.contains(n.name)) else {
                continue;
            };
            add_role(roles, m, CallableRole::WorkspaceOverride);
            if contract.contains(node.name) {
                add_role(roles, m, CallableRole::ContractImplementation);
            }
        }
    }
}
