use super::super::context::absent_workspace_method;
use super::context::PhaseContext;
use super::inferred::{RefQuery, ReferenceState};
use super::relation_edges;
use crate::linker::model::types::ReceiverType;
use crate::linker::profile::{member_index::LanguageMemberResult, ProfileLinker};
use crate::models::{
    compact_graph::CompactGraph as Graph,
    tags::{CoverageStatus, EdgeConfidence, EdgeKind, NodeKind},
    Node, ReceiverHint, Reference,
};
use acdd_core::contracts::facts::UnresolvedReason;
use std::borrow::Cow;

pub(super) fn finalize_and_emit<'a, 'file, 'res>(
    ctx: &'res PhaseContext<'a, 'file, 'res>,
    graph: &mut Graph,
    q: &RefQuery<'a, '_>,
    state: &ReferenceState<'res>,
    candidates: &mut Vec<&'res Node>,
    lookup_key: &mut String,
) where
    'a: 'file,
    'file: 'res,
{
    filter_candidates(ctx, q, state, candidates);
    disambiguate_candidates(ctx, graph, q.r, candidates);
    emit_resolution_outcome(ctx, graph, q, state, candidates, lookup_key);
}

fn filter_candidates<'a, 'file, 'res>(
    ctx: &'res PhaseContext<'a, 'file, 'res>,
    q: &RefQuery<'a, '_>,
    state: &ReferenceState<'res>,
    candidates: &mut Vec<&'res Node>,
) where
    'a: 'file,
    'file: 'res,
{
    if state.imported.is_none()
        && state.typed_receiver.is_none()
        && !matches!(&state.receiver_member, Some(LanguageMemberResult::Local(_)))
    {
        candidates.retain(|n| {
            n.path == *ctx.path
                || (ctx
                    .profile
                    .is_some_and(|p| p.sibling_accessible(ctx.path, &n.path))
                    && ctx
                        .input
                        .by_module
                        .get(n.path.as_str())
                        .into_iter()
                        .flatten()
                        .any(|m| m.kind == NodeKind::Module && m.qualname == ctx.file_module))
                || (!state.shadowed
                    && q.r.kind == EdgeKind::References.as_str()
                    && n.qualname == q.expression)
                || state.explicit_address
        });
    }
    add_extension_candidates(ctx, q, state, candidates);
    if q.r.kind == EdgeKind::Calls.as_str()
        && q.tail.is_empty()
        && state.imported.is_none()
        && !state.shadowed
        && candidates.is_empty()
    {
        if let Some(owner) = q.owner {
            candidates.extend(
                ctx.input
                    .semantic_context
                    .implicit_callables(owner, q.first),
            );
        }
    }
    candidates.retain(|n| candidate_matches_reference_kind(ctx, q, state, n));
    if matches!(
        q.r.kind.as_str(),
        k if k == EdgeKind::Calls.as_str() || k == EdgeKind::Handles.as_str()
    ) && !q.tail.is_empty()
    {
        candidates.retain(|candidate| {
            crate::languages::by_id(candidate.language.as_str()).is_none_or(|profile| {
                profile
                    .linker()
                    .admits_static_receiver_candidate(candidate, q.expression)
            })
        });
    }
}

/// Adds the candidates of a language reference extension, such as page or stylesheet globals.
fn add_extension_candidates<'a, 'file, 'res>(
    ctx: &'res PhaseContext<'a, 'file, 'res>,
    q: &RefQuery<'a, '_>,
    state: &ReferenceState<'res>,
    candidates: &mut Vec<&'res Node>,
) where
    'a: 'file,
    'file: 'res,
{
    let value_use =
        q.r.kind == EdgeKind::Calls.as_str() || q.r.kind == EdgeKind::References.as_str();
    if !value_use || state.imported.is_some() || state.typed_receiver.is_some() {
        return;
    }
    let Some(extension) = ctx.reference_extension() else {
        return;
    };
    // `ns.go` names a page global by its whole expression.
    let name = if q.tail.is_empty() {
        q.first
    } else {
        q.expression
    };
    candidates.extend(extension.candidates(ctx.path, q.owner, q.r, name));
}

