//! Declaration, reference, and classification steps of the single-pass visit.

use super::model::{syntax_doc, ScopeFrame, ScopeTraversal, VisitedNode};
use super::publication::{VisitContext, VisitState};
use crate::ast::declarations::{declaration_signature_if_informative, symbol_metadata_details};
use crate::ast::places::PlaceScopes;
use crate::ast::{
    mutation, relations,
    syntax::{qualified, text},
};
use crate::languages::{
    routes,
    types::{CompiledSyntaxKind, SyntaxContext},
};
use crate::models::{
    details::{AttributeRoles, NodeDetailKey},
    Edge, Facts, Node,
};
use acdd_core::contracts::facts::{EntrypointCategory, TestRole};
use serde_json::json;
use tree_sitter::Node as Syntax;

pub(super) fn build_declaration_details(
    context: &VisitContext<'_>,
    node: Syntax<'_>,
    (kind, name): (&str, &str),
    metadata: &mut crate::languages::types::SymbolMetadata,
    test_role: Option<TestRole>,
    (has_prototype_owner, has_flows): (bool, bool),
) -> (
    serde_json::Value,
    Option<Box<crate::semantic::typed_facts::NodeSemanticEntry>>,
) {
    let source = context.source;
    let mut details = serde_json::Map::new();
    symbol_metadata_details(
        metadata,
        (kind, context.profile.type_syntax()),
        &mut details,
    );
    let roles = context
        .profile
        .attribute_roles(&metadata.decorators, metadata.bases.as_deref());
    if roles != AttributeRoles::default() {
        details.insert(NodeDetailKey::ATTRIBUTE_ROLES.into(), json!(roles));
    }
    let doc = syntax_doc(context, node);
    if !doc.is_empty() {
        details.insert("doc".into(), json!(doc));
    }
    if let Some(signature) =
        declaration_signature_if_informative(node, source, context.syntax.as_deref())
    {
        details.insert("signature".into(), json!(signature));
    }
    if kind == crate::models::tags::NodeKind::Field.as_str() {
        if let Some(ft) = mutation::extract_field_type(node, source, context.profile.type_syntax())
        {
            details.insert("field_type".into(), ft);
        }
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
    context
        .profile
        .decorate_declaration_details(node, source, &mut details);
    let native_semantic = if metadata.param_types.is_empty() {
        None
    } else {
        if has_flows {
            details.insert("param_types".into(), serde_json::Value::Null);
        }
        Some(Box::new(
            crate::semantic::typed_facts::NodeSemanticEntry::with_parameters(
                std::mem::take(&mut metadata.param_types)
                    .into_iter()
                    .map(|(name, text)| (name, context.profile.type_syntax().annotation(&text)))
                    .collect(),
            ),
        ))
    };
    details.insert("column".into(), json!(node.start_position().column));
    (serde_json::Value::Object(details), native_semantic)
}

impl<'a> ScopeTraversal<'_, 'a> {
    pub(super) fn enter_declaration_node(
        &mut self,
        context: &VisitContext<'a>,
        state: &mut VisitState<'_, '_>,
        event: VisitedNode<'a, '_>,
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
            .declared_name(node, source, (path, module, self.scopes))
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
        let is_callable_kind = context
            .syntax
            .as_deref()
            .and_then(|s| s.classify(node.kind_id()))
            .map_or(is_callable, |k| k.is_callable_scope());
        let signature = context
            .profile
            .syntax_grammar_spec()
            .and_then(|spec| spec.signature)
            .zip(context.syntax.as_deref());
        if let Some((signature, syntax)) = signature {
            metadata = state.with_signature(
                metadata,
                signature,
                (node, source, syntax),
                is_callable_kind,
            );
        }
        let test_role = context
            .profile
            .test_role(node, source, context.file)
            .or_else(|| {
                signature
                    .filter(|_| is_callable_kind)
                    .and_then(|(s, syntax)| {
                        s.test_role(
                            (
                                &name,
                                self.scopes.last().map(String::as_str),
                                context.file.file_role.is_test(),
                            ),
                            s.marks_test(
                                crate::ast::declarations::decorators(node, syntax),
                                source,
                            ),
                        )
                    })
            });
        let is_callable_value = context.syntax.as_deref().map_or(is_callable_kind, |s| {
            s.has_flag(
                node.kind_id(),
                crate::languages::types::KindFlag::CallableValue,
            )
        });
        let flags = crate::languages::by_id(language)
            .map_or_else(|| context.profile.flags(), |profile| profile.flags());
        let prototype_owner = (flags
            .has(crate::languages::profile::language_profile::ProfileFlags::PROTOTYPE_METHODS)
            && is_callable_value
            && metadata.is_method == Some(true))
        .then(|| metadata.receiver_type.clone())
        .flatten();
        let out_of_line_owner = (flags
            .has(crate::languages::profile::language_profile::ProfileFlags::OUT_OF_LINE_METHODS)
            && is_callable_kind
            && metadata.is_method == Some(true))
        .then(|| {
            metadata
                .receiver_type
                .as_deref()
                .filter(|owner| self.scopes.last().map(String::as_str) != Some(*owner))
        })
        .flatten();
        let qualname = match prototype_owner.as_deref().or(out_of_line_owner) {
            Some(receiver) => qualified(module, self.scopes, &format!("{receiver}.{name}")),
            None => qualified(module, self.scopes, &name),
        };
        let (details, native_semantic) = build_declaration_details(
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
        let parent_owner = self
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
            in_loop: false,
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
            )
            .with_syntax(context.syntax.as_deref()),
            facts,
        );
        frame.reserved_flow_slot = true;
        frame.receiver_name = metadata.receiver_name.as_deref().map(std::sync::Arc::from);
        frame.metadata_return = metadata.return_type;
        frame.metadata_ownership = metadata.object_ownership;
        frame.enter(node, node_kind, is_boundary);
        self.frames.push(frame);
        self.scopes.push(name);
    }
}

pub(super) fn emit_node_references<'a>(
    context: &VisitContext<'a>,
    event: VisitedNode<'a, '_>,
    syntax_kind: Option<CompiledSyntaxKind>,
    (node_owner, owner_receiver): (&str, Option<&str>),
    places: PlaceScopes<'_, ScopeFrame<'a>>,
    facts: &mut Facts,
    pending_inline: &mut Vec<super::value_position::PendingInlineCallable>,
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
    )
    .with_owner_receiver(owner_receiver)
    .with_syntax(context.syntax.as_deref());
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
            in_loop: false,
        });
    }
    if let Some(vp) = context.syntax.as_deref().and_then(|s| s.value_position) {
        super::value_position::extract(
            vp,
            node,
            node_kind,
            event.ancestors,
            (context.source, node_owner, context.offset),
            facts,
            pending_inline,
        );
    }
    if context
        .syntax
        .as_deref()
        .is_some_and(|s| s.call_syntax(node_kind).is_some())
    {
        routes::dependency_injection(&ctx, context.rule_ir, facts);
    }
    if context
        .syntax
        .as_ref()
        .is_none_or(|_| syntax_kind.is_some_and(CompiledSyntaxKind::is_mutation))
    {
        if let Some(shape) = crate::languages::mutation_shape(context.profile) {
            let span = relations::RelationSpan::from_ctx(&ctx);
            mutation::mutation(
                span,
                facts,
                shape,
                context.syntax.as_deref(),
                context.profile.type_syntax(),
                (places, event.ancestors),
            );
        }
        context.profile.extract_mutations(&ctx, facts);
    }
}

pub(super) fn classify_declaration_kind(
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
