//! Settings-aware `fail` / `pass` / `skip` examples of the embedded built-in rules, built only when `acdd lint eval` runs.

use super::fixtures::{fixture_file, multi_fixture, single_fixture};
use crate::db::lint::heuristics::examples as heuristic;
use acdd_core::lint::{
    ArchitectureConfig, BuiltinRuleId, ResolvedRule, RuleExampleFixture, RuleExamples, RuleOption,
};
use std::ops::RangeInclusive;

type Fixtures = [Vec<RuleExampleFixture>; 3];

/// Largest option value the generated fixtures demonstrate.
const MAX_GENERATED: usize = 64;

/// Whether `code` at `path` parses cleanly and declares a symbol `name`, answered by the evaluator's extractor.
pub(in crate::db::lint) type Declares<'a> = &'a dyn Fn(&str, &str, &str) -> bool;

/// Examples of built-in rule `id` generated for its resolved options; `None` when it has no embedded examples and
/// `Err(reason)` when an accepted option value leaves the range its examples can demonstrate.
pub(in crate::db::lint) fn embedded_examples(
    arch: &ArchitectureConfig,
    id: BuiltinRuleId,
    declares: Declares<'_>,
) -> Option<Result<RuleExamples, String>> {
    use BuiltinRuleId as R;
    let rule = arch.settings.rule(id);
    let literal_tests = || in_range(&rule, RuleOption::MinLiteralTests, 2..=3);
    let fixtures = match id {
        R::DesignDepthTangle => Ok(tangle()),
        R::DesignDepthShallowModule => {
            in_range(&rule, RuleOption::MinExternalFns, 1..=MAX_GENERATED).map(shallow_module)
        }
        R::DesignDepthWideDirectory => {
            in_range(&rule, RuleOption::MaxEntries, 1..=MAX_GENERATED).map(wide_directory)
        }
        R::DesignDepthFieldLeak => field_leak(rule.names(RuleOption::GuardedTypes), declares),
        R::DesignDepthPassThrough => {
            in_range(&rule, RuleOption::MaxLines, 3..=usize::MAX).map(|_| pass_through())
        }
        R::DesignDepthTestOnlyParam => Ok(test_only_param()),
        R::SyntaxCognitiveComplexityExceeded => Ok(cognitive_complexity(&rule)),
        R::SyntaxTextClassifier => literal_tests().map(|_| heuristic::text_classifier()),
        R::SyntaxErrorTextMatch => Ok(heuristic::error_text_match()),
        R::DuplicatesClassifierOverlap => literal_tests().map(|_| heuristic::classifier_overlap()),
        R::ArchLanguageHardcode => Ok(heuristic::language_hardcode()),
        _ => return None,
    };
    Some(fixtures.map(|[fail, pass, skip]| RuleExamples { fail, pass, skip }))
}

/// The resolved count of `option` when `range` holds it, otherwise the reason the examples do not apply.
fn in_range(
    rule: &ResolvedRule<'_>,
    option: RuleOption,
    range: RangeInclusive<usize>,
) -> Result<usize, String> {
    let value = rule.limit(option);
    if range.contains(&value) {
        return Ok(value);
    }
    let (low, high) = (range.start(), range.end());
    Err(format!(
        "'{option}' is {value}; the examples demonstrate {low}..={high}"
    ))
}

/// Python callable of cognitive complexity exactly `score`: a nested `if` chain plus flat `if`s.
fn python_callable_with_score(score: usize) -> String {
    let depth = (0..).take_while(|k| (k + 1) * (k + 2) / 2 <= score).count();
    let mut code = String::from("def complex_fn(items):\n    total = 0\n");
    code.push_str(&"    if items:\n        total += 1\n".repeat(score - depth * (depth + 1) / 2));
    for i in 0..depth {
        code.push_str(&format!("{}if items:\n", "    ".repeat(i + 1)));
    }
    code.push_str(&format!(
        "{}total += 1\n    return total\n",
        "    ".repeat(depth + 1)
    ));
    code
}

/// Unchanged-callable fixture: the same code as current file and in-memory baseline revision.
/// The baseline spells its path `./app/nested.py` so matching proves eval path normalization.
fn unchanged_callable_fixture(name: &str, score: usize) -> RuleExampleFixture {
    let code = python_callable_with_score(score);
    RuleExampleFixture {
        baseline_files: vec![fixture_file("./app/nested.py", &code)],
        ..single_fixture(name, "app/nested.py", &code)
    }
}