/// Whether `n` can be the target of a `calls`/`handles` reference; a function passed as a value
/// reaches callables only, never constructors.
fn admits_call_target(n: &Node, function_value: bool) -> bool {
    matches!(n.kind, NodeKind::Function | NodeKind::Method)
        || (!function_value
            && matches!(
                n.kind,
                NodeKind::Class | NodeKind::Struct | NodeKind::Enum | NodeKind::Macro
            ))
}

fn disambiguate_candidates<'a, 'file, 'res>(
    ctx: &'res PhaseContext<'a, 'file, 'res>,
    graph: &mut Graph,
    r: &Reference,
    candidates: &mut Vec<&'res Node>,
) where
    'a: 'file,
    'file: 'res,
{
    candidates.sort_by(|a, b| a.id.cmp(&b.id));
    candidates.dedup_by_key(|n| &n.id);
    crate::linker::profile::traits::filter_stubs_and_overloads(candidates);
    if candidates.len() > 1 {
        if let Some(profile) = ctx.profile {
            profile.linker().filter_call_candidates(
                ctx.input.semantic_context.member_state(profile.id()),
                r.kind.as_str(),
                candidates,
            );
        }
    }
    if let Some(profile) = ctx.profile {
        profile
            .linker()
            .record_candidate_gaps(profile, r, candidates, ctx.path, graph);
    }
}

/// Origin of a builtin callee; every builtin is a `LanguageBuiltin` whose subject is its origin.
fn builtin_origin<'a, 'file, 'res>(
    ctx: &'res PhaseContext<'a, 'file, 'res>,
    q: &RefQuery<'a, '_>,
    is_builtin: bool,
) -> Option<Cow<'res, str>> {
    if !is_builtin {
        return None;
    }
    if let Some(origin) = ctx
        .profile
        .and_then(|profile| profile.linker().builtin_callee_origin(q.first))
    {
        return Some(Cow::Borrowed(origin));
    }
    if let Some(origin) =
        q.active_profile
            .zip(ctx.reference_extension())
            .and_then(|(profile, extension)| {
                profile
                    .linker()
                    .template_builtin(q.expression, extension.syntax_rules())
            })
    {
        return Some(Cow::Owned(origin));
    }
    if let Some(origin) = ctx
        .language_context
        .component_macro(q.expression)
        .map(|(rule, _)| {
            format!(
                "{}{}",
                rule.display
                    .builtin
                    .as_deref()
                    .unwrap_or("configured macro"),
                rule.provenance()
            )
        })
        .or_else(|| {
            ctx.input
                .semantic_context
                .autoimport(ctx.path, q.expression)
                .then(|| {
                    ctx.input
                        .semantic_context
                        .autoimport_evidence(ctx.path, q.expression)
                        .unwrap_or("configured runtime")
                        .to_owned()
                })
        })
    {
        return Some(Cow::Owned(origin));
    }
    q.active_profile
        .and_then(|profile| {
            profile.linker().platform_builtin_origin(
                profile,
                q.first,
                ctx.input
                    .semantic_context
                    .autoimport_evidence(ctx.path, q.first),
            )
        })
        .map(Cow::Borrowed)
}

/// Resolution status before external-origin reclassification, from candidate count and source proof.
fn candidate_base_status(
    state: &ReferenceState<'_>,
    candidate_count: usize,
    is_builtin: bool,
    source_present: bool,
    source_heuristic: bool,
) -> &'static str {
    let ambiguous_receiver = matches!(state.typed_receiver, Some(ReceiverType::Ambiguous))
        || matches!(
            &state.receiver_member,
            Some(LanguageMemberResult::Ambiguous)
        );
    let proven = (candidate_count == 1 || is_builtin) && source_present && !source_heuristic;
    let status = if ambiguous_receiver {
        CoverageStatus::Ambiguous
    } else if proven {
        CoverageStatus::Resolved
    } else if candidate_count == 0 || !source_present || source_heuristic {
        CoverageStatus::Unresolved
    } else {
        CoverageStatus::Ambiguous
    };
    status.as_str()
}

