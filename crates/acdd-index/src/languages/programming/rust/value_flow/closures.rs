//! Closure-argument inference helpers for the Rust value-flow collector.

use crate::semantic::types::model::ValueExpr;
use tree_sitter::Node;

pub(super) fn push_builtin_closure_projections(
    method_name: &str,
    parent: Node<'_>,
    arg_node: Node<'_>,
    param_count: usize,
    recv_val: Option<&ValueExpr>,
    inferred: &mut Vec<Option<ValueExpr>>,
) -> bool {
    use crate::semantic::types::model::RustProjection;
    let special = match method_name {
        "query_map" | "query_row" | "query_and_then" | "query_row_and_then" => {
            Some(RustProjection::ClosureRow)
        }
        "filter_entry" => Some(RustProjection::FilterEntryItem),
        "with" | "try_with" => Some(RustProjection::LocalKey),
        "map_err" | "inspect_err" | "unwrap_or_else" | "ok_or_else" | "or_else" => {
            Some(RustProjection::ErrorPayload)
        }
        "map"
        | "filter"
        | "find"
        | "position"
        | "rposition"
        | "any"
        | "all"
        | "for_each"
        | "flat_map"
        | "filter_map"
        | "inspect"
        | "is_some_and"
        | "is_none_or"
        | "is_ok_and"
        | "is_err_and"
        | "and_then"
        | "find_map"
        | "try_for_each"
        | "skip_while"
        | "take_while"
        | "partition"
        | "max_by_key"
        | "min_by_key"
        | "sort_by_key"
        | "sort_unstable_by_key" => Some(RustProjection::IteratorItem),
        "map_or" | "map_or_else" if parent.named_child(1) == Some(arg_node) => {
            Some(RustProjection::IteratorItem)
        }
        _ => None,
    };
    if let Some(operation) = special {
        if let Some(recv_val) = recv_val {
            inferred.push(Some(ValueExpr::RustProject {
                value: Box::new(recv_val.clone()),
                operation,
            }));
        }
        return true;
    }
    let Some(recv_val) = recv_val else {
        return matches!(
            method_name,
            "retain" | "sort_by" | "max_by" | "min_by" | "reduce" | "fold" | "try_fold"
        );
    };
    let item = ValueExpr::RustProject {
        value: Box::new(recv_val.clone()),
        operation: RustProjection::IteratorItem,
    };
    match method_name {
        "retain" => {
            if param_count.max(1) >= 2 {
                inferred.push(Some(ValueExpr::RustField {
                    value: Box::new(item.clone()),
                    member: "0".to_owned(),
                }));
                inferred.push(Some(ValueExpr::RustField {
                    value: Box::new(item),
                    member: "1".to_owned(),
                }));
            } else {
                inferred.push(Some(item));
            }
            true
        }
        "sort_by" | "max_by" | "min_by" | "reduce" => {
            inferred.push(Some(item.clone()));
            inferred.push(Some(item));
            true
        }
        "fold" | "try_fold" => {
            inferred.push(None);
            inferred.push(Some(item));
            true
        }
        _ => false,
    }
}

pub(super) fn enclosing_call_argument(
    closure: Node<'_>,
) -> Option<(Node<'_>, Node<'_>, usize, Node<'_>)> {
    let mut arg = closure;
    if let Some(parent) = arg.parent().filter(|p| p.kind() == "reference_expression") {
        arg = parent;
    }
    let args = arg.parent().filter(|p| p.kind() == "arguments")?;
    let call = args.parent().filter(|p| p.kind() == "call_expression")?;
    let mut cursor = args.walk();
    let idx = args
        .named_children(&mut cursor)
        .position(|child| child.id() == arg.id())?;
    Some((args, arg, idx, call))
}
