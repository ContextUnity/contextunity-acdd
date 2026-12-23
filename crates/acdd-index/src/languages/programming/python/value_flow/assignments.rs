//! Binding facts for assignment statements and `as` patterns.

use super::annotations::annotation;
use super::branches::direct_branch_end;
use super::expr::{literal_value, receiver_call, value_depth};
use super::signature::push_collection_element_if_list;
use super::type_imports::type_checking_declaration;
use crate::ast::syntax::text;
use crate::languages::support::value_flow_core::ValueFlowCollectorCore;
use crate::languages::types::{source_end, syntax_for_language};
use crate::semantic::types::{
    model::ValueExpr,
    primitives::{SourcePosition, TypeExpr},
};
use tree_sitter::Node;

/// A target to bind, its value and position, and whether the binding is conditional.
pub(super) type Binding<'tree> = (Node<'tree>, ValueExpr, SourcePosition, bool);

pub(super) fn assignment_binding<'tree>(
    node: Node<'tree>,
    source: &str,
    class_scope: bool,
    conditional: bool,
    core: &mut ValueFlowCollectorCore,
) -> Option<Binding<'tree>> {
    let left = node.child_by_field_name("left")?;
    let right = node.child_by_field_name("right");
    // A bare qualifier (`x: Final = make()`) names no type, so the initializer supplies it.
    let type_node = node.child_by_field_name("type").filter(|ty| {
        right.is_none()
            || !matches!(
                syntax_for_language("python").unqualified(&annotation(*ty, source)),
                Some((_, TypeExpr::Unknown))
            )
    });
    // A `TYPE_CHECKING` class-body declaration is the only statement of its field type.
    let conditional =
        conditional && !(class_scope && right.is_none() && type_checking_declaration(node, source));
    if !conditional && left.kind() == "identifier" {
        if let Some(parsed) = type_node.map(|ty| annotation(ty, source)) {
            push_collection_element_if_list(core, text(left, source), source_end(node), &parsed);
        }
    }
    let literal = right.and_then(|right| literal_value(right, source));
    // A declared class field type (`rows: list[Row] = []`) outranks its initializer literal.
    let annotated = |ty| ValueExpr::Annotated {
        type_expr: annotation(ty, source),
    };
    let assigned = match (class_scope, type_node, literal, right) {
        (true, Some(ty), ..) => annotated(ty),
        (_, _, Some(literal), _) => literal,
        (_, Some(ty), None, Some(_)) => annotated(ty),
        (_, None, None, Some(right)) => value_depth(right, source, 0),
        (.., None) => ValueExpr::Unknown,
    };
    let branch_end = conditional.then(|| direct_branch_end(node)).flatten();
    let assigned = if let Some(body_end) = branch_end {
        ValueExpr::Scoped {
            value: Box::new(assigned),
            body_end,
        }
    } else {
        assigned
    };
    Some((left, assigned, source_end(node), conditional))
}

pub(super) fn as_pattern_binding<'tree>(
    node: Node<'tree>,
    source: &str,
    conditional: bool,
) -> Option<Binding<'tree>> {
    let alias = node.child_by_field_name("alias")?;
    let name = if alias.kind() == "identifier" {
        alias
    } else {
        alias
            .named_child(0)
            .filter(|child| child.kind() == "identifier")
            .unwrap_or(alias)
    };
    // `with expr as name` binds name to expr. __enter__ that
    // returns self is that value; except-as stays unknown.
    let in_with = node
        .parent()
        .is_some_and(|parent| parent.kind() == "with_item");
    let async_with = in_with && {
        let mut cur = node.parent();
        let mut is_async = false;
        for _ in 0..3 {
            let Some(parent) = cur else { break };
            if parent.kind() == "with_statement" {
                is_async = text(parent, source).trim_start().starts_with("async ");
                break;
            }
            cur = parent.parent();
        }
        is_async
    };
    let bound = if in_with {
        node.named_child(0)
            .filter(|child| child.id() != alias.id())
            .map_or(ValueExpr::Unknown, |expr| {
                receiver_call(
                    value_depth(expr, source, 0),
                    if async_with {
                        "__aenter__"
                    } else {
                        "__enter__"
                    },
                    expr,
                )
            })
    } else {
        ValueExpr::Unknown
    };
    Some((name, bound, source_end(name), !in_with || conditional))
}
