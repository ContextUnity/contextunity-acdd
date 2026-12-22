use super::super::context::{absent_workspace_method, emit_inferred, reference_scope};
use super::candidates;
use super::context::{receiver_scope, PhaseContext};
use super::inferred::{self, RefQuery, ReferenceState};
use super::members;
use super::parameters::TypedParameters;
use crate::languages::profile::{member_index::LanguageMemberResult, ProfileLinker};
use crate::linker::{
    model::types::{qualified, ReceiverType},
    semantic_context, value_flow,
};
use crate::models::{
    compact_graph::CompactGraph as Graph,
    tags::{CoverageStatus, EdgeConfidence, EdgeKind, NodeKind, ReferenceKind},
    Node, ReceiverHint, Reference,
};
use acdd_core::contracts::facts::UnresolvedReason;
use std::borrow::Cow;

pub(super) fn resolve_reference<'a, 'file, 'res>(
    ctx: &'res PhaseContext<'a, 'file, 'res>,
    graph: &mut Graph,
    typed_parameters: &TypedParameters<'a, 'res>,
    r: &Reference,
    candidates: &mut Vec<&'res Node>,
    lookup_key: &mut String,
) where
    'a: 'file,
    'file: 'res,
{
    let owner = ctx
        .input
        .interner
        .lookup_node(ctx.input.by_id, r.source.as_str());
    let active_profile = ctx.reference_profile(r);
    let builtin_origin = active_profile.and_then(|profile| profile.linker().builtin_origin());
    let module_target =
        match run_pre_resolution_hooks(ctx, graph, r, owner, active_profile, builtin_origin) {
            Some(target) => target,
            None => return,
        };

    let expression = normalize_reference_expression(ctx, r);
    let keyword_explicit = ctx
        .profile
        .is_some_and(|profile| profile.linker().explicit_module_prefix(&r.expression));
    let (first, tail) = expression.split_once('.').unwrap_or((&expression, ""));
    if resolve_named_member_reference(ctx, graph, r, owner, &expression) {
        return;
    }
    let implicit_receiver = active_profile
        .filter(|profile| profile.linker().script_receiver_syntax())
        .and_then(|profile| {
            profile.linker().implicit_receiver_evidence(
                first,
                tail,
                ctx.language_context,
                ctx.path,
                &ctx.facts.activation_signals,
            )
        });
    let static_implicit_reference = r.dynamic && implicit_receiver.is_some();
    if r.dynamic && !static_implicit_reference {
        resolve_dynamic_reference(ctx, graph, r, owner, candidates, lookup_key);
        return;
    }

    let mut scope = owner.map(|n| reference_scope(n, ctx.path)).unwrap_or("");
    let definition_scope = matches!(
        r.kind.as_str(),
        k if k == EdgeKind::Decorates.as_str()
            || k == EdgeKind::Inherits.as_str()
            || k == EdgeKind::Implements.as_str()
            || k == EdgeKind::Bases.as_str()
    );
    if definition_scope {
        scope = scope.rsplit_once('.').map_or("", |(p, _)| p);
    }

    let query = RefQuery {
        r,
        owner,
        active_profile,
        builtin_origin,
        scope,
        expression: &expression,
        first,
        tail,
        keyword_explicit,
        module_target: module_target.as_ref(),
    };

    if resolve_early_language_specials(ctx, graph, &query) {
        return;
    }

    if reject_type_only_import(ctx, graph, r, first, tail, owner, definition_scope) {
        return;
    }
    if r.kind == EdgeKind::Calls.as_str() {
        if let Some(evidence) = owner.and_then(|owner| {
            ctx.input
                .value_flow
                .configured_callable(owner, &expression, r.position())
        }) {
            graph.reference_coverage_reason(
                ctx.path,
                r,
                CoverageStatus::External.as_str(),
                UnresolvedReason::LanguageBuiltin,
                evidence.into(),
            );
            return;
        }
    }

    let mut state = collect_lexical_scope_state(
        ctx,
        typed_parameters,
        &query,
        definition_scope,
        candidates,
        lookup_key,
    );
    if ctx
        .profile
        .is_some_and(|profile| profile.type_syntax().is_absolute(&r.expression))
        && ctx.input.semantic_context.is_root_shadowed(ctx.path, first)
    {
        state.shadowed = true;
    }

    if check_implicit_receiver_external(ctx, graph, &query, implicit_receiver, &state, candidates) {
        return;
    }

    if inferred::resolve_inferred_receiver_member(ctx, graph, &query, &state) {
        return;
    }

    state.receiver_member = ctx.language_linker.implicit_receiver_member(
        &mut crate::linker::traits::ImplicitReceiver {
            phase: ctx.reference_phase(graph, r, owner, ctx.profile),
            visibility: crate::linker::traits::ImportVisibility {
                input: ctx.input,
                path: ctx.path,
                aliases: ctx.aliases,
                alias_import_positions: &ctx.alias_import_positions,
            },
            typed_receiver: match state.typed_receiver {
                Some(ReceiverType::Local(node)) => Some(node),
                _ => None,
            },
            known_receiver: state.known_receiver,
            shadowed: state.shadowed,
            imported: state.imported,
            lookup: lookup_key,
        },
    );
    if handle_shadowed_reference(ctx, graph, &query, &state) {
        return;
    }

    if inferred::resolve_lexical_or_imported_candidates(
        ctx, graph, &query, &mut state, candidates, lookup_key,
    ) {
        return;
    }

    candidates::finalize_and_emit(ctx, graph, &query, &state, candidates, lookup_key);
}

