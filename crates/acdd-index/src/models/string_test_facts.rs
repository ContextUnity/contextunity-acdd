//! Per-callable string-test facts: each test of a string against a decoded literal.

use serde::{Deserialize, Serialize};

/// How a string is tested against a literal.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum StringTestForm {
    Prefix,
    Suffix,
    Contains,
    Equals,
}

/// One test of a string against a decoded literal.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct StringTest {
    pub form: StringTestForm,
    pub literal: String,
    /// The tested string is an error rendered as text.
    #[serde(default)]
    pub error_text: bool,
}

impl StringTest {
    /// Records whether the tested string is an error rendered as text.
    pub(crate) fn set_error_text(&mut self, error_text: bool) {
        self.error_text = error_text;
    }
}

/// String tests of one callable: the true test counts plus a bounded sample of the tests.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct StringTests {
    pub count: usize,
    /// How many of the `count` tests are of rendered error text.
    #[serde(default)]
    pub error_texts: usize,
    pub tests: Vec<StringTest>,
}

impl StringTests {
    /// Counts `test` and stores it while fewer than `RuleDecl::MAX_STORED_STRING_TESTS` are stored.
    pub(crate) fn push(&mut self, test: StringTest) {
        self.count += 1;
        self.error_texts += usize::from(test.error_text);
        if self.tests.len() < acdd_core::lint::RuleDecl::MAX_STORED_STRING_TESTS {
            self.tests.push(test);
        }
    }

    /// Marks the tests at the sorted, distinct `ordinals` as testing rendered error text.
    pub(crate) fn mark_error_texts(&mut self, ordinals: &[usize]) {
        self.error_texts = ordinals.len();
        for (ordinal, test) in self.tests.iter_mut().enumerate() {
            test.set_error_text(ordinals.binary_search(&ordinal).is_ok());
        }
    }
}
