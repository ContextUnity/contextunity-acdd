use super::context::PhaseContext;
use crate::linker::model::types::{qualified, ReceiverType};
use crate::linker::profile::LanguageLinker;
use crate::models::{tags::NodeKind, Node};
use crate::semantic::types::primitives::{TypeAnnotation, TypeExpr};
use hashbrown::HashMap;

fn resolve_value_flow_class_alias<'a, 'file, 'res>(
    ctx: &'res PhaseContext<'a, 'file, 'res>,
    node: &'a Node,
    annotation: &str,
    member: &str,
    type_candidates: &[&'a Node],
) -> Option<ReceiverType<'res>>
where
    'a: 'file,
{
    if !member.is_empty() {
        return None;
    }
    let single_alias_var = matches!(
        type_candidates,
        [candidate] if matches!(candidate.kind, NodeKind::Variable | NodeKind::Constant)
    );
    if !single_alias_var && !(type_candidates.is_empty() && !annotation.contains('.')) {
        return None;
    }
    let Some(crate::linker::value_flow::TypeTarget::ClassType(inner)) =
        ctx.input.value_flow.lookup(
            node,
            annotation,
            crate::linker::value_flow::types::node_position(node),
            None,
        )
    else {
        return None;
    };
    let crate::linker::value_flow::TypeTarget::Local(class) = inner.as_ref() else {
        return None;
    };
    (class.kind == NodeKind::Class).then_some(ReceiverType::Local(class))
}

fn resolve_parameter_annotation_receiver<'a, 'file, 'res>(
    ctx: &'res PhaseContext<'a, 'file, 'res>,
    node: &'a Node,
    annotation_fact: &'a TypeAnnotation,
    language_linker: &dyn LanguageLinker,
    type_candidates: &mut Vec<&'a Node>,
    lookup_key: &mut String,
) -> Option<ReceiverType<'res>>
where
    'a: 'file,
{
    let TypeExpr::Path { segments, .. } = &annotation_fact.expr else {
        return None;
    };
    let annotation = segments.join(".");
    let raw_annotation = annotation_fact.text.as_str();
    let raw_head = segments[0].as_str();
    let (head, member) = annotation.split_once('.').unwrap_or((&annotation, ""));
    type_candidates.clear();
    let annotation_shadowed = collect_lexical_annotation_candidates(
        ctx,
        node,
        (&annotation, head),
        language_linker,
        type_candidates,
        lookup_key,
    );
    let imported_type = if annotation_shadowed || !type_candidates.is_empty() {
        None
    } else {
        ctx.alias_for(head, Some(node), true)
    };
    if let Some(imported) = imported_type {
        if member.is_empty() {
            type_candidates.extend_from_slice(imported);
        } else {
            for target in imported {
                type_candidates.extend(
                    ctx.lookup(qualified(lookup_key, &target.qualname, member))
                        .iter()
                        .copied()
                        .filter(|candidate| candidate.path == target.path),
                );
            }
        }
    }
    if type_candidates.is_empty()
        && imported_type.is_some_and(Vec::is_empty)
        && !annotation_shadowed
        && ctx.nullable_parameter_wrapper(&annotation, node)
    {
        return None;
    }
    if let Some(receiver) =
        resolve_value_flow_class_alias(ctx, node, &annotation, member, type_candidates)
    {
        return Some(receiver);
    }
    type_candidates.retain(|candidate| {
        matches!(
            candidate.kind.as_str(),
            k if k == NodeKind::Class.as_str()
                || k == NodeKind::Struct.as_str()
                || k == NodeKind::Enum.as_str()
                || k == NodeKind::Type.as_str()
                || k == NodeKind::Interface.as_str()
        )
    });
    type_candidates.sort_by(|a, b| a.id.cmp(&b.id));
    type_candidates.dedup_by_key(|candidate| candidate.id.as_str());
    Some(resolve_parameter_receiver(
        ctx,
        ParameterAnnotationSpec {
            node,
            raw_annotation,
            expr: &annotation_fact.expr,
            annotation: &annotation,
            raw_head,
            head,
            member,
            language_linker,
            annotation_shadowed,
            imported_type,
        },
        type_candidates,
    ))
}

fn collect_lexical_annotation_candidates<'a, 'file, 'res>(
    ctx: &'res PhaseContext<'a, 'file, 'res>,
    node: &'a Node,
    (annotation, head): (&str, &str),
    language_linker: &dyn LanguageLinker,
    type_candidates: &mut Vec<&'a Node>,
    lookup_key: &mut String,
) -> bool
where
    'a: 'file,
    'file: 'res,
{
    let check_binding_shadowing = language_linker.checks_annotation_binding_shadowing();
    let module_shadows = language_linker.module_shadows_annotation();
    let mut scope = node
        .qualname
        .rsplit_once('.')
        .map_or("", |(parent, _)| parent);
    let has_binding_in_scope =
        |scope: &str, index: &crate::linker::model::types::NodeBindingIndex| {
            ctx.input.by_qual.get(scope).is_some_and(|scope_nodes| {
                scope_nodes.iter().any(|scope_node| {
                    scope_node.path == *ctx.path
                        && ctx
                            .input
                            .interner
                            .has_node_binding(index, scope_node.id.as_str(), head)
                })
            })
        };
    while !scope.is_empty() {
        if check_binding_shadowing && has_binding_in_scope(scope, ctx.input.node_rebindings) {
            return true;
        }
        type_candidates.extend(
            ctx.lookup(qualified(lookup_key, scope, annotation))
                .iter()
                .copied()
                .filter(|candidate| candidate.path == *ctx.path),
        );
        if crate::linker::model::types::shadowed_by_late_import(
            &ctx.alias_import_positions,
            scope,
            head,
            node.line,
            type_candidates,
        ) {
            return true;
        }
        if !type_candidates.is_empty() {
            return false;
        }
        let has_alias = ctx
            .aliases
            .get(scope)
            .is_some_and(|entries| entries.contains_key(head));
        if module_shadows
            && !has_alias
            && ctx
                .lookup(qualified(lookup_key, scope, head))
                .iter()
                .any(|candidate| {
                    candidate.path == *ctx.path
                        && matches!(
                            candidate.kind.as_str(),
                            k if k == NodeKind::Module.as_str() || k == "module_declaration"
                        )
                })
        {
            return true;
        }
        if check_binding_shadowing && has_binding_in_scope(scope, ctx.input.node_bindings) {
            return true;
        }
        if has_alias {
            return false;
        }
        scope = scope.rsplit_once('.').map_or("", |(parent, _)| parent);
    }
    false
}

