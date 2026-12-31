use crate::languages::manifests::syntax::{SyntaxOperation, SyntaxRule};
use crate::languages::LanguageProfile;
use crate::linker::resolution::input::ResolutionInput;
use crate::linker::semantic_context::{Context, LanguageMemberLookup, Member};
use crate::linker::value_flow::{self, Symbol, SymbolRole, TypeTarget};
use crate::models::compact_graph::CompactGraph;
use crate::models::interner::{LinkerInterner, SymbolId};
use crate::models::{Facts, Node, Reference};
use crate::semantic::typed_facts::FlowState;
use crate::semantic::types::framework_facts::ObjectOwnershipFact;
use hashbrown::{HashMap, HashSet};

pub(in crate::linker) fn builtin_property_chain(
    expression: &str,
    profile: &dyn LanguageProfile,
    path: &str,
    semantic_context: &Context<'_>,
) -> bool {
    if !matches!(profile.id(), "typescript" | "javascript") {
        return false;
    }
    let (head, tail) = expression.split_once('.').unwrap_or(("", ""));
    if !profile.builtin(head) {
        return false;
    }

    let mut current = std::borrow::Cow::Borrowed(head);
    let mut valid = false;
    let mut parts = tail.split('.').peekable();
    while let Some(part) = parts.next() {
        let normalized = super::semantic_context::typed_dom_receiver(&current).unwrap_or(&current);
        if let Some(next_type) = semantic_context.property_type_for_path(path, normalized, part) {
            current = std::borrow::Cow::Owned(next_type);
            if parts.peek().is_none() {
                valid = true;
            }
        } else if parts.peek().is_none()
            && semantic_context.lookup_builtin_member(path, profile.id(), &current, part)
        {
            valid = true;
            break;
        } else {
            valid = false;
            break;
        }
    }
    valid
}

pub(in crate::linker) fn admits_static_receiver_candidate(
    candidate: &Node,
    expression: &str,
) -> bool {
    if !crate::linker::profile::traits::receiver_language_requires_static(candidate)
        || candidate.kind != crate::models::tags::NodeKind::Method
        || *candidate.detail_entry(crate::models::details::NodeDetailKey::IS_STATIC) == true
    {
        return true;
    }
    let Some((class_qual, _)) = candidate.qualname.rsplit_once('.') else {
        return true;
    };
    let class_name = class_qual.rsplit('.').next().unwrap_or(class_qual);
    let receiver_name = expression
        .rsplit_once('.')
        .map(|(receiver, _)| receiver.rsplit('.').next().unwrap_or(receiver));
    receiver_name != Some(class_name)
}

pub(in crate::linker) fn object_ownership<'flow>(
    node: &Node,
    flows: Option<&HashMap<SymbolId, &'flow FlowState>>,
    interner: &LinkerInterner<'_>,
    syntax_rules: &[SyntaxRule],
) -> Option<&'flow ObjectOwnershipFact> {
    let id = interner.lookup_symbol(&node.id)?;
    let FlowState::Valid { facts, .. } = flows?.get(&id)? else {
        return None;
    };
    let fact = facts.object_ownership.as_ref()?;
    syntax_rules
        .iter()
        .any(|rule| {
            rule.pack == fact.origin.pack
                && rule.id.as_str() == fact.origin.rule
                && matches!(rule.operation, SyntaxOperation::ObjectFactory { .. })
        })
        .then_some(fact)
}

pub(in crate::linker) fn lexical_this_calls<'facts, 'references>(
    facts: &'facts Facts,
    references: &'references [Reference],
    object_ownership: impl Fn(&Node) -> Option<&'facts ObjectOwnershipFact>,
) -> HashSet<(&'references str, usize, usize, &'references str)> {
    if !facts.nodes.iter().any(|node| {
        (node.kind == crate::models::tags::NodeKind::Function
            && *node.detail_entry(crate::models::details::NodeDetailKey::RECEIVER_NAME) == "this"
            && node.receiver_type_text().is_some())
            || object_ownership(node).is_some()
    }) {
        return HashSet::new();
    }

    references
        .iter()
        .filter(|reference| reference.kind == "calls" && reference.expression.starts_with("this."))
        .map(|reference| {
            (
                reference.source.as_str(),
                reference.line,
                reference.column,
                reference.expression.as_str(),
            )
        })
        .collect()
}