fn tangle() -> Fixtures {
    [
        vec![multi_fixture(
            "cross_module_cycle",
            vec![
                fixture_file(
                    "app/a.py",
                    "from app.b import ping_b\ndef ping_a():\n    return ping_b()\n",
                ),
                fixture_file(
                    "app/b.py",
                    "from app.a import ping_a\ndef ping_b():\n    return ping_a()\n",
                ),
            ],
        )],
        vec![multi_fixture(
            "acyclic_modules",
            vec![
                fixture_file(
                    "app/a.py",
                    "from app.b import helper\ndef entry():\n    return helper()\n",
                ),
                fixture_file("app/b.py", "def helper():\n    return 1\n"),
            ],
        )],
        vec![multi_fixture(
            "test_cycle_ignored",
            vec![
                fixture_file(
                    "tests/test_a.py",
                    "from tests.test_b import tb\ndef ta():\n    return tb()\n",
                ),
                fixture_file(
                    "tests/test_b.py",
                    "from tests.test_a import ta\ndef tb():\n    return ta()\n",
                ),
            ],
        )],
    ]
}

/// Shallow module of `limit + 1` externally called functions, the smallest count the rule reports.
fn shallow_module(limit: usize) -> Fixtures {
    let count = limit + 1;
    let shallow_fail_mod: String = (0..count)
        .map(|i| format!("def api_{i}():\n    return {i}\n"))
        .collect();
    let shallow_calls: String = (0..count)
        .map(|i| format!("    t += api_{i}()\n"))
        .collect();
    let shallow_imports: String = (0..count)
        .map(|i| format!("api_{i}"))
        .collect::<Vec<_>>()
        .join(", ");
    let shallow_caller = format!("from app.shallow import {shallow_imports}\ndef use_all():\n    t = 0\n{shallow_calls}    return t\n");
    [vec![multi_fixture("many_external_fns", vec![
                fixture_file("app/shallow.py", &shallow_fail_mod),
                fixture_file("app/consumer.py", &shallow_caller),
            ])],
            vec![multi_fixture("deep_module", vec![
                fixture_file("app/deep.py", "def entry():\n    return _h1() + _h2()\ndef _h1():\n    return 1\ndef _h2():\n    return 2\n"),
                fixture_file("app/caller.py", "from app.deep import entry\ndef run():\n    return entry()\n"),
            ])],
            vec![single_fixture("stub_file_excluded", "app/stubs.pyi", &shallow_fail_mod)]]
}

/// Directory of `limit + 1` source files, the smallest count the rule reports.
fn wide_directory(limit: usize) -> Fixtures {
    let wide_fail: Vec<_> = (0..=limit)
        .map(|i| fixture_file(&format!("wide/f_{i:02}.py"), "def f():\n    return 1\n"))
        .collect();
    let wide_skip: Vec<_> = (0..=limit)
        .map(|i| fixture_file(&format!("wide_docs/doc_{i:02}.md"), "# Note\n"))
        .collect();
    [
        vec![multi_fixture("limit_plus_one_source_files", wide_fail)],
        vec![single_fixture(
            "one_file",
            "app/one.py",
            "def one():\n    return 1\n",
        )],
        vec![multi_fixture("non_source_docs_excluded", wide_skip)],
    ]
}

/// Field mutations of a type named by the first guarded type, `Account` when none is guarded.
fn field_leak(guarded: &[String], declares: Declares<'_>) -> Result<Fixtures, String> {
    let owner = guarded.first().map_or("Account", String::as_str);
    let mut fixtures = field_leak_fixtures();
    for fixture in fixtures.iter_mut().flatten() {
        let (Some(path), Some(code)) = (&fixture.path, &mut fixture.code) else {
            continue;
        };
        if !code.contains("Account") {
            continue;
        }
        *code = code.replace("Account", owner);
        // The fixture language must parse the renamed source and declare the type under that name: a keyword or
        // reserved word of the language (Rust `fn`, `self`) or a non-identifier cannot name it.
        if !declares(path, code, owner) {
            return Err(format!(
                "'guarded_types' starts with '{owner}', which fixture '{path}' cannot declare as a type"
            ));
        }
    }
    Ok(fixtures)
}

