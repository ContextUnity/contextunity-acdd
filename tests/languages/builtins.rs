use crate::languages::harness::ExtractorHarness;
use acdd_index::languages;

#[cfg(any(feature = "lang-python", feature = "lang-rust"))]
fn assert_builtin_calls(path: &str, language: &str, names: &[&str], source: &str) {
    let profile = languages::require(language).unwrap();
    for name in names {
        assert!(profile.builtin(name), "missing {language} builtin {name}");
    }
    let graph = ExtractorHarness::for_lang(language)
        .at_path(path)
        .linked(source);
    let facts = &graph.facts;
    assert!(facts.errors.is_empty(), "{:?}", facts.errors);
    for name in names {
        let coverage = graph
            .coverage
            .iter()
            .find(|c| c.expression == *name)
            .unwrap_or_else(|| panic!("missing call coverage for {name}: {:?}", graph.coverage));
        assert_eq!(coverage.status, "external", "{name}: {coverage:#?}");
        assert!(
            coverage.evidence.contains("Python standard library"),
            "{name}: {coverage:#?}"
        );
    }
}

#[cfg(feature = "lang-python")]
#[test]
fn python_standard_functions_types_and_exceptions_resolve() {
    let names = [
        "isinstance",
        "issubclass",
        "len",
        "range",
        "enumerate",
        "zip",
        "print",
        "open",
        "iter",
        "next",
        "super",
        "any",
        "all",
        "dict",
        "list",
        "set",
        "tuple",
        "str",
        "int",
        "float",
        "bool",
        "bytes",
        "Exception",
        "ValueError",
        "TypeError",
        "KeyError",
        "RuntimeError",
    ];
    let source = format!(
        "def run():\n{}",
        names
            .iter()
            .map(|name| format!("    {name}()\n"))
            .collect::<String>()
    );
    assert_builtin_calls("builtins.py", "python", &names, &source);
}