/// Resolves a static call/reference through named-binding facts; returns whether it was handled.
fn resolve_named_member_reference(
    ctx: &PhaseContext<'_, '_, '_>,
    graph: &mut Graph,
    r: &Reference,
    owner: Option<&Node>,
    expression: &str,
) -> bool {
    let is_call = r.kind == EdgeKind::Calls.as_str();
    if r.dynamic || !(is_call || r.kind == EdgeKind::References.as_str()) {
        return false;
    }
    let Some(symbol) = owner.and_then(|owner| {
        ctx.input
            .semantic_context
            .named_member(owner, expression, r.position())
    }) else {
        return false;
    };
    let member = match symbol {
        value_flow::Symbol::Callable(node)
            if !is_call
                || matches!(
                    node.kind.as_str(),
                    k if k == NodeKind::Function.as_str() || k == NodeKind::Method.as_str()
                ) =>
        {
            semantic_context::Member::Local(node)
        }
        value_flow::Symbol::Type(value_flow::TypeTarget::Local(node)) if !is_call => {
            semantic_context::Member::Local(node)
        }
        value_flow::Symbol::Ambiguous
        | value_flow::Symbol::Type(value_flow::TypeTarget::Ambiguous) => {
            semantic_context::Member::Ambiguous
        }
        _ => semantic_context::Member::Unknown,
    };
    emit_inferred(graph, ctx.path, r, member, None);
    true
}

fn configured_hint_is_effective(
    ctx: &PhaseContext<'_, '_, '_>,
    graph: &mut Graph,
    r: &Reference,
) -> bool {
    let Some(
        ReceiverHint::ConfiguredReference { origin }
        | ReceiverHint::ConfiguredTypedMember { origin, .. }
        | ReceiverHint::ConfiguredMacroCallable { origin, .. },
    ) = &r.receiver_hint
    else {
        return true;
    };
    let effective = if r.kind == ReferenceKind::Injects.as_str() {
        ctx.language_context
            .di_rule_origins
            .values()
            .any(|candidate| candidate == origin)
    } else {
        ctx.language_context.syntax_rules.iter().any(|rule| {
            rule.pack == origin.pack
                && rule.id.as_str() == origin.rule
                && ctx.language_context.is_syntax_rule_active(
                    rule,
                    ctx.path,
                    &ctx.facts.activation_signals,
                )
        })
    };
    if !effective {
        graph.reference_coverage_reason(
            ctx.path,
            r,
            CoverageStatus::Unresolved.as_str(),
            UnresolvedReason::AnalysisGap,
            "".into(),
        );
    }
    effective
}

fn resolve_configured_template_reference<'a>(
    ctx: &PhaseContext<'a, '_, '_>,
    graph: &mut Graph,
    reference: &Reference,
    owner: Option<&'a Node>,
) -> bool {
    let mut phase = ctx.reference_phase(graph, reference, owner, ctx.profile);
    ctx.language_linker.template_tag_reference(&mut phase)
        || ctx.language_linker.configured_template_reference(
            &mut phase,
            ctx.language_context,
            &ctx.facts.activation_signals,
        )
}

