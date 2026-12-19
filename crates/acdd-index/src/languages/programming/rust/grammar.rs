//! Rust declarative syntax-grammar spec.

use super::{mutations, string_forms};
use crate::languages::types::{
    CallForm, DeclarationRole, ImportKind, SyntaxGrammarSpec, TestVocabulary, Visibility,
    C_STYLE_COMMENTS,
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

pub(super) static TEST_VOCABULARY: TestVocabulary = TestVocabulary {
    comment_prefixes: C_STYLE_COMMENTS,
    skip_prefixes: &["#[ignore"],
    skip_markers: &[],
    strict_assertions: &[
        "assert_eq!",
        "assert_ne!",
        "assert_matches!",
        "debug_assert_eq!",
        "debug_assert_ne!",
    ],
    assertions: &["assert!", "debug_assert!"],
    callable_keyword: "fn",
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
        "array_expression",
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
