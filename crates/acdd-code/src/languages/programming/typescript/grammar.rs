//! TS/JS syntax-grammar specs and declaration-node symbol-kind classification.

use super::mutations;
use super::projections::{
    configured_projection_object, projected_object, returned_object, same_object_prepared,
};
use super::prototypes::prototype_assignment;
use super::types::kind;
use super::value_flow::namespaces::is_value_namespace;
use crate::ast::syntax::Syntax;
use crate::languages::context::FileContext;
use crate::languages::types::{
    BindingGrammarSpec, BindingLhsRule, BindingRule, MetricsGrammarSpec, RawTagSpec,
    StringLiteralSpec, SyntaxGrammarSpec, ValuePairSyntax, ValuePositionSyntax, ValueSlotSyntax,
    ValueWrapperSyntax,
};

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
    if is_value_namespace(node, source, file) {
        return Some("object");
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
    if !javascript
        && node_kind == "method_signature"
        && crate::ast::mutation::is_nested_member_object_field(node, &mutations::SHAPE)
    {
        return None;
    }
    if node_kind == "field_definition" && !has_property_identifier_field(node, "property") {
        return None;
    }
    kind(node_kind)
}

#[rustfmt::skip]
const JS_TS_TEST_FACTS: crate::languages::types::TestFactSpec = crate::languages::types::TestFactSpec {
    strict_assertions: &["toBe", "toEqual", "toStrictEqual", "toMatchObject", "equal", "strictEqual", "deepEqual"],
    expected_operands: &[0, 1],
    assertions: &[
        "toContain", "toMatch", "toThrow", "toHaveLength", "toHaveBeenCalled", "toHaveBeenCalledWith", "throws",
    ],
    presence_assertions: &["toBeTruthy", "toBeFalsy", "toBeNull", "toBeDefined", "toBeUndefined", "ok"],
    skip_callees: &["skip", "xit", "xdescribe", "xtest"],
    sleep_callees: &["setTimeout"],
    fluent_assertion_roots: &["expect"],
    ..crate::languages::types::TestFactSpec::NONE
};

#[rustfmt::skip]
const JS_TS_SUPPRESSIONS: crate::languages::types::SuppressionSpec = crate::languages::types::SuppressionSpec {
    comment_markers: &["@ts-ignore", "@ts-expect-error", "@ts-nocheck", "eslint-disable"],
    comment_reason_separator: "--",
    ..crate::languages::types::SuppressionSpec::NONE
};

const JS_TS_SPECIAL_CASE: crate::languages::types::SpecialCaseSpec =
    crate::languages::types::SpecialCaseSpec {
        test_env_names: &["JEST_WORKER_ID", "VITEST", "NODE_TEST_CONTEXT"],
        env_read_patterns: &["process.env.$KEY", "process.env[$KEY]"],
        decision_contexts: &[
            ("return_statement", None, None),
            ("binary_expression", None, Some("operator")),
            ("switch_case", Some("value"), None),
        ],
        comparison_ops: &["==", "!=", "===", "!==", "<", "<=", ">", ">="],
        value_wrappers: &["parenthesized_expression"],
        ..crate::languages::types::SpecialCaseSpec::NONE
    };

const JS_TS_STUB_EQUALITY: crate::languages::types::StubEqualitySpec =
    crate::languages::types::StubEqualitySpec {
        not_implemented_errors: &["NotImplementedError"],
        throw_statements: &["throw_statement"],
        return_statements: &["return_statement"],
        constant_literals: &["true", "false", "null", "undefined", "number", "string"],
        receiver_params: &["this"],
        equality_methods: &[("equals", 0)],
        identifier_kinds: &["identifier"],
        ..crate::languages::types::StubEqualitySpec::NONE
    };

const JS_TS_ERROR_HANDLING: crate::languages::types::ErrorHandlingSpec =
    crate::languages::types::ErrorHandlingSpec {
        closure_kinds: &["arrow_function", "function_expression"],
        wrapper_expr_kinds: &[
            "parenthesized_expression",
            "expression_statement",
            "await_expression",
        ],
        handler_kinds: &["catch_clause"],
        callback_handlers: &[
            crate::languages::types::ErrorCallback {
                method: "catch",
                arg_index: 0,
                require_member: true,
            },
            crate::languages::types::ErrorCallback {
                method: "then",
                arg_index: 1,
                require_member: true,
            },
        ],
        noop_statements: &["empty_statement"],
        propagate_statements: &["throw_statement", "return_statement"],
        bare_return_kinds: &["return_statement"],
        void_unary_operators: &[("unary_expression", "void")],
        noop_identifiers: &["undefined"],
        log_callees: &["log", "warn", "error", "debug", "info", "trace"],
        log_receivers: &["console", "logger", "log"],
        explicit_discard_markers: &["allow-discard", "ignore-error"],
        explicit_discard_separator: ":",
        ..crate::languages::types::ErrorHandlingSpec::NONE
    };

