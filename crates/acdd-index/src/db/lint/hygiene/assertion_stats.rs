//! Assertion and skip-marker counting over test source text, using the file language's declared vocabulary.

use crate::languages::types::TestVocabulary;

#[derive(Default)]
pub(super) struct AssertionStats {
    pub(super) total: usize,
    pub(super) strict: usize,
    pub(super) skips: usize,
    pub(super) line: Option<usize>,
}

impl AssertionStats {
    /// Adds `times` copies of the assertion counts of `other`.
    pub(super) fn add_scaled(&mut self, other: &Self, times: usize) {
        self.total += other.total * times;
        self.strict += other.strict * times;
    }

    pub(super) fn from_source(src: &str, vocabulary: &TestVocabulary) -> Self {
        let mut stats = Self::default();
        let has = |line: &str, tokens: &[&str]| tokens.iter().any(|t| line.contains(t));
        for (idx, raw) in src.lines().enumerate() {
            let line_no = idx + 1;
            let trimmed = raw.trim();
            if trimmed.is_empty()
                || vocabulary
                    .comment_prefixes
                    .iter()
                    .any(|prefix| trimmed.starts_with(prefix))
            {
                continue;
            }
            if vocabulary
                .skip_prefixes
                .iter()
                .any(|prefix| trimmed.starts_with(prefix))
                || has(trimmed, vocabulary.skip_markers)
            {
                stats.skips += 1;
                stats.line.get_or_insert(line_no);
            }
            let is_strict = has(trimmed, vocabulary.strict_assertions);
            stats.strict += usize::from(is_strict);
            if is_strict || has(trimmed, vocabulary.assertions) {
                stats.total += 1;
                stats.line.get_or_insert(line_no);
            }
        }
        stats
    }
}

#[cfg(test)]
mod tests {
    use super::AssertionStats;

    fn vocabulary_for(path: &str) -> Option<&'static crate::languages::types::TestVocabulary> {
        crate::languages::for_path(std::path::Path::new(path))?.test_vocabulary()
    }

    #[test]
    fn counts_follow_the_declared_language_vocabulary() {
        for (path, source, expected) in [
            (
                "t.rs",
                "#[ignore]\nlet sample = \"#[ignore]\";\nassert_eq!(1, 1);\nassert!(x);\n// assert!(y);",
                (2, 1, 1),
            ),
            (
                "t.py",
                "@pytest.mark.skip\nself.assertEqual(a, b)\n# assert x\nassert y",
                (2, 1, 1),
            ),
            (
                "t.ts",
                "it.skip('x', f);\nexpect(a).toBe(1);\n// expect(b)",
                (1, 1, 1),
            ),
            (
                "t.go",
                "t.Skip(\"x\")\nassert.Equal(t, 1, 1)\nt.Fatal(err)",
                (2, 1, 1),
            ),
            (
                "T.java",
                "@Disabled\nassertEquals(1, 1);\nassertTrue(x);",
                (2, 1, 1),
            ),
        ] {
            // A language whose feature is not compiled has no profile, hence no vocabulary.
            let Some(vocabulary) = vocabulary_for(path) else {
                continue;
            };
            let stats = AssertionStats::from_source(source, vocabulary);
            assert_eq!((stats.total, stats.strict, stats.skips), expected, "{path}");
        }
        assert!(vocabulary_for("run.sh").is_none());
    }
}