fn resolve_dynamic_reference<'a, 'file, 'res>(
    ctx: &'res PhaseContext<'a, 'file, 'res>,
    graph: &mut Graph,
    r: &Reference,
    owner: Option<&'a Node>,
    candidates: &mut Vec<&'res Node>,
    lookup_key: &mut String,
) where
    'a: 'file,
    'file: 'res,
{
    if resolve_language_reference(ctx, graph, r, owner, true) {
        return;
    }
    let (computed, literal_builtin) =
        ctx.language_linker
            .computed_receiver(&mut crate::linker::traits::DynamicReceiver {
                visibility: crate::linker::traits::ImportVisibility {
                    input: ctx.input,
                    path: ctx.path,
                    aliases: ctx.aliases,
                    alias_import_positions: &ctx.alias_import_positions,
                },
                file_module: ctx.file_module,
                reference: r,
                constructor_aliases: &ctx.path_constructor_aliases,
                candidates,
                lookup: lookup_key,
                resolver: ctx,
            });
    let mut reason = UnresolvedReason::Unclassified;
    let (status, evidence): (&str, Cow<'static, str>) = match computed {
        LanguageMemberResult::Local(method)
            if matches!(
                method.kind.as_str(),
                k if k == NodeKind::Method.as_str() || k == NodeKind::Function.as_str()
            ) =>
        {
            graph.reference_edge(
                ctx.path,
                r,
                method.id.clone(),
                crate::models::tags::EdgeKind::parse(&r.kind),
                EdgeConfidence::Inferred,
            );
            (
                CoverageStatus::Resolved.as_str(),
                format!(
                    "computed receiver has statically proven member {}",
                    method.qualname
                )
                .into(),
            )
        }
        LanguageMemberResult::External {
            module,
            provider: Some(_),
            ..
        } => {
            reason = if ctx
                .profile
                .is_some_and(|profile| profile.linker().framework_magic_diagnostic(profile, module))
            {
                UnresolvedReason::FrameworkMagic
            } else {
                UnresolvedReason::FrameworkMember
            };
            (CoverageStatus::External.as_str(), module.to_string().into())
        }
        LanguageMemberResult::External {
            module,
            provider: None,
            ..
        } => {
            reason = UnresolvedReason::ExternalImportCall;
            (CoverageStatus::External.as_str(), module.to_string().into())
        }
        _ if literal_builtin => (
            CoverageStatus::Resolved.as_str(),
            format!("standard library or built-in callee: {}", r.expression).into(),
        ),
        _ if absent_workspace_method(ctx.input.by_name, r) => {
            reason = UnresolvedReason::NoWorkspaceMethod;
            (CoverageStatus::External.as_str(), "".into())
        }
        _ => {
            reason = UnresolvedReason::DynamicCallee;
            (CoverageStatus::Unresolved.as_str(), "".into())
        }
    };
    graph.reference_coverage_reason(ctx.path, r, status, reason, evidence);
}

fn resolve_language_reference<'a>(
    ctx: &PhaseContext<'a, '_, '_>,
    graph: &mut Graph,
    reference: &Reference,
    owner: Option<&'a Node>,
    dynamic: bool,
) -> bool {
    let mut phase = ctx.reference_phase(graph, reference, owner, ctx.profile);
    if dynamic {
        ctx.language_linker.dynamic_reference(&mut phase)
    } else {
        ctx.language_linker.early_reference(&mut phase)
    }
}

