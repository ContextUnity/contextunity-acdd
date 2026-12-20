//! Settings-aware `fail` / `pass` / `skip` examples of the embedded built-in rules, built only when `acdd lint eval` runs.

use super::fixtures::{fixture_file, multi_fixture, single_fixture};
use acdd_lint::{
    ArchitectureConfig, BuiltinRuleId, ResolvedRule, RuleExampleFixture, RuleExamples, RuleOption,
};
use std::ops::RangeInclusive;

type Fixtures = [Vec<RuleExampleFixture>; 3];

/// Largest option value the generated fixtures demonstrate.
const MAX_GENERATED: usize = 64;
/// Largest test line limit whose over-limit fixtures are generated.
const MAX_TEST_LINES: usize = 5_000;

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
        R::SyntaxTestFileLinesExceeded => {
            in_range(&rule, RuleOption::MaxTestFileLines, 2..=MAX_TEST_LINES).map(test_file_lines)
        }
        R::SyntaxTestFunctionLinesExceeded => {
            in_range(&rule, RuleOption::MaxTestFunctionLines, 2..=MAX_TEST_LINES)
                .map(test_function_lines)
        }
        R::DesignDepthTestOnlyParam => Ok(test_only_param()),
        R::DesignDepthOverWideVisibility => Ok(over_wide_visibility()),
        R::UnresolvedImport => Ok(unresolved_import()),
        R::DuplicatesParallelHelper => in_range(&rule, RuleOption::MinCallees, 1..=MAX_GENERATED)
            .and_then(|min| in_range(&rule, RuleOption::MinSimilarPercent, 21..=80).map(|_| min))
            .map(|min| parallel_helper(min.max(5))),
        R::SyntaxCognitiveComplexityExceeded => Ok(cognitive_complexity(&rule)),
        R::SyntaxWeakenedAssertion => Ok(weakened_assertion()),
        R::SyntaxSuppressionGrowth => Ok(suppression_growth()),
        R::SyntaxSpecialCase => Ok(special_case()),
        R::SyntaxTestWithoutProductionPath => Ok(test_without_production_path()),
        R::SyntaxReachableStub => Ok(reachable_stub()),
        R::SyntaxAlwaysTrueEquality => Ok(always_true_equality()),
        R::DuplicatesSignatureHomonym => Ok(super::hardening_examples::signature_homonym()),
        R::DesignDepthExtractedStateCarrier => {
            Ok(super::hardening_examples::extracted_state_carrier(arch))
        }
        R::DocsInvariantWithoutTestReach => {
            Ok(super::hardening_examples::invariant_without_test_reach())
        }
        R::SyntaxSwallowedError => Ok(super::error_handling_examples::swallowed_error()),
        R::SyntaxTestStrength => Ok(super::test_strength_examples::test_strength()),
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

