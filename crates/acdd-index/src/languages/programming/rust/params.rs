//! Rust fn parameter projection: ordered names (receiver excluded) and simple typed names.

use super::value_flow;
use crate::ast::syntax::{text, Syntax};
use std::collections::BTreeMap;

/// Whether a parameter is the receiver: bare (`&self`) or typed (`self: Box<Self>`).
pub(super) fn is_receiver(parameter: Syntax<'_>) -> bool {
    parameter.kind() == "self_parameter"
        || parameter
            .child_by_field_name("pattern")
            .is_some_and(|pattern| pattern.kind() == "self")
}

/// True when the fn declares `self`, bare (`&self`) or typed (`self: Arc<Self>`).
pub(super) fn has_receiver(node: Syntax<'_>) -> bool {
    node.child_by_field_name("parameters")
        .is_some_and(|parameters| {
            let mut cursor = parameters.walk();
            let found = parameters.named_children(&mut cursor).any(is_receiver);
            found
        })
}

pub(super) fn parameters(
    node: Syntax<'_>,
    source: &str,
) -> (Vec<String>, BTreeMap<String, String>) {
    let (mut names, mut types) = (Vec::new(), BTreeMap::new());
    let Some(parameters) = node.child_by_field_name("parameters") else {
        return (names, types);
    };
    let mut cursor = parameters.walk();
    for parameter in parameters
        .named_children(&mut cursor)
        .filter(|p| !is_receiver(*p))
    {
        let (Some(pattern), Some(ty)) = (
            parameter.child_by_field_name("pattern"),
            parameter.child_by_field_name("type"),
        ) else {
            continue;
        };
        let pattern_text = text(pattern, source).trim();
        // The slot keeps the whole pattern (`ref mut x`); type annotations key on the bound name alone.
        let name = pattern_text.rsplit(' ').next().unwrap_or(pattern_text);
        names.push(pattern_text.to_owned());
        let simple = !name.is_empty() && name.chars().all(|c| c.is_alphanumeric() || c == '_');
        if simple
            && !matches!(
                value_flow::type_expr(ty, source),
                crate::semantic::types::primitives::TypeExpr::Unknown
            )
        {
            types.insert(name.to_owned(), text(ty, source).trim().to_owned());
        }
    }
    (names, types)
}
