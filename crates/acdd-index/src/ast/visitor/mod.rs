use super::declarations::{declaration_signature_if_informative, symbol_metadata_details};
use super::places::{FrameSites, PlaceScopes};
use super::scope_analysis::{ScopeAnalysis, ScopeEvent};
use super::syntax::{
    binding_scope_kind, module_export_enter_kind, module_export_exit_kind, qualified,
    scope_boundary_kind, text, walk_in_order_with_ancestors, BindingCollector, ScopeBindings,
};
use crate::languages::{
    context::{FileContext, LanguageContext, RuleIRHandle},
    profile::LanguageProfile,
    routes,
    types::{CompiledSyntaxKind, SyntaxContext},
};
use crate::models::{details::NodeDetailKey, Diagnostic, Edge, Facts, Node};
use crate::typed_facts::FlowStore;
use acdd_core::contracts::facts::{EntrypointCategory, TestRole};
use serde_json::json;
use std::collections::{HashMap, HashSet};
use tree_sitter::Node as Syntax;

mod publication;
use publication::{ScopePublication, VisitContext, VisitState};

pub(super) struct SinglePassExtractor<'a> {
    pub(super) source: &'a str,
    pub(super) path: &'a str,
    pub(super) profile: &'a dyn LanguageProfile,
    pub(super) language_context: &'a LanguageContext,
    pub(super) rule_ir: RuleIRHandle,
    pub(super) route_context: routes::RouteContext,
    pub(super) file: FileContext,
    pub(super) module: &'a str,
    pub(super) offset: usize,
    pub(super) symbols: HashMap<usize, String>,
    pub(super) ids: HashSet<String>,
    pub(super) flows: Option<&'a mut FlowStore>,
}
#[derive(Clone, Copy)]
struct VisitedNode<'a, 'anc> {
    node: Syntax<'a>,
    kind: &'static str,
    ancestors: &'anc [Syntax<'a>],
}
struct ScopeTraversal<'scope, 'a> {
    frames: Vec<ScopeFrame<'a>>,
    scopes: &'scope mut Vec<String>,
    #[cfg(feature = "lang-python")]
    deferred: Vec<PythonAction<'a>>,
}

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
            Self::visit_event(
                &context,
                &mut state,
                VisitedNode {
                    node,
                    kind: node_kind,
                    ancestors,
                },
                &mut scope_traversal,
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

    fn visit_exit_event<'a>(
        context: &VisitContext<'a>,
        state: &mut VisitState<'_, '_>,
        event: VisitedNode<'a, '_>,
        traversal: &mut ScopeTraversal<'_, 'a>,
        owner: &str,
        facts: &mut Facts,
    ) {
        let node = event.node;
        if context.language == "python"
            && traversal
                .frames
                .first()
                .is_some_and(|root| root.suspended_at == Some(node.id()))
            && module_export_exit_kind(event.kind)
        {
            if let Some(root) = traversal.frames.first_mut() {
                root.observe_module_event(node, false);
            }
        }
        if route_candidate(
            context.route_extraction_enabled,
            context.language,
            event.kind,
        ) {
            Self::extract_exit_routes(context, state, event, traversal, owner, facts);
        }
        Self::exit_traversal_frames(context.language, node, traversal);
        if let Some(frame) = traversal
            .frames
            .pop_if(|frame| frame.root.id() == node.id())
        {
            let named_scope = frame.name.is_some();
            #[cfg(feature = "lang-python")]
            if context.deferred_python {
                traversal.deferred.push(PythonAction::Publication(Box::new(
                    frame.prepare_publication(context, state),
                )));
            } else {
                frame.publish(context, state, facts);
            }
            #[cfg(not(feature = "lang-python"))]
            frame.publish(context, state, facts);
            if named_scope {
                traversal.scopes.pop();
            }
        } else if let Some(last) = traversal.frames.last_mut() {
            last.exit_metrics(node.id());
        }
    }

    fn extract_exit_routes<'a>(
        context: &VisitContext<'a>,
        state: &mut VisitState<'_, '_>,
        event: VisitedNode<'a, '_>,
        traversal: &mut ScopeTraversal<'_, 'a>,
        owner: &str,
        facts: &mut Facts,
    ) {
        let node_owner = traversal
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
                traversal.deferred.push(PythonAction::Candidate(event));
            }
            return;
        }
        #[cfg(feature = "lang-python")]
        if context.language == "python"
            && context.route_context.defer_python_orm()
            && event.kind == "class_definition"
            && event.node.child_by_field_name("superclasses").is_some()
        {
            traversal.deferred.push(PythonAction::Orm {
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

    fn exit_traversal_frames<'a>(
        language: &str,
        node: Syntax<'a>,
        traversal: &mut ScopeTraversal<'_, 'a>,
    ) {
        if language == "python" {
            let mut first_effective_frame = traversal.frames.len();
            for (index, frame) in traversal.frames.iter().enumerate().rev() {
                if frame
                    .suspended_at
                    .is_some_and(|suspended_at| suspended_at != node.id())
                {
                    break;
                }
                first_effective_frame = index;
            }
            for frame in traversal.frames.iter_mut().skip(first_effective_frame) {
                frame.exit(node);
            }
        } else {
            for frame in traversal.frames.iter_mut() {
                frame.exit(node);
            }
        }
    }

    fn enter_module_root_frame<'a>(
        context: &VisitContext<'a>,
        state: &mut VisitState<'_, '_>,
        event: VisitedNode<'a, '_>,
        traversal: &mut ScopeTraversal<'_, 'a>,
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
        traversal.frames.push(frame);
        let Some(module_index) = facts.nodes.iter().position(|n| n.id == owner) else {
            return;
        };
        traversal
            .frames
            .last_mut()
            .expect("module frame entered")
            .node_index = Some(module_index);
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
        let frame = traversal.frames.last_mut().expect("module frame entered");
        frame.reserved_flow_slot = module.reserve_scope_slots();
    }

    fn record_syntax_diagnostic<'a>(
        context: &VisitContext<'a>,
        node: Syntax<'a>,
        facts: &mut Facts,
    ) {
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

    fn build_declaration_details(
        context: &VisitContext<'_>,
        node: Syntax<'_>,
        (kind, name): (&str, &str),
        metadata: &mut crate::languages::types::SymbolMetadata,
        test_role: Option<TestRole>,
        (has_prototype_owner, has_flows): (bool, bool),
    ) -> (
        serde_json::Value,
        Option<Box<crate::typed_facts::NodeSemanticEntry>>,
    ) {
        let source = context.source;
        let mut details = serde_json::Map::new();
        symbol_metadata_details(metadata, kind, &mut details);
        let doc = syntax_doc(context, node);
        if !doc.is_empty() {
            details.insert("doc".into(), json!(doc));
        }
        if let Some(signature) = declaration_signature_if_informative(node, source) {
            details.insert("signature".into(), json!(signature));
        }
        if let Some(test_role) = test_role {
            details.insert(NodeDetailKey::TEST_ROLE.into(), json!(test_role));
        }
        let entrypoint = if test_role == Some(TestRole::TestCase) {
            Some(EntrypointCategory::Test.into())
        } else {
            context
                .profile
                .entrypoint_role(node, source, name, context.file)
        };
        if let Some(entrypoint) = entrypoint {
            details.insert("entrypoint_base".into(), json!(entrypoint.as_str()));
        }
        if has_prototype_owner {
            details.insert("prototype".into(), json!(true));
        }
        #[cfg(feature = "lang-typescript")]
        if context.language == "javascript"
            && crate::languages::programming::typescript::commonjs_default_callable(node, source)
        {
            details.insert("commonjs_default_callable".into(), json!(true));
        }
        let native_semantic = if metadata.param_types.is_empty() {
            None
        } else if has_flows {
            details.insert("param_types".into(), serde_json::Value::Null);
            Some(Box::new(
                crate::typed_facts::NodeSemanticEntry::with_parameters(std::mem::take(
                    &mut metadata.param_types,
                )),
            ))
        } else {
            details.insert("param_types".into(), json!(metadata.param_types));
            None
        };
        details.insert("column".into(), json!(node.start_position().column));
        (serde_json::Value::Object(details), native_semantic)
    }

    fn enter_declaration_node<'a>(
        context: &VisitContext<'a>,
        state: &mut VisitState<'_, '_>,
        event: VisitedNode<'a, '_>,
        traversal: &mut ScopeTraversal<'_, 'a>,
        facts: &mut Facts,
        kind: &str,
        (owner, is_boundary): (&str, bool),
    ) {
        let (node, node_kind, ancestors) = (event.node, event.kind, event.ancestors);
        let (source, path, language, module, offset) = (
            context.source,
            context.path,
            context.language,
            context.module,
            context.offset,
        );
        let kind = crate::models::compact_graph::CompactTag::known(kind).unwrap_or(kind);
        let language =
            crate::models::compact_graph::CompactTag::known(language).unwrap_or(language);
        let line = node.start_position().row + offset + 1;
        let name = context
            .profile
            .declared_name(node, source, (path, module, traversal.scopes))
            .map(str::to_owned)
            .unwrap_or_else(|| format!("anonymous@{}:{}", line, node.start_position().column + 1));
        let prefix = context.profile.node_prefix(kind);
        let node_id = crate::models::NodeId::new(prefix, path, line, &name);
        let id = state.register_declaration(node_id, node.id(), node.start_position().column);
        let shared_id: std::sync::Arc<str> = std::sync::Arc::from(id.as_str());
        let shared_name: std::sync::Arc<str> = std::sync::Arc::from(name.as_str());
        let prepared_bindings = state.claim_scope_bindings(node.id(), false);
        let is_callable = matches!(kind, "function" | "method" | "constructor");
        let mut frame = ScopeFrame::new(
            node,
            std::sync::Arc::clone(&shared_id),
            Some(shared_name),
            Some(node_kind),
            is_callable,
            context,
            prepared_bindings,
        );
        let mut metadata = if frame.analysis.is_some() {
            context.profile.metadata_with_ancestors(
                node,
                node_kind,
                ancestors,
                source,
                &name,
                context.file,
            )
        } else {
            let (metadata, flow) = context
                .profile
                .declaration(node, source, &name, context.file);
            frame.legacy_flow = Some(flow);
            metadata
        };
        let test_role = context.profile.test_role(node, source, context.file);
        let prototype_owner = (language == "javascript"
            && matches!(node_kind, "function_expression" | "arrow_function")
            && metadata.is_method == Some(true))
        .then(|| metadata.receiver_type.clone())
        .flatten();
        let out_of_line_owner = (matches!(
            (language, node_kind),
            ("cpp", "function_definition") | ("go", "method_declaration")
        ) && metadata.is_method == Some(true))
        .then(|| {
            metadata
                .receiver_type
                .as_deref()
                .filter(|owner| traversal.scopes.last().map(String::as_str) != Some(*owner))
        })
        .flatten();
        let qualname = match prototype_owner.as_deref().or(out_of_line_owner) {
            Some(receiver) => qualified(module, traversal.scopes, &format!("{receiver}.{name}")),
            None => qualified(module, traversal.scopes, &name),
        };
        let (details, native_semantic) = Self::build_declaration_details(
            context,
            node,
            (kind, &name),
            &mut metadata,
            test_role,
            (prototype_owner.is_some(), state.flows.is_some()),
        );
        let node_index = facts.nodes.len();
        facts.push_node(Node {
            native_semantic,
            id: id.clone(),
            kind: crate::models::tags::NodeKind::parse(kind).expect("recognized declaration kind"),
            name: name.clone(),
            qualname,
            path: path.into(),
            line,
            end_line: node.end_position().row + offset + 1,
            is_test: test_role.is_some() || context.profile.test_attribute(node, source),
            language: crate::models::tags::LanguageId::parse(language)
                .expect("recognized language profile"),
            generated: false,
            details,
        });
        let parent_owner = traversal
            .frames
            .last()
            .map_or(owner, |frame| frame.owner.as_ref());
        frame.node_index = Some(node_index);
        facts.push_edge(Edge {
            src: parent_owner.into(),
            dst: id.clone(),
            kind: "contains".into(),
            path: path.into(),
            line,
            evidence: node_kind.into(),
            confidence: "exact".into(),
        });
        context.profile.extract_relations(
            &SyntaxContext::with_traversal(
                node,
                source,
                &id,
                offset,
                &context.file.state,
                node_kind,
                ancestors,
            ),
            facts,
        );
        frame.reserved_flow_slot = true;
        frame.metadata_return = metadata.return_type;
        frame.metadata_ownership = metadata.object_ownership;
        frame.enter(node, node_kind, is_boundary);
        traversal.frames.push(frame);
        traversal.scopes.push(name);
    }

    fn emit_node_references<'a>(
        context: &VisitContext<'a>,
        event: VisitedNode<'a, '_>,
        syntax_kind: Option<CompiledSyntaxKind>,
        node_owner: &str,
        places: PlaceScopes<'_, ScopeFrame<'a>>,
        facts: &mut Facts,
    ) {
        let (node, node_kind) = (event.node, event.kind);
        let ctx = SyntaxContext::with_traversal(
            node,
            context.source,
            node_owner,
            context.offset,
            &context.file.state,
            node_kind,
            event.ancestors,
        );
        if context
            .syntax
            .as_ref()
            .is_none_or(|_| syntax_kind.is_some_and(|kind| kind.is_import()))
        {
            context.profile.extract_imports(&ctx, facts);
        }
        if context
            .syntax
            .as_ref()
            .is_none_or(|_| syntax_kind.is_some_and(|kind| kind.is_reference()))
        {
            context.profile.extract_calls(&ctx, facts);
        }
        if context
            .syntax
            .as_ref()
            .is_some_and(|_| syntax_kind.is_some_and(|kind| kind.is_member_access()))
        {
            facts.push_reference(crate::models::Reference {
                source: node_owner.to_owned(),
                expression: text(node, context.source).into(),
                kind: "reads".into(),
                line: ctx.line(),
                column: node.start_position().column,
                alias: None,
                module: None,
                dynamic: false,
                receiver_hint: None,
            });
        }
        if matches!(node_kind, "call" | "call_expression") {
            routes::dependency_injection(&ctx, context.rule_ir, facts);
        }
        if context
            .syntax
            .as_ref()
            .is_none_or(|_| syntax_kind.is_some_and(CompiledSyntaxKind::is_mutation))
        {
            if let Some(shape) = crate::languages::mutation_shape(context.profile) {
                let span = super::relations::RelationSpan::from_ctx(&ctx);
                super::relations::mutation(span, facts, shape, (places, event.ancestors));
            }
            context.profile.extract_mutations(&ctx, facts);
        }
    }

    fn classify_declaration_kind(
        context: &VisitContext<'_>,
        event: VisitedNode<'_, '_>,
        syntax_kind: Option<CompiledSyntaxKind>,
    ) -> Option<&'static str> {
        let (node, node_kind) = (event.node, event.kind);
        if context.syntax.is_none() {
            return context.profile.symbol_with_ancestors(
                node,
                node_kind,
                event.ancestors,
                context.source,
                context.file,
            );
        }
        let decl = syntax_kind.and_then(CompiledSyntaxKind::declaration)?;
        if context.profile.symbol_kind(node_kind).is_some() {
            context.profile.symbol_with_ancestors(
                node,
                node_kind,
                event.ancestors,
                context.source,
                context.file,
            )
        } else {
            Some(decl)
        }
    }

    fn visit_event<'a>(
        context: &VisitContext<'a>,
        state: &mut VisitState<'_, '_>,
        event: VisitedNode<'a, '_>,
        traversal: &mut ScopeTraversal<'_, 'a>,
        owner: &str,
        facts: &mut Facts,
        entering: bool,
    ) {
        if !entering {
            Self::visit_exit_event(context, state, event, traversal, owner, facts);
            return;
        }
        let (node, node_kind) = (event.node, event.kind);
        let is_boundary = scope_boundary_kind(context.language, node_kind);
        let syntax_kind = context
            .syntax
            .as_ref()
            .and_then(|syntax| syntax.classify(node.kind_id()));
        for frame in traversal.frames.iter_mut() {
            if frame.suspended_at.is_some() {
                frame.enter_suspended(node);
            } else {
                frame.enter(node, node_kind, is_boundary);
            }
        }
        if context.language == "python"
            && traversal
                .frames
                .first()
                .is_some_and(|root| root.suspended_at.is_none())
            && module_export_enter_kind(node_kind)
        {
            if let Some(root) = traversal.frames.first_mut() {
                root.observe_module_event(node, true);
            }
        }
        let module_root = node.id() == context.root_id;
        if module_root {
            Self::enter_module_root_frame(
                context,
                state,
                event,
                traversal,
                owner,
                facts,
                is_boundary,
            );
        }
        if node.is_error() || node.is_missing() {
            Self::record_syntax_diagnostic(context, node, facts);
        }
        let kind = Self::classify_declaration_kind(context, event, syntax_kind);
        if let Some(kind) = kind {
            Self::enter_declaration_node(
                context,
                state,
                event,
                traversal,
                facts,
                kind,
                (owner, is_boundary),
            );
        } else if !module_root {
            if let Some(last) = traversal.frames.last_mut() {
                last.enter_metrics(node, node_kind, context);
            }
        }
        let node_owner = traversal.frames.last().map(|frame| frame.owner.clone());
        let node_owner = node_owner.as_deref().unwrap_or(owner);
        let places = PlaceScopes(&mut traversal.frames);
        Self::emit_node_references(context, event, syntax_kind, node_owner, places, facts);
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
enum PythonAction<'tree> {
    Candidate(crate::languages::programming::python::DeferredEvent<'tree>),
    Orm {
        node: Syntax<'tree>,
        owner: std::sync::Arc<str>,
        frontiers: (usize, usize, usize),
    },
    Publication(Box<ScopePublication<'tree>>),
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

struct ScopeFrame<'a> {
    root: Syntax<'a>,
    owner: std::sync::Arc<str>,
    node_index: Option<usize>,
    name: Option<std::sync::Arc<str>>,
    metadata_return: Option<crate::semantic::TypeExpr>,
    metadata_ownership: Option<crate::semantic::ObjectOwnershipFact>,
    bindings: Option<BindingCollector<'a, 'a>>,
    prepared_bindings: Option<ScopeBindings>,
    analysis: Option<ScopeAnalysis<'a, 'a>>,
    legacy_flow: Option<crate::semantic::ValueFlowFacts>,
    metrics: Option<super::fingerprints::CallableMetricsTracker>,
    reserved_flow_slot: bool,
    suspended_at: Option<usize>,
    /// Binding sites behind `mutates` places that this frame introduces.
    places: FrameSites,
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
    fn new(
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
            name,
            metadata_return: None,
            metadata_ownership: None,
            bindings: collect_bindings_kind
                .filter(|_| {
                    prepared_bindings.is_none()
                        && !(context.deferred_python
                            && (root.id() == context.root_id || binding_scope_kind(root.kind())))
                })
                .map(|kind| BindingCollector::new_with_kind(root, context.source, kind)),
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
                            ScopeAnalysis::generic(
                                root,
                                context.source,
                                std::sync::Arc::clone(compiled),
                            )
                        })
                }),
            legacy_flow: None,
            metrics: is_callable.then(super::fingerprints::CallableMetricsTracker::default),
            reserved_flow_slot: false,
            suspended_at: None,
            places: FrameSites::new(root),
        }
    }
    fn enter_metrics(&mut self, node: Syntax<'a>, node_kind: &str, context: &VisitContext<'_>) {
        if let Some(metrics) = &mut self.metrics {
            super::fingerprints::CallableMetricsTracker::enter(
                metrics,
                node,
                node_kind,
                self.root.id(),
                (context.source, context.offset),
            );
        }
    }
    fn exit_metrics(&mut self, node_id: usize) {
        if let Some(metrics) = &mut self.metrics {
            super::fingerprints::CallableMetricsTracker::exit(metrics, node_id);
        }
    }
    fn enter(&mut self, node: Syntax<'a>, node_kind: &str, is_boundary: bool) {
        if let Some(bindings) = &mut self.bindings {
            bindings.enter_with_kind(node, node_kind);
        }
        if let Some(analysis) = &mut self.analysis {
            analysis.visit(ScopeEvent::Enter(node, node_kind));
        }
        if is_boundary && node.id() != self.root.id() {
            self.suspended_at = Some(node.id());
        }
    }
    fn observe_module_event(&mut self, node: Syntax<'a>, entering: bool) {
        if self.root.kind() == "module" {
            if let Some(analysis) = &mut self.analysis {
                analysis.visit(ScopeEvent::Module(node, entering));
            }
        }
    }
    fn enter_suspended(&mut self, node: Syntax<'a>) {
        if let Some(analysis) = &mut self.analysis {
            analysis.visit(ScopeEvent::EnterSuspended(node));
        }
    }
    fn exit(&mut self, node: Syntax<'a>) {
        if let Some(suspended_at) = self.suspended_at {
            if suspended_at != node.id() {
                if let Some(analysis) = &mut self.analysis {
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
    fn resolve_publication_bindings(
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

    fn prepare_publication(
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
            let (flow, aliases) = analysis.finish(self.root.kind() == "module");
            if let Some(aliases) = aliases.filter(|_| self.root.kind() == "module") {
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
        #[cfg(feature = "lang-html")]
        if let Some(framework) = flow.framework.as_mut() {
            for template in framework.template_contexts_mut() {
                template.target_path = crate::languages::markup::html::local_template_target(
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
            metrics: self
                .metrics
                .map(super::fingerprints::CallableMetricsTracker::finish),
            module_outputs,
        }
    }

    fn publish(
        self,
        context: &VisitContext<'_>,
        state: &mut VisitState<'_, '_>,
        facts: &mut Facts,
    ) {
        self.prepare_publication(context, state)
            .publish(context, state, facts);
    }
}

fn syntax_doc(context: &VisitContext<'_>, node: Syntax<'_>) -> String {
    let doc = context.profile.doc_comment(node, context.source);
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

#[cfg(all(test, feature = "lang-python"))]
mod tree_cursor_walk_tests {
    use super::*;
    use crate::ast::syntax::walk_in_order;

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
