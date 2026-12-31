//! TypeScript/JavaScript expression-to-`ValueExpr` lowering for value-flow facts.

use crate::ast::syntax::{text, Syntax};
use crate::semantic::types::{model::ValueExpr, primitives::ObjectMember};

/// Builds the same bounded call-result receiver identity for calls and property reads.
pub(in crate::languages::programming::typescript) fn computed_member_hint(
    node: Syntax<'_>,
    source: &str,
    offset: usize,
    property_read: bool,
) -> Option<crate::models::ReceiverHint> {
    let mut receiver = node;
    let mut members = [""; crate::languages::types::MAX_VALUE_FLOW_TYPE_DEPTH];
    let mut count = 0;
    for _ in 0..crate::languages::types::MAX_VALUE_FLOW_TYPE_DEPTH {
        if receiver.kind() == "parenthesized_expression" {
            receiver = receiver.named_child(0)?;
            continue;
        }
        if receiver.kind() != "member_expression" {
            break;
        }
        if property_read && receiver.child_by_field_name("optional_chain").is_some() {
            return None;
        }
        let member = receiver
            .child_by_field_name("property")
            .filter(|member| member.kind() == "property_identifier")?;
        members[count] = text(member, source);
        count += 1;
        receiver = receiver.child_by_field_name("object")?;
    }
    if count == 0
        || !matches!(
            receiver.kind(),
            "call_expression" | "new_expression" | "string"
        )
    {
        return None;
    }
    let mut member = String::with_capacity(
        members[..count]
            .iter()
            .map(|member| member.len())
            .sum::<usize>()
            + count
            - 1,
    );
    for part in members[..count].iter().rev() {
        if !member.is_empty() {
            member.push('.');
        }
        member.push_str(part);
    }
    match receiver.kind() {
        "call_expression" => {
            let value = call_value(receiver, source, offset);
            matches!(value, ValueExpr::Call { .. })
                .then_some(crate::models::ReceiverHint::TypedCallResult { value, member })
        }
        "new_expression" => receiver.child_by_field_name("constructor").map(|callee| {
            crate::models::ReceiverHint::ConstructorResult {
                callee: text(callee, source).to_owned(),
                member,
            }
        }),
        "string" => Some(crate::models::ReceiverHint::StringLiteral { member }),
        _ => None,
    }
}

fn object_member_entry<'a, 't>(
    item: Syntax<'t>,
    source: &'a str,
    definitions: Option<&hashbrown::HashMap<&str, Syntax<'t>>>,
) -> Option<(&'a str, Syntax<'t>)> {
    match item.kind() {
        "method_definition" => {
            let trimmed = text(item, source).trim_start();
            if trimmed.starts_with("get ") || trimmed.starts_with("set ") {
                return None;
            }
            let name = item
                .child_by_field_name("name")
                .filter(|name| matches!(name.kind(), "property_identifier" | "identifier"))?;
            Some((text(name, source), item))
        }
        "pair" => {
            let name = item
                .child_by_field_name("key")
                .filter(|name| matches!(name.kind(), "property_identifier" | "identifier"))?;
            let declaration = item.child_by_field_name("value")?;
            let target = if matches!(declaration.kind(), "arrow_function" | "function_expression") {
                declaration
            } else {
                item
            };
            Some((text(name, source), target))
        }
        "shorthand_property_identifier" => {
            let name = text(item, source);
            let declaration = definitions?.get(name)?;
            Some((name, *declaration))
        }
        _ => None,
    }
}

pub(in crate::languages::programming::typescript) fn object_value(
    node: Syntax<'_>,
    source: &str,
    definitions: Option<&hashbrown::HashMap<&str, Syntax<'_>>>,
) -> ValueExpr {
    if node.named_child_count() > 128 {
        return ValueExpr::Unknown;
    }
    let mut members = Vec::new();
    let mut names = hashbrown::HashSet::new();
    for item in node.named_children(&mut node.walk()) {
        let Some((name, declaration)) = object_member_entry(item, source, definitions) else {
            return ValueExpr::Unknown;
        };
        if !names.insert(name) {
            return ValueExpr::Unknown;
        }
        members.push(ObjectMember {
            name: name.to_owned(),
            position: crate::languages::types::source_start(declaration),
            target: Default::default(),
        });
    }
    if members.is_empty() {
        ValueExpr::Unknown
    } else {
        ValueExpr::Object {
            members,
            builtin_guard: false,
        }
    }
}

