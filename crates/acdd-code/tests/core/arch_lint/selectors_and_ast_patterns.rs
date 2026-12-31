use super::*;

#[cfg(all(
    feature = "lang-rust",
    feature = "lang-typescript",
    feature = "lang-python"
))]
#[test]
fn design_depth_pass_through_and_field_leak_seam_matrix() {
    let ws = Workspace::new();
    ws.write("acdd.yaml", "roots: [.]\n");
    ws.write(
        ".acdd/lint/design_depth.yaml",
        "settings:\n  arch.design_depth.field_leak:\n    invariant: INV-DESIGN-DEPTH-LINTS\n",
    );
    ws.write(
        "crates/lib/src/lib.rs",
        r#"use std::fmt;
pub struct Meter { pub total: i32 }
pub struct Hidden { count: i32 }
fn inner(a: i32) -> i32 { a + 1 }
pub fn plain_wrapper(a: i32) -> i32 { inner(a) }
fn scaled(a: i32, k: i32) -> i32 { a * k }
pub fn rust_fixed(a: i32) -> i32 { scaled(a, 2) }
pub fn boundary_facade(a: i32) -> i32 { inner(a) }
pub fn xpkg_test_only_wrapper(a: i32) -> i32 { inner(a) }
pub fn same_pkg_tests_wrapper(a: i32) -> i32 { inner(a) }
pub fn same_pkg_example_wrapper(a: i32) -> i32 { inner(a) }
#[actix_web::get("/routed")]
pub async fn routed_wrapper(a: i32) -> i32 { inner(a) }
#[inline]
pub fn inline_wrapper(a: i32) -> i32 { inner(a) }
#[cfg(not(test))]
pub fn cfg_wrapper(a: i32) -> i32 { inner(a) }
impl fmt::Display for Meter {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result { write_total(self, f) }
}
fn write_total(m: &Meter, f: &mut fmt::Formatter<'_>) -> fmt::Result { write!(f, "{}", m.total) }
pub fn bump_hidden(h: &mut Hidden) { h.count += 1; }
mod scoped { pub struct Restricted { pub(super) count: i32, pub(crate) total: i32 } }
pub fn outside(r: &mut scoped::Restricted) { r.count += 1; r.total += 1; }
mod signals {
    pub struct Signals { publisher: i32, pub (super) spaced: i32, pub/* gap */ open: i32 }
    pub fn bump_own(s: &mut Signals) { s.publisher += 1; }
}
pub fn poke(s: &mut signals::Signals) { s.spaced += 1; s.open += 1; }
mod nest {
    pub mod deep {
        pub struct Inner { pub(super) tight: i32, pub (super) gap: i32, pub(/* c */ super) noted: i32, pub(in crate::nest) path: i32, pub(crate) wide: i32 }
    }
    pub struct Outer { pub inner: deep::Inner }
    pub fn write(o: &mut Outer) { o.inner.tight += 1; o.inner.gap += 1; o.inner.noted += 1; o.inner.path += 1; o.inner.wide += 1; }
}
"#,
    );
    ws.write(
        "crates/lib/tests/wrapper.rs",
        "#[test]\nfn caller_in_tests() { assert_eq!(lib::same_pkg_tests_wrapper(1), 2); }\n",
    );
    ws.write(
        "crates/lib/examples/demo.rs",
        "fn main() { let _ = lib::same_pkg_example_wrapper(1); }\n",
    );
    ws.write(
        "crates/app/src/main.rs",
        "use lib::Meter;\nfn main() { let _ = lib::boundary_facade(1); }\nfn bump(m: &mut Meter) { m.total += 1; }\nfn lib_adapter(a: i32) -> i32 { lib::boundary_facade(a) }\n#[test]\nfn only_a_test() { let _ = lib::xpkg_test_only_wrapper(1); }\n",
    );
    ws.write(
        "crates/lib/Cargo.toml",
        "[package]\nname = \"lib\"\nversion = \"0.1.0\"\n[dependencies]\nactix-web = \"4\"\n",
    );
    ws.write("requirements.txt", "fastapi\n");
    ws.write(
        "service.py",
        "from functools import lru_cache\nfrom fastapi import FastAPI\napp = FastAPI()\ndef py_inner(n):\n    return n + 1\n@app.get('/items')\ndef py_routed(n):\n    return py_inner(n)\ndef py_plain(n):\n    return py_inner(n)\n@lru_cache\ndef py_decorated(n):\n    return py_inner(n)\ndef py_helper(n, bias=1):\n    return n + bias\ndef py_forward_default(n):\n    return py_helper(n)\ndef py_fixed(n):\n    return py_helper(n, 2)\n",
    );
    ws.write(
        "crates/app/Cargo.toml",
        "[package]\nname = \"app\"\nversion = \"0.1.0\"\n[dependencies]\nlib = { path = \"../lib\" }\n",
    );
    ws.write(
        "package.json",
        r#"{"name":"one-package","version":"1.0.0"}"#,
    );
    ws.write(
        "web_src/impl.ts",
        "function inner(n: number): number { return n + 1; }\nexport function thinWrapper(n: number): number { return inner(n); }\nfunction logged(_target: object, _key: string): void {}\nexport class Svc { @logged decoratedWrapper(n: number): number { return inner(n); } }\nexport class Cell { public explicit: number = 0; implicit: number = 0; }\nexport function writeExternal(c: Cell): void { c.implicit += 1; c.explicit += 1; }\n",
    );
    ws.write(
        "web_lib/caller.ts",
        "import { thinWrapper } from '../web_src/impl';\nexport function dispatch(): number { return thinWrapper(1); }\n",
    );
    ws.write(
        "packages/leaf/package.json",
        r#"{"name":"leaf","version":"1.0.0","exports":"./index.ts"}"#,
    );
    ws.write(
        "packages/leaf/index.ts",
        "function inner(n: number): number { return n + 1; }\nexport function realBoundary(n: number): number { return inner(n); }\n",
    );
    ws.write(
        "packages/client/package.json",
        r#"{"name":"client","version":"1.0.0","dependencies":{"leaf":"workspace:*"}}"#,
    );
    ws.write(
        "packages/client/main.ts",
        "import { realBoundary } from '../leaf/index';\nexport function dispatch(): number { return realBoundary(1); }\nexport function leafAdapter(n: number): number { return realBoundary(n); }\n",
    );
    // Tier-2 profiles publish the same signature and visibility facts, so the same wrapper shape is reported.
    #[cfg(feature = "lang-go")]
    ws.write(
        "go_src/app.go",
        "package app\nfunc goInner(a int) int { return a + 1 }\nfunc GoWrapper(a int) int { return goInner(a) }\n",
    );
    #[cfg(feature = "lang-java")]
    ws.write(
        "java_src/Svc.java",
        "class Svc {\n  int inner(int a) { return a + 1; }\n  public int javaWrapper(int a) { return inner(a); }\n}\n",
    );
    ws.build();
    let conn = ws.open();
    let lint = crate::LintQuery::new(&conn, Some(ws.root()), &page(100, 0, None))
        .categories(&[LintCategory::Arch])
        .run()
        .unwrap();
    let hit = |rule: &str, needle: &str| {
        lint["items"].as_array().unwrap().iter().any(|v| {
            v["rule_id"] == rule && v["message"].as_str().is_some_and(|m| m.contains(needle))
        })
    };
    let pt = "arch.design_depth.pass_through";
    let fl = "arch.design_depth.field_leak";
    for (rule, needle, reported) in [
        (pt, "plain_wrapper", true),
        #[cfg(feature = "lang-go")]
        (pt, "GoWrapper", true),
        #[cfg(feature = "lang-java")]
        (pt, "javaWrapper", true),
        (pt, "xpkg_test_only_wrapper", true),
        (pt, "same_pkg_tests_wrapper", true),
        (pt, "same_pkg_example_wrapper", true),
        (pt, "thinWrapper", true),
        (pt, "boundary_facade", false),
        (pt, "realBoundary", false),
        // A declared entrypoint (any category) is exempt in Rust and Python; the same shape
        // without one, and compiler or plain decorators, are not.
        (pt, "routed_wrapper", false),
        (pt, "py_routed", false),
        (pt, "py_plain", true),
        (pt, "inline_wrapper", true),
        (pt, "cfg_wrapper", true),
        (pt, "py_decorated", true),
        (pt, "decoratedWrapper", true),
        // A wrapper adapting a callee of another manifest package is exempt in Rust and
        // TypeScript; same-package wrappers (`plain_wrapper`, `thinWrapper`) are not.
        (pt, "lib_adapter", false),
        (pt, "leafAdapter", false),
        (pt, ".fmt'", false),
        // Forwarding into a delegate's omitted default fixes nothing; passing an explicit value does.
        (pt, "py_forward_default", true),
        (pt, "py_fixed", false),
        (pt, "rust_fixed", false),
        (fl, "Cell.explicit", true),
        (fl, "Cell.implicit", true),
        (fl, "Meter.total", true),
        (fl, "Restricted.count", true),
        (fl, "Restricted.total", true),
        (fl, "Signals.spaced", true),
        (fl, "Signals.open", true),
        (fl, "Signals.publisher", false),
        (fl, "Hidden.count", false),
        (fl, "Inner.tight", true),
        (fl, "Inner.gap", true),
        (fl, "Inner.noted", true),
        (fl, "Inner.path", true),
        (fl, "Inner.wide", true),
    ] {
        assert_eq!(hit(rule, needle), reported, "{rule} {needle}: {lint}");
    }
    for (name, entrypoint) in [
        ("routed_wrapper", Some("http_route")),
        ("py_routed", Some("http_route")),
        ("py_plain", None),
        ("inline_wrapper", None),
        ("cfg_wrapper", None),
        ("py_decorated", None),
    ] {
        let persisted: Option<String> = conn
            .query_row(
                "SELECT json_extract(details,'$.entrypoint') FROM nodes WHERE name=?1",
                [name],
                |row| row.get(0),
            )
            .unwrap();
        assert_eq!(persisted.as_deref(), entrypoint, "entrypoint of {name}");
    }
    for (field, persisted, restriction, writes) in [
        ("Signals.publisher", Some(false), None, 1),
        ("Signals.spaced", None, Some("super"), 1),
        ("Signals.open", Some(true), None, 1),
        ("Inner.tight", None, Some("super"), 1),
        ("Inner.gap", None, Some("super"), 1),
        ("Inner.noted", None, Some("super"), 1),
        ("Inner.path", None, Some("in crate::nest"), 1),
        ("Inner.wide", None, Some("crate"), 1),
    ] {
        let facts: (Option<bool>, Option<String>, i64) = conn
            .query_row(
                "SELECT json_extract(f.details, '$.is_public'), \
                 json_extract(f.details, '$.restricted_visibility'), \
                 (SELECT count(*) FROM edge_occurrences e \
                  WHERE e.dst_hash = f.node_hash AND e.kind = 'mutates') \
                 FROM nodes f WHERE f.kind = 'field' AND f.qualname LIKE '%.' || ?1",
                [field],
                |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)),
            )
            .unwrap();
        assert_eq!(
            facts,
            (persisted, restriction.map(str::to_owned), writes),
            "persisted visibility and Mutates edges of {field}"
        );
    }
}