fn resolve_early_language_specials<'a>(
    ctx: &PhaseContext<'a, '_, '_>,
    graph: &mut Graph,
    q: &RefQuery<'a, '_>,
) -> bool {
    if q.active_profile.is_some_and(|profile| {
        profile.linker().builtin_this_member(
            &ctx.reference_phase(graph, q.r, q.owner, q.active_profile),
            q.expression,
            &ctx.returned_object_field_writes,
        )
    }) {
        emit_inferred(
            graph,
            ctx.path,
            q.r,
            semantic_context::Member::Builtin,
            q.builtin_origin,
        );
        return true;
    }
    if q.active_profile.is_some_and(|profile| {
        profile
            .linker()
            .object_reference(&mut crate::linker::traits::ObjectReference {
                phase: ctx.reference_phase(graph, q.r, q.owner, q.active_profile),
                aliases: ctx.aliases,
                ownership: &|node| ctx.object_ownership(node),
                calls: &ctx.lexical_this_calls,
                language_context: ctx.language_context,
                activation_signals: &ctx.facts.activation_signals,
            })
    }) {
        return true;
    }
    if q.active_profile.is_some_and(|profile| {
        profile.linker().lexical_this_member(
            &mut ctx.reference_phase(graph, q.r, q.owner, q.active_profile),
            q.expression,
            &ctx.lexical_this_calls,
        )
    }) {
        return true;
    }
    if q.r.kind == EdgeKind::Calls.as_str() && q.tail.is_empty() {
        if let Some(evidence) = ctx
            .language_linker
            .macro_callable_origin(q.r, ctx.language_context)
        {
            graph.reference_coverage_reason(
                ctx.path,
                q.r,
                CoverageStatus::External.as_str(),
                UnresolvedReason::LanguageBuiltin,
                evidence.into(),
            );
            return true;
        }
    }
    if q.tail.is_empty()
        && ctx.language_linker.template_lexical_reference(
            &mut ctx.reference_phase(graph, q.r, q.owner, q.active_profile),
            q.first,
            ctx.component_module,
        )
    {
        return true;
    }
    if resolve_language_reference(ctx, graph, q.r, q.owner, false) {
        return true;
    }
    if q.r.kind != EdgeKind::Imports.as_str()
        && matches!(
            q.r.receiver_hint.as_ref(),
            Some(ReceiverHint::TypeOnlyImport)
        )
    {
        graph.reference_coverage_reason(
            ctx.path,
            q.r,
            CoverageStatus::Unresolved.as_str(),
            UnresolvedReason::TypeOnlyImport,
            q.first.to_owned().into(),
        );
        return true;
    }
    false
}

/// Whether lexical lookup skips `scope`: callable bodies skip their enclosing class/impl
/// scope, and bare calls skip struct/enum scopes.
fn skips_lexical_scope(
    ctx: &PhaseContext<'_, '_, '_>,
    q: &RefQuery<'_, '_>,
    definition_scope: bool,
    scope_nodes: &[&Node],
) -> bool {
    if definition_scope || ctx.profile.is_some_and(|p| p.class_scope()) {
        return false;
    }
    let has_local = |kinds: [NodeKind; 2]| {
        scope_nodes.iter().any(|n| {
            n.path == *ctx.path && kinds.iter().any(|kind| n.kind.as_str() == kind.as_str())
        })
    };
    let in_callable = q.owner.is_some_and(|n| {
        matches!(
            n.kind.as_str(),
            k if k == NodeKind::Function.as_str() || k == NodeKind::Method.as_str()
        )
    });
    (in_callable && has_local([NodeKind::Class, NodeKind::Impl]))
        || (q.r.kind == EdgeKind::Calls.as_str()
            && q.tail.is_empty()
            && has_local([NodeKind::Struct, NodeKind::Enum]))
}

