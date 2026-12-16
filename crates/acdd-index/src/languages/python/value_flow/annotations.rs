//! Python type-annotation parsing, callback-parameter extraction, and value-expression lowering.

use super::expr::{call_value_depth, static_name};
use crate::ast::syntax::{strip_outer_parentheses, text};
use crate::languages::python::common::split_python_pipe_types;
use crate::languages::support::value_flow_core::ValueFlowCollectorCore;
use crate::semantic::{
    AnnotationReferenceFact, SourcePosition, TypeExpr, ValueExpr, ValueFlowFacts,
};
use tree_sitter::Node;

pub(super) fn annotation_reference_positions(
    node: Node<'_>,
    source: &str,
    facts: &mut ValueFlowFacts,
) {
    let mut stack = vec![node];
    while let Some(current) = stack.pop() {
        let is_reference = match current.kind() {
            "scoped_type_identifier" | "attribute" => true,
            "type_identifier" | "identifier" => {
                !matches!(
                    text(current, source),
                    "_" | "self" | "cls" | "this" | "true" | "false" | "None" | "nil" | "null"
                ) && !text(current, source).starts_with('\'')
            }
            _ => false,
        };
        if is_reference {
            let start = current.start_position();
            facts.push(AnnotationReferenceFact {
                expression: text(current, source).to_owned(),
                value_query: false,
                position: SourcePosition {
                    line: start.row + 1,
                    column: start.column,
                },
            });
        } else {
            let mut cursor = current.walk();
            for child in current.named_children(&mut cursor) {
                stack.push(child);
            }
        }
    }
}

