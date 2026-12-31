//! Path syntax for expressions of unknown or mixed language, and lookup of a language's syntax.

use super::type_syntax::{TypeSyntax, DOTTED};
use std::borrow::Cow;

/// Path syntax for `language`; dotted when the language is unknown or declares none.
pub fn syntax_for_language(language: &str) -> &'static TypeSyntax {
    crate::languages::by_id(language).map_or(&DOTTED, |profile| profile.type_syntax())
}

/// Path syntax of the language that owns source file `path`; dotted when the file has no profile.
pub fn syntax_for_file(path: &str) -> &'static TypeSyntax {
    crate::languages::for_path(std::path::Path::new(path))
        .map_or(&DOTTED, |profile| profile.type_syntax())
}

/// Every distinct compiled path separator, for expressions of unknown or mixed language.
pub fn path_separators() -> &'static [&'static str] {
    static ALL: std::sync::OnceLock<Vec<&'static str>> = std::sync::OnceLock::new();
    ALL.get_or_init(|| {
        let mut all: Vec<_> = crate::languages::profiles()
            .map(|profile| profile.type_syntax().separator)
            .chain([DOTTED.separator])
            .filter(|separator| !separator.is_empty())
            .collect();
        all.sort_unstable();
        all.dedup();
        all
    })
}

/// Dotted lookup form of `expression` under every compiled profile's separator, for text whose
/// language is not known (documentation claims, imports of any language).
pub fn dotted_any(expression: &str) -> Cow<'_, str> {
    path_separators()
        .iter()
        .filter(|separator| **separator != DOTTED.separator && expression.contains(**separator))
        .fold(Cow::Borrowed(expression), |acc, separator| {
            Cow::Owned(acc.replace(separator, "."))
        })
}

/// Splits at the last separator of any compiled profile into owner path and member.
pub fn split_last_any(expression: &str) -> Option<(&str, &str)> {
    path_separators()
        .iter()
        .filter_map(|separator| expression.rfind(separator).map(|at| (at, separator.len())))
        .max_by_key(|&(at, _)| at)
        .map(|(at, width)| (&expression[..at], &expression[at + width..]))
}

/// Last segment of an expression of unknown or mixed language.
pub fn last_any(expression: &str) -> &str {
    path_separators()
        .iter()
        .filter_map(|separator| {
            expression
                .rfind(separator)
                .map(|at| &expression[at + separator.len()..])
        })
        .min_by_key(|tail| tail.len())
        .unwrap_or(expression)
}

/// First segment of an expression of unknown or mixed language.
pub fn head_any(expression: &str) -> &str {
    path_separators()
        .iter()
        .filter_map(|separator| expression.find(separator).map(|at| &expression[..at]))
        .min_by_key(|head| head.len())
        .unwrap_or(expression)
}
