use super::bindings::binding_scope_kind;
use super::places::PlaceScopes;
use super::syntax::ScopeBindings;
use super::walk::walk_in_order_with_ancestors;
use crate::languages::{routes, types::SyntaxContext};
use crate::models::{details::NodeDetailKey, Diagnostic, Facts};
#[cfg(feature = "lang-typescript")]
use serde_json::json;
use std::collections::HashMap;
#[cfg(feature = "lang-typescript")]
use std::collections::HashSet;
use tree_sitter::Node as Syntax;

mod declaration;
use declaration::{classify_declaration_kind, emit_node_references};
pub(super) mod model;
mod publication;
#[cfg(feature = "lang-python")]
use model::PythonAction;
use model::{ScopeFrame, ScopeTraversal, SinglePassExtractor, VisitedNode};
use publication::{VisitContext, VisitState};

impl<'src> SinglePassExtractor<'src> {
    #[cfg(feature = "lang-python")]
    fn init_python_class_bindings<'tree>(
        &mut self,
        node: Syntax<'tree>,
        deferred_python: bool,
    ) -> Option<routes::PythonClassBindings<'tree, 'tree>>
    where
        'src: 'tree,
    {
        let has_class = self.profile.id() == "python" && self.source.contains("class");
        if !has_class || node.kind() != "module" || node.has_error() || deferred_python {
            return None;
        }
        let registration = crate::languages::programming::python::has_class_registration_import();
        let orm = self.language_context.semantic_rules.iter().any(|rule| {
            rule.active
                && matches!(
                    &rule.rule.operation,
                    crate::languages::manifests::SemanticOperation::ClassDefaultTable { language, .. }
                        if language == "python"
                )
        });
        if !(registration || orm) {
            return None;
        }
        self.route_context.set_defer_python_orm();
        Some(routes::PythonClassBindings::new(
            node,
            self.source,
            registration,
        ))
    }

    #[cfg(feature = "lang-python")]
    fn finalize_python_visit<'a>(
        context: &VisitContext<'a>,
        state: &mut VisitState<'_, '_>,
        facts: &mut Facts,
        deferred: Vec<PythonAction<'a>>,
        lexical: Option<routes::RouteContext>,
        main_guards: Option<crate::languages::programming::python::lexical::MainGuardTracker>,
    ) {
        if let Some(lexical) = lexical {
            finish_python_actions(context, state, facts, deferred, &lexical);
            crate::languages::programming::python::extract_class_method_registrations(
                facts, &lexical,
            );
        } else if context.language == "python" {
            crate::languages::programming::python::extract_class_method_registrations(
                facts,
                context.route_context,
            );
        }
        if let (Some(tracker), Some(bindings)) = (main_guards, state.root_summary.as_ref()) {
            tracker.finish(context.module, bindings, facts);
        }
    }

    pub(super) fn visit(
        &mut self,
        node: Syntax<'_>,
        scopes: &mut Vec<String>,
        owner: &str,
        facts: &mut Facts,
    ) -> ScopeBindings {
        let deferred_python = self.profile.id() == "python" && self.route_context.uses_main_walk();
        let mut summary_builder = deferred_python.then(|| {
            routes::RouteContextBuilder::for_main_walk(node, self.source, self.language_context)
        });
        #[cfg(feature = "lang-python")]
        let mut class_bindings = self.init_python_class_bindings(node, deferred_python);
        let prepared_root_bindings = self
            .file
            .take_root_bindings()
            .filter(|(root, _)| *root == node.id())
            .map(|(_, bindings)| bindings);
        let prepared_scope_bindings = if self.profile.id() == "python" {
            self.route_context.take_python_bindings()
        } else {
            HashMap::new()
        };
        let context = VisitContext {
            root_id: node.id(),
            source: self.source,
            path: self.path,
            profile: self.profile,
            language: self.profile.id(),
            route_extraction_enabled: self.profile.route_extraction_enabled(),
            language_context: self.language_context,
            rule_ir: &self.rule_ir,
            route_context: &self.route_context,
            deferred_python,
            syntax: self.profile.syntax_grammar_spec().map(|spec| {
                spec.compile_cached(&node.language())
                    .expect("syntax spec validated before parsing")
            }),
            file: &self.file,
            module: self.module,
            offset: self.offset,
        };
        let mut state = VisitState {
            symbols: &mut self.symbols,
            ids: &mut self.ids,
            flows: &mut self.flows,
            root_summary: None,
            prepared_root_bindings,
            prepared_scope_bindings,
            projections: HashMap::new(),
        };
        let mut scope_traversal = ScopeTraversal {
            frames: Vec::new(),
            scopes,
            #[cfg(feature = "lang-python")]
            deferred: Vec::new(),
        };
        #[cfg(feature = "lang-python")]
        let mut main_guards = (context.language == "python")
            .then(crate::languages::programming::python::lexical::MainGuardTracker::default);
        walk_in_order_with_ancestors(node, false, &mut |node, ancestors, entering| {
            let node_kind = node.kind();
            #[cfg(feature = "lang-python")]
            if entering {
                if let Some(tracker) = &mut main_guards {
                    tracker.observe(node, context.source);
                }
            }
            if let Some(builder) = &mut summary_builder {
                let prepared_bindings = builder.observe_with_kind(node, node_kind, entering);
                if !entering && prepared_bindings {
                    state
                        .prepared_scope_bindings
                        .extend(builder.take_bindings(node).map(|b| (node.id(), b)));
                }
            }
            #[cfg(feature = "lang-python")]
            if let Some(builder) = &mut class_bindings {
                builder.observe(node, node_kind, ancestors, entering);
            }
            scope_traversal.visit_event(
                &context,
                &mut state,
                VisitedNode {
                    node,
                    kind: node_kind,
                    ancestors,
                },
                owner,
                facts,
                entering,
            );
        });
        #[cfg(feature = "lang-python")]
        {
            let lexical = summary_builder
                .map(routes::RouteContextBuilder::finish)
                .or_else(|| class_bindings.map(routes::PythonClassBindings::finish));
            Self::finalize_python_visit(
                &context,
                &mut state,
                facts,
                scope_traversal.deferred,
                lexical,
                main_guards,
            );
        }
        #[cfg(feature = "lang-typescript")]
        if matches!(context.language, "typescript" | "javascript") {
            crate::languages::programming::typescript::finalize_configured_projections(
                facts,
                state.flows.as_deref_mut(),
                context.file,
            );
        }
        state.root_summary.unwrap_or(ScopeBindings {
            all: Vec::new(),
            rebindings: Vec::new(),
        })
    }
}