static JS_TS_METRICS: MetricsGrammarSpec = MetricsGrammarSpec {
    nested_decls: &[
        "function_declaration",
        "generator_function_declaration",
        "method_definition",
        "class_declaration",
    ],
    statement_containers: &["statement_block", "switch_body", "switch_case"],
    control_clauses: &["else_clause", "catch_clause", "finally_clause"],
    ignored_stmts: &["empty_statement", "switch_case", "decorator"],
    case_headers: &["switch_case"],
    branch_and_nest: &[
        "for_statement",
        "for_in_statement",
        "while_statement",
        "do_statement",
        "switch_statement",
        "catch_clause",
        "ternary_expression",
    ],
    loop_kinds: &[
        "for_statement",
        "for_in_statement",
        "while_statement",
        "do_statement",
    ],
    if_branches: &["if_statement"],
    else_clause: Some("else_clause"),
    closures: &[
        "arrow_function",
        "function_expression",
        "generator_function",
    ],
    logical_binary: &["binary_expression"],
    logical_ops: &["&&", "||"],
    labeled_jumps: &["break_statement", "continue_statement"],
    opaque_paths: &["import_statement"],
    call_excludes: &["call_expression"],
    member_excludes: &["member_expression"],
    ident_normalize: Some("identifier"),
    number_skeletons: &["number"],
    ..MetricsGrammarSpec::DEFAULT
};

static TS_BINDINGS: BindingGrammarSpec = BindingGrammarSpec {
    rules: &[
        ("identifier", BindingRule::Ident),
        ("shorthand_property_identifier_pattern", BindingRule::Ident),
        ("required_parameter", BindingRule::Parameter),
        ("optional_parameter", BindingRule::Parameter),
        ("assignment_pattern", BindingRule::Field("left")),
        ("object_assignment_pattern", BindingRule::Field("left")),
        ("pair_pattern", BindingRule::Field("value")),
        ("formal_parameters", BindingRule::Container),
        ("array_pattern", BindingRule::Container),
        ("object_pattern", BindingRule::Container),
        ("rest_pattern", BindingRule::Container),
    ],
    lhs: JS_TS_BINDING_LHS,
    callable_values: JS_TS_CALLABLE_VALUES,
    ..BindingGrammarSpec::DEFAULT
};

static JS_BINDINGS: BindingGrammarSpec = BindingGrammarSpec {
    rules: &[
        ("identifier", BindingRule::Ident),
        ("shorthand_property_identifier_pattern", BindingRule::Ident),
        ("assignment_pattern", BindingRule::Field("left")),
        ("object_assignment_pattern", BindingRule::Field("left")),
        ("pair_pattern", BindingRule::Field("value")),
        ("formal_parameters", BindingRule::Container),
        ("array_pattern", BindingRule::Container),
        ("object_pattern", BindingRule::Container),
        ("rest_pattern", BindingRule::Container),
    ],
    lhs: JS_TS_BINDING_LHS,
    callable_values: JS_TS_CALLABLE_VALUES,
    ..BindingGrammarSpec::DEFAULT
};

const JS_TS_BINDING_LHS: &[(&str, BindingLhsRule)] = &[
    ("assignment_expression", BindingLhsRule::Field("left")),
    (
        "augmented_assignment_expression",
        BindingLhsRule::Field("left"),
    ),
    ("for_in_statement", BindingLhsRule::Field("left")),
    (
        "variable_declarator",
        BindingLhsRule::Declarator {
            fallback_ident: true,
        },
    ),
];
const JS_TS_CALLABLE_VALUES: &[&str] = &["arrow_function", "function_expression"];

const JS_TS_ROUTE_CANDIDATES: &[&str] = &[
    "method_definition",
    "call_expression",
    "object",
    "member_expression",
];
const JS_TS_DOC_WRAPPERS: &[&str] = &[
    "export_statement",
    "variable_declarator",
    "lexical_declaration",
    "variable_declaration",
];
const JS_TS_NAME_PARENTS: &[&str] = &["variable_declarator", "pair"];
const JS_TS_ASSIGNMENT_PARENTS: &[&str] = &[
    "assignment_expression",
    "augmented_assignment_expression",
    "update_expression",
];

