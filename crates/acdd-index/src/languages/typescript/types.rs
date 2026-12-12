use crate::models::{ReceiverHint, Reference};

/// Maps a TypeScript or JavaScript syntax node kind to its indexed symbol category.
pub fn kind(kind: &str) -> Option<&'static str> {
    match kind {
        "function_declaration"
        | "generator_function_declaration"
        | "generator_function"
        | "generator_function_expression"
        | "arrow_function"
        | "function_expression" => Some("function"),
        "method_definition" | "method_signature" => Some("method"),
        "class_declaration" | "class" => Some("class"),
        "enum_declaration" => Some("enum"),
        "enum_assignment" => Some("field"),
        "interface_declaration" => Some("interface"),
        "field_definition" => Some("field"),
        "type_alias_declaration" => Some("type"),
        _ => None,
    }
}

/// Builds a plain (non-import, non-dynamic) reference fact.
pub(super) fn simple_reference(
    source: impl Into<String>,
    expression: impl Into<String>,
    kind: &str,
    line: usize,
    column: usize,
    receiver_hint: Option<ReceiverHint>,
) -> Reference {
    Reference {
        source: source.into(),
        expression: expression.into(),
        kind: kind.into(),
        line,
        column,
        alias: None,
        module: None,
        dynamic: false,
        receiver_hint,
    }
}
