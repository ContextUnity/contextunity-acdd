//! TS/JS syntax-grammar specs and declaration-node symbol-kind classification.

use super::mutations;
use super::projections::{
    configured_projection_object, projected_object, returned_object, same_object_prepared,
};
use super::prototypes::prototype_assignment;
use super::types::kind;
use crate::ast::syntax::Syntax;
use crate::languages::context::FileContext;
use crate::languages::types::{RawTagSpec, StringLiteralSpec, SyntaxGrammarSpec};

fn is_value_pair(node: Syntax<'_>, node_kind: &str) -> bool {
    node_kind == "pair"
        && node
            .child_by_field_name("key")
            .is_some_and(|key| matches!(key.kind(), "property_identifier" | "identifier"))
        && node
            .child_by_field_name("value")
            .is_some_and(|value| !matches!(value.kind(), "arrow_function" | "function_expression"))
}

fn is_projected_object_pair(
    javascript: bool,
    object: Syntax<'_>,
    source: &str,
    file: &FileContext,
) -> bool {
    if javascript {
        same_object_prepared(
            object,
            source,
            &file.rules.syntax_rules,
            file.rules.has_factory_members,
            file.rules.has_object_call_definitions,
        )
        .is_some()
    } else {
        projected_object(object, source, &file.rules).is_some()
    }
}

fn resolve_file_context_symbol(
    javascript: bool,
    node: Syntax<'_>,
    node_kind: &str,
    parent: Option<Option<Syntax<'_>>>,
    source: &str,
    file: &FileContext,
) -> Option<Option<&'static str>> {
    if configured_projection_object(
        node,
        source,
        &file.rules.syntax_rules,
        file.rules.has_object_call_definitions,
    ) {
        return Some(Some("object"));
    }
    if is_value_pair(node, node_kind)
        && parent
            .unwrap_or_else(|| node.parent())
            .is_some_and(|object| is_projected_object_pair(javascript, object, source, file))
    {
        return Some(Some("field"));
    }
    if javascript && node_kind == "pair" {
        return Some(kind(node_kind));
    }
    None
}

fn has_property_identifier_field(node: Syntax<'_>, field_name: &str) -> bool {
    node.child_by_field_name(field_name)
        .is_some_and(|child| child.kind() == "property_identifier")
}

pub(super) fn ts_symbol_with_parent(
    javascript: bool,
    node: Syntax<'_>,
    node_kind: &str,
    parent: Option<Option<Syntax<'_>>>,
    source: &str,
    file: Option<&FileContext>,
) -> Option<&'static str> {
    if let Some(file) = file {
        if let Some(resolved) =
            resolve_file_context_symbol(javascript, node, node_kind, parent, source, file)
        {
            return resolved;
        }
    }
    if javascript && prototype_assignment(node, source).is_some() {
        return Some("method");
    }
    let parent_node = || parent.unwrap_or_else(|| node.parent());
    if !javascript {
        if node_kind == "property_identifier"
            && parent_node().is_some_and(|p| p.kind() == "enum_body")
        {
            return Some("field");
        }
        if node_kind == "enum_assignment" && !has_property_identifier_field(node, "name") {
            return None;
        }
    }
    if javascript
        && is_value_pair(node, node_kind)
        && parent_node().and_then(returned_object).is_some()
    {
        return Some("field");
    }
    if node_kind == "field_definition" && !has_property_identifier_field(node, "property") {
        return None;
    }
    kind(node_kind)
}

pub(super) static TS_SPEC: SyntaxGrammarSpec = SyntaxGrammarSpec {
    declarations: &[
        ("function_declaration", "function"),
        ("generator_function_declaration", "function"),
        ("arrow_function", "function"),
        ("function_expression", "function"),
        ("generator_function", "function"),
        ("method_definition", "method"),
        ("method_signature", "method"),
        ("class_declaration", "class"),
        ("class", "class"),
        ("enum_declaration", "enum"),
        ("enum_assignment", "field"),
        ("interface_declaration", "interface"),
        ("type_alias_declaration", "type"),
        ("property_identifier", "field"),
        ("object", "object"),
        ("array", "object"),
        ("pair", "field"),
        ("assignment_expression", "method"),
    ],
    references: &[
        "call_expression",
        "new_expression",
        "member_expression",
        "string",
        "template_string",
    ],
    scopes: &[
        "program",
        "function_declaration",
        "generator_function_declaration",
        "arrow_function",
        "function_expression",
        "generator_function",
        "method_definition",
        "class_declaration",
        "class",
    ],
    imports: &[
        "import_statement",
        "export_statement",
        "assignment_expression",
        "variable_declarator",
    ],
    comments: &["comment"],
    mutations: mutations::TS_KINDS,
    string_literals: Some(&STRING_LITERALS),
    call_syntax: &[
        crate::languages::types::CallSyntax::new("call_expression", "function", "arguments"),
        crate::languages::types::CallSyntax::new("new_expression", "constructor", "arguments"),
    ],
    ..SyntaxGrammarSpec::DEFAULT
};

pub(super) static JS_SPEC: SyntaxGrammarSpec = SyntaxGrammarSpec {
    declarations: &[
        ("function_declaration", "function"),
        ("generator_function_declaration", "function"),
        ("arrow_function", "function"),
        ("function_expression", "function"),
        ("generator_function", "function"),
        ("method_definition", "method"),
        ("class_declaration", "class"),
        ("class", "class"),
        ("field_definition", "field"),
        ("object", "object"),
        ("array", "object"),
        ("pair", "field"),
        ("assignment_expression", "method"),
    ],
    references: &[
        "call_expression",
        "new_expression",
        "member_expression",
        "string",
        "template_string",
    ],
    scopes: &[
        "program",
        "function_declaration",
        "generator_function_declaration",
        "arrow_function",
        "function_expression",
        "generator_function",
        "method_definition",
        "class_declaration",
        "class",
    ],
    imports: &[
        "import_statement",
        "export_statement",
        "assignment_expression",
        "variable_declarator",
    ],
    comments: &["comment"],
    mutations: mutations::JS_KINDS,
    string_literals: Some(&STRING_LITERALS),
    call_syntax: &[
        crate::languages::types::CallSyntax::new("call_expression", "function", "arguments"),
        crate::languages::types::CallSyntax::new("new_expression", "constructor", "arguments"),
    ],
    ..SyntaxGrammarSpec::DEFAULT
};

/// TS/JS string-literal forms.
static STRING_LITERALS: StringLiteralSpec = StringLiteralSpec {
    kinds: &["string", "template_string"],
    content: &["string_fragment"],
    escapes: &["escape_sequence"],
    interpolations: &["template_substitution"],
    raw_prefixes: "",
    byte_prefixes: "",
    octal_escapes: false,
    continuation_skips_indent: false,
    bell_escape: false,
    utf16_surrogates: true,
    identity_unknown_escapes: true,
    concat: None,
    raw_tag: Some(RawTagSpec {
        call: ("call_expression", "function"),
        member: "member_expression",
        parts: [("object", "String"), ("property", "raw")],
    }),
};
