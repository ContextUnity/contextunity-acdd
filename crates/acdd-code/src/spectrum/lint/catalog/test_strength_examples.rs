//! Pass/fail eval fixtures for `syntax.test_strength` in Rust and Python.

use super::fixtures::single_fixture;
use crate::lint_contract::RuleExampleFixture;

pub(crate) fn test_strength() -> [Vec<RuleExampleFixture>; 3] {
    [
        vec![
            single_fixture("rust_presence_only", "tests/sample.rs", "fn run() -> Result<i32, ()> { Ok(1) }\n#[test]\nfn checks_ok_only() {\n    let res = run();\n    assert!(res.is_ok());\n}\n"),
            single_fixture("rust_no_assertion", "tests/sample.rs", "fn run() -> i32 { 1 }\n#[test]\nfn calls_without_assert() {\n    let _ = run();\n}\n"),
            single_fixture("rust_sleep_in_test", "tests/sample.rs", "#[test]\nfn waits_with_sleep() {\n    std::thread::sleep(std::time::Duration::from_millis(10));\n    assert_eq!(1, 1);\n}\n"),
            single_fixture("rust_sleep_in_match_arm", "tests/sample.rs", "#[test]\nfn sleeps_in_match() {\n    match Some(1) {\n        Some(_) => std::thread::sleep(std::time::Duration::from_millis(10)),\n        None => {}\n    }\n    assert_eq!(1, 1);\n}\n"),
            single_fixture("rust_sleep_in_helper", "tests/sample.rs", "fn wait_a_bit() {\n    std::thread::sleep(std::time::Duration::from_millis(10));\n}\n#[test]\nfn calls_sleeping_helper_a() {\n    wait_a_bit();\n    assert_eq!(1, 1);\n}\n#[test]\nfn calls_sleeping_helper_b() {\n    wait_a_bit();\n    assert_eq!(2, 2);\n}\n"),
            single_fixture("python_presence_only", "tests/test_sample.py", "import unittest\nclass SampleTest(unittest.TestCase):\n    def test_presence_only(self):\n        self.assertIsNotNone(1)\n"),
            single_fixture("python_no_assertion", "tests/test_sample.py", "def test_empty():\n    x = 1\n    return x\n"),
            single_fixture("python_sleep_in_test", "tests/test_sample.py", "import time\ndef test_sleeps():\n    time.sleep(0.01)\n    assert 1 == 1\n"),
            single_fixture("python_prod_assert_valid", "tests/test_sample.py", "def assert_valid(x):\n    return x\ndef test_calls_prod():\n    assert_valid(1)\n"),
            single_fixture("python_empty_local_assert_helper", "tests/test_sample.py", "def _assert_ok():\n    pass\ndef test_empty_helper():\n    _assert_ok()\n"),
            single_fixture("python_mock_call_only", "tests/test_sample.py", "def test_hook(hook):\n    hook.assert_called()\n"),
            single_fixture("python_raises_other_error", "tests/test_sample.py", "def check(x):\n    if x != 1:\n        raise ValueError(x)\ndef test_checked():\n    check(1)\n"),
            single_fixture("ts_bare_expect", "tests/sample.test.ts", "import { test } from \"node:test\";\ntest(\"bare\", () => {\n  expect(1);\n});\n"),
        ],
        vec![
            single_fixture("rust_presence_plus_value", "tests/sample.rs", "fn run() -> Result<i32, ()> { Ok(1) }\n#[test]\nfn checks_ok_and_value() {\n    let res = run();\n    assert!(res.is_ok());\n    assert_eq!(res.unwrap(), 1);\n}\n"),
            single_fixture("rust_helper_value_assertion", "tests/sample.rs", "fn check_value(v: i32) { assert_eq!(v, 1); }\n#[test]\nfn asserts_via_helper() {\n    check_value(1);\n}\n"),
            single_fixture("rust_sleep_in_polling_loop", "tests/sample.rs", "#[test]\nfn polls_until_ready() {\n    let mut ready = false;\n    for _ in 0..3 {\n        ready = true;\n        if ready { break; }\n        std::thread::sleep(std::time::Duration::from_millis(1));\n    }\n    assert_eq!(ready, true);\n}\n"),
            single_fixture("rust_local_bool_named_like_predicate", "tests/sample.rs", "#[test]\nfn checks_local_bool() {\n    let is_ok = std::process::id() > 0;\n    assert!(is_ok);\n}\n"),
            single_fixture("rust_should_panic", "tests/sample.rs", "#[test]\n#[should_panic]\nfn expects_panic() {\n    panic!(\"boom\");\n}\n"),
            single_fixture("rust_production_sleep_ignored", "src/lib.rs", "pub fn retry() {\n    std::thread::sleep(std::time::Duration::from_millis(1));\n}\n"),
            single_fixture("python_presence_plus_value", "tests/test_sample.py", "import unittest\nclass SampleTest(unittest.TestCase):\n    def test_value(self):\n        self.assertIsNotNone(1)\n        self.assertEqual(1, 1)\n"),
            single_fixture("python_mock_and_local_arg", "tests/test_sample.py", "def make_order():\n    return 1\ndef test_mock(mock):\n    mock.assert_called_once_with(make_order())\n    mock.assert_not_called()\n    mock.assert_has_calls([])\n"),
            single_fixture("python_django_assert", "tests/test_sample.py", "import unittest\nclass ViewTest(unittest.TestCase):\n    def test_page(self):\n        self.assertContains(None, \"ok\")\n"),
            single_fixture("python_helper_raises_assertion_error", "tests/test_sample.py", "def check(x):\n    if x != 1:\n        raise AssertionError(x)\ndef test_checked():\n    check(1)\n"),
            single_fixture("ts_fluent_expect_chain", "tests/sample.test.ts", "import { test } from \"node:test\";\ntest(\"fluent\", () => {\n  expect(1).toBeVisible();\n  expect(1).not.toBeVisible();\n});\n"),
        ],
        Vec::new(),
    ]
}