fn field_leak_fixtures() -> Fixtures {
    [vec![single_fixture("external_python_write", "app/account.py", "class Account:\n    balance = 0\ndef reset(a: Account):\n    a.balance = 0\n"),
                  single_fixture("external_rust_write", "app/account.rs", "pub struct Account { pub balance: i64 }\npub fn reset(a: &mut Account) { a.balance = 0; }\n")],
            vec![single_fixture("own_method_mutation", "app/account.py", "class Account:\n    balance = 0\n    def deposit(self, n):\n        self.balance += n\n")],
            vec![single_fixture("test_mutation_ignored", "tests/test_account.py", "def test_acc(acc):\n    acc.balance = 10\n")]]
}

fn pass_through() -> Fixtures {
    [vec![single_fixture("single_call_wrapper", "app/wrap.py", "def inner(x):\n    return x + 1\ndef wrapper(x):\n    return inner(x)\n"),
                  single_fixture("rust_pub_crate_lifetime_wrapper", "src/wrap.rs", "fn inner(s: &str, n: usize) -> usize {\n    s.len() + n\n}\npub(crate) fn wrapper(s: &'_ str, n: usize) -> usize {\n    inner(s, n)\n}\n"),
                  single_fixture("rust_pub_lifetime_wrapper", "src/wrap2.rs", "fn inner(s: &str, n: usize) -> usize {\n    s.len() + n\n}\npub fn wrapper(s: &'_ str, n: usize) -> usize {\n    inner(s, n)\n}\n"),
                  single_fixture("python_quoted_defaults_and_forward_ref", "app/wrap3.py", "def inner(x, mode, sep, a):\n    return x\ndef wrapper(x: 'List[int]', mode='r+', sep='\\'', a='a b'):\n    return inner(x, mode, sep, a)\n"),
                  single_fixture("ts_quoted_default", "app/wrap.ts", "function inner(a: string, b: string) {\n    return a + b;\n}\nfunction wrapper(a: string, b: string = 'a-b') {\n    return inner(a, b);\n}\n"),
                  single_fixture("ts_quoted_generic_arg", "app/wrap4.ts", "function inner(p: string) {\n    return p;\n}\nfunction wrapper(p: Omit<P, 'aria-label'>) {\n    return inner(p);\n}\n"),
                  single_fixture("python_untyped_params", "app/wrap6.py", "def inner(a, b):\n    return a + b\ndef wrap(a, b):\n    return inner(a, b)\n"),
                  single_fixture("python_concat_default_with_space", "app/wrap7.py", "def inner(x, sep):\n    return x\ndef wrapper(x, sep='a' + 'b c'):\n    return inner(x, sep)\n"),
                  single_fixture("ts_untyped_params", "app/wrap6.ts", "function inner(a, b) {\n    return a + b;\n}\nfunction wrap(a, b) {\n    return inner(a, b);\n}\n"),
                  single_fixture("ts_space_quoted_generic_arg", "app/wrap7.ts", "function inner(k: string) {\n    return k;\n}\nfunction wrapper<K>(k: Extract<K, 'x y'>) {\n    return inner(k);\n}\n"),
                  single_fixture("ts_quoted_record_key", "app/wrap5.ts", "function inner(r: string) {\n    return r;\n}\nfunction wrapper(r: Record<'a-b', number>) {\n    return inner(r);\n}\n"),
                  single_fixture("js_destructured_param_wrapper", "app/wrapobj.js", "function inner(a) {\n    return a + 1;\n}\nexport function wrapObj({ a }) {\n    return inner(a);\n}\n"),
                  single_fixture("js_bare_arrow_wrapper", "app/wraparrow.js", "function inner(v) {\n    return v + 1;\n}\nexport const wrap = x => inner(x);\n"),
                  single_fixture("python_forward_into_callee_default", "app/forward.py", "def helper(n, bias=1):\n    return n + bias\ndef pure_forward(n):\n    return helper(n)\n")],
            vec![single_fixture("cohesive_orchestrator", "app/work.py", "def a(x):\n    return x + 1\ndef b(x):\n    return x * 2\ndef combine(x):\n    return a(x) + b(x)\n"),
            single_fixture("python_default_argument_facade", "app/facade.py", "def inner(x, mode):\n    return x\ndef facade(x):\n    return inner(x, 'r')\n"),
            single_fixture("rust_trait_default_hook", "src/hook.rs", "fn helper(x: u32) -> u32 {\n    x + 1\n}\npub trait Hook {\n    fn run(&self, x: u32) -> u32 {\n        helper(x)\n    }\n}\n"),
            single_fixture("rust_typed_self_receiver_only", "src/typed_self.rs", "use std::sync::Arc;\npub struct Svc;\nimpl Svc {\n    fn inner(&self) -> usize {\n        1\n    }\n    pub fn run(self: Arc<Self>) -> usize {\n        self.inner()\n    }\n}\n")],
            vec![single_fixture("test_wrapper_ignored", "tests/test_wrap.py", "def inner(x):\n    return x\ndef test_wrapper(x):\n    return inner(x)\n")]]
}

