//! Closure-taking adapter projections (`map`, `and_then`, `filter_map`, `flat_map`, `map_or`,
//! `map_or_else`, `LocalKey::with`): closure parameter binding and body substitution.

use super::super::paths::{pattern_identifier, strip_pattern_wrappers};
use super::evaluated::{kid, value_expr_within_depth, Evaluated};
use crate::ast::syntax::text;
use crate::semantic::ValueExpr;
use tree_sitter::Node;

fn extract_closure_bindings(param: Node<'_>, source: &str) -> Option<Vec<(String, Option<usize>)>> {
    let param = if param.kind() == "parameter" {
        param.child_by_field_name("pattern")?
    } else {
        param
    };
    let inner = strip_pattern_wrappers(param);
    if inner.kind() == "identifier" {
        let name = text(inner, source).trim();
        return Some(if name == "_" {
            Vec::new()
        } else {
            vec![(name.to_owned(), None)]
        });
    }
    if inner.kind() == "tuple_pattern" {
        let mut out = Vec::new();
        let mut cursor = inner.walk();
        for (idx, elem) in inner.named_children(&mut cursor).enumerate() {
            if let Some(id_node) = pattern_identifier(elem) {
                let name = text(id_node, source).trim();
                if name != "_" {
                    out.push((name.to_owned(), Some(idx)));
                }
            }
        }
        return Some(out);
    }
    None
}

fn substitute_closure_param(
    expr: ValueExpr,
    item_expr: &ValueExpr,
    bindings: &[(String, Option<usize>)],
) -> ValueExpr {
    match expr {
        ValueExpr::Alias { ref name } => bindings
            .iter()
            .find(|(bound, _)| bound == name)
            .map(|(_, field_idx)| match field_idx {
                Some(idx) => ValueExpr::RustField {
                    value: Box::new(item_expr.clone()),
                    member: idx.to_string(),
                },
                None => item_expr.clone(),
            })
            .unwrap_or(expr),
        ValueExpr::Project { value, member } => ValueExpr::Project {
            value: Box::new(substitute_closure_param(*value, item_expr, bindings)),
            member,
        },
        ValueExpr::RustField { value, member } => ValueExpr::RustField {
            value: Box::new(substitute_closure_param(*value, item_expr, bindings)),
            member,
        },
        ValueExpr::RustProject { value, operation } => ValueExpr::RustProject {
            value: Box::new(substitute_closure_param(*value, item_expr, bindings)),
            operation,
        },
        ValueExpr::Call { callee, site } => ValueExpr::Call {
            callee,
            site: site.map(|mut site| {
                site.receiver = site
                    .receiver
                    .map(|recv| Box::new(substitute_closure_param(*recv, item_expr, bindings)));
                site
            }),
        },
        ValueExpr::BranchJoin { alternatives } => ValueExpr::BranchJoin {
            alternatives: alternatives
                .into_iter()
                .map(|alt| substitute_closure_param(alt, item_expr, bindings))
                .collect(),
        },
        ValueExpr::Scoped { value, body_end } => ValueExpr::Scoped {
            value: Box::new(substitute_closure_param(*value, item_expr, bindings)),
            body_end,
        },
        other => other,
    }
}

fn static_closure_projection(
    closure_node: Node<'_>,
    member_name: &str,
    item_expr: ValueExpr,
    source: &str,
) -> ValueExpr {
    let full = text(closure_node, source).trim();
    if member_name == "map" {
        let operation = match full {
            "Some" | "std::option::Option::Some" | "core::option::Option::Some" => {
                Some(crate::semantic::types::RustProjection::Some)
            }
            "Ok" | "std::result::Result::Ok" | "core::result::Result::Ok" => {
                Some(crate::semantic::types::RustProjection::Ok)
            }
            _ => None,
        };
        if let Some(operation) = operation {
            return ValueExpr::RustProject {
                value: Box::new(item_expr),
                operation,
            };
        }
    }
    let projected_member = match full {
        "str::trim" => Some("trim"),
        "str::trim_start" => Some("trim_start"),
        "str::trim_end" => Some("trim_end"),
        "str::to_owned" | "ToOwned::to_owned" | "std::borrow::ToOwned::to_owned" => {
            Some("to_owned")
        }
        "str::to_string" | "ToString::to_string" | "std::string::ToString::to_string" => {
            Some("to_string")
        }
        "String::as_str" | "String::as_ref" => Some("as_str"),
        "Option::as_deref" | "std::option::Option::as_deref" => Some("as_deref"),
        "Option::as_ref" | "std::option::Option::as_ref" => Some("as_ref"),
        "Option::cloned" | "std::option::Option::cloned" => Some("cloned"),
        "Option::copied" | "std::option::Option::copied" => Some("copied"),
        "Result::ok" | "std::result::Result::ok" => Some("ok"),
        "Result::err" | "std::result::Result::err" => Some("err"),
        "Path::to_path_buf" | "std::path::Path::to_path_buf" => Some("to_path_buf"),
        "Path::to_str"
        | "std::path::Path::to_str"
        | "OsStr::to_str"
        | "std::ffi::OsStr::to_str" => Some("to_str"),
        "OsStr::to_string_lossy" | "std::ffi::OsStr::to_string_lossy" => Some("to_string_lossy"),
        _ => None,
    };
    if let Some(method) = projected_member {
        ValueExpr::Project {
            value: Box::new(item_expr),
            member: method.to_owned(),
        }
    } else {
        ValueExpr::Call {
            callee: full.to_owned(),
            site: None,
        }
    }
}

