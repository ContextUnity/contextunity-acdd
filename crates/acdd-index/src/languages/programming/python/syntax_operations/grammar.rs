//! Python syntax-grammar specification, complexity/fingerprint metrics, and binding rules.

use super::super::{lexical, mutations};
use crate::languages::types::{
    BindingGrammarSpec, BindingLhsRule, BindingRule, CallSyntax, ErrorHandlingSpec,
    MetricsGrammarSpec, SpecialCaseSpec, StubEqualitySpec, SuppressionSpec, SyntaxGrammarSpec,
    TestFactSpec, ValuePairSyntax, ValuePositionSyntax, ValueSlotSyntax, ValueWrapperSyntax,
};

#[rustfmt::skip]
static PYTHON_TEST_FACTS: TestFactSpec = TestFactSpec {
    strict_assertions: &["assertEqual", "assertEquals", "assertNotEqual"],
    expected_operands: &[0, 1],
    assertions: &[
        "assertIs", "assertIn", "assertNotIn", "assertIsInstance", "assertRaises",
        "assertRaisesRegex", "assertGreater", "assertLess", "assertRegex", "raises", "fail",
        "assert_outcomes", "AssertionError",
    ],
    presence_assertions: &[
        "assertTrue", "assertFalse", "assertIsNone", "assertIsNotNone", "assert_called",
        "assert_awaited",
    ],
    assertion_statements: &["assert_statement"],
    skip_callees: &["skip", "skipTest"],
    skip_attributes: &["pytest.mark.skip", "unittest.skip"],
    sleep_callees: &["sleep"],
    assertion_callee_prefixes: &["assert", "_assert"],
    ..TestFactSpec::NONE
};

#[rustfmt::skip]
static PYTHON_SUPPRESSIONS: SuppressionSpec = SuppressionSpec {
    comment_markers: &["noqa", "type: ignore", "pylint: disable"],
    comment_reason_separator: "--",
    ..SuppressionSpec::NONE
};

static PYTHON_SPECIAL_CASE: SpecialCaseSpec = SpecialCaseSpec {
    test_env_names: &["PYTEST_CURRENT_TEST", "_called_from_test"],
    env_read_patterns: &[
        "os.environ.get($KEY)",
        "os.environ.get($KEY, $DEFAULT)",
        "os.getenv($KEY)",
        "os.getenv($KEY, $DEFAULT)",
        "os.environ[$KEY]",
        "environ.get($KEY)",
        "environ.get($KEY, $DEFAULT)",
        "getenv($KEY)",
        "getenv($KEY, $DEFAULT)",
        "sys._called_from_test",
    ],
    decision_contexts: &[
        ("return_statement", None, None),
        ("comparison_operator", None, None),
        ("case_pattern", None, None),
    ],
    value_wrappers: &["parenthesized_expression"],
    ..SpecialCaseSpec::NONE
};

static PYTHON_STUB_EQUALITY: StubEqualitySpec = StubEqualitySpec {
    not_implemented_errors: &["NotImplementedError"],
    throw_statements: &["raise_statement"],
    return_statements: &["return_statement"],
    constant_literals: &["true", "false", "none", "integer", "float", "string"],
    receiver_params: &["self", "cls"],
    equality_methods: &[("__eq__", 0), ("__ne__", 0)],
    identifier_kinds: &["identifier"],
    ..StubEqualitySpec::NONE
};

static PYTHON_ERROR_HANDLING: ErrorHandlingSpec = ErrorHandlingSpec {
    wrapper_expr_kinds: &["parenthesized_expression", "expression_statement", "await"],
    handler_kinds: &["except_clause"],
    noop_statements: &["pass_statement"],
    propagate_statements: &["raise_statement", "return_statement"],
    log_callees: &[
        "print",
        "debug",
        "info",
        "warning",
        "warn",
        "error",
        "exception",
        "critical",
    ],
    explicit_discard_markers: &["allow-discard", "ignore-error"],
    explicit_discard_separator: ":",
    ..ErrorHandlingSpec::NONE
};

static PYTHON_METRICS: MetricsGrammarSpec = MetricsGrammarSpec {
    nested_decls: &["function_definition", "class_definition"],
    statement_containers: &["block"],
    control_clauses: &[
        "else_clause",
        "elif_clause",
        "except_clause",
        "finally_clause",
    ],
    ignored_stmts: &["pass_statement", "case_clause", "decorator"],
    branch_and_nest: &[
        "for_statement",
        "while_statement",
        "match_statement",
        "except_clause",
        "conditional_expression",
    ],
    loop_kinds: &["for_statement", "while_statement"],
    if_branches: &["if_statement"],
    else_clause: Some("else_clause"),
    elif_clause: Some("elif_clause"),
    closures: &["lambda"],
    logical_binary: &["boolean_operator"],
    logical_ops: &["and", "or"],
    labeled_jumps: &["break_statement", "continue_statement"],
    opaque_paths: &["import_statement", "import_from_statement"],
    call_excludes: &["call"],
    member_excludes: &["attribute"],
    ident_normalize: Some("identifier"),
    ..MetricsGrammarSpec::DEFAULT
};

