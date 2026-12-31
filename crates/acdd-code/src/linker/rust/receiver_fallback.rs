use crate::models::{compact_graph::CompactGraph, Node, ReceiverHint, Reference};

pub(in crate::linker) fn dynamic_receiver_member<'a>(
    input: &crate::linker::resolution::input::ResolutionInput<'a>,
    path: &str,
    reference: &Reference,
    owner: Option<&'a Node>,
    graph: &mut CompactGraph,
) -> bool {
    use crate::linker::{semantic_context::Member, value_flow::TypeTarget};

    let Some(owner) = owner.filter(|owner| owner.language == crate::models::tags::LanguageId::Rust)
    else {
        return false;
    };
    if reference.kind != "calls" {
        return false;
    }
    let (receiver, member) = if let Some((member, receiver)) =
        reference.receiver_hint.as_ref().and_then(|hint| {
            let (ReceiverHint::CallResult { member, .. }
            | ReceiverHint::TypedCallResult { member, .. }) = hint
            else {
                return None;
            };
            input
                .value_flow
                .computed_receiver(reference)
                .filter(|receiver| !matches!(receiver, TypeTarget::Unknown))
                .map(|receiver| (member, receiver))
        }) {
        (std::borrow::Cow::Borrowed(receiver), member.as_str())
    } else {
        let Some((receiver, member)) = reference.expression.rsplit_once('.') else {
            return false;
        };
        let Some(value) = fallback_receiver_value(receiver, reference.position()) else {
            return false;
        };
        (
            std::borrow::Cow::Owned(input.value_flow.resolve_value(
                owner,
                &value,
                reference.position(),
                input.semantic_context,
            )),
            member,
        )
    };
    if matches!(
        receiver.as_ref(),
        TypeTarget::Unknown | TypeTarget::Ambiguous | TypeTarget::Candidates { .. }
    ) {
        return false;
    }
    let result = input
        .semantic_context
        .lookup_member(receiver.as_ref(), member, owner);
    if matches!(result, Member::Unknown) {
        return false;
    }
    if let Member::Local(node) = result {
        if matches!(
            node.kind.as_str(),
            "method" | "function" | "function_item" | "function_signature_item"
        ) && !input
            .semantic_context
            .member_state("rust")
            .is_some_and(|state| state.is_inherent_member(node))
        {
            return false;
        }
    }
    crate::linker::resolution::context::emit_inferred(
        graph,
        path,
        reference,
        result,
        Some("Rust standard library"),
    );
    true
}

fn strip_unary_ops<'a>(mut segment: &'a str, unary_ops: &mut [u8; 4]) -> (&'a str, usize) {
    let mut len = 0;
    loop {
        let trimmed = segment.trim();
        if let Some(inner) = trimmed
            .strip_prefix('(')
            .and_then(|s| s.strip_suffix(')'))
            .filter(|inner| !inner.contains('(') && !inner.contains(')'))
        {
            segment = inner.trim();
            continue;
        }
        let op = [("*", b'*'), ("&mut ", b'm'), ("&", b'&')]
            .into_iter()
            .find_map(|(prefix, code)| trimmed.strip_prefix(prefix).map(|rest| (rest, code)));
        if let Some((inner, code)) = op.filter(|_| len < 4) {
            unary_ops[len] = code;
            len += 1;
            segment = inner.trim_start();
            continue;
        }
        return (trimmed, len);
    }
}

fn fallback_receiver_value(
    expression: &str,
    at: crate::semantic::types::primitives::SourcePosition,
) -> Option<crate::semantic::types::model::ValueExpr> {
    if expression.len() > 512
        || (!expression.contains('.') && !expression.contains("::") && expression.ends_with("()"))
    {
        return None;
    }
    let mut value = None;
    for (index, raw_segment) in expression.split('.').enumerate() {
        if index > 6 {
            return None;
        }
        value = Some(parse_fallback_segment(index, raw_segment, value, at)?);
    }
    value
}

fn parse_fallback_segment(
    index: usize,
    raw_segment: &str,
    value: Option<crate::semantic::types::model::ValueExpr>,
    at: crate::semantic::types::primitives::SourcePosition,
) -> Option<crate::semantic::types::model::ValueExpr> {
    use crate::semantic::types::{
        model::{CallSiteEvidence, ValueExpr},
        primitives::TypeExpr,
    };
    let mut unary_ops = [0u8; 4];
    let (segment, unary_len) = if index == 0 {
        strip_unary_ops(raw_segment, &mut unary_ops)
    } else {
        (raw_segment, 0)
    };
    let (segment, try_result) = segment
        .strip_suffix('?')
        .map_or((segment, false), |s| (s, true));
    let (name, called) = segment
        .strip_suffix("()")
        .map_or((segment, false), |s| (s, true));
    let is_str_literal = index == 0 && segment.starts_with('"') && segment.ends_with('"');
    if !is_str_literal
        && (name.is_empty()
            || !name
                .chars()
                .all(|c| c.is_alphanumeric() || c == '_' || (index == 0 && c == ':')))
    {
        return None;
    }
    let mut next = match value {
        None if is_str_literal => ValueExpr::Annotated {
            type_expr: TypeExpr::Named {
                name: "str".to_owned(),
            },
        },
        None if called => ValueExpr::Call {
            callee: name.to_owned(),
            site: None,
        },
        None => ValueExpr::Alias {
            name: name.to_owned(),
        },
        Some(inner) if called && super::value_flow::is_adapter(name) => ValueExpr::Project {
            value: Box::new(inner),
            member: name.to_owned(),
        },
        Some(inner) if called => ValueExpr::Call {
            callee: name.to_owned(),
            site: Some(CallSiteEvidence {
                position: at,
                receiver: Some(Box::new(inner)),
                arguments: Vec::new(),
            }),
        },
        Some(inner) => ValueExpr::RustField {
            value: Box::new(inner),
            member: name.to_string(),
        },
    };
    for &op in unary_ops[..unary_len].iter().rev() {
        next = ValueExpr::RustProject {
            value: Box::new(next),
            operation: if op == b'*' {
                crate::semantic::types::model::RustProjection::Dereference
            } else {
                crate::semantic::types::model::RustProjection::Reference {
                    mutable: op == b'm',
                }
            },
        };
    }
    Some(if try_result {
        ValueExpr::Project {
            value: Box::new(next),
            member: "?".to_owned(),
        }
    } else {
        next
    })
}
