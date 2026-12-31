use super::super::context::{chained_member_receiver, emit_inferred};
use super::context::PhaseContext;
use super::members;
use crate::languages::LanguageProfile;
use crate::linker::profile::{member_index::LanguageMemberResult, ProfileLinker};
use crate::linker::{
    model::types::ReceiverType, profile::traits::receiver_language_requires_static,
    semantic_context, value_flow,
};
use crate::models::{
    compact_graph::CompactGraph as Graph,
    tags::{CoverageStatus, EdgeKind, NodeKind},
    Node, Reference,
};

pub(super) struct RefQuery<'a, 'q> {
    pub(super) r: &'q Reference,
    pub(super) owner: Option<&'a Node>,
    pub(super) active_profile: Option<&'a dyn LanguageProfile>,
    pub(super) builtin_origin: Option<&'static str>,
    pub(super) scope: &'a str,
    pub(super) expression: &'q str,
    pub(super) first: &'q str,
    pub(super) tail: &'q str,
    pub(super) keyword_explicit: bool,
    pub(super) module_target: Option<&'q crate::linker::profile::traits::ExplicitModuleTarget>,
}

#[expect(
    clippy::struct_excessive_bools,
    reason = "independent facts gathered per reference"
)]
pub(super) struct ReferenceState<'res> {
    pub(super) shadowed: bool,
    pub(super) typed_receiver: Option<ReceiverType<'res>>,
    pub(super) lexical_head_declared: bool,
    pub(super) known_receiver: bool,
    /// `q.first` names the owner's receiver (`self`/`this`/`cls`), regardless of enclosing scope.
    pub(super) receiver_name: bool,
    pub(super) imported: Option<&'res Vec<&'res Node>>,
    pub(super) definition_scope: bool,
    pub(super) receiver_member: Option<LanguageMemberResult<'res>>,
    pub(super) explicit_address: bool,
    pub(super) scope: &'res str,
}

impl ReferenceState<'_> {
    pub(super) fn set_explicit_address(&mut self, explicit_address: bool) {
        self.explicit_address = explicit_address;
    }
}

pub(super) fn emit_bounded_possible_calls(
    graph: &mut Graph,
    path: &str,
    reference: &Reference,
    nominal: &[&str],
    structural: &[&str],
) {
    let mut emit = |targets: &[&str]| {
        for &target in targets {
            graph.reference_edge(
                path,
                reference,
                target.to_owned(),
                EdgeKind::PossibleCalls,
                crate::models::tags::EdgeConfidence::Possible,
            );
        }
    };
    emit(nominal);
    if nominal.len() + structural.len() <= value_flow::MAX_CANDIDATE_BRANCH_JOINS {
        emit(structural);
    }
}

pub(super) fn emit_resolved_with_polymorphism(
    graph: &mut Graph,
    (path, reference, caller_is_test): (&str, &Reference, bool),
    receiver: (&value_flow::TypeTarget<'_>, &str),
    result: semantic_context::Member<'_>,
    origin: Option<&str>,
    semantic_context: &semantic_context::Context<'_>,
) {
    let (resolved_receiver, member) = receiver;
    let (
        value_flow::TypeTarget::Local(abstract_type),
        semantic_context::Member::Local(contract_decl),
    ) = (resolved_receiver, &result)
    else {
        emit_inferred(graph, path, reference, result, origin);
        return;
    };
    if !matches!(reference.kind.as_str(), "calls" | "references") {
        emit_inferred(graph, path, reference, result, origin);
        return;
    }
    let Some(targets) = semantic_context.polymorphic_implementors(
        abstract_type,
        member,
        contract_decl,
        caller_is_test,
    ) else {
        emit_inferred(graph, path, reference, result, origin);
        return;
    };
    if targets.nominal.len() > value_flow::MAX_CANDIDATE_BRANCH_JOINS {
        graph.reference_coverage_reason(
            path,
            reference,
            "unresolved",
            acdd_core::contracts::facts::UnresolvedReason::AnalysisGap,
            contract_decl.qualname.to_string().into(),
        );
        graph.reference_edge(
            path,
            reference,
            contract_decl.id.clone(),
            EdgeKind::parse(&reference.kind),
            crate::models::tags::EdgeConfidence::Inferred,
        );
        return;
    }
    let nominal_ids: Vec<&str> = targets.nominal.iter().map(|n| n.id.as_str()).collect();
    let structural_ids: Vec<&str> = targets.structural.iter().map(|n| n.id.as_str()).collect();
    emit_inferred(graph, path, reference, result, origin);
    emit_bounded_possible_calls(graph, path, reference, &nominal_ids, &structural_ids);
}

fn emit_resolved_member<'a, 'file, 'res>(
    graph: &mut Graph,
    ctx: &'res PhaseContext<'a, 'file, 'res>,
    q: &RefQuery<'a, '_>,
    result: semantic_context::Member<'a>,
) -> bool {
    if matches!(result, semantic_context::Member::Unknown) {
        return false;
    }
    emit_inferred(graph, ctx.path, q.r, result, q.builtin_origin);
    true
}

