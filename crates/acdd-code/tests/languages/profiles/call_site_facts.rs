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
    // Tier-2 signature, visibility, annotation, and test-role facts come from profile-declared grammar data.
    (
        "app/a.go",
        "package a\ntype S struct{}\nfunc (s *S) F(a int, b, c string) {}\n",
        "F",
        "params",
        r#"["a","b","c"]"#,
    ),
    #[cfg(feature = "lang-java")]
    (
        "app/A.java",
        "class A { public void f(int a, String... rest) {} }\n",
        "f",
        "params",
        r#"["a","rest"]"#,
    ),
    #[cfg(feature = "lang-csharp")]
    (
        "app/b.cs",
        "class A { void F(int a, string b) {} }\n",
        "F",
        "params",
        r#"["a","b"]"#,
    ),
    (
        "app/b.kt",
        "class A { fun f(a: Int, b: String) {} }\n",
        "f",
        "params",
        r#"["a","b"]"#,
    ),
    #[cfg(feature = "lang-php")]
    (
        "app/b.php",
        "<?php\nclass A { function f(?Foo $a, int ...$rest) {} }\n",
        "f",
        "params",
        r#"["$a","$rest"]"#,
    ),
    #[cfg(feature = "lang-ruby")]
    (
        "app/b.rb",
        "class A\n  def f(x, *r, k: 1, &blk)\n  end\nend\n",
        "f",
        "params",
        r#"["x","r","k","blk"]"#,
    ),
    #[cfg(feature = "lang-ruby")]
    (
        "app/c.rb",
        "class A\n  def f a, b\n  end\nend\n",
        "f",
        "params",
        r#"["a","b"]"#,
    ),
    #[cfg(feature = "lang-java")]
    (
        "app/B.java",
        "class A { void f() {} }\n",
        "f",
        "is_public",
        "",
    ),
    #[cfg(feature = "lang-java")]
    (
        "app/C.java",
        "class A { public void f() {} }\n",
        "f",
        "is_public",
        "true",
    ),
    #[cfg(feature = "lang-java")]
    (
        "app/D.java",
        "class A { private void f() {} }\n",
        "f",
        "is_public",
        "",
    ),
    #[cfg(feature = "lang-java")]
    (
        "app/E.java",
        "interface A { void f(); }\n",
        "f",
        "is_public",
        "true",
    ),
    (
        "app/d.kt",
        "class A { fun f() {} }\n",
        "f",
        "is_public",
        "true",
    ),
    (
        "app/e.kt",
        "class A { private fun f() {} }\n",
        "f",
        "is_public",
        "",
    ),
    #[cfg(feature = "lang-csharp")]
    (
        "app/d.cs",
        "class A { void F() {} }\n",
        "F",
        "is_public",
        "",
    ),
    #[cfg(feature = "lang-csharp")]
    (
        "app/e.cs",
        "class A { public void F() {} }\n",
        "F",
        "is_public",
        "true",
    ),
    #[cfg(feature = "lang-php")]
    (
        "app/d.php",
        "<?php\nclass A { function f() {} }\n",
        "f",
        "is_public",
        "true",
    ),
    #[cfg(feature = "lang-php")]
    (
        "app/e.php",
        "<?php\nclass A { private function f() {} }\n",
        "f",
        "is_public",
        "",
    ),
    #[cfg(feature = "lang-ruby")]
    (
        "app/d.rb",
        "class A\n  def f\n  end\n  private\n  def g\n  end\nend\n",
        "f",
        "is_public",
        "true",
    ),
    #[cfg(feature = "lang-ruby")]
    (
        "app/e.rb",
        "class A\n  def f\n  end\n  private\n  def g\n  end\nend\n",
        "g",
        "is_public",
        "",
    ),
    #[cfg(feature = "lang-ruby")]
    (
        "app/f.rb",
        "class A\n  private\n  def g\n  end\n  public\n  def h\n  end\nend\n",
        "h",
        "is_public",
        "true",
    ),
    #[cfg(feature = "lang-java")]
    (
        "app/F.java",
        "class A { @Deprecated(since = \"1\") public void f() {} }\n",
        "f",
        "decorators",
        r#"["@Deprecated(since = \"1\")"]"#,
    ),
    #[cfg(feature = "lang-csharp")]
    (
        "app/f.cs",
        "class A { [Fact] public void F() {} }\n",
        "F",
        "decorators",
        r#"["Fact"]"#,
    ),
    #[cfg(feature = "lang-php")]
    (
        "app/f.php",
        "<?php\nclass A { #[Test] public function f() {} }\n",
        "f",
        "decorators",
        r##"["Test"]"##,
    ),
    (
        "app/s.ts",
        "class S {\n  @Get('x')\n  m() {}\n}\n",
        "m",
        "decorators",
        r#"["@Get('x')"]"#,
    ),
    (
        "app/s2.ts",
        "@Injectable()\nclass S {}\n",
        "S",
        "decorators",
        r#"["@Injectable()"]"#,
    ),
    #[cfg(feature = "lang-java")]
    (
        "app/G.java",
        "class A { @Test void f() {} }\n",
        "f",
        "test_role",
        r#""test_case""#,
    ),
    #[cfg(feature = "lang-java")]
    (
        "app/G2.java",
        "class A { @org.junit.jupiter.api.Test void f() {} }\n",
        "f",
        "test_role",
        r#""test_case""#,
    ),
    #[cfg(feature = "lang-java")]
    (
        "app/G3.java",
        "class A { @Test.Other void f() {} }\n",
        "f",
        "test_role",
        "",
    ),
    #[cfg(feature = "lang-java")]
    (
        "app/G4.java",
        "class A { @Test$Helper void f() {} }\n",
        "f",
        "test_role",
        "",
    ),
    #[cfg(feature = "lang-java")]
    (
        "app/G5.java",
        "class A { @org . junit . Test void f() {} }\n",
        "f",
        "test_role",
        r#""test_case""#,
    ),
    #[cfg(feature = "lang-java")]
    (
        "app/G6.java",
        "class A { @org./* gap */junit.Test void f() {} }\n",
        "f",
        "test_role",
        r#""test_case""#,
    ),
    #[cfg(feature = "lang-ruby")]
    (
        "app/f.rb",
        "class A\n  def f\n  end\n  private\n  def g\n  end\n  public\n  def h\n  end\nend\n",
        "h",
        "is_public",
        "true",
    ),
    #[cfg(feature = "lang-csharp")]
    (
        "app/g.cs",
        "class A { [Fact] void F() {} }\n",
        "F",
        "test_role",
        r#""test_case""#,
    ),
    (
        "app/g.kt",
        "class A { @Test fun f() {} }\n",
        "f",
        "test_role",
        r#""test_case""#,
    ),
    #[cfg(feature = "lang-php")]
    (
        "tests/FooTest.php",
        "<?php\nclass FooTest { public function testBar() {} }\n",
        "testBar",
        "test_role",
        r#""test_case""#,
    ),
    // The class convention is independent of the path, and a test-prefixed name outside a `*Test` class is no test.
    #[cfg(feature = "lang-php")]
    (
        "app/FooTest.php",
        "<?php\nclass FooTest { public function testBar() {} }\n",
        "testBar",
        "test_role",
        r#""test_case""#,
    ),
    #[cfg(feature = "lang-php")]
    (
        "tests/Helper.php",
        "<?php\nclass Helper { public function testBar() {} }\n",
        "testBar",
        "test_role",
        "",
    ),
    #[cfg(feature = "lang-php")]
    (
        "tests/free.php",
        "<?php\nfunction testBar() {}\n",
        "testBar",
        "test_role",
        "",
    ),
    #[cfg(feature = "lang-csharp")]
    (
        "app/h.cs",
        "class A { [FactAttribute] void F() {} }\n",
        "F",
        "test_role",
        r#""test_case""#,
    ),
    #[cfg(feature = "lang-ruby")]
    (
        "test/a_test.rb",
        "class T\n  def test_x\n  end\nend\n",
        "test_x",
        "test_role",
        r#""test_case""#,
    ),
    (
        "app/a_test.go",
        "package a\nfunc TestX(t *testing.T) {}\n",
        "TestX",
        "test_role",
        r#""test_case""#,
    ),
    #[cfg(feature = "lang-ruby")]
    (
        "app/h.rb",
        "class T\n  def test_x\n  end\nend\n",
        "test_x",
        "test_role",
        "",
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
    #[cfg(feature = "lang-java")]
    (
        "app/R.java",
        "class A { String f(int a) { return \"\"; } }\n",
        "returns AND string",
        1,
    ),
    #[cfg(feature = "lang-csharp")]
    (
        "app/r.cs",
        "class A { public string F(int a) { return \"\"; } }\n",
        "returns AND string",
        1,
    ),
    #[cfg(feature = "lang-php")]
    (
        "app/r.php",
        "<?php\nfunction f(?Foo $a): ?Foo { return $a; }\n",
        "returns AND foo",
        1,
    ),
];

#[test]
fn callable_facts_matrix() {
    let facts = |conn: &rusqlite::Connection, callable: &str| -> serde_json::Value {
        let (path, details): (String, String) = conn
            .query_row(
                "SELECT p.path, n.details FROM nodes n JOIN path_dictionary p ON p.path_id = n.path_id WHERE n.name = ?1 AND n.kind IN ('function', 'method', 'class')",
                [callable],
                |row| Ok((row.get(0)?, row.get(1)?)),
            )
            .unwrap();
        let mut merged: serde_json::Value = serde_json::from_str(&details).unwrap();
        let blob: Vec<u8> = conn
            .query_row(
                "SELECT facts_blob FROM local_facts WHERE path = ?1",
                [&path],
                |row| row.get(0),
            )
            .unwrap();
        let typed = acdd_code::semantic::typed_facts::decode_facts(&blob).unwrap();
        if let Some(node) = typed.nodes.iter().find(|n| {
            n.name == callable && matches!(n.kind.as_str(), "function" | "method" | "class")
        }) {
            if let (Some(dst), Some(src)) = (merged.as_object_mut(), node.details.as_object()) {
                for (k, v) in src {
                    dst.entry(k.clone()).or_insert_with(|| v.clone());
                }
            }
        }
        merged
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
