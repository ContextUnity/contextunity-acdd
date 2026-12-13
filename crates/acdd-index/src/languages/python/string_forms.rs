//! Python string-literal forms and string-test calls and operators (match arms undeclared).

use crate::languages::types::{StringLiteralSpec, StringTestSpec};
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
};