fn determine_external_origin_and_evidence<'a, 'file, 'res>(
    ctx: &'res PhaseContext<'a, 'file, 'res>,
    q: &RefQuery<'a, '_>,
    state: &ReferenceState<'res>,
    candidates: &[&'res Node],
    is_builtin: bool,
    source_present: bool,
    source_heuristic: bool,
) -> (&'static str, UnresolvedReason, Cow<'static, str>)
where
    'a: 'file,
    'file: 'res,
{
    let base_status = candidate_base_status(
        state,
        candidates.len(),
        is_builtin,
        source_present,
        source_heuristic,
    );
    let builtin_classified = builtin_origin(ctx, q, is_builtin);
    let external_import = ctx.profile.is_some_and(|profile| {
        profile.linker().external_annotation(
            profile,
            q.first,
            ctx.path,
            ctx.input.dependency_registry,
        )
    });
    let external_origin = resolve_external_origin(
        ctx,
        q,
        state,
        candidates,
        base_status,
        builtin_classified.as_deref(),
        external_import,
    );
    let framework_provider = match &state.receiver_member {
        Some(LanguageMemberResult::External { provider, .. }) => *provider,
        _ => None,
    };
    let no_workspace_method = external_origin.is_none()
        && base_status == CoverageStatus::Unresolved.as_str()
        && candidates.is_empty()
        && !is_builtin
        && !state.shadowed
        && !q.tail.is_empty()
        && absent_workspace_method(ctx.input.by_name, q.r);
    let status = if external_origin.is_some() || no_workspace_method {
        CoverageStatus::External.as_str()
    } else {
        base_status
    };
    let stub_target = match candidates {
        [candidate]
            if crate::languages::by_id(candidate.language.as_str())
                .is_some_and(|profile| profile.is_declaration_file(&candidate.path)) =>
        {
            Some(candidate.path.as_str())
        }
        _ => None,
    };
    let (reason, subject): (UnresolvedReason, Cow<'static, str>) =
        if !CoverageStatus::carries_reason(status) {
            (UnresolvedReason::Unclassified, "".into())
        } else if let Some(stub_path) = stub_target {
            (UnresolvedReason::AnalysisGap, stub_path.to_owned().into())
        } else if let Some(origin) = builtin_classified {
            (
                UnresolvedReason::LanguageBuiltin,
                origin.into_owned().into(),
            )
        } else if let Some((module, _)) = external_origin {
            external_import_reason(ctx, &module, framework_provider)
        } else if no_workspace_method {
            (UnresolvedReason::NoWorkspaceMethod, "".into())
        } else if let Some(ReceiverType::Local(receiver)) = state.typed_receiver {
            (
                UnresolvedReason::NoVerifiedMethod,
                receiver.qualname.to_string().into(),
            )
        } else if matches!(state.typed_receiver, Some(ReceiverType::Ambiguous)) {
            (UnresolvedReason::AnalysisGap, "".into())
        } else if is_builtin {
            (UnresolvedReason::LanguageBuiltin, "".into())
        } else if candidates.is_empty() {
            (UnresolvedReason::NoLexicalCandidate, "".into())
        } else {
            (UnresolvedReason::NoVerifiedMethod, "".into())
        };
    (status, reason, subject)
}

/// Typed reason and module subject for a reference resolved through an external import of `module`.
fn external_import_reason(
    ctx: &PhaseContext<'_, '_, '_>,
    module: &str,
    framework_provider: Option<&str>,
) -> (UnresolvedReason, Cow<'static, str>) {
    let profile = ctx.profile;
    let reason = if framework_provider.is_some() {
        if profile.is_some_and(|p| p.linker().framework_magic_diagnostic(p, module)) {
            UnresolvedReason::FrameworkMagic
        } else {
            UnresolvedReason::FrameworkMember
        }
    } else if profile.is_some_and(|p| p.linker().is_external_builtin_module(p, module)) {
        UnresolvedReason::LanguageBuiltin
    } else {
        UnresolvedReason::ExternalImportCall
    };
    (reason, module.to_owned().into())
}

/// Source node and heuristic flag of an edge; `implements` edges let the language linker rebind
/// the source from the `impl` block.
fn implementation_edge_source<'a, 'file, 'res>(
    ctx: &'res PhaseContext<'a, 'file, 'res>,
    q: &RefQuery<'a, '_>,
    lookup_key: &mut String,
) -> (Option<String>, bool)
where
    'a: 'file,
    'file: 'res,
{
    let default = (Some(q.r.source.clone()), false);
    if q.r.kind != EdgeKind::Implements.as_str() {
        return default;
    }
    let Some(implementation) = q.owner.filter(|node| node.kind == NodeKind::Impl) else {
        return default;
    };
    ctx.language_linker
        .implementation_source(crate::linker::profile::traits::ImplementationSource {
            implementation,
            file_module: ctx.file_module,
            by_qual: ctx.input.by_qual,
            by_name: ctx.input.by_name,
            aliases: ctx.aliases,
            lookup_key,
        })
        .unwrap_or(default)
}