fn resolve_empty_tail_inferred_callable<'a, 'file, 'res>(
    ctx: &'res PhaseContext<'a, 'file, 'res>,
    graph: &mut Graph,
    q: &RefQuery<'a, '_>,
    owner: &'a Node,
    receiver: &'res value_flow::TypeTarget<'a>,
) -> bool
where
    'a: 'file,
    'file: 'res,
{
    if q.r.kind == EdgeKind::Calls.as_str() {
        if let Some(evidence) = ctx.language_linker.callable_marker_evidence(receiver) {
            graph.reference_coverage(
                ctx.path,
                q.r,
                CoverageStatus::Resolved.as_str(),
                evidence.into(),
            );
            return true;
        }
    }
    if let value_flow::TypeTarget::Callable(callable) = receiver {
        if callable.kind == NodeKind::Constant {
            return false;
        }
        emit_inferred(
            graph,
            ctx.path,
            q.r,
            semantic_context::Member::Local(callable),
            q.builtin_origin,
        );
        return true;
    }
    if q.r.kind == EdgeKind::Calls.as_str()
        && matches!(receiver, value_flow::TypeTarget::CallableReturn(_))
    {
        let evidence = crate::languages::by_id(owner.language.as_str())
            .map_or("invocation of a typed Callable binding", |profile| {
                profile.linker().typed_callable_evidence()
            });
        graph.reference_coverage(
            ctx.path,
            q.r,
            CoverageStatus::Resolved.as_str(),
            evidence.into(),
        );
        return true;
    }
    if let Some((constructor_member, call_member)) = (q.r.kind == EdgeKind::Calls.as_str())
        .then(|| {
            crate::languages::by_id(owner.language.as_str())
                .and_then(|profile| profile.linker().callable_members())
        })
        .flatten()
    {
        let result =
            resolve_callable_member_target(ctx, owner, receiver, constructor_member, call_member);
        if emit_resolved_member(graph, ctx, q, result) {
            return true;
        }
    }
    false
}

fn resolve_callable_member_target<'a, 'file, 'res>(
    ctx: &'res PhaseContext<'a, 'file, 'res>,
    owner: &'a Node,
    receiver: &'res value_flow::TypeTarget<'a>,
    constructor_member: &str,
    call_member: &str,
) -> semantic_context::Member<'res>
where
    'a: 'file,
    'file: 'res,
{
    match receiver {
        value_flow::TypeTarget::ClassType(inner) => match inner.as_ref() {
            value_flow::TypeTarget::Local(class) => {
                match ctx.input.semantic_context.lookup_member_mode(
                    inner.as_ref(),
                    constructor_member,
                    owner,
                    false,
                ) {
                    semantic_context::Member::Unknown => semantic_context::Member::Local(class),
                    init => init,
                }
            }
            value_flow::TypeTarget::External { module, .. } => {
                semantic_context::Member::External(module, None)
            }
            value_flow::TypeTarget::Builtin(_) => semantic_context::Member::Builtin,
            _ => semantic_context::Member::Unknown,
        },
        value_flow::TypeTarget::Local(class) if class.kind == NodeKind::Class => ctx
            .input
            .semantic_context
            .lookup_member_mode(receiver, call_member, owner, false),
        _ => semantic_context::Member::Unknown,
    }
}

