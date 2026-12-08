use crate::models::{
    compact_graph::CompactGraph as Graph,
    tags::{EdgeConfidence, EdgeKind, LanguageId, NodeKind},
    Facts, Node, Reference,
};
use hashbrown::{HashMap, HashSet};
use std::collections::BTreeMap;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum ServiceRole {
    Impl,
    Client,
}

/// Cross-language index of protobuf `service` -> `rpc` declarations.
pub(super) struct ProtoRpcIndex<'a> {
    services: HashMap<String, Vec<ProtoService<'a>>>,
}

struct ProtoService<'a> {
    rpcs: HashMap<String, Vec<&'a Node>>,
}

fn canonical_ident(name: &str) -> String {
    let mut out = String::with_capacity(name.len());
    for ch in name.chars() {
        if ch != '_' {
            for lower in ch.to_lowercase() {
                out.push(lower);
            }
        }
    }
    out
}

fn strip_service_affixes(type_name: &str) -> Vec<(&str, ServiceRole)> {
    let mut candidates = Vec::new();
    let trimmed = type_name
        .rsplit('.')
        .next()
        .unwrap_or(type_name)
        .rsplit("::")
        .next()
        .unwrap_or(type_name);
    if trimmed.is_empty() {
        return candidates;
    }

    const CLIENT_SUFFIXES: &[&str] = &[
        "AsyncStub",
        "BlockingStub",
        "FutureStub",
        "Stub",
        "Client",
    ];
    const IMPL_SUFFIXES: &[&str] = &[
        "Servicer",
        "ServiceImpl",
        "Server",
        "Handler",
        "Impl",
        "Base",
        "Service",
    ];

    for suffix in CLIENT_SUFFIXES {
        if let Some(stem) = trimmed.strip_suffix(suffix) {
            if !stem.is_empty() {
                candidates.push((stem, ServiceRole::Client));
                if let Some(unprefixed) = stem.strip_prefix("Async") {
                    if !unprefixed.is_empty() {
                        candidates.push((unprefixed, ServiceRole::Client));
                    }
                }
                if let Some(unprefixed) = stem.strip_prefix("New") {
                    if !unprefixed.is_empty() {
                        candidates.push((unprefixed, ServiceRole::Client));
                    }
                }
            }
        }
    }
    for suffix in IMPL_SUFFIXES {
        if let Some(stem) = trimmed.strip_suffix(suffix) {
            if !stem.is_empty() {
                candidates.push((stem, ServiceRole::Impl));
                for prefix in ["Unimplemented", "Unsafe"] {
                    if let Some(unprefixed) = stem.strip_prefix(prefix) {
                        if !unprefixed.is_empty() {
                            candidates.push((unprefixed, ServiceRole::Impl));
                        }
                    }
                }
            }
        }
    }
    candidates.push((trimmed, ServiceRole::Impl));
    candidates
}

impl<'a> ProtoRpcIndex<'a> {
    /// Builds an index of protobuf `service` nodes and their contained `rpc` callables.
    pub(super) fn build(all: &'a (dyn crate::FactsLookup + Sync), nodes: &[&'a Node]) -> Self {
        let mut proto_services_by_id: HashMap<&str, &Node> = HashMap::new();
        let mut proto_rpcs_by_id: HashMap<&str, &Node> = HashMap::new();
        for &node in nodes {
            if node.language != LanguageId::Proto || node.generated {
                continue;
            }
            if node.kind == NodeKind::Service {
                proto_services_by_id.insert(node.id.as_str(), node);
            } else if node.kind == NodeKind::Function {
                proto_rpcs_by_id.insert(node.id.as_str(), node);
            }
        }
        if proto_services_by_id.is_empty() || proto_rpcs_by_id.is_empty() {
            return Self {
                services: HashMap::new(),
            };
        }

        let mut service_rpcs: HashMap<&str, HashMap<String, Vec<&'a Node>>> = HashMap::new();
        for (_, facts) in all.iter_facts() {
            if !facts
                .nodes
                .iter()
                .any(|node| node.language == LanguageId::Proto)
            {
                continue;
            }
            for edge in facts.edges.iter().filter(|edge| edge.kind == "contains") {
                if proto_services_by_id.contains_key(edge.src.as_str()) {
                    if let Some(&rpc) = proto_rpcs_by_id.get(edge.dst.as_str()) {
                        service_rpcs
                            .entry(edge.src.as_str())
                            .or_default()
                            .entry(canonical_ident(&rpc.name))
                            .or_default()
                            .push(rpc);
                    }
                }
            }
        }

        let mut services: HashMap<String, Vec<ProtoService<'a>>> = HashMap::new();
        for (service_id, rpcs) in service_rpcs {
            let Some(&service) = proto_services_by_id.get(service_id) else {
                continue;
            };
            services
                .entry(service.name.to_lowercase())
                .or_default()
                .push(ProtoService { rpcs });
        }
        Self { services }
    }

    fn is_empty(&self) -> bool {
        self.services.is_empty()
    }

    fn resolve_service_role(&self, type_name: &str) -> Option<(String, ServiceRole)> {
        for (stem, role) in strip_service_affixes(type_name) {
            let key = stem.to_lowercase();
            if self.services.contains_key(&key) {
                return Some((key, role));
            }
        }
        None
    }

    fn rpcs_for(&self, service_key: &str, method_name: &str) -> Vec<&'a Node> {
        let Some(entries) = self.services.get(service_key) else {
            return Vec::new();
        };
        let method_key = canonical_ident(method_name);
        let mut out = Vec::new();
        for entry in entries {
            if let Some(rpcs) = entry.rpcs.get(&method_key) {
                out.extend(rpcs.iter().copied());
            }
        }
        out
    }
}

