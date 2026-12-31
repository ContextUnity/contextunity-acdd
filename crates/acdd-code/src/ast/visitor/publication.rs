//! Publishes a closed scope's bindings, value flow, exports and metrics onto its owner node.

use crate::ast::syntax::ScopeBindings;
use crate::languages::{
    context::{FileContext, LanguageContext, RuleIRHandle},
    profile::language_profile::LanguageProfile,
    routes,
    types::CompiledSyntaxGrammar,
};
use crate::models::{details::NodeDetailKey, Facts, Node};
use crate::semantic::typed_facts::FlowStore;
use serde::Deserialize;
use serde_json::json;
use std::collections::{HashMap, HashSet};
use tree_sitter::Node as Syntax;

pub(super) struct VisitContext<'a> {
    pub(super) root_id: usize,
    pub(super) source: &'a str,
    pub(super) path: &'a str,
    pub(super) profile: &'a dyn LanguageProfile,
    pub(super) language: &'static str,
    pub(super) route_extraction_enabled: bool,
    pub(super) language_context: &'a LanguageContext,
    pub(super) rule_ir: &'a RuleIRHandle,
    pub(super) route_context: &'a routes::RouteContext,
    pub(super) deferred_visit: bool,
    pub(super) syntax: Option<std::sync::Arc<CompiledSyntaxGrammar>>,
    pub(super) file: &'a FileContext,
    pub(super) module: &'a str,
    pub(super) offset: usize,
}

pub(super) struct VisitState<'a, 'flow> {
    pub(super) symbols: &'a mut HashMap<usize, String>,
    pub(super) ids: &'a mut HashSet<String>,
    pub(super) flows: &'a mut Option<&'flow mut FlowStore>,
    pub(super) root_summary: Option<ScopeBindings>,
    pub(super) prepared_root_bindings: Option<ScopeBindings>,
    pub(super) prepared_scope_bindings: HashMap<usize, ScopeBindings>,
    pub(super) projections: HashMap<String, crate::semantic::types::model::ValueFlowFacts>,
    pub(super) section_marks: crate::languages::types::SectionMarks,
    pub(super) pending_inline: Vec<super::value_position::PendingInlineCallable>,
}

impl VisitState<'_, '_> {
    /// `metadata` extended with the signature facts that `spec` declares for `node`.
    pub(super) fn with_signature(
        &mut self,
        metadata: crate::languages::SymbolMetadata,
        spec: &crate::languages::types::SignatureSpec,
        (node, source, syntax): (Syntax<'_>, &str, &CompiledSyntaxGrammar),
        is_callable: bool,
    ) -> crate::languages::SymbolMetadata {
        let is_decorator = |n: Syntax<'_>| {
            syntax.has_flag(n.kind_id(), crate::languages::types::KindFlag::Decorator)
        };
        let facts = spec.extract(
            node,
            source,
            &is_decorator,
            is_callable,
            &mut self.section_marks,
        );
        crate::ast::declarations::with_signature(metadata, facts, (node, source, syntax))
    }

    /// Allocates the unique node id for a declaration and records its syntax-node symbol.
    pub(super) fn register_declaration(
        &mut self,
        node_id: crate::models::NodeId,
        syntax_id: usize,
        column: usize,
    ) -> String {
        let mut id = node_id.to_string();
        if !self.ids.insert(id.clone()) {
            id = node_id.with_column(column).to_string();
            self.ids.insert(id.clone());
        }
        self.symbols.insert(syntax_id, id.clone());
        id
    }

    /// Takes the pre-collected bindings of a scope root; the module root frame only
    /// claims them while no whole-file root bindings are prepared.
    pub(super) fn claim_scope_bindings(
        &mut self,
        syntax_id: usize,
        module_root: bool,
    ) -> Option<ScopeBindings> {
        let bindings = self.prepared_scope_bindings.remove(&syntax_id);
        bindings.filter(|_| !module_root || self.prepared_root_bindings.is_none())
    }

    /// Resolves the prepared bindings a closing scope publishes, root scopes preferring whole-file ones.
    pub(super) fn take_publication_bindings(
        &mut self,
        syntax_id: usize,
        is_root: bool,
        own: Option<ScopeBindings>,
    ) -> Option<ScopeBindings> {
        let collected = self.prepared_scope_bindings.remove(&syntax_id).or(own);
        if is_root {
            self.prepared_root_bindings.take().or(collected)
        } else {
            collected
        }
    }

