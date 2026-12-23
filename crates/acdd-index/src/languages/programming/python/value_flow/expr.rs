//! Python value-expression lowering (literals, calls, attributes, subscripts, and `super()`).

use crate::ast::syntax::{field, text};
use crate::semantic::types::model::{CallSiteEvidence, StaticArgument, ValueExpr};
use tree_sitter::Node;

pub(super) fn static_name(node: Node<'_>) -> bool {
    node.kind() == "identifier"
        || (node.kind() == "attribute"
            && node.child_by_field_name("object").is_some_and(static_name)
            && node
                .child_by_field_name("attribute")
                .is_some_and(|member| member.kind() == "identifier"))
}

pub(super) fn literal_value(node: Node<'_>, source: &str) -> Option<ValueExpr> {
    if node.kind() == "string" {
        let bytes = node
            .named_child(0)
            .filter(|start| start.kind() == "string_start")
            .and_then(|start| text(start, source).split(['\'', '"']).next())
            .is_some_and(|prefix| prefix.bytes().any(|b| matches!(b, b'b' | b'B')));
        return Some(ValueExpr::Construct {
            callee: if bytes { "b\"\"" } else { "\"\"" }.to_owned(),
        });
    }
    let kind = if node.kind() == "dictionary" {
        "dict"
    } else {
        node.kind()
    };
    crate::semantic::python_literal_constructor(kind).map(|callee| ValueExpr::Construct {
        callee: callee.to_owned(),
    })
}

fn valid_super_arguments(arguments: Node<'_>, source: &str) -> bool {
    let mut cursor = arguments.walk();
    let mut args = arguments.named_children(&mut cursor);
    let Some(first) = args.next() else {
        return true;
    };
    let Some(second) = args.next() else {
        return false;
    };
    args.next().is_none()
        && static_name(first)
        && second.kind() == "identifier"
        && matches!(text(second, source), "self" | "cls")
}

fn attribute_chain<'tree>(mut node: Node<'tree>, source: &str) -> Option<(Node<'tree>, String)> {
    let mut members = Vec::new();
    while node.kind() == "attribute" {
        if members.len() >= crate::languages::types::MAX_VALUE_FLOW_TYPE_DEPTH {
            return None;
        }
        let member = node
            .child_by_field_name("attribute")
            .filter(|member| member.kind() == "identifier")?;
        members.push(text(member, source));
        node = node.child_by_field_name("object")?;
    }
    (!members.is_empty()).then(|| {
        members.reverse();
        (node, members.join("."))
    })
}

pub(super) fn receiver_call(
    receiver: ValueExpr,
    callee: impl Into<String>,
    node: Node<'_>,
) -> ValueExpr {
    if matches!(receiver, ValueExpr::Unknown) {
        return ValueExpr::Unknown;
    }
    ValueExpr::Call {
        callee: callee.into(),
        site: Some(CallSiteEvidence {
            position: crate::languages::types::source_start(node),
            receiver: Some(Box::new(receiver)),
            arguments: Vec::new(),
        }),
    }
}

/// Positional argument identities of a plain call; keywords and splats hide the positions.
fn identity_call_site(call: Node<'_>, source: &str) -> Option<CallSiteEvidence> {
    let values = call.child_by_field_name("arguments")?;
    let mut arguments = Vec::new();
    let mut useful = false;
    for argument in values.named_children(&mut values.walk()) {
        let value = match argument.kind() {
            "comment" => continue,
            "keyword_argument" | "list_splat" | "dictionary_splat" => return None,
            "identifier" => Some(ValueExpr::Alias {
                name: text(argument, source).to_owned(),
            }),
            "call" => argument
                .child_by_field_name("function")
                .filter(|function| function.kind() == "identifier")
                .map(|function| ValueExpr::Call {
                    callee: text(function, source).to_owned(),
                    site: None,
                }),
            _ => None,
        };
        if arguments.len() == 4 {
            return None;
        }
        useful |= value.is_some();
        arguments.push(
            value.map_or(StaticArgument::Unknown, |value| StaticArgument::Value {
                value: Box::new(value),
            }),
        );
    }
    useful.then(|| CallSiteEvidence {
        position: crate::languages::types::source_start(call),
        receiver: None,
        arguments,
    })
}