pub(super) fn spec_for(javascript: bool) -> &'static SyntaxGrammarSpec {
    if javascript {
        &JS_SPEC
    } else {
        &TS_SPEC
    }
}

pub(in crate::languages) fn spec_for_language(
    language: &tree_sitter::Language,
) -> &'static SyntaxGrammarSpec {
    if *language == tree_sitter_javascript::LANGUAGE.into() {
        &JS_SPEC
    } else {
        &TS_SPEC
    }
}

pub(super) fn compiled_for_language(
    javascript: bool,
    language: &tree_sitter::Language,
) -> Option<&'static crate::languages::types::CompiledSyntaxGrammar> {
    use std::sync::OnceLock;
    static JS: OnceLock<Option<crate::languages::types::CompiledSyntaxGrammar>> = OnceLock::new();
    static TS: OnceLock<Option<crate::languages::types::CompiledSyntaxGrammar>> = OnceLock::new();
    static TSX: OnceLock<Option<crate::languages::types::CompiledSyntaxGrammar>> = OnceLock::new();
    let slot = if javascript {
        &JS
    } else if *language == tree_sitter_typescript::LANGUAGE_TSX.into() {
        &TSX
    } else {
        &TS
    };
    slot.get_or_init(|| spec_for(javascript).compile(language).ok()) // allow-discard: metadata falls back without grammar
        .as_ref()
}

pub(super) fn ts_syntax_for_language(
    language: &tree_sitter::Language,
) -> std::sync::Arc<crate::languages::types::CompiledSyntaxGrammar> {
    spec_for_language(language)
        .compile_cached(language)
        .expect("JS/TS syntax spec")
}

static TS_VALUE_POSITION: ValuePositionSyntax = ValuePositionSyntax {
    identifiers: &["identifier"],
    qualified: &["member_expression"],
    containers: &["object", "array"],
    pairs: &[ValuePairSyntax::new("pair", "value")],
    spreads: &["spread_element"],
    shorthands: &["shorthand_property_identifier"],
    struct_bodies: &[],
    value_slots: &[
        ValueSlotSyntax::new("variable_declarator", "value"),
        ValueSlotSyntax::new("assignment_expression", "right"),
        ValueSlotSyntax::new("public_field_definition", "value"),
        ValueSlotSyntax::new("return_statement", ""),
        ValueSlotSyntax::new("export_statement", "value"),
        ValueSlotSyntax::new("arrow_function", "body"),
    ],
    wrappers: &[
        ValueWrapperSyntax::all("parenthesized_expression"),
        ValueWrapperSyntax::fields("ternary_expression", &["consequence", "alternative"]),
        ValueWrapperSyntax::fields("binary_expression", &["left", "right"]),
        ValueWrapperSyntax::fields("as_expression", &[]),
        ValueWrapperSyntax::fields("satisfies_expression", &[]),
        ValueWrapperSyntax::fields("non_null_expression", &[]),
    ],
    calls: &[
        ValueSlotSyntax::new("call_expression", "arguments"),
        ValueSlotSyntax::new("new_expression", "arguments"),
    ],
    call_pairs: &[],
    arg_wrappers: &[
        ValueSlotSyntax::new("parenthesized_expression", ""),
        ValueSlotSyntax::new("as_expression", ""),
        ValueSlotSyntax::new("satisfies_expression", ""),
        ValueSlotSyntax::new("non_null_expression", ""),
    ],
    ignored_identifiers: &["this", "super", "true", "false", "null", "undefined"],
    ignored_prefixes: &[],
    tail_blocks: &[],
    tail_expr_stmts: &[],
    qualified_path: None,
    ..ValuePositionSyntax::DEFAULT
};