#[cfg(feature = "lang-rust")]
#[test]
fn rust_stdlib_provenance_and_shadowing() {
    let profile = languages::require("rust").unwrap();
    for (receiver, member, expected) in [
        ("String", "clone", true),
        ("String", "clone_from", true),
        ("String", "default", true),
        ("String", "to_string", true),
        ("String", "fmt", true),
        ("String", "next", false),
        ("String", "collect", false),
        ("Vec", "next", false),
        ("Vec", "to_string", false),
        ("Option", "clone_from", true),
        ("Option", "to_string", false),
        ("Result", "clone_from", true),
        ("Result", "default", false),
        ("Path", "default", false),
        ("Path", "clone", false),
        ("Path", "join", true),
        ("PathBuf", "join", true),
        ("std::path::Path", "join", true),
        ("std::result::Result", "default", false),
        ("Iterator", "next", true),
        ("Iterator", "map", true),
        ("Iterator", "collect", true),
        ("i32", "clone_from", true),
        ("i32", "default", true),
        ("i32", "to_string", true),
        ("i32", "next", false),
    ] {
        assert_eq!(
            profile.builtin_member(receiver, member),
            expected,
            "{receiver}::{member}"
        );
    }
    assert!(profile.builtin("None"));
    for name in ["Some", "Ok", "Err"] {
        assert!(profile.builtin(name), "missing Rust builtin {name}");
    }
    let cases = [
        (
            "prelude.rs",
            "fn run() { let text = String::from(\"hello\"); drop(text); }",
            "String::from",
            "external",
            Some("Rust standard library"),
            false,
        ),
        (
            "string_capacity.rs",
            "fn run() { let _text = String::with_capacity(8); }",
            "String::with_capacity",
            "external",
            Some("Rust standard library"),
            false,
        ),
        (
            "vec_from.rs",
            "fn run() { let _items = Vec::from([1, 2]); }",
            "Vec::from",
            "external",
            Some("Rust standard library"),
            false,
        ),
        (
            "box_from.rs",
            "fn run() { let _item = Box::from(1); }",
            "Box::from",
            "external",
            Some("Rust standard library"),
            false,
        ),
        (
            "option_clone.rs",
            "fn run() { let value = Some(1); let _copy = Option::clone(&value); }",
            "Option::clone",
            "external",
            Some("Rust standard library"),
            false,
        ),
        (
            "option_from.rs",
            "fn run() { let _value: Option<i32> = Option::from(1); }",
            "Option::from",
            "external",
            Some("Rust standard library"),
            false,
        ),
        (
            "result_clone.rs",
            "fn run() { let value: Result<i32, ()> = Ok(1); let _copy = Result::clone(&value); }",
            "Result::clone",
            "external",
            Some("Rust standard library"),
            false,
        ),
        (
            "box.rs",
            "fn run() { let _value = Box::new(1); }",
            "Box::new",
            "external",
            Some("Rust standard library"),
            false,
        ),
        (
            "vec.rs",
            "fn run() { let _values: Vec<u8> = Vec::new(); }",
            "Vec::new",
            "external",
            Some("Rust standard library"),
            false,
        ),
        (
            "drop.rs",
            "fn run() { let value = 1; drop(value); }",
            "drop",
            "external",
            Some("Rust standard library"),
            false,
        ),
        (
            "aliased.rs",
            "use std::sync::Arc as Shared;\nfn run() { let _value = Shared::new(1); }",
            "Shared::new",
            "external",
            Some("std.sync.Arc"),
            false,
        ),
        (
            "imported.rs",
            "use std::path::PathBuf;\nfn run() { let _path = PathBuf::from(\"file\"); }",
            "PathBuf::from",
            "external",
            Some("std.path.PathBuf"),
            false,
        ),
        (
            "unimported.rs",
            "fn run() { let _value = Arc::new(1); }",
            "Arc::new",
            "unresolved",
            None,
            false,
        ),
        (
            "no_constructor.rs",
            "fn run() { let _value = bool::new(); }",
            "bool::new",
            "unresolved",
            None,
            false,
        ),
        (
            "result_default.rs",
            "fn run() { let _value: Result<i32, ()> = Result::default(); }",
            "Result::default",
            "unresolved",
            None,
            false,
        ),
        (
            "local.rs",
            "struct String;\nimpl String { fn from(_: &str) -> Self { Self } }\nfn run() { let _text = String::from(\"hello\"); }",
            "String::from",
            "resolved",
            None,
            true,
        ),
    ];

    let mut cases: Vec<_> = cases
        .into_iter()
        .map(|(path, source, expression, status, origin, local_target)| {
            (
                "rust_stdlib_calls_are_external_and_local_shadow_is_resolved",
                path,
                source,
                vec![(expression, status, origin, local_target)],
            )
        })
        .collect();
    let prelude_source = r#"fn run() {
    let _some = Some(1);
    let _ok: Result<i32, ()> = Ok(1);
    let _err: Result<(), i32> = Err(1);
    let _items = vec![1];
    let _text = format!("{}", 1);
    println!("{}", 1);
    eprintln!("{}", 1);
    if false { panic!(); }
}
"#;
    cases.push((
        "rust_prelude_variants_and_macros_have_stdlib_provenance",
        "builtins.rs",
        prelude_source,
        [
            "Some", "Ok", "Err", "vec", "format", "println", "eprintln", "panic",
        ]
        .into_iter()
        .map(|name| (name, "external", Some("Rust standard library"), false))
        .collect(),
    ));
    cases.push((
        "rust_stdlib_calls_are_external_and_local_shadow_is_resolved",
        "prelude_traits.rs",
        r#"
fn run() {
    let text = String::from("hello");
    text.clone();
    let _default: i32 = Default::default();
    let numbers = Vec::new();
    numbers.iter();
}
"#,
        ["text.clone", "Default::default", "numbers.iter"]
            .into_iter()
            .map(|name| (name, "external", None, false))
            .collect(),
    ));
    for (case_id, path, source, expectations) in cases {
        let graph = ExtractorHarness::for_lang("rust")
            .at_path(path)
            .linked(source);
        let facts = &graph.facts;
        assert!(facts.errors.is_empty(), "{case_id}: {path}: {facts:#?}");
        for (expression, status, origin, local_target) in expectations {
            let coverage = graph
                .coverage
                .iter()
                .find(|row| row.expression == expression)
                .unwrap_or_else(|| panic!("{path}: missing {expression}: {graph:#?}"));
            assert_eq!(coverage.status, status, "{path}: {coverage:#?}");
            if let Some(origin) = origin {
                assert!(coverage.evidence.contains(origin), "{path}: {coverage:#?}");
            }
            if local_target {
                let target = facts.nodes.iter().find(|node| node.name == "from").unwrap();
                assert!(
                    graph.edges.iter().any(|edge| edge.kind == "calls"
                        && edge.evidence == expression
                        && edge.dst == target.id),
                    "{path}: {graph:#?}"
                );
            }
        }
    }
}