    /// Runs a route extraction step against the shared symbol table and scope projections.
    pub(super) fn with_route_sinks<R>(
        &mut self,
        step: impl FnOnce(
            &HashMap<usize, String>,
            &mut HashMap<String, crate::semantic::types::model::ValueFlowFacts>,
        ) -> R,
    ) -> R {
        step(self.symbols, &mut self.projections)
    }

    /// Mutable access to deferred inline callable links collected during the walk.
    pub(super) fn pending_inline_mut(
        &mut self,
    ) -> &mut Vec<super::value_position::PendingInlineCallable> {
        &mut self.pending_inline
    }

    /// Emits exact edges for deferred inline callable links against registered declarations.
    pub(super) fn resolve_inline_callables(&self, path: &str, facts: &mut Facts) {
        super::value_position::resolve_inline_callables(
            &self.pending_inline,
            self.symbols,
            path,
            facts,
        );
    }

    fn drain_scope_projections(
        &mut self,
        owner: &str,
        flow: &mut crate::semantic::types::model::ValueFlowFacts,
    ) {
        let Some(projections) = self.projections.remove(owner) else {
            return;
        };
        if projections.fact_limit_exceeded {
            flow.fact_limit_exceeded = true;
        }
        if let Some(mut projections) = projections.framework {
            retain_scope_framework_facts(&mut projections.facts);
            if !projections.facts.is_empty() {
                flow.framework
                    .get_or_insert_with(Default::default)
                    .facts
                    .append(&mut projections.facts);
            }
        }
    }

    fn record_root_summary(&mut self, bindings: &ScopeBindings) {
        self.root_summary = Some(ScopeBindings {
            all: bindings.all.clone(),
            rebindings: bindings.rebindings.clone(),
        });
    }

    fn take_previous_scope_flow(
        &mut self,
        node: &Node,
        preserve_invalid: &mut bool,
    ) -> Option<crate::semantic::types::model::ValueFlowFacts> {
        if let Some(flows) = self.flows.as_mut() {
            if matches!(
                flows.state(node),
                Some(crate::semantic::typed_facts::FlowState::Invalid(_))
            ) {
                *preserve_invalid = true;
                return None;
            }
            return flows.take(&node.id);
        }
        let raw = node.detail_entry(NodeDetailKey::VALUE_FLOW);
        if raw.is_null() {
            return None;
        }
        if raw["fact_limit_exceeded"] == true
            || crate::semantic::typed_facts::encoded_scope_fact_count(raw)
                > crate::semantic::DEFAULT_FACTS_PER_SCOPE
        {
            *preserve_invalid = true;
            return None;
        }
        match crate::semantic::types::model::ValueFlowFacts::deserialize(raw) {
            Ok(previous) => Some(previous),
            Err(_) => {
                *preserve_invalid = true;
                None
            }
        }
    }

    fn write_scope_flow(
        &mut self,
        node: &mut Node,
        context: &VisitContext<'_>,
        boxed: Box<crate::semantic::types::model::ValueFlowFacts>,
    ) -> bool {
        let is_overflow = |flow_state: Option<&crate::semantic::typed_facts::FlowState>| {
            matches!(
                flow_state,
                Some(crate::semantic::typed_facts::FlowState::Invalid(v)) if v["fact_limit_exceeded"] == true
            )
        };
        let mut fact_limit_exceeded = boxed.fact_limit_exceeded;
        if let Some(flows) = self.flows.as_mut() {
            set_optional_json_detail(node, NodeDetailKey::VALUE_FLOW, None);
            flows.insert(node.id.clone(), boxed);
            fact_limit_exceeded |= is_overflow(flows.state(node));
        } else if context.profile.typed_scope_projections() {
            let mut validated = FlowStore::default();
            validated.insert(node.id.clone(), boxed);
            fact_limit_exceeded |= is_overflow(validated.state(node));
            node.set_detail(
                NodeDetailKey::VALUE_FLOW,
                json!(validated.state(node).expect("published scope flow").view()),
            );
        } else {
            node.set_detail(NodeDetailKey::VALUE_FLOW, json!(boxed.as_ref()));
        }
        fact_limit_exceeded
    }
}

pub(super) struct ScopePublication<'tree> {
    pub(super) root: Syntax<'tree>,
    pub(super) owner: std::sync::Arc<str>,
    pub(super) node_index: Option<usize>,
    pub(super) name: Option<std::sync::Arc<str>>,
    pub(super) reserved_flow_slot: bool,
    pub(super) flow: Option<Box<crate::semantic::types::model::ValueFlowFacts>>,
    pub(super) bindings: ScopeBindings,
    pub(super) metrics: Option<crate::ast::fingerprints::CallableMetrics>,
    pub(super) integrity: crate::ast::visitor::integrity_facts::IntegrityTracker,
    pub(super) module_outputs: Option<(
        Vec<crate::semantic::types::model::ExportBinding>,
        serde_json::Value,
    )>,
}

