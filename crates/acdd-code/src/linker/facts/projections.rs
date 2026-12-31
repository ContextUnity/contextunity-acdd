use crate::languages::dependency_registry::DependencyRegistry;
use crate::linker::{
    facts::named_bindings,
    semantic_context,
    value_flow::{SemanticResolver, Symbol, SymbolRole, TypeTarget},
};
use crate::{
    models::{compact_graph::CompactGraph, Node},
    semantic::types::{
        framework_facts::{NamedBindingRole, SymbolOperand},
        model::ValueFlowFacts,
        primitives::{SourcePosition, StaticString},
    },
};
use acdd_core::contracts::facts::UnresolvedReason;
use hashbrown::HashMap;

fn declaration(symbol: Symbol<'_>) -> Result<Option<&Node>, ()> {
    match symbol {
        Symbol::Callable(node) | Symbol::Type(TypeTarget::Local(node)) => Ok(Some(node)),
        Symbol::Ambiguous | Symbol::Type(TypeTarget::Ambiguous) => Err(()),
        _ => Ok(None),
    }
}

fn operand<'a>(
    owner: &'a Node,
    value: &SymbolOperand,
    at: crate::semantic::types::primitives::SourcePosition,
    role: SymbolRole,
    context: &semantic_context::Context<'a>,
    nodes: &HashMap<crate::models::interner::SymbolId, &'a Node>,
) -> Result<Option<&'a Node>, ()> {
    let target = match value {
        SymbolOperand::Node { id } => Ok(context
            .lookup_symbol(id)
            .and_then(|id| nodes.get(&id).copied())
            .filter(|node| node.path == owner.path)),
        SymbolOperand::Name { expression } => {
            declaration(context.resolve_symbol(owner, expression, at, role))
        }
        SymbolOperand::Unknown => Ok(None),
    }?;
    Ok(target.filter(|node| match role {
        SymbolRole::Callable => matches!(node.kind.as_str(), "function" | "method"),
        SymbolRole::Type | SymbolRole::Constructor => {
            node.kind == crate::models::tags::NodeKind::Class
        }
    }))
}

fn emit(
    graph: &mut CompactGraph,
    owner: &Node,
    target: Result<Option<&Node>, ()>,
    kind: crate::models::tags::EdgeKind,
    at: SourcePosition,
    expression: String,
) {
    let (status, reason) = match target {
        Ok(Some(target)) => {
            graph.push_edge(
                owner.path.as_str(),
                owner.id.clone(),
                target.id.clone(),
                kind,
                at.line,
                expression.as_str(),
            );
            ("resolved", UnresolvedReason::Unclassified)
        }
        Ok(None) => ("unresolved", UnresolvedReason::NoLexicalCandidate),
        Err(()) => ("ambiguous", UnresolvedReason::Unclassified),
    };
    graph.push_coverage_reason(owner.path.as_str(), at, expression, status, reason, "");
}

pub(in crate::linker) fn compose<'a>(
    graph: &mut CompactGraph,
    owner: &'a Node,
    flow: &ValueFlowFacts,
    context: &semantic_context::Context<'a>,
    nodes: &HashMap<crate::models::interner::SymbolId, &'a Node>,
    dependencies: &DependencyRegistry,
) {
    if flow.fact_limit_exceeded {
        return;
    }
    for fact in flow.symbol_attachments() {
        compose_symbol_attachment(graph, owner, fact, context, nodes, dependencies);
    }
    for fact in flow.named_bindings() {
        if !matches!(fact.role, NamedBindingRole::Reference)
            || !named_bindings::active(&fact.origin, &owner.path, dependencies)
        {
            continue;
        }
        let rules = dependencies.language_context_for_path(&owner.path);
        if rules.syntax_rules.iter().any(|rule| rule.pack == fact.origin.pack && rule.id.as_str() == fact.origin.rule && matches!(&rule.operation, crate::languages::manifests::syntax::SyntaxOperation::NamedBinding { binding: crate::languages::manifests::projections::NamedBindingForm::MemberReference { .. }, .. })) { continue; }
        let (expression, target) = match &fact.key {
            StaticString::Literal { value } => (
                value.clone(),
                declaration(context.named_target(owner, &fact.domain, value, Some(&fact.origin))),
            ),
            StaticString::Unknown => ("dynamic named binding".into(), Ok(None)),
        };
        emit(
            graph,
            owner,
            target,
            crate::models::tags::EdgeKind::References,
            fact.position,
            expression,
        );
    }
    for fact in flow.endpoint_requests() {
        if !named_bindings::active(&fact.origin, &owner.path, dependencies)
            || matches!(
                (&fact.url, &fact.method),
                (StaticString::Literal { .. }, StaticString::Literal { .. })
            )
        {
            // Known requests use the ordinary indexed request/route composer.
            continue;
        }
        let expression = match &fact.url {
            StaticString::Literal { value } => value.clone(),
            _ => "dynamic endpoint".into(),
        };
        emit(
            graph,
            owner,
            Ok(None),
            crate::models::tags::EdgeKind::CallsEndpoint,
            fact.position,
            expression,
        );
    }
}

fn compose_symbol_attachment<'a>(
    graph: &mut CompactGraph,
    owner: &'a Node,
    fact: &crate::semantic::types::framework_facts::SymbolAttachmentFact,
    context: &semantic_context::Context<'a>,
    nodes: &HashMap<crate::models::interner::SymbolId, &'a Node>,
    dependencies: &DependencyRegistry,
) {
    if !named_bindings::active(&fact.origin, &owner.path, dependencies) {
        return;
    }
    let source = operand(
        owner,
        &fact.source,
        fact.position,
        SymbolRole::Callable,
        context,
        nodes,
    );
    let target = operand(
        owner,
        &fact.target,
        fact.position,
        SymbolRole::Type,
        context,
        nodes,
    );
    let expression = match &fact.target {
        SymbolOperand::Name { expression } => expression.clone(),
        _ => "configured attachment".into(),
    };
    let kind = match fact.relation {
        crate::semantic::types::framework_facts::AttachmentRelation::UsesModel => {
            crate::models::tags::EdgeKind::UsesModel
        }
        crate::semantic::types::framework_facts::AttachmentRelation::References => {
            crate::models::tags::EdgeKind::References
        }
    };
    match (source, target) {
        (Ok(Some(source)), target) => {
            emit(graph, source, target, kind, fact.position, expression);
        }
        (Err(()), _) | (_, Err(())) => {
            emit(graph, owner, Err(()), kind, fact.position, expression);
        }
        _ => emit(graph, owner, Ok(None), kind, fact.position, expression),
    }
}