#[cfg(feature = "lang-python")]
#[test]
fn settings_overrides_and_disabled_repository_rules_reach_lint_catalog_and_eval() {
    use acdd_code::lint_contract::lint_file::architecture_from_lint_yaml;
    use acdd_code::spectrum::lint::{eval_rules, rule_catalog, RuleEvalRequest};

    let ws = Workspace::new();
    ws.write("acdd.yaml", "roots: [.]\n");
    let mut nested = String::from("def nested(items):\n    total = 0\n");
    for i in 0..7 {
        nested.push_str(&format!("{}if items:\n", "    ".repeat(i + 1)));
    }
    nested.push_str(&format!(
        "{}total += 1\n    return total\n",
        "    ".repeat(8)
    ));
    ws.write("app/nested.py", &nested);
    ws.write("app/forbidden.py", "def f():\n    forbidden()\n");
    ws.build();
    let conn = ws.open();

    let reader = acdd_code::reader::codemap::CodeMapReader::open(&ws.db(), ws.root()).unwrap();
    let cognitive = "syntax.cognitive_complexity_exceeded";
    let repo_rule = |enabled: bool| {
        format!("rules:\n  - id: ARCH-NO-FORBIDDEN\n    enabled: {enabled}\n    kind: ast_pattern\n    from: {{ paths: [\"app/**\"], languages: [\"python\"] }}\n    ast_pattern: \"forbidden()\"\n    examples:\n      fail:\n        - path: app/x.py\n          code: \"forbidden()\\n\"\n")
    };
    let raised = format!("settings:\n  {cognitive}:\n    max_cognitive_complexity: 40\n");
    let off = format!("settings:\n  {cognitive}:\n    enabled: false\n");
    // (label, lint yaml, cognitive finding expected, repository rule finding expected)
    let cases = [
        ("defaults", repo_rule(true), true, true),
        (
            "limit_raised",
            format!("{raised}{}", repo_rule(true)),
            false,
            true,
        ),
        (
            "rule_disabled",
            format!("{off}{}", repo_rule(true)),
            false,
            true,
        ),
        ("repository_rule_disabled", repo_rule(false), true, false),
    ];
    for (label, yaml, cognitive_expected, repo_expected) in cases {
        let arch = architecture_from_lint_yaml(&[("t.yaml", &yaml)]).unwrap();
        let res = crate::LintQuery::new(&conn, Some(ws.root()), &page(100, 0, None))
            .categories(&[LintCategory::Syntax, LintCategory::Arch])
            .arch(&arch)
            .run()
            .unwrap();
        let reported = |id: &str| {
            res["items"]
                .as_array()
                .unwrap()
                .iter()
                .any(|v| v["rule_id"] == id)
        };
        assert_eq!(reported(cognitive), cognitive_expected, "{label}: {res}");
        assert_eq!(
            reported("ARCH-NO-FORBIDDEN"),
            repo_expected,
            "{label}: {res}"
        );

        let catalog = rule_catalog(Some(&reader), Some(&arch), None, None, None).unwrap();
        let active = |id: &str| catalog.rules.iter().any(|r| r.id == id);
        let disabled = |id: &str| catalog.disabled_rules.iter().any(|d| d.id == id);
        assert_eq!(
            active(cognitive),
            cognitive_expected || label == "limit_raised",
            "{label}"
        );
        assert_eq!(disabled(cognitive), label == "rule_disabled", "{label}");
        assert_eq!(active("ARCH-NO-FORBIDDEN"), repo_expected, "{label}");
        assert_eq!(disabled("ARCH-NO-FORBIDDEN"), !repo_expected, "{label}");

        let eval = eval_rules(&RuleEvalRequest {
            reader: None,
            architecture: Some(&arch),
            rule_ids: Some(&repository_rule_ids(&arch)),
            link_fn: acdd_code::linker::link_compact_with_typed_registry,
        })
        .unwrap();
        assert_eq!(
            eval["summary"]["rules_evaluated"],
            u64::from(repo_expected),
            "{label}: {eval}"
        );
        assert_eq!(eval["summary"]["errors"], 0, "{label}: {eval}");
        // The built-in rule's embedded examples follow its resolved settings; a disabled rule has none evaluated.
        let cognitive_eval = eval_rules(&RuleEvalRequest {
            reader: None,
            architecture: Some(&arch),
            rule_ids: Some(&[cognitive.to_owned()]),
            link_fn: acdd_code::linker::link_compact_with_typed_registry,
        })
        .unwrap();
        assert_eq!(
            cognitive_eval["summary"]["errors"], 0,
            "{label}: {cognitive_eval}"
        );
        assert_eq!(
            cognitive_eval["summary"]["rules_evaluated"],
            u64::from(label != "rule_disabled"),
            "{label}: {cognitive_eval}"
        );
    }

    // The catalog shows effective values and the declaring file for overrides, defaults without a source.
    let setting = |yaml: &str, name: &str| {
        let arch = architecture_from_lint_yaml(&[("t.yaml", yaml)]).unwrap();
        let catalog = rule_catalog(None, Some(&arch), None, None, None).unwrap();
        let entry = catalog.rules.iter().find(|r| r.id == cognitive).unwrap();
        entry
            .settings
            .iter()
            .find(|s| s.name == name)
            .map(|s| (s.value.clone(), s.source.clone()))
    };
    // Unsupported languages come from profile facts and extend the existing description; full coverage adds none.
    let description = |id: &str| {
        let arch = architecture_from_lint_yaml(&[("t.yaml", "")]).unwrap();
        let catalog = rule_catalog(None, Some(&arch), None, None, None).unwrap();
        catalog
            .rules
            .into_iter()
            .find(|r| r.id == id)
            .unwrap()
            .description
            .unwrap()
    };
    let tier2 = cfg!(feature = "lang-go");
    for (rule, unsupported, supported) in [
        (
            "arch.design_depth.field_leak",
            vec!["bash", "sql"],
            vec!["rust", "python"],
        ),
        (
            "arch.design_depth.pass_through",
            vec!["bash", "sql"],
            vec!["python"],
        ),
        ("dead_tails.unreachable", vec![], vec!["bash", "sql"]),
    ] {
        let text = description(rule);
        let listed = text
            .split("Unsupported languages:")
            .nth(1)
            .unwrap_or_default();
        assert_eq!(
            text.contains("Unsupported languages:"),
            !unsupported.is_empty(),
            "{text}"
        );
        for language in unsupported {
            assert!(listed.contains(language), "{text}");
        }
        for language in supported {
            assert!(!listed.contains(language), "{text}");
        }
        // Tier-2 profiles publish signatures but no value-flow mutations.
        assert_eq!(
            listed.contains("go"),
            tier2 && rule.ends_with("field_leak"),
            "{text}"
        );
    }
    assert_eq!(
        setting("", "max_cognitive_complexity").map(|(v, s)| (serde_json::to_value(v).unwrap(), s)),
        Some((json!(20), None))
    );
    assert_eq!(
        setting(&raised, "max_cognitive_complexity")
            .map(|(v, s)| (serde_json::to_value(v).unwrap(), s)),
        Some((json!(40), Some("t.yaml".to_owned())))
    );
}

