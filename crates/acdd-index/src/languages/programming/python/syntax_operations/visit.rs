use super::{default_table, receiver_registration};
use crate::languages::{
    context::{LanguageContext, RuleIRHandle},
    manifests::SemanticOperation,
    profile::language_profile::{PublishDeferred, VisitHook, VisitHookFinishArgs},
    routes, RuleExtraction,
};
use crate::models::Facts;
use crate::semantic::types::model::ValueFlowFacts;
use std::collections::HashMap;
use std::sync::Arc;
use tree_sitter::Node as Syntax;

/// Summary-dependent candidate deferred from the main walk.
pub(crate) struct DeferredEvent<'tree> {
    pub(crate) node: Syntax<'tree>,
    pub(crate) owner: String,
    pub(crate) frontiers: (usize, usize, usize),
    pub(crate) reference_frontier: usize,
    pub(crate) declaration: bool,
    pub(crate) registration_guards: Vec<Option<String>>,
    pub(crate) projection: bool,
}

pub(crate) trait DeferredRouteHandler {
    fn prepare<'tree>(
        &self,
        ctx: &crate::languages::types::SyntaxContext<'_, 'tree>,
        facts: &mut Facts,
        symbols: &HashMap<usize, String>,
        rules: &LanguageContext,
        rule_ir: &RuleIRHandle,
    ) -> Option<DeferredEvent<'tree>>;

    fn finish(
        &self,
        event: &DeferredEvent<'_>,
        ctx: &crate::languages::types::SyntaxContext<'_, '_>,
        facts: &mut Facts,
        symbols: &HashMap<usize, String>,
        extraction: &RuleExtraction<'_>,
        projections: &mut HashMap<String, ValueFlowFacts>,
    );
}

enum PythonAction<'tree> {
    Candidate(DeferredEvent<'tree>),
    Orm {
        node: Syntax<'tree>,
        owner: Arc<str>,
        frontiers: (usize, usize, usize),
    },
    Publication(usize),
}

pub(crate) struct PythonVisitHook<'tree> {
    class_bindings: Option<routes::PythonClassBindings<'tree, 'tree>>,
    main_guards: super::super::lexical::MainGuardTracker,
    deferred: Vec<PythonAction<'tree>>,
    handler: &'static (dyn DeferredRouteHandler + Sync),
}

impl<'tree> PythonVisitHook<'tree> {
    pub(crate) fn new<'src>(
        root: Syntax<'tree>,
        source: &'src str,
        syntax: Option<&crate::languages::types::CompiledSyntaxGrammar>,
        language_context: &LanguageContext,
        route_context: &mut routes::RouteContext,
        deferred: bool,
        handler: &'static (dyn DeferredRouteHandler + Sync),
    ) -> Self
    where
        'src: 'tree,
    {
        let has_class = source.contains("class");
        let is_module = syntax.is_some_and(|s| {
            s.has_flag(
                root.kind_id(),
                crate::languages::types::KindFlag::ModuleScope,
            )
        });
        let class_bindings = if has_class && is_module && !root.has_error() && !deferred {
            let registration = receiver_registration::has_class_registration_import();
            let orm = language_context.semantic_rules.iter().any(|rule| {
                rule.active
                    && matches!(
                        &rule.rule.operation,
                        SemanticOperation::ClassDefaultTable { language, .. }
                            if language == "python"
                    )
            });
            if registration || orm {
                route_context.set_defer_python_orm();
                Some(routes::PythonClassBindings::new(root, source, registration))
            } else {
                None
            }
        } else {
            None
        };
        Self {
            class_bindings,
            main_guards: super::super::lexical::MainGuardTracker::default(),
            deferred: Vec::new(),
            handler,
        }
    }
}