/// Typed parameter receivers per callable, flagged when the callable also rebinds the name.
///
/// A rebound parameter only types writes: extraction drops the writes a local binding shadows, so
/// reads and calls never take a stale parameter type.
pub(super) struct TypedParameters<'a, 'res> {
    receivers: HashMap<&'a str, HashMap<&'a str, (ReceiverType<'res>, bool)>>,
}

impl<'a, 'res> TypedParameters<'a, 'res> {
    pub(super) fn get(
        &self,
        node: &str,
        name: &str,
        admit_rebound: bool,
    ) -> Option<&ReceiverType<'res>> {
        let (receiver, rebound) = self.receivers.get(node)?.get(name)?;
        (admit_rebound || !rebound).then_some(receiver)
    }
}

pub(super) fn collect_typed_parameters<'a, 'file, 'res>(
    ctx: &'res PhaseContext<'a, 'file, 'res>,
    lookup_key: &mut String,
) -> TypedParameters<'a, 'res>
where
    'a: 'file,
{
    let mut typed_parameters: HashMap<&'a str, HashMap<&'a str, (ReceiverType<'res>, bool)>> =
        HashMap::new();
    let mut type_candidates = Vec::new();
    for node in &ctx.facts.nodes {
        for (parameter, annotation) in node.parameter_types() {
            let rebound = ctx.input.interner.has_node_binding(
                ctx.input.node_rebindings,
                node.id.as_str(),
                parameter,
            );
            let Some(receiver) = resolve_parameter_annotation_receiver(
                ctx,
                node,
                annotation,
                ctx.language_linker,
                &mut type_candidates,
                lookup_key,
            ) else {
                continue;
            };
            if !matches!(receiver, ReceiverType::Unknown) {
                typed_parameters
                    .entry(node.id.as_str())
                    .or_default()
                    .insert(parameter, (receiver, rebound));
            }
        }
    }
    TypedParameters {
        receivers: typed_parameters,
    }
}

struct ParameterAnnotationSpec<'a, 'res, 'p> {
    node: &'a Node,
    raw_annotation: &'a str,
    expr: &'a TypeExpr,
    annotation: &'p str,
    raw_head: &'a str,
    head: &'p str,
    member: &'p str,
    language_linker: &'p dyn LanguageLinker,
    annotation_shadowed: bool,
    imported_type: Option<&'res Vec<&'a Node>>,
}

fn resolve_parameter_receiver<'a, 'file, 'res>(
    ctx: &'res PhaseContext<'a, 'file, 'res>,
    spec: ParameterAnnotationSpec<'a, 'res, '_>,
    type_candidates: &[&'a Node],
) -> ReceiverType<'res>
where
    'a: 'file,
{
    match type_candidates {
        [target] => ReceiverType::Local(target),
        [] => {
            if spec.annotation_shadowed {
                ReceiverType::Unknown
            } else if spec.imported_type.is_some_and(|targets| targets.is_empty()) {
                ctx.external_for(spec.head, Some(spec.node), true)
                    .filter(|(module, import_line)| {
                        *import_line <= spec.node.line
                            && !spec.language_linker.is_dynamic_typing_annotation(
                                spec.head,
                                spec.member,
                                spec.node,
                                ctx.aliases,
                                &ctx.dynamic_type_aliases,
                            )
                            && spec.language_linker.admits_external_generic_annotation(
                                ctx.profile,
                                spec.expr,
                                spec.head,
                                module,
                            )
                    })
                    .map(|(module, line)| ReceiverType::External(module.as_str(), *line))
                    .unwrap_or(ReceiverType::Unknown)
            } else {
                let try_qualified = !spec.annotation_shadowed
                    && spec.imported_type.is_none()
                    && !spec.member.is_empty()
                    && ctx.input.by_qual.get(spec.annotation).is_none();
                spec.language_linker
                    .external_parameter_annotation(
                        ctx.profile,
                        &crate::languages::ParameterAnnotation {
                            raw: spec.raw_annotation,
                            raw_head: spec.raw_head,
                            head: spec.head,
                            try_qualified,
                        },
                        ctx.path,
                        ctx.input.dependency_registry,
                    )
                    .unwrap_or(ReceiverType::Unknown)
            }
        }
        _ => ReceiverType::Ambiguous,
    }
}