fn retain_scope_framework_facts(facts: &mut Vec<crate::semantic::types::model::FrameworkFact>) {
    facts.retain(|fact| {
        matches!(
            fact,
            crate::semantic::types::model::FrameworkFact::ComponentConfiguration(_)
                | crate::semantic::types::model::FrameworkFact::SymbolAttachment(_)
                | crate::semantic::types::model::FrameworkFact::NamedBinding(_)
                | crate::semantic::types::model::FrameworkFact::EndpointRequest(_)
        )
    });
}

fn merge_legacy_framework_array<
    T: serde::de::DeserializeOwned + Into<crate::semantic::types::model::FrameworkFact>,
>(
    flow: &mut crate::semantic::types::model::ValueFlowFacts,
    raw_flow: &serde_json::Value,
    key: &str,
    label: &str,
    is_kind: impl Fn(&crate::semantic::types::model::FrameworkFact) -> bool,
) {
    let Some(value) = raw_flow.get(key) else {
        return;
    };
    flow.framework
        .get_or_insert_with(Default::default)
        .facts
        .retain(|fact| !is_kind(fact));
    let entries: Vec<T> = serde_json::from_value(value.clone())
        .unwrap_or_else(|err| panic!("parser-owned {label}: {err}"));
    for entry in entries {
        flow.push(entry);
    }
}

fn merge_scope_projections(
    owner: &str,
    context: &VisitContext<'_>,
    state: &mut VisitState<'_, '_>,
    node: &Node,
    flow: &mut crate::semantic::types::model::ValueFlowFacts,
) {
    state.drain_scope_projections(owner, flow);
    if context.profile.typed_scope_projections() {
        return;
    }
    let raw_flow = node.detail_entry(NodeDetailKey::VALUE_FLOW);
    merge_legacy_framework_array::<
        crate::semantic::types::framework_facts::ComponentConfigurationFact,
    >(
        flow,
        raw_flow,
        "component_configurations",
        "typed component configurations",
        |f| {
            matches!(
                f,
                crate::semantic::types::model::FrameworkFact::ComponentConfiguration(_)
            )
        },
    );
    merge_legacy_framework_array::<crate::semantic::types::framework_facts::SymbolAttachmentFact>(
        flow,
        raw_flow,
        "symbol_attachments",
        "symbol attachments",
        |f| {
            matches!(
                f,
                crate::semantic::types::model::FrameworkFact::SymbolAttachment(_)
            )
        },
    );
    merge_legacy_framework_array::<crate::semantic::types::framework_facts::NamedBindingFact>(
        flow,
        raw_flow,
        "named_bindings",
        "named bindings",
        |f| {
            matches!(
                f,
                crate::semantic::types::model::FrameworkFact::NamedBinding(_)
            )
        },
    );
    merge_legacy_framework_array::<crate::semantic::types::framework_facts::EndpointRequestFact>(
        flow,
        raw_flow,
        "endpoint_requests",
        "endpoint requests",
        |f| {
            matches!(
                f,
                crate::semantic::types::model::FrameworkFact::EndpointRequest(_)
            )
        },
    );
    if raw_flow["fact_limit_exceeded"] == true {
        flow.fact_limit_exceeded = true;
    }
}

fn set_optional_json_detail(node: &mut Node, key: &'static str, value: Option<serde_json::Value>) {
    if let Some(value) = value {
        node.set_detail(key, value);
    } else {
        node.remove_detail(key);
    }
}

fn merge_previous_scope_flow(
    context: &VisitContext<'_>,
    state: &mut VisitState<'_, '_>,
    node: &Node,
    flow: &mut crate::semantic::types::model::ValueFlowFacts,
) -> bool {
    let mut preserve_invalid = false;
    if flow.is_empty() {
        return false;
    }
    if let Some(mut previous) = state.take_previous_scope_flow(node, &mut preserve_invalid) {
        if context.profile.typed_scope_projections() {
            if let Some(mut projections) = previous.framework.take() {
                retain_scope_framework_facts(&mut projections.facts);
                if !projections.facts.is_empty() {
                    let mut current = flow.framework.take().unwrap_or_default();
                    projections.facts.append(&mut current.facts);
                    current.facts = projections.facts;
                    flow.framework = Some(current);
                }
            }
            flow.fact_limit_exceeded |= previous.fact_limit_exceeded;
        }
        flow.bindings.extend(previous.bindings);
        flow.immutable_initializers
            .extend(previous.immutable_initializers);
        flow.fields.extend(previous.fields);
    }
    flow.bindings.sort_by_key(|v| v.position);
    flow.immutable_initializers.sort_unstable();
    flow.fields.sort_by_key(|v| v.position);
    preserve_invalid
}