#[test]
fn selector_fact_predicates_validate_fail_closed_and_select_through_real_producers_matrix() {
    use acdd_code::lint_contract::lint_file::architecture_from_lint_yaml;
    use acdd_code::lint_contract::validate_lint_file_yaml;
    use acdd_code::spectrum::lint::{eval_rules, RuleEvalRequest};
    use acdd_core::contracts::facts::{
        EdgeKind, EntrypointCategory, NodeDetailKey, NodeKind, TestRole, Visibility,
    };

    let rule = |top: &str, from: &str| {
        format!("rules:\n  - id: R1\n    kind: forbid_dependency\n    {top}\n    from: {{ {from} }}\n    to: {{ symbols: [\"callee\"] }}\n")
    };
    // 1. Unknown values fail closed, listing the valid ones, through every ingress that owns selector parsing.
    let vocabularies: [(&str, Vec<&str>); 6] = [
        (
            "node_kinds",
            NodeKind::ALL.iter().map(|v| v.as_str()).collect(),
        ),
        (
            "visibility",
            Visibility::ALL.iter().map(|v| v.as_str()).collect(),
        ),
        (
            "test_roles",
            TestRole::ALL.iter().map(|v| v.as_str()).collect(),
        ),
        (
            "entrypoint_categories",
            EntrypointCategory::ALL.iter().map(|v| v.as_str()).collect(),
        ),
        (
            "details_keys",
            NodeDetailKey::ALL.iter().map(|v| v.as_str()).collect(),
        ),
        (
            "edge_kinds",
            EdgeKind::ALL.iter().map(|v| v.as_str()).collect(),
        ),
    ];
    let ws = Workspace::new();
    for (key, valid) in &vocabularies {
        let yaml = if *key == "edge_kinds" {
            rule("edge_kinds: [bogus_value]", "paths: [\"src/**\"]")
        } else {
            rule("", &format!("paths: [\"src/**\"], {key}: [bogus_value]"))
        };
        let errors = [
            architecture_from_lint_yaml(&[("t.yaml", &yaml)])
                .unwrap_err()
                .to_string(),
            validate_lint_file_yaml("t.yaml", &yaml)
                .unwrap_err()
                .to_string(),
        ];
        for message in errors {
            assert!(message.contains("bogus_value"), "{key}: {message}");
            assert!(
                valid.iter().all(|name| message.contains(name)),
                "{key}: {message}"
            );
        }
        assert!(validate_lint_file_yaml("t.yaml", &rule("", "paths: [\"src/**\"]")).is_ok());
    }
    // A selector with only the new predicates is a valid, non-empty selector.
    for (key, valid) in &vocabularies[..5] {
        let yaml = rule("", &format!("{key}: [{}]", valid[0]));
        validate_lint_file_yaml("t.yaml", &yaml).unwrap();
    }
    // Wire names are case-sensitive, and an empty list is no positive criterion.
    for from in ["details_keys: [Async]", "details_keys: []"] {
        validate_lint_file_yaml("t.yaml", &rule("", from)).unwrap_err();
    }
    // acdd-rule documentation blocks decode through the same selector type.
    ws.write("acdd.yaml", "roots: [.]\n");
    ws.write("src/app.py", "def callee():\n    return 1\n");
    ws.write(
        "docs/rules.md",
        "# Rules\n\n```acdd-rule\nid: DOC-BAD\nkind: forbid_dependency\nfrom: { node_kinds: [bogus_value] }\nto: { symbols: [callee] }\n```\n\n```acdd-rule\nid: DOC-BAD-KEY\nkind: forbid_dependency\nfrom: { details_keys: [bogus_key] }\nto: { symbols: [callee] }\n```\n",
    );
    ws.build();
    let conn = ws.open();
    let lint = crate::LintQuery::new(&conn, Some(ws.root()), &page(50, 0, None))
        .categories(&[LintCategory::Docs])
        .run()
        .unwrap();
    let message = lint["items"].to_string();
    assert!(
        message.contains("docs.stored_error")
            && message.contains("bogus_value")
            && message.contains("bogus_key")
            && message.contains("`function`"),
        "{message}"
    );

    // 2. Each predicate selects exactly the intended facts emitted by the real producers.
    let py = "def callee():\n    return 1\n\ndef _hidden():\n    return callee()\n\ndef shown():\n    return callee()\n\nclass K:\n    def m(self):\n        return callee()\n";
    let py_no_class = py.split("\nclass K").next().unwrap();
    let py_public_only = "def callee():\n    return 1\n\ndef shown():\n    return callee()\n";
    let py_private_only = "def callee():\n    return 1\n\ndef _hidden():\n    return callee()\n";
    let tests_helper = "def callee():\n    return 1\n\ndef helper():\n    return callee()\n";
    let tests_case = "def callee():\n    return 1\n\ndef test_case_fn():\n    return callee()\n";
    let rust_main = "fn helper() {}\nfn main() { helper(); }\nfn other() { helper(); }\n";
    let rust_other = "fn helper() {}\nfn main() {}\nfn other() { helper(); }\n";
    let fastapi_plain = "from fastapi import FastAPI\napp = FastAPI()\n\ndef helper():\n    return 1\n\ndef hello():\n    return helper()\n";
    let fastapi_registered = fastapi_plain.replace("def hello", "@app.get(\"/hello\")\ndef hello");
    let fastapi_registered = fastapi_registered.as_str();
    let py_async = "def callee():\n    return 1\n\nasync def shown():\n    return callee()\n";
    let rust_decorated = "fn helper() {}\n#[inline]\nfn m() { helper(); }\n";
    let rust_plain = "fn helper() {}\nfn m() { helper(); }\n";
    #[cfg(feature = "lang-typescript")]
    let (ts_decorated, ts_plain) = (
        "function helper() {}\nclass S {\n  @Get('x')\n  m() { helper(); }\n}\n",
        "function helper() {}\nclass S {\n  m() { helper(); }\n}\n",
    );
    let rust_semantic = "fn helper() {}\nfn m(x: u32) { let x = 2; helper(); }\n";
    let rust_wild = "fn helper() {}\nfn m(_: i32) { helper(); }\n";
    // (selector, path, fail source, pass source): the pass source differs only in the selected fact.
    let rows = [
        ("node_kinds: [method]", "src/app.py", py, py_no_class),
        (
            "visibility: [private]",
            "src/app.py",
            py_private_only,
            py_public_only,
        ),
        (
            "visibility: [public]",
            "src/app.py",
            py_public_only,
            py_private_only,
        ),
        (
            "test_roles: [test_helper]",
            "tests/test_app.py",
            tests_helper,
            tests_case,
        ),
        (
            "test_roles: [test_case]",
            "tests/test_app.py",
            tests_case,
            tests_helper,
        ),
        (
            "entrypoint_categories: [main]",
            "src/main.rs",
            rust_main,
            rust_other,
        ),
        // Registration-derived category: the persisted index projects it from the `handles` edge.
        (
            "entrypoint_categories: [http_route]",
            "src/app.py",
            fastapi_registered,
            fastapi_plain,
        ),
        // Persisted details keys: present keys match, stripped values (`async: false`) and absent keys do not.
        ("details_keys: [async]", "src/app.py", py_async, py_no_class),
        // TypeScript decorators persist as `decorators` metadata.
        #[cfg(feature = "lang-typescript")]
        (
            "decorators: [\"Get('x')\"]",
            "src/app.ts",
            ts_decorated,
            ts_plain,
        ),
        (
            "details_keys: [decorators, async]",
            "src/lib.rs",
            rust_decorated,
            rust_plain,
        ),
        (
            "details_keys: [entrypoint]",
            "src/main.rs",
            rust_main,
            rust_other,
        ),
        // Typed semantic keys persist with the node, so each selects a typed, shadowing caller.
        (
            "details_keys: [bindings]",
            "src/lib.rs",
            rust_semantic,
            rust_wild,
        ),
        (
            "details_keys: [rebindings]",
            "src/lib.rs",
            rust_semantic,
            rust_wild,
        ),
        (
            "details_keys: [param_types]",
            "src/lib.rs",
            rust_wild,
            rust_plain,
        ),
    ];
    let mut yaml = String::from("rules:\n");
    for (i, (selector, path, fail, pass)) in rows.iter().enumerate() {
        let indent = |code: &str| {
            code.lines()
                .map(|l| format!("            {l}\n"))
                .collect::<String>()
        };
        yaml.push_str(&format!("  - id: SEL-{i}\n    kind: forbid_dependency\n    include_tests: true\n    from: {{ paths: [\"src/**\", \"tests/**\"], {selector} }}\n    to: {{ symbols: [\"callee\", \"helper\"] }}\n    examples:\n      fail:\n        - path: {path}\n          code: |\n{}      pass:\n        - path: {path}\n          code: |\n{}", indent(fail), indent(pass)));
    }
    yaml.push_str("  - id: SEL-EXT\n    kind: forbid_dependency\n    from: { paths: [\"src/**\"], node_kinds: [method] }\n    to: { external_symbols: [\"std::fs\"] }\n    examples:\n      fail:\n        - path: src/io.rs\n          code: \"struct S;\\nimpl S { fn m(&self) { let _ = std::fs::read(\\\"a\\\"); } }\\n\"\n      pass:\n        - path: src/io.rs\n          code: \"fn f() { let _ = std::fs::read(\\\"a\\\"); }\\n\"\n");
    // must_implement applies the whole target selector: an unresolved trait satisfies a name-only target (or one whose languages match the impl file), never one with details_keys or decorators.
    let unresolved_impl = "pub struct Candidate;\nimpl Needed for Candidate {}\n";
    for (id, target, side) in [
        ("MI-NAME", "symbols: [Needed]", "pass"),
        ("MI-LANG", "symbols: [Needed], languages: [rust]", "pass"),
        (
            "MI-OTHER-LANG",
            "symbols: [Needed], languages: [python]",
            "fail",
        ),
        (
            "MI-DECORATORS",
            "symbols: [Needed], decorators: [derive]",
            "fail",
        ),
        (
            "MI-KEYS",
            "symbols: [Needed], details_keys: [async]",
            "fail",
        ),
    ] {
        yaml.push_str(&format!("  - id: {id}\n    kind: must_implement\n    from: {{ paths: [\"src/**\"] }}\n    to: {{ {target} }}\n    examples:\n      {side}:\n        - path: src/lib.rs\n          code: {unresolved_impl:?}\n"));
    }
    // Both qualified spellings select the same module-qualified target through SymbolSelector.
    let qualified = "mod api { pub fn Foo() {} }\npub fn caller() { api::Foo(); }\n";
    for (id, symbol) in [("SYM-DOT", "api.Foo"), ("SYM-PATH", "api::Foo")] {
        yaml.push_str(&format!("  - id: {id}\n    kind: forbid_dependency\n    from: {{ paths: [\"src/**\"] }}\n    to: {{ symbols: [\"{symbol}\"] }}\n    examples:\n      fail:\n        - path: src/suffix.rs\n          code: {qualified:?}\n"));
    }
    // doc_integrity honors node facts: a document file has no function node, so that selector claims nothing.
    let doc = "# Arch\n> - INV-UNENFORCED-EVAL: rule without executable backing.\n";
    for (id, selector, side) in [
        ("SEL-DOC-DOCUMENT", "node_kinds: [document]", "fail"),
        ("SEL-DOC-FUNCTION", "node_kinds: [function]", "pass"),
        ("SEL-DOC-KEYS", "details_keys: [async]", "pass"),
    ] {
        yaml.push_str(&format!("  - id: {id}\n    severity: error\n    kind: doc_integrity\n    from: {{ paths: [\"docs/**\"], {selector} }}\n    examples:\n      {side}:\n        - path: docs/arch.md\n          code: {doc:?}\n"));
    }
    let arch = architecture_from_lint_yaml(&[("t.yaml", &yaml)]).unwrap();
    let eval = eval_rules(&RuleEvalRequest {
        reader: None,
        architecture: Some(&arch),
        rule_ids: Some(&repository_rule_ids(&arch)),
        link_fn: acdd_code::linker::link_compact_with_typed_registry,
    })
    .unwrap();
    assert_eq!(
        eval["summary"]["fixtures_total"],
        2 * rows.len() + 12,
        "{eval:#}"
    );
    assert_eq!(
        eval["summary"]["fixtures_passed"],
        2 * rows.len() + 12,
        "{eval:#}"
    );
}