fn test_only_param() -> Fixtures {
    [vec![multi_fixture("test_only_kwarg", vec![
                fixture_file("app/calc.py", "def compute(x, test_hook=None):\n    return x + 1\ndef prod():\n    return compute(1)\n"),
                fixture_file("tests/test_calc.py", "from app.calc import compute\ndef test_compute():\n    return compute(1, test_hook=lambda: 0)\n"),
            ]),
            multi_fixture("test_only_kwarg_after_quoted_default", vec![
                fixture_file("app/calc.py", "def compute(x, mode='r+', hook=None):\n    return x + 1\ndef prod():\n    return compute(1)\n"),
                fixture_file("tests/test_calc.py", "from app.calc import compute\ndef test_compute():\n    return compute(1, hook=lambda: 0)\n"),
            ]),
            multi_fixture("test_only_kwarg_after_escaped_quote", vec![
                fixture_file("app/calc.py", "def compute(x, mode='r', hook=None):\n    return x + 1\ndef prod():\n    return compute(1)\n"),
                fixture_file("tests/test_calc.py", "from app.calc import compute\ndef test_compute():\n    return compute(1, mode='a\\'b', hook=lambda: 0)\n"),
            ])],
            vec![multi_fixture("shared_prod_and_test_kwarg", vec![
                fixture_file("app/calc.py", "def compute(x, hook=None):\n    return x + 1\ndef prod():\n    return compute(1, hook=lambda: 1)\n"),
                fixture_file("tests/test_calc.py", "from app.calc import compute\ndef test_compute():\n    return compute(1, hook=lambda: 0)\n"),
            ]),
            multi_fixture("pub_super_visibility_is_not_a_parameter", vec![
                fixture_file("src/rule.rs", "pub struct Rule;\nimpl Rule {\n    pub(super) fn validate(&self) -> bool {\n        true\n    }\n}\npub fn run(r: &Rule) -> bool {\n    r.validate()\n}\n"),
                fixture_file("tests/rule_test.rs", "use crate::Rule;\nfn check(r: &Rule) -> bool {\n    Rule::validate(r)\n}\n"),
            ])],
            vec![single_fixture("test_helper_ignored", "tests/test_helper.py", "def helper(x, flag=False):\n    return x\n")]]
}

/// Callable of complexity `limit + 1`; a ceiling adds the callable above it and the unchanged one within the band.
fn cognitive_complexity(rule: &ResolvedRule<'_>) -> Fixtures {
    let limit = rule.limit(RuleOption::MaxCognitiveComplexity);
    let deep_nest = python_callable_with_score(28.max(limit + 1));
    let (mut cc_fail, mut cc_pass) = (
        vec![single_fixture(
            "deeply_nested_fn",
            "app/nested.py",
            &deep_nest,
        )],
        vec![single_fixture(
            "simple_fn",
            "app/simple.py",
            "def simple(x):\n    return x + 1\n",
        )],
    );
    if let Some(ceiling) = rule.count(RuleOption::MaxCognitiveComplexityCeiling) {
        cc_fail.push(unchanged_callable_fixture(
            "ceiling_overrides_baseline",
            ceiling + 1,
        ));
        if ceiling > limit {
            cc_pass.push(unchanged_callable_fixture(
                "within_band_unchanged",
                limit + 1,
            ));
        }
    }
    [
        cc_fail,
        cc_pass,
        vec![single_fixture(
            "test_nested_ignored",
            "tests/test_nested.py",
            &deep_nest,
        )],
    ]
}
