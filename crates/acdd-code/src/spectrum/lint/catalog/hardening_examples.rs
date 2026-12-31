//! Pass/fail/skip eval fixtures for the T8 hardening rules (`signature_homonym`, `extracted_state_carrier`, `invariant_without_test_reach`).

use super::fixtures::{fixture_file, multi_fixture, single_fixture};
use crate::lint_contract::{ArchitectureConfig, BuiltinRuleId, RuleExampleFixture, RuleOption};

#[rustfmt::skip]
pub(crate) fn signature_homonym() -> [Vec<RuleExampleFixture>; 3] {
    let pair = |name, a: (&str, &str), b: (&str, &str)| multi_fixture(name, vec![fixture_file(a.0, a.1), fixture_file(b.0, b.1)]);
    [
        vec![
            pair("py_dup", ("app/a.py", "def compute(a, b):\n    return a + b\n"), ("app/b.py", "def compute(a, b):\n    return a * b\n")),
            pair("rs_dup", ("src/a.rs", "pub fn compute(a: i32, b: i32) -> i32 { a + b }\n"), ("src/b.rs", "pub fn compute(a: i32, b: i32) -> i32 { a * b }\n")),
        ],
        vec![
            pair("distinct_names", ("app/a.py", "def add(a, b):\n    return a + b\n"), ("app/b.py", "def mul(a, b):\n    return a * b\n")),
            pair("distinct_params", ("app/a.py", "def compute(a, b):\n    return a + b\n"), ("app/b.py", "def compute(a, b, c):\n    return a + b + c\n")),
            pair("test_files_excluded", ("tests/test_a.py", "def helper(a, b):\n    return a + b\n"), ("tests/test_b.py", "def helper(a, b):\n    return a * b\n")),
        ],
        vec![
            single_fixture("methods_excluded", "src/a.rs", "pub struct A;\nimpl A { pub fn run(&self, x: i32) -> i32 { x } }\n"),
            pair("trait_impl_excluded", ("src/a.rs", "pub trait Run { fn run(&self, x: i32) -> i32; }\npub struct A;\nimpl Run for A { fn run(&self, x: i32) -> i32 { x } }\n"), ("src/b.rs", "pub trait Run { fn run(&self, x: i32) -> i32; }\npub struct B;\nimpl Run for B { fn run(&self, x: i32) -> i32 { x } }\n")),
            pair("pep562_getattr_excluded", ("app/a.py", "def __getattr__(name):\n    return name\n"), ("app/b.py", "def __getattr__(name):\n    return name\n")),
            pair("pep562_dir_excluded", ("app/a.py", "def __dir__():\n    return []\n"), ("app/b.py", "def __dir__():\n    return []\n")),
        ],
    ]
}

fn complex_caller(branches: usize, call_expr: Option<&str>) -> String {
    let body = "    if a:\n        total += 1\n".repeat(branches);
    let mut s = format!("def process(a, b, c, d, e):\n    total = 0\n{body}");
    if let Some(expr) = call_expr {
        s.push_str(&format!("    total += {expr}\n"));
    }
    s.push_str("    return total\n");
    s
}

#[rustfmt::skip]
pub(crate) fn extracted_state_carrier(arch: &ArchitectureConfig) -> [Vec<RuleExampleFixture>; 3] {
    let min_params = arch.settings.rule(BuiltinRuleId::DesignDepthExtractedStateCarrier).limit(RuleOption::MinParams).max(1);
    let cc_rule = arch.settings.rule(BuiltinRuleId::SyntaxCognitiveComplexityExceeded);
    let ceiling = cc_rule.count(RuleOption::MaxCognitiveComplexityCeiling).unwrap_or_else(|| cc_rule.limit(RuleOption::MaxCognitiveComplexity));
    let plist = (0..min_params).map(|i| format!("p{i}")).collect::<Vec<_>>().join(", ");
    let non_recv_n = min_params.saturating_sub(1);
    let rlist = (0..non_recv_n).map(|i| format!("p{i}")).collect::<Vec<_>>().join(", ");
    let rargs = (0..non_recv_n).map(|_| "a").collect::<Vec<_>>().join(", ");
    let base_code = complex_caller(ceiling + 2, None);
    let method_base = format!("class S:\n{}", complex_caller(ceiling + 2, None).lines().map(|l| format!("    {l}\n")).collect::<String>().replace("def process(", "def process(self, "));
    let method_curr = format!("class S:\n    def _step(self, {rlist}):\n        return p0\n{}", complex_caller(ceiling.saturating_sub(1), Some(&format!("self._step({rargs})"))).lines().map(|l| format!("    {l}\n")).collect::<String>().replace("def process(", "def process(self, "));
    let mk = |name: &str, path: &str, code: String, base: String| RuleExampleFixture {
        name: Some(name.to_owned()),
        files: vec![fixture_file(path, &code)],
        baseline_files: vec![fixture_file(path, &base)],
        ..RuleExampleFixture::default()
    };
    let call = format!("_step({plist})");
    [
        vec![mk("state_carrier_across_ceiling", "app/work.py", format!("def _step({plist}):\n    return p0\n\n{}", complex_caller(ceiling.saturating_sub(1), Some(&call))), base_code.clone())],
        vec![
            mk("caller_stays_above_ceiling", "app/work.py", format!("def _step({plist}):\n    return p0\n\n{}", complex_caller(ceiling + 1, Some(&call))), base_code.clone()),
            mk("receiver_plus_min_minus_one_below_min_params", "app/work.py", method_curr, method_base),
        ],
        vec![mk("test_file_excluded", "tests/test_work.py", format!("def _step({plist}):\n    return p0\n\n{}", complex_caller(ceiling.saturating_sub(1), Some(&call))), base_code)],
    ]
}