/// Stored `nodes.details` with a blank (null, "", [], {}) typed semantic value never selects `details_keys`; a
/// populated control does. The real extractors cannot emit these raw values, so the rows are written to storage.
#[test]
fn persisted_lint_ignores_blank_typed_semantic_values_in_stored_details() {
    use acdd_code::lint_contract::lint_file::architecture_from_lint_yaml;
    let blanks = [
        ("raw_null", "null"),
        ("raw_empty_str", "\"\""),
        ("raw_empty_list", "[]"),
        ("raw_empty_map", "{}"),
    ];
    let control = r#"{"bindings":["v"],"rebindings":["v"],"param_types":{"x":"u32"}}"#;
    let callees: Vec<String> = blanks
        .iter()
        .map(|(name, _)| (*name).to_owned())
        .chain(["raw_value".to_owned()])
        .collect();
    let raw = callees
        .iter()
        .map(|name| format!("pub fn {name}() {{}}\n"))
        .collect::<String>();
    let user = callees
        .iter()
        .map(|name| format!("    crate::raw::{name}();\n"))
        .collect::<String>();
    let ws = Workspace::with_files(&[
        ("src/lib.rs", "pub mod raw;\npub mod user;\n"),
        ("src/raw.rs", raw.as_str()),
        (
            "src/user.rs",
            format!("pub fn user() {{\n{user}}}\n").as_str(),
        ),
    ]);
    ws.build();
    let conn = rusqlite::Connection::open(ws.db()).unwrap();
    for (name, blank) in blanks {
        let details =
            format!(r#"{{"bindings":{blank},"rebindings":{blank},"param_types":{blank}}}"#);
        conn.execute(
            "UPDATE nodes SET details=?1 WHERE name=?2",
            [details.as_str(), name],
        )
        .unwrap();
    }
    conn.execute(
        "UPDATE nodes SET details=?1 WHERE name='raw_value'",
        [control],
    )
    .unwrap();
    let mut yaml = String::from("rules:\n");
    for key in ["bindings", "rebindings", "param_types"] {
        for name in &callees {
            yaml.push_str(&format!("  - id: RAW-{key}-{name}\n    kind: forbid_dependency\n    from: {{ paths: [\"src/user.rs\"] }}\n    to: {{ symbols: [{name}], details_keys: [{key}] }}\n"));
        }
    }
    let arch = architecture_from_lint_yaml(&[("t.yaml", &yaml)]).unwrap();
    let lint = crate::LintQuery::new(&conn, Some(ws.root()), &page(100, 0, None))
        .categories(&[LintCategory::Arch])
        .arch(&arch)
        .run()
        .unwrap();
    let hits: BTreeSet<&str> = lint["items"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(|item| item["rule_id"].as_str())
        .filter(|id| id.starts_with("RAW-"))
        .collect();
    let expected: BTreeSet<String> = ["bindings", "rebindings", "param_types"]
        .iter()
        .map(|key| format!("RAW-{key}-raw_value"))
        .collect();
    assert_eq!(
        hits,
        expected.iter().map(String::as_str).collect::<BTreeSet<_>>(),
        "{lint:#}"
    );
}

#[cfg(all(
    feature = "lang-rust",
    feature = "lang-python",
    feature = "lang-typescript"
))]
#[test]
fn ast_pattern_combinators_and_node_scope_match_exact_spans_across_languages_matrix() {
    use acdd_code::lint_contract::lint_file::architecture_from_lint_yaml;
    use acdd_code::spectrum::lint::{eval_rules, RuleEvalRequest};

    let call = |line: u64, text: &str| (line, text.to_owned());
    let (any, bar, foo) = ("['foo($$$)', 'bar($$$)']", "'bar($$$)'", "'foo($$$)'");
    // (rule id, combinator, expected (line, matched text)) over `foo(); bar()` and `foo(bar())`.
    let combinators = [
        (
            "ANY",
            "{ any_of: ['foo($$$)', 'bar($$$)', 'foo($$$)'] }".to_owned(),
            vec![
                call(1, "foo()"),
                call(1, "bar()"),
                call(2, "foo(bar())"),
                call(2, "bar()"),
            ],
        ),
        (
            "NOT",
            format!("{{ any_of: {any}, not: {bar} }}"),
            vec![call(1, "foo()"), call(2, "foo(bar())")],
        ),
        (
            "INSIDE",
            format!("{{ pattern: {bar}, inside: {foo} }}"),
            vec![call(2, "bar()")],
        ),
        (
            "HAS",
            format!("{{ pattern: {foo}, has: {bar} }}"),
            vec![call(2, "foo(bar())")],
        ),
        (
            "ALL",
            format!("{{ any_of: {any}, not: {bar}, has: {bar} }}"),
            vec![call(2, "foo(bar())")],
        ),
        (
            "NESTED",
            format!("{{ pattern: {bar}, inside: {{ pattern: {foo}, has: {bar} }} }}"),
            vec![call(2, "bar()")],
        ),
    ];
    let langs = [
        ("rust", "rs", "fn a() { foo(); bar(); }\nfn b() { foo(bar()); }\n", "fn target() {\n    foo();\n}\nfn other() {\n    foo();\n}\n#[cfg(test)]\nmod tests {\n    fn target() {\n        foo();\n    }\n}\n"),
        ("python", "py", "def a(): foo(); bar()\ndef b(): foo(bar())\n", "def target():\n    foo()\ndef other():\n    foo()\n"),
        ("typescript", "ts", "function a() { foo(); bar(); }\nfunction b() { foo(bar()); }\n", "function target() {\n  foo();\n}\nfunction other() {\n  foo();\n}\n"),
    ];
    let ws = Workspace::new();
    ws.write("acdd.yaml", "roots: [.]\n");
    let mut yaml = String::from("rules:\n");
    for (lang, ext, combo_src, scoped_src) in langs {
        let (p, s) = match lang {
            "rust" => ("fn ", "() { foo(); }"),
            "python" => ("def ", "(): foo()"),
            _ => ("function ", "() { foo(); }"),
        };
        let (fail, pass) = (format!("{p}target{s}\n"), format!("{p}other{s}\n"));
        ws.write(format!("src/combo_{ext}/m.{ext}"), combo_src);
        ws.write(format!("src/scoped_{ext}/m.{ext}"), scoped_src);
        for (name, pattern, _) in &combinators {
            yaml.push_str(&format!("  - id: {name}-{lang}\n    kind: ast_pattern\n    from: {{ paths: [\"src/combo_{ext}/**\"], languages: [\"{lang}\"] }}\n    ast_pattern: {pattern}\n"));
        }
        let scoped_ids = if lang == "rust" {
            vec![("SCOPED", false), ("TESTS", true)]
        } else {
            vec![("SCOPED", false)]
        };
        for (id, include_tests) in scoped_ids {
            yaml.push_str(&format!("  - id: {id}-{lang}\n    kind: ast_pattern\n    include_tests: {include_tests}\n    from: {{ paths: [\"src/scoped_{ext}/**\"], languages: [\"{lang}\"], symbols: [target], node_kinds: [function] }}\n    ast_pattern: 'foo($$$)'\n    examples:\n      fail:\n        - path: src/scoped_{ext}/x.{ext}\n          code: {fail:?}\n      pass:\n        - path: src/scoped_{ext}/y.{ext}\n          code: {pass:?}\n"));
        }
    }
    ws.write(
        "src/scoped_rs/multi.rs",
        "fn target() {} fn other() { foo(\n1); }\n",
    );
    ws.write(".acdd/lint/t.yaml", &yaml);
    ws.build();
    let conn = ws.open();
    let res = crate::LintQuery::new(&conn, Some(ws.root()), &page(100, 0, None))
        .categories(&[LintCategory::Arch])
        .run()
        .unwrap();
    let hits = |rule: &str| -> Vec<(u64, String)> {
        let text = |m: &str| m.split('`').nth(1).unwrap_or_default().to_owned();
        let mut found: Vec<_> = res["items"]
            .as_array()
            .unwrap()
            .iter()
            .filter(|v| v["rule_id"] == rule)
            .map(|v| {
                (
                    v["line"].as_u64().unwrap(),
                    text(v["message"].as_str().unwrap()),
                )
            })
            .collect();
        found.sort();
        found
    };
    for (lang, ..) in langs {
        for (name, _, want) in &combinators {
            let mut want = want.clone();
            want.sort();
            assert_eq!(hits(&format!("{name}-{lang}")), want, "{name}-{lang}");
        }
        assert_eq!(
            hits(&format!("SCOPED-{lang}")),
            vec![call(2, "foo()")],
            "{lang}: {res}"
        );
    }
    assert_eq!(
        hits("TESTS-rust"),
        vec![call(2, "foo()"), call(10, "foo()")],
        "{res}"
    );

    let arch = architecture_from_lint_yaml(&[("t.yaml", &yaml)]).unwrap();
    let eval = eval_rules(&RuleEvalRequest {
        reader: None,
        architecture: Some(&arch),
        rule_ids: Some(&repository_rule_ids(&arch)),
        link_fn: acdd_code::linker::link_compact_with_typed_registry,
    })
    .unwrap();
    assert_eq!(eval["summary"]["fixtures_total"], 8, "{eval}");
    assert_eq!(eval["summary"]["errors"], 0, "{eval}");
}

