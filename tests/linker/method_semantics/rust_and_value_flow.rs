use super::*;

#[test]
fn rust_linker_core_contract_matrix() {
    use std::collections::BTreeMap;

    // 1. External/stdlib trait impls & unproven_bounds preserve receivers_by_method
    //    without leaking external trait methods into inherent members.
    // 2. Generic/lifetime impl qualnames normalize `<...>` for Type::method / self.method / .method.
    // 3. receiver_type_name strips balanced `<...>` generic/lifetime arguments.
    // 4. Value bindings do not shadow Rust type/module `::` namespaces.
    // 5. &dyn Trait resolves parameter trait objects & emits single trait_object_dispatch row.
    // 6. Mutually exclusive #[cfg(...)] siblings disambiguate; non-exclusive stay ambiguous.
    let files: BTreeMap<String, _> = [
        (
            "src/interner.rs",
            r#"
pub struct LinkerInterner<'a> { pub label: &'a str }
impl<'a> LinkerInterner<'a> {
    pub fn from_catalog(label: &'a str) -> Self { Self { label } }
    pub fn intern(&mut self) -> &'a str { self.peek() }
    fn peek(&self) -> &'a str { self.label }
}
"#,
        ),
        (
            "src/lib.rs",
            r#"
mod interner;

pub struct Worker;
impl Worker {
    pub fn build() -> Self { Self }
    pub fn finish(&self) {}
    pub fn bounded<T: Clone>(&self, _value: T) {
        self.finish();
        let _ = Self::build();
    }
}
impl Default for Worker {
    fn default() -> Self { Self::build() }
}
impl std::fmt::Display for Worker {
    fn fmt(&self, _f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        self.finish();
        Ok(())
    }
}

pub trait Engine {
    fn execute(&self);
}
pub struct FastEngine;
impl Engine for FastEngine {
    fn execute(&self) {}
}

pub struct Platform;
impl Platform {
    #[cfg(feature = "lang-rust")]
    /// Enabled variant.
    pub fn active(&self) {}

    #[cfg(not(feature = "lang-rust"))]
    /// Disabled variant.
    pub fn active(&self) {}
}

#[cfg(unix)]
/// Unix implementation.
fn platform_call() {}
#[cfg(not(unix))]
/// Non-unix implementation.
fn platform_call() {}

#[cfg(target_os = "linux")]
fn os_call() {}
#[cfg(target_os = "macos")]
fn os_call() {}

#[cfg(feature = "alpha")]
fn non_exclusive_cfg() {}
#[cfg(feature = "beta")]
fn non_exclusive_cfg() {}

fn exercise<'a>(
    interner: &mut interner::LinkerInterner<'a>,
    opt: Option<Worker>,
    items: Vec<Worker>,
    map: std::collections::BTreeMap<String, Vec<Worker>>,
    engine: &'a (dyn Engine + Sync),
    writer: &mut dyn std::io::Write,
    maybe_engine: Option<&'a dyn Engine>,
    platform: &Platform,
    worker: &Worker,
) {
    let _ = interner::LinkerInterner::from_catalog("x");
    let _ = interner.intern();
    let _ = opt.is_some();
    let _ = items.len();
    let _ = map.is_empty();
    engine.execute();
    let _ = writer.flush();
    let _ = maybe_engine.is_some();
    platform.active();
    platform_call();
    os_call();
    non_exclusive_cfg();
    worker.fmt();
}
"#,
        ),
    ]
    .into_iter()
    .map(|(path, src)| {
        let facts = ast::extract(path, "rust", src).unwrap();
        assert!(facts.errors.is_empty(), "{path}: {:?}", facts.errors);
        (path.to_owned(), facts)
    })
    .collect();

    // Generic/lifetime impl qualnames must be normalized without `<'a>`.
    let interner_nodes = &files["src/interner.rs"].nodes;
    assert!(
        interner_nodes
            .iter()
            .any(|n| n.kind == acdd_index::models::tags::NodeKind::Method
                && n.qualname.ends_with(".LinkerInterner.from_catalog")),
        "expected normalized qualname without <'a>: {interner_nodes:#?}"
    );
    assert!(
        !interner_nodes.iter().any(|n| n.qualname.contains("<'a>")),
        "unexpected generic qualname leak: {interner_nodes:#?}"
    );

    let graph = crate::common::link_facts(&files);

    // Table-driven coverage status contract rows
    let coverage_cases = [
        ("src/lib.rs", "Self::build", "resolved"),
        ("src/lib.rs", "self.finish", "resolved"),
        ("src/interner.rs", "self.peek", "resolved"),
        (
            "src/lib.rs",
            "interner::LinkerInterner::from_catalog",
            "resolved",
        ),
        ("src/lib.rs", "interner.intern", "resolved"),
        ("src/lib.rs", "opt.is_some", "external"),
        ("src/lib.rs", "items.len", "external"),
        ("src/lib.rs", "map.is_empty", "external"),
        ("src/lib.rs", "maybe_engine.is_some", "external"),
        ("src/lib.rs", "platform.active", "resolved"),
        ("src/lib.rs", "platform_call", "resolved"),
        ("src/lib.rs", "os_call", "resolved"),
        ("src/lib.rs", "non_exclusive_cfg", "ambiguous"),
        // External trait `Display::fmt` must NOT leak into inherent lookup
        ("src/lib.rs", "worker.fmt", "unresolved"),
    ];
    for (path, expression, expected_status) in coverage_cases {
        assert!(
            graph.coverage.iter().any(|row| row.path == path
                && row.expression == expression
                && row.status == expected_status),
            "{path} `{expression}` expected status `{expected_status}`, got: {:#?}",
            graph
                .coverage
                .iter()
                .filter(|row| row.path == path && row.expression == expression)
                .collect::<Vec<_>>()
        );
    }

    // No "Self has no indexed impl receiver" failures in external trait impls or unproven_bounds.
    assert!(
        !graph
            .coverage
            .iter()
            .any(|row| row.evidence.contains("Self has no indexed impl receiver")),
        "unexpected Self receiver failure: {:#?}",
        graph.coverage
    );

    // &dyn (Engine + Sync) emits inferred call to trait decl + possible_calls to FastEngine.
    assert!(
        graph.edges.iter().any(|e| e.kind == "calls"
            && e.evidence == "engine.execute"
            && e.confidence == "inferred"),
        "missing inferred dyn trait call: {:#?}",
        graph.edges
    );
    assert!(
        graph.edges.iter().any(|e| e.kind == "possible_calls"
            && e.evidence == "engine.execute"
            && e.confidence == "possible"),
        "missing possible_calls implementor edge: {:#?}",
        graph.edges
    );

    // External &mut dyn std::io::Write emits exactly ONE trait_object_dispatch row (no duplicate unresolved row).
    let writer_rows: Vec<_> = graph
        .coverage
        .iter()
        .filter(|row| {
            row.path == "src/lib.rs"
                && (row.expression == "writer.flush"
                    || (row.expression == "trait_object_dispatch"
                        && row.evidence.contains("writer")))
        })
        .collect();
    assert_eq!(
        writer_rows.len(),
        1,
        "external dyn Trait call must not double-emit unresolved coverage: {writer_rows:#?}"
    );
    assert_eq!(writer_rows[0].expression, "trait_object_dispatch");
}

