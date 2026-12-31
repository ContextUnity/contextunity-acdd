//! Rust declarative syntax-grammar spec.

use super::{mutations, string_forms};
use crate::languages::types::{
    BindingGrammarSpec, BindingLhsRule, BindingRule, CallForm, DeclarationRole, ErrorHandlingSpec,
    ImportKind, MacroCallSyntax, MetricsGrammarSpec, QualifiedPathSyntax, SpecialCaseSpec,
    StubEqualitySpec, SuppressionSpec, SyntaxGrammarSpec, TestFactSpec, ValuePairSyntax,
    ValuePositionSyntax, ValueSlotSyntax, ValueWrapperSyntax, Visibility,
};

/// Iterator, collection, and slice methods whose first argument is a per-element callback.
pub(crate) const COLLECTION_CALLBACKS: &[&str] = &[
    "map",
    "filter",
    "find",
    "inspect",
    "filter_map",
    "flat_map",
    "for_each",
    "try_for_each",
    "position",
    "rposition",
    "take_while",
    "skip_while",
    "map_while",
    "partition",
    "find_map",
    "any",
    "all",
    "retain",
];

#[rustfmt::skip]
pub(super) const RESERVED_WORDS: &[&str] = &[
    "if", "else", "for", "while", "loop", "break", "continue", "return", "mod", "use", "crate",
    "struct", "enum", "trait", "impl", "type", "const", "let", "async", "await", "fn", "pub",
    "mut", "match", "where", "ref", "move", "dyn", "unsafe", "extern", "static", "in", "as",
    "true", "false", "self", "Self", "super", "None", "Some", "Ok", "Err", "macro_rules",
];

#[rustfmt::skip]
static RUST_TEST_FACTS: TestFactSpec = TestFactSpec {
    strict_assertions: &["assert_eq", "assert_ne", "assert_matches", "debug_assert_eq", "debug_assert_ne"],
    expected_operands: &[0, 1],
    assertions: &["assert", "debug_assert"],
    presence_assertions: &["is_ok", "is_err", "is_some", "is_none", "is_empty"],
    skip_attributes: &["ignore"],
    expect_error_attributes: &["should_panic"],
    sleep_callees: &["sleep"],
    macro_call: Some(MacroCallSyntax { kind: "macro_invocation", name: "macro", arguments: "token_tree", separator: ",", call_open: "(" }),
    ..TestFactSpec::NONE
};

static RUST_SPECIAL_CASE: SpecialCaseSpec = SpecialCaseSpec {
    test_env_names: &["RUST_TEST_THREADS", "NEXTEST", "CARGO_TARGET_TMPDIR"],
    env_read_patterns: &[
        "std::env::var($KEY)",
        "std::env::var_os($KEY)",
        "env::var($KEY)",
        "env::var_os($KEY)",
        "env!($KEY)",
        "option_env!($KEY)",
    ],
    decision_contexts: &[
        ("return_expression", None, None),
        ("match_pattern", None, None),
        ("binary_expression", None, Some("operator")),
    ],
    comparison_ops: &["==", "!=", "<", "<=", ">", ">="],
    value_wrappers: &[
        "parenthesized_expression",
        "if_expression",
        "else_clause",
        "reference_expression",
    ],
    tail_containers: &["block"],
    ..SpecialCaseSpec::NONE
};

static RUST_SUPPRESSIONS: SuppressionSpec = SuppressionSpec {
    attribute_kinds: &["attribute_item", "inner_attribute_item"],
    attributes: &["allow", "expect"],
    attribute_reason_key: "reason",
    ..SuppressionSpec::NONE
};

static RUST_STUB_EQUALITY: StubEqualitySpec = StubEqualitySpec {
    stub_markers: &["todo", "unimplemented"],
    return_statements: &["return_expression"],
    constant_literals: &[
        "boolean_literal",
        "integer_literal",
        "float_literal",
        "string_literal",
        "raw_string_literal",
        "char_literal",
        "unit_expression",
    ],
    feature_gate: Some(crate::languages::types::FeatureGateSpec {
        attr: "cfg",
        and: "all",
        or: "any",
        not: "not",
        predicate: "feature",
    }),
    receiver_params: &["self"],
    equality_methods: &[("eq", 0), ("ne", 0)],
    identifier_kinds: &["identifier"],
    ..StubEqualitySpec::NONE
};