pub(super) fn resolve_inferred_receiver_member<'a, 'file, 'res>(
    ctx: &'res PhaseContext<'a, 'file, 'res>,
    graph: &mut Graph,
    q: &RefQuery<'a, '_>,
    state: &ReferenceState<'res>,
) -> bool
where
    'a: 'file,
    'file: 'res,
{
    let component_template_member = q
        .owner
        .and_then(|owner| crate::languages::by_id(owner.language.as_str()))
        .is_some_and(|profile| {
            profile
                .linker()
                .is_component_template_member(q.r, q.owner, q.tail)
        });
    let typed_member_read = q.r.kind == EdgeKind::References.as_str()
        && !q.tail.is_empty()
        && ctx.profile.is_some_and(|profile| {
            profile
                .linker()
                .allows_typed_member_read(state.known_receiver)
        });
    // A write through a typed root that wraps its target (`opt.as_mut().unwrap().name`) reaches
    // the payload even when the tail is a single member.
    let chained_write = q.r.kind == EdgeKind::Mutates.as_str()
        && (q.tail.contains('.')
            || q.owner.is_some_and(|owner| {
                ctx.input
                    .value_flow
                    .lookup(owner, q.first, q.r.position(), None)
                    .is_some_and(|root| {
                        ctx.language_linker.value_payload(root).is_some()
                            || ctx.language_linker.collection_item(root).is_some()
                    })
            }));
    if !(matches!(
        q.r.kind.as_str(),
        k if k == EdgeKind::Calls.as_str() || k == EdgeKind::Handles.as_str()
    ) || component_template_member
        || typed_member_read
        || chained_write)
    {
        return false;
    }
    let Some(owner) = q.owner else {
        return false;
    };
    if component_template_member
        && !q.tail.contains('.')
        && ctx.language_linker.component_slot_reference(
            &mut crate::linker::profile::traits::ComponentSlotReference {
                phase: ctx.reference_phase(graph, q.r, Some(owner), q.active_profile),
                first: q.first,
                tail: q.tail,
                builtin_origin: q.builtin_origin,
                alias_for: &|n, o, d| ctx.alias_for(n, o, d),
            },
        )
    {
        return true;
    }
    let implicit_receiver = if state.known_receiver {
        ctx.linker
            .member_lookup
            .receiver_for(owner.language.as_str(), owner)
            .or_else(|| ctx.local_receiver_class(owner))
            .map(value_flow::TypeTarget::Local)
    } else {
        None
    };
    let typed_parameter = match state.typed_receiver {
        Some(ReceiverType::Local(node)) if chained_write => {
            Some(value_flow::TypeTarget::Local(node))
        }
        _ => None,
    };
    let inferred = resolve_inferred_receiver_target(
        ctx,
        q,
        state,
        owner,
        implicit_receiver.as_ref().or(typed_parameter.as_ref()),
    );
    if members::resolve_candidate_join(
        ctx.path,
        q.r,
        q.tail,
        owner,
        inferred,
        ctx.input.semantic_context,
        graph,
    ) {
        return true;
    }
    let Some(receiver) =
        inferred.filter(|receiver| !matches!(receiver, value_flow::TypeTarget::Unknown))
    else {
        return false;
    };
    if q.tail.is_empty() {
        return resolve_empty_tail_inferred_callable(ctx, graph, q, owner, receiver);
    }
    let (fields, member) = q.tail.rsplit_once('.').unwrap_or(("", q.tail));
    let Some(nested_receiver) = chained_member_receiver(
        receiver,
        fields,
        owner,
        ctx.path,
        q.r.position(),
        ctx.input,
        ctx.profile,
    ) else {
        if !fields.is_empty()
            && crate::languages::by_id(owner.language.as_str())
                .is_some_and(|profile| profile.linker().chained_member_fallback())
        {
            let result = ctx
                .input
                .semantic_context
                .lookup_member_mode(receiver, q.tail, owner, false);
            if emit_resolved_member(graph, ctx, q, result) {
                return true;
            }
        }
        return false;
    };
    // A field write through `as_mut().unwrap()` reaches the payload of an optional receiver.
    let payload = chained_write
        .then(|| {
            let nested = nested_receiver.as_ref();
            ctx.language_linker
                .value_payload(nested)
                .or_else(|| ctx.language_linker.collection_item(nested))
        })
        .flatten();
    let resolved_receiver = payload.as_ref().unwrap_or(nested_receiver.as_ref());
    let associated = implicit_receiver.is_some()
        && fields.is_empty()
        && receiver_language_requires_static(owner)
        && owner.detail_entry(crate::models::details::NodeDetailKey::IS_STATIC) == true;
    let property_access = q.r.kind == EdgeKind::References.as_str() || chained_write;
    let result = lookup_resolved_receiver_member(
        ctx,
        q,
        owner,
        resolved_receiver,
        member,
        associated,
        property_access,
    );
    let origin =
        ctx.language_linker
            .builtin_member_origin(resolved_receiver, q.builtin_origin, false);
    emit_resolved_with_polymorphism(
        graph,
        (ctx.path, q.r, owner.is_test),
        (resolved_receiver, member),
        result,
        origin,
        ctx.input.semantic_context,
    );
    true
}

