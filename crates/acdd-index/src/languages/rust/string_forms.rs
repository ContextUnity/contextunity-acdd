//! Rust string-literal forms for AST literal decoding.

use crate::languages::types::StringLiteralSpec;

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
};