impl<'a> ScopeTraversal<'_, 'a> {
    fn visit_exit_event(
        &mut self,
        context: &VisitContext<'a>,
        state: &mut VisitState<'_, '_>,
        event: VisitedNode<'a, '_>,
        owner: &str,
        facts: &mut Facts,
    ) {
        let node = event.node;
        if context.language == "python"
            && self
                .frames
                .first()
                .is_some_and(|root| root.suspended_at == Some(node.id()))
            && module_export_exit_kind(event.kind)
        {
            if let Some(root) = self.frames.first_mut() {
                root.observe_module_event(node, false);
            }
        }
        if route_candidate(
            context.route_extraction_enabled,
            context.language,
            event.kind,
        ) {
            self.extract_exit_routes(context, state, event, owner, facts);
        }
        self.exit_traversal_frames(context.language, node);
        if let Some(frame) = self.frames.pop_if(|frame| frame.root.id() == node.id()) {
            let named_scope = frame.name.is_some();
            #[cfg(feature = "lang-python")]
            if context.deferred_python {
                self.deferred.push(PythonAction::Publication(Box::new(
                    frame.prepare_publication(context, state),
                )));
            } else {
                frame.publish(context, state, facts);
            }
            #[cfg(not(feature = "lang-python"))]
            frame.publish(context, state, facts);
            if named_scope {
                self.scopes.pop();
            }
        } else if let Some(last) = self.frames.last_mut() {
            last.exit_metrics(node.id());
        }
    }

    fn extract_exit_routes(
        &mut self,
        context: &VisitContext<'a>,
        state: &mut VisitState<'_, '_>,
        event: VisitedNode<'a, '_>,
        owner: &str,
        facts: &mut Facts,
    ) {
        let node_owner = self
            .frames
            .last()
            .map_or(owner, |frame| frame.owner.as_ref());
        let ctx = SyntaxContext::with_traversal(
            event.node,
            context.source,
            node_owner,
            context.offset,
            &context.file.state,
            event.kind,
            event.ancestors,
        );
        #[cfg(feature = "lang-python")]
        if context.deferred_python {
            if let Some(event) = crate::languages::programming::python::prepare_deferred_event(
                &ctx,
                facts,
                state.symbols,
                context.language_context,
                context.rule_ir,
            ) {
                self.deferred.push(PythonAction::Candidate(event));
            }
            return;
        }
        #[cfg(feature = "lang-python")]
        if context.language == "python"
            && context.route_context.defer_python_orm()
            && event.kind == "class_definition"
            && event.node.child_by_field_name("superclasses").is_some()
        {
            self.deferred.push(PythonAction::Orm {
                node: event.node,
                owner: std::sync::Arc::from(node_owner),
                frontiers: (facts.nodes.len(), facts.edges.len(), facts.references.len()),
            });
        }
        let extraction = crate::languages::RuleExtraction {
            rules: context.language_context,
            rule_ir: context.rule_ir,
            routes: context.route_context,
        };
        state.with_route_sinks(|symbols, projections| {
            context.profile.extract_routes_with_typed_projections(
                &ctx,
                facts,
                symbols,
                &extraction,
                projections,
            )
        });
    }

    fn exit_traversal_frames(&mut self, language: &str, node: Syntax<'a>) {
        if language == "python" {
            let mut first_effective_frame = self.frames.len();
            for (index, frame) in self.frames.iter().enumerate().rev() {
                if frame
                    .suspended_at
                    .is_some_and(|suspended_at| suspended_at != node.id())
                {
                    break;
                }
                first_effective_frame = index;
            }
            for frame in self.frames.iter_mut().skip(first_effective_frame) {
                frame.exit(node);
            }
        } else {
            for frame in self.frames.iter_mut() {
                frame.exit(node);
            }
        }
    }

    fn enter_module_root_frame(
        &mut self,
        context: &VisitContext<'a>,
        state: &mut VisitState<'_, '_>,
        event: VisitedNode<'a, '_>,
        owner: &str,
        facts: &mut Facts,
        is_boundary: bool,
    ) {
        let (node, node_kind) = (event.node, event.kind);
        let prepared_bindings = state.claim_scope_bindings(node.id(), true);
        let mut frame = ScopeFrame::new(
            node,
            std::sync::Arc::from(owner),
            None,
            state.prepared_root_bindings.is_none().then_some(node_kind),
            false,
            context,
            prepared_bindings,
        );
        frame.enter(node, node_kind, is_boundary);
        if let Some(module_index) = facts.nodes.iter().position(|n| n.id == owner) {
            let module = &mut facts.nodes_mut()[module_index];
            #[cfg(feature = "lang-python")]
            if context.language == "python" {
                let factories = crate::languages::programming::python::collect_logging_factories(
                    node,
                    context.source,
                    context.offset,
                );
                if factories
                    .as_array()
                    .is_some_and(|entries| !entries.is_empty())
                {
                    module.set_detail(NodeDetailKey::PYTHON_LOGGING_FACTORIES, factories);
                }
            }
            #[cfg(feature = "lang-typescript")]
            if matches!(context.language, "javascript" | "typescript" | "vue") {
                let empty_shadows = HashSet::new();
                let shadowed = context
                    .file
                    .state
                    .typescript()
                    .map_or(&empty_shadows, |state| &*state.shadowed_require_scopes);
                module.set_detail(
                    NodeDetailKey::COMMONJS_BINDINGS,
                    json!(
                        crate::languages::programming::typescript::commonjs_bindings(
                            node,
                            context.source,
                            context.offset,
                            shadowed,
                        )
                    ),
                );
            }
            if context.language == "python" {
                module.set_detail(NodeDetailKey::LAZY_EXPORTS, serde_json::Value::Null);
            }
            module.set_detail(NodeDetailKey::EXPORTS, serde_json::Value::Null);
            frame.bind_module_node(module_index, module.reserve_scope_slots());
        }
        self.frames.push(frame);
    }

    fn visit_event(
        &mut self,
        context: &VisitContext<'a>,
        state: &mut VisitState<'_, '_>,
        event: VisitedNode<'a, '_>,
        owner: &str,
        facts: &mut Facts,
        entering: bool,
    ) {
        if !entering {
            self.visit_exit_event(context, state, event, owner, facts);
            return;
        }
        let (node, node_kind) = (event.node, event.kind);
        let is_boundary = scope_boundary_kind(context.language, node_kind);
        let syntax_kind = context
            .syntax
            .as_ref()
            .and_then(|syntax| syntax.classify(node.kind_id()));
        for frame in self.frames.iter_mut() {
            if frame.suspended_at.is_some() {
                frame.enter_suspended(node);
            } else {
                frame.enter(node, node_kind, is_boundary);
            }
        }
        if context.language == "python"
            && self
                .frames
                .first()
                .is_some_and(|root| root.suspended_at.is_none())
            && module_export_enter_kind(node_kind)
        {
            if let Some(root) = self.frames.first_mut() {
                root.observe_module_event(node, true);
            }
        }
        let module_root = node.id() == context.root_id;
        if module_root {
            self.enter_module_root_frame(context, state, event, owner, facts, is_boundary);
        }
        if node.is_error() || node.is_missing() {
            record_syntax_diagnostic(context, node, facts);
        }
        let kind = classify_declaration_kind(context, event, syntax_kind);
        if let Some(kind) = kind {
            self.enter_declaration_node(context, state, event, facts, kind, (owner, is_boundary));
        } else if !module_root {
            if let Some(last) = self.frames.last_mut() {
                last.enter_metrics(node, node_kind, context);
            }
        }
        let node_owner = self.frames.last().map(|frame| frame.owner.clone());
        let node_owner = node_owner.as_deref().unwrap_or(owner);
        let owner_receiver = self
            .frames
            .last()
            .and_then(|frame| frame.receiver_name.clone());
        let places = PlaceScopes(&mut self.frames);
        emit_node_references(
            context,
            event,
            syntax_kind,
            node_owner,
            owner_receiver.as_deref(),
            places,
            facts,
        );
    }
}