#[cfg(feature = "lang-rust")]
#[test]
fn ast_pattern_strict_limits_fail_closed_on_every_leaf_and_plain_strings_keep_catalog_shape() {
    use acdd_code::lint_contract::lint_file::architecture_from_lint_yaml;
    use acdd_code::spectrum::lint::rule_catalog;

    let ws = Workspace::new();
    ws.write("acdd.yaml", "roots: [.]\n");
    ws.write(
        "src/big.rs",
        &format!("fn big() {{\n{}    g();\n}}\n", "    f();\n".repeat(10_001)),
    );
    ws.build();
    let conn = ws.open();
    // (label, ast_pattern, strict lint must fail closed naming the rule and file)
    let cases = [
        ("plain_string", "'g($$$)'", false),
        ("plain_leaf_limit", "'f($$$)'", true),
        (
            "not_leaf_limit",
            "{ pattern: 'g($$$)', not: 'f($$$)' }",
            true,
        ),
        (
            "inside_leaf_limit",
            "{ pattern: 'g($$$)', inside: 'f($$$)' }",
            true,
        ),
        (
            "has_leaf_limit",
            "{ pattern: 'g($$$)', has: 'f($$$)' }",
            true,
        ),
        (
            "any_of_leaf_limit",
            "{ any_of: ['g($$$)', 'f($$$)'] }",
            true,
        ),
        ("uncompilable_leaf", "{ any_of: ['g($$$)', '((('] }", true),
    ];
    for (label, pattern, fails) in cases {
        let yaml = format!("rules:\n  - id: R-{label}\n    kind: ast_pattern\n    from: {{ paths: [\"src/**\"], languages: [rust] }}\n    ast_pattern: {pattern}\n");
        let arch = architecture_from_lint_yaml(&[("t.yaml", &yaml)]).unwrap();
        let outcome = crate::LintQuery::new(&conn, Some(ws.root()), &page(100, 0, None))
            .categories(&[LintCategory::Arch])
            .arch(&arch)
            .run();
        assert_eq!(outcome.is_err(), fails, "{label}: {outcome:?}");
        if fails {
            let err = outcome.unwrap_err().to_string();
            assert!(
                err.contains(&format!("R-{label}")) && err.contains("src/big.rs"),
                "{label}: {err}"
            );
        }
        let catalog = rule_catalog(None, Some(&arch), None, None, None).unwrap();
        let shown = &catalog
            .rules
            .iter()
            .find(|r| r.id == format!("R-{label}"))
            .unwrap()
            .selectors;
        let expected = serde_yaml::from_str::<serde_json::Value>(pattern).unwrap();
        assert_eq!(shown.as_ref().unwrap()["ast_pattern"], expected, "{label}");
    }
}