fn collect_lexical_scope_state<'a, 'file, 'res>(
    ctx: &'res PhaseContext<'a, 'file, 'res>,
    typed_parameters: &TypedParameters<'a, 'res>,
    q: &RefQuery<'a, '_>,
    definition_scope: bool,
    candidates: &mut Vec<&'res Node>,
    lookup_key: &mut String,
) -> ReferenceState<'res>
where
    'a: 'file,
    'file: 'res,
{
    let mut scope = q.scope;
    let mut shadowed = false;
    let mut typed_receiver = None;
    let mut lexical_head_declared = false;
    let builtin_member_candidate = !q.tail.is_empty() && ctx.builtin_in_scope(q.expression, q.r);
    let imported = ctx
        .alias_for(q.first, q.owner, definition_scope)
        .filter(|_| {
            ctx.language_linker.import_visible_at(
                &crate::linker::traits::ImportVisibility {
                    input: ctx.input,
                    path: ctx.path,
                    aliases: ctx.aliases,
                    alias_import_positions: &ctx.alias_import_positions,
                },
                q.r,
                definition_scope,
            )
        });
    candidates.clear();
    while !scope.is_empty() {
        if let Some(scope_nodes) = ctx.input.by_qual.get(scope) {
            if skips_lexical_scope(ctx, q, definition_scope, scope_nodes) {
                scope = scope.rsplit_once('.').map_or("", |(p, _)| p);
                continue;
            }
            if let Some(receiver) =
                match_active_binding_shadow(ctx, typed_parameters, q, scope_nodes)
            {
                shadowed = true;
                typed_receiver = receiver;
                break;
            }
        }
        if ctx
            .aliases
            .get(scope)
            .is_some_and(|a| a.contains_key(q.first))
        {
            break;
        }
        if collect_scope_lexical_candidates(
            ctx,
            q,
            scope,
            builtin_member_candidate,
            candidates,
            lookup_key,
            &mut lexical_head_declared,
        ) {
            break;
        }
        scope = scope.rsplit_once('.').map_or("", |(p, _)| p);
    }
    let receiver_name = q
        .owner
        .zip(ctx.profile)
        .is_some_and(|(n, p)| ctx.language_linker.resolve_receiver(p, q.first, n));
    let known_receiver = !q.tail.is_empty() && receiver_name && has_known_receiver_owner(ctx, q);
    ReferenceState {
        shadowed,
        typed_receiver,
        lexical_head_declared,
        known_receiver,
        receiver_name,
        imported,
        definition_scope,
        receiver_member: None,
        explicit_address: false,
        scope,
    }
}

fn run_pre_resolution_hooks<'a, 'file, 'res>(
    ctx: &'res PhaseContext<'a, 'file, 'res>,
    graph: &mut Graph,
    r: &Reference,
    owner: Option<&'res Node>,
    active_profile: Option<&dyn crate::languages::LanguageProfile>,
    builtin_origin: Option<&'static str>,
) -> Option<Option<crate::linker::traits::ExplicitModuleTarget>>
where
    'a: 'file,
    'file: 'res,
{
    let mut phase = ctx.reference_phase(graph, r, owner, active_profile);
    if active_profile.is_some_and(|profile| profile.linker().property_reference(&mut phase))
        || !configured_hint_is_effective(ctx, phase.graph, r)
        || active_profile.is_some_and(|profile| profile.linker().special_reference(&mut phase))
        || ctx.profile.is_some_and(|profile| {
            active_profile.is_none_or(|active| active.id() != profile.id())
                && profile.linker().special_reference(&mut phase)
        })
    {
        return None;
    }
    if members::resolve_computed_call(
        ctx.input,
        ctx.path,
        r,
        active_profile,
        builtin_origin,
        phase.graph,
    ) || resolve_configured_template_reference(ctx, phase.graph, r, owner)
    {
        return None;
    }
    Some(
        ctx.profile
            .and_then(|profile| profile.linker().explicit_module_target(profile, &phase)),
    )
}

fn match_active_binding_shadow<'a, 'file, 'res>(
    ctx: &'res PhaseContext<'a, 'file, 'res>,
    typed_parameters: &TypedParameters<'a, 'res>,
    q: &RefQuery<'a, '_>,
    scope_nodes: &[&'res Node],
) -> Option<Option<ReceiverType<'res>>>
where
    'a: 'file,
    'file: 'res,
{
    if !ctx.profile.is_none_or(|p| p.value_binding_applies(q.r)) {
        return None;
    }
    let (binding_owner, unique) = find_active_binding_owner(ctx, q, scope_nodes)?;
    let receiver = (!q.tail.is_empty() && unique)
        .then(|| {
            typed_parameters
                .get(
                    binding_owner.id.as_str(),
                    q.first,
                    q.r.kind == EdgeKind::Mutates.as_str(),
                )
                .copied()
        })
        .flatten();
    Some(receiver)
}

