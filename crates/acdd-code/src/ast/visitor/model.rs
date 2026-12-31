use super::publication::{ScopePublication, VisitContext, VisitState};
use crate::ast::bindings::{binding_scope_kind, BindingCollector};
use crate::ast::places::FrameSites;
use crate::ast::scope_analysis::{ScopeAnalysis, ScopeEvent};
use crate::ast::syntax::{text, ScopeBindings};
use crate::languages::{
    context::{FileContext, LanguageContext, RuleIRHandle},
    profile::language_profile::LanguageProfile,
    routes,
};
use crate::models::Facts;
use crate::semantic::typed_facts::FlowStore;
use std::collections::{HashMap, HashSet};
use tree_sitter::Node as Syntax;

pub(crate) struct SinglePassExtractor<'a> {
    pub(in crate::ast) source: &'a str,
    pub(in crate::ast) path: &'a str,
    pub(in crate::ast) profile: &'a dyn LanguageProfile,
    pub(in crate::ast) language_context: &'a LanguageContext,
    pub(in crate::ast) rule_ir: RuleIRHandle,
    pub(in crate::ast) route_context: routes::RouteContext,
    pub(in crate::ast) file: FileContext,
    pub(in crate::ast) module: &'a str,
    pub(in crate::ast) offset: usize,
    pub(in crate::ast) symbols: HashMap<usize, String>,
    pub(in crate::ast) ids: HashSet<String>,
    pub(in crate::ast) flows: Option<&'a mut FlowStore>,
}
#[derive(Clone, Copy)]
pub(super) struct VisitedNode<'a, 'anc> {
    pub(super) node: Syntax<'a>,
    pub(super) kind: &'static str,
    pub(super) ancestors: &'anc [Syntax<'a>],
}
pub(super) struct ScopeTraversal<'scope, 'a> {
    pub(super) frames: Vec<ScopeFrame<'a>>,
    pub(super) scopes: &'scope mut Vec<String>,
    pub(super) hook:
        Option<&'scope mut (dyn crate::languages::profile::language_profile::VisitHook<'a> + 'a)>,
    pub(super) deferred_publications: Vec<ScopePublication<'a>>,
}

pub(super) struct ScopeFrame<'a> {
    pub(super) root: Syntax<'a>,
    pub(super) owner: std::sync::Arc<str>,
    pub(super) receiver_name: Option<std::sync::Arc<str>>,
    pub(super) node_index: Option<usize>,
    pub(super) name: Option<std::sync::Arc<str>>,
    pub(super) metadata_return: Option<crate::semantic::types::primitives::TypeExpr>,
    pub(super) metadata_ownership:
        Option<crate::semantic::types::framework_facts::ObjectOwnershipFact>,
    pub(super) bindings: Option<BindingCollector<'a, 'a>>,
    pub(super) prepared_bindings: Option<ScopeBindings>,
    pub(super) analysis: Option<ScopeAnalysis<'a, 'a>>,
    pub(super) legacy_flow: Option<crate::semantic::types::model::ValueFlowFacts>,
    pub(super) metrics: Option<crate::ast::fingerprints::CallableMetricsTracker>,
    pub(super) integrity: crate::ast::visitor::integrity_facts::IntegrityTracker,
    pub(super) reserved_flow_slot: bool,
    pub(super) suspended_at: Option<usize>,
    /// Whether the analysis needs the events under `suspended_at`.
    forwards_suspended: bool,
    /// Binding sites behind `mutates` places that this frame introduces.
    pub(super) places: FrameSites,
}
impl AsRef<FrameSites> for ScopeFrame<'_> {
    fn as_ref(&self) -> &FrameSites {
        &self.places
    }
}
impl AsMut<FrameSites> for ScopeFrame<'_> {
    fn as_mut(&mut self) -> &mut FrameSites {
        &mut self.places
    }
}
impl<'a> ScopeFrame<'a> {
    pub(super) fn new(
        root: Syntax<'a>,
        owner: std::sync::Arc<str>,
        name: Option<std::sync::Arc<str>>,
        collect_bindings_kind: Option<&'static str>,
        is_callable: bool,
        context: &VisitContext<'a>,
        prepared_bindings: Option<ScopeBindings>,
    ) -> Self {
        Self {
            root,
            owner,
            node_index: None,
            receiver_name: None,
            name,
            metadata_return: None,
            metadata_ownership: None,
            bindings: collect_bindings_kind
                .filter(|_| {
                    prepared_bindings.is_none()
                        && !(context.deferred_visit
                            && (root.id() == context.root_id
                                || binding_scope_kind(context.syntax.as_deref(), root.kind_id())))
                })
                .map(|_| {
                    BindingCollector::new_with_syntax(root, context.source, context.syntax.clone())
                }),
            prepared_bindings,
            analysis: context
                .profile
                .scope_analysis(root, context.source, context.file)
                .or_else(|| {
                    context
                        .syntax
                        .as_ref()
                        .filter(|compiled| compiled.has_value_flow_selectors())
                        .map(|compiled| {
                            ScopeAnalysis::from_visitor(
                                crate::languages::support::value_flow_core::GenericScopeAnalysis::new(
                                    root,
                                    context.source,
                                    std::sync::Arc::clone(compiled),
                                    context.profile.type_syntax(),
                                ),
                            )
                        })
                }),
            legacy_flow: None,
            metrics: is_callable.then(crate::ast::fingerprints::CallableMetricsTracker::default),
            integrity: Default::default(),
            reserved_flow_slot: false,
            suspended_at: None,
            forwards_suspended: false,
            places: FrameSites::new(root),
        }
    }
    /// An anonymous scope has no node to publish onto, so its integrity facts belong to the enclosing `parent`.
    pub(super) fn fold_into(&mut self, parent: &mut Self) {
        if self.node_index.is_none() {
            parent.integrity.absorb(std::mem::take(&mut self.integrity));
        }
    }
    pub(super) fn stamp_loop_context(
        &self,
        node_id: usize,
        references: &mut [crate::models::Reference],
    ) {
        let Some(metrics) = self.metrics.as_ref() else {
            return;
        };
        let in_loop = metrics.in_loop();
        let is_loop_callback = metrics.is_loop_callback_node(node_id);
        if !in_loop && !is_loop_callback {
            return;
        }
        for reference in references {
            if in_loop
                || matches!(
                    reference.receiver_hint,
                    Some(crate::models::ReceiverHint::ValuePosition)
                )
            {
                reference.in_loop = true;
            }
        }
    }

