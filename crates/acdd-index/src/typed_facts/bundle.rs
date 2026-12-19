use super::flow_store::FlowStore;
use crate::models::facts::{Facts, PublicNodesView};
use crate::models::types::{Node, ReceiverHint, Reference};
use crate::semantic::types::{
    framework_facts::NamedBindingRole,
    model::{ValueExpr, ValueFlowFacts},
    primitives::{SourcePosition, StaticString},
};
use rayon::prelude::*;
use serde_json::Value;

#[derive(Clone, Debug, Default)]
pub struct TypedFacts {
    pub facts: Facts,
    pub flows: FlowStore,
}

fn named_selector_reference(
    node: &Node,
    key: &StaticString,
    kind: &str,
    position: SourcePosition,
    domain: &str,
) -> Reference {
    Reference {
        source: node.id.clone(),
        line: position.line,
        column: position.column,
        expression: match key {
            StaticString::Literal { value } => value.clone(),
            StaticString::Unknown => String::new(),
        },
        kind: kind.to_owned(),
        alias: None,
        module: Some(domain.to_owned()),
        dynamic: false,
        receiver_hint: None,
    }
}

impl TypedFacts {
    pub fn parts_mut(&mut self) -> (&mut Facts, &mut FlowStore) {
        (&mut self.facts, &mut self.flows)
    }

    pub fn flows_mut(&mut self) -> &mut FlowStore {
        &mut self.flows
    }

    /// Project compact selectors into existing indexed reference storage.
    pub fn project_named_selectors(&mut self) {
        let mut references = Vec::new();
        for node in &self.facts.nodes {
            for marker in self.flows.named_uncertainties(&node.id) {
                references.push(named_selector_reference(
                    node,
                    &marker.key,
                    "semantic_named_definition",
                    SourcePosition {
                        line: node.line,
                        column: 0,
                    },
                    &marker.domain,
                ));
            }
            let Some(flow) = self.flows.get(node) else {
                continue;
            };
            for fact in flow.named_bindings() {
                let kind = if matches!(
                    fact.role,
                    NamedBindingRole::Definition { .. }
                        | NamedBindingRole::RegistryDefinition { .. }
                ) {
                    "semantic_named_definition"
                } else {
                    "semantic_named_reference"
                };
                references.push(named_selector_reference(
                    node,
                    &fact.key,
                    kind,
                    fact.position,
                    &fact.domain,
                ));
            }
            for fact in flow.endpoint_requests() {
                let (StaticString::Literal { value: url }, StaticString::Literal { value: method }) =
                    (&fact.url, &fact.method)
                else {
                    continue;
                };
                references.push(Reference {
                    source: node.id.clone(),
                    expression: format!("{method} {url}"),
                    kind: "calls_endpoint".into(),
                    line: fact.position.line,
                    column: fact.position.column,
                    alias: None,
                    module: None,
                    dynamic: false,
                    receiver_hint: Some(ReceiverHint::ConfiguredReference {
                        origin: fact.origin.clone(),
                    }),
                });
            }
        }
        for reference in references {
            self.facts.push_reference(reference);
        }
    }

    pub fn nodes_view(&self) -> PublicNodesView<'_, '_> {
        PublicNodesView::new(&self.facts, &self.flows)
    }

    pub fn push_node(&mut self, mut node: Node) {
        node.ingest_semantics();
        self.flows.ingest(&mut node);
        self.facts
            .semantic
            .ingest(self.facts.nodes.len(), &mut node);
        node.drop_empty_details();
        self.facts.push_node(node);
    }

    pub fn from_public(mut facts: Facts) -> Self {
        let mut flows = facts.semantic.take_flows();
        for (index, node) in facts.nodes.iter_mut().enumerate() {
            node.ingest_semantics();
            flows.ingest(node);
            facts.semantic.ingest(index, node);
            node.drop_empty_details();
        }
        facts.semantic.mark_complete();
        facts.clear_pending_flows();
        Self { facts, flows }
    }

    pub fn into_public(mut self) -> Facts {
        self.facts.semantic.set_flows(self.flows);
        self.facts.clear_pending_flows();
        self.facts
    }

    /// Extracts canonical semantic reference keys from typed facts.
    pub fn reference_keys(&self) -> Vec<&str> {
        self.collect_reference_keys(false)
    }

