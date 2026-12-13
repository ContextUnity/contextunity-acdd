//! TS/JS syntax-grammar specs and declaration-node symbol-kind classification.

use super::mutations;
use super::projections::{
    configured_projection_object, projected_object, returned_object, same_object_prepared,
};
use super::prototypes::prototype_assignment;
use super::types::kind;
use crate::ast::syntax::Syntax;
use crate::languages::context::FileContext;
use crate::languages::types::{
    ErrorBindingSpec, ErrorTextSpec, RawTagSpec, StringLiteralSpec, StringTestSpec,
    SyntaxGrammarSpec,
};
use crate::models::string_test_facts::StringTestForm::{Contains, Equals, Prefix, Suffix};

pub(super) fn ts_symbol_with_parent(
    javascript: bool,
    node: Syntax<'_>,
    node_kind: &str,
    parent: Option<Option<Syntax<'_>>>,
    source: &str,
    file: Option<&FileContext>,
) -> Option<&'static str> {
    let parent_node = || parent.unwrap_or_else(|| node.parent());
    let is_value_pair = || {
        node_kind == "pair"
            && node
                .child_by_field_name("key")
                .is_some_and(|key| matches!(key.kind(), "property_identifier" | "identifier"))
            && node.child_by_field_name("value").is_some_and(|value| {
                !matches!(value.kind(), "arrow_function" | "function_expression")
            })
    };
    if let Some(file) = file {
        if configured_projection_object(
            node,
            source,
            &file.rules.syntax_rules,
            file.rules.has_object_call_definitions,
        ) {
            return Some("object");
        }
        if is_value_pair()
            && parent_node().is_some_and(|object| {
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
            })
        {
            return Some("field");
        }
        if javascript && node_kind == "pair" {
            return kind(node_kind);
        }
    }
    if javascript && prototype_assignment(node, source).is_some() {
        return Some("method");
    }
    if !javascript {
        if node_kind == "property_identifier"
            && parent_node().is_some_and(|p| p.kind() == "enum_body")
        {
            return Some("field");
        }
        if node_kind == "enum_assignment"
            && !node
                .child_by_field_name("name")
                .is_some_and(|name| name.kind() == "property_identifier")
        {
            return None;
        }
    }
    if javascript && is_value_pair() && parent_node().and_then(returned_object).is_some() {
        return Some("field");
    }
    if node_kind == "field_definition"
        && !node
            .child_by_field_name("property")
            .is_some_and(|property| property.kind() == "property_identifier")
    {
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
    string_tests: Some(&STRING_TESTS),
    syntax_tokens: &["=>"],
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
    string_tests: Some(&STRING_TESTS),
    syntax_tokens: &["=>"],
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
    doc_statements: &[],
    doc_groups: &[],
    doc_attribute: None,
};

/// TS/JS string-test calls, operators, and switch-case arms.
static STRING_TESTS: StringTestSpec = StringTestSpec {
    call: "call_expression",
    callee_field: "function",
    args_field: "arguments",
    member: "member_expression",
    member_name_field: "property",
    methods: &[
        ("startsWith", Prefix),
        ("endsWith", Suffix),
        ("includes", Contains),
    ],
    comparisons: &["binary_expression"],
    operators: &[
        ("===", Equals),
        ("!==", Equals),
        ("==", Equals),
        ("!=", Equals),
    ],
    arm: Some(("switch_case", "value")),
    arm_subject: Some(("switch_statement", "value")),
    errors: Some(&ERROR_TEXT),
};

/// TS/JS `catch (error)` binds an error; `error.message`, `error.toString()`, and `String(error)` render one.
static ERROR_TEXT: ErrorTextSpec = ErrorTextSpec {
    name_kind: "identifier",
    groups: &["parenthesized_expression"],
    bindings: &[ErrorBindingSpec {
        kind: "catch_clause",
        parent: None,
        name_kind: "identifier",
        tag: None,
        after: "(",
    }],
    methods: &["toString"],
    functions: &["String"],
    properties: &["message"],
};