    pub(super) fn enter_metrics(
        &mut self,
        node: Syntax<'a>,
        node_kind: &str,
        context: &VisitContext<'_>,
    ) {
        if let Some(syntax) = context.syntax.as_deref() {
            let at = (context.source, context.offset);
            let in_loop = self
                .metrics
                .as_ref()
                .is_some_and(crate::ast::fingerprints::CallableMetricsTracker::in_loop);
            self.integrity
                .observe(node, node_kind, syntax, at, context.profile, in_loop);
        }
        if let Some(metrics) = &mut self.metrics {
            crate::ast::fingerprints::CallableMetricsTracker::enter(
                metrics,
                node,
                node_kind,
                self.root.id(),
                (context.source, context.offset),
                context.syntax.as_deref(),
                context.profile.reserved_words(),
            );
        }
    }
    pub(super) fn exit_metrics(&mut self, node_id: usize) {
        if let Some(metrics) = &mut self.metrics {
            crate::ast::fingerprints::CallableMetricsTracker::exit(metrics, node_id);
        }
    }
    /// Attach the frame to its module graph node and its reserved flow slot.
    pub(super) fn bind_module_node(&mut self, node_index: usize, reserved_flow_slot: bool) {
        self.node_index = Some(node_index);
        self.reserved_flow_slot = reserved_flow_slot;
    }