/// Classifies a resolved reference edge: a base that is an interface (or protocol/ABC) of a
/// non-interface owner is `Implements`, other bases `Inherits`; any other kind keeps its tag.
fn resolved_edge_kind(
    r: &Reference,
    candidate: &Node,
    owner: Option<&Node>,
    semantic_context: &crate::linker::semantic_context::Context<'_>,
) -> Option<EdgeKind> {
    if r.kind != EdgeKind::Bases.as_str() && r.kind != EdgeKind::Inherits.as_str() {
        return EdgeKind::parse(&r.kind);
    }
    let is_abstract = |node: &Node| {
        node.kind == NodeKind::Interface || semantic_context.is_abstract_contract(node)
    };
    Some(
        if is_abstract(candidate) && owner.is_some_and(|n| !is_abstract(n)) {
            EdgeKind::Implements
        } else {
            EdgeKind::Inherits
        },
    )
}

fn emit_resolution_outcome<'a, 'file, 'res>(
    ctx: &'res PhaseContext<'a, 'file, 'res>,
    graph: &mut Graph,
    q: &RefQuery<'a, '_>,
    state: &ReferenceState<'res>,
    candidates: &[&'res Node],
    lookup_key: &mut String,
) where
    'a: 'file,
    'file: 'res,
{
    let r = q.r;
    let (source, source_heuristic) = implementation_edge_source(ctx, q, lookup_key);
    let is_builtin = candidates.is_empty()
        && !state.shadowed
        && state.imported.is_none()
        && !state.lexical_head_declared
        && ctx.builtin_in_scope(q.expression, r);
    let (status, reason, evidence) = determine_external_origin_and_evidence(
        ctx,
        q,
        state,
        candidates,
        is_builtin,
        source.is_some(),
        source_heuristic,
    );
    // A field write through an unproven non-receiver (untyped parameter, global, pattern binding)
    // is not a missing callee: fail quiet instead of adding coverage noise.
    let unbound_write = r.kind == EdgeKind::Mutates.as_str()
        && candidates.is_empty()
        && !state.receiver_name
        && status == CoverageStatus::Unresolved.as_str();
    if !unbound_write {
        graph.reference_coverage_reason(ctx.path, r, status, reason, evidence);
    }
    let (Some(source), [candidate]) = (source, candidates) else {
        return;
    };
    let exact_same_class_member_reference = r.kind == EdgeKind::References.as_str()
        && matches!(
            &state.receiver_member,
            Some(LanguageMemberResult::Local(member))
                if matches!(
                    member.kind.as_str(),
                    k if k == NodeKind::Field.as_str() || k == NodeKind::Class.as_str()
                )
        );
    let target = candidate.id.as_str();
    let (src, dst) = if r.kind == EdgeKind::Decorates.as_str() {
        (target, source.as_str())
    } else {
        (source.as_str(), target)
    };
    let Some(kind) = resolved_edge_kind(r, candidate, q.owner, ctx.input.semantic_context) else {
        return;
    };
    let confidence = if source_heuristic {
        EdgeConfidence::Heuristic
    } else if state.typed_receiver.is_some()
        || (state.receiver_member.is_some() && !exact_same_class_member_reference)
    {
        EdgeConfidence::Inferred
    } else {
        EdgeConfidence::Exact
    };
    if let Some(edge) = graph.push_edge(ctx.path, src, dst, kind, r.line, r.expression.as_str()) {
        edge.confidence(confidence);
    }
    if (kind == EdgeKind::Implements || kind == EdgeKind::Inherits)
        && r.kind != EdgeKind::Decorates.as_str()
    {
        let source_container_id = if q.owner.is_some_and(|n| n.kind == NodeKind::Impl) {
            r.source.as_str()
        } else {
            src
        };
        relation_edges::emit_inherited_method_edges(
            ctx.input,
            graph,
            ctx.path,
            candidate,
            source_container_id,
        );
    }
}

