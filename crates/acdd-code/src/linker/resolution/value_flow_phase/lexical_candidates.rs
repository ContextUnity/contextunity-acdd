//! Lexical, imported, and explicit-path candidate collection for references that no inferred
//! receiver resolved.

use super::super::context::emit_inferred;
use super::context::{receiver_scope, PhaseContext};
use super::inferred::{RefQuery, ReferenceState};
use crate::linker::profile::{member_index::LanguageMemberResult, ProfileLinker};
use crate::linker::{
    model::types::{qualified, ReceiverType},
    profile::traits::receiver_language_requires_static,
    semantic_context, value_flow,
};
use crate::models::{
    compact_graph::CompactGraph as Graph,
    tags::{EdgeKind, NodeKind},
    Node,
};

pub(super) fn resolve_lexical_or_imported_candidates<'a, 'file, 'res>(
    ctx: &'res PhaseContext<'a, 'file, 'res>,
    graph: &mut Graph,
    q: &RefQuery<'a, '_>,
    state: &mut ReferenceState<'res>,
    candidates: &mut Vec<&'res Node>,
    lookup_key: &mut String,
) -> bool
where
    'a: 'file,
    'file: 'res,
{
    if let Some(ReceiverType::Local(receiver)) = state.typed_receiver {
        candidates.extend(
            ctx.lookup(qualified(lookup_key, &receiver.qualname, q.tail))
                .iter()
                .copied()
                .filter(|candidate| candidate.path == receiver.path),
        );
    }
    if let Some(LanguageMemberResult::Local(method)) = &state.receiver_member {
        candidates.clear();
        candidates.push(*method);
    }
    if matches!(
        &state.receiver_member,
        Some(
            LanguageMemberResult::Unknown
                | LanguageMemberResult::Ambiguous
                | LanguageMemberResult::External { .. }
                | LanguageMemberResult::Open
        )
    ) {
        candidates.clear();
    }
    if candidates.is_empty() && state.typed_receiver.is_none() && state.receiver_member.is_none() {
        if resolve_from_imported(ctx, graph, q, state, candidates, lookup_key) {
            return true;
        }
        if candidates.is_empty()
            && state.imported.is_none()
            && state.typed_receiver.is_none()
            && state.receiver_member.is_none()
        {
            resolve_lexical_fallback(ctx, q, state, candidates, lookup_key);
        }
    }
    let explicit_address = resolve_explicit_paths(
        ctx,
        q.owner,
        q.keyword_explicit,
        q.module_target,
        state,
        candidates,
    );
    state.set_explicit_address(explicit_address);
    false
}

fn resolve_imported_static_type_member<'a, 'file, 'res>(
    ctx: &'res PhaseContext<'a, 'file, 'res>,
    graph: &mut Graph,
    q: &RefQuery<'a, '_>,
    imported: &[&'res Node],
) -> bool
where
    'a: 'file,
    'file: 'res,
{
    let (Some(owner), [receiver]) = (q.owner, imported) else {
        return false;
    };
    if !crate::languages::by_id(receiver.language.as_str())
        .is_some_and(|profile| profile.linker().supports_static_import_receiver())
        || !matches!(
            receiver.kind,
            NodeKind::Class | NodeKind::Struct | NodeKind::Enum | NodeKind::Interface
        )
    {
        return false;
    }
    let receiver_target = value_flow::TypeTarget::Local(receiver);
    let member =
        ctx.input
            .semantic_context
            .lookup_member_mode(&receiver_target, q.tail, owner, true);
    let member = match (q.r.kind.as_str(), &member) {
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
        _ => member,
    };
    if !matches!(member, semantic_context::Member::Unknown)
        || receiver_language_requires_static(imported[0])
    {
        emit_inferred(graph, ctx.path, q.r, member, q.builtin_origin);
        return true;
    }
    false
}

