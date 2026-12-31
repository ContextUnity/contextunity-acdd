//! Normalised type references: one matrix row per annotation shape and language.

use crate::languages::harness::index_in_memory;
use acdd_code::store::symbols;
use acdd_core::response::{Detail, QueryOptions, ResponsePolicy};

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
        assert!(
            annotation.get("expr").is_none(),
            "persisted nodes.details must omit verbose expr AST for {path} {key} {parameter}: {details}"
        );
        let blob: Vec<u8> = conn
            .query_row(
                "SELECT facts_blob FROM local_facts WHERE path = ?1",
                [path],
                |row| row.get(0),
            )
            .unwrap();
        let typed = acdd_code::semantic::typed_facts::decode_facts(&blob).unwrap();
        let local_node = typed
            .facts
            .nodes
            .iter()
            .find(|n| n.name == name && matches!(n.kind.as_str(), "function" | "method"))
            .expect("node in local_facts");
        let (found, expected_text) = if key == "param_types" {
            local_node
                .native_semantic
                .as_deref()
                .and_then(|s| s.parameter_types())
                .and_then(|params| params.iter().find(|(p, _)| p == parameter))
                .map(|(_, ann)| {
                    (
                        serde_json::to_string(&ann.expr).unwrap(),
                        Some(ann.text.as_str()),
                    )
                })
                .or_else(|| {
                    let v = local_node.details.get(key)?.get(parameter)?;
                    Some((
                        v.get("expr")?.to_string(),
                        v.get("text").and_then(serde_json::Value::as_str),
                    ))
                })
                .unwrap_or_default()
        } else {
            let v = local_node.details.get(key);
            (
                v.and_then(|v| v.get("expr"))
                    .map_or(String::new(), |v| v.to_string()),
                v.and_then(|v| v.get("text"))
                    .and_then(serde_json::Value::as_str),
            )
        };
        if expected.is_empty() {
            assert!(
                annotation.is_null(),
                "untyped row must omit persisted {key} {parameter}: {details}"
            );
        } else {
            let text = expected_text.expect("expected canonical display text in local_facts");
            assert_eq!(
                annotation,
                &serde_json::json!({ "text": text }),
                "persisted compact {{text}} projection must match canonical local_facts text for {path} {key} {parameter}: {details}"
            );
        }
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
            let result = serde_json::to_value(
                symbols::search_with_options(&conn, &format!("returns:{parameter}"), &options)
                    .unwrap(),
            )
            .unwrap();
            assert_eq!(
                result["nodes"]["items"][0]["details"]["return_type"], parameter,
                "{path}: {result}"
            );
        }
    }
}