pub(in crate::linker) fn property_reference<'a>(
    input: &ResolutionInput<'a>,
    reference: &Reference,
    ordinary_member_receivers: &HashSet<&str>,
    active_profile: Option<&dyn LanguageProfile>,
) -> Option<(Member<'a>, bool)> {
    if reference.kind != "references" || reference.receiver_hint.is_some() {
        return None;
    }
    let (owner_id, (receiver, member)) = input
        .interner
        .lookup_symbol(reference.source.as_str())
        .zip(reference.expression.split_once('.'))?;
    let owner = *input.by_id.get(&owner_id)?;
    let prior_grammar = ordinary_member_receivers.contains(receiver)
        || active_profile.is_some_and(|profile| profile.builtin(&reference.expression));
    let candidate = !matches!(receiver, "this" | "self" | "cls")
        && !member.contains('.')
        && matches!(owner.language.as_str(), "typescript" | "javascript" | "vue")
        && owner.kind != crate::models::tags::NodeKind::TemplateScope
        && !prior_grammar
        && input
            .interner
            .lookup_symbol(receiver)
            .is_some_and(|receiver_id| {
                crate::linker::indexing::has_indexed_symbol_id(
                    input.node_bindings,
                    owner_id,
                    receiver_id,
                )
            });
    if !candidate {
        return None;
    }

    let at = reference.position();
    let target = input.value_flow.lookup(owner, receiver, at, None);
    let object_factory = input
        .semantic_context
        .factory_member_receiver(owner, receiver, at);
    let property_read = matches!(owner.language.as_str(), "typescript" | "javascript");
    if !object_factory && !property_read {
        return Some((Member::Unknown, false));
    }
    let result = target.map_or(Member::Unknown, |target| {
        if object_factory {
            input
                .semantic_context
                .lookup_member_mode(target, member, owner, false)
        } else {
            input
                .semantic_context
                .lookup_property(target, member, owner)
        }
    });
    if !object_factory && matches!(result, Member::Unknown) {
        return Some((Member::Unknown, false));
    }
    Some((result, true))
}

#[cfg(feature = "lang-typescript")]
pub(in crate::linker) fn lexical_this_member<'a>(
    input: &ResolutionInput<'a>,
    path: &str,
    reference: &Reference,
    expression: &str,
    lexical_this_calls: &HashSet<(&str, usize, usize, &str)>,
    lookup_key: &mut String,
    graph: &mut CompactGraph,
) -> bool {
    if !matches!(reference.kind.as_str(), "calls" | "references" | "mutates") {
        return false;
    }
    let Some(("this", member_name)) = expression.split_once('.') else {
        return false;
    };
    if member_name.is_empty() || member_name.contains('.') {
        return false;
    }
    if object_literal_this_member(input, path, reference, member_name, graph) {
        return true;
    }
    let Some(owner) = input
        .interner
        .lookup_node(input.by_id, reference.source.as_str())
        .filter(|owner| {
            (owner.kind == crate::models::tags::NodeKind::Function
                && matches!(owner.language.as_str(), "typescript" | "javascript")
                || owner.kind == crate::models::tags::NodeKind::Method
                    && owner.language == crate::models::tags::LanguageId::Javascript
                    && *owner.detail_entry(crate::models::details::NodeDetailKey::PROTOTYPE_VALID)
                        == true)
                && *owner.detail_entry(crate::models::details::NodeDetailKey::RECEIVER_NAME)
                    == "this"
        })
    else {
        return false;
    };
    let Some(receiver_type) = owner.receiver_type_text() else {
        return false;
    };

    let Some(class) = resolve_lexical_this_class(input, path, owner, receiver_type, reference)
    else {
        return false;
    };

    let associated = *owner.detail_entry(crate::models::details::NodeDetailKey::IS_STATIC) == true;
    let member_lookup = LanguageMemberLookup::new(input.semantic_context);
    let methods = member_lookup
        .lookup_member("typescript", class, member_name, associated, class)
        .into_nodes();
    let method = match methods.as_slice() {
        [method]
            if crate::linker::typescript::semantic_context::prototype_visible_at(
                method,
                path,
                reference.line,
                reference.column,
            ) =>
        {
            Some(*method)
        }
        _ => None,
    };
    let mut fields = input
        .by_qual
        .get(crate::linker::model::types::qualified(
            lookup_key,
            &class.qualname,
            member_name,
        ))
        .into_iter()
        .flatten()
        .copied()
        .filter(|field| {
            field.path == *path
                && field.kind == crate::models::tags::NodeKind::Field
                && (*field.detail_entry(crate::models::details::NodeDetailKey::IS_STATIC) == true)
                    == associated
        });
    let field = fields.next();
    let ambiguous =
        methods.len() > 1 || fields.next().is_some() || (field.is_some() && method.is_some());
    if ambiguous {
        graph.reference_coverage_reason(
            path,
            reference,
            "unresolved",
            acdd_core::contracts::facts::UnresolvedReason::AnalysisGap,
            "this".into(),
        );
        return true;
    }
    let target = if reference.kind == "calls" {
        method
    } else {
        field
    };
    if let Some(target) = target {
        graph.reference_edge(
            path,
            reference,
            target.id.clone(),
            crate::models::tags::EdgeKind::parse(&reference.kind),
            crate::models::tags::EdgeConfidence::Exact,
        );
        graph.reference_coverage(
            path,
            reference,
            "resolved",
            format!("lexically captured this member {}", target.qualname).into(),
        );
        return true;
    }
    if let ("references", Some(method)) = (reference.kind.as_str(), method) {
        if !lexical_this_calls.contains(&(
            reference.source.as_str(),
            reference.line,
            reference.column,
            reference.expression.as_str(),
        )) {
            graph.reference_edge(
                path,
                reference,
                method.id.clone(),
                crate::models::tags::EdgeKind::References,
                crate::models::tags::EdgeConfidence::Exact,
            );
        }
        graph.reference_coverage(
            path,
            reference,
            "resolved",
            format!("lexically captured this method {}", method.qualname).into(),
        );
        return true;
    }
    graph.reference_coverage_reason(
        path,
        reference,
        "unresolved",
        acdd_core::contracts::facts::UnresolvedReason::NoLexicalCandidate,
        "this".into(),
    );
    true
}

