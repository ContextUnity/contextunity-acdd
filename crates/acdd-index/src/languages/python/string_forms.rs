//! Python string-literal forms, string-test calls and operators (match arms undeclared), and error-to-text conversions.

use crate::languages::types::{ErrorBindingSpec, ErrorTextSpec, StringLiteralSpec, StringTestSpec};
use crate::models::string_test_facts::StringTestForm::{Contains, Equals, Prefix, Suffix};

pub(super) static LITERALS: StringLiteralSpec = StringLiteralSpec {
    kinds: &["string"],
    content: &["string_content"],
    escapes: &[],
    interpolations: &["interpolation"],
    raw_prefixes: "rR",
    byte_prefixes: "bB",
    octal_escapes: true,
    continuation_skips_indent: false,
    bell_escape: true,
    utf16_surrogates: false,
    identity_unknown_escapes: false,
    concat: Some("concatenated_string"),
    raw_tag: None,
    doc_statements: &["expression_statement"],
    doc_groups: &["parenthesized_expression"],
    doc_attribute: None,
};

pub(super) static TESTS: StringTestSpec = StringTestSpec {
    call: "call",
    callee_field: "function",
    args_field: "arguments",
    member: "attribute",
    member_name_field: "attribute",
    methods: &[("startswith", Prefix), ("endswith", Suffix)],
    comparisons: &["comparison_operator"],
    operators: &[
        ("==", Equals),
        ("!=", Equals),
        ("in", Contains),
        ("not in", Contains),
    ],
    arm: None,
    arm_subject: None,
    errors: Some(&ERRORS),
};

/// `except Type as error` binds an error; `str(error)` and `repr(error)` render one.
pub(super) static ERRORS: ErrorTextSpec = ErrorTextSpec {
    name_kind: "identifier",
    groups: &["parenthesized_expression"],
    bindings: &[ErrorBindingSpec {
        kind: "as_pattern",
        parent: Some("except_clause"),
        name_kind: "as_pattern_target",
        tag: None,
        after: "as",
    }],
    methods: &[],
    functions: &["str", "repr"],
    properties: &[],
};