    pub(super) fn enter(&mut self, node: Syntax<'a>, node_kind: &str, is_boundary: bool) {
        if let Some(bindings) = &mut self.bindings {
            bindings.enter(node);
        }
        if let Some(analysis) = &mut self.analysis {
            analysis.visit(ScopeEvent::Enter(node, node_kind));
        }
        if is_boundary && node.id() != self.root.id() {
            self.suspended_at = Some(node.id());
            self.forwards_suspended = self
                .analysis
                .as_ref()
                .is_some_and(ScopeAnalysis::wants_suspended);
        }
    }
    pub(super) fn observe_module_event(
        &mut self,
        node: Syntax<'a>,
        syntax: Option<&crate::languages::types::CompiledSyntaxGrammar>,
        entering: bool,
    ) {
        if syntax.is_some_and(|s| {
            s.has_flag(
                self.root.kind_id(),
                crate::languages::types::KindFlag::ModuleScope,
            )
        }) {
            if let Some(analysis) = &mut self.analysis {
                analysis.visit(ScopeEvent::Module(node, entering));
            }
        }
    }
    pub(super) fn enter_suspended(&mut self, node: Syntax<'a>) {
        if let Some(analysis) = self.analysis.as_mut().filter(|_| self.forwards_suspended) {
            analysis.visit(ScopeEvent::EnterSuspended(node));
        }
    }
    pub(super) fn exit(&mut self, node: Syntax<'a>) {
        if let Some(suspended_at) = self.suspended_at {
            if suspended_at != node.id() {
                if let Some(analysis) = self.analysis.as_mut().filter(|_| self.forwards_suspended) {
                    analysis.visit(ScopeEvent::ExitSuspended(node));
                }
                return;
            }
            self.suspended_at = None;
        }
        if let Some(bindings) = &mut self.bindings {
            bindings.exit();
        }
        if let Some(analysis) = &mut self.analysis {
            analysis.visit(ScopeEvent::Exit(node));
        }
    }
    pub(super) fn resolve_publication_bindings(
        &mut self,
        context: &VisitContext<'_>,
        state: &mut VisitState<'_, '_>,
    ) -> ScopeBindings {
        let prepared = state.take_publication_bindings(
            self.root.id(),
            self.name.is_none(),
            self.prepared_bindings.take(),
        );
        if let Some(bindings) = prepared {
            return bindings;
        }
        let non_scope = context.syntax.as_ref().is_some_and(|syntax| {
            !syntax
                .classify(self.root.kind_id())
                .is_some_and(|kind| kind.is_scope())
        });
        if non_scope {
            return ScopeBindings {
                all: Vec::new(),
                rebindings: Vec::new(),
            };
        }
        if self.analysis.is_some() || context.syntax.is_some() {
            self.bindings
                .take()
                .expect("unprepared scope collects bindings")
                .finish()
        } else {
            context.profile.bindings(self.root, context.source)
        }
    }

    pub(super) fn prepare_publication(
        mut self,
        context: &VisitContext<'_>,
        state: &mut VisitState<'_, '_>,
    ) -> ScopePublication<'a> {
        let mut bindings = self.resolve_publication_bindings(context, state);
        let mut module_outputs = None;
        let mut flow = if let Some(analysis) = self.analysis {
            if self.name.is_none() {
                module_outputs = analysis.module_exports(&bindings);
            }
            let is_module = context.syntax.as_deref().is_some_and(|s| {
                s.has_flag(
                    self.root.kind_id(),
                    crate::languages::types::KindFlag::ModuleScope,
                )
            });
            let (flow, aliases) = analysis.finish(is_module);
            if let Some(aliases) = aliases.filter(|_| is_module) {
                bindings.rebindings.retain(|name| !aliases.contains(name));
            }
            flow
        } else if let Some(flow) = self.legacy_flow {
            flow
        } else {
            context
                .profile
                .value_flow_with_context(self.root, context.source, context.file)
        };
        if flow.return_type.is_none() {
            flow.return_type = self.metadata_return;
        }
        if let Some(ownership) = self.metadata_ownership {
            flow.object_ownership = Some(ownership);
        }
        flow.offset_lines(context.offset);
        if let Some(framework) = flow.framework.as_mut() {
            for template in framework.template_contexts_mut() {
                template.target_path = crate::languages::profile::resolve_template_target(
                    context.path,
                    &template.target,
                    context.language_context,
                );
            }
        }
        ScopePublication {
            root: self.root,
            owner: self.owner,
            node_index: self.node_index,
            name: self.name,
            reserved_flow_slot: self.reserved_flow_slot,
            flow: (!(flow.is_empty() && flow.return_position.is_none())).then(|| Box::new(flow)),
            bindings,
            integrity: self.integrity,
            metrics: self
                .metrics
                .map(crate::ast::fingerprints::CallableMetricsTracker::finish),
            module_outputs,
        }
    }

    pub(super) fn publish(
        self,
        context: &VisitContext<'_>,
        state: &mut VisitState<'_, '_>,
        facts: &mut Facts,
    ) {
        self.prepare_publication(context, state)
            .publish(context, state, facts);
    }
}

pub(super) fn syntax_doc(context: &VisitContext<'_>, node: Syntax<'_>) -> String {
    let doc = context
        .profile
        .body_doc_comment(node, context.source)
        .unwrap_or_else(|| {
            crate::ast::declarations::doc_comment(node, context.source, context.syntax.as_deref())
        });
    if !doc.is_empty() {
        return doc;
    }
    if let Some(syntax) = &context.syntax {
        node.prev_named_sibling()
            .filter(|comment| {
                syntax
                    .classify(comment.kind_id())
                    .is_some_and(|kind| kind.is_comment())
            })
            .map(|comment| text(comment, context.source).to_owned())
            .unwrap_or_default()
    } else {
        String::new()
    }
}
