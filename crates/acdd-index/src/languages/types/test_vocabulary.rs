//! Profile-declared test-source vocabulary consumed by the weakened-assertion lint.

/// Source tokens that identify assertions, skipped tests, and comments in one language's test code.
#[derive(Debug, Clone, Copy)]
pub struct TestVocabulary {
    /// Line prefixes that make a trimmed line a comment.
    pub comment_prefixes: &'static [&'static str],
    /// Line prefixes that mark a skipped or ignored test only at the start of a trimmed line.
    pub skip_prefixes: &'static [&'static str],
    /// Substrings that mark a skipped or ignored test on a code line.
    pub skip_markers: &'static [&'static str],
    /// Substrings of assertions that compare exact values.
    pub strict_assertions: &'static [&'static str],
    /// Substrings of every other assertion form.
    pub assertions: &'static [&'static str],
    /// Keyword introducing a callable definition, so a definition is not counted as a call.
    pub callable_keyword: &'static str,
}

/// The `//`, `/*`, and `*` comment forms shared by C-family grammars.
pub const C_STYLE_COMMENTS: &[&str] = &["//", "/*", "*"];