fn assert_lib_coverage_statuses(conn: &rusqlite::Connection, expected: &[(&str, &str)]) {
    let mut stmt = conn
        .prepare(
            "SELECT r.status, e.evidence FROM resolution_coverage r
             JOIN path_dictionary p ON p.path_id = r.path_id
             JOIN coverage_expressions x ON x.expression_id = r.expression_id
             JOIN coverage_evidence e ON e.evidence_id = r.evidence_id
             WHERE p.path = 'src/lib.rs' AND x.expression = ?1
             LIMIT 1",
        )
        .unwrap();
    for &(expr, expected_status) in expected {
        let (status, ev) = stmt
            .query_row([expr], |row| {
                Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?))
            })
            .unwrap_or_else(|e| panic!("missing coverage row for {expr}: {e}"));
        assert_eq!(status, expected_status, "expr={expr} evidence={ev}");
    }
}

#[test]
fn rust_zero_heuristic_resolution_extensions_matrix() {
    let workspace = Workspace::with_files(&[
    (
        "Cargo.toml",
        "[package]\nname = \"probe\"\nversion = \"0.1.0\"\nedition = \"2021\"\n[dependencies]\nrusqlite = \"0.32\"\ntree-sitter = \"0.24\"\n",
    ),
    (
        "src/enums.rs",
        r#"
macro_rules! closed_enum {
    ($vis:vis enum $name:ident { $($variant:ident),+ $(,)? }) => {
        $vis enum $name { $($variant),+ }
        impl $name { pub fn tag(&self) -> u8 { 1 } }
    };
}
closed_enum! { pub enum PublicKind { Alpha, Beta } }
closed_enum! { enum HiddenKind { Gamma } }
"#,
    ),
    (
        "src/codec.rs",
        r#"
pub trait WireEncode { fn encode(&self, out: &mut Vec<u8>); }
impl WireEncode for &str { fn encode(&self, _out: &mut Vec<u8>) {} }
impl WireEncode for u64 { fn encode(&self, _out: &mut Vec<u8>) {} }
pub struct Store;
impl Store { pub fn ping(&self) {} }
pub fn with_store(f: impl FnOnce(&Store)) { let s = Store; f(&s); }
pub fn visit_tree<'a>(root: tree_sitter::Node<'a>, mut cb: impl FnMut(tree_sitter::Node<'a>, bool)) {
    cb(root, true);
}
"#,
    ),
    (
        "src/lib.rs",
        r#"
mod codec;
mod enums;
use std::time::Instant;
use crate::enums::PublicKind;
use crate::enums::HiddenKind;
use crate::codec::{with_store, visit_tree, Store, WireEncode};

fn check(
    a: &str,
    b: &str,
    n: u64,
    out: &mut Vec<u8>,
    root: tree_sitter::Node<'_>,
    conn: &rusqlite::Connection,
) -> rusqlite::Result<()> {
    let _k = PublicKind::Alpha;
    let _h = HiddenKind::Gamma;
    "lit".encode(out);
    n.encode(out);
    let _in_range = (1..=16).contains(&n);
    let _ord = (a, n).cmp(&(b, n));
    let started = Instant::now();
    let _secs = started.elapsed().as_secs_f64();
    let tx = conn.unchecked_transaction()?;
    tx.execute("DELETE FROM t", [])?;
    tx.commit()?;
    with_store(|s| s.ping());
    visit_tree(root, |node, _| { let _ = node.kind(); });
    Ok(())
}
"#,
    ),
    ]);
    workspace.build();
    let conn = workspace.open();

    assert_lib_coverage_statuses(
        &conn,
        &[
            ("crate::enums::PublicKind", "resolved"),
            ("crate::enums::HiddenKind", "unresolved"),
            ("\"lit\".encode", "resolved"),
            ("n.encode", "resolved"),
            ("(1..=16).contains", "external"),
            ("(a, n).cmp", "external"),
            ("started.elapsed", "external"),
            ("started.elapsed().as_secs_f64", "external"),
            ("tx.execute", "external"),
            ("tx.commit", "external"),
            ("s.ping", "resolved"),
            ("node.kind", "external"),
        ],
    );
}