/// Shallow modules of `limit + 1` externally called callables, the smallest count the rule reports, called from two
/// modules; the passing rows keep that surface but hide more depth, own it as a type interface or entrypoints, or
/// are called from one module only (a sole-caller split measured with its caller).
fn shallow_module(limit: usize) -> Fixtures {
    let count = limit + 1;
    let lines = |item: &dyn Fn(usize) -> String| (0..count).map(item).collect::<String>();
    let python_api = lines(&|i| format!("def api_{i}():\n    return {i}\n"));
    let python_caller = |module: &str| {
        let names: Vec<String> = (0..count).map(|i| format!("api_{i}")).collect();
        let calls = lines(&|i| format!("    t += api_{i}()\n"));
        format!(
            "from app.{module} import {}\ndef use_all():\n    t = 0\n{calls}    return t\n",
            names.join(", ")
        )
    };
    let rust_calls = |receiver: &str| lines(&|i| format!("    t += {receiver}op_{i}();\n"));
    let rust_caller = |head: &str, receiver: &str| {
        format!(
            "{head}pub fn use_all(s: &Store) -> u32 {{\n    let mut t = 0;\n{}    t\n}}\n",
            rust_calls(receiver)
        )
    };
    let rust_store = |owner: &str, ops: String| {
        let user = rust_caller(&format!("use crate::{owner}::Store;\n"), "s.");
        vec![
            fixture_file(
                "src/lib.rs",
                "pub mod store;\npub mod ops;\npub mod user;\npub mod admin;\n",
            ),
            fixture_file("src/store.rs", "pub struct Store;\n"),
            fixture_file("src/ops.rs", &ops),
            fixture_file("src/user.rs", &user),
            fixture_file("src/admin.rs", &user),
        ]
    };
    let rust_method =
        |i: usize| format!("    pub fn op_{i}(&self) -> u32 {{\n        {i}\n    }}\n");
    let rust_methods = lines(&rust_method);
    let half = |odd: usize| (odd..count).step_by(2).map(rust_method).collect::<String>();
    let rust_deep_methods = lines(&|i| {
        format!("    pub fn op_{i}(&self) -> u32 {{\n        self.h_{i}() + self.h_{count}()\n    }}\n    fn h_{i}(&self) -> u32 {{\n        {i}\n    }}\n")
    });
    let hidden_tail = format!("    fn h_{count}(&self) -> u32 {{\n        {count}\n    }}\n");
    let python_class = format!(
        "class Api:\n{}",
        lines(&|i| format!("    def op_{i}(self):\n        return {i}\n"))
    );
    let python_class_caller = format!(
        "from app.type_api import Api\ndef use_all(api: Api):\n    return 0{}\n",
        lines(&|i| format!(" + api.op_{i}()"))
    );
    let rust_free =
        |attr: &str| lines(&|i| format!("{attr}pub fn op_{i}() -> u32 {{\n    {i}\n}}\n"));
    let rust_free_caller = |module: &str| {
        format!(
            "pub fn use_all() -> u32 {{\n    let mut t = 0;\n{}    t\n}}\n",
            rust_calls(&format!("crate::{module}::"))
        )
    };
    [
        vec![
            multi_fixture("many_external_fns", vec![
                fixture_file("app/shallow.py", &python_api),
                fixture_file("app/consumer.py", &python_caller("shallow")),
                fixture_file("app/report.py", &python_caller("shallow")),
            ]),
            multi_fixture("unreachable_private_methods_hide_nothing", vec![
                fixture_file("app/padded.py", &format!(
                    "{python_api}class _Padding:\n{}    def _m_last(self):\n        return 0\n",
                    lines(&|i| format!("    def _m_{i}(self):\n        return {i}\n"))
                )),
                fixture_file("app/consumer.py", &python_caller("padded")),
                fixture_file("app/report.py", &python_caller("padded")),
            ]),
            multi_fixture("unreached_unresolved_self_references_hide_nothing", vec![
                fixture_file("app/phantom.py", &format!(
                    "{python_api}class _Unused:\n{}    def _u_last(self):\n        return phantom._u_last()\n",
                    lines(&|i| format!("    def _u_{i}(self):\n        return phantom._u_{i}()\n"))
                )),
                fixture_file("app/consumer.py", &python_caller("phantom")),
                fixture_file("app/report.py", &python_caller("phantom")),
            ]),
            multi_fixture("methods_of_type_declared_elsewhere_are_surface", rust_store("store",
                format!("use crate::store::Store;\nimpl Store {{\n{rust_methods}}}\n"),
            )),
            multi_fixture("same_named_local_type_does_not_own_methods", rust_store("store",
                format!("pub struct Store;\nimpl crate::store::Store {{\n{rust_methods}}}\n"),
            )),
        ],
        vec![
            multi_fixture("deep_module", vec![
                fixture_file("app/deep.py", "def entry():\n    return _h1() + _h2()\ndef _h1():\n    return 1\ndef _h2():\n    return 2\n"),
                fixture_file("app/caller.py", "from app.deep import entry\ndef run():\n    return entry()\n"),
            ]),
            multi_fixture("private_methods_are_hidden_depth", rust_store("store",
                format!("use crate::store::Store;\nimpl Store {{\n{rust_deep_methods}{hidden_tail}}}\n"),
            )),
            multi_fixture("qualified_local_receiver_is_type_interface", rust_store("ops",
                format!("pub struct Store;\nimpl self::Store {{\n{}}}\nimpl crate::ops::Store {{\n{}}}\n", half(0), half(1)),
            )),
            multi_fixture("methods_of_type_declared_in_module_are_type_interface", vec![
                fixture_file("app/type_api.py", &python_class),
                fixture_file("app/type_user.py", &python_class_caller),
                fixture_file("app/type_report.py", &python_class_caller),
            ]),
            multi_fixture("python_sole_caller_split", vec![
                fixture_file("app/split.py", &python_api),
                fixture_file("app/owner.py", &python_caller("split")),
            ]),
            multi_fixture("rust_sole_caller_split", vec![
                fixture_file("src/lib.rs", "pub mod split;\npub mod owner;\n"),
                fixture_file("src/split.rs", &rust_free("")),
                fixture_file("src/owner.rs", &rust_free_caller("split")),
            ]),
            multi_fixture("entrypoints_are_not_module_surface", vec![
                fixture_file("src/lib.rs", "pub mod eps;\npub mod user;\npub mod admin;\n"),
                fixture_file("src/eps.rs", &rust_free("#[tokio::main]\n")),
                fixture_file("src/user.rs", &rust_free_caller("eps")),
                fixture_file("src/admin.rs", &rust_free_caller("eps")),
            ]),
        ],
        vec![single_fixture("stub_file_excluded", "app/stubs.pyi", &python_api)],
    ]
}

/// Test file of exactly `limit` lines passes and `limit + 1` fails; data-language fixtures are never measured.
fn test_file_lines(limit: usize) -> Fixtures {
    let file = |lines: usize| format!("def test_long():\n{}", "    x = 1\n".repeat(lines - 1));
    let data = format!("[\n{}  1\n]\n", "  1,\n".repeat(limit));
    [
        vec![single_fixture(
            "limit_plus_one_lines",
            "tests/test_long.py",
            &file(limit + 1),
        )],
        vec![single_fixture(
            "exactly_limit_lines",
            "tests/test_long.py",
            &file(limit),
        )],
        vec![single_fixture(
            "data_fixture_not_measured",
            "tests/fixtures/big.json",
            &data,
        )],
    ]
}