fn candidate_matches_reference_kind<'a, 'file, 'res>(
    ctx: &'res PhaseContext<'a, 'file, 'res>,
    q: &RefQuery<'a, '_>,
    state: &ReferenceState<'res>,
    n: &Node,
) -> bool
where
    'a: 'file,
    'file: 'res,
{
    let macro_reference = q
        .active_profile
        .is_some_and(|profile| profile.linker().macro_reference_candidate(q.owner, n));
    match q.r.kind.as_str() {
        k if k == EdgeKind::Inherits.as_str() || k == EdgeKind::Bases.as_str() => matches!(
            n.kind.as_str(),
            nk if nk == NodeKind::Class.as_str()
                || nk == NodeKind::Interface.as_str()
                || nk == NodeKind::Struct.as_str()
        ),
        k if k == EdgeKind::Implements.as_str() => matches!(
            n.kind.as_str(),
            nk if nk == NodeKind::Trait.as_str() || nk == NodeKind::Interface.as_str()
        ),
        k if k == EdgeKind::Mutates.as_str() => n.kind == NodeKind::Field,
        k if k == EdgeKind::References.as_str() => {
            let value_position = matches!(q.r.receiver_hint, Some(ReceiverHint::ValuePosition));
            matches!(
                n.kind.as_str(),
                nk if nk == NodeKind::Class.as_str()
                    || nk == NodeKind::Enum.as_str()
                    || nk == NodeKind::Type.as_str()
                    || nk == NodeKind::Struct.as_str()
                    || nk == NodeKind::Trait.as_str()
                    || nk == NodeKind::Interface.as_str()
                    || nk == NodeKind::Field.as_str()
                    || nk == NodeKind::Constant.as_str()
            ) || (value_position
                && matches!(
                    n.kind,
                    NodeKind::Function
                        | NodeKind::Method
                        | NodeKind::Constructor
                        | NodeKind::Variable
                        | NodeKind::Object
                ))
                || (n.kind == NodeKind::Function
                    && (!q.tail.is_empty()
                        || (state.imported.is_some()
                            && !ctx.is_type_only(q.first, q.owner, state.definition_scope)
                            && ctx.input.interner.lookup_symbol(&q.r.source).is_some_and(
                                |source| {
                                    ctx.value_queries.contains(&(
                                        source,
                                        q.r.expression.as_str(),
                                        q.r.line,
                                        q.r.column,
                                    ))
                                },
                            ))))
                || macro_reference
                || (!value_position
                    && crate::languages::by_id(n.language.as_str())
                        .is_some_and(|profile| profile.linker().component_default_export(n)))
        }
        _ => admits_call_target(
            n,
            matches!(q.r.receiver_hint, Some(ReceiverHint::ValuePosition)),
        ),
    }
}

fn resolve_external_origin<'a, 'file, 'res>(
    ctx: &'res PhaseContext<'a, 'file, 'res>,
    q: &RefQuery<'a, '_>,
    state: &ReferenceState<'res>,
    candidates: &[&'res Node],
    base_status: &str,
    builtin_origin: Option<&str>,
    external_import: bool,
) -> Option<(String, usize)>
where
    'a: 'file,
    'file: 'res,
{
    if let Some(LanguageMemberResult::External {
        module,
        import_line,
        ..
    }) = &state.receiver_member
    {
        return Some(((*module).to_owned(), *import_line));
    }
    if let Some(ReceiverType::External(module, import_line)) = state.typed_receiver {
        return (import_line <= q.r.line).then_some((module.to_owned(), import_line));
    }
    if let Some(origin) = builtin_origin {
        return Some((origin.to_owned(), 0));
    }
    if base_status != CoverageStatus::Unresolved.as_str()
        || state.shadowed
        || !candidates.is_empty()
    {
        return None;
    }
    let external_call = ctx.external_call_for(q.first, q.owner, q.r.position());
    if !(state.imported.is_some_and(|targets| targets.is_empty())
        || external_import
        || external_call.is_some())
    {
        return None;
    }
    if let Some(target) = external_call.filter(|(_, import_line)| *import_line <= q.r.line) {
        Some((target.0.clone(), target.1))
    } else if external_import {
        Some((q.first.to_owned(), 0))
    } else {
        None
    }
}