fn resolve_inferred_receiver_target<'a, 'file, 'res>(
    ctx: &'res PhaseContext<'a, 'file, 'res>,
    q: &RefQuery<'a, '_>,
    state: &ReferenceState<'res>,
    owner: &'a Node,
    direct: Option<&'res value_flow::TypeTarget<'a>>,
) -> Option<&'res value_flow::TypeTarget<'a>>
where
    'a: 'file,
    'file: 'res,
{
    if direct.is_some() {
        return direct;
    }
    if !ctx.profile.is_none_or(|p| p.value_binding_applies(q.r)) {
        return None;
    }
    let at = q.r.position();
    if let Some(receiver) = ctx.input.value_flow.lookup(owner, q.first, at, None) {
        let incomplete = ctx.language_linker.incomplete_receiver(receiver);
        return (!(incomplete && matches!(state.typed_receiver, Some(ReceiverType::External(..)))))
            .then_some(receiver);
    }
    if q.tail.is_empty()
        || !crate::languages::by_id(owner.language.as_str())
            .is_some_and(|profile| profile.linker().supports_constant_receiver())
    {
        return None;
    }
    use crate::linker::value_flow::{SemanticResolver, Symbol, SymbolRole};
    let Symbol::Callable(node) =
        ctx.input
            .semantic_context
            .resolve_symbol(owner, q.first, at, SymbolRole::Callable)
    else {
        return None;
    };
    ctx.input.value_flow.constant_type(node)
}

fn lookup_resolved_receiver_member<'a, 'file, 'res>(
    ctx: &'res PhaseContext<'a, 'file, 'res>,
    q: &RefQuery<'a, '_>,
    owner: &'a Node,
    resolved_receiver: &'res value_flow::TypeTarget<'a>,
    member: &str,
    associated: bool,
    property_access: bool,
) -> semantic_context::Member<'res>
where
    'a: 'file,
    'file: 'res,
{
    let result = if property_access
        && crate::languages::by_id(owner.language.as_str())
            .is_some_and(|profile| profile.linker().property_before_member())
    {
        ctx.input
            .semantic_context
            .lookup_property(resolved_receiver, member, owner)
    } else {
        ctx.input
            .semantic_context
            .lookup_member_mode(resolved_receiver, member, owner, associated)
    };
    let result = if property_access
        && q.active_profile
            .is_some_and(|profile| profile.linker().property_after_unknown(profile))
        && matches!(result, semantic_context::Member::Unknown)
    {
        ctx.input
            .semantic_context
            .lookup_property(resolved_receiver, member, owner)
    } else {
        result
    };
    let result = match result {
        semantic_context::Member::Local(node)
            if crate::languages::by_id(node.language.as_str()).is_some_and(|profile| {
                !profile
                    .linker()
                    .member_visible_at(node, ctx.path, q.r.line, q.r.column)
            }) =>
        {
            semantic_context::Member::Unknown
        }
        other => other,
    };
    match (q.r.kind.as_str(), &result) {
        (k, semantic_context::Member::Local(node))
            if k == EdgeKind::Calls.as_str() && node.kind == NodeKind::Field =>
        {
            semantic_context::Member::Unknown
        }
        (k, semantic_context::Member::Local(node))
            if k == EdgeKind::Mutates.as_str() && node.kind == NodeKind::Method =>
        {
            semantic_context::Member::Unknown
        }
        _ => result,
    }
}
