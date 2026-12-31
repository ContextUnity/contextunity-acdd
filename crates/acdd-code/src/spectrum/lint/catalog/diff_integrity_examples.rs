//! Examples of the diff-scoped integrity rules: assertions weakened and suppressions added against a baseline revision.

use super::fixtures::{fixture_file, multi_fixture, single_fixture};
use crate::lint_contract::RuleExampleFixture;

type Fixtures = [Vec<RuleExampleFixture>; 3];

/// A fixture whose current `files` are compared with `baseline` files at the same paths.
fn diff_fixture<const N: usize>(
    name: &str,
    baseline: [(&str, String); N],
    current: [(&str, String); N],
) -> RuleExampleFixture {
    let files =
        |pairs: [(&str, String); N]| pairs.iter().map(|(p, c)| fixture_file(p, c)).collect();
    RuleExampleFixture {
        baseline_files: files(baseline),
        ..multi_fixture(name, files(current))
    }
}

#[rustfmt::skip]
pub(crate) fn weakened_assertion() -> Fixtures {
    let head = "import unittest\nfrom app.core import compute\n\nclass CoreTest(unittest.TestCase):\n    def test_compute(self):\n";
    let py = |prod: &str, asserts: &str| [
        ("app/core.py", format!("def compute(x):\n    return {prod}\n")),
        ("tests/test_core.py", format!("{head}{asserts}")),
    ];
    let rs = |prod: &str, asserts: &str| [
        ("src/lib.rs", format!("pub fn double(x: u32) -> u32 {{\n    {prod}\n}}\n")),
        ("tests/double.rs", format!("use app::double;\n\n#[test]\nfn doubles() {{\n{asserts}}}\n")),
    ];
    let strict = "        self.assertEqual(compute(1), 2)\n        self.assertEqual(compute(2), 3)\n";
    let relaxed = "        self.assertTrue(compute(1))\n";
    let reexpected = "        self.assertEqual(compute(1), 3)\n        self.assertEqual(compute(2), 4)\n";
    let rs_strict = "    assert_eq!(double(2), 4);\n    assert_eq!(double(3), 6);\n";
    let mut moved = py("x + 1 + 0", strict);
    moved[1].0 = "tests/test_core_moved.py";
    [
        vec![
            diff_fixture("python_strict_to_presence", py("x + 1", strict), py("x + 1 + 0", relaxed)),
            diff_fixture("rust_strict_to_presence", rs("x * 2", rs_strict), rs("x + x", "    assert!(double(2) > 0);\n")),
            diff_fixture("python_relaxed_test_only_diff", py("x + 1", strict), py("x + 1", relaxed)),
        ],
        vec![
            diff_fixture("unchanged_strict_assertions", py("x + 1", strict), py("x + 1 + 0", strict)),
            diff_fixture("rust_unchanged_strict_assertions", rs("x * 2", rs_strict), rs("x + x", rs_strict)),
            diff_fixture("expected_literals_replaced", py("x + 1", strict), py("x + 1", reexpected)),
            diff_fixture("test_moved_to_another_file", py("x + 1", strict), moved),
        ],
        vec![single_fixture("no_baseline_revision", "tests/test_core.py", &py("x + 1", relaxed)[1].1)],
    ]
}

#[rustfmt::skip]
pub(crate) fn suppression_growth() -> Fixtures {
    let py = |tail: &str| [("app/util.py", format!("def load(path):\n    return open(path).read(){tail}\n"))];
    let rs = |attr: &str| [("src/lib.rs", format!("{attr}pub fn answer() -> u32 {{\n    42\n}}\n"))];
    let noqa = "  # noqa: SIM115";
    [
        vec![
            diff_fixture("python_noqa_added", py(""), py(noqa)),
            diff_fixture("rust_allow_added", rs(""), rs("#[allow(dead_code)]\n")),
        ],
        vec![
            diff_fixture("python_noqa_with_reason", py(""), py("  # noqa: SIM115 -- the caller closes the file")),
            diff_fixture("rust_expect_with_reason", rs(""), rs("#[expect(dead_code, reason = \"used by the plugin loader\")]\n")),
            diff_fixture("python_noqa_unchanged", py(noqa), py(noqa)),
        ],
        vec![single_fixture("no_baseline_revision", "app/util.py", &py(noqa)[0].1)],
    ]
}