#[test]
fn rust_precision_destructuring_macro_reexport_and_homonym_matrix() {
    let workspace = Workspace::with_files(&[
    (
        "Cargo.toml",
        "[package]\nname = \"precision_probe\"\nversion = \"0.1.0\"\nedition = \"2021\"\n[dependencies]\nclap = { version = \"4\", features = [\"derive\"] }\n",
    ),
    (
        "src/models.rs",
        r#"
pub struct Store;
impl Store {
    pub fn ping(&self) -> bool { true }
}

pub struct Pair {
    pub left: Store,
    pub right: Store,
}

#[derive(Clone, Copy)]
pub enum ReceiverHint {
    Direct,
    Deref,
}

pub trait EnumCodec {
    fn tag_str(&self) -> &'static str;
}

#[macro_export]
macro_rules! enum_codec {
    ($ty:ty, $($var:ident => $lit:literal),+ $(,)?) => {
        impl $crate::models::EnumCodec for $ty {
            fn tag_str(&self) -> &'static str { "ok" }
        }
    };
}
"#,
    ),
    (
        "src/facade.rs",
        r#"
pub(crate) mod inner {
    pub struct AliasTarget;
    impl AliasTarget {
        pub fn ready(&self) -> bool { true }
    }
}

pub(crate) use self::inner::AliasTarget as PublicAliasTarget;
"#,
    ),
    (
        "src/lib.rs",
        r#"
mod models;
mod facade;

use clap::Parser;
use crate::enum_codec;
use crate::models::{EnumCodec, Pair, ReceiverHint, Store};
use crate::facade::PublicAliasTarget;

macro_rules! target_decoder {
    ($name:ident) => {
        pub fn $name() -> bool { true }
    };
}

#[derive(clap::Parser)]
struct Cli {
    flag: bool,
}

impl Cli {
    fn boot() -> bool {
        let parsed = Self::parse();
        let _ = Self::try_parse();
        parsed.flag
    }
}

enum_codec!(crate::models::ReceiverHint, Direct => "direct", Deref => "deref");
target_decoder!(decode_target);

fn exercise(
    pair: Pair,
    tup: (Store, Store),
    opt_store: Option<Store>,
    match_opt: Option<Store>,
    res_store: Result<Store, ()>,
    items: Vec<Store>,
    hint: ReceiverHint,
    alias: PublicAliasTarget,
) -> bool {
    let Pair { left, right } = pair;
    let (first, second) = tup;
    let mut ok = left.ping() && right.ping() && first.ping() && second.ping();
    if let Some(inner) = opt_store {
        ok &= inner.ping();
    }
    let Ok(unwrapped) = res_store else {
        return false;
    };
    ok &= unwrapped.ping();
    match match_opt {
        Some(matched) => ok &= matched.ping(),
        None => {}
    }
    for elem in items {
        ok &= elem.ping();
    }
    ok &= hint.tag_str().is_empty();
    ok &= alias.ready();
    ok &= decode_target();
    let _ = Cli::boot();
    let _ = fake_unregistered::time::Instant::now();
    let _ = fake_unregistered::models::Store::ping(&unwrapped);
    ok
}
"#,
    ),
    ]);
    workspace.build();
    let conn = workspace.open();

    assert_lib_coverage_statuses(
        &conn,
        &[
            ("Self::parse", "resolved"),
            ("Self::try_parse", "resolved"),
            ("left.ping", "resolved"),
            ("right.ping", "resolved"),
            ("first.ping", "resolved"),
            ("second.ping", "resolved"),
            ("inner.ping", "resolved"),
            ("unwrapped.ping", "resolved"),
            ("matched.ping", "resolved"),
            ("elem.ping", "resolved"),
            ("hint.tag_str", "resolved"),
            ("alias.ready", "resolved"),
            ("decode_target", "resolved"),
            ("Cli::boot", "resolved"),
            ("fake_unregistered::time::Instant::now", "unresolved"),
            ("fake_unregistered::models::Store::ping", "unresolved"),
        ],
    );
}

