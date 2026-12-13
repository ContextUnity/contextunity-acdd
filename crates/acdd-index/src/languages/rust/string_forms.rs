//! Rust string-literal forms, string-test calls, operators, and match arms, and error-to-text conversions.

use crate::languages::types::{ErrorBindingSpec, ErrorTextSpec, StringLiteralSpec, StringTestSpec};
use crate::models::string_test_facts::StringTestForm::{Contains, Equals, Prefix, Suffix};

pub(super) static LITERALS: StringLiteralSpec = StringLiteralSpec {
    kinds: &["string_literal", "raw_string_literal"],
    content: &["string_content"],
    escapes: &["escape_sequence"],
    interpolations: &[],
    raw_prefixes: "r",
    byte_prefixes: "b",
    octal_escapes: false,
    continuation_skips_indent: true,
    bell_escape: false,
    utf16_surrogates: false,
    identity_unknown_escapes: false,
    concat: None,
    raw_tag: None,
    doc_statements: &[],
    doc_groups: &[],
    doc_attribute: Some(("attribute", "doc")),
};

pub(super) static TESTS: StringTestSpec = StringTestSpec {
    call: "call_expression",
    callee_field: "function",
    args_field: "arguments",
    member: "field_expression",
    member_name_field: "field",
    methods: &[
        ("starts_with", Prefix),
        ("ends_with", Suffix),
        ("contains", Contains),
        ("eq", Equals),
    ],
    comparisons: &["binary_expression"],
    operators: &[("==", Equals), ("!=", Equals)],
    arm: Some(("match_arm", "pattern")),
    arm_subject: Some(("match_expression", "value")),
    errors: Some(&ERRORS),
};

/// `Err(error)` patterns bind errors; `error.to_string()` renders one.
pub(super) static ERRORS: ErrorTextSpec = ErrorTextSpec {
    name_kind: "identifier",
    groups: &["parenthesized_expression"],
    bindings: &[ErrorBindingSpec {
        kind: "tuple_struct_pattern",
        parent: None,
        name_kind: "identifier",
        tag: Some(("type", "Err")),
        after: "(",
    }],
    methods: &["to_string"],
    functions: &[],
    properties: &[],
};
