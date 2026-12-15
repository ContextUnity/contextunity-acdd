//! Python string-literal forms for AST literal decoding.

use crate::languages::types::StringLiteralSpec;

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
};
