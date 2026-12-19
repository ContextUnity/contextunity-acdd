//! Normalised type references: one matrix row per annotation shape and language.

use crate::languages::harness::index_in_memory;
use acdd_core::response::{Detail, QueryOptions, ResponsePolicy};
use acdd_index::db::symbols;

/// `(path, source, node name, detail key, parameter, expected normalised reference JSON)`; an empty
/// expectation means the reference is absent. A `return_type` row names the published return display
/// in place of the parameter, which full-detail search and the `returns:` filter must return unchanged.
const TYPE_REFERENCES: &[(&str, &str, &str, &str, &str, &str)] = &[
    (
        "src/a.rs",
        "fn f(a: &mut Foo<T>) {}\n",
        "f",
        "param_types",
        "a",
        r#"{"kind":"path","segments":["Foo"],"args":[{"kind":"path","segments":["T"]}],"reference":true,"mutable":true}"#,
    ),
    (
        "src/b.rs",
        "fn f(a: Map<K, Vec<V>>, b: &'a std::fmt::Display) {}\n",
        "f",
        "param_types",
        "a",
        r#"{"kind":"path","segments":["Map"],"args":[{"kind":"path","segments":["K"]},{"kind":"path","segments":["Vec"],"args":[{"kind":"path","segments":["V"]}]}]}"#,
    ),
    (
        "src/c.rs",
        "fn f(größe: Ünit::Größe) {}\n",
        "f",
        "param_types",
        "größe",
        r#"{"kind":"path","segments":["Ünit","Größe"]}"#,
    ),
    (
        "app/a.py",
        "def f(a: pkg.mod.Cls, b: list[Foo], c: 'Foo | None', d): pass\n",
        "f",
        "param_types",
        "a",
        r#"{"kind":"path","segments":["pkg","mod","Cls"]}"#,
    ),
    (
        "app/b.py",
        "def f(a: pkg.mod.Cls, b: list[Foo], c: 'Foo | None', d): pass\n",
        "f",
        "param_types",
        "b",
        r#"{"kind":"path","segments":["list"],"args":[{"kind":"path","segments":["Foo"]}]}"#,
    ),
    (
        "app/c.py",
        "def f(a: pkg.mod.Cls, b: list[Foo], c: 'Foo | None', d): pass\n",
        "f",
        "param_types",
        "c",
        r#"{"kind":"applied","base":"Union","args":[{"kind":"path","segments":["Foo"]},{"kind":"path","segments":["None"]}]}"#,
    ),
    ("app/d.py", "def f(d): pass\n", "f", "param_types", "d", ""),
    (
        "app/a.ts",
        "export function f(a: Promise<Foo>, b: A.B.C) {}\n",
        "f",
        "param_types",
        "a",
        r#"{"kind":"path","segments":["Promise"],"args":[{"kind":"path","segments":["Foo"]}]}"#,
    ),
    (
        "app/b.ts",
        "export function f(a: Promise<Foo>, b: A.B.C) {}\n",
        "f",
        "param_types",
        "b",
        r#"{"kind":"path","segments":["A","B","C"]}"#,
    ),
    (
        "src/d.rs",
        "struct Foo;\nimpl<T> std::fmt::Display<T> for Foo {\n    fn fmt(&self) {}\n}\n",
        "fmt",
        "receiver_type",
        "",
        r#"{"kind":"path","segments":["Foo"]}"#,
    ),
    (
        "src/r.rs",
        "fn f() -> &'static pkg::Foo<u8> { loop {} }\n",
        "f",
        "return_type",
        "&<pkg::Foo<u8>>",
        r#"{"kind":"path","segments":["pkg","Foo"],"args":[{"kind":"path","segments":["u8"]}],"reference":true}"#,
    ),
    (
        "app/r.py",
        "def f() -> 'pkg.mod.Cls': pass\n",
        "f",
        "return_type",
        "pkg.mod.Cls",
        r#"{"kind":"path","segments":["pkg","mod","Cls"]}"#,
    ),
    (
        "app/r.ts",
        "export function f(): Promise<Foo> { return x; }\n",
        "f",
        "return_type",
        "Promise<Foo>",
        r#"{"kind":"path","segments":["Promise"],"args":[{"kind":"path","segments":["Foo"]}]}"#,
    ),
];

#[test]
fn type_reference_matrix() {
    for &(path, source, name, key, parameter, expected) in TYPE_REFERENCES {
        let conn = index_in_memory(&[(path, source)]);
        let details: String = conn
            .query_row(
                "SELECT details FROM nodes WHERE name = ?1 AND kind IN ('function', 'method')",
                [name],
                |row| row.get(0),
            )
            .unwrap();
        let details: serde_json::Value = serde_json::from_str(&details).unwrap();
        let annotation = if parameter.is_empty() || key == "return_type" {
            &details[key]
        } else {
            &details[key][parameter]
        };
        let found = annotation
            .get("expr")
            .map_or(String::new(), |v| v.to_string());
        assert_eq!(found, expected, "{path} {key} {parameter}");
        if key == "return_type" {
            let page = QueryOptions::resolve(
                &ResponsePolicy::default(),
                Some(10),
                0,
                Some(Detail::Full),
                None,
            )
            .unwrap();
            let options = symbols::SearchOptions {
                kind: Some("function"),
                path: Some(path),
                include_docs: false,
                exact: false,
                classification: None,
                page: &page,
            };
            let result =
                symbols::search_with_options(&conn, &format!("returns:{parameter}"), &options)
                    .unwrap();
            assert_eq!(
                result["nodes"]["items"][0]["details"]["return_type"], parameter,
                "{path}: {result}"
            );
        }
    }
}
