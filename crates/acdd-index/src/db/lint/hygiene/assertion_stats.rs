//! Assertion and skip-marker counting over test source text.

#[derive(Default)]
pub(super) struct AssertionStats {
    pub(super) total: usize,
    pub(super) strict: usize,
    pub(super) skips: usize,
    pub(super) line: Option<usize>,
}

const SKIP_TOKENS: &[&str] = &["@pytest.mark.skip", "@unittest.skip", ".skip(", "t.Skip("];
const STRICT_ASSERT_TOKENS: &[&str] = &[
    "assert_eq!",
    "assert_ne!",
    "assert_matches!",
    "debug_assert_eq!",
    "debug_assert_ne!",
    "assertEqual",
    "assertNotEqual",
    "toEqual(",
    "toStrictEqual(",
    "toBe(",
    "require.Equal",
    "assert.Equal",
];
const ASSERT_TOKENS: &[&str] = &[
    "assert!",
    "debug_assert!",
    "expect(",
    "assertTrue",
    "assertFalse",
    "assertRaises",
    "self.assert",
    "pytest.raises",
    "assert ",
    "assert.",
    "require.",
    "t.Error",
    "t.Fatal",
    "should.",
];

impl AssertionStats {
    /// Adds `times` copies of the assertion counts of `other`.
    pub(super) fn add_scaled(&mut self, other: &Self, times: usize) {
        self.total += other.total * times;
        self.strict += other.strict * times;
    }

    pub(super) fn from_source(src: &str) -> Self {
        let mut stats = Self::default();
        for (idx, raw) in src.lines().enumerate() {
            let line_no = idx + 1;
            let trimmed = raw.trim();
            if trimmed.is_empty()
                || ["//", "#", "/*", "*", "--"]
                    .iter()
                    .any(|p| trimmed.starts_with(p))
            {
                if trimmed.starts_with("#[ignore") {
                    stats.skips += 1;
                    stats.line.get_or_insert(line_no);
                }
                continue;
            }
            if SKIP_TOKENS.iter().any(|t| trimmed.contains(t)) {
                stats.skips += 1;
                stats.line.get_or_insert(line_no);
            }
            let is_strict = STRICT_ASSERT_TOKENS.iter().any(|t| trimmed.contains(t));
            if is_strict {
                stats.strict += 1;
                stats.line.get_or_insert(line_no);
            }
            if is_strict || ASSERT_TOKENS.iter().any(|t| trimmed.contains(t)) {
                stats.total += 1;
                stats.line.get_or_insert(line_no);
            }
        }
        stats
    }
}