/// Parentheses are transparent; a conditional joins its two arms.
fn grouped_value(node: Syntax<'_>, source: &str, depth: usize) -> ValueExpr {
    if depth >= crate::languages::types::MAX_VALUE_FLOW_TYPE_DEPTH {
        return ValueExpr::Unknown;
    }
    let inner = |node: Option<Syntax<'_>>| {
        node.map_or(ValueExpr::Unknown, |node| match node.kind() {
            "ternary_expression" | "parenthesized_expression" => {
                grouped_value(node, source, depth + 1)
            }
            _ => value(node, source),
        })
    };
    if node.kind() == "parenthesized_expression" {
        return inner(node.named_child(0));
    }
    ValueExpr::BranchJoin {
        alternatives: ["consequence", "alternative"]
            .into_iter()
            .map(|branch| inner(node.child_by_field_name(branch)))
            .collect(),
    }
}

pub(super) fn value(node: Syntax<'_>, source: &str) -> ValueExpr {
    match node.kind() {
        "await_expression" => node
            .named_child(0)
            .map(|expression| {
                if expression
                    .child_by_field_name("function")
                    .is_some_and(|callee| {
                        callee.kind() == "identifier" && text(callee, source) == "fetch"
                    })
                {
                    ValueExpr::Call {
                        callee: "await fetch".to_owned(),
                        site: None,
                    }
                } else {
                    ValueExpr::Await {
                        value: Box::new(value(expression, source)),
                    }
                }
            })
            .unwrap_or(ValueExpr::Unknown),
        "identifier" => ValueExpr::Alias {
            name: text(node, source).to_owned(),
        },
        "array" => ValueExpr::Construct {
            callee: "[]".to_owned(),
        },
        "new_expression" => node
            .child_by_field_name("constructor")
            .map(|callee| ValueExpr::Construct {
                callee: text(callee, source).to_owned(),
            })
            .unwrap_or(ValueExpr::Unknown),
        "call_expression" => {
            let Some(callee) = node.child_by_field_name("function") else {
                return ValueExpr::Unknown;
            };
            if text(callee, source) == "Object.freeze" {
                let Some(arguments) = node.child_by_field_name("arguments") else {
                    return ValueExpr::Unknown;
                };
                let mut cursor = arguments.walk();
                let mut values = arguments.named_children(&mut cursor);
                return match (values.next(), values.next()) {
                    (Some(object), None) if object.kind() == "object" => {
                        match value(object, source) {
                            ValueExpr::Object { members, .. } => ValueExpr::Object {
                                members,
                                builtin_guard: true,
                            },
                            _ => ValueExpr::Unknown,
                        }
                    }
                    _ => ValueExpr::Unknown,
                };
            }
            call_value(node, source, 0)
        }
        "member_expression" => member_value(node, source, 0),
        "object" => object_value(node, source, None),
        "ternary_expression" | "parenthesized_expression" => grouped_value(node, source, 0),
        _ => ValueExpr::Unknown,
    }
}

fn member_value(node: Syntax<'_>, source: &str, depth: usize) -> ValueExpr {
    if depth >= crate::languages::types::MAX_VALUE_FLOW_TYPE_DEPTH {
        return ValueExpr::Unknown;
    }
    let (Some(receiver), Some(member)) = (
        node.child_by_field_name("object"),
        node.child_by_field_name("property")
            .filter(|member| member.kind() == "property_identifier"),
    ) else {
        return ValueExpr::Unknown;
    };
    let member = text(member, source);
    if receiver.kind() == "identifier" {
        return ValueExpr::Field {
            receiver: text(receiver, source).to_owned(),
            member: member.to_owned(),
        };
    }
    if node.child_by_field_name("optional_chain").is_some() {
        return ValueExpr::Unknown;
    }
    let value = match receiver.kind() {
        "call_expression" => call_value_at(receiver, source, 0, depth + 1),
        "member_expression" => member_value(receiver, source, depth + 1),
        _ => return ValueExpr::Unknown,
    };
    if matches!(value, ValueExpr::Unknown) {
        ValueExpr::Unknown
    } else {
        ValueExpr::Project {
            value: Box::new(value),
            member: member.to_owned(),
        }
    }
}

/// Canonical bounded call evidence shared by assigned values and direct receivers.
pub(in crate::languages::programming::typescript) fn call_value(
    node: Syntax<'_>,
    source: &str,
    offset: usize,
) -> ValueExpr {
    call_value_at(node, source, offset, 0)
}

fn chained_call_receiver<'a>(
    function: Syntax<'_>,
    source: &'a str,
    offset: usize,
    depth: usize,
) -> Option<(&'a str, Box<ValueExpr>)> {
    if function.kind() != "member_expression" {
        return None;
    }
    let object = function
        .child_by_field_name("object")
        .filter(|object| object.kind() == "call_expression")?;
    let nested = call_value_at(object, source, offset, depth + 1);
    if !matches!(nested, ValueExpr::Call { .. }) {
        return None;
    }
    let member = function
        .child_by_field_name("property")
        .filter(|member| member.kind() == "property_identifier")?;
    Some((text(member, source), Box::new(nested)))
}