#[rustfmt::skip]
pub(crate) fn invariant_without_test_reach() -> [Vec<RuleExampleFixture>; 3] {
    let doc = |path, inv| fixture_file(path, &format!("# Arch\n\n- {inv}: [`target`](../app/mod.py)\n"));
    let target = fixture_file("app/mod.py", "def mid():\n    return target()\n\ndef target():\n    return 1\n");
    [
        vec![multi_fixture("unreached_invariant", vec![doc("docs/arch.md", "INV-UNREACHED"), target.clone()])],
        vec![
            multi_fixture("direct_test_reach", vec![doc("docs/arch.md", "INV-DIRECT"), target.clone(), fixture_file("tests/test_mod.py", "from app.mod import target\n\ndef test_direct():\n    assert target() == 1\n")]),
            multi_fixture("transitive_test_reach", vec![doc("docs/arch.md", "INV-TRANSITIVE"), target.clone(), fixture_file("tests/test_mod.py", "from app.mod import mid\n\ndef test_transitive():\n    assert mid() == 1\n")]),
            multi_fixture("acdd_rule_enforced", vec![fixture_file("docs/arch.md", "# Arch\n\n- INV-RULE: [`target`](../app/mod.py)\n\n```acdd-rule\nid: INV-RULE-CHECK\ninvariant: INV-RULE\nseverity: warn\nkind: forbid_dependency\nfrom:\n  paths: [app/]\nto:\n  paths: [none/]\n```\n"), target.clone()]),
        ],
        vec![multi_fixture("archived_doc_excluded", vec![doc("docs/archive/old.md", "INV-ARCHIVED"), target])],
    ]
}

#[rustfmt::skip]
pub(crate) fn intra_crate_type_homonym() -> [Vec<RuleExampleFixture>; 3] {
    let django = fixture_file("pyproject.toml", "[project]\nname = 'ev'\ndependencies = ['django>=5']\n");
    [
        vec![multi_fixture("unproven_command_homonym", vec![django.clone(), fixture_file("app/a.py", "class Command:\n    pass\n"), fixture_file("app/b.py", "class Command:\n    pass\n")])],
        vec![multi_fixture("proven_django_migration", vec![django, fixture_file("app/m1.py", "from django.db.migrations import Migration as DM\nclass Migration(DM):\n    pass\n"), fixture_file("app/m2.py", "from django.db.migrations import Migration as DM\nclass Migration(DM):\n    pass\n")])],
        vec![multi_fixture("test_types_excluded", vec![fixture_file("tests/a.py", "class Helper:\n    pass\n"), fixture_file("tests/b.py", "class Helper:\n    pass\n")])],
    ]
}

#[rustfmt::skip]
pub(crate) fn field_leak_conventions() -> [Vec<RuleExampleFixture>; 3] {
    let django = fixture_file("pyproject.toml", "[project]\nname = 'ev'\ndependencies = ['django>=5']\n");
    [
        vec![multi_fixture("plain_class_leak", vec![django.clone(), fixture_file("app/plain.py", "class Account:\n    total: int = 0\ndef bump(b: Account):\n    b.total = 1\n")])],
        vec![multi_fixture("django_abstract_model_carrier", vec![django, fixture_file("app/models.py", "from django.db import models as dm\nclass Base(dm.Model):\n    pass\nclass Row(Base):\n    total: int = 0\ndef bump(r: Row):\n    r.total = 1\n")])],
        vec![],
    ]
}