#[test]
fn generated_vocabulary_ssot_parity_and_coverage() {
    struct VocabCase<'a> {
        lang: &'a str,
        stdlib: &'a str,
        builtins: &'a [&'a str],
        absent: &'a [&'a str],
        members: &'a [(&'a str, &'a str, bool)],
    }
    let cases: &[VocabCase<'_>] = &[
        #[cfg(feature = "lang-python")]
        VocabCase {
            lang: "python",
            stdlib: "tomllib",
            builtins: &[
                "__import__",
                "PythonFinalizationError",
                "ExceptionGroup",
                "BaseExceptionGroup",
                "Self",
                "Never",
                "TypeGuard",
                "TypeIs",
            ],
            absent: &["not_a_real_py_builtin"],
            members: &[
                ("dict", "get", true),
                ("tuple", "count", true),
                ("str", "removeprefix", true),
                ("pathlib.Path", "read_text", true),
                ("logging.Logger", "warning", true),
                ("sqlite3.Connection", "execute", true),
                ("dict", "no_such_member", false),
            ],
        },
        #[cfg(feature = "lang-typescript")]
        VocabCase {
            lang: "typescript",
            stdlib: "node:fs/promises",
            builtins: &[
                "EvalError",
                "URIError",
                "structuredClone",
                "AbortController",
                "Document",
                "Object.hasOwn",
                "Buffer.from",
            ],
            absent: &["notARealTsBuiltin", "HTMLFakeNonexistentElement"],
            members: &[
                ("Array", "findLast", true),
                ("Web.Response", "json", true),
                ("Map", "has", true),
                ("Map", "noSuchMember", false),
            ],
        },
        #[cfg(feature = "lang-go")]
        VocabCase {
            lang: "go",
            stdlib: "weak",
            builtins: &["make", "clear", "min", "max", "append"],
            absent: &["not_a_go_builtin"],
            members: &[],
        },
        #[cfg(feature = "lang-rust")]
        VocabCase {
            lang: "rust",
            stdlib: "std::path",
            builtins: &["Some", "Ok", "Err", "drop", "TryFrom"],
            absent: &["not_a_rust_builtin"],
            members: &[("str", "split_once", true), ("Slice", "iter", true)],
        },
        #[cfg(feature = "lang-bash")]
        VocabCase {
            lang: "bash",
            stdlib: "awk",
            builtins: &[
                "bind", "cd", "cksum", "disown", "export", "fc", "history", "local", "paste",
                "awk", "sed", "grep", "find", "xargs",
            ],
            absent: &["not_a_bash_builtin_xyz"],
            members: &[],
        },
    ];
    for case in cases {
        let profile = languages::require(case.lang).unwrap();
        if !case.stdlib.is_empty() {
            assert!(
                profile.is_stdlib(case.stdlib),
                "{} missing stdlib {}",
                case.lang,
                case.stdlib
            );
        }
        for name in case.builtins {
            assert!(
                profile.builtin(name),
                "{} missing builtin {name}",
                case.lang
            );
        }
        for name in case.absent {
            assert!(
                !profile.builtin(name),
                "{} unexpectedly has builtin {name}",
                case.lang
            );
        }
        for (receiver, member, expected) in case.members {
            assert_eq!(
                profile.builtin_member(receiver, member),
                *expected,
                "{} {receiver}.{member}",
                case.lang
            );
        }
    }
    #[cfg(feature = "lang-typescript")]
    {
        let ts = languages::require("typescript").unwrap();
        for ok in [
            "fs/promises",
            "node:fs/promises",
            "node:test",
            "node:test/reporters",
            "node:sqlite",
        ] {
            assert!(ts.is_stdlib(ok), "ts missing stdlib {ok}");
        }
        for bad in ["node:", "node:fs/typo", "test", "test/reporters", "sqlite"] {
            assert!(!ts.is_stdlib(bad), "ts unexpectedly accepted stdlib {bad}");
        }
        for dom_ok in ["HTMLInputElement", "HTMLDivElement", "SVGSVGElement"] {
            assert!(ts.builtin_type(dom_ok), "ts missing DOM type {dom_ok}");
        }
        assert!(!ts.builtin_type("HTMLFakeNonexistentElement"));
    }
    #[cfg(feature = "lang-go")]
    {
        let go = languages::require("go").unwrap();
        for ok in [
            "encoding/json",
            "net/http",
            "net/http/cgi",
            "net/http/cookiejar",
            "net/http/fcgi",
            "net/http/httptrace",
            "archive/zip",
            "weak",
        ] {
            assert!(go.is_stdlib(ok), "go missing stdlib {ok}");
        }
        assert!(!go.is_stdlib("fmt/example"));
    }
    #[cfg(feature = "lang-python")]
    {
        let stdlib = ExtractorHarness::for_lang("python").at_path("f.py").linked(
            "from collections import namedtuple\nfrom dataclasses import dataclass, make_dataclass\nclass C(dataclass):\n    pass\ndef run():\n    r = namedtuple('R', ['a'])\n    make_dataclass('I', ['x'])\n    return r\n",
        );
        fn at_line<'a>(
            g: &'a crate::languages::harness::LinkedFacts,
            line: usize,
            expr: &str,
        ) -> (&'a str, &'a str) {
            g.coverage
                .iter()
                .find(|c| c.line == line && c.expression == expr)
                .map(|c| (c.status.as_str(), c.evidence.as_str()))
                .unwrap_or_else(|| panic!("missing {expr}@{line}: {:?}", g.coverage))
        }
        assert_eq!(
            at_line(&stdlib, 6, "namedtuple"),
            ("external", "collections")
        );
        assert_eq!(
            at_line(&stdlib, 7, "make_dataclass"),
            ("external", "dataclasses")
        );
        assert!(stdlib
            .coverage
            .iter()
            .all(|c| !c.evidence.contains("dataclasses.dataclass")));
        let shadowed = ExtractorHarness::for_lang("python").at_path("s.py").linked(
            "from collections import namedtuple\ndef namedtuple(*a): return None\ndef run():\n    return namedtuple('R', ['a'])\n",
        );
        assert_eq!(at_line(&shadowed, 4, "namedtuple"), ("unresolved", ""));
        let unknown = ExtractorHarness::for_lang("python").at_path("u.py").linked(
            "from dataclasses import no_such_factory\ndef run():\n    x = no_such_factory()\n    x.read_text()\n",
        );
        assert_eq!(at_line(&unknown, 4, "x.read_text"), ("external", ""));
    }
    #[cfg(all(feature = "lang-html", feature = "lang-python"))]
    {
        let workspace = crate::languages::PersistedWorkspaceHarness::new();
        workspace.write(
            "dj/pyproject.toml",
            "[project]\nname = 'dj'\ndependencies = ['django>=5']\n",
        );
        workspace.write(
            "dj/templates/page.html",
            "<div {{ attrs|xmlattr }}>{{ rows|groupby('k') }}{{ name|truncatechars:8 }}{{ name|custom_unloaded_filter_xyz }}</div>\n",
        );
        workspace.write(
            "jj/pyproject.toml",
            "[project]\nname = 'jj'\ndependencies = ['jinja2>=3']\n",
        );
        workspace.write(
            "jj/site/env.py",
            "from pathlib import Path\nfrom jinja2 import Environment, FileSystemLoader\nenv = Environment(loader=FileSystemLoader(str(Path(__file__).parent / 'templates')))\n",
        );
        workspace.write(
            "jj/site/templates/page.html",
            "<div {{ attrs|xmlattr }}>{{ rows|groupby('k') }}{{ name|custom_unloaded_filter_xyz }}</div>\n",
        );
        let conn = workspace.build_and_open();
        let status = |path: &str, expr: &str| -> String {
            conn.query_row(
                "SELECT rc.status FROM resolution_coverage rc \
                 JOIN path_dictionary p ON p.path_id = rc.path_id \
                 JOIN coverage_expressions e ON e.expression_id = rc.expression_id \
                 WHERE p.path = ?1 AND e.expression = ?2",
                [path, expr],
                |row| row.get(0),
            )
            .unwrap()
        };
        assert_eq!(
            status("dj/templates/page.html", "template.filter.xmlattr"),
            "unresolved"
        );
        assert_eq!(
            status("dj/templates/page.html", "template.filter.groupby"),
            "unresolved"
        );
        assert_eq!(
            status("dj/templates/page.html", "template.filter.truncatechars"),
            "external"
        );
        assert_eq!(
            status(
                "dj/templates/page.html",
                "template.filter.custom_unloaded_filter_xyz"
            ),
            "unresolved"
        );
        assert_eq!(
            status("jj/site/templates/page.html", "template.filter.xmlattr"),
            "external"
        );
        assert_eq!(
            status("jj/site/templates/page.html", "template.filter.groupby"),
            "external"
        );
        assert_eq!(
            status(
                "jj/site/templates/page.html",
                "template.filter.custom_unloaded_filter_xyz"
            ),
            "unresolved"
        );
    }
}