fn static_string_literal<'a>(argument: Syntax<'_>, source: &'a str) -> Option<&'a str> {
    let raw = text(argument, source);
    let quote = raw.as_bytes().first().copied()?;
    let inner =
        (raw.len() >= 2 && matches!(quote, b'\'' | b'"') && raw.as_bytes().last() == Some(&quote))
            .then(|| &raw[1..raw.len() - 1])?;
    (inner.len() <= 256 && !inner.contains('\\') && !inner.chars().any(char::is_control))
        .then_some(inner)
}

/// A plain name, constructor or direct call, which can bind a callee's type variable.
fn argument_identity(argument: Syntax<'_>, source: &str) -> Option<ValueExpr> {
    let named = |field: &str| {
        argument
            .child_by_field_name(field)
            .filter(|name| name.kind() == "identifier")
            .map(|name| text(name, source).to_owned())
    };
    match argument.kind() {
        "identifier" => Some(ValueExpr::Alias {
            name: text(argument, source).to_owned(),
        }),
        "new_expression" => named("constructor").map(|callee| ValueExpr::Construct { callee }),
        "call_expression" => named("function").map(|callee| ValueExpr::Call { callee, site: None }),
        _ => None,
    }
}

fn collect_static_call_arguments(
    values: Syntax<'_>,
    source: &str,
    has_receiver: bool,
) -> Option<(Vec<crate::semantic::types::model::StaticArgument>, bool)> {
    use crate::semantic::types::model::StaticArgument;
    let mut arguments = Vec::new();
    let mut useful = has_receiver;
    let mut slots = 0;
    let mut bytes = 0;
    for argument in values.named_children(&mut values.walk()) {
        if argument.kind() == "comment" {
            continue;
        }
        if slots == 4 || argument.kind() == "spread_element" {
            return None;
        }
        let evidence = if argument.kind() == "string" {
            let literal = static_string_literal(argument, source)?;
            bytes += literal.len();
            Some(StaticArgument::String {
                value: literal.to_owned(),
            })
        } else {
            argument_identity(argument, source).map(|value| StaticArgument::Value {
                value: Box::new(value),
            })
        };
        if let Some(evidence) = evidence {
            useful = true;
            arguments.resize(slots, StaticArgument::Unknown);
            arguments.push(evidence);
        } else if useful {
            arguments.push(StaticArgument::Unknown);
        }
        slots += 1;
    }
    (bytes <= 1024).then_some((arguments, useful))
}

fn call_value_at(node: Syntax<'_>, source: &str, offset: usize, depth: usize) -> ValueExpr {
    use crate::semantic::types::model::CallSiteEvidence;
    if depth >= crate::languages::types::MAX_VALUE_FLOW_TYPE_DEPTH
        || node.kind() != "call_expression"
    {
        return ValueExpr::Unknown;
    }
    let Some(function) = node.child_by_field_name("function") else {
        return ValueExpr::Unknown;
    };
    if function.child_by_field_name("optional_chain").is_some()
        || node.child_by_field_name("optional_chain").is_some()
    {
        return ValueExpr::Call {
            callee: text(function, source).to_owned(),
            site: None,
        };
    }
    let (callee, receiver) = match chained_call_receiver(function, source, offset, depth) {
        Some((member, nested)) => (member, Some(nested)),
        None => (text(function, source), None),
    };
    let collected = match node.child_by_field_name("arguments") {
        Some(values) => collect_static_call_arguments(values, source, receiver.is_some()),
        None => Some((Vec::new(), receiver.is_some())),
    };
    let site = collected.and_then(|(arguments, useful)| {
        useful.then(|| {
            let mut at = crate::languages::types::source_start(node);
            at.line += offset;
            CallSiteEvidence {
                position: at,
                receiver,
                arguments,
            }
        })
    });
    let callee = if site.is_some() {
        callee
    } else {
        text(function, source)
    };
    ValueExpr::Call {
        callee: callee.to_owned(),
        site,
    }
}

pub(super) fn is_simple_assignment(node: Syntax<'_>, source: &str) -> bool {
    if node.kind() != "assignment_expression" {
        return false;
    }
    if let Some(operator) = node.child_by_field_name("operator") {
        return text(operator, source).trim() == "=";
    }
    let mut cursor = node.walk();
    for child in node.children(&mut cursor) {
        if !child.is_named() {
            let t = text(child, source).trim();
            if t == "=" {
                return true;
            } else if t.ends_with('=') {
                return false;
            }
        }
    }
    true
}
