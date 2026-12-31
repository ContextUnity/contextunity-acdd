//! Lexical scope walk that gathers binding shadows, typed parameter receivers, and same-file
//! lexical candidates into a reference's [`ReferenceState`].

use super::context::{receiver_scope, PhaseContext};
use super::inferred::{RefQuery, ReferenceState};
use super::parameters::TypedParameters;
use crate::linker::model::types::{qualified, ReceiverType};
use crate::models::{
    tags::{EdgeKind, NodeKind},
    Node,
};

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

pub(super) fn collect_lexical_scope_state<'a, 'file, 'res>(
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
                &crate::linker::profile::traits::ImportVisibility {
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