impl<'tree> VisitHook<'tree> for PythonVisitHook<'tree> {
    fn on_visit(
        &mut self,
        node: Syntax<'tree>,
        kind: &'static str,
        ancestors: &[Syntax<'tree>],
        source: &str,
        entering: bool,
    ) {
        if entering {
            self.main_guards.observe(node, source);
        }
        if let Some(builder) = &mut self.class_bindings {
            builder.observe(node, kind, ancestors, entering);
        }
    }

    fn defer_publication(&mut self, publication_index: usize) {
        self.deferred
            .push(PythonAction::Publication(publication_index));
    }

    fn on_exit_route(
        &mut self,
        ctx: &crate::languages::types::SyntaxContext<'_, 'tree>,
        facts: &mut Facts,
        symbols: &HashMap<usize, String>,
        extraction: &RuleExtraction<'_>,
        deferred: bool,
    ) -> bool {
        if deferred {
            if let Some(event) =
                self.handler
                    .prepare(ctx, facts, symbols, extraction.rules, extraction.rule_ir)
            {
                self.deferred.push(PythonAction::Candidate(event));
            }
            return true;
        }
        if extraction.routes.defer_python_orm()
            && ctx.syntax.is_some_and(|s| {
                s.classify(ctx.node.kind_id())
                    .and_then(|k| k.declaration_role())
                    == Some(crate::languages::types::DeclarationRole::Class)
            })
            && ctx.node.child_by_field_name("superclasses").is_some()
        {
            self.deferred.push(PythonAction::Orm {
                node: ctx.node,
                owner: Arc::from(ctx.owner),
                frontiers: (facts.nodes.len(), facts.edges.len(), facts.references.len()),
            });
        }
        false
    }

    fn finish(
        self: Box<Self>,
        args: VisitHookFinishArgs<'_, 'tree>,
        lexical: Option<routes::RouteContext>,
        mut root_summary: Option<crate::ast::syntax::ScopeBindings>,
        facts: &mut Facts,
        projections: &mut HashMap<String, ValueFlowFacts>,
        publish: PublishDeferred<'_>,
    ) -> Option<crate::ast::syntax::ScopeBindings> {
        let Self {
            class_bindings,
            main_guards,
            deferred,
            handler,
        } = *self;
        let lexical = lexical.or_else(|| class_bindings.map(routes::PythonClassBindings::finish));
        if let Some(lexical) = lexical {
            finish_python_actions(
                &args,
                facts,
                projections,
                deferred,
                &lexical,
                handler,
                (&mut root_summary, publish),
            );
            receiver_registration::extract_class_method_registrations(facts, &lexical);
        } else {
            receiver_registration::extract_class_method_registrations(facts, args.route_context);
        }
        if let Some(bindings) = root_summary.as_ref() {
            main_guards.finish(args.module, bindings, facts);
        }
        root_summary
    }
}

fn finish_python_actions(
    args: &VisitHookFinishArgs<'_, '_>,
    facts: &mut Facts,
    projections: &mut HashMap<String, ValueFlowFacts>,
    actions: Vec<PythonAction<'_>>,
    lexical: &routes::RouteContext,
    handler: &'static (dyn DeferredRouteHandler + Sync),
    (root_summary, publish): (
        &mut Option<crate::ast::syntax::ScopeBindings>,
        PublishDeferred<'_>,
    ),
) {
    let base = (facts.nodes.len(), facts.edges.len(), facts.references.len());
    let mut node_batches = Vec::new();
    let mut edge_batches = Vec::new();
    let mut reference_batches = Vec::new();
    for action in actions {
        match action {
            PythonAction::Publication(index) => {
                if let Some(summary) = publish(index, facts, projections) {
                    *root_summary = Some(summary);
                }
            }
            PythonAction::Orm {
                node,
                owner,
                frontiers,
            } => {
                let before = (facts.nodes.len(), facts.edges.len(), facts.references.len());
                let ctx = crate::languages::types::SyntaxContext::new(
                    node,
                    args.source,
                    &owner,
                    args.offset,
                    &args.file.state,
                )
                .with_syntax(args.syntax);
                default_table::extract_default_table(&ctx, facts, args.language_context, lexical);
                node_batches.push((frontiers.0, facts.nodes.len() - before.0));
                edge_batches.push((frontiers.1, facts.edges.len() - before.1));
                reference_batches.push((frontiers.2, facts.references.len() - before.2));
            }
            PythonAction::Candidate(event) => {
                let before = (facts.nodes.len(), facts.edges.len(), facts.references.len());
                let ctx = crate::languages::types::SyntaxContext::new(
                    event.node,
                    args.source,
                    &event.owner,
                    args.offset,
                    &args.file.state,
                )
                .with_syntax(args.syntax);
                let extraction = RuleExtraction {
                    rules: args.language_context,
                    rule_ir: args.rule_ir,
                    routes: lexical,
                };
                handler.finish(&event, &ctx, facts, args.symbols, &extraction, projections);
                node_batches.push((event.frontiers.0, facts.nodes.len() - before.0));
                edge_batches.push((event.frontiers.1, facts.edges.len() - before.1));
                reference_batches.push((event.frontiers.2, facts.references.len() - before.2));
            }
        }
    }
    facts.remap_deferred_nodes(base.0, &node_batches);
    facts.restore_append_order(base, node_batches, edge_batches, reference_batches);
}
