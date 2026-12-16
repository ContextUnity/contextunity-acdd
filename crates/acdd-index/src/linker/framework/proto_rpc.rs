use crate::models::{
    compact_graph::CompactGraph as Graph,
    tags::{EdgeKind, LanguageId, NodeKind},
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
pub(in crate::linker) struct ProtoRpcIndex<'a> {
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
    const AFFIXES: &[(ServiceRole, &[&str], &[&str])] = &[
        (
            ServiceRole::Client,
            &["AsyncStub", "BlockingStub", "FutureStub", "Stub", "Client"],
            &["Async", "New"],
        ),
        (
            ServiceRole::Impl,
            &[
                "Servicer",
                "ServiceImpl",
                "Server",
                "Handler",
                "Impl",
                "Base",
                "Service",
            ],
            &["Unimplemented", "Unsafe"],
        ),
    ];
    let trimmed = type_name
        .rsplit('.')
        .next()
        .unwrap_or(type_name)
        .rsplit("::")
        .next()
        .unwrap_or(type_name);
    if trimmed.is_empty() {
        return Vec::new();
    }
    let non_empty = |stem: &&str| !stem.is_empty();
    let mut candidates = Vec::new();
    for &(role, suffixes, prefixes) in AFFIXES {
        for stem in suffixes
            .iter()
            .filter_map(|suffix| trimmed.strip_suffix(suffix))
            .filter(non_empty)
        {
            candidates.push((stem, role));
            candidates.extend(
                prefixes
                    .iter()
                    .filter_map(|prefix| stem.strip_prefix(prefix))
                    .filter(non_empty)
                    .map(|unprefixed| (unprefixed, role)),
            );
        }
    }
    candidates.push((trimmed, ServiceRole::Impl));
    candidates
}

impl<'a> ProtoRpcIndex<'a> {
    /// Builds an index of protobuf `service` nodes and their contained `rpc` callables.
    pub(in crate::linker) fn build(
        all: &'a (dyn crate::FactsLookup + Sync),
        nodes: &[&'a Node],
    ) -> Self {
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
                if !proto_services_by_id.contains_key(edge.src.as_str()) {
                    continue;
                }
                let Some(&rpc) = proto_rpcs_by_id.get(edge.dst.as_str()) else {
                    continue;
                };
                service_rpcs
                    .entry(edge.src.as_str())
                    .or_default()
                    .entry(canonical_ident(&rpc.name))
                    .or_default()
                    .push(rpc);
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
pub(in crate::linker) fn compose_file_relations(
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
            graph.push_edge(path, src, dst, kind, line, expr);
        }
    };

    let type_nodes: HashMap<&str, &Node> = facts
        .nodes
        .iter()
        .filter(|node| {
            matches!(
                node.kind,
                NodeKind::Class | NodeKind::Struct | NodeKind::Impl | NodeKind::Trait
            )
        })
        .map(|node| (node.id.as_str(), node))
        .collect();
    let parent_type: HashMap<&str, &str> = facts
        .edges
        .iter()
        .filter(|edge| edge.kind == "contains" && type_nodes.contains_key(edge.src.as_str()))
        .map(|edge| (edge.dst.as_str(), edge.src.as_str()))
        .collect();

    let mut type_roles: HashMap<&str, (String, ServiceRole)> = type_nodes
        .iter()
        .filter_map(|(&type_id, type_node)| {
            Some((type_id, index.resolve_service_role(&type_node.name)?))
        })
        .collect();
    for reference in references.iter().filter(|reference| {
        matches!(reference.kind.as_str(), "inherits" | "implements")
            && type_nodes.contains_key(reference.source.as_str())
    }) {
        if type_roles.contains_key(reference.source.as_str()) {
            continue;
        }
        if let Some(matched) = index.resolve_service_role(&reference.expression) {
            type_roles.insert(reference.source.as_str(), matched);
        }
    }

    for node in &facts.nodes {
        if node.generated || !matches!(node.kind, NodeKind::Function | NodeKind::Method) {
            continue;
        }
        let Some((service_key, role)) = parent_type
            .get(node.id.as_str())
            .and_then(|owner_type_id| type_roles.get(owner_type_id))
        else {
            continue;
        };
        let edge_kind = match (role, node.is_test) {
            (ServiceRole::Impl, true) => continue,
            (ServiceRole::Impl, false) => EdgeKind::Implements,
            (ServiceRole::Client, _) => EdgeKind::Calls,
        };
        for rpc in index.rpcs_for(service_key, &node.name) {
            emit(&node.id, edge_kind, &rpc.id, node.line, &node.name);
        }
    }

    emit_client_call_edges(references, index, &mut emit);
}

fn emit_client_call_edges(
    references: &[Reference],
    index: &ProtoRpcIndex<'_>,
    emit: &mut impl FnMut(&str, EdgeKind, &str, usize, &str),
) {
    let file_client_services: HashSet<String> = references
        .iter()
        .flat_map(|reference| {
            std::iter::once(reference.expression.as_str()).chain(reference.alias.as_deref())
        })
        .filter_map(|name| match index.resolve_service_role(name) {
            Some((service_key, ServiceRole::Client)) => Some(service_key),
            _ => None,
        })
        .collect();

    for reference in references
        .iter()
        .filter(|reference| matches!(reference.kind.as_str(), "calls" | "possible_calls"))
    {
        let Some((receiver, method_name)) = split_member_call(&reference.expression) else {
            continue;
        };
        let service_keys: Vec<String> = match index.resolve_service_role(receiver) {
            Some((service_key, _)) => vec![service_key],
            None => file_client_services.iter().cloned().collect(),
        };
        for rpc in service_keys
            .iter()
            .flat_map(|service_key| index.rpcs_for(service_key, method_name))
        {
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
