//! Call-site, formal-parameter, and typed return-type facts: one matrix row per language syntax shape.

use crate::languages::harness::index_in_memory;

/// `(path, source, callable, detail key, expected JSON)`; an empty expectation means the detail is absent.
const CALLABLE_FACTS: &[(&str, &str, &str, &str, &str)] = &[
    (
        "src/a.rs",
        "fn f(a: u8, b: u8) -> bool {\n    g(a, '(', a < b)\n}\n",
        "f",
        "call_sites",
        r#"[{"callee":"g","line":2,"args":["a",null,null],"keywords":[]}]"#,
    ),
    (
        "src/b.rs",
        "fn f<'a>(s: &'a str) -> usize {\n    Vec::<Map<K, V>>::with(s)\n}\n",
        "f",
        "call_sites",
        r#"[{"callee":"with","line":2,"args":["s"],"keywords":[]}]"#,
    ),
    (
        "src/c.rs",
        "fn f(a: u8) {\n    g::<u8>(a)\n}\n",
        "f",
        "call_sites",
        r#"[{"callee":"g","line":2,"args":["a"],"keywords":[]}]"#,
    ),
    (
        "src/d.rs",
        "fn f(a: u8) {\n    g(a); h(a, 1)\n}\n",
        "f",
        "call_sites",
        r#"[{"callee":"g","line":2,"args":["a"],"keywords":[]},{"callee":"h","line":2,"args":["a",null],"keywords":[]}]"#,
    ),
    (
        "src/e.rs",
        "fn f(a: u8) {\n    g(a +);\n    h(a);\n}\n",
        "f",
        "call_sites",
        r#"[{"callee":"h","line":3,"args":["a"],"keywords":[]}]"#,
    ),
    (
        "app/a.py",
        "def f(a, b):\n    return g(a, key=b,\n             z=1)\n",
        "f",
        "call_sites",
        r#"[{"callee":"g","line":2,"args":["a"],"keywords":[["key","b"],["z",null]]}]"#,
    ),
    (
        "app/b.py",
        "def f(a=g(1)):\n    h(1)\n    h(1, 2)\n",
        "f",
        "call_sites",
        r#"[{"callee":"h","line":2,"args":[null],"keywords":[]},{"callee":"h","line":3,"args":[null,null],"keywords":[]}]"#,
    ),
    (
        "app/c.py",
        "def f(a):\n    return g(x for x in a)\n",
        "f",
        "call_sites",
        r#"[{"callee":"g","line":2,"args":[null],"keywords":[]}]"#,
    ),
    (
        "app/d.py",
        "def f(a=g(1)) -> int:\n    return a\n",
        "f",
        "call_sites",
        "",
    ),
    (
        "app/a.ts",
        "function f(a) {\n  return g({ x: a }, a, () => a);\n}\n",
        "f",
        "call_sites",
        r#"[{"callee":"g","line":2,"args":[null,"a",null],"keywords":[]}]"#,
    ),
    (
        "app/b.ts",
        "function f(a) {\n  return new Foo(a);\n}\n",
        "f",
        "call_sites",
        r#"[{"callee":"Foo","line":2,"args":["a"],"keywords":[]}]"#,
    ),
    (
        "app/c.ts",
        "function f(a, b, x) {\n  return (a < b ? f : g)(x);\n}\n",
        "f",
        "call_sites",
        "",
    ),
    // A language without declared call syntax records no sites.
    (
        "app/a.kt",
        "fun f(a: Int): Int {\n    return g(a)\n}\n",
        "f",
        "call_sites",
        "",
    ),
    (
        "src/p.rs",
        "fn f(ref mut x: u8, mut y: u8) {}\n",
        "f",
        "params",
        r#"["ref mut x","y"]"#,
    ),
    (
        "app/p.js",
        "function f({ a } = defaults, b = 1) {}\n",
        "f",
        "params",
        r#"["{ a }","b"]"#,
    ),
];

/// `(path, source, FTS query, expected hits)`; return types come from typed facts, never signature text.
const RETURN_TYPES: &[(&str, &str, &str, i64)] = &[
    (
        "app/a.go",
        "package a\nfunc f() (int, error) {\n\treturn 0, nil\n}\n",
        "returns AND error",
        1,
    ),
    (
        "app/a.kt",
        "fun f(): Int {\n    return 1\n}\n",
        "returns AND int",
        1,
    ),
    (
        "app/d.ts",
        "export const load = async (a: number): Promise<Widget> => fetchIt(a);\n",
        "acddreturnspromise AND acddreturnswidget",
        1,
    ),
    (
        "src/f.rs",
        "fn f() -> Widget where Widget: Copy {\n    todo!()\n}\n",
        "returns AND widget",
        1,
    ),
    (
        "src/g.rs",
        "async fn f() -> Widget {\n    todo!()\n}\n",
        "acddreturnswidget",
        1,
    ),
    (
        "src/h.rs",
        "fn f<T>(t: T) -> impl Shape where T: Copy {\n    t\n}\n",
        "acddreturnsshape NOT acddreturnscopy",
        1,
    ),
    ("app/b.py", "def f():\n    return 1\n", "returns", 0),
];

#[test]
fn callable_facts_matrix() {
    let facts = |conn: &rusqlite::Connection, callable: &str| -> serde_json::Value {
        let details: String = conn
            .query_row(
                "SELECT details FROM nodes WHERE name = ?1 AND kind IN ('function', 'method')",
                [callable],
                |row| row.get(0),
            )
            .unwrap();
        serde_json::from_str(&details).unwrap()
    };
    for &(path, source, callable, key, expected) in CALLABLE_FACTS {
        let details = facts(&index_in_memory(&[(path, source)]), callable);
        let found = details.get(key).map_or(String::new(), |v| v.to_string());
        assert_eq!(found, expected, "{path} {key}");
    }
    // The call-site cap is its own fact: the boundary keeps every site, one more call truncates them, and
    // neither case raises the ValueFlow fact limit that `syntax.fact_budget_exceeded` reports.
    for (calls, truncated) in [(128, false), (129, true)] {
        let source = format!("def f(a):\n{}", "    g(a)\n".repeat(calls));
        let details = facts(&index_in_memory(&[("app/cap.py", source.as_str())]), "f");
        assert_eq!(details.get("call_sites_truncated").is_some(), truncated);
        assert_eq!(details.get("call_sites").is_some(), !truncated);
        assert!(details.get("fact_limit_exceeded").is_none());
    }
    // Names past the byte cap are never persisted: a long callee drops its site, a long argument forwards nothing.
    let long = "n".repeat(129);
    let source = format!("def f(a):\n    g({long})\n    {long}(a)\n");
    let details = facts(&index_in_memory(&[("app/long.py", source.as_str())]), "f");
    let expected = r#"[{"callee":"g","line":2,"args":[null],"keywords":[]}]"#;
    assert_eq!(details["call_sites"].to_string(), expected);
}

#[test]
fn typed_return_type_matrix() {
    for &(path, source, query, hits) in RETURN_TYPES {
        let conn = index_in_memory(&[(path, source)]);
        let found: i64 = conn
            .query_row(
                "SELECT count(*) FROM node_search WHERE node_search MATCH ?1",
                [query],
                |row| row.get(0),
            )
            .unwrap();
        assert_eq!(found, hits, "{path}");
    }
}