static PYTHON_BINDINGS: BindingGrammarSpec = BindingGrammarSpec {
    rules: &[
        ("identifier", BindingRule::Ident),
        ("default_parameter", BindingRule::Parameter),
        ("typed_default_parameter", BindingRule::Parameter),
        ("typed_parameter", BindingRule::FirstNonTypeChild),
        ("parameters", BindingRule::Container),
        ("lambda_parameters", BindingRule::Container),
        ("as_pattern_target", BindingRule::Container),
        ("tuple_pattern", BindingRule::Container),
        ("list_pattern", BindingRule::Container),
        ("pattern_list", BindingRule::Container),
        ("expression_list", BindingRule::Container),
        ("list_splat_pattern", BindingRule::Container),
        ("dictionary_splat_pattern", BindingRule::Container),
    ],
    lhs: &[
        ("assignment", BindingLhsRule::Field("left")),
        ("augmented_assignment", BindingLhsRule::Field("left")),
        ("for_statement", BindingLhsRule::Field("left")),
        ("for_in_clause", BindingLhsRule::Field("left")),
        ("as_pattern", BindingLhsRule::Field("alias")),
        (
            "named_expression",
            BindingLhsRule::Declarator {
                fallback_ident: false,
            },
        ),
        ("delete_statement", BindingLhsRule::AllChildren),
    ],
    callable_values: &["lambda"],
    class_binding_scopes: &["class_definition"],
    ..BindingGrammarSpec::DEFAULT
};

static PYTHON_VALUE_POSITION: ValuePositionSyntax = ValuePositionSyntax {
    identifiers: &["identifier"],
    qualified: &["attribute"],
    containers: &["dictionary", "list", "tuple", "set", "expression_list"],
    pairs: &[ValuePairSyntax::new("pair", "value")],
    spreads: &["list_splat", "dictionary_splat"],
    shorthands: &[],
    struct_bodies: &[],
    value_slots: &[
        ValueSlotSyntax::new("assignment", "right"),
        ValueSlotSyntax::new("return_statement", ""),
        ValueSlotSyntax::new("named_expression", "value"),
        ValueSlotSyntax::new("default_parameter", "value"),
        ValueSlotSyntax::new("typed_default_parameter", "value"),
    ],
    wrappers: &[
        ValueWrapperSyntax::all("parenthesized_expression"),
        ValueWrapperSyntax::fields("conditional_expression", &[]),
        ValueWrapperSyntax::fields("boolean_operator", &["left", "right"]),
    ],
    calls: &[ValueSlotSyntax::new("call", "arguments")],
    call_pairs: &[ValuePairSyntax::new("keyword_argument", "value")],
    arg_wrappers: &[ValueSlotSyntax::new("parenthesized_expression", "")],
    ignored_identifiers: &["self", "cls", "True", "False", "None", "_"],
    ignored_prefixes: &[],
    tail_blocks: &[],
    tail_expr_stmts: &[],
    qualified_path: None,
    ..ValuePositionSyntax::DEFAULT
};

pub(in crate::languages::programming) static PYTHON_SPEC: SyntaxGrammarSpec = SyntaxGrammarSpec {
    declarations: &[
        ("function_definition", "function"),
        ("lambda", "function"),
        ("class_definition", "class"),
        ("type_alias_statement", "type"),
        ("assignment", "variable"),
    ],
    references: &["call", "string"],
    scopes: &[
        "module",
        "function_definition",
        "lambda",
        "class_definition",
    ],
    imports: &["import_from_statement", "import_statement"],
    comments: &["comment"],
    mutations: mutations::KINDS,
    string_literals: Some(&lexical::LITERALS),
    call_syntax: &[CallSyntax::new("call", "function", "arguments")],
    keyword_argument: Some(("keyword_argument", "name")),
    lone_arguments: &["generator_expression"],
    test_facts: Some(&PYTHON_TEST_FACTS),
    suppressions: Some(&PYTHON_SUPPRESSIONS),
    special_case: Some(&PYTHON_SPECIAL_CASE),
    stub_equality: Some(&PYTHON_STUB_EQUALITY),
    error_handling: Some(&PYTHON_ERROR_HANDLING),
    pattern_wrappers: &["module"],
    expression_wrappers: &["expression_statement"],
    module_scopes: &["module"],
    type_scopes_are_boundaries: true,
    route_candidates: Some(&[
        "function_definition",
        "class_definition",
        "call",
        "assignment",
        "delete_statement",
        "augmented_assignment",
    ]),
    module_export_enter: &[
        "function_definition",
        "class_definition",
        "lambda",
        "assignment",
        "augmented_assignment",
        "delete_statement",
        "import_statement",
        "import_from_statement",
        "for_statement",
        "named_expression",
        "as_pattern",
    ],
    signature_bodies: &["block"],
    doc_wrappers: &["decorated_definition"],
    name_parents: &["assignment"],
    decorator_kinds: &["decorator"],
    decorator_containers: &["decorated_definition"],
    type_wrappers: &["generic_type", "subscript"],
    qualified_type_refs: &["attribute"],
    simple_type_refs: &["identifier"],
    assignment_parents: &["assignment", "augmented_assignment"],
    metrics: Some(&PYTHON_METRICS),
    bindings: Some(&PYTHON_BINDINGS),
    value_position: Some(&PYTHON_VALUE_POSITION),
    ..SyntaxGrammarSpec::DEFAULT
};