fn write_scope_bindings(node: &mut Node, state: &VisitState<'_, '_>, bindings: ScopeBindings) {
    if state.flows.is_some() {
        node.set_bindings(bindings.all, bindings.rebindings);
        return;
    }
    set_optional_json_detail(
        node,
        NodeDetailKey::BINDINGS,
        (!bindings.all.is_empty()).then(|| json!(bindings.all)),
    );
    set_optional_json_detail(
        node,
        NodeDetailKey::REBINDINGS,
        (!bindings.rebindings.is_empty()).then(|| json!(bindings.rebindings)),
    );
}

impl ScopePublication<'_> {
    pub(super) fn publish(
        self,
        context: &VisitContext<'_>,
        state: &mut VisitState<'_, '_>,
        facts: &mut Facts,
    ) {
        let ScopePublication {
            root,
            owner,
            node_index,
            name,
            mut bindings,
            module_outputs,
            flow: mut prepared_flow,
            reserved_flow_slot,
            metrics,
            integrity,
        } = self;
        let Some(node) = node_index
            .and_then(|index| facts.nodes.get_mut(index))
            .filter(|node| node.id == *owner)
        else {
            return;
        };
        let mut empty_flow = crate::semantic::types::model::ValueFlowFacts::default();
        let flow = prepared_flow.as_deref_mut().unwrap_or(&mut empty_flow);
        merge_scope_projections(&owner, context, state, node, flow);

        let mut visibility_exports = None;
        let mut preserve_invalid = false;
        if name.is_none() {
            let exports = match module_outputs {
                Some((exports, lazy_exports)) => {
                    let has_lazy = lazy_exports
                        .as_array()
                        .is_some_and(|entries| !entries.is_empty());
                    set_optional_json_detail(
                        node,
                        NodeDetailKey::LAZY_EXPORTS,
                        has_lazy.then_some(lazy_exports),
                    );
                    Some(exports)
                }
                None => {
                    context
                        .profile
                        .module_exports_with_bindings(root, context.source, &bindings)
                }
            };
            visibility_exports = exports.clone();
            set_optional_json_detail(
                node,
                NodeDetailKey::EXPORTS,
                exports.filter(|e| !e.is_empty()).map(|e| json!(e)),
            );
            state.record_root_summary(&bindings);
            bindings.all.extend(node.binding_names().map(str::to_owned));
            bindings
                .rebindings
                .extend(node.rebinding_names().map(str::to_owned));
            bindings.all.sort();
            bindings.all.dedup();
            bindings.rebindings.sort();
            bindings.rebindings.dedup();
            preserve_invalid = merge_previous_scope_flow(context, state, node, flow);
        } else if node.kind == crate::models::tags::NodeKind::ModuleDeclaration {
            let exports =
                context
                    .profile
                    .module_exports_with_bindings(root, context.source, &bindings);
            set_optional_json_detail(
                node,
                NodeDetailKey::EXPORTS,
                exports.filter(|e| !e.is_empty()).map(|e| json!(e)),
            );
        }

        let flow_is_empty = flow.is_empty();
        let mut fact_limit_exceeded = flow.fact_limit_exceeded;
        write_scope_bindings(node, state, bindings);
        if !preserve_invalid && !flow_is_empty {
            let boxed = prepared_flow.unwrap_or_else(|| Box::new(empty_flow));
            fact_limit_exceeded = state.write_scope_flow(node, context, boxed);
        } else if !preserve_invalid && reserved_flow_slot {
            set_optional_json_detail(node, NodeDetailKey::VALUE_FLOW, None);
        }

        node.ensure_details_object();
        let fingerprints = metrics.and_then(|metrics| metrics.publish(node));
        integrity.publish(
            node,
            context.syntax.as_deref(),
            context.profile,
            (root, context.source),
        );
        if fact_limit_exceeded {
            node.set_detail(NodeDetailKey::FACT_LIMIT_EXCEEDED, json!(true));
        }
        if let Some(entry) = fingerprints {
            facts.push_fingerprints(entry);
        }
        if let Some(exports) = visibility_exports.as_deref() {
            context
                .profile
                .finalize_file_visibility(root, context.source, facts, exports);
        }
    }
}