fn resolve_from_imported<'a, 'file, 'res>(
    ctx: &'res PhaseContext<'a, 'file, 'res>,
    graph: &mut Graph,
    q: &RefQuery<'a, '_>,
    state: &ReferenceState<'res>,
    candidates: &mut Vec<&'res Node>,
    lookup_key: &mut String,
) -> bool
where
    'a: 'file,
    'file: 'res,
{
    let Some(imported) = state.imported.filter(|_| !state.shadowed) else {
        return false;
    };
    if q.tail.is_empty() {
        let phase = ctx.reference_phase(graph, q.r, q.owner, q.active_profile);
        let commonjs_default = ctx.language_linker.imported_default_callable(
            &phase,
            q.first,
            ctx.facts,
            imported,
            ctx.language_package_exports(),
            lookup_key,
        );
        if let Some(callable) = commonjs_default {
            candidates.push(callable);
        } else {
            candidates.extend_from_slice(imported);
        }
        return false;
    }
    if resolve_imported_static_type_member(ctx, graph, q, imported) {
        return true;
    }
    if resolve_imported_module_call(ctx, graph, q, state, imported, lookup_key) {
        return true;
    }
    for n in imported {
        collect_imported_target_candidates(ctx, q, n, candidates, lookup_key);
    }
    if needs_explicit_reexport(candidates) {
        let phase = ctx.reference_phase(graph, q.r, q.owner, ctx.profile);
        let callable = ctx
            .language_linker
            .imported_callable(&phase, imported, q.tail);
        if !callable.is_empty() {
            candidates
                .retain(|n| !matches!(n.kind, NodeKind::Module | NodeKind::ModuleDeclaration));
            candidates.extend(callable);
        }
        let single_module = match imported.as_slice() {
            [module]
                if module.kind == NodeKind::Module
                    && !crate::languages::by_id(module.language.as_str())
                        .is_some_and(|profile| profile.linker().imported_module_first()) =>
            {
                Some(*module)
            }
            _ => None,
        };
        if let Some(module) = single_module.filter(|_| needs_explicit_reexport(candidates)) {
            candidates.extend(ctx.language_linker.resolve_imported_member(
                ctx.input.interner,
                module,
                q.tail,
                &ctx.input.index,
                ctx.language_package_exports(),
                lookup_key,
            ));
        }
    }
    false
}

fn collect_imported_target_candidates<'a, 'file, 'res>(
    ctx: &'res PhaseContext<'a, 'file, 'res>,
    q: &RefQuery<'a, '_>,
    n: &'a Node,
    candidates: &mut Vec<&'res Node>,
    lookup_key: &mut String,
) where
    'a: 'file,
    'file: 'res,
{
    let linker = crate::languages::by_id(n.language.as_str()).map(|profile| profile.linker());
    if n.kind == NodeKind::Module && linker.is_some_and(|linker| linker.imported_module_first()) {
        candidates.extend(ctx.language_linker.resolve_imported_member(
            ctx.input.interner,
            n,
            q.tail,
            &ctx.input.index,
            ctx.language_package_exports(),
            lookup_key,
        ));
        return;
    }
    let associated = q
        .owner
        .filter(|_| {
            !q.tail.contains('.') && linker.is_some_and(|linker| linker.associated_member_owner(n))
        })
        .map(|owner| {
            ctx.linker
                .member_lookup
                .lookup_member(n.language.as_str(), n, q.tail, true, owner)
                .into_nodes()
        })
        .filter(|targets| !targets.is_empty());
    if let Some(targets) = associated {
        candidates.extend(targets);
        return;
    }
    let before_len = candidates.len();
    candidates.extend(
        ctx.lookup(qualified(lookup_key, &n.qualname, q.tail))
            .iter()
            .copied()
            .filter(|target| target.path == n.path),
    );
    if candidates.len() != before_len
        || !linker.is_some_and(|linker| linker.associated_module_owner(n))
    {
        return;
    }
    let type_member = q
        .tail
        .split_once('.')
        .filter(|(_, member_name)| !member_name.contains('.'))
        .zip(q.owner);
    if let Some(((ty_name, member_name), owner)) = type_member {
        candidates.extend(lookup_associated_member(
            ctx.lookup(qualified(lookup_key, &n.qualname, ty_name)),
            n.path.as_str(),
            member_name,
            owner,
            &ctx.linker.member_lookup,
            ctx.language_linker,
        ));
    }
}