pub(super) fn closure_projection_expr(
    node: Node<'_>,
    member_name: &str,
    receiver: Node<'_>,
    source: &str,
    done: &Evaluated,
) -> Option<ValueExpr> {
    use crate::semantic::types::RustProjection;
    let tag = match member_name {
        "map" => RustProjection::ClosureMap,
        "and_then" => RustProjection::ClosureAndThen,
        "filter_map" => RustProjection::ClosureFilterMap,
        "flat_map" => RustProjection::ClosureFlatMap,
        "map_or" | "map_or_else" => RustProjection::ClosureMapOr,
        "with" => RustProjection::ClosureMap,
        _ => return None,
    };
    let (default_node, closure_node) = closure_projection_args(node, member_name)?;
    let recv_val = kid(done, receiver);
    if matches!(recv_val, ValueExpr::Unknown) {
        return None;
    }
    let item_expr = ValueExpr::RustProject {
        value: Box::new(recv_val.clone()),
        operation: if member_name == "with" {
            RustProjection::LocalKey
        } else {
            RustProjection::IteratorItem
        },
    };
    let (body_sub, default_val, default_ok) = if closure_node.kind() == "closure_expression" {
        eval_closure_projection_body(
            closure_node,
            default_node,
            member_name,
            &item_expr,
            source,
            done,
        )?
    } else if matches!(member_name, "map" | "and_then" | "filter_map")
        && matches!(closure_node.kind(), "scoped_identifier" | "identifier")
    {
        (
            static_closure_projection(closure_node, member_name, item_expr, source),
            None,
            false,
        )
    } else {
        return None;
    };
    if member_name == "with" {
        return Some(body_sub);
    }
    if matches!(member_name, "filter_map" | "flat_map" | "and_then") {
        if matches!(body_sub, ValueExpr::Unknown) || !value_expr_within_depth(&body_sub, 0) {
            return None;
        }
        return Some(ValueExpr::RustProject {
            value: Box::new(body_sub),
            operation: tag,
        });
    }
    let mut alternatives = vec![recv_val, body_sub];
    if let Some(default_expr) = default_val {
        alternatives.push(if default_ok {
            default_expr
        } else {
            ValueExpr::Unknown
        });
    }
    Some(ValueExpr::RustProject {
        value: Box::new(ValueExpr::RustProject {
            value: Box::new(ValueExpr::BranchJoin { alternatives }),
            operation: crate::semantic::types::RustProjection::Tuple,
        }),
        operation: tag,
    })
}

fn eval_closure_projection_body(
    closure_node: Node<'_>,
    default_node: Option<Node<'_>>,
    member_name: &str,
    item_expr: &ValueExpr,
    source: &str,
    done: &Evaluated,
) -> Option<(ValueExpr, Option<ValueExpr>, bool)> {
    let params = closure_node.child_by_field_name("parameters")?;
    if params.named_child_count() != 1 {
        return None;
    }
    let bindings = extract_closure_bindings(params.named_child(0)?, source)?;
    let body_node = closure_node.child_by_field_name("body")?;
    if !matches!(member_name, "map_or" | "map_or_else")
        && body_node.kind() == "identifier"
        && bindings
            .iter()
            .any(|(bound, field)| field.is_none() && bound == text(body_node, source).trim())
    {
        return None;
    }
    let body_val = kid(done, body_node);
    let body_sub = substitute_closure_param(body_val, item_expr, &bindings);
    let default_val = default_node.map(|d| kid(done, d));
    let start_depth = if member_name == "with" { 0 } else { 2 };
    let body_ok =
        !matches!(body_sub, ValueExpr::Unknown) && value_expr_within_depth(&body_sub, start_depth);
    let default_ok = default_val
        .as_ref()
        .is_some_and(|v| !matches!(v, ValueExpr::Unknown) && value_expr_within_depth(v, 2));
    if matches!(member_name, "map_or" | "map_or_else") {
        if !body_ok && !default_ok {
            return None;
        }
    } else if !body_ok {
        return None;
    }
    Some((
        if body_ok {
            body_sub
        } else {
            ValueExpr::Unknown
        },
        default_val,
        default_ok,
    ))
}

/// The default and closure arguments of a closure-taking projection call (`map_or(d, |x| ..)`).
pub(super) fn closure_projection_args<'t>(
    node: Node<'t>,
    member_name: &str,
) -> Option<(Option<Node<'t>>, Node<'t>)> {
    let args = node.child_by_field_name("arguments")?;
    match member_name {
        "map" | "and_then" | "filter_map" | "flat_map" | "with"
            if args.named_child_count() == 1 =>
        {
            Some((None, args.named_child(0)?))
        }
        "map_or" if args.named_child_count() == 2 => {
            Some((args.named_child(0), args.named_child(1)?))
        }
        "map_or_else" if args.named_child_count() == 2 => {
            let default = args
                .named_child(0)
                .filter(|n| n.kind() == "closure_expression")
                .and_then(|c| c.child_by_field_name("body"));
            Some((default, args.named_child(1)?))
        }
        _ => None,
    }
}