#[test]
fn universal_value_flow_branch_joins_external_aliases_and_call_returns_matrix() {
    let workspace = Workspace::new();
    workspace.write(
        ".acdd/frameworks/probe.toml",
        r#"
enabled = true

[[syntax_rules]]
id = "probe-py-client"
language = "python"
operation = { kind = "receiver_type", receiver = { name = "Probe.PyClient", members = ["ping"], properties = {}, call_returns = { py_connect = "Probe.PyClient" }, callback_callees = [], generic = false } }

[[syntax_rules]]
id = "probe-ts-client"
language = "typescript"
operation = { kind = "receiver_type", receiver = { name = "Probe.TsClient", members = ["ping"], properties = {}, call_returns = { ts_connect = "Promise<Probe.TsClient>" }, callback_callees = [], generic = false } }

[[class_hierarchy_receivers]]
bases = ["tokio::probe::Factory"]
provider = "tokio"
members = ["connect"]
[class_hierarchy_receivers.returns]
connect = { kind = "receiver", base = "std::result::Result<Arc<tokio::probe::Client>, std::io::Error>" }

[[class_hierarchy_receivers]]
bases = ["tokio::probe::Client"]
provider = "tokio"
members = ["ping"]
"#,
    );
    workspace.write(
        "Cargo.toml",
        "[package]\nname = \"probe\"\nversion = \"0.1.0\"\nedition = \"2021\"\n\n[dependencies]\ntokio = \"1\"\n",
    );
    workspace.write("py_reexport.py", "from ext_pkg import ExtHelper\n");
    workspace.write(
        "py_consumer.py",
        "from py_reexport import ExtHelper\n\ndef run_py():\n    ExtHelper.run()\n    client = py_connect()\n    client.ping()\n",
    );
    if cfg!(feature = "lang-typescript") {
        workspace.write(
            "ts_reexport.ts",
            "import { ExtWidget } from 'ext-ui';\nexport { ExtWidget };\n",
        );
        workspace.write(
            "ts_consumer.ts",
            "import { ExtWidget } from './ts_reexport';\nexport async function runTs() {\n    ExtWidget.render();\n    const tsClient = await ts_connect();\n    tsClient.ping();\n}\n",
        );
    }
    workspace.write(
        "src/reexport.rs",
        "pub use ext_crate::ExtService;\npub use tokio::probe::Factory;\n",
    );
    workspace.write(
        "src/lib.rs",
        r#"
mod reexport;
use reexport::{ExtService, Factory};

pub struct DefaultItem;
impl DefaultItem {
    pub fn default_work(&self) {}
    pub fn shared_work(&self) {}
}

pub struct ValItem;
impl ValItem {
    pub fn shared_work(&self) {}
}

pub struct PayloadItem;
impl PayloadItem {
    pub fn payload_work(&self) {}
}

pub fn tuple_option_join_and_monotonic_loop(
    input: Option<PayloadItem>,
    flag: bool,
    raw: &str,
) {
    let (same_item, opt_item) = match input {
        None => (DefaultItem {}, None),
        Some(_) => (DefaultItem {}, Some(PayloadItem {})),
    };
    same_item.default_work();
    if let Some(p) = opt_item {
        p.payload_work();
    }

    let (mixed_item, opt_item2) = match flag {
        false => (DefaultItem {}, None),
        true => (ValItem {}, Some(PayloadItem {})),
    };
    mixed_item.shared_work();
    opt_item2.unwrap().payload_work();

    let mut scope = raw;
    while let Some((parent, _)) = scope.rsplit_once('.') {
        scope = parent;
    }
    let _ = scope.len();
    if flag {
        scope = unknown_str();
    }
    let _ = scope.rsplit_once('.');

    let client = Factory::connect().unwrap();
    client.ping();
    ExtService::boot();
}
"#,
    );
    workspace.build();
    let conn = workspace.open();

    let status_for = |path: &str, expr: &str| -> (String, String) {
        conn.query_row(
            "SELECT r.status, e.evidence FROM resolution_coverage r
             JOIN path_dictionary p ON p.path_id = r.path_id
             JOIN coverage_expressions x ON x.expression_id = r.expression_id
             JOIN coverage_evidence e ON e.evidence_id = r.evidence_id
             WHERE p.path = ?1 AND x.expression = ?2
             LIMIT 1",
            [path, expr],
            |row| Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?)),
        )
        .unwrap_or_else(|err| panic!("missing coverage for {path} `{expr}`: {err}"))
    };

    for (path, expr, expected) in [
        ("py_consumer.py", "ExtHelper.run", "external"),
        ("py_consumer.py", "client.ping", "external"),
        ("src/lib.rs", "same_item.default_work", "resolved"),
        ("src/lib.rs", "p.payload_work", "resolved"),
        ("src/lib.rs", "mixed_item.shared_work", "ambiguous"),
        ("src/lib.rs", "opt_item2.unwrap().payload_work", "resolved"),
        ("src/lib.rs", "scope.len", "external"),
        ("src/lib.rs", "scope.rsplit_once", "external"),
        ("src/lib.rs", "client.ping", "external"),
        ("src/lib.rs", "ExtService::boot", "external"),
    ] {
        let (status, evidence) = status_for(path, expr);
        assert_eq!(status, expected, "{path} `{expr}` ({evidence})");
    }
    if cfg!(feature = "lang-typescript") {
        for (path, expr, expected) in [
            ("ts_consumer.ts", "ExtWidget.render", "external"),
            ("ts_consumer.ts", "tsClient.ping", "external"),
        ] {
            let (status, evidence) = status_for(path, expr);
            assert_eq!(status, expected, "{path} `{expr}` ({evidence})");
        }
    }

    let mixed_possible: i64 = conn
        .query_row(
            "SELECT COUNT(*) FROM edge_occurrences e
             JOIN nodes d ON d.node_hash = e.dst_hash
             JOIN coverage_evidence v ON v.evidence_id = e.evidence_id
             WHERE e.kind = 'possible_calls' AND d.name = 'shared_work' AND v.evidence = 'mixed_item.shared_work'",
            [],
            |row| row.get(0),
        )
        .unwrap();
    assert_eq!(
        mixed_possible, 2,
        "expected 2 possible_calls for mixed_item.shared_work"
    );

    // Also verify element-wise TypeTarget::Tuple branch join directly in ValueFlowIndex.
    let tuple_owner = acdd_index::models::Node {
        native_semantic: None,
        id: "fn:tuple_join.py:1:run".into(),
        kind: acdd_index::models::tags::NodeKind::Function,
        name: "run".into(),
        qualname: "tuple_join.run".into(),
        path: "tuple_join.py".into(),
        line: 1,
        end_line: 4,
        is_test: true,
        language: acdd_index::models::tags::LanguageId::Python,
        generated: false,
        details: serde_json::json!({
            "value_flow": acdd_index::semantic::types::model::ValueFlowFacts {
                bindings: vec![acdd_index::semantic::types::model::BindingFact {
                    name: "pair".into(),
                    position: acdd_index::semantic::types::primitives::SourcePosition { line: 2, column: 4 },
                    value: acdd_index::semantic::types::model::ValueExpr::BranchJoin {
                        alternatives: vec![
                            acdd_index::semantic::types::model::ValueExpr::Alias { name: "a".into() },
                            acdd_index::semantic::types::model::ValueExpr::Alias { name: "b".into() },
                        ],
                    },
                    conditional: false,
                }],
                ..Default::default()
            }
        }),
    };
    struct TupleResolver<'a>(&'a acdd_index::models::Node);
    impl<'a> acdd_index::linker::value_flow::SemanticResolver<'a> for TupleResolver<'a> {
        fn resolve_symbol(
            &self,
            _scope: &'a acdd_index::models::Node,
            name: &str,
            _at: acdd_index::semantic::types::primitives::SourcePosition,
            _role: acdd_index::linker::value_flow::SymbolRole,
        ) -> acdd_index::linker::value_flow::Symbol<'a> {
            use acdd_index::linker::value_flow::{Symbol, TypeTarget};
            match name {
                "a" => Symbol::Type(TypeTarget::Tuple(vec![
                    TypeTarget::Local(self.0),
                    TypeTarget::Builtin("str".into()),
                ])),
                "b" => Symbol::Type(TypeTarget::Tuple(vec![
                    TypeTarget::Local(self.0),
                    TypeTarget::Builtin("str".into()),
                ])),
                _ => Symbol::Unknown,
            }
        }
    }
    let facts_map = std::collections::BTreeMap::from([(
        "tuple_join.py".to_owned(),
        acdd_index::models::Facts {
            nodes: vec![tuple_owner],
            ..Default::default()
        },
    )]);
    let owner_ref = &facts_map["tuple_join.py"].nodes[0];
    let vf_index = acdd_index::linker::value_flow::ValueFlowIndex::build(
        &facts_map,
        &TupleResolver(owner_ref),
    );
    let joined = vf_index.resolve_value(
        owner_ref,
        &acdd_index::semantic::types::model::ValueExpr::BranchJoin {
            alternatives: vec![
                acdd_index::semantic::types::model::ValueExpr::Annotated {
                    type_expr: acdd_index::semantic::types::primitives::TypeExpr::Named {
                        name: "a".into(),
                    },
                },
                acdd_index::semantic::types::model::ValueExpr::Annotated {
                    type_expr: acdd_index::semantic::types::primitives::TypeExpr::Named {
                        name: "b".into(),
                    },
                },
            ],
        },
        acdd_index::semantic::types::primitives::SourcePosition { line: 3, column: 0 },
        &TupleResolver(owner_ref),
    );
    assert!(
        matches!(
            joined,
            acdd_index::linker::value_flow::TypeTarget::Tuple(ref items)
                if items.len() == 2
                    && matches!(items[0], acdd_index::linker::value_flow::TypeTarget::Local(_))
                    && matches!(items[1], acdd_index::linker::value_flow::TypeTarget::Builtin(ref b) if b == "str")
        ),
        "expected element-wise Tuple BranchJoin, got {joined:?}"
    );
}

