//! JS/TS formal-parameter slot projection for callable `params` details.

use crate::ast::syntax::{text, Syntax};

/// Plain identifier name of a formal parameter (also reads typed/defaulted wrappers).
pub(super) fn identifier_name(parameter: Syntax<'_>, source: &str) -> Option<String> {
    let mut cursor = parameter.walk();
    parameter
        .child_by_field_name("pattern")
        .or_else(|| parameter.child_by_field_name("name"))
        .or_else(|| (parameter.kind() == "identifier").then_some(parameter))
        .or_else(|| {
            parameter
                .named_children(&mut cursor)
                .find(|c| c.kind() == "identifier")
        })
        .filter(|node| node.kind() == "identifier")
        .map(|node| text(node, source).trim().to_owned())
}

/// One positional slot per formal parameter: the identifier, or the whole destructuring
/// pattern (a bare `{a, b}` / `[a, b]` is a single slot). The `this` pseudo-parameter is skipped.
pub(super) fn slot(parameter: Syntax<'_>, name: Option<&String>, source: &str) -> Option<String> {
    let own = matches!(parameter.kind(), "object_pattern" | "array_pattern").then_some(parameter);
    let pattern = own.or_else(|| {
        ["pattern", "left"]
            .iter()
            .find_map(|field| parameter.child_by_field_name(field))
    });
    let pattern = pattern.map(|p| text(p, source).trim_start_matches("...").trim().to_owned());
    let slot = if own.is_some() {
        pattern
    } else {
        name.cloned().or(pattern)
    };
    slot.filter(|slot| slot != "this")
}