fn collect_scope_lexical_candidates<'a, 'file, 'res>(
    ctx: &'res PhaseContext<'a, 'file, 'res>,
    q: &RefQuery<'a, '_>,
    scope: &str,
    builtin_member_candidate: bool,
    candidates: &mut Vec<&'res Node>,
    lookup_key: &mut String,
    lexical_head_declared: &mut bool,
) -> bool
where
    'a: 'file,
    'file: 'res,
{
    if q.tail.is_empty() {
        candidates.extend(
            ctx.lookup(qualified(lookup_key, scope, q.expression))
                .iter()
                .copied()
                .filter(|n| n.path == *ctx.path && ctx.language_linker.admits_lexical_candidate(n)),
        );
        *lexical_head_declared |= !candidates.is_empty();
        return !candidates.is_empty();
    }
    if builtin_member_candidate {
        *lexical_head_declared |= ctx
            .lookup(qualified(lookup_key, scope, q.first))
            .iter()
            .any(|n| n.path == *ctx.path && ctx.language_linker.admits_lexical_candidate(n));
    }
    false
}

fn normalize_reference_expression<'a>(
    ctx: &PhaseContext<'_, '_, '_>,
    r: &'a Reference,
) -> Cow<'a, str> {
    let dotted = ctx.profile.map_or_else(
        || crate::languages::types::dotted_any(&r.expression),
        |profile| profile.type_syntax().dotted(&r.expression),
    );
    if let Cow::Owned(normalized) = dotted {
        let trimmed = normalized.trim_start_matches('.');
        if trimmed.len() == normalized.len() {
            Cow::Owned(normalized)
        } else {
            Cow::Owned(trimmed.to_owned())
        }
    } else if ctx
        .profile
        .is_some_and(|profile| profile.linker().script_receiver_syntax())
        && r.expression.contains("?.")
    {
        Cow::Owned(r.expression.replace("?.", "."))
    } else {
        Cow::Borrowed(r.expression.as_str())
    }
}

fn reject_type_only_import<'a, 'file, 'res>(
    ctx: &'res PhaseContext<'a, 'file, 'res>,
    graph: &mut Graph,
    r: &Reference,
    first: &str,
    tail: &str,
    owner: Option<&'a Node>,
    definition_scope: bool,
) -> bool
where
    'a: 'file,
    'file: 'res,
{
    let runtime_use = !tail.is_empty()
        || matches!(
            r.kind.as_str(),
            k if k == EdgeKind::Calls.as_str()
                || k == EdgeKind::Mutates.as_str()
                || k == EdgeKind::Handles.as_str()
        );
    if !runtime_use || !ctx.is_type_only(first, owner, definition_scope) {
        return false;
    }
    graph.reference_coverage_reason(
        ctx.path,
        r,
        CoverageStatus::Unresolved.as_str(),
        UnresolvedReason::TypeOnlyImport,
        first.to_owned().into(),
    );
    true
}

fn handle_shadowed_reference<'a, 'file, 'res>(
    ctx: &'res PhaseContext<'a, 'file, 'res>,
    graph: &mut Graph,
    q: &RefQuery<'a, '_>,
    state: &ReferenceState<'res>,
) -> bool
where
    'a: 'file,
    'file: 'res,
{
    let (r, owner) = (q.r, q.owner);
    if !state.shadowed
        || state.known_receiver
        || state
            .typed_receiver
            .is_some_and(|receiver| !matches!(receiver, ReceiverType::Unknown))
    {
        return false;
    }
    if r.kind == EdgeKind::Mutates.as_str() {
        // Mutating a local binding or untyped parameter is not a shadowed callable;
        // allow language-specific dynamic hooks, otherwise skip unresolved callee coverage.
        let _ = resolve_language_reference(ctx, graph, r, owner, true);
        return true;
    }
    if r.kind == EdgeKind::Calls.as_str() || r.kind == EdgeKind::Handles.as_str() {
        if !resolve_language_reference(ctx, graph, r, owner, true)
            && !matches!(r.receiver_hint, Some(ReceiverHint::CallableArg))
        {
            // Member calls lack a receiver type; bare calls invoke a local callback binding.
            let (status, reason) = match (absent_workspace_method(ctx.input.by_name, r), q.tail) {
                (true, _) => (
                    CoverageStatus::External,
                    UnresolvedReason::NoWorkspaceMethod,
                ),
                (false, "") => (
                    CoverageStatus::Unresolved,
                    UnresolvedReason::DynamicCallback,
                ),
                _ => (
                    CoverageStatus::Unresolved,
                    UnresolvedReason::UnresolvedReceiverType,
                ),
            };
            graph.reference_coverage_reason(ctx.path, r, status.as_str(), reason, "".into());
        }
        return true;
    }
    false
}