static RUST_ERROR_HANDLING: ErrorHandlingSpec = ErrorHandlingSpec {
    fallible_return_patterns: &["Result"],
    discard_binding_kinds: &["let_declaration"],
    discard_methods: &["ok", "unwrap_or_default", "unwrap_or"],
    closure_discard_methods: &["unwrap_or_else"],
    closure_kinds: &["closure_expression"],
    propagation_kinds: &["try_expression"],
    wrapper_expr_kinds: &[
        "parenthesized_expression",
        "reference_expression",
        "await_expression",
        "expression_statement",
    ],
    ok_if_let_kinds: &["if_expression"],
    result_arms: Some(("Ok", "Err")),
    match_arm_kinds: &["match_arm"],
    log_callees: &[
        "eprintln", "println", "warn", "error", "debug", "info", "trace",
    ],
    cleanup_callees: &[
        "remove_file",
        "remove_dir",
        "remove_dir_all",
        "kill",
        "wait",
        "drop",
        "flush",
        "sync_all",
    ],
    wildcard_pattern_kinds: &["_", "remaining_field_pattern"],
    ignored_binding_prefix: "_",
    explicit_discard_markers: &["allow-discard", "ignore-error"],
    explicit_discard_separator: ":",
    ..ErrorHandlingSpec::NONE
};

static RUST_METRICS: MetricsGrammarSpec = MetricsGrammarSpec {
    nested_decls: &[
        "function_item",
        "struct_item",
        "enum_item",
        "impl_item",
        "trait_item",
        "mod_item",
    ],
    statement_containers: &["block", "declaration_list", "match_block"],
    control_clauses: &["else_clause"],
    ignored_stmts: &[
        "empty_statement",
        "match_arm",
        "visibility_modifier",
        "attribute_item",
        "inner_attribute_item",
    ],
    branch_and_nest: &[
        "for_expression",
        "while_expression",
        "loop_expression",
        "match_expression",
    ],
    loop_kinds: &["for_expression", "while_expression", "loop_expression"],
    loop_callbacks: &[
        "for_each",
        "try_for_each",
        "filter_map",
        "flat_map",
        "fold",
        "any",
        "all",
    ],
    if_branches: &["if_expression"],
    else_clause: Some("else_clause"),
    closures: &["closure_expression"],
    logical_binary: &["binary_expression"],
    logical_ops: &["&&", "||"],
    labeled_jumps: &["break_expression", "continue_expression"],
    jump_labels: &["label"],
    opaque_paths: &[
        "scoped_identifier",
        "scoped_type_identifier",
        "use_declaration",
        "use_as_clause",
        "use_list",
    ],
    call_excludes: &["call_expression", "macro_invocation"],
    member_excludes: &["field_expression"],
    ident_normalize: Some("identifier"),
    string_skeletons: &["char_literal"],
    number_skeletons: &["integer_literal", "float_literal"],
    ..MetricsGrammarSpec::DEFAULT
};

static RUST_BINDINGS: BindingGrammarSpec = BindingGrammarSpec {
    rules: &[
        ("identifier", BindingRule::Ident),
        ("shorthand_field_identifier", BindingRule::Ident),
        ("parameter", BindingRule::Parameter),
        ("tuple_struct_pattern", BindingRule::PatternSkipType),
        ("struct_pattern", BindingRule::PatternSkipType),
        ("field_pattern", BindingRule::PatternSkipTypeInner),
        ("ref_pattern", BindingRule::PatternSkipType),
        ("captured_pattern", BindingRule::PatternSkipType),
        ("or_pattern", BindingRule::PatternSkipTypeInner),
        ("parameters", BindingRule::Container),
        ("tuple_pattern", BindingRule::Container),
        ("slice_pattern", BindingRule::Container),
        ("reference_pattern", BindingRule::Container),
        ("match_pattern", BindingRule::Container),
        ("mut_pattern", BindingRule::Container),
    ],
    lhs: &[(
        "let_declaration",
        BindingLhsRule::Declarator {
            fallback_ident: false,
        },
    )],
    callable_scopes: &["closure_expression"],
    ..BindingGrammarSpec::DEFAULT
};

pub(super) static RUST_VALUE_POSITION: ValuePositionSyntax = ValuePositionSyntax {
    identifiers: &["identifier"],
    qualified: &["scoped_identifier"],
    containers: &["array_expression", "tuple_expression"],
    pairs: &[ValuePairSyntax::new("field_initializer", "value")],
    spreads: &[],
    shorthands: &["shorthand_field_initializer"],
    struct_bodies: &[ValueSlotSyntax::new("struct_expression", "body")],
    value_slots: &[
        ValueSlotSyntax::new("const_item", "value"),
        ValueSlotSyntax::new("static_item", "value"),
        ValueSlotSyntax::new("let_declaration", "value"),
        ValueSlotSyntax::new("assignment_expression", "right"),
        ValueSlotSyntax::new("return_expression", ""),
        ValueSlotSyntax::new("match_arm", "value"),
        ValueSlotSyntax::new("function_item", "body"),
    ],
    wrappers: &[
        ValueWrapperSyntax::all("parenthesized_expression"),
        ValueWrapperSyntax::all("reference_expression"),
        ValueWrapperSyntax::fields("generic_function", &["function"]),
        ValueWrapperSyntax::fields("if_expression", &["consequence", "alternative"]),
        ValueWrapperSyntax::all("else_clause"),
    ],
    calls: &[ValueSlotSyntax::new("call_expression", "arguments")],
    call_pairs: &[],
    arg_wrappers: &[
        ValueSlotSyntax::new("parenthesized_expression", ""),
        ValueSlotSyntax::new("reference_expression", "value"),
        ValueSlotSyntax::new("generic_function", "function"),
        ValueSlotSyntax::new("generic_type", "type"),
        ValueSlotSyntax::new("generic_type_with_turbofish", "type"),
    ],
    ignored_identifiers: &["self", "Self", "true", "false", "_", "None"],
    ignored_prefixes: &["std::", "core::", "alloc::"],
    tail_blocks: &["block"],
    tail_expr_stmts: &["expression_statement"],
    qualified_path: Some(QualifiedPathSyntax {
        separator: "::",
        path: "path",
        name: "name",
    }),
    ..ValuePositionSyntax::DEFAULT
};

