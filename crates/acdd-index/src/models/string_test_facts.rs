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
}

/// String tests of one callable: the true test count plus a bounded sample of the tests.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct StringTests {
    pub count: usize,
    pub tests: Vec<StringTest>,
}

impl StringTests {
    /// Counts `test` and stores it while fewer than `RuleDecl::MAX_STORED_STRING_TESTS` are stored.
    pub(crate) fn push(&mut self, test: StringTest) {
        self.count += 1;
        if self.tests.len() < acdd_core::lint::RuleDecl::MAX_STORED_STRING_TESTS {
            self.tests.push(test);
        }
    }
}
