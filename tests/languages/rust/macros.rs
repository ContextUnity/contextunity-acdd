use super::{coverage, linked};

#[test]
fn macro_identity_and_lexical_precedence() {
    struct Case {
        case_id: String,
        path: &'static str,
        source: String,
        // expression, expected status, equality, evidence, select last occurrence
        expected: Vec<(String, &'static str, bool, &'static str, bool)>,
        clean_parse: bool,
    }
    let mut cases = Vec::new();
    for (label, source, names, external) in [
        (
            "imported",
            r#"
use anyhow::bail;
use anyhow::ensure;
use serde_json::json;

fn run_macros() {
    let _f = format!("hello {}", 42);
    let _v = vec![1, 2, 3];
    let _w = write!(f, "data");
    let _j = json!({ "key": "value" });
    let _b = bail!("operation failed");
    let _e = ensure!(true);
    let _qb = anyhow::bail!("qualified bail");
    let _qe = anyhow::ensure!(true);
    let _qj = serde_json::json!({ "status": 200 });
    tracing::info!("hello");
    log::info!("hello");
}
"#,
            &[
                "format",
                "vec",
                "write",
                "json",
                "bail",
                "ensure",
                "anyhow::bail",
                "anyhow::ensure",
                "serde_json::json",
                "tracing::info",
                "log::info",
            ][..],
            true,
        ),
        (
            "unimported",
            r#"
fn run_unimported_macros() {
    let _j = json!({ "key": "value" });
    let _b = bail!("operation failed");
    let _e = ensure!(true);
}
"#,
            &["json", "bail", "ensure"][..],
            false,
        ),
    ] {
        let mut expected: Vec<_> = names
            .iter()
            .map(|name| {
                (
                    (*name).to_owned(),
                    if external { "external" } else { "unresolved" },
                    external,
                    "",
                    false,
                )
            })
            .collect();
        if external {
            expected.extend([
                (
                    "tracing::info".to_owned(),
                    "external",
                    true,
                    "tracing",
                    false,
                ),
                ("log::info".to_owned(), "external", true, "log", false),
            ]);
        }
        cases.push(Case {
            case_id: format!("declarative_macros_keep_their_declared_external_identity/{label}"),
            path: "macros.rs",
            source: source.to_owned(),
            expected,
            clean_parse: false,
        });
    }
    cases.push(Case {
        case_id: "local_macro_definitions_precede_external_identity_and_type_inference".to_owned(),
        path: "local_macro.rs",
        source: r#"
struct A;
macro_rules! json { () => { 1 }; }
macro_rules! vec { () => { A }; }
macro_rules! format { () => { A }; }
fn run() {
    let _value = json!();
    let vector = vec!();
    vector.len();
    let formatted = format!();
    formatted.len();
}
"#
        .to_owned(),
        expected: ["json", "vec", "format", "vector.len", "formatted.len"]
            .map(|name| (name.to_owned(), "external", false, "", false))
            .to_vec(),
        clean_parse: true,
    });
    for name in ["vec", "format"] {
        for (label, import, definition) in [
            (
                "named",
                format!("use local::{name};"),
                format!("macro_rules! {name} {{ () => {{ A }}; }} pub(crate) use {name};"),
            ),
            (
                "renamed",
                format!("use local::custom as {name};"),
                "macro_rules! custom { () => { A }; } pub(crate) use custom;".to_owned(),
            ),
            (
                "crate",
                format!("use crate::local::{name};"),
                format!("macro_rules! {name} {{ () => {{ A }}; }} pub(crate) use {name};"),
            ),
        ] {
            cases.push(Case { case_id: format!("local_macro_definitions_precede_external_identity_and_type_inference/{name}/{label}"), path: "probe.rs", source: format!("struct A; mod local {{ {definition} }} {import} fn run() {{ let item = {name}!(); item.len(); }}"), expected: vec![("item.len".to_owned(), "external", false, "", false)], clean_parse: true });
        }
    }
    for (label, source, expression) in [
        ("qualified", "mod serde_json { macro_rules! json { () => { 1 }; } pub(crate) use json; } fn run() { serde_json::json!(); }", "serde_json::json"),
        ("import", "mod local { macro_rules! json { () => { 1 }; } pub(crate) use json; } use local::json; fn run() { json!(); }", "json"),
        ("renamed-import", "mod local { macro_rules! custom { () => { 1 }; } pub(crate) use custom; } use local::custom as json; fn run() { json!(); }", "json"),
        ("crate-import", "mod local { macro_rules! json { () => { 1 }; } pub(crate) use json; } use crate::local::json; fn run() { json!(); }", "json"),
        ("module-alias", "mod local { macro_rules! custom { () => { 1 }; } pub(crate) use custom as json; } use local as serde_json; fn run() { serde_json::json!(); }", "serde_json::json"),
        ("parent-module", "mod outer { macro_rules! json { () => { 1 }; } mod inner { fn run() { json!(); } } }", "json"),
        ("parent-control", "mod outer { macro_rules! custom { () => { 1 }; } mod inner { fn run() { custom!(); } } }", "custom"),

    ] {
        cases.push(Case { case_id: format!("local_macro_imports_resolve_only_in_their_scope/{label}"), path: "probe.rs", source: source.to_owned(), expected: vec![(expression.to_owned(), "external", false, "", false), (expression.to_owned(), "resolved", true, "", false)], clean_parse: true });
    }
    for (label, source, expression) in [
        ("direct-import", "mod local { pub fn available() {} } use local::missing; fn run() { missing(); }", "missing"),
        ("module-alias", "mod local { pub fn available() {} } use local as alias; fn run() { alias::missing(); }", "alias::missing"),
        ("macro-member", "mod local { macro_rules! custom { () => { 1 }; } pub(crate) use custom; } use local as serde_json; fn run() { serde_json::json!(); }", "serde_json::json"),

    ] {
        cases.push(Case { case_id: format!("local_macro_imports_resolve_only_in_their_scope/{label}"), path: "probe.rs", source: source.to_owned(), expected: vec![(expression.to_owned(), "resolved", false, "", false)], clean_parse: true });
    }
    cases.push(Case { case_id: "local_macro_imports_resolve_only_in_their_scope/outer".to_owned(), path: "probe.rs", source: "mod local { macro_rules! custom { () => { 1 }; } pub(crate) use custom; } mod child { use crate::local::custom as json; fn scoped() { json!(); } }\nfn run() { json!(); }".to_owned(), expected: vec![("json".to_owned(), "resolved", false, "", true)], clean_parse: true });
    for (label, source) in [
        ("sibling-macro", "mod other { macro_rules! vec { () => { 1 }; } } fn run() { let item = vec![1]; item.len(); }"),
        ("value-namespace", "use std::fmt::format; fn run() { let item = format!(\"hello\"); item.len(); }"),
        ("later-macro", "fn run() { let item = vec![1]; item.len(); } macro_rules! vec { () => { 1 }; }"),
        ("foreign-function", "mod local { extern \"C\" { pub fn custom(); } } use local::custom as vec; fn run() { let item = vec![1]; item.len(); }"),
        ("foreign-static", "mod local { extern \"C\" { pub static custom: u8; } } use local::custom as format; fn run() { let item = format!(\"hello\"); item.len(); }"),
        ("extern-crate", "mod local { pub extern crate core as custom; } use local::custom as vec; fn run() { let item = vec![1]; item.len(); }"),

    ] {
        cases.push(Case { case_id: format!("unrelated_namespaces_and_later_macros_do_not_suppress_stdlib_results/{label}"), path: "probe.rs", source: source.to_owned(), expected: vec![("item.len".to_owned(), "external", true, "", false)], clean_parse: true });
    }
    cases.push(Case { case_id: "unrelated_namespaces_and_later_macros_do_not_suppress_stdlib_results/ordinary-functions".to_owned(), path: "ordinary_functions.rs", source: r#"
fn run() {
    let _json = json();
    let _format = format();
    let _vec = vec();
    let _write = write();
    let _println = println();
}
"#.to_owned(), expected: ["json", "format", "vec", "write", "println"].map(|name| (name.to_owned(), "unresolved", true, "", false)).to_vec(), clean_parse: false });
    for case in cases {
        let graph = linked(case.path, &case.source);
        if case.clean_parse {
            assert!(
                graph.facts.errors.is_empty(),
                "{}: {:?}",
                case.case_id,
                graph.facts.errors
            );
        }
        for (expression, status, equal, evidence, last) in case.expected {
            let row = if last {
                graph
                    .coverage
                    .iter()
                    .filter(|r| r.expression == expression)
                    .max_by_key(|r| r.line)
                    .unwrap()
            } else {
                coverage(&graph, &expression)
            };
            assert_eq!(
                crate::support::has_outcome(&row.status, &row.evidence, status),
                equal,
                "{}: {expression}: {row:#?}",
                case.case_id
            );
            assert!(
                row.evidence.contains(evidence),
                "{}: expected {evidence}: {row:#?}",
                case.case_id
            );
        }
    }
}

#[test]
fn iterator_chains_and_local_adapters_preserve_only_proven_receivers() {
    let chain_source = r#"
fn run_iterator_chain() {
    let numbers = Vec::new();
    let _collected = numbers.into_iter().filter(|x| true).map(|x| x).collect();
    let _deep = numbers.into_iter().filter(|_| true).map(|x| x).take(5).enumerate().skip(1).step_by(2).collect();
    let _from_macro = vec![1, 2, 3].into_iter().filter(|x| true).map(|x| x).collect();
}
"#;
    let chain_graph = linked("chain.rs", chain_source);
    for expr in [
        "numbers.into_iter().filter(|x| true).map(|x| x).collect",
        "numbers.into_iter().filter(|_| true).map(|x| x).take(5).enumerate().skip(1).step_by(2).collect",
        "vec![1, 2, 3].into_iter().filter(|x| true).map(|x| x).collect",
    ] {
        let collect_cov = coverage(&chain_graph, expr);
        assert_ne!(
            collect_cov.status, "unresolved",
            "collect() on chained iterator receiver must not be unresolved: {collect_cov:#?}"
        );
    }

    let over_eight_source = r#"
fn run_over_eight_chain() {
    let numbers = Vec::new();
    let _call7 = numbers.into_iter().map(|x| x).take(1).take(1).take(1).take(1).collect();
    let _call8 = numbers.into_iter().map(|x| x).take(1).take(1).take(1).take(1).take(1).collect();
    let _over9 = numbers.into_iter().map(|x| x).take(1).take(1).take(1).take(1).take(1).take(1).collect();
    let _over10 = numbers.into_iter().map(|x| x).take(1).take(1).take(1).take(1).take(1).take(1).take(1).collect();
    let _over19 = numbers.into_iter().map(|x| x).take(1).take(1).take(1).take(1).take(1).take(1).take(1).take(1).take(1).take(1).take(1).take(1).take(1).take(1).take(1).take(1).collect();
}
"#;
    let over_eight_graph = linked("over_eight.rs", over_eight_source);
    for (expr, expected) in [
        ("numbers.into_iter().map(|x| x).take(1).take(1).take(1).take(1).collect", "external"),
        ("numbers.into_iter().map(|x| x).take(1).take(1).take(1).take(1).take(1).collect", "external"),
        ("numbers.into_iter().map(|x| x).take(1).take(1).take(1).take(1).take(1).take(1).collect", "unresolved"),
        ("numbers.into_iter().map(|x| x).take(1).take(1).take(1).take(1).take(1).take(1).take(1).collect", "unresolved"),
        ("numbers.into_iter().map(|x| x).take(1).take(1).take(1).take(1).take(1).take(1).take(1).take(1).take(1).take(1).take(1).take(1).take(1).take(1).take(1).take(1).collect", "unresolved"),
    ] {
        let cov = coverage(&over_eight_graph, expr);
        assert_eq!(
            crate::support::outcome(&cov.status, &cov.evidence),
            expected,
            "chain call {expr} expected status {expected}: {cov:#?}"
        );
    }
    for iter_name in ["iter", "into_iter", "iter_mut"] {
        for adapter in ["take(1)", "skip(1)", "step_by(1)", "filter(|_| true)"] {
            let r4_source = format!(
                "struct A; struct B;
                 impl A {{
                     fn {iter_name}(&self) -> A {{ A }}
                     fn take(&self, _: usize) -> B {{ B }}
                     fn skip(&self, _: usize) -> B {{ B }}
                     fn step_by(&self, _: usize) -> B {{ B }}
                     fn filter(&self, _: fn(&A) -> bool) -> B {{ B }}
                     fn finish(&self) {{}}
                 }}
                 fn run(a: A) {{
                     let item = a.{iter_name}().{adapter};
                     item.finish();
                 }}"
            );
            let r4_graph = linked("r4.rs", &r4_source);
            let r4_cov = coverage(&r4_graph, "item.finish");
            assert_ne!(
                r4_cov.status, "resolved",
                "item.finish on non-iterator B from {iter_name}.{adapter} must not resolve to A.finish: {r4_cov:#?}"
            );
        }
    }
}

#[test]
fn declarative_macro_item_projection_and_opaque_fail_closed() {
    let source = r#"
        #[macro_export]
        macro_rules! define_id {
            ($name:ident) => {
                #[derive(Clone, Debug, PartialEq, Eq, Hash)]
                pub struct $name(pub String);
                impl $name {
                    pub fn new(raw: impl Into<String>) -> Self { Self(raw.into()) }
                    pub fn as_str(&self) -> &str { &self.0 }
                }
            };
        }
        #[macro_export]
        macro_rules! define_string_enum {
            ($name:ident { $($variant:ident => $str:expr),* $(,)? }) => {
                #[derive(Default, Clone, Debug, Serialize, Deserialize)]
                pub enum $name {
                    $($variant),*
                }
                impl std::str::FromStr for $name {
                    type Err = String;
                    fn from_str(s: &str) -> Result<Self, Self::Err> {
                        Err(s.to_owned())
                    }
                }
            };
        }
        macro_rules! recursive_gen {
            ($name:ident) => {
                recursive_gen!(@inner $name);
            };
            (@inner $name:ident) => {
                pub struct $name;
            };
        }
        define_id!(NodeId);
        define_string_enum!(Status {
            Active => "active",
            Paused => "paused",
        });
        recursive_gen!(PhantomOpaque);
        fn probe() {
            let id = NodeId::new("n1");
            id.as_str();
            id.clone().as_str();
            let st = Status::default();
            st.clone();
            let active = Status::Active;
            active.clone();
            let _ = Status::from_str("active");
        }
    "#;
    let facts = acdd_index::ast::extract("src/macros_proj.rs", "rust", source).unwrap();
    for (kind, name) in [
        ("struct", "NodeId"),
        ("enum", "Status"),
        ("constant", "Active"),
        ("constant", "Paused"),
    ] {
        assert!(
            facts
                .nodes
                .iter()
                .any(|n| n.kind.as_str() == kind && n.name == name),
            "expected synthesized {kind} {name}: {facts:#?}"
        );
    }
    assert!(
        !facts.nodes.iter().any(|n| n.name == "PhantomOpaque"),
        "recursive macro must fail closed without phantom node synthesis: {facts:#?}"
    );
    assert!(
        !facts
            .nodes
            .iter()
            .any(|n| n.qualname.ends_with(".NodeId.default")),
        "NodeId did not derive Default and must not synthesize NodeId::default: {facts:#?}"
    );
    let graph = crate::common::link_facts(&std::collections::BTreeMap::from([(
        "src/macros_proj.rs".to_owned(),
        facts,
    )]));
    for expr in [
        "id.as_str",
        "id.clone().as_str",
        "Status::default",
        "st.clone",
        "active.clone",
        "Status::from_str",
    ] {
        let cov = coverage(&graph, expr);
        assert_eq!(
            cov.status, "resolved",
            "expected resolved macro-synthesized call {expr}: {cov:#?}"
        );
    }
}

const CARGO: &str =
    "[package]\nname='fx'\nversion='0.1.0'\nedition='2021'\n[lib]\nname='fx'\npath='src/lib.rs'\n";
const ITEM_MACRO: &str = "macro_rules! define_item { ($vis:vis $name:ident) => { $vis struct $name; impl $name { $vis fn build() -> Self { Self } } }; }\n";

/// Cross-module `macro_rules!` projection: each visibility route projects exactly the generated items,
/// and unimported private, ambiguous, or same-file macros never project twice or speculatively.
#[test]
fn cross_module_macro_projection_follows_visibility_and_fails_closed() {
    let exported = format!("#[macro_export]\n{ITEM_MACRO}");
    let reexported = format!("{ITEM_MACRO}pub(crate) use define_item;\n");
    for (case, files, expected) in [
        (
            "macro_export via crate path and import",
            vec![
                (
                    "src/lib.rs",
                    "mod macros;\nmod consumer;\nmod other;\n".to_owned(),
                ),
                ("src/macros.rs", exported.clone()),
                (
                    "src/consumer.rs",
                    "crate::define_item!(pub Widget);\n".to_owned(),
                ),
                (
                    "src/other.rs",
                    "use crate::define_item;\ndefine_item!(pub Gadget);\n".to_owned(),
                ),
            ],
            vec![
                "src.consumer.Widget",
                "src.consumer.Widget.build",
                "src.other.Gadget",
                "src.other.Gadget.build",
            ],
        ),
        (
            "macro_use by textual module ancestry",
            vec![
                (
                    "src/lib.rs",
                    "#[macro_use]\nmod macros;\nmod consumer;\n".to_owned(),
                ),
                ("src/macros.rs", ITEM_MACRO.to_owned()),
                (
                    "src/consumer.rs",
                    "mod inner;\ndefine_item!(pub Widget);\n".to_owned(),
                ),
                ("src/consumer/inner.rs", "define_item!(Inner);\n".to_owned()),
            ],
            vec![
                "src.consumer.Widget",
                "src.consumer.Widget.build",
                "src.consumer.inner.Inner",
                "src.consumer.inner.Inner.build",
            ],
        ),
        (
            "pub(crate) use re-export",
            vec![
                ("src/lib.rs", "mod macros;\nmod consumer;\n".to_owned()),
                ("src/macros.rs", reexported.clone()),
                (
                    "src/consumer.rs",
                    "use crate::macros::define_item;\ndefine_item!(pub Widget);\n".to_owned(),
                ),
            ],
            vec!["src.consumer.Widget", "src.consumer.Widget.build"],
        ),
        (
            "private macro in another module without import",
            vec![
                ("src/lib.rs", "mod macros;\nmod consumer;\n".to_owned()),
                ("src/macros.rs", ITEM_MACRO.to_owned()),
                ("src/consumer.rs", "define_item!(pub Widget);\n".to_owned()),
            ],
            vec![],
        ),
        (
            "ambiguous exported name",
            vec![
                (
                    "src/lib.rs",
                    "mod first;\nmod second;\nmod consumer;\n".to_owned(),
                ),
                ("src/first.rs", exported.clone()),
                ("src/second.rs", exported.clone()),
                ("src/consumer.rs", "define_item!(pub Widget);\n".to_owned()),
            ],
            vec![],
        ),
        (
            "same-file macro projects once",
            vec![
                ("src/lib.rs", "mod only;\n".to_owned()),
                (
                    "src/only.rs",
                    format!("{ITEM_MACRO}define_item!(pub Widget);\n"),
                ),
            ],
            vec!["src.only.Widget", "src.only.Widget.build"],
        ),
        (
            "foreign-qualified path never uses a local export",
            vec![
                ("src/lib.rs", "mod macros;\nmod consumer;\n".to_owned()),
                ("src/macros.rs", exported.clone()),
                (
                    "src/consumer.rs",
                    "foreign::define_item!(pub Widget);\n".to_owned(),
                ),
            ],
            vec![],
        ),
        (
            "crate path selects the named module's re-export",
            vec![
                (
                    "src/lib.rs",
                    "mod left;\nmod right;\nmod consumer;\n".to_owned(),
                ),
                ("src/left.rs", "pub(crate) mod macros;\n".to_owned()),
                ("src/left/macros.rs", reexported.clone()),
                ("src/right.rs", "pub(crate) mod macros;\n".to_owned()),
                ("src/right/macros.rs", reexported.clone()),
                (
                    "src/consumer.rs",
                    "crate::left::macros::define_item!(pub Widget);\n".to_owned(),
                ),
            ],
            vec!["src.consumer.Widget", "src.consumer.Widget.build"],
        ),
        (
            "macro_use bounded to its inline parent module",
            vec![
                (
                    "src/lib.rs",
                    "pub mod parent {\n    #[macro_use]\n    mod macro_defs;\n    pub mod child;\n}\nmod other;\n".to_owned(),
                ),
                ("src/parent/macro_defs.rs", ITEM_MACRO.to_owned()),
                ("src/parent/child.rs", "define_item!(pub Widget);\n".to_owned()),
                ("src/other.rs", "define_item!(pub Gadget);\n".to_owned()),
            ],
            vec!["src.parent.child.Widget", "src.parent.child.Widget.build"],
        ),
    ] {
        let ws = crate::common::Workspace::with_files(&[("Cargo.toml", CARGO)]);
        ws.write_all(
            &files
                .iter()
                .map(|(path, source)| (*path, source.as_str()))
                .collect::<Vec<_>>(),
        );
        ws.build();
        let generated: Vec<String> = ws
            .open()
            .prepare("SELECT qualname FROM nodes WHERE json_extract(details,'$.rust_macro_generated')=1 OR json_extract(details,'$.synthesized')=1 ORDER BY qualname")
            .unwrap()
            .query_map([], |row| row.get(0))
            .unwrap()
            .collect::<Result<_, _>>()
            .unwrap();
        assert_eq!(generated, expected, "{case}");
    }
    // Verify persisted attribute_roles facts produced through real extraction (not unit helpers).
    let role_facts = acdd_index::ast::extract(
        "src/roles.rs",
        "rust",
        "#[cfg(all(test, feature = \"x\"))]\nfn only_test() {}\n#[cfg(not(test))]\nfn not_test() {}\n#[cfg_attr(test, allow(dead_code))]\nfn attr_test() {}\n#[derive(serde::Serialize)]\nstruct Wire {}\n#[tool]\nfn tool_a() {}\n#[rmcp::tool]\nfn tool_b() {}\n#[macro_use]\nmod helper;\n",
    )
    .unwrap();
    let roles_of = |name: &str| -> acdd_index::models::details::AttributeRoles {
        serde_json::from_value(
            role_facts
                .nodes
                .iter()
                .find(|n| n.name == name)
                .unwrap_or_else(|| panic!("missing node {name}"))
                .detail_entry(acdd_index::models::details::NodeDetailKey::ATTRIBUTE_ROLES)
                .clone(),
        )
        .unwrap_or_default()
    };
    assert!(roles_of("only_test").test_only);
    assert!(!roles_of("not_test").test_only);
    assert!(!roles_of("attr_test").test_only);
    assert!(roles_of("Wire").wire_schema);
    assert!(roles_of("tool_a").tool);
    assert!(roles_of("tool_b").tool);
    assert!(roles_of("helper").macro_use);
    // Re-projecting unchanged items and unmatched module-level invocations rewrites only the edit.
    let ws = crate::common::Workspace::with_files(&[
        ("Cargo.toml", CARGO),
        ("src/lib.rs", "mod macros;\nmod consumer;\nmod tls;\n"),
        ("src/macros.rs", &exported),
        ("src/consumer.rs", "crate::define_item!(pub Widget);\n"),
        ("src/tls.rs", "thread_local! { static SLOT: u8 = 0; }\n"),
    ]);
    ws.build();
    ws.write("src/macros.rs", &format!("{exported}// edited\n"));
    assert_eq!(ws.delta(&["src/macros.rs"])["rewritten_files"], 1);
}
