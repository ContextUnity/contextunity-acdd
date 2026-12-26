use super::super::context::{chained_member_receiver, emit_inferred};
use super::super::input::ResolutionInput;
use crate::languages::profile::ProfileLinker;
use crate::languages::LanguageProfile;
use crate::linker::{semantic_context, value_flow};
use crate::models::{compact_graph::CompactGraph as Graph, Node, ReceiverHint, Reference};
use acdd_core::contracts::facts::UnresolvedReason;

pub(super) fn resolve_computed_call(
    input: &ResolutionInput<'_>,
    path: &str,
    reference: &Reference,
    active_profile: Option<&dyn LanguageProfile>,
    builtin_origin: Option<&'static str>,
    graph: &mut Graph,
) -> bool {
    if !(matches!(reference.kind.as_str(), "calls" | "handles")
        || (reference.kind == "references"
            && active_profile
                .is_some_and(|profile| profile.linker().admits_computed_reference(profile.id()))
            && matches!(
                reference.receiver_hint,
                Some(ReceiverHint::TypedCallResult { .. })
            )))
    {
        return false;
    }
    let Some(owner) = input
        .interner
        .lookup_node(input.by_id, reference.source.as_str())
    else {
        return false;
    };
    if let Some(
        ReceiverHint::CallResult { member, .. }
        | ReceiverHint::ConstructorResult { member, .. }
        | ReceiverHint::TypedCallResult { member, .. },
    ) = &reference.receiver_hint
    {
        if emit_computed_receiver_member(
            input,
            (path, reference, owner, active_profile, builtin_origin),
            member,
            graph,
        ) {
            return true;
        }
    }
    if let Some(ReceiverHint::StringLiteral { member }) = &reference.receiver_hint {
        if active_profile.is_some_and(|profile| {
            input
                .semantic_context
                .lookup_builtin_member(path, profile.id(), "string", member)
        }) {
            emit_inferred(
                graph,
                path,
                reference,
                semantic_context::Member::Builtin,
                builtin_origin,
            );
            return true;
        }
    }
    false
}

fn emit_computed_receiver_member(
    input: &ResolutionInput<'_>,
    (path, reference, owner, active_profile, builtin_origin): (
        &str,
        &Reference,
        &Node,
        Option<&dyn LanguageProfile>,
        Option<&'static str>,
    ),
    member: &str,
    graph: &mut Graph,
) -> bool {
    let Some(receiver) = input
        .value_flow
        .computed_receiver(reference)
        .filter(|receiver| !matches!(receiver, value_flow::TypeTarget::Unknown))
    else {
        return false;
    };
    // A union-typed call result joins like any other candidate receiver (ADR 0010 bound).
    if resolve_candidate_join(
        path,
        reference,
        member,
        owner,
        Some(receiver),
        input.semantic_context,
        graph,
    ) {
        return true;
    }
    let (fields, final_member) = member.rsplit_once('.').unwrap_or(("", member));
    let Some(nested_receiver) = chained_member_receiver(
        receiver,
        fields,
        owner,
        path,
        reference.position(),
        input,
        active_profile,
    ) else {
        return false;
    };
    let resolved_receiver = nested_receiver.as_ref();
    let result = input
        .semantic_context
        .lookup_member(resolved_receiver, final_member, owner);
    let result =
        if reference.kind == "references" && matches!(result, semantic_context::Member::Unknown) {
            input
                .semantic_context
                .lookup_property(resolved_receiver, final_member, owner)
        } else {
            result
        };
    if let (Some(profile), semantic_context::Member::Local(node)) = (active_profile, &result) {
        if !profile.linker().admits_dynamic_member(
            input.semantic_context.member_state(profile.id()),
            reference.dynamic,
            node,
        ) {
            return false;
        }
    }
    let result = match result {
        semantic_context::Member::Local(node)
            if crate::languages::by_id(node.language.as_str()).is_some_and(|profile| {
                !profile
                    .linker()
                    .member_visible_at(node, path, reference.line, reference.column)
            }) =>
        {
            semantic_context::Member::Unknown
        }
        other => other,
    };
    let origin = active_profile.map_or(builtin_origin, |profile| {
        profile
            .linker()
            .builtin_member_origin(resolved_receiver, builtin_origin, true)
    });
    super::inferred::emit_resolved_with_polymorphism(
        graph,
        (path, reference, owner.is_test),
        (resolved_receiver, final_member),
        result,
        origin,
        input.semantic_context,
    );
    true
}