fn resolve_imported_module_call<'a, 'file, 'res>(
    ctx: &'res PhaseContext<'a, 'file, 'res>,
    graph: &mut Graph,
    q: &RefQuery<'a, '_>,
    state: &ReferenceState<'res>,
    imported: &[&'res Node],
    lookup_key: &mut String,
) -> bool
where
    'a: 'file,
    'file: 'res,
{
    if !(matches!(
        q.r.kind.as_str(),
        k if k == EdgeKind::Calls.as_str() || k == EdgeKind::Handles.as_str()
    ) && ctx
        .alias_import_positions
        .get(&(state.scope, q.first))
        .is_some_and(|position| *position <= q.r.position()))
    {
        return false;
    }
    let [module] = imported else {
        return false;
    };
    let phase = ctx.reference_phase(graph, q.r, q.owner, ctx.profile);
    let Some((origin, _, provider)) = ctx
        .language_linker
        .imported_external_member(&phase, module, q.tail, lookup_key)
    else {
        return false;
    };
    emit_inferred(
        graph,
        ctx.path,
        q.r,
        semantic_context::Member::External(origin, provider),
        q.builtin_origin,
    );
    true
}

fn resolve_lexical_fallback<'a, 'file, 'res>(
    ctx: &'res PhaseContext<'a, 'file, 'res>,
    q: &RefQuery<'a, '_>,
    state: &ReferenceState<'res>,
    candidates: &mut Vec<&'res Node>,
    lookup_key: &mut String,
) where
    'a: 'file,
    'file: 'res,
{
    if !q.tail.is_empty() && !state.shadowed {
        candidates.extend_from_slice(ctx.lookup(q.expression));
    }
    if !candidates.is_empty() {
        return;
    }
    if q.tail.is_empty() {
        candidates.extend_from_slice(ctx.lookup(qualified(
            lookup_key,
            ctx.file_module,
            q.expression,
        )));
    } else if state.known_receiver {
        if let Some(owner) = q.owner {
            let receiver_owner = ctx
                .linker
                .member_lookup
                .receiver_for(owner.language.as_str(), owner)
                .map(|receiver| receiver.qualname.as_str());
            let scope = receiver_owner.unwrap_or_else(|| {
                let scope = receiver_scope(owner).unwrap_or("");
                ctx.language_linker.member_owner_scope(scope)
            });
            candidates.extend_from_slice(ctx.lookup(qualified(lookup_key, scope, q.tail)));
        }
    } else if !state.shadowed {
        candidates.extend_from_slice(ctx.lookup(qualified(
            lookup_key,
            ctx.file_module,
            q.expression,
        )));
        if candidates.is_empty() && !q.tail.contains('.') {
            if let Some(owner) = q.owner {
                candidates.extend(lookup_associated_member(
                    ctx.lookup(qualified(lookup_key, ctx.file_module, q.first)),
                    ctx.path,
                    q.tail,
                    owner,
                    &ctx.linker.member_lookup,
                    ctx.language_linker,
                ));
            }
        }
    }
}