fn record_syntax_diagnostic<'a>(context: &VisitContext<'a>, node: Syntax<'a>, facts: &mut Facts) {
    let is_ts_grammar_gap = context.language == "typescript" && {
        let line_text = context
            .source
            .lines()
            .nth(node.start_position().row)
            .unwrap_or("");
        line_text.contains("import(")
            || line_text.contains("readonly [")
            || line_text.contains("readonly (")
    };
    if !is_ts_grammar_gap {
        facts.push_error(Diagnostic {
            path: context.path.into(),
            line: node.start_position().row + context.offset + 1,
            message: format!(
                "syntax {} at column {}",
                node.kind(),
                node.start_position().column + 1
            ),
        });
    }
}
fn route_candidate(enabled: bool, language: &str, node_kind: &str) -> bool {
    if !enabled {
        return false;
    }
    match language {
        "python" => matches!(
            node_kind,
            "function_definition"
                | "class_definition"
                | "call"
                | "assignment"
                | "delete_statement"
                | "augmented_assignment"
        ),
        "javascript" | "typescript" | "vue" => matches!(
            node_kind,
            "method_definition"
                | "method_declaration"
                | "call_expression"
                | "object"
                | "member_expression"
        ),
        _ => true,
    }
}

#[cfg(feature = "lang-python")]
fn finish_python_actions(
    context: &VisitContext<'_>,
    state: &mut VisitState<'_, '_>,
    facts: &mut Facts,
    actions: Vec<PythonAction<'_>>,
    lexical: &routes::RouteContext,
) {
    let base = (facts.nodes.len(), facts.edges.len(), facts.references.len());
    let mut node_batches = Vec::new();
    let mut edge_batches = Vec::new();
    let mut reference_batches = Vec::new();
    for action in actions {
        match action {
            PythonAction::Publication(publication) => (*publication).publish(context, state, facts),
            PythonAction::Orm {
                node,
                owner,
                frontiers,
            } => {
                let before = (facts.nodes.len(), facts.edges.len(), facts.references.len());
                let ctx = SyntaxContext::new(
                    node,
                    context.source,
                    &owner,
                    context.offset,
                    &context.file.state,
                );
                crate::languages::programming::python::finish_default_table(
                    &ctx,
                    facts,
                    context.language_context,
                    lexical,
                );
                node_batches.push((frontiers.0, facts.nodes.len() - before.0));
                edge_batches.push((frontiers.1, facts.edges.len() - before.1));
                reference_batches.push((frontiers.2, facts.references.len() - before.2));
            }
            PythonAction::Candidate(event) => {
                let before = (facts.nodes.len(), facts.edges.len(), facts.references.len());
                let ctx = SyntaxContext::new(
                    event.node,
                    context.source,
                    &event.owner,
                    context.offset,
                    &context.file.state,
                );
                let extraction = crate::languages::RuleExtraction {
                    rules: context.language_context,
                    rule_ir: context.rule_ir,
                    routes: lexical,
                };
                state.with_route_sinks(|symbols, projections| {
                    crate::languages::programming::python::finish_deferred_event(
                        &event,
                        &ctx,
                        facts,
                        symbols,
                        &extraction,
                        projections,
                    )
                });
                node_batches.push((event.frontiers.0, facts.nodes.len() - before.0));
                edge_batches.push((event.frontiers.1, facts.edges.len() - before.1));
                reference_batches.push((event.frontiers.2, facts.references.len() - before.2));
            }
        }
    }
    facts.remap_deferred_nodes(base.0, &node_batches);
    facts.restore_append_order(base, node_batches, edge_batches, reference_batches);
}