#[cfg(feature = "lang-typescript")]
fn resolve_lexical_this_class<'a>(
    input: &ResolutionInput<'a>,
    path: &str,
    owner: &'a Node,
    receiver_type: &str,
    reference: &Reference,
) -> Option<&'a Node> {
    let mut scope = owner
        .qualname
        .rsplit_once('.')
        .map_or("", |(parent, _)| parent);
    while !scope.is_empty() {
        if let Some(candidates) = input.by_qual.get(scope) {
            let mut local = candidates.iter().copied().filter(|candidate| {
                candidate.path == *path
                    && candidate.kind == crate::models::tags::NodeKind::Class
                    && candidate.name == receiver_type
            });
            if let Some(candidate) = local.next().filter(|_| local.next().is_none()) {
                return Some(candidate);
            }
        }
        scope = scope.rsplit_once('.').map_or("", |(parent, _)| parent);
    }
    if owner.language != crate::models::tags::LanguageId::Javascript
        || (*owner.detail_entry(crate::models::details::NodeDetailKey::PROTOTYPE_VALID) != true
            && *owner.detail_entry(crate::models::details::NodeDetailKey::PROTOTYPE_LEXICAL_THIS)
                != true)
    {
        return None;
    }
    let Symbol::Type(TypeTarget::Local(candidate)) = value_flow::SemanticResolver::resolve_symbol(
        input.semantic_context,
        owner,
        receiver_type,
        reference.position(),
        SymbolRole::Constructor,
    ) else {
        return None;
    };
    let valid_kind = candidate.kind == crate::models::tags::NodeKind::Class
        || (candidate.kind == crate::models::tags::NodeKind::Function
            && *candidate
                .detail_entry(crate::models::details::NodeDetailKey::PROTOTYPE_CONSTRUCTOR)
                == true);
    (candidate.path == *path && candidate.name == receiver_type && valid_kind).then_some(candidate)
}

/// Whether a write recorded on `scope` can replace `object.member`; a computed key can be any.
#[cfg(any(feature = "lang-typescript", feature = "lang-html"))]
pub(in crate::linker) fn member_rewritten(scope: &Node, object: &str, member: &str) -> bool {
    scope.rebinding_names().any(|name| {
        name.split_once('.')
            .is_some_and(|(head, key)| head == object && (key == member || key == "[]"))
    })
}

/// `this.<name>` in a named object literal's member, or in an arrow nested in one, binds what
/// `<object>.<name>` binds; spread, duplicate and rewritten members stay unresolved.
#[cfg(feature = "lang-typescript")]
fn object_literal_this_member(
    input: &ResolutionInput<'_>,
    path: &str,
    reference: &Reference,
    member_name: &str,
    graph: &mut CompactGraph,
) -> bool {
    let parent_of = |node: &Node| {
        let (parent, _) = node.qualname.rsplit_once('.')?;
        let nodes = input.by_qual.get(parent).into_iter().flatten().copied();
        let mut nodes = nodes.filter(|node| node.path == *path);
        nodes.next().filter(|_| nodes.next().is_none())
    };
    let Some(mut owner) = input
        .interner
        .lookup_node(input.by_id, reference.source.as_str())
    else {
        return false;
    };
    // Arrows inherit `this`; a nested `function` rebinds it.
    let object = loop {
        let Some(parent) = parent_of(owner) else {
            return false;
        };
        let arrow = owner
            .detail_entry(crate::models::details::NodeDetailKey::SIGNATURE)
            .as_str()
            .is_some_and(|signature| signature.ends_with("=>"));
        if arrow {
            owner = parent;
        } else if parent.kind == crate::models::tags::NodeKind::Object {
            break parent;
        } else {
            return false;
        }
    };
    // The literal as declared; later writes count only when they can replace this member.
    let declared = crate::semantic::types::primitives::SourcePosition {
        line: object.end_line,
        column: usize::MAX,
    };
    let Some(target) = parent_of(object)
        .filter(|scope| !member_rewritten(scope, &object.name, member_name))
        .and_then(|scope| input.value_flow.lookup(scope, &object.name, declared, None))
    else {
        return false;
    };
    let Member::Local(member) =
        input
            .semantic_context
            .lookup_member_mode(target, member_name, owner, false)
    else {
        return false;
    };
    graph.reference_edge(
        path,
        reference,
        member.id.clone(),
        crate::models::tags::EdgeKind::parse(&reference.kind),
        crate::models::tags::EdgeConfidence::Exact,
    );
    graph.reference_coverage(
        path,
        reference,
        "resolved",
        format!("object literal member {}", member.qualname).into(),
    );
    true
}