#[test]
fn rust_inline_mod_relative_reexports_and_split_clap_handles_resolve_exactly() {
    let ws = Workspace::with_files(&[
        (
            "Cargo.toml",
            "[package]\nname='linker-ls004'\nversion='0.1.0'\nedition='2021'\n[dependencies]\nclap='4'\n",
        ),
        (
            "src/lib.rs",
            "mod args;\npub struct RootSvc;\nimpl RootSvc { pub fn ping(&self) -> bool { true } }\npub mod facade {\n    pub use super::RootSvc;\n}\nfn run_cmd(s: facade::RootSvc) -> bool { s.ping() }\nfn main_dispatch() {\n    let cli = args::Cli::parse();\n    match cli.command {\n        args::Commands::Run => { run_cmd(facade::RootSvc); }\n    }\n}\n",
        ),
        (
            "src/args.rs",
            "use clap::{Parser, Subcommand};\n#[derive(Parser)]\npub struct Cli { #[command(subcommand)] pub command: Commands }\n#[derive(Subcommand)]\npub enum Commands { Run }\n",
        ),
    ]);
    ws.build();
    let conn = ws.open();
    let ping_status: String = conn
        .query_row(
            "SELECT r.status FROM resolution_coverage r
             JOIN path_dictionary p ON p.path_id = r.path_id
             JOIN coverage_expressions x ON x.expression_id = r.expression_id
             WHERE p.path='src/lib.rs' AND x.expression='s.ping' LIMIT 1",
            [],
            |row| row.get(0),
        )
        .unwrap();
    assert_eq!(ping_status, "resolved");
    let facade_exports: Option<String> = conn
        .query_row(
            "SELECT json_extract(details,'$.exports') FROM nodes WHERE kind='module_declaration' AND name='facade'",
            [],
            |row| row.get(0),
        )
        .unwrap();
    assert!(
        facade_exports
            .as_deref()
            .is_some_and(|e| e.contains("super::RootSvc")),
        "expected super::RootSvc in inline mod exports: {facade_exports:?}"
    );
    let clap_entry: Option<String> = conn
        .query_row(
            "SELECT json_extract(details,'$.entrypoint') FROM nodes WHERE name='run_cmd' AND kind='function'",
            [],
            |row| row.get(0),
        )
        .unwrap();
    assert_eq!(clap_entry.as_deref(), Some("cli_command"));
}

