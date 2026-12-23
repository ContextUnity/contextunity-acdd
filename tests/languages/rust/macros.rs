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
    // Shadows apply by enclosing scope, and a nested item's block never drops the outer body's.
    for (label, source) in [
        ("module", "mod m { macro_rules! vec { () => { 1 }; } fn run() { let item = vec![1]; item.len(); } }"),
        ("block", "fn run() { macro_rules! vec { () => { 1 }; } let item = vec![1]; item.len(); }"),
        ("body-import-around-nested-fn", "mod local { macro_rules! vec { () => { 1 }; } pub(crate) use vec; } fn run() { use local::vec; fn inner() { { 1 }; } let item = vec![1]; item.len(); }"),
    ] {
        cases.push(Case { case_id: format!("enclosing_scope_macros_shadow_stdlib_results/{label}"), path: "probe.rs", source: source.to_owned(), expected: vec![("item.len".to_owned(), "external", false, "", false)], clean_parse: true });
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
        macro_rules! pick {
            ($name:ident) => { pub struct $name; };
            ($name:ident, $kind:expr) => { pub enum $name { Only } };
            ($name:ident [$tag:ident]) => { pub fn $name() {} };
        }
        macro_rules! with_len {
            ($name:ident) => { impl $name { pub fn len(&self) -> usize { 0 } } };
        }
        macro_rules! sized {
            ($(#[$meta:meta])* $name:ident) => { $(#[$meta])* pub struct $name; with_len!($name); };
        }
        macro_rules! fixed_ids {
            ($($(#[$doc:meta])* $variant:ident => $wire:literal,)+) => {
                pub enum FixedId { $($(#[$doc])* $variant,)+ }
            };
        }
        #[cfg(unix)]
        macro_rules! twin { ($name:ident) => { pub struct $name; }; }
        #[cfg(not(unix))]
        macro_rules! twin { ($name:ident) => {}; }
        macro_rules! munch {
            (@acc [$($done:ident)*]) => { pub enum Munched { $($done),* } };
            (@acc [$($done:ident)*] $head:ident $($rest:tt)*) => { munch!(@acc [$($done)* $head] $($rest)*); };
            ($($all:tt)*) => { munch!(@acc [] $($all)*); };
        }
        macro_rules! ping { ($name:ident) => { pong!($name); }; }
        macro_rules! pong { ($name:ident) => { ping!($name); pub struct $name; }; }
        macro_rules! fan {
            ($name:ident;) => { impl $name {} };
            ($name:ident; $head:tt $($rest:tt)*) => { fan!($name; $($rest)*); fan!($name; $($rest)*); };
        }
        macro_rules! fanned { ($name:ident; $($t:tt)*) => { pub struct $name; fan!($name; $($t)*); }; }
        macro_rules! deep { ($name:ident $body:tt) => { pub struct $name; }; }
        macro_rules! wrap { ($name:ident $body:tt) => { deep!($name ((((((((($body))))))))) ); }; }
        macro_rules! grid { ($name:ident $([$($cell:tt)*])*) => { pub struct $name; }; }
        macro_rules! wide { ($name:ident { $($v:ident)* }) => { pub enum $name { $($v),* } }; }
        macro_rules! pair {
            ($a:ident) => { pub struct $a; };
            ($a:ident, $b:ident, $c:ident) => { pub struct $a; pub struct $b; pair!($c); };
        }
        macro_rules! twofold { ($a:ident, $b:ident) => { pub struct $a; pick!($b); }; }
        macro_rules! grow {
            ($name:ident [] $($t:tt)*) => { pub struct $name; };
            ($name:ident [$c:tt $($n:tt)*] $($t:tt)*) => { grow!($name [$($n)*] ($($t)*) ($($t)*)); };
        }
        macro_rules! forever {
            ($name:ident) => { forever!($name); };
        }
        #[cfg(unix)]
        macro_rules! gated { ($name:ident) => { pub struct $name; }; }
        #[cfg(not(unix))]
        macro_rules! gated { ($name:ident) => { pub enum $name {} }; }
        define_id!(NodeId);
        define_string_enum!(Status {
            Active => "active",
            Paused => "paused",
        });
        recursive_gen!(Recursed);
        pick!(OneArm);
        pick!(TwoArm, "kind");
        pick!(three_arm [tagged]);
        pick! { Unmatched Arm }
        sized!(
            /// Doc comments match `$(#[$meta])*` zero times.
            Sized1
        );
        fixed_ids! {
            /// First.
            Alpha => "a",
            Beta => "b",
        }
        forever!(Looping);
        gated!(CfgGhost);
        twin!(TwinGhost);
        munch!(Alpha Beta);
        ping!(PingPong);
        fanned!(SmallFan; a a);
        fanned!(HugeFan; a a a a a a a a a a a a a a);
        proc_item!(ProcGhost);
        pair!(PairA, PairB, PairC);
        grow!(SmallGrow [a a] x);
        grow!(HugeGrow [a a a a a a a a a a a a a a a] x);
        macro_rules! generic { ($name:ident) => { pub struct $name<T>(T); impl<T> $name<T> { pub fn added() {} } }; }
        macro_rules! const_fn { ($name:ident) => { pub const fn $name() {} }; }
        generic!(Wrapped);
        macro_rules! dto { ($vis:vis $name:ident<$($lt:lifetime),+> { $($(#[$attr:meta])* $f:ident: $t:ty),+ $(,)? }) => { #[derive(Debug)] $vis struct $name<$($lt),+> { $($(#[$attr])* $f: $t,)+ } }; }
        const_fn!(const_made);
        dto!(pub Borrowed<'a, 'b> { a: &'a str, #[allow(dead_code)] b: &'b str });
        pub struct Existing;
        with_len!(Existing);
        twofold!(Fresh, Existing);
        thread_local! { pub static SLOT: u8 = 0; }
        std::thread_local! { static OTHER_SLOT: u8 = 0; }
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
    // Token-tree nesting past the cap, also when transcription wraps a captured group, and nested
    // repetitions past the work budget fail closed instead of recursing or scanning without bound;
    // enum variants past the item limit, also wide distinct-name lists, fail closed instead of truncating.
    let nest = |depth: usize| format!("{}{}", "(".repeat(depth), ")".repeat(depth));
    let grid = |side: usize| format!("[{}]", "c ".repeat(side)).repeat(side);
    let names = |count: usize| (0..count).map(|i| format!("V{i} ")).collect::<String>();
    let source = format!(
        "{source}deep!(ShallowNest {});\ndeep!(DeepNest {});\nwrap!(WrapShallow {});\nwrap!(WrapDeep {});\ngrid!(GridSmall {});\ngrid!(GridHuge {});\nwide!(AtLimit {{ {} }});\nwide!(OverLimit {{ {} }});\nwide!(WideNames {{ {} }});\n",
        nest(4),
        nest(40),
        nest(4),
        nest(28),
        grid(2),
        grid(200),
        names(128),
        names(129),
        names(4000)
    );
    let facts = acdd_index::ast::extract("src/macros_proj.rs", "rust", &source).unwrap();
    // Arm selection, recursion, nesting, and fixed names project; unmatched, divergent,
    // cfg-ambiguous, and proc-macro invocations fail closed.
    for (kind, qualname, projected) in [
        ("struct", "NodeId", true),
        ("enum", "Status", true),
        ("constant", "Status.Active", true),
        ("constant", "Status.Paused", true),
        ("struct", "Recursed", true),
        ("struct", "OneArm", true),
        ("enum", "TwoArm", true),
        ("function", "three_arm", true),
        ("method", "Sized1.len", true),
        ("enum", "FixedId", true),
        ("constant", "FixedId.Alpha", true),
        ("constant", "FixedId.Beta", true),
        // A bare `thread_local!` waits for the pre-link pass to rule out shadowing macros.
        ("constant", "SLOT", false),
        ("constant", "OTHER_SLOT", true),
        ("struct", "Unmatched", false),
        ("struct", "Looping", false),
        ("struct", "CfgGhost", false),
        ("enum", "CfgGhost", false),
        ("struct", "ProcGhost", false),
        ("struct", "TwinGhost", false),
        ("enum", "Munched", true),
        ("constant", "Munched.Alpha", true),
        ("constant", "Munched.Beta", true),
        ("struct", "PingPong", false),
        ("struct", "SmallFan", true),
        ("struct", "HugeFan", false),
        ("struct", "ShallowNest", true),
        ("struct", "DeepNest", false),
        ("struct", "WrapShallow", true),
        ("struct", "WrapDeep", false),
        ("struct", "GridSmall", true),
        ("struct", "GridHuge", false),
        ("enum", "AtLimit", true),
        ("constant", "AtLimit.V127", true),
        ("enum", "OverLimit", false),
        ("enum", "WideNames", false),
        // A multi-item arm blocks its nested calls; a colliding planned item blocks its siblings.
        ("struct", "PairA", false),
        ("struct", "PairC", false),
        ("struct", "Fresh", false),
        ("struct", "SmallGrow", true),
        ("struct", "HugeGrow", false),
        ("struct", "Wrapped", true),
        ("method", "Wrapped.added", true),
        ("function", "const_made", true),
        ("struct", "Borrowed", true),
        // Impl-only arms extending existing types wait for the pre-link pass and complete module facts.
        ("method", "Existing.len", false),
    ] {
        let qualname = format!("src.macros_proj.{qualname}");
        let present = facts
            .nodes
            .iter()
            .any(|n| n.kind.as_str() == kind && n.qualname == qualname);
        if projected {
            assert!(present, "expected projected {kind} {qualname}: {facts:#?}");
        } else {
            assert!(
                !present,
                "must fail closed without {kind} {qualname}: {facts:#?}"
            );
        }
    }
    // A qualified `pub const fn` stays public; an impl-only arm on an existing type defers to the
    // pre-link pass yet keeps its target-type fact so its trait impls attach.
    let const_fn = facts
        .nodes
        .iter()
        .find(|n| n.qualname.ends_with(".const_made"));
    let is_public = acdd_index::models::details::NodeDetailKey::IS_PUBLIC;
    assert!(
        const_fn.is_some_and(|n| n.detail_entry(is_public) == true),
        "{const_fn:#?}"
    );
    // Extraction itself stamps file-local expansions, so the pre-link pass can skip such files.
    for (expression, expected) in [("const_fn", "expanded"), ("proc_item", "")] {
        let hint = facts
            .references
            .iter()
            .find(|reference| reference.kind == "calls" && reference.expression == expression)
            .and_then(|reference| reference.receiver_hint.as_ref());
        assert!(
            matches!(hint, Some(acdd_index::models::ReceiverHint::CallResult { member, .. }) if member == expected),
            "{expression}: {hint:?}"
        );
    }
    let module = facts.nodes.iter().find(|n| n.qualname == "src.macros_proj");
    let key = acdd_index::models::details::NodeDetailKey::RUST_MACRO_TYPE_INVOCATIONS;
    let invocations = module.and_then(|module| module.detail_entry(key).as_array().cloned());
    let fact = serde_json::json!(["with_len", "Existing"]);
    assert!(
        invocations.is_some_and(|all| all.contains(&fact)),
        "{module:#?}"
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
const FORWARD_MACRO: &str =
    "#[macro_export]\nmacro_rules! forward { ($name:ident) => { $crate::define_item!(pub $name); }; }\n";
const DEFS_CARGO: &str = "[package]\nname='defs'\nversion='0.1.0'\nedition='2021'\n";
const ENUM_MACRO: &str =
    "macro_rules! define_item { ($vis:vis $name:ident) => { $vis enum $name {} }; }\n";
const OPAQUE_TLS: &str = "macro_rules! thread_local { ($($t:tt)*) => {}; }\n";
const SAME_LINE: &str = "macro_rules! local_item { ($name:ident) => { pub struct $name; }; }\nlocal_item!(Local); local_item!(+); crate::define_item!(pub Remote);\n";

/// Generated nodes plus `macro_expansion_not_analyzed` gaps (`gap path:line`), sorted.
fn projection_snapshot(ws: &crate::common::Workspace, extra: &str) -> Vec<String> {
    let conn = ws.open();
    let gaps = "SELECT 'gap '||(SELECT path FROM path_dictionary WHERE path_id=r.path_id)||':'||r.line FROM resolution_coverage r JOIN coverage_expressions x ON x.expression_id=r.expression_id WHERE x.expression='macro_expansion_not_analyzed'";
    let sql = format!("SELECT qualname FROM nodes WHERE json_extract(details,'$.rust_macro_generated')=1 OR json_extract(details,'$.synthesized')=1 UNION ALL {gaps} {extra} ORDER BY 1");
    let mut statement = conn.prepare(&sql).unwrap();
    let rows = statement.query_map([], |row| row.get(0)).unwrap();
    rows.collect::<Result<_, _>>().unwrap()
}

/// Cross-module `macro_rules!` projection: each visibility route projects exactly the generated items,
/// and unimported private, ambiguous, or same-file macros never project twice or speculatively.
#[test]
fn cross_module_macro_projection_follows_visibility_and_fails_closed() {
    let exported = format!("#[macro_export]\n{ITEM_MACRO}");
    let reexported = format!("{ITEM_MACRO}pub(crate) use define_item;\n");
    for (case, files, expected) in [
        (
            "macro_export via crate path and import; a foreign path never uses it",
            vec![
                (
                    "src/lib.rs",
                    "mod macros;\nmod consumer;\nmod other;\nmod foreign;\n".to_owned(),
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
                (
                    "src/foreign.rs",
                    "foreign::define_item!(pub Ghost);\n".to_owned(),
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
            "crate path, import, and alias select the named module's re-export over root exports",
            vec![
                (
                    "src/lib.rs",
                    "mod left;\nmod right;\nmod consumer;\nmod imported;\nmod exports;\nmod aliased;\nmod defs;\nmod inline;\n".to_owned(),
                ),
                (
                    "src/exports.rs",
                    format!("#[macro_export]\n{ENUM_MACRO}#[macro_export]\n{}", ENUM_MACRO.replace("define_item", "pick")),
                ),
                (
                    "src/aliased.rs",
                    "use crate::right::macros::define_item as pick;\npick!(pub Aliased);\n".to_owned(),
                ),
                ("src/left.rs", "pub(crate) mod macros;\n".to_owned()),
                ("src/left/macros.rs", reexported.clone()),
                ("src/right.rs", "pub(crate) mod macros;\n".to_owned()),
                ("src/right/macros.rs", reexported.clone()),
                (
                    "src/consumer.rs",
                    "crate::left::macros::define_item!(pub Widget);\n".to_owned(),
                ),
                (
                    "src/imported.rs",
                    "use crate::right::macros::define_item;\ndefine_item!(pub Picked);\n"
                        .to_owned(),
                ),
                // An inline module's re-export is addressable by its lexical path, also through
                // `self::`/`super::` inside it; neither it nor a same-scope import of another
                // module's macro re-exports the competing file-root definition.
                (
                    "src/defs.rs",
                    format!("{ENUM_MACRO}use crate::left::macros::define_item;\npub(crate) mod right {{\n{reexported}self::define_item!(pub Local);\nmod nested {{ super::define_item!(pub Nested); }}\n}}\n"),
                ),
                (
                    "src/inline.rs",
                    "use crate::defs::right::define_item as pick;\npick!(pub Inline);\ncrate::defs::define_item!(pub Ghost);\n".to_owned(),
                ),
            ],
            vec![
                "gap src/inline.rs:3",
                "src.aliased.Aliased",
                "src.aliased.Aliased.build",
                "src.consumer.Widget",
                "src.consumer.Widget.build",
                "src.defs.right.Local",
                "src.defs.right.Local.build",
                "src.defs.right.nested.Nested",
                "src.defs.right.nested.Nested.build",
                "src.imported.Picked",
                "src.imported.Picked.build",
                "src.inline.Inline",
                "src.inline.Inline.build",
            ],
        ),
        (
            "ambiguous, unexported, same-named, and opaque definitions fail closed",
            vec![
                (
                    "src/lib.rs",
                    "mod first;\nmod second;\nmod consumer;\n".to_owned(),
                ),
                ("src/first.rs", exported.clone()),
                ("src/second.rs", exported.clone()),
                ("crates/hidden/Cargo.toml", DEFS_CARGO.to_owned()),
                ("crates/hidden/src/lib.rs", ITEM_MACRO.to_owned()),
                ("crates/dup/Cargo.toml", DEFS_CARGO.to_owned()),
                ("crates/dup/src/lib.rs", exported.clone()),
                ("libs/dup/Cargo.toml", DEFS_CARGO.to_owned()),
                ("libs/dup/src/lib.rs", exported.clone()),
                ("crates/twin/Cargo.toml", DEFS_CARGO.to_owned()),
                (
                    "crates/twin/src/lib.rs",
                    format!("#[cfg(unix)]\n#[macro_export]\n{ITEM_MACRO}#[cfg(not(unix))]\n#[macro_export]\nmacro_rules! define_item {{ ($($t:tt)*) => {{}}; }}\n"),
                ),
                (
                    "src/consumer.rs",
                    "define_item!(pub A);\nhidden::define_item!(pub B);\ndup::define_item!(pub C);\ntwin::define_item!(pub D);\n".to_owned(),
                ),
            ],
            vec![],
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
        (
            "workspace crate paths, imports, $crate anchoring, and competing imports",
            vec![
                (
                    "src/lib.rs",
                    "mod macros;\nmod consumer;\nmod other;\nmod shadowed;\nmod competing;\n"
                        .to_owned(),
                ),
                (
                    "src/macros.rs",
                    format!("#[macro_export]\n{ENUM_MACRO}#[macro_export]\nmacro_rules! root_forward {{ ($name:ident) => {{ $crate::define_item!(pub $name); }}; }}\n"),
                ),
                ("crates/defs/Cargo.toml", DEFS_CARGO.to_owned()),
                ("crates/defs/src/lib.rs", format!("{exported}{FORWARD_MACRO}")),
                (
                    "src/consumer.rs",
                    "defs::define_item!(pub Widget);\ndefs::forward!(Fwd);\ncrate::root_forward!(Root);\n".to_owned(),
                ),
                (
                    "src/other.rs",
                    "use defs::define_item;\ndefine_item!(pub Gadget);\n".to_owned(),
                ),
                (
                    "src/shadowed.rs",
                    format!("{ENUM_MACRO}defs::define_item!(pub Shadow);\n"),
                ),
                (
                    "src/competing.rs",
                    "#[cfg(unix)]\nuse defs::define_item;\n#[cfg(not(unix))]\nuse crate::macros::define_item;\ndefine_item!(pub Clash);\n".to_owned(),
                ),
            ],
            vec![
                "gap src/competing.rs:5",
                "src.consumer.Fwd",
                "src.consumer.Fwd.build",
                "src.consumer.Root",
                "src.consumer.Widget",
                "src.consumer.Widget.build",
                "src.other.Gadget",
                "src.other.Gadget.build",
                "src.shadowed.Shadow",
                "src.shadowed.Shadow.build",
            ],
        ),
        (
            "bare thread_local projects unless a local, imported, macro_use, or glob macro may shadow it",
            vec![
                (
                    "src/lib.rs",
                    "mod macros;\nmod local;\nmod imported;\nmod plain;\nmod glob;\npub mod parent {\n    #[macro_use]\n    mod tls;\n    pub mod child;\n}\n".to_owned(),
                ),
                ("src/macros.rs", format!("{OPAQUE_TLS}pub(crate) use thread_local;\n")),
                ("src/local.rs", format!("{OPAQUE_TLS}thread_local! {{ static LOCAL: u8 = 0; }}\n")),
                (
                    "src/imported.rs",
                    "use crate::macros::thread_local;\nthread_local! { static IMPORTED: u8 = 0; }\n".to_owned(),
                ),
                ("src/plain.rs", "thread_local! {\n    pub static PLAIN: u8 = 0;\n}\n".to_owned()),
                ("src/glob.rs", "use crate::macros::*;\nthread_local! { static GLOB: u8 = 0; }\n".to_owned()),
                ("src/parent/tls.rs", OPAQUE_TLS.to_owned()),
                ("src/parent/child.rs", "thread_local! { static CHILD: u8 = 0; }\n".to_owned()),
            ],
            vec!["gap src/local.rs:2", "src.plain.PLAIN"],
        ),
        (
            "declared proc macro dependency keeps an explicit gap",
            vec![
                ("Cargo.toml", format!("{CARGO}[dependencies]\nprocs={{path='crates/procs'}}\n")),
                ("src/lib.rs", "mod consumer;\n".to_owned()),
                (
                    "crates/procs/Cargo.toml",
                    "[package]\nname='procs'\nversion='0.1.0'\nedition='2021'\n[lib]\nproc-macro=true\n".to_owned(),
                ),
                (
                    "crates/procs/src/lib.rs",
                    "use proc_macro::TokenStream;\n#[proc_macro]\npub fn make_item(input: TokenStream) -> TokenStream { input }\n".to_owned(),
                ),
                ("src/consumer.rs", "use procs::make_item;\nmake_item!(pub struct Ghost;);\n".to_owned()),
            ],
            vec!["gap src/consumer.rs:2"],
        ),
        (
            "same-file and same-line invocations are projected and stamped per position; arms mixing unrepresentable items and over-limit enums stay unstamped gaps",
            vec![
                ("src/lib.rs", "mod macros;\nmod consumer;\nmod only;\nmod mixed;\n".to_owned()),
                ("src/macros.rs", exported.clone()),
                ("src/consumer.rs", SAME_LINE.to_owned()),
                (
                    "src/only.rs",
                    format!("{ITEM_MACRO}define_item!(pub Single);\n"),
                ),
                (
                    "src/mixed.rs",
                    format!(
                        "macro_rules! helper {{ ($name:ident) => {{ pub struct $name; }}; }}\nmacro_rules! with_const {{ ($name:ident) => {{ pub const EXTRA: u8 = 0; helper!($name); }}; }}\nmacro_rules! foreign_impl {{ ($name:ident) => {{ pub struct $name; impl Existing {{ pub fn added() {{}} }} }}; }}\nmacro_rules! wide {{ ($name:ident {{ $($v:ident)* }}) => {{ pub enum $name {{ $($v),* }} }}; }}\nwith_const!(ConstFwd);\nforeign_impl!(Foreign);\nwide!(OverLimit {{ {} }});\nhelper!(Plain);\n",
                        (0..129).map(|i| format!("V{i} ")).collect::<String>()
                    ),
                ),
            ],
            vec![
                "gap src/consumer.rs:2",
                "gap src/mixed.rs:5",
                "gap src/mixed.rs:6",
                "gap src/mixed.rs:7",
                "src.consumer.Local",
                "src.consumer.Remote",
                "src.consumer.Remote.build",
                "src.mixed.Plain",
                "src.only.Single",
                "src.only.Single.build",
            ],
        ),
        (
            "impl-only arms extend exactly one existing type of the complete module, also before its declaration, with the file-local macro winning over a same-name import, outer or nested; missing, cfg twins around the call, or a same-name generated fn alone stay gaps, as do item repetitions",
            vec![
                ("src/lib.rs", "mod impls;\nmod defs;\nmod competing;\nmod nested;\n".to_owned()),
                (
                    "src/defs.rs",
                    "macro_rules! foreign { ($name:ident) => { impl $name { pub fn wrong() {} } }; }\npub(crate) use foreign;\n".to_owned(),
                ),
                (
                    "src/competing.rs",
                    "use crate::defs::foreign as validated;\nmacro_rules! validated { ($name:ident) => { impl $name { pub fn local() {} } }; }\npub struct Target;\nvalidated!(Target);\n".to_owned(),
                ),
                (
                    "src/nested.rs",
                    "use crate::defs::foreign as helper;\nmacro_rules! helper { ($name:ident) => { impl $name { pub fn local() {} } }; }\nmacro_rules! validated { ($name:ident) => { helper!($name); }; }\npub struct Target;\nvalidated!(Target);\n".to_owned(),
                ),
                (
                    "src/impls.rs",
                    "macro_rules! pick { ($name:ident) => { pub struct $name; }; }\nmacro_rules! attr_rep { ($name:ident $(, $extra:ident)*) => { $(#[allow(dead_code)] struct $extra;)* pick!($name); }; }\nmacro_rules! validated { ($name:ident) => { impl $name { pub fn as_str(&self) -> &str { &self.0 } } impl std::fmt::Display for $name { fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result { Ok(()) } } }; }\nmacro_rules! named_fn { ($name:ident) => { pub fn $name() {} validated!($name); }; }\nattr_rep!(AttrRep, Extra);\nvalidated!(Early);\npub struct Early(String);\n#[cfg(unix)]\npub struct Dup(String);\nvalidated!(Dup);\n#[cfg(not(unix))]\npub struct Dup(String);\nvalidated!(Missing);\nnamed_fn!(Lone);\npub struct Shared { value: u8 }\nnamed_fn!(Shared);\npub struct Late(String);\nvalidated!(Late);\n".to_owned(),
                ),
            ],
            vec![
                "gap src/impls.rs:10",
                "gap src/impls.rs:13",
                "gap src/impls.rs:14",
                "gap src/impls.rs:5",
                "src.competing.Target.local",
                "src.impls.Early.as_str",
                "src.impls.Early.fmt",
                "src.impls.Early.to_string",
                "src.impls.Late.as_str",
                "src.impls.Late.fmt",
                "src.impls.Late.to_string",
                "src.impls.Shared",
                "src.impls.Shared.as_str",
                "src.impls.Shared.fmt",
                "src.impls.Shared.to_string",
                "src.nested.Target.local",
            ],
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
        assert_eq!(projection_snapshot(&ws, ""), expected, "{case}");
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
    // Re-projecting unchanged direct, nested, and unmatched module-level invocations rewrites only the edit.
    let macros = format!("{exported}{FORWARD_MACRO}");
    let ws = crate::common::Workspace::with_files(&[
        ("Cargo.toml", CARGO),
        ("src/lib.rs", "mod macros;\nmod consumer;\nmod tls;\n"),
        ("src/macros.rs", &macros),
        (
            "src/consumer.rs",
            "crate::define_item!(pub Widget);\ncrate::forward!(Fwd);\n",
        ),
        ("src/tls.rs", "thread_local! { static SLOT: u8 = 0; }\n"),
    ]);
    ws.build();
    ws.write("src/macros.rs", &format!("{macros}// edited\n"));
    assert_eq!(ws.delta(&["src/macros.rs"])["rewritten_files"], 1);
    // A semantic macro edit re-projects to exactly the cold-build nodes, edges, and gaps, keeping the
    // same-line file-local item.
    let edited = exported.replace("fn build()", "fn rebuild()");
    let files = |macros: &str| {
        let files = [
            ("Cargo.toml", CARGO),
            ("src/lib.rs", "mod macros;\nmod consumer;\n"),
        ];
        let ws = crate::common::Workspace::with_files(&files);
        ws.write_all(&[("src/macros.rs", macros), ("src/consumer.rs", SAME_LINE)]);
        ws.build();
        ws
    };
    let delta = files(&exported);
    delta.write("src/macros.rs", &edited);
    delta.delta(&["src/macros.rs"]);
    let edges = "UNION ALL SELECT 'edge '||s.id||' '||e.kind||' '||d.id FROM edges e JOIN nodes s ON s.node_hash=e.src_hash JOIN nodes d ON d.node_hash=e.dst_hash";
    let snapshot = projection_snapshot(&delta, edges);
    assert!(
        snapshot
            .iter()
            .any(|row| row == "src.consumer.Remote.rebuild"),
        "{snapshot:#?}"
    );
    assert_eq!(snapshot, projection_snapshot(&files(&edited), edges));
}