#[cfg(feature = "lang-typescript")]
#[test]
fn ast_pattern_strict_grammar_compile_failure_names_rule_and_file() {
    use acdd_code::lint_contract::lint_file::architecture_from_lint_yaml;

    let ws = Workspace::new();
    for (path, body) in [
        ("acdd.yaml", "roots: [.]\n"),
        ("src/a.ts", "foo(1);\n"),
        ("src/b.tsx", "foo(1);\n"),
    ] {
        ws.write(path, body);
    }
    ws.build();
    let yaml = "rules:\n  - id: TS-BAD\n    kind: ast_pattern\n    from: { paths: [\"src/*\"], languages: [typescript] }\n    ast_pattern: { any_of: ['foo($$$)', '<Foo>bar'] }\n";
    let arch = architecture_from_lint_yaml(&[("t.yaml", yaml)]).unwrap();
    let err = crate::LintQuery::new(&ws.open(), Some(ws.root()), &page(100, 0, None))
        .categories(&[LintCategory::Arch])
        .arch(&arch)
        .run()
        .unwrap_err()
        .to_string();
    assert!(err.contains("TS-BAD") && err.contains("src/b.tsx"), "{err}");
}

#[test]
fn malformed_ast_pattern_shapes_report_rule_id_and_field_in_lint_files_and_acdd_rule_blocks() {
    use acdd_code::lint_contract::validate_lint_file_yaml;

    let deep_path = format!(
        "ast_pattern{} nests combinators deeper than 16 levels",
        ".not".repeat(16)
    );
    let deep = (0..16).fold("{ pattern: x }".to_owned(), |inner, _| {
        format!("{{ pattern: x, not: {inner} }}")
    });
    // (ast_pattern YAML, diagnostic fragment, exact lint-file and fenced-block messages for the parser-level row, which names no rule id)
    let rows = vec![
        (
            "42",
            "ast_pattern must be a pattern string or an object",
            None,
        ),
        (
            "{ pattern: 7 }",
            "ast_pattern.pattern must be a string",
            None,
        ),
        (
            "{ any_of: 'foo()' }",
            "ast_pattern.any_of must be a list",
            None,
        ),
        (
            "{ pattern: 'foo()', not: 42 }",
            "ast_pattern.not must be a pattern string or an object",
            None,
        ),
        (
            "{ any_of: ['a'], pattern: null }",
            "ast_pattern.pattern must not be null",
            None,
        ),
        (
            "{ pattern: 'a', any_of: null }",
            "ast_pattern.any_of must not be null",
            None,
        ),
        (
            "{ pattern: 'a', not: null }",
            "ast_pattern.not must not be null",
            None,
        ),
        (
            "{ pattern: 'a', inside: null }",
            "ast_pattern.inside must not be null",
            None,
        ),
        (
            "{ any_of: ['a', { pattern: 'b', has: null }] }",
            "ast_pattern.any_of[1].has must not be null",
            None,
        ),
        ("'   '", "ast_pattern must not be an empty pattern", None),
        (
            "{ any_of: ['foo()', { pattern: 'bar()', not: { pattern: '  ' } }] }",
            "ast_pattern.any_of[1].not.pattern must not be empty",
            None,
        ),
        (
            "{ any_of: ['foo()', { pattern: 'bar()', not: { any_of: [] } }] }",
            "ast_pattern.any_of[1].not.any_of must not be empty",
            None,
        ),
        (
            "{ any_of: ['foo()', { has: 'bar()' }] }",
            "ast_pattern.any_of[1] requires 'pattern' or a non-empty 'any_of'",
            None,
        ),
        (
            "{ pattern: 'a', any_of: ['b'] }",
            "ast_pattern sets both 'pattern' and 'any_of'",
            None,
        ),
        (
            "{ pattern: 'foo()', inside: { bogus: 'bar()' } }",
            "ast_pattern.inside.bogus is an unknown field",
            None,
        ),
        (
            "{ pattern: 'foo()', inside: { ? [bogus, nested] : 'bar()' } }",
            "ast_pattern.inside keys must be strings",
            None,
        ),
        (
            "{ pattern: 'foo()', inside: { !key pattern: 'bar()' } }",
            "ast_pattern.inside keys must be strings",
            None,
        ),
        (
            "{ pattern: 'foo()', inside: !pattern 'bar()' }",
            "ast_pattern.inside must be a pattern string or an object",
            None,
        ),
        (deep.as_str(), deep_path.as_str(), None),
        (
            "{ pattern: 'foo()', inside: { pattern: 'bar()', pattern: 'baz()' } }",
            "ast_pattern.inside: duplicate entry with key \"pattern\" at line",
            Some((
                "invalid lint file 't.yaml': rules[0].ast_pattern.inside: duplicate entry with key \"pattern\" at line 5 column 46",
                "invalid acdd-rule YAML: ast_pattern.inside: duplicate entry with key \"pattern\" at line 4 column 42",
            )),
        ),
    ];
    let zones = BTreeSet::new();
    for (pattern, expected, exact) in rows {
        let yaml = format!("rules:\n  - id: R-SHAPE\n    kind: ast_pattern\n    from: {{ paths: [\"src/**\"] }}\n    ast_pattern: {pattern}\n");
        let lint_err = validate_lint_file_yaml("t.yaml", &yaml)
            .unwrap_err()
            .to_string();
        let doc = format!("# Rules\n\n```acdd-rule\nid: R-SHAPE\nkind: ast_pattern\nfrom: {{ paths: [\"src/**\"] }}\nast_pattern: {pattern}\n```\n");
        let extracted =
            docs::extract_with_details_with_zones("docs/r.md", &doc, 0.0, &[], Some(&zones))
                .unwrap();
        let block_errors = &extracted[0].1["arch_rule_errors"];
        let block_err = block_errors
            .as_array()
            .unwrap()
            .iter()
            .filter_map(|e| e["message"].as_str())
            .collect::<Vec<_>>()
            .join("\n");
        assert!(
            lint_err.contains(expected),
            "lint file {pattern}: {lint_err}"
        );
        assert!(
            block_err.contains(expected),
            "acdd-rule {pattern}: {block_err}"
        );
        match exact {
            // Parser-level rejection happens before the rule id exists: exact source locations.
            Some((lint_location, block_location)) => {
                assert!(lint_err.contains(lint_location), "{lint_err}");
                assert!(block_err.contains(block_location), "{block_err}");
                assert_eq!(block_errors[0]["line"], 3, "{block_err}");
            }
            None => {
                assert!(lint_err.contains("rule 'R-SHAPE'"), "{lint_err}");
                assert!(block_err.contains("rule 'R-SHAPE'"), "{block_err}");
            }
        }
    }
}