    /// Extracts semantic reference keys from typed facts, optionally including component declarations.
    pub fn collect_reference_keys<'a>(&'a self, include_components: bool) -> Vec<&'a str> {
        let mut keys = Vec::new();
        for expression in self
            .facts
            .references
            .iter()
            .filter(|r| !r.dynamic)
            .flat_map(|r| std::iter::once(r.expression.as_str()).chain(r.module.as_deref()))
            .chain(
                self.facts
                    .nodes
                    .iter()
                    .filter(|n| n.kind == crate::models::tags::NodeKind::Impl)
                    .flat_map(|n| {
                        n.detail_entry(crate::models::details::NodeDetailKey::RECEIVER_TYPE)["expr"]
                            ["segments"]
                            .as_array()
                            .into_iter()
                            .flatten()
                            .filter_map(Value::as_str)
                    }),
            )
            .chain(
                self.facts
                    .nodes
                    .iter()
                    .filter(|n| {
                        include_components && n.kind == crate::models::tags::NodeKind::Component
                    })
                    .map(|n| n.name.as_str()),
            )
            .chain(
                self.facts
                    .docs
                    .iter()
                    .flat_map(|d| d.referenced_symbols.iter().map(String::as_str)),
            )
        {
            push_reference_key_tokens(&mut keys, expression);
        }
        for hint in self
            .facts
            .references
            .iter()
            .filter_map(|r| r.receiver_hint.as_ref())
        {
            push_receiver_hint_keys(&mut keys, hint);
        }
        let mut insert = |expression: &'a str| push_reference_key_tokens(&mut keys, expression);
        for node in &self.facts.nodes {
            if let Some(flow) = self.flows.get(node) {
                flow.reference_keys(&mut insert);
            } else if let Some(raw) = self.flows.raw(node) {
                ValueFlowFacts::reference_keys_from_value(raw, &mut insert);
            } else {
                ValueFlowFacts::reference_keys_from_details(&node.details, &mut insert);
            }
            let exports = node
                .detail_entry(crate::models::details::NodeDetailKey::EXPORTS)
                .as_array()
                .into_iter()
                .flatten();
            exports
                .flat_map(|export| {
                    ["local", "module"].map(|key| export.get(key).and_then(Value::as_str))
                })
                .flatten()
                .for_each(&mut insert);
            node.parameter_types()
                .map(|(_, ty)| ty.text.as_str())
                .for_each(&mut insert);
        }
        if keys.len() >= 8192 {
            keys.par_sort_unstable();
        } else {
            keys.sort_unstable();
        }
        keys.dedup();
        keys
    }
}

fn push_reference_key_tokens<'a>(keys: &mut Vec<&'a str>, expression: &'a str) {
    keys.push(expression);
    for token in expression.split(['.', ':', '/']) {
        if !token.is_empty() && token.chars().all(|c| c.is_alphanumeric() || c == '_') {
            keys.push(token);
        }
    }
}

fn push_receiver_hint_keys<'a>(keys: &mut Vec<&'a str>, hint: &'a ReceiverHint) {
    match hint {
        ReceiverHint::TypedCallResult { value, .. } => {
            let call_chain = std::iter::successors(Some(value), |current| match current {
                ValueExpr::Call { site, .. } => {
                    site.as_ref().and_then(|site| site.receiver.as_deref())
                }
                _ => None,
            });
            for current in call_chain.take(9) {
                if let ValueExpr::Call { callee, .. } = current {
                    push_reference_key_tokens(keys, callee);
                }
            }
        }
        ReceiverHint::CallResult { callee, .. }
        | ReceiverHint::ConstructorResult { callee, .. } => {
            push_reference_key_tokens(keys, callee);
        }
        _ => {}
    }
}

impl std::ops::Deref for TypedFacts {
    type Target = Facts;
    fn deref(&self) -> &Facts {
        &self.facts
    }
}

impl std::ops::DerefMut for TypedFacts {
    fn deref_mut(&mut self) -> &mut Facts {
        &mut self.facts
    }
}

impl AsRef<Facts> for TypedFacts {
    fn as_ref(&self) -> &Facts {
        &self.facts
    }
}