fn parse_annotation_generic(
    node: Node<'_>,
    source: &str,
    depth: usize,
    remaining: &mut usize,
    parse_fn: fn(Node<'_>, &str, usize, &mut usize) -> TypeExpr,
) -> TypeExpr {
    let base = if node.kind() == "subscript" {
        node.child_by_field_name("value")
    } else {
        node.named_child(0)
    };
    let Some(base) = base.filter(|base| static_name(*base)) else {
        return TypeExpr::Unknown;
    };
    let base = text(base, source);
    if base.len() > 256 {
        return TypeExpr::Unknown;
    }
    let mut cursor = node.walk();
    let arguments: Vec<_> = if node.kind() == "subscript" {
        let subs: Vec<_> = node
            .children_by_field_name("subscript", &mut cursor)
            .collect();
        if subs.len() == 1 && subs[0].kind() == "tuple" {
            let mut tuple_cursor = subs[0].walk();
            subs[0].named_children(&mut tuple_cursor).collect()
        } else {
            subs
        }
    } else {
        let Some(parameters) = node.named_child(1) else {
            return TypeExpr::Unknown;
        };
        parameters.named_children(&mut cursor).collect()
    };
    if arguments.is_empty() || arguments.len() > *remaining {
        return TypeExpr::Unknown;
    }
    let args = arguments
        .into_iter()
        .map(|arg| parse_fn(arg, source, depth + 1, remaining))
        .collect();
    TypeExpr::Applied {
        base: base.to_owned(),
        args,
    }
}

fn parse_annotation_pipe_union(
    node: Node<'_>,
    source: &str,
    depth: usize,
    remaining: &mut usize,
    parse_fn: fn(Node<'_>, &str, usize, &mut usize) -> TypeExpr,
) -> Option<TypeExpr> {
    let mut operands = Vec::new();
    let mut stack = vec![node];
    while let Some(curr) = stack.pop() {
        if curr.kind() == "binary_operator"
            && curr
                .child_by_field_name("operator")
                .is_some_and(|op| text(op, source) == "|")
        {
            if let Some(right) = curr.child_by_field_name("right") {
                stack.push(right);
            }
            if let Some(left) = curr.child_by_field_name("left") {
                stack.push(left);
            }
        } else if curr.kind() == "parenthesized_expression" {
            if let Some(inner) = curr.named_child(0) {
                stack.push(inner);
            } else {
                operands.push(curr);
            }
        } else {
            operands.push(curr);
        }
    }
    if !operands.is_empty() && operands.len() <= *remaining {
        let args = operands
            .into_iter()
            .map(|arg| parse_fn(arg, source, depth + 1, remaining))
            .collect();
        Some(TypeExpr::Applied {
            base: "Union".to_owned(),
            args,
        })
    } else {
        None
    }
}

pub(super) fn annotation(node: Node<'_>, source: &str) -> TypeExpr {
    fn parse(node: Node<'_>, source: &str, depth: usize, remaining: &mut usize) -> TypeExpr {
        if depth >= crate::languages::types::MAX_VALUE_FLOW_TYPE_DEPTH || *remaining == 0 {
            return TypeExpr::Unknown;
        }
        *remaining -= 1;
        if node.kind() == "type" {
            return node.named_child(0).map_or(TypeExpr::Unknown, |child| {
                parse(child, source, depth + 1, remaining)
            });
        }
        if matches!(node.kind(), "generic_type" | "subscript") {
            return parse_annotation_generic(node, source, depth, remaining, parse);
        }
        if node.kind() == "parenthesized_expression" {
            if let Some(inner) = node.named_child(0) {
                return parse(inner, source, depth, remaining);
            }
        }
        if node.kind() == "binary_operator"
            && node
                .child_by_field_name("operator")
                .is_some_and(|op| text(op, source) == "|")
        {
            if let Some(union_ty) =
                parse_annotation_pipe_union(node, source, depth, remaining, parse)
            {
                return union_ty;
            }
        }
        let value = text(node, source).trim();
        let value = value
            .strip_prefix('\'')
            .and_then(|value| value.strip_suffix('\''))
            .or_else(|| {
                value
                    .strip_prefix('"')
                    .and_then(|value| value.strip_suffix('"'))
            })
            .unwrap_or(value);
        let value = strip_outer_parentheses(value);
        if let Some(parts) = split_python_pipe_types(value) {
            if parts.len() >= 2 && parts.len() <= *remaining {
                let args = parts
                    .into_iter()
                    .map(|part| TypeExpr::Named {
                        name: strip_outer_parentheses(part).to_owned(),
                    })
                    .collect();
                return TypeExpr::Applied {
                    base: "Union".to_owned(),
                    args,
                };
            }
        }
        if !value.is_empty()
            && value.len() <= 256
            && value.split('.').all(|part| {
                !part.is_empty()
                    && part.chars().enumerate().all(|(i, c)| {
                        c == '_'
                            || if i == 0 {
                                c.is_alphabetic()
                            } else {
                                c.is_alphanumeric()
                            }
                    })
            })
        {
            TypeExpr::Named {
                name: value.to_owned(),
            }
        } else {
            TypeExpr::Unknown
        }
    }
    parse(node, source, 0, &mut 32)
}

pub(super) fn extract_python_callback_params(ty: Node<'_>, source: &str) -> Vec<TypeExpr> {
    let mut target = ty;
    if target.kind() == "type" {
        let Some(inner) = target.named_child(0) else {
            return Vec::new();
        };
        target = inner;
    }
    if target.kind() != "generic_type" && target.kind() != "subscript" {
        return Vec::new();
    }
    let Some(base_node) = target
        .named_child(0)
        .filter(|n| matches!(n.kind(), "identifier" | "attribute"))
    else {
        return Vec::new();
    };
    let base_name = text(base_node, source).trim();
    if base_name.rsplit('.').next() != Some("Callable") {
        return Vec::new();
    }
    let args_list = target
        .child_by_field_name("type_parameter")
        .or_else(|| target.named_child(1));
    let Some(args_list) = args_list else {
        return Vec::new();
    };
    fn unwrap_type(n: Node<'_>) -> Node<'_> {
        if n.kind() == "type" {
            n.named_child(0).unwrap_or(n)
        } else {
            n
        }
    }
    let mut cursor = args_list.walk();
    let Some(params_list) = args_list
        .named_children(&mut cursor)
        .map(unwrap_type)
        .find(|n| n.kind() == "list")
        .or_else(|| (args_list.kind() == "list").then_some(args_list))
    else {
        return Vec::new();
    };
    let mut p_cursor = params_list.walk();
    params_list
        .named_children(&mut p_cursor)
        .take(32)
        .map(|arg| annotation(arg, source))
        .collect()
}

pub(super) fn record_python_lambda_callback_params(
    node: Node<'_>,
    source: &str,
    core: &mut ValueFlowCollectorCore,
) {
    let Some(arguments) = node.parent().filter(|p| p.kind() == "argument_list") else {
        return;
    };
    let Some(call) = arguments.parent().filter(|p| p.kind() == "call") else {
        return;
    };
    let mut cursor = arguments.walk();
    let Some(arg_index) = arguments
        .named_children(&mut cursor)
        .filter(|n| n.kind() != "comment")
        .position(|n| n.id() == node.id())
    else {
        return;
    };
    let callee_expr = call_value_depth(call, source, 0);
    if matches!(callee_expr, ValueExpr::Unknown) {
        return;
    }
    let Some(parameters) = node.child_by_field_name("parameters") else {
        return;
    };
    let at = crate::languages::types::source_start(node);
    let mut p_cursor = parameters.walk();
    for (param_index, param) in parameters.named_children(&mut p_cursor).enumerate() {
        let Some(ident) = (param.kind() == "identifier")
            .then_some(param)
            .or_else(|| param.child_by_field_name("name"))
            .filter(|n| n.kind() == "identifier")
        else {
            continue;
        };
        core.push_callback_param(
            text(ident, source),
            at,
            callee_expr.clone(),
            arg_index,
            param_index,
        );
    }
}