#[cfg(all(feature = "lang-proto", feature = "lang-python"))]
#[test]
fn proto_rpc_cross_language_links_servicer_implementations_and_stub_calls() {
    let proto_src = r#"
syntax = "proto3";
package demo;

message HelloReq {}
message HelloResp {}

service Greeter {
  rpc SayHello (HelloReq) returns (HelloResp);
  rpc StreamUpdates (HelloReq) returns (HelloResp);
  rpc UnusedRpc (HelloReq) returns (HelloResp);
}
"#;
    let py_server = r#"
class GreeterServicer:
    def SayHello(self, request, context):
        return request
"#;
    let py_client = r#"
from gen import greeter_pb2_grpc

def call_updates(channel):
    stub = greeter_pb2_grpc.GreeterStub(channel)
    return stub.StreamUpdates(None)
"#;
    let mut all = std::collections::BTreeMap::new();
    all.insert(
        "proto/greeter.proto".to_owned(),
        acdd_index::ast::extract("proto/greeter.proto", "proto", proto_src).unwrap(),
    );
    all.insert(
        "server.py".to_owned(),
        acdd_index::ast::extract("server.py", "python", py_server).unwrap(),
    );
    all.insert(
        "client.py".to_owned(),
        acdd_index::ast::extract("client.py", "python", py_client).unwrap(),
    );
    let graph = crate::common::link_facts(&all);

    for (expected_kind, src_substr, dst_substr) in [
        ("implements", "SayHello", "SayHello"),
        ("calls", "call_updates", "StreamUpdates"),
    ] {
        assert!(
            graph.edges.iter().any(|edge| {
                edge.kind == expected_kind
                    && edge.src.contains(src_substr)
                    && edge.dst.starts_with("rpc:")
                    && edge.dst.contains(dst_substr)
            }),
            "expected {expected_kind} edge from {src_substr} to proto rpc {dst_substr}: {:#?}",
            graph.edges
        );
    }
    assert!(
        !graph.edges.iter().any(|edge| {
            matches!(edge.kind.as_str(), "implements" | "calls")
                && edge.dst.starts_with("rpc:")
                && edge.dst.contains("UnusedRpc")
        }),
        "UnusedRpc must not be linked: {:#?}",
        graph.edges
    );
}
