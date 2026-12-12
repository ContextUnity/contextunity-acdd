//! Child-first evaluation results and the nesting bound evaluated values must respect.

use crate::semantic::ValueExpr;
use std::collections::HashMap;
use tree_sitter::Node;

/// Values of the child expressions a handler combines, keyed by syntax node id.
pub(super) type Evaluated = HashMap<usize, ValueExpr>;

pub(super) fn kid(done: &Evaluated, node: Node<'_>) -> ValueExpr {
    done.get(&node.id()).cloned().unwrap_or(ValueExpr::Unknown)
}

pub(super) fn value_expr_within_depth(expr: &ValueExpr, depth: usize) -> bool {
    if depth >= 8 {
        return false;
    }
    match expr {
        ValueExpr::Alias { name } | ValueExpr::Construct { callee: name } => {
            !name.is_empty() && name.len() <= 4_096
        }
        ValueExpr::Field { receiver, member } => {
            !receiver.is_empty()
                && receiver.len() <= 4_096
                && !member.is_empty()
                && member.len() <= 4_096
        }
        ValueExpr::Call { callee, site } => {
            !callee.is_empty()
                && callee.len() <= 4_096
                && expr.valid_call_sites(depth)
                && site
                    .as_ref()
                    .and_then(|s| s.receiver.as_deref())
                    .is_none_or(|receiver| value_expr_within_depth(receiver, depth + 1))
        }
        ValueExpr::Await { value: inner } | ValueExpr::RustProject { value: inner, .. } => {
            value_expr_within_depth(inner, depth + 1)
        }
        ValueExpr::Scoped {
            value: inner,
            body_end,
        } => body_end.line > 0 && value_expr_within_depth(inner, depth + 1),
        ValueExpr::Project {
            value: inner,
            member,
        }
        | ValueExpr::RustField {
            value: inner,
            member,
        } => {
            !member.is_empty() && member.len() <= 4_096 && value_expr_within_depth(inner, depth + 1)
        }
        ValueExpr::BranchJoin { alternatives } => {
            !alternatives.is_empty()
                && alternatives
                    .iter()
                    .all(|alt| value_expr_within_depth(alt, depth + 1))
        }
        _ => true,
    }
}