static JS_VALUE_POSITION: ValuePositionSyntax = ValuePositionSyntax {
    identifiers: &["identifier"],
    qualified: &["member_expression"],
    containers: &["object", "array"],
    pairs: &[ValuePairSyntax::new("pair", "value")],
    spreads: &["spread_element"],
    shorthands: &["shorthand_property_identifier"],
    struct_bodies: &[],
    value_slots: &[
        ValueSlotSyntax::new("variable_declarator", "value"),
        ValueSlotSyntax::new("assignment_expression", "right"),
        ValueSlotSyntax::new("field_definition", "value"),
        ValueSlotSyntax::new("return_statement", ""),
        ValueSlotSyntax::new("export_statement", "value"),
        ValueSlotSyntax::new("arrow_function", "body"),
    ],
    wrappers: &[
        ValueWrapperSyntax::all("parenthesized_expression"),
        ValueWrapperSyntax::fields("ternary_expression", &["consequence", "alternative"]),
        ValueWrapperSyntax::fields("binary_expression", &["left", "right"]),
    ],
    calls: &[
        ValueSlotSyntax::new("call_expression", "arguments"),
        ValueSlotSyntax::new("new_expression", "arguments"),
    ],
    call_pairs: &[],
    arg_wrappers: &[ValueSlotSyntax::new("parenthesized_expression", "")],
    ignored_identifiers: &["this", "super", "true", "false", "null", "undefined"],
    ignored_prefixes: &[],
    tail_blocks: &[],
    tail_expr_stmts: &[],
    qualified_path: None,
    ..ValuePositionSyntax::DEFAULT
};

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
    test_facts: Some(&JS_TS_TEST_FACTS),
    special_case: Some(&JS_TS_SPECIAL_CASE),
    stub_equality: Some(&JS_TS_STUB_EQUALITY),
    error_handling: Some(&JS_TS_ERROR_HANDLING),
    suppressions: Some(&crate::languages::types::SuppressionSpec {
        casts: &[("as_expression", "any")],
        ..JS_TS_SUPPRESSIONS
    }),
    pattern_wrappers: &["program"],
    expression_wrappers: &["expression_statement"],
    module_scopes: &["program"],
    type_scopes_are_boundaries: true,
    route_candidates: Some(JS_TS_ROUTE_CANDIDATES),
    signature_bodies: &["statement_block"],
    doc_wrappers: JS_TS_DOC_WRAPPERS,
    name_parents: JS_TS_NAME_PARENTS,
    decorator_kinds: &["decorator"],
    decorator_containers: &["export_statement"],
    decorator_sibling_owner: Some("method_definition"),
    type_wrappers: &["generic_type"],
    simple_type_refs: &["type_identifier", "identifier"],
    type_query_kind: Some("type_query"),
    type_parameter_kind: Some("type_parameter"),
    infer_type_kind: Some("infer_type"),
    assignment_parents: JS_TS_ASSIGNMENT_PARENTS,
    metrics: Some(&JS_TS_METRICS),
    bindings: Some(&TS_BINDINGS),
    search_literal_kinds: &["regex"],
    value_position: Some(&TS_VALUE_POSITION),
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
    test_facts: Some(&JS_TS_TEST_FACTS),
    special_case: Some(&JS_TS_SPECIAL_CASE),
    stub_equality: Some(&JS_TS_STUB_EQUALITY),
    error_handling: Some(&JS_TS_ERROR_HANDLING),
    suppressions: Some(&JS_TS_SUPPRESSIONS),
    pattern_wrappers: &["program"],
    expression_wrappers: &["expression_statement"],
    module_scopes: &["program"],
    type_scopes_are_boundaries: true,
    route_candidates: Some(JS_TS_ROUTE_CANDIDATES),
    signature_bodies: &["statement_block"],
    doc_wrappers: JS_TS_DOC_WRAPPERS,
    name_parents: JS_TS_NAME_PARENTS,
    decorator_kinds: &["decorator"],
    decorator_containers: &["export_statement"],
    decorator_sibling_owner: Some("method_definition"),
    assignment_parents: JS_TS_ASSIGNMENT_PARENTS,
    metrics: Some(&JS_TS_METRICS),
    bindings: Some(&JS_BINDINGS),
    search_literal_kinds: &["regex"],
    value_position: Some(&JS_VALUE_POSITION),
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

#[cfg(test)]
mod tests {
    use super::compiled_for_language;

    #[test]
    fn compiled_for_language_reuses_static_grammar_across_declarations() {
        for (js, lang) in [
            (true, tree_sitter_javascript::LANGUAGE.into()),
            (false, tree_sitter_typescript::LANGUAGE_TYPESCRIPT.into()),
            (false, tree_sitter_typescript::LANGUAGE_TSX.into()),
        ] {
            let first = compiled_for_language(js, &lang).expect("compiled grammar");
            for _ in 0..256 {
                let next = compiled_for_language(js, &lang).expect("cached grammar");
                assert!(std::ptr::eq(first, next));
            }
        }
    }
}