fn split_member_call(expr: &str) -> Option<(&str, &str)> {
    let dot = expr.rfind('.');
    let colon = expr.rfind("::");
    match (dot, colon) {
        (Some(d), Some(c)) if c > d => Some((&expr[..c], &expr[c + 2..])),
        (Some(d), _) => Some((&expr[..d], &expr[d + 1..])),
        (None, Some(c)) => Some((&expr[..c], &expr[c + 2..])),
        (None, None) => None,
    }
}

/// Emits cross-language edges linking service implementations and stub/client calls to `.proto` RPCs.
pub(super) fn compose_file_relations(
    path: &str,
    facts: &Facts,
    occurrences: Option<&BTreeMap<String, Vec<u8>>>,
    index: &ProtoRpcIndex<'_>,
    graph: &mut Graph,
) {
    if index.is_empty()
        || facts
            .nodes
            .iter()
            .any(|node| node.language == LanguageId::Proto)
    {
        return;
    }
    let decoded_refs;
    let references: &[Reference] = match occurrences.and_then(|map| map.get(path)) {
        Some(bytes) => {
            decoded_refs = crate::typed_facts::decode_catalog_references(bytes, &facts.references);
            &decoded_refs
        }
        None => &facts.references,
    };

    let mut emitted_keys: HashSet<(String, EdgeKind, String)> = HashSet::new();
    let mut emit = |src: &str, kind: EdgeKind, dst: &str, line: usize, expr: &str| {
        if emitted_keys.insert((src.to_owned(), kind, dst.to_owned())) {
            graph.push_edge(
                path,
                src,
                dst,
                kind,
                line,
                expr,
                EdgeConfidence::Exact,
            );
        }
    };

    let mut type_nodes: HashMap<&str, &Node> = HashMap::new();
    for node in &facts.nodes {
        if matches!(
            node.kind,
            NodeKind::Class | NodeKind::Struct | NodeKind::Impl | NodeKind::Trait
        ) {
            type_nodes.insert(node.id.as_str(), node);
        }
    }

    let mut parent_type: HashMap<&str, &str> = HashMap::new();
    for edge in facts.edges.iter().filter(|edge| edge.kind == "contains") {
        if type_nodes.contains_key(edge.src.as_str()) {
            parent_type.insert(edge.dst.as_str(), edge.src.as_str());
        }
    }

    let mut type_roles: HashMap<&str, (String, ServiceRole)> = HashMap::new();
    for (&type_id, &type_node) in &type_nodes {
        if let Some(matched) = index.resolve_service_role(&type_node.name) {
            type_roles.insert(type_id, matched);
        }
    }
    for reference in references
        .iter()
        .filter(|reference| matches!(reference.kind.as_str(), "inherits" | "implements"))
    {
        if type_roles.contains_key(reference.source.as_str()) {
            continue;
        }
        if type_nodes.contains_key(reference.source.as_str()) {
            if let Some(matched) = index.resolve_service_role(&reference.expression) {
                type_roles.insert(reference.source.as_str(), matched);
            }
        }
    }

    for node in &facts.nodes {
        if node.generated || !matches!(node.kind, NodeKind::Function | NodeKind::Method) {
            continue;
        }
        let Some(&owner_type_id) = parent_type.get(node.id.as_str()) else {
            continue;
        };
        let Some((service_key, role)) = type_roles.get(owner_type_id) else {
            continue;
        };
        let rpcs = index.rpcs_for(service_key, &node.name);
        if rpcs.is_empty() {
            continue;
        }
        let edge_kind = match role {
            ServiceRole::Impl => {
                if node.is_test {
                    continue;
                }
                EdgeKind::Implements
            }
            ServiceRole::Client => EdgeKind::Calls,
        };
        for rpc in rpcs {
            emit(&node.id, edge_kind, &rpc.id, node.line, &node.name);
        }
    }

    let mut file_client_services: HashSet<String> = HashSet::new();
    for reference in references {
        if let Some((service_key, ServiceRole::Client)) =
            index.resolve_service_role(&reference.expression)
        {
            file_client_services.insert(service_key);
        }
        if let Some(alias) = reference.alias.as_deref() {
            if let Some((service_key, ServiceRole::Client)) = index.resolve_service_role(alias) {
                file_client_services.insert(service_key);
            }
        }
    }

    for reference in references
        .iter()
        .filter(|reference| matches!(reference.kind.as_str(), "calls" | "possible_calls"))
    {
        let Some((receiver, method_name)) = split_member_call(&reference.expression) else {
            continue;
        };
        if let Some((service_key, _)) = index.resolve_service_role(receiver) {
            for rpc in index.rpcs_for(&service_key, method_name) {
                emit(
                    &reference.source,
                    EdgeKind::Calls,
                    &rpc.id,
                    reference.line,
                    &reference.expression,
                );
            }
            continue;
        }
        for service_key in &file_client_services {
            for rpc in index.rpcs_for(service_key, method_name) {
                emit(
                    &reference.source,
                    EdgeKind::Calls,
                    &rpc.id,
                    reference.line,
                    &reference.expression,
                );
            }
        }
    }
}
