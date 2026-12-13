//! Rust string-literal forms and string-test calls, operators, and match arms.

use crate::languages::types::{StringLiteralSpec, StringTestSpec};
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
};