fn find_active_binding_owner<'a, 'file, 'res>(
    ctx: &'res PhaseContext<'a, 'file, 'res>,
    q: &RefQuery<'a, '_>,
    scope_nodes: &'res [&'a Node],
) -> Option<(&'a Node, bool)>
where
    'a: 'file,
    'file: 'res,
{
    let mut binding_owners = scope_nodes.iter().copied().filter(|node| {
        let node_flow = ctx
            .input
            .interner
            .lookup_symbol(&node.id)
            .and_then(|id| ctx.input.flows.and_then(|flows| flows.get(&id)).copied());
        node.path == *ctx.path
            && ctx.input.interner.has_node_binding(
                ctx.input.node_bindings,
                node.id.as_str(),
                q.first,
            )
            && ctx
                .language_linker
                .lexical_binding_active(q.r, node, node_flow, q.first)
            && !q.owner.is_some_and(|owner| {
                ctx.input.semantic_context.admits_commonjs_binding(
                    node,
                    q.first,
                    owner,
                    q.r.position(),
                )
            })
    });
    let binding_owner = binding_owners.next()?;
    Some((binding_owner, binding_owners.next().is_none()))
}

fn has_known_receiver_owner<'a, 'file, 'res>(
    ctx: &'res PhaseContext<'a, 'file, 'res>,
    q: &RefQuery<'a, '_>,
) -> bool
where
    'a: 'file,
    'file: 'res,
{
    let Some(owner) = q.owner else {
        return false;
    };
    if ctx
        .input
        .interner
        .has_node_binding(ctx.input.node_rebindings, owner.id.as_str(), q.first)
    {
        return false;
    }
    receiver_scope(owner).is_some_and(|scope| {
        ctx.input.by_qual.get(scope).is_some_and(|nodes| {
            nodes.iter().any(|n| {
                n.path == *ctx.path
                    && matches!(
                        n.kind.as_str(),
                        k if k == NodeKind::Class.as_str() || k == NodeKind::Impl.as_str()
                    )
            })
        })
    })
}

fn check_implicit_receiver_external<'a, 'file, 'res>(
    ctx: &'res PhaseContext<'a, 'file, 'res>,
    graph: &mut Graph,
    q: &RefQuery<'a, '_>,
    implicit_receiver: Option<(&str, String)>,
    state: &ReferenceState<'res>,
    candidates: &[&'res Node],
) -> bool
where
    'a: 'file,
    'file: 'res,
{
    let Some((implicit_receiver, evidence)) = implicit_receiver.filter(|_| {
        !state.shadowed
            && state.imported.is_none()
            && !state.lexical_head_declared
            && candidates.is_empty()
    }) else {
        return false;
    };
    let locally_owned_member = q
        .active_profile
        .is_some_and(|profile| profile.linker().is_implicit_self(q.first))
        && q.owner.is_some_and(|owner| {
            let receiver = state
                .known_receiver
                .then(|| ctx.local_receiver_class(owner))
                .flatten()
                .map(value_flow::TypeTarget::Local);
            (state.known_receiver && receiver.is_none())
                || receiver
                    .as_ref()
                    .or_else(|| {
                        ctx.input
                            .value_flow
                            .lookup(owner, q.first, q.r.position(), None)
                    })
                    .is_some_and(|receiver| {
                        matches!(
                            receiver,
                            value_flow::TypeTarget::Unknown
                                | value_flow::TypeTarget::Ambiguous
                                | value_flow::TypeTarget::Candidates { .. }
                        ) || !matches!(
                            ctx.input.semantic_context.lookup_member_mode(
                                receiver,
                                implicit_receiver
                                    .split('.')
                                    .next()
                                    .unwrap_or(implicit_receiver),
                                owner,
                                false
                            ),
                            semantic_context::Member::Unknown
                        )
                    })
        });
    if !locally_owned_member {
        graph.reference_coverage_reason(
            ctx.path,
            q.r,
            CoverageStatus::External.as_str(),
            UnresolvedReason::LanguageBuiltin,
            evidence.into(),
        );
        return true;
    }
    false
}