fn push_explicit_constant_member<'a, 'res>(
    ctx: &'res PhaseContext<'a, '_, 'res>,
    owner: Option<&'res Node>,
    namespace: &str,
    candidates: &mut Vec<&'res Node>,
) {
    let (Some(owner), Some((const_qual, member))) = (owner, namespace.rsplit_once('.')) else {
        return;
    };
    candidates.extend(
        ctx.lookup(const_qual)
            .iter()
            .copied()
            .filter(|node| node.kind == crate::models::tags::NodeKind::Constant)
            .filter_map(|node| {
                ctx.language_linker.explicit_constant_member(
                    node,
                    member,
                    owner,
                    ctx.input.semantic_context,
                )
            }),
    );
}

fn needs_explicit_reexport(candidates: &[&Node]) -> bool {
    candidates.is_empty()
        || candidates
            .iter()
            .all(|n| matches!(n.kind, NodeKind::Module | NodeKind::ModuleDeclaration))
}

fn extend_explicit_reexports<'a, 'file, 'res>(
    ctx: &'res PhaseContext<'a, 'file, 'res>,
    target: &crate::linker::profile::traits::ExplicitModuleTarget,
    candidates: &mut Vec<&'res Node>,
) where
    'a: 'file,
    'file: 'res,
{
    let reexported = ctx.language_linker.explicit_reexport_targets(
        crate::linker::profile::traits::ExplicitReexport {
            input: ctx.input,
            file_module: ctx.file_module,
            target,
        },
    );
    if !reexported.is_empty() {
        candidates.retain(|n| !matches!(n.kind, NodeKind::Module | NodeKind::ModuleDeclaration));
        candidates.extend(reexported);
    }
}

fn resolve_explicit_paths<'a, 'file, 'res>(
    ctx: &'res PhaseContext<'a, 'file, 'res>,
    owner: Option<&'res Node>,
    keyword_explicit: bool,
    module_target: Option<&crate::linker::profile::traits::ExplicitModuleTarget>,
    state: &ReferenceState<'res>,
    candidates: &mut Vec<&'res Node>,
) -> bool
where
    'a: 'file,
    'file: 'res,
{
    let mut explicit_address = keyword_explicit;
    if keyword_explicit {
        candidates.clear();
        if let Some(target) = module_target {
            candidates.extend_from_slice(ctx.lookup(target.namespace.as_str()));
            if needs_explicit_reexport(candidates) {
                extend_explicit_reexports(ctx, target, candidates);
            }
            if candidates.is_empty() {
                push_explicit_constant_member(ctx, owner, &target.namespace, candidates);
            }
        }
    } else if !state.shadowed
        && state.imported.is_none()
        && state.typed_receiver.is_none()
        && state.receiver_member.is_none()
        && (!state.lexical_head_declared || module_target.is_some())
        && needs_explicit_reexport(candidates)
    {
        if let Some(target) = module_target {
            candidates.extend(
                ctx.lookup(target.namespace.as_str())
                    .iter()
                    .copied()
                    .filter(|n| {
                        ctx.language_linker.explicit_module_visible(
                            &crate::linker::profile::traits::ExplicitModuleVisibility {
                                input: ctx.input,
                                node: n,
                                file_module: ctx.file_module,
                            },
                        )
                    }),
            );
            if needs_explicit_reexport(candidates) {
                extend_explicit_reexports(ctx, target, candidates);
            }
            explicit_address = !candidates.is_empty();
        }
    }
    explicit_address
}

fn lookup_associated_member<'a>(
    candidates: &[&'a Node],
    expected_path: &str,
    member_name: &str,
    owner: &Node,
    member_lookup: &semantic_context::LanguageMemberLookup<'_, 'a>,
    linker: &dyn crate::linker::profile::LanguageLinker,
) -> Vec<&'a Node> {
    let mut matching = candidates
        .iter()
        .copied()
        .filter(|target| target.path == expected_path && linker.associated_member_owner(target));
    let Some(ty_node) = matching.next() else {
        return Vec::new();
    };
    if matching.next().is_some() {
        return Vec::new();
    }
    member_lookup
        .lookup_member(owner.language.as_str(), ty_node, member_name, true, owner)
        .into_nodes()
}