fn module_export_enter_kind(kind: &str) -> bool {
    matches!(
        kind,
        "function_definition"
            | "class_definition"
            | "lambda"
            | "assignment"
            | "augmented_assignment"
            | "delete_statement"
            | "import_statement"
            | "import_from_statement"
            | "for_statement"
            | "named_expression"
            | "as_pattern"
    )
}

fn module_export_exit_kind(kind: &str) -> bool {
    matches!(kind, "function_definition" | "class_definition" | "lambda")
}

fn scope_boundary_kind(language: &str, kind: &str) -> bool {
    match language {
        "python" => matches!(kind, "function_definition" | "class_definition" | "lambda"),
        "rust" => matches!(
            kind,
            "function_item"
                | "function_signature_item"
                | "closure_expression"
                | "impl_item"
                | "trait_item"
                | "mod_item"
        ),
        "javascript" | "typescript" | "vue" => matches!(
            kind,
            "function_declaration"
                | "function_expression"
                | "generator_function_declaration"
                | "generator_function"
                | "generator_function_expression"
                | "arrow_function"
                | "method_definition"
                | "method_declaration"
                | "class_declaration"
                | "class"
        ),
        _ => binding_scope_kind(kind),
    }
}

#[cfg(all(test, feature = "lang-python"))]
mod tree_cursor_walk_tests {
    use super::*;
    use crate::ast::walk::walk_in_order;