pub(in crate::languages::programming::python) fn call_value_depth(
    node: Node<'_>,
    source: &str,
    depth: usize,
) -> ValueExpr {
    if depth >= crate::languages::types::MAX_VALUE_FLOW_TYPE_DEPTH {
        return ValueExpr::Unknown;
    }
    let Some(callee) = node.child_by_field_name("function") else {
        return ValueExpr::Unknown;
    };
    if static_name(callee) {
        let name = text(callee, source);
        if name == "super"
            && !node
                .child_by_field_name("arguments")
                .is_some_and(|args| valid_super_arguments(args, source))
        {
            return ValueExpr::Unknown;
        }
        return ValueExpr::Call {
            callee: name.to_owned(),
            site: (name != "super")
                .then(|| identity_call_site(node, source))
                .flatten(),
        };
    }
    if callee.kind() == "call" {
        return receiver_call(
            call_value_depth(callee, source, depth + 1),
            "__call__",
            node,
        );
    }
    if callee.kind() != "attribute" {
        return ValueExpr::Unknown;
    }
    let Some((base, member_chain)) = attribute_chain(callee, source) else {
        return ValueExpr::Unknown;
    };
    receiver_call(value_depth(base, source, depth + 1), member_chain, node)
}

pub(in crate::languages::programming::python) fn value_depth(
    node: Node<'_>,
    source: &str,
    depth: usize,
) -> ValueExpr {
    if depth >= crate::languages::types::MAX_VALUE_FLOW_TYPE_DEPTH {
        return ValueExpr::Unknown;
    }
    if let Some(literal) = literal_value(node, source) {
        return literal;
    }
    match node.kind() {
        "parenthesized_expression" => node.named_child(0).map_or(ValueExpr::Unknown, |inner| {
            value_depth(inner, source, depth + 1)
        }),
        "identifier" => ValueExpr::Alias {
            name: text(node, source).to_owned(),
        },
        "await" => node
            .named_child(0)
            .map_or(ValueExpr::Unknown, |expression| ValueExpr::Await {
                value: Box::new(value_depth(expression, source, depth + 1)),
            }),
        "call" => call_value_depth(node, source, depth + 1),
        "conditional_expression" => ValueExpr::BranchJoin {
            alternatives: [node.named_child(0), node.named_child(2)]
                .into_iter()
                .map(|branch| {
                    branch.map_or(ValueExpr::Unknown, |branch| {
                        value_depth(branch, source, depth + 1)
                    })
                })
                .collect(),
        },
        "binary_operator" => {
            let Some(op) = node.child_by_field_name("operator") else {
                return ValueExpr::Unknown;
            };
            if text(op, source) != "/" {
                return ValueExpr::Unknown;
            }
            let Some(left) = node.child_by_field_name("left") else {
                return ValueExpr::Unknown;
            };
            receiver_call(value_depth(left, source, depth + 1), "__truediv__", node)
        }
        "subscript" => {
            let mut cursor = node.walk();
            let has_slice = node
                .children_by_field_name("subscript", &mut cursor)
                .any(|child| child.kind() == "slice");
            if !has_slice {
                return ValueExpr::Unknown;
            }
            let Some(object) = node.child_by_field_name("value") else {
                return ValueExpr::Unknown;
            };
            receiver_call(value_depth(object, source, depth + 1), "__slice__", node)
        }
        "attribute" => {
            let Some(object) = node.child_by_field_name("object") else {
                return ValueExpr::Unknown;
            };
            let Some(member) = field(node, source, "attribute") else {
                return ValueExpr::Unknown;
            };
            if static_name(object) {
                return ValueExpr::Field {
                    receiver: text(object, source).to_owned(),
                    member: member.to_owned(),
                };
            }
            let receiver = value_depth(object, source, depth + 1);
            if matches!(receiver, ValueExpr::Unknown) {
                return ValueExpr::Unknown;
            }
            ValueExpr::Project {
                value: Box::new(receiver),
                member: member.to_owned(),
            }
        }
        _ => ValueExpr::Unknown,
    }
}