pub(super) static RUST_SPEC: SyntaxGrammarSpec = SyntaxGrammarSpec {
    declarations: &[("mod_item", "module_declaration")],
    declaration_roles: &[
        ("function_item", DeclarationRole::Function),
        ("function_signature_item", DeclarationRole::Function),
        ("struct_item", DeclarationRole::Struct),
        ("enum_item", DeclarationRole::Enum),
        ("trait_item", DeclarationRole::Trait),
        ("type_item", DeclarationRole::Type),
        ("associated_type", DeclarationRole::Type),
        ("const_item", DeclarationRole::Constant),
        ("static_item", DeclarationRole::Constant),
        ("enum_variant", DeclarationRole::Constant),
        ("impl_item", DeclarationRole::Impl),
        ("macro_definition", DeclarationRole::Macro),
    ],
    references: &[
        "call_expression",
        "macro_invocation",
        "struct_expression",
        "scoped_identifier",
        "string_literal",
        "raw_string_literal",
    ],
    call_forms: &[
        ("call_expression", CallForm::Direct),
        ("macro_invocation", CallForm::Macro),
    ],
    scopes: &[
        "source_file",
        "function_item",
        "function_signature_item",
        "closure_expression",
        "impl_item",
        "trait_item",
        "mod_item",
        "struct_item",
        "enum_item",
    ],
    imports: &["use_declaration", "extern_crate_declaration"],
    import_forms: &[("use_declaration", ImportKind::Module)],
    comments: &["line_comment", "block_comment"],
    visibility_modifiers: &[("visibility_modifier", Visibility::Public)],
    mutations: mutations::KINDS,
    string_literals: Some(&string_forms::LITERALS),
    call_syntax: &[crate::languages::types::CallSyntax::new(
        "call_expression",
        "function",
        "arguments",
    )],
    callee_wrappers: &[("generic_function", "function")],
    test_facts: Some(&RUST_TEST_FACTS),
    suppressions: Some(&RUST_SUPPRESSIONS),
    special_case: Some(&RUST_SPECIAL_CASE),
    stub_equality: Some(&RUST_STUB_EQUALITY),
    error_handling: Some(&RUST_ERROR_HANDLING),
    pattern_wrappers: &["source_file"],
    expression_wrappers: &["expression_statement"],
    module_scopes: &["source_file"],
    non_boundary_scopes: &["struct_item", "enum_item"],
    type_scopes_are_boundaries: true,
    signature_bodies: &["block"],
    type_wrappers: &["generic_type", "generic_function"],
    assignment_parents: &["assignment_expression", "compound_assignment_expr"],
    metrics: Some(&RUST_METRICS),
    bindings: Some(&RUST_BINDINGS),
    value_position: Some(&RUST_VALUE_POSITION),
    ..SyntaxGrammarSpec::DEFAULT
};
/// Prelude trait methods that are standard conversion mappers; of `Iterator`, only the `map` adapter.
pub(super) fn is_prelude_trait(name: &str, method: &str) -> bool {
    matches!(
        name,
        "From"
            | "TryFrom"
            | "Into"
            | "TryInto"
            | "AsRef"
            | "AsMut"
            | "Default"
            | "Clone"
            | "PartialEq"
            | "Eq"
            | "PartialOrd"
            | "Ord"
            | "ToString"
    ) || (name == "Iterator" && method == "map")
}

/// Trait methods below a standard-library root that are standard conversion mappers.
pub(super) fn is_standard_path(path: &str, method: &str) -> bool {
    matches!(
        path,
        "fmt::Display"
            | "fmt::Debug"
            | "convert::From"
            | "convert::TryFrom"
            | "convert::Into"
            | "convert::TryInto"
            | "convert::AsRef"
            | "convert::AsMut"
            | "ops::Deref"
            | "ops::DerefMut"
            | "default::Default"
            | "clone::Clone"
            | "cmp::PartialEq"
            | "cmp::Eq"
            | "cmp::PartialOrd"
            | "cmp::Ord"
            | "hash::Hash"
            | "borrow::Borrow"
            | "borrow::BorrowMut"
            | "string::ToString"
            | "str::FromStr"
    ) || (path == "iter::Iterator" && method == "map")
}