    fn reference_walk<'tree>(
        node: Syntax<'tree>,
        reversed: bool,
        events: &mut Vec<(String, usize, usize, bool)>,
    ) {
        events.push((
            node.kind().to_owned(),
            node.start_byte(),
            node.end_byte(),
            true,
        ));
        let mut children: Vec<_> = node.named_children(&mut node.walk()).collect();
        if reversed {
            children.reverse();
        }
        for child in children {
            reference_walk(child, reversed, events);
        }
        events.push((
            node.kind().to_owned(),
            node.start_byte(),
            node.end_byte(),
            false,
        ));
    }

    #[test]
    fn tree_cursor_walk_preserves_named_node_events_in_both_directions() {
        let source =
            "import os\nx = call(1, [2, 3])\ndef f(a):\n    if a:\n        return {'x': a}\n";
        let mut parser = tree_sitter::Parser::new();
        parser
            .set_language(&crate::languages::programming::python::language())
            .expect("Python grammar");
        let tree = parser.parse(source, None).expect("Python syntax tree");
        let root = tree.root_node();

        for reversed in [false, true] {
            let mut expected = Vec::new();
            reference_walk(root, reversed, &mut expected);
            let mut actual = Vec::new();
            walk_in_order(root, reversed, &mut |node, entering| {
                actual.push((
                    node.kind().to_owned(),
                    node.start_byte(),
                    node.end_byte(),
                    entering,
                ));
            });
            assert_eq!(actual, expected, "reversed={reversed}");
            let mut actual_with_ancestors = Vec::new();
            walk_in_order_with_ancestors(root, reversed, &mut |node, ancestors, entering| {
                assert_eq!(ancestors.last().copied(), node.parent());
                actual_with_ancestors.push((
                    node.kind().to_owned(),
                    node.start_byte(),
                    node.end_byte(),
                    entering,
                ));
            });
            assert_eq!(
                actual_with_ancestors, expected,
                "ancestors reversed={reversed}"
            );
        }
    }
}