fn member_is_visible(method: &Node, path: &str, reference: &Reference) -> bool {
    crate::languages::by_id(method.language.as_str()).is_none_or(|profile| {
        profile
            .linker()
            .member_visible_at(method, path, reference.line, reference.column)
    })
}

fn collect_union_call_targets<'a>(
    targets: &[&'a Node],
    member: &str,
    owner: &'a Node,
    path: &str,
    reference: &Reference,
    semantic_context: &semantic_context::Context<'a>,
) -> (usize, Vec<String>, Vec<String>, bool) {
    let mut declared = Vec::new();
    let mut nominal = Vec::new();
    let mut structural = Vec::new();
    let mut complete = true;
    for class in targets {
        let receiver = value_flow::TypeTarget::Local(class);
        let semantic_context::Member::Local(method) =
            semantic_context.lookup_member_mode(&receiver, member, owner, false)
        else {
            complete = false;
            continue;
        };
        if method.kind != crate::models::tags::NodeKind::Method
            || !member_is_visible(method, path, reference)
        {
            complete = false;
            continue;
        }
        declared.push(method.id.clone());
        nominal.push(method.id.clone());
        if let Some(poly) =
            semantic_context.polymorphic_implementors(class, member, method, owner.is_test)
        {
            nominal.extend(
                poly.nominal
                    .into_iter()
                    .filter(|m| member_is_visible(m, path, reference))
                    .map(|m| m.id.clone()),
            );
            structural.extend(
                poly.structural
                    .into_iter()
                    .filter(|m| member_is_visible(m, path, reference))
                    .map(|m| m.id.clone()),
            );
        }
    }
    declared.sort_unstable();
    declared.dedup();
    nominal.sort_unstable();
    nominal.dedup();
    structural.sort_unstable();
    structural.dedup();
    structural.retain(|id| nominal.binary_search(id).is_err());
    (declared.len(), nominal, structural, complete)
}

pub(super) fn resolve_candidate_join(
    path: &str,
    reference: &Reference,
    tail: &str,
    owner: &Node,
    inferred: Option<&value_flow::TypeTarget<'_>>,
    semantic_context: &semantic_context::Context<'_>,
    graph: &mut Graph,
) -> bool {
    let Some(value_flow::TypeTarget::Candidates {
        targets,
        complete,
        exhausted,
    }) = inferred
    else {
        return false;
    };
    if reference.kind != "calls" {
        return false;
    }

    let (fields, member) = tail.rsplit_once('.').unwrap_or(("", tail));
    let (declared_count, nominal, structural, resolved_all) =
        if fields.is_empty() && !member.is_empty() && !exhausted {
            collect_union_call_targets(targets, member, owner, path, reference, semantic_context)
        } else {
            (0, Vec::new(), Vec::new(), false)
        };
    let member_complete = *complete && !*exhausted && fields.is_empty() && resolved_all;
    let nominal_overflow = nominal.len() > value_flow::MAX_CANDIDATE_BRANCH_JOINS;
    let candidate_names = targets
        .iter()
        .map(|target| target.qualname.as_str())
        .collect::<Vec<_>>()
        .join(", ");
    // An overflowing or incomplete join is an analysis gap; declared union members govern ambiguity.
    let (status, reason) = if !member_complete || nominal_overflow {
        ("unresolved", UnresolvedReason::AnalysisGap)
    } else if declared_count > 1 {
        ("ambiguous", UnresolvedReason::Unclassified)
    } else {
        ("unresolved", UnresolvedReason::NoVerifiedMethod)
    };
    graph.reference_coverage_reason(path, reference, status, reason, candidate_names.into());
    if !nominal_overflow {
        let nominal_refs: Vec<&str> = nominal.iter().map(String::as_str).collect();
        let structural_refs: Vec<&str> = structural.iter().map(String::as_str).collect();
        super::inferred::emit_bounded_possible_calls(
            graph,
            path,
            reference,
            &nominal_refs,
            &structural_refs,
        );
    }
    true
}
