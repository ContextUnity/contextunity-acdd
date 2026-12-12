//! Details a declaration node carries: its rendered signature and the profile's symbol metadata.

use super::syntax::text;
use crate::models::details::NodeDetailKey;
use serde_json::json;
use tree_sitter::Node as Syntax;

#[cfg(feature = "lang-typescript")]
pub(super) fn commonjs_default_callable(node: Syntax<'_>, source: &str) -> bool {
    crate::languages::typescript::commonjs_default_callable(node, source)
}

#[cfg(not(feature = "lang-typescript"))]
pub(super) fn commonjs_default_callable(_node: Syntax<'_>, _source: &str) -> bool {
    false
}

fn declaration_signature(node: Syntax<'_>, source: &str) -> String {
    let mut c = node.walk();
    let body_node = node.child_by_field_name("body").or_else(|| {
        node.named_children(&mut c)
            .find(|ch| matches!(ch.kind(), "message_body" | "enum_body"))
    });
    let end = body_node.map_or(node.end_byte(), |b| b.start_byte());
    source[node.start_byte()..end]
        .trim()
        .trim_end_matches(';')
        .trim()
        .chars()
        .take(512)
        .collect()
}

fn declaration_signature_is_informative(node: Syntax<'_>, source: &str, language: &str) -> bool {
    if language == "rust"
        && node.named_children(&mut node.walk()).any(|child| {
            child.kind() == "visibility_modifier" && text(child, source).starts_with("pub(")
        })
    {
        return true;
    }
    let parameters = node
        .child_by_field_name("parameters")
        .or_else(|| node.child_by_field_name("formal_parameters"));
    let has_parameters = parameters.is_none_or(|parameters| parameters.named_child_count() > 0);
    if has_parameters
        || ["return_type", "type", "type_parameters", "type_arguments"]
            .into_iter()
            .any(|field| node.child_by_field_name(field).is_some())
    {
        return true;
    }
    let Some(body) = node.child_by_field_name("body") else {
        return true;
    };
    if !matches!(
        body.kind(),
        "block" | "statement_block" | "function_body" | "compound_statement"
    ) {
        return true;
    }
    let mut cursor = body.walk();
    let informative = body.named_children(&mut cursor).any(|child| {
        !child.kind().contains("comment")
            && !matches!(child.kind(), "pass_statement" | "empty_statement")
    });
    informative
}

pub(super) fn declaration_signature_if_informative(
    node: Syntax<'_>,
    source: &str,
    language: &str,
) -> Option<String> {
    declaration_signature_is_informative(node, source, language)
        .then(|| declaration_signature(node, source))
}

/// Projects a language profile's `SymbolMetadata` onto declaration node details.
pub(super) fn symbol_metadata_details(
    metadata: &crate::languages::SymbolMetadata,
    kind: &str,
    details: &mut serde_json::Map<String, serde_json::Value>,
) {
    let text =
        |value: &Option<String>| value.as_deref().filter(|v| !v.is_empty()).map(|v| json!(v));
    let flag = |on: bool| on.then(|| json!(true));
    let entries = [
        ("receiver_name", text(&metadata.receiver_name)),
        (
            NodeDetailKey::PARAMS,
            (!metadata.params.is_empty()).then(|| json!(metadata.params)),
        ),
        ("default_export", flag(metadata.default_export)),
        (
            "decorators",
            (!metadata.decorators.is_empty()).then(|| json!(metadata.decorators)),
        ),
        ("bases", text(&metadata.bases)),
        ("receiver", text(&metadata.receiver)),
        ("async", flag(metadata.is_async)),
        ("is_public", metadata.is_public.map(|v| json!(v))),
        (
            "receiver_type",
            metadata.receiver_type.as_ref().map(|v| json!(v)),
        ),
        (
            "is_method",
            flag(metadata.is_method == Some(true) && kind != "method"),
        ),
        ("is_static", flag(metadata.is_static == Some(true))),
        ("is_overload", flag(metadata.is_overload)),
        ("is_stub", flag(metadata.is_stub)),
        ("is_conditional", flag(metadata.is_conditional)),
    ];
    details.extend(
        entries
            .into_iter()
            .filter_map(|(k, v)| Some((k.to_owned(), v?))),
    );
}
