use crate::ast::syntax::{text, Syntax};
use crate::languages::manifests;
use std::collections::BTreeMap;

fn matches_callback_callee(
    mut callee: Syntax<'_>,
    source: &str,
    configured: &[String],
) -> bool {
    if configured.is_empty() {
        return false;
    }
    if callee.kind() == "identifier" {
        let name = text(callee, source).trim();
        return configured.iter().any(|candidate| candidate == name);
    }
    let mut segments = [""; 8];
    let mut count = 0usize;
    while callee.kind() == "member_expression" {
        if count == segments.len() {
            return false;
        }
        let Some(property) = callee
            .child_by_field_name("property")
            .filter(|node| node.kind() == "property_identifier")
        else {
            return false;
        };
        segments[count] = text(property, source).trim();
        count += 1;
        let Some(object) = callee.child_by_field_name("object") else {
            return false;
        };
        callee = object;
    }
    if callee.kind() != "identifier" || count == 0 || count == segments.len() {
        return false;
    }
    segments[count] = text(callee, source).trim();
    count += 1;
    configured.iter().any(|candidate| {
        let mut parts = candidate.split('.');
        for segment in segments[..count].iter().rev() {
            if parts.next() != Some(*segment) {
                return false;
            }
        }
        parts.next().is_none()
    })
}

fn unwrap_parameter_pattern<'tree>(mut parameter: Syntax<'tree>) -> Syntax<'tree> {
    for _ in 0..4 {
        if matches!(
            parameter.kind(),
            "required_parameter" | "optional_parameter" | "formal_parameter"
        ) {
            if let Some(inner) = parameter
                .child_by_field_name("pattern")
                .or_else(|| parameter.child_by_field_name("name"))
            {
                parameter = inner;
                continue;
            }
        } else if parameter.kind() == "assignment_pattern" {
            if let Some(left) = parameter.child_by_field_name("left") {
                parameter = left;
                continue;
            }
        }
        break;
    }
    parameter
}

pub(in super::super) fn collect_configured_callback_parameters(
    callback: Syntax<'_>,
    source: &str,
    receiver: &manifests::syntax::ReceiverTypeRule,
    param_types: &mut BTreeMap<String, String>,
) {
    let Some(call) = callback
        .parent()
        .filter(|p| p.kind() == "arguments")
        .and_then(|arguments| arguments.parent())
        .filter(|call| call.kind() == "call_expression")
    else {
        return;
    };
    let Some(callee) = call.child_by_field_name("function") else {
        return;
    };
    if !matches_callback_callee(callee, source, &receiver.callback_callees) {
        return;
    }
    let Some(raw_parameter) = callback
        .child_by_field_name("parameter")
        .or_else(|| callback.child_by_field_name("parameters")?.named_child(0))
    else {
        return;
    };
    let parameter = unwrap_parameter_pattern(raw_parameter);
    if parameter.kind() == "identifier" {
        let local = text(parameter, source).trim();
        if !local.is_empty() {
            param_types
                .entry(local.to_owned())
                .or_insert_with(|| receiver.name.clone());
        }
        return;
    }
    if parameter.kind() != "object_pattern"
        || receiver.properties.is_empty()
        || parameter.named_child_count() > 32
    {
        return;
    }
    let mut cursor = parameter.walk();
    for item in parameter.named_children(&mut cursor) {
        let pair = match item.kind() {
            "shorthand_property_identifier_pattern" => {
                let key = text(item, source).trim();
                Some((key, key))
            }
            "object_assignment_pattern" => item
                .child_by_field_name("left")
                .filter(|left| {
                    matches!(
                        left.kind(),
                        "shorthand_property_identifier_pattern" | "identifier"
                    )
                })
                .map(|left| {
                    let key = text(left, source).trim();
                    (key, key)
                }),
            "pair_pattern" => {
                let key = item
                    .child_by_field_name("key")
                    .filter(|key| matches!(key.kind(), "property_identifier" | "identifier"));
                let value = item
                    .child_by_field_name("value")
                    .map(unwrap_parameter_pattern)
                    .filter(|value| value.kind() == "identifier");
                key.zip(value)
                    .map(|(k, v)| (text(k, source).trim(), text(v, source).trim()))
            }
            _ => None,
        };
        if let Some((key, local)) = pair {
            if !local.is_empty() {
                if let Some(ty) = receiver.properties.get(key) {
                    param_types
                        .entry(local.to_owned())
                        .or_insert_with(|| ty.clone());
                }
            }
        }
    }
}