/// Test callable spanning `limit + 1` lines fails and one spanning exactly `limit` passes; production callables skip.
fn test_function_lines(limit: usize) -> Fixtures {
    let function =
        |name: &str, lines: usize| format!("def {name}():\n{}", "    x = 1\n".repeat(lines - 1));
    [
        vec![single_fixture(
            "limit_plus_one_lines",
            "tests/test_long.py",
            &function("test_long", limit + 1),
        )],
        vec![single_fixture(
            "exactly_limit_lines",
            "tests/test_long.py",
            &function("test_long", limit),
        )],
        vec![single_fixture(
            "production_callable_not_measured",
            "app/long.py",
            &function("long_fn", limit + 1),
        )],
    ]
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
                  single_fixture("js_renamed_destructured_param", "app/rename.js", "function inner(b) {\n    return b + 1;\n}\nexport function wrapRenamed({ a: b }) {\n    return inner(b);\n}\n"),
                  single_fixture("rust_ref_mut_param", "src/refmut.rs", "fn inner(x: &mut u8) -> u8 {\n    *x\n}\npub fn wrap(ref mut x: u8) -> u8 {\n    inner(x)\n}\n"),
                  single_fixture("python_forward_into_callee_default", "app/forward.py", "def helper(n, bias=1):\n    return n + bias\ndef pure_forward(n):\n    return helper(n)\n"),
                  single_fixture("python_docstring_mentions_fixed_call", "app/doc_decoy.py", "def delegate(x, y=0):\n    return x + y\ndef forwards_with_docstring(x): \"delegate(x, 1)\"; return delegate(x)\n"),
                  single_fixture("python_annotation_call_decoy", "app/annotation_decoy.py", "def delegate(x, y=0):\n    return x + y\ndef annotated(x: delegate(1, 2)):\n    return delegate(x)\n"),
                  single_fixture("python_repeated_forwarded_parameter", "app/repeat.py", "def delegate(a, b):\n    return a + b\ndef doubled(x):\n    return delegate(x, x)\n"),
                  single_fixture("python_multiline_forwarded_call", "app/multiline.py", "def delegate(a, b):\n    return a + b\ndef spread(x, y): return delegate(\n    x,\n    y)\n")],
            vec![single_fixture("cohesive_orchestrator", "app/work.py", "def a(x):\n    return x + 1\ndef b(x):\n    return x * 2\ndef combine(x):\n    return a(x) + b(x)\n"),
            single_fixture("python_default_argument_facade", "app/facade.py", "def inner(x, mode):\n    return x\ndef facade(x):\n    return inner(x, 'r')\n"),
            single_fixture("python_split_line_fixed_argument", "app/facade_split.py", "def inner(x, mode):\n    return x\ndef facade(x):\n    return inner(x,\n                 'r')\n"),
            single_fixture("js_destructured_fixed_literal", "app/literal.js", "function delegate(n) {\n    return n + 1;\n}\nexport function wrapLiteral({ a }) {\n    return delegate(1);\n}\n"),
            single_fixture("js_nested_default_reference", "app/nested_default.js", "const fallback = 1;\nfunction delegate(n) {\n    return n + 1;\n}\nexport function wrapDefault({ a = fallback }) {\n    return delegate(fallback);\n}\n"),
            single_fixture("js_quoted_key_binding_reference", "app/quoted_key.js", "const fallback = 1;\nfunction delegate(n) {\n    return n + 1;\n}\nexport function wrapQuoted({ \"fallback\": a }) {\n    return delegate(fallback);\n}\n"),
            single_fixture("js_string_comma_default_reference", "app/string_default.js", "const fallback = 1;\nfunction delegate(n) {\n    return n + 1;\n}\nexport function wrapStrDefault({ a = \"prefix,\" + fallback }) {\n    return delegate(fallback);\n}\n"),
            single_fixture("rust_char_literal_fixed_argument", "src/chars.rs", "fn inner(s: &str, open: char) -> bool {\n    s.starts_with(open)\n}\npub fn opens<'a>(s: &'a str) -> bool {\n    inner(s, '(')\n}\n"),
            single_fixture("python_same_line_calls_are_ambiguous", "app/ambiguous.py", "def delegate(x):\n    return x\ndef twice(x):\n    return delegate(x) + delegate(x)\n"),
            single_fixture("python_keyword_fixed_argument", "app/kw.py", "def inner(x, mode='r'):\n    return x\ndef facade(x):\n    return inner(x, mode='w')\n"),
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
            multi_fixture("test_only_kwarg_multiline_call", vec![
                fixture_file("app/calc.py", "def compute(x, hook=None):\n    return x + 1\ndef prod():\n    return compute(1)\n"),
                fixture_file("tests/test_calc.py", "from app.calc import compute\ndef test_compute():\n    return compute(\n        1,\n        hook=lambda: 0,\n    )\n"),
            ]),
            multi_fixture("test_only_kwarg_after_escaped_quote", vec![
                fixture_file("app/calc.py", "def compute(x, mode='r', hook=None):\n    return x + 1\ndef prod():\n    return compute(1)\n"),
                fixture_file("tests/test_calc.py", "from app.calc import compute\ndef test_compute():\n    return compute(1, mode='a\\'b', hook=lambda: 0)\n"),
            ]),
            multi_fixture("test_only_kwarg_beside_malformed_call", vec![
                fixture_file("app/calc.py", "def compute(x, hook=None):\n    return x + 1\ndef prod():\n    return compute(1)\n"),
                fixture_file("tests/test_calc.py", "from app.calc import compute\ndef test_compute():\n    compute(1, +)\n    return compute(1, hook=lambda: 0)\n"),
            ])],
            vec![multi_fixture("shared_prod_and_test_kwarg", vec![
                fixture_file("app/calc.py", "def compute(x, hook=None):\n    return x + 1\ndef prod():\n    return compute(1, hook=lambda: 1)\n"),
                fixture_file("tests/test_calc.py", "from app.calc import compute\ndef test_compute():\n    return compute(1, hook=lambda: 0)\n"),
            ]),
            multi_fixture("later_prod_call_passes_the_extra_argument", vec![
                fixture_file("app/calc.py", "def compute(x, hook=None):\n    return x + 1\ndef prod():\n    a = compute(1)\n    b = compute(1, 2)\n    return a + b\n"),
                fixture_file("tests/test_calc.py", "from app.calc import compute\ndef test_compute():\n    return compute(1, 3)\n"),
            ]),
            multi_fixture("module_level_production_caller_is_unrecorded", vec![
                fixture_file("app/calc.py", "def compute(x, hook=None):\n    return x + 1\nVALUE = compute(1, 2)\n"),
                fixture_file("tests/test_calc.py", "from app.calc import compute\ndef test_compute():\n    return compute(1, 3)\n"),
            ]),
            multi_fixture("same_name_callees_keep_their_own_sites", vec![
                fixture_file("app/calc.py", "def compute(x, hook=None):\n    return x + 1\n"),
                fixture_file("app/other.py", "def compute(x, hook=None):\n    return x\n"),
                fixture_file("app/main.py", "from app import calc, other\ndef prod():\n    a = calc.compute(1, 2)\n    b = other.compute(1)\n    return a + b\n"),
                fixture_file("tests/test_calc.py", "from app import calc\ndef test_compute():\n    return calc.compute(1, 3)\n"),
            ]),
            multi_fixture("same_line_test_calls_are_ambiguous", vec![
                fixture_file("app/calc.py", "def compute(x, hook=None):\n    return x + 1\n"),
                fixture_file("app/other.py", "def compute(x, hook=None):\n    return x\n"),
                fixture_file("app/main.py", "from app import calc, other\ndef prod():\n    return calc.compute(1) + other.compute(2)\n"),
                fixture_file("tests/test_calc.py", "from app import calc, other\ndef test_compute():\n    assert calc.compute(1) + other.compute(1, 3)\n"),
            ]),
            multi_fixture("same_line_unrecorded_test_call_is_ambiguous", vec![
                fixture_file("app/calc.py", "def compute(x, hook=None, **extras):\n    return x + 1\n"),
                fixture_file("app/other.py", "def compute(x, hook=None):\n    return x\n"),
                fixture_file("app/main.py", "from app import calc, other\ndef prod():\n    a = calc.compute(1)\n    b = other.compute(2)\n    return a + b\n"),
                fixture_file("tests/test_calc.py", &format!("from app import calc, other\ndef test_compute():\n    assert calc.compute(1, {}=0) + other.compute(1, 3)\n", "k".repeat(129))),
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
fn weakened_assertion() -> Fixtures {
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
    let rs_strict = "    assert_eq!(double(2), 4);\n    assert_eq!(double(3), 6);\n";
    let mut moved = py("x + 1 + 0", strict);
    moved[1].0 = "tests/test_core_moved.py";
    [
        vec![
            diff_fixture("python_strict_to_presence", py("x + 1", strict), py("x + 1 + 0", relaxed)),
            diff_fixture("rust_strict_to_presence", rs("x * 2", rs_strict), rs("x + x", "    assert!(double(2) > 0);\n")),
        ],
        vec![
            diff_fixture("unchanged_strict_assertions", py("x + 1", strict), py("x + 1 + 0", strict)),
            diff_fixture("rust_unchanged_strict_assertions", rs("x * 2", rs_strict), rs("x + x", rs_strict)),
            diff_fixture("relaxed_without_production_change", py("x + 1", strict), py("x + 1", relaxed)),
            diff_fixture("test_moved_to_another_file", py("x + 1", strict), moved),
        ],
        vec![single_fixture("no_baseline_revision", "tests/test_core.py", &py("x + 1", relaxed)[1].1)],
    ]
}

#[rustfmt::skip]
fn suppression_growth() -> Fixtures {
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

#[rustfmt::skip]
fn special_case() -> Fixtures {
    let row = |name: &str, files: &[(&str, &str)]| {
        multi_fixture(name, files.iter().map(|(path, code)| fixture_file(path, code)).collect())
    };
    let py_label = ("app/label.py", "def label(name):\n    if name == \"magic\":\n        return \"special\"\n    return name.upper()\n");
    let py_test = |call: &str| format!("import unittest\nfrom app.label import label\n\nclass LabelTest(unittest.TestCase):\n    def test_label(self):\n        self.assertEqual({call}, \"special\")\n");
    let rs_label = |body: &str| format!("{body}pub fn label(name: &str) -> &str {{\n    if name == \"magic\" {{\n        return SPECIAL;\n    }}\n    name\n}}\n");
    let manifest = ("Cargo.toml", "[package]\nname = \"app\"\nversion = \"0.1.0\"\n");
    let rs_test = "use app::label;\n\n#[test]\nfn labels() {\n    assert_eq!(label(\"magic\"), \"special\");\n}\n";
    let rs_inline = "pub fn label(name: &str) -> &str {\n    if name == \"magic\" {\n        return \"special\";\n    }\n    name\n}\n";
    [
        vec![
            row("python_reads_pytest_flag", &[("app/mode.py", "import os\n\ndef mode():\n    if os.environ.get(\"PYTEST_CURRENT_TEST\"):\n        return 1\n    return 2\n")]),
            row("python_reads_getenv_with_default", &[("app/mode.py", "import os\n\ndef mode():\n    return os.getenv(\"PYTEST_CURRENT_TEST\", \"\")\n")]),
            row("rust_reads_test_threads_flag", &[("src/lib.rs", "pub fn mode() -> u32 {\n    if std::env::var(\"RUST_TEST_THREADS\").is_ok() {\n        1\n    } else {\n        2\n    }\n}\n")]),
            row("python_returns_the_asserted_literal", &[py_label, ("tests/test_label.py", &py_test("label(\"magic\")"))]),
            row("python_escaped_unicode_literal", &[("app/label.py", "def label(name):\n    if name == \"magic\":\n        return \"\\u0073pecial\"\n    return name.upper()\n"), ("tests/test_label.py", &py_test("label(\"magic\")"))]),
            row("python_octal_escape_literal", &[("app/label.py", "def label(name):\n    if name == \"magic\":\n        return \"sp\\145cial\"\n    return name.upper()\n"), ("tests/test_label.py", &py_test("label(\"magic\")"))]),
            row("python_adjacent_fragment_literal", &[("app/label.py", "def label(name):\n    if name == \"magic\":\n        return 'spe' 'cial'\n    return name.upper()\n"), ("tests/test_label.py", &py_test("label(\"magic\")"))]),
            row("python_json_key_does_not_exempt", &[py_label, ("app/labels.json", "{\"special\": \"unrelated\"}\n"), ("tests/test_label.py", &py_test("label(\"magic\")"))]),
            row("rust_test_fixture_in_mixed_file_does_not_exempt", &[py_label, manifest, ("src/lib.rs", "pub fn unrelated() -> u32 { 1 }\n#[cfg(test)]\nfn fixture() -> &'static str { \"special\" }\n"), ("tests/test_label.py", &py_test("label(\"magic\")"))]),
            row("rust_returns_the_asserted_literal", &[manifest, ("src/lib.rs", rs_inline), ("tests/label.rs", rs_test)]),
            row("rust_tail_if_returns_asserted_literal", &[manifest, ("src/lib.rs", "pub fn label(name: &str) -> &str {\n    if name == \"magic\" { \"special\" } else { name }\n}\n"), ("tests/label.rs", rs_test)]),
        ],
        vec![
            row("python_literal_is_configuration", &[py_label, ("app/labels.json", "{\"labels\": [\"special\"]}\n"), ("tests/test_label.py", &py_test("label(\"magic\")"))]),
            row("python_literal_is_json_escaped_quote", &[("app/label.py", "def label(name):\n    if name == \"magic\":\n        return 'with\"quote'\n    return name.upper()\n"), ("app/labels.json", "{\"mode\":\"with\\\"quote\"}\n"), ("tests/test_label.py", "import unittest\nfrom app.label import label\n\nclass LabelTest(unittest.TestCase):\n    def test_label(self):\n        self.assertEqual(label(\"magic\"), 'with\"quote')\n")]),
            row("python_literal_is_yaml_configuration", &[py_label, ("app/labels.yaml", "labels:\n  - special\n"), ("tests/test_label.py", &py_test("label(\"magic\")"))]),
            row("python_literal_is_yaml_flow_unicode", &[py_label, ("app/labels.yaml", "labels: [\"sp\\u0065cial\"]\n"), ("tests/test_label.py", &py_test("label(\"magic\")"))]),
            row("python_literal_is_toml_unicode", &[py_label, ("app/labels.toml", "labels = [\"sp\\u0065cial\"]\n"), ("tests/test_label.py", &py_test("label(\"magic\")"))]),
            row("python_env_key_concatenation", &[("app/mode.py", "import os\n\ndef mode():\n    return os.environ[\"OTHER\" + \"PYTEST_CURRENT_TEST\"]\n")]),
            row("python_return_call_argument", &[("app/label.py", "def other(v):\n    return v.upper()\n\ndef label(name):\n    return other(\"special\")\n"), ("tests/test_label.py", &py_test("label(\"magic\")"))]),
            row("python_return_list_containing_literal", &[("app/label.py", "def label(name):\n    return ['special']\n"), ("tests/test_label.py", &py_test("label(\"magic\")"))]),
            row("python_return_concat_literal", &[("app/label.py", "def label(name):\n    return 'special' + 'suffix'\n"), ("tests/test_label.py", &py_test("label(\"magic\")"))]),
            row("python_adjacent_fragment_second_owner", &[py_label, ("app/title.py", "def title():\n    return ['spe' 'cial']\n"), ("tests/test_label.py", &py_test("label(\"magic\")"))]),
            row("python_bare_env_name_string", &[("app/mode.py", "def mode():\n    return \"PYTEST_CURRENT_TEST\"\n")]),
            row("python_env_flag_in_test_only_code", &[("tests/test_env.py", "import os\nimport unittest\n\nclass EnvTest(unittest.TestCase):\n    def test_env(self):\n        self.assertIsNotNone(os.environ.get(\"PYTEST_CURRENT_TEST\"))\n")]),
            row("python_literal_has_a_second_owner", &[py_label, ("app/title.py", "def title():\n    return \"special\"\n"), ("tests/test_label.py", &py_test("label(\"magic\")"))]),
            row("python_producer_emits_literal_value", &[py_label, ("app/emit.py", "def emit():\n    return {\"mode\": \"special\"}\n"), ("tests/test_label.py", &py_test("label(\"magic\")"))]),
            row("python_test_does_not_reach_the_branch", &[py_label, ("tests/test_label.py", &py_test("\"a\".upper()"))]),
            row("rust_literal_behind_a_shared_constant", &[manifest, ("src/lib.rs", &rs_label("const SPECIAL: &str = \"special\";\n")), ("tests/label.rs", rs_test)]),
            row("rust_enum_codec_as_str_arm", &[manifest, ("src/lib.rs", "pub enum Mode { Special, Normal }\nimpl Mode { pub fn as_str(self) -> &'static str { match self { Self::Special => \"special\", Self::Normal => \"normal\" } } }\n"), ("tests/label.rs", "use app::Mode;\n#[test]\nfn codec() { assert_eq!(Mode::Special.as_str(), \"special\"); }\n")]),
            row("rust_non_comparison_binary_expression", &[manifest, ("src/lib.rs", "pub fn label(name: &str) -> String {\n    let s = name.to_owned() + \"special\";\n    s\n}\n"), ("tests/label.rs", "use app::label;\n#[test]\nfn concat() { assert_eq!(label(\"a\"), \"special\"); }\n")]),
        ],
        vec![single_fixture("language_without_a_table", "app/mode.go", "package app\n\nimport \"os\"\n\nfunc Mode() int {\n\tif os.Getenv(\"JEST_WORKER_ID\") != \"\" {\n\t\treturn 1\n\t}\n\treturn 2\n}\n")],
    ]
}

#[rustfmt::skip]
fn test_without_production_path() -> Fixtures {
    let row = |name: &str, files: &[(&str, &str)]| {
        multi_fixture(name, files.iter().map(|(path, code)| fixture_file(path, code)).collect())
    };
    let py_core = ("app/core.py", "def compute(x):\n    return x + 1\n");
    let manifest = ("Cargo.toml", "[package]\nname = \"app\"\nversion = \"0.1.0\"\n");
    let rs_core = ("src/lib.rs", "pub fn double(x: u32) -> u32 {\n    x * 2\n}\n");
    [
        vec![
            row("python_test_reaches_only_helpers", &[py_core, ("tests/test_core.py", "import unittest\n\ndef build():\n    return [1, 2]\n\nclass CoreTest(unittest.TestCase):\n    def test_build(self):\n        self.assertEqual(build(), [1, 2])\n")]),
            row("python_unresolved_import_still_flags", &[py_core, ("tests/test_core.py", "import unittest\nfrom app.core import nonexistent\n\nclass CoreTest(unittest.TestCase):\n    def test_const(self):\n        self.assertEqual(1, 1)\n")]),
            row("python_same_line_unresolved_import_still_flags", &[py_core, ("tests/test_core.py", "import unittest\n\ndef helper():\n    return 1\n\nclass CoreTest(unittest.TestCase):\n    def test_same_line(self):\n        from app.core import nonexistent; self.assertEqual(helper(), 1)\n")]),
            row("rust_test_reaches_only_helpers", &[manifest, rs_core, ("tests/pure.rs", "fn build() -> Vec<u32> {\n    vec![1, 2]\n}\n\n#[test]\nfn builds() {\n    assert_eq!(build().len(), 2);\n}\n")]),
        ],
        vec![
            row("python_test_calls_production", &[py_core, ("tests/test_core.py", "import unittest\nfrom app.core import compute\n\nclass CoreTest(unittest.TestCase):\n    def test_compute(self):\n        self.assertEqual(compute(1), 2)\n")]),
            row("rust_test_calls_production_through_a_helper", &[manifest, rs_core, ("tests/double.rs", "use app::double;\n\nfn doubled(x: u32) -> u32 {\n    double(x)\n}\n\n#[test]\nfn doubles() {\n    assert_eq!(doubled(2), 4);\n}\n")]),
        ],
        vec![
            single_fixture("no_test_cases", "app/core.py", py_core.1),
            row("python_test_calls_unresolved_symbol", &[py_core, ("tests/test_core.py", "import unittest\n\nclass CoreTest(unittest.TestCase):\n    def test_unknown(self):\n        self.assertEqual(missing_runtime_call(), 1)\n")]),
            row("rust_unresolved_call_inside_assert_eq", &[manifest, ("src/lib.rs", "pub fn double(x: u32) -> u32 { x * 2 }\n#[cfg(test)]\nmod t {\n    #[test]\n    fn checks() {\n        assert_eq!(super::missing::run(), 1);\n    }\n}\n")]),
        ],
    ]
}

fn over_wide_visibility() -> Fixtures {
    let manifest = fixture_file(
        "Cargo.toml",
        "[package]\nname = \"app\"\nversion = \"0.1.0\"\nedition = \"2021\"\n",
    );
    let lib = fixture_file("src/lib.rs", "pub mod engine;\npub mod runner;\n");
    let engine = |vis: &str| {
        fixture_file(
            "src/engine.rs",
            &format!("{vis} fn helper() -> u32 {{\n    1\n}}\n"),
        )
    };
    let runner = fixture_file(
        "src/runner.rs",
        "use crate::engine::helper;\npub fn run() -> u32 {\n    helper()\n}\n",
    );
    let workspace = fixture_file(
        "Cargo.toml",
        "[workspace]\nmembers = [\"core_lib\", \"app\"]\nresolver = \"2\"\n",
    );
    let member = |name: &str, deps: &str| {
        fixture_file(
            &format!("{name}/Cargo.toml"),
            &format!(
                "[package]\nname = \"{name}\"\nversion = \"0.1.0\"\nedition = \"2021\"\n{deps}"
            ),
        )
    };
    let py_engine = fixture_file("app/src/engine.py", "def helper():\n    return 1\n");
    let py_runner = fixture_file(
        "app/src/runner.py",
        "from app.src.engine import helper\n\n\ndef run():\n    return helper()\n",
    );
    let py_outside = fixture_file(
        "tools/src/use_helper.py",
        "from app.src.engine import helper\n\n\ndef go():\n    return helper()\n",
    );
    let ts_manifest = fixture_file("package.json", "{\"name\": \"app\"}\n");
    let ts_engine = |export: &str| {
        fixture_file(
            "src/engine.ts",
            &format!("{export}function helper(): number {{\n  return 1;\n}}\n"),
        )
    };
    let ts_runner = fixture_file(
        "src/runner.ts",
        "import { helper } from \"./engine\";\nexport function run(): number {\n  return helper();\n}\n",
    );
    [
        vec![
            multi_fixture(
                "rust_pub_fn_used_only_in_package",
                vec![manifest.clone(), lib.clone(), engine("pub"), runner.clone()],
            ),
            multi_fixture(
                "python_function_used_only_in_package",
                vec![py_engine.clone(), py_runner.clone()],
            ),
            multi_fixture(
                "typescript_export_used_only_in_package",
                vec![ts_manifest.clone(), ts_engine("export "), ts_runner.clone()],
            ),
        ],
        vec![
            multi_fixture(
                "rust_pub_crate_fn_used_in_package",
                vec![manifest.clone(), lib.clone(), engine("pub(crate)"), runner],
            ),
            multi_fixture(
                "rust_pub_fn_used_by_other_crate",
                vec![
                    workspace.clone(),
                    member("core_lib", ""),
                    fixture_file(
                        "core_lib/src/lib.rs",
                        "pub fn helper() -> u32 {\n    1\n}\n",
                    ),
                    member(
                        "app",
                        "[dependencies]\ncore_lib = { path = \"../core_lib\" }\n",
                    ),
                    fixture_file(
                        "app/src/lib.rs",
                        "pub fn run() -> u32 {\n    core_lib::helper()\n}\n",
                    ),
                ],
            ),
            multi_fixture(
                "python_function_used_by_other_package",
                vec![py_engine, py_runner, py_outside],
            ),
            multi_fixture(
                "typescript_function_not_exported",
                vec![ts_manifest, ts_engine(""), ts_runner],
            ),
        ],
        vec![
            multi_fixture(
                "rust_pub_fn_without_consumers",
                vec![manifest.clone(), lib.clone(), engine("pub")],
            ),
            multi_fixture(
                "rust_entrypoint_main_skipped",
                vec![
                    manifest.clone(),
                    fixture_file("src/main.rs", "pub fn main() {}\n"),
                ],
            ),
            multi_fixture(
                "rust_trait_member_skipped",
                vec![
                    workspace,
                    member("core_lib", ""),
                    fixture_file(
                        "core_lib/src/lib.rs",
                        "pub trait Engine {\n    fn helper(&self) -> u32 {\n        1\n    }\n}\n",
                    ),
                    member(
                        "app",
                        "[dependencies]\ncore_lib = { path = \"../core_lib\" }\n",
                    ),
                    fixture_file(
                        "app/src/lib.rs",
                        "pub struct R;\nimpl core_lib::Engine for R {}\n",
                    ),
                ],
            ),
        ],
    ]
}

/// Imports no workspace file, standard library, or manifest explains fail; relative, workspace, and
/// standard-library imports pass (Go's `fmt` is a standard-library root).
fn unresolved_import() -> Fixtures {
    let row = |name: &str, files: &[(&str, &str)]| {
        let files = files.iter().map(|(path, code)| fixture_file(path, code));
        multi_fixture(name, files.collect())
    };
    let py_app = (
        "app/main.py",
        "import requests\ndef fetch():\n    return requests.get('x')\n",
    );
    let ts_app = ("pkg/src/app.ts", "import { chunk } from 'lodash';\nexport function split(xs: number[]) {\n  return chunk(xs, 2);\n}\n");
    let pyproject = |deps: &str| format!("[project]\nname = \"app\"\ndependencies = [{deps}]\n");
    let package = |deps: &str| format!("{{\"dependencies\": {{{deps}}}}}");
    let (flask, requests) = (pyproject("\"flask\""), pyproject("\"requests>=2\""));
    let (empty, lodash) = (package(""), package("\"lodash\": \"4\""));
    [
        vec![
            row("python_undeclared_in_pyproject", &[("pyproject.toml", &flask), py_app]),
            row("typescript_nested_manifest_decides", &[("package.json", &lodash), ("pkg/package.json", &empty), ts_app]),
            single_fixture(
                "python_undeclared_package",
                "app/main.py",
                "import requests\ndef fetch():\n    return requests.get('x')\n",
            ),
            single_fixture(
                "typescript_undeclared_package",
                "src/app.ts",
                "import { chunk } from 'lodash';\nexport function split(xs: number[]) {\n  return chunk(xs, 2);\n}\n",
            ),
        ],
        vec![
            row("python_declared_in_pyproject", &[("pyproject.toml", &requests), py_app]),
            row("python_malformed_manifest", &[("pyproject.toml", "[project"), py_app]),
            row("python_dynamic_import", &[("app/main.py", "import importlib\ndef load(name):\n    return importlib.import_module('requests')\n")]),
            row("typescript_nested_manifest_declares", &[("package.json", &empty), ("pkg/package.json", &lodash), ts_app]),
            row("rust_standard_library", &[("src/lib.rs", "use std::fs;\npub fn read() {\n    let _ = fs::read_dir(\".\");\n}\n")]),
            row("cpp_standard_header", &[("src/main.cpp", "#include <stdio.h>\nint main() {\n    return puts(\"x\");\n}\n")]),
            multi_fixture("python_standard_library_and_workspace", vec![
                fixture_file("app/util.py", "def helper():\n    return 1\n"),
                fixture_file("app/main.py", "import os\nfrom app.util import helper\ndef run():\n    return os.getcwd() + str(helper())\n"),
            ]),
            multi_fixture("typescript_relative_workspace_import", vec![
                fixture_file("src/util.ts", "export function helper() {\n  return 1;\n}\n"),
                fixture_file("src/app.ts", "import { helper } from './util';\nexport function run() {\n  return helper();\n}\n"),
            ]),
            single_fixture(
                "go_standard_library",
                "main.go",
                "package main\n\nimport \"fmt\"\n\nfunc main() {\n\tfmt.Println(1)\n}\n",
            ),
        ],
        Vec::new(),
    ]
}

/// A callable and a second one calling all but one of the same `n` workspace callables fail; one sharing a single
/// callee passes. Python and TypeScript rows hold the same shape.
fn parallel_helper(n: usize) -> Fixtures {
    let util = |item: &dyn Fn(usize) -> String| (0..2 * n).map(item).collect::<String>();
    let python_util = util(&|i| format!("def f{i}():\n    return {i}\n"));
    let ts_util = util(&|i| format!("export function f{i}() {{\n  return {i};\n}}\n"));
    let owner: Vec<usize> = (0..n).collect();
    let similar: Vec<usize> = (0..n - 1).chain([n]).collect();
    let distinct: Vec<usize> = [0].into_iter().chain(n..2 * n - 1).collect();
    let join = |calls: &[usize], suffix: &str, separator: &str| {
        let names: Vec<String> = calls.iter().map(|i| format!("f{i}{suffix}")).collect();
        names.join(separator)
    };
    let python = |name: &str, calls: &[usize]| {
        let (imports, body) = (join(calls, "", ", "), join(calls, "()", " + "));
        let code = format!("from app.util import {imports}\ndef {name}():\n    return {body}\n");
        fixture_file(&format!("app/{name}.py"), &code)
    };
    let typescript = |name: &str, calls: &[usize]| {
        let (imports, body) = (join(calls, "", ", "), join(calls, "()", " + "));
        let code = format!("import {{ {imports} }} from './util';\nexport function {name}() {{\n  return {body};\n}}\n");
        fixture_file(&format!("src/{name}.ts"), &code)
    };
    let rows = |label: &str, helper: &[usize]| {
        vec![
            multi_fixture(
                &format!("python_{label}"),
                vec![
                    fixture_file("app/util.py", &python_util),
                    python("owner", &owner),
                    python("helper", helper),
                ],
            ),
            multi_fixture(
                &format!("typescript_{label}"),
                vec![
                    fixture_file("src/util.ts", &ts_util),
                    typescript("owner", &owner),
                    typescript("helper", helper),
                ],
            ),
        ]
    };
    [
        rows("all_but_one_callee_shared", &similar),
        rows("one_callee_shared", &distinct),
        Vec::new(),
    ]
}

fn reachable_stub() -> Fixtures {
    [
        vec![
            single_fixture(
                "rust_todo_reachable_from_main",
                "src/main.rs",
                "fn work() {\n    todo!(\"finish\")\n}\nfn main() {\n    work();\n}\n",
            ),
            single_fixture(
                "rust_any_feature_gate_not_exempt",
                "src/main.rs",
                "#[cfg(any(feature = \"extra\", unix))]\nfn work() {\n    todo!()\n}\nfn main() {\n    work();\n}\n",
            ),
            single_fixture(
                "python_not_implemented_reachable",
                "app/main.py",
                "def work():\n    raise NotImplementedError('later')\ndef main():\n    work()\nif __name__ == '__main__':\n    main()\n",
            ),
            single_fixture(
                "python_constant_body_reachable",
                "app/const_stub.py",
                "def work(x):\n    return True\ndef main():\n    work(1)\nif __name__ == '__main__':\n    main()\n",
            ),
        ],
        vec![
            single_fixture(
                "rust_test_only_stub",
                "src/lib.rs",
                "fn helper() {\n    todo!()\n}\n#[test]\nfn check() {\n    helper();\n}\n",
            ),
            single_fixture(
                "rust_feature_gated_stub",
                "src/main.rs",
                "#[cfg(feature = \"extra\")]\nfn work() {\n    todo!()\n}\nfn main() {\n    work();\n}\n",
            ),
            single_fixture(
                "rust_all_feature_gate_exempt",
                "src/main.rs",
                "#[cfg(all(unix, feature = \"extra\"))]\nfn work() {\n    todo!()\n}\nfn main() {\n    work();\n}\n",
            ),
            single_fixture(
                "rust_zero_arg_literal_getter",
                "src/main.rs",
                "struct Lang;\nimpl Lang {\n    fn id(&self) -> &'static str {\n        \"rust\"\n    }\n}\nfn main() {\n    let _ = Lang.id();\n}\n",
            ),
            single_fixture(
                "python_named_constant_getter",
                "app/getter.py",
                "DEFAULT = 1\ndef get_default():\n    return DEFAULT\ndef main():\n    return get_default()\n",
            ),
            single_fixture(
                "python_raise_from_not_implemented",
                "app/raise_from.py",
                "def work():\n    raise RuntimeError('x') from NotImplementedError()\ndef main():\n    work()\nif __name__ == '__main__':\n    main()\n",
            ),
            single_fixture(
                "python_fstring_reads_param",
                "app/interp.py",
                "def work(other):\n    return f\"{other}\"\ndef main():\n    return work('ok')\nif __name__ == '__main__':\n    main()\n",
            ),
        ],
        Vec::new(),
    ]
}

fn always_true_equality() -> Fixtures {
    [
        vec![
            single_fixture(
                "python_eq_returns_constant",
                "app/item.py",
                "class Item:\n    def __eq__(self, other):\n        return True\n",
            ),
            single_fixture(
                "python_eq_positional_only_separator",
                "app/item.py",
                "class Item:\n    def __eq__(self, /, other):\n        return self.x > 0\n",
            ),
            single_fixture(
                "python_eq_self_attr_same_name",
                "app/item.py",
                "class Item:\n    def __eq__(self, other):\n        return self.other > 0\n",
            ),
            single_fixture(
                "js_eq_shadowing_arrow_param",
                "app/item.js",
                "class Item {\n    equals(other) {\n        const check = other => other > 0;\n        return check(1);\n    }\n}\n",
            ),
            single_fixture(
                "rust_eq_ignores_other",
                "src/item.rs",
                "struct Item(i32);\nimpl PartialEq for Item {\n    fn eq(&self, other: &Self) -> bool {\n        self.0 > 0\n    }\n}\n",
            ),
        ],
        vec![
            single_fixture(
                "python_eq_reads_other_via_helper",
                "app/item.py",
                "def same(a, b):\n    return a == b\nclass Item:\n    def __eq__(self, other):\n        return same(self, other)\n",
            ),
            single_fixture(
                "rust_eq_reads_other",
                "src/item.rs",
                "struct Item(i32);\nimpl PartialEq for Item {\n    fn eq(&self, other: &Self) -> bool {\n        self.0 == other.0\n    }\n}\n",
            ),
            single_fixture(
                "js_eq_reads_outer_param_in_arrow",
                "app/item.js",
                "class Item {\n    equals(other) {\n        const check = x => other > x;\n        return check(1);\n    }\n}\n",
            ),
        ],
        Vec::new(),
    ]
}
