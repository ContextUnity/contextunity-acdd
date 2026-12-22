use super::*;

#[test]
fn module_provider_matrix() {
    #[derive(Clone, Copy, Debug)]
    enum Case {
        CrossFileInherentImplResolvesOnlyRealReceiverMembers,
        NestedModuleGlobUsesVisibleSameCrateImportProviders,
        ParentGlobPreservesRenamedLocalAndStandardImportProviders,
        PathModulesAndTestCrateRootsResolveWithinTheirOwningBinary,
        CfgTestModuleImportsBindInsideTheTestModule,
    }
    for case in [
        Case::CrossFileInherentImplResolvesOnlyRealReceiverMembers,
        Case::NestedModuleGlobUsesVisibleSameCrateImportProviders,
        Case::ParentGlobPreservesRenamedLocalAndStandardImportProviders,
        Case::PathModulesAndTestCrateRootsResolveWithinTheirOwningBinary,
        Case::CfgTestModuleImportsBindInsideTheTestModule,
    ] {
        match case {
            // rust_cross_file_inherent_impl_resolves_only_real_receiver_members
            Case::CrossFileInherentImplResolvesOnlyRealReceiverMembers => {
                let facts: BTreeMap<_, _> = [
        ("src/model.rs", "pub struct Service; pub type ServiceAlias = Service;"),
        ("src/operations.rs", "use crate::model::Service;\nimpl Service { pub fn work(&self) {} pub fn new() -> Self { Self {} } }"),
        ("src/client.rs", "use crate::model::{Service, ServiceAlias};\nfn run(client: &Service) { client.work(); client.missing(); let create = Service::new; let made = create(); made.work(); }\nfn alias(aliased: &ServiceAlias) { aliased.work(); }"),
        ("src/api/sibling.rs", "pub fn func() {} pub struct MyStruct; impl MyStruct { pub fn new() {} }"),
        ("src/api/child.rs", "pub fn func() {} fn relative_calls() { super::sibling::func(); super::sibling::MyStruct::new(); }"),
        ("src/api/ancestor.rs", "pub fn func() {}"),
        ("src/api/nested/mod.rs", "pub mod child;"),
        ("src/api/nested/child.rs", "fn ancestor_call() { super::super::ancestor::func(); }"),
        ("src/api/mod.rs", "pub mod child; pub mod nested; fn child_call() { self::child::func(); }"),
        ("src/root_client.rs", "fn root_call() { crate::api::sibling::func(); }"),
    ].into_iter().map(|(path, source)| (path.to_owned(), ast::extract(path, "rust", source).unwrap())).collect();
                let graph = linker::link(&facts);
                let target = facts["src/operations.rs"]
                    .nodes
                    .iter()
                    .find(|node| node.name == "work")
                    .unwrap();
                assert!(
                    graph.edges.iter().any(|edge| edge.kind == "calls"
                        && edge.evidence == "client.work"
                        && edge.dst == target.id),
                    "{facts:#?}\n{graph:#?}"
                );
                assert!(graph
                    .coverage
                    .iter()
                    .any(|coverage| coverage.expression == "client.missing"
                        && coverage.status == "unresolved"));
                assert!(
                    graph.edges.iter().any(|edge| edge.kind == "calls"
                        && edge.evidence == "made.work"
                        && edge.dst == target.id),
                    "{graph:#?}"
                );
                assert!(
                    graph.edges.iter().any(|edge| edge.kind == "calls"
                        && edge.evidence == "aliased.work"
                        && edge.dst == target.id),
                    "{graph:#?}"
                );

                #[rustfmt::skip]
                let rows = [
                    ("src/api/child.rs", "super::sibling::func", "src/api/sibling.rs", "func", "function"),
                    ("src/api/nested/child.rs", "super::super::ancestor::func", "src/api/ancestor.rs", "func", "function"),
                    ("src/root_client.rs", "crate::api::sibling::func", "src/api/sibling.rs", "func", "function"),
                    ("src/api/mod.rs", "self::child::func", "src/api/child.rs", "func", "function"),
                    ("src/api/child.rs", "super::sibling::MyStruct::new", "src/api/sibling.rs", "new", "method"),
                ];
                for (source_path, expression, target_path, target_name, target_kind) in rows {
                    let target = facts[target_path]
                        .nodes
                        .iter()
                        .find(|node| node.name == target_name && node.kind.as_str() == target_kind)
                        .unwrap();
                    assert!(
                        graph
                            .coverage
                            .iter()
                            .any(|coverage| coverage.path == source_path
                                && coverage.expression == expression
                                && coverage.status == "resolved"),
                        "{expression}: {graph:#?}"
                    );
                    assert!(
                        graph.edges.iter().any(|edge| edge.path == source_path
                            && edge.kind == "calls"
                            && edge.evidence == expression
                            && edge.dst == target.id),
                        "{expression}: {graph:#?}"
                    );
                    assert!(
                        graph
                            .edges
                            .iter()
                            .filter(|edge| edge.kind == "calls" && edge.dst == target.id)
                            .count()
                            >= 1,
                        "target {} has no call sites: {graph:#?}",
                        target.id
                    );
                }
            }
            // rust_nested_module_glob_uses_visible_same_crate_import_providers
            Case::NestedModuleGlobUsesVisibleSameCrateImportProviders => {
                let sources = [
                    ("crates/alpha/src/services.rs", "pub fn serve() {}"),
                    (
                        "crates/alpha/src/api/mod.rs",
                        "pub fn direct() {}\nuse crate::services::serve;",
                    ),
                    (
                        "crates/alpha/src/api/child.rs",
                        "use super::*;\nfn run() { direct(); serve(); missing(); }",
                    ),
                    ("crates/beta/src/services.rs", "pub fn serve() {}"),
                    (
                        "crates/beta/src/api/mod.rs",
                        "pub fn direct() {}\nuse crate::services::serve;",
                    ),
                    (
                        "crates/beta/src/api/child.rs",
                        "use super::*;\nfn run() { direct(); serve(); }",
                    ),
                ];
                let facts: BTreeMap<_, _> = sources
                    .into_iter()
                    .map(|(path, source)| {
                        (path.to_owned(), ast::extract(path, "rust", source).unwrap())
                    })
                    .collect();
                let graph = linker::link(&facts);
                for crate_name in ["alpha", "beta"] {
                    let child_path = format!("crates/{crate_name}/src/api/child.rs");
                    for (expression, provider_path) in [
                        ("direct", format!("crates/{crate_name}/src/api/mod.rs")),
                        ("serve", format!("crates/{crate_name}/src/services.rs")),
                    ] {
                        let provider = facts[&provider_path]
                            .nodes
                            .iter()
                            .find(|node| {
                                node.name == expression
                                    && node.kind == acdd_index::models::tags::NodeKind::Function
                            })
                            .unwrap();
                        assert!(
                            graph.edges.iter().any(|edge| edge.path == child_path
                                && edge.kind == "calls"
                                && edge.evidence == expression
                                && edge.dst == provider.id),
                            "{graph:#?}"
                        );
                    }
                }
                assert!(graph
                    .coverage
                    .iter()
                    .any(|coverage| coverage.path == "crates/alpha/src/api/child.rs"
                        && coverage.expression == "missing"
                        && coverage.status == "unresolved"));
            }
            // rust_parent_glob_preserves_renamed_local_and_standard_import_providers
            Case::ParentGlobPreservesRenamedLocalAndStandardImportProviders => {
                let facts: BTreeMap<_, _> = [
        ("src/shared.rs", "pub struct Token; impl Token { pub fn check(&self) {} } pub fn text() {}"),
        (
            "src/api/mod.rs",
            "pub struct ParentType; impl ParentType { pub fn verify(&self) {} } use crate::shared::{text as render, Token as Alias}; use std::path::Path as FilePath;",
        ),
        (
            "src/api/child.rs",
            "use super::*; fn run(_value: Alias, parent: &ParentType) { render(); parent.verify(); FilePath::new(\"x\"); missing(); }",
        ),
    ]
    .into_iter()
    .map(|(path, source)| (path.to_owned(), ast::extract(path, "rust", source).unwrap()))
    .collect();
                let graph = linker::link(&facts);
                let function = facts["src/shared.rs"]
                    .nodes
                    .iter()
                    .find(|node| node.name == "text")
                    .unwrap();
                let token = facts["src/shared.rs"]
                    .nodes
                    .iter()
                    .find(|node| node.name == "Token")
                    .unwrap();
                let verify = facts["src/api/mod.rs"]
                    .nodes
                    .iter()
                    .find(|node| {
                        node.name == "verify"
                            && node.kind == acdd_index::models::tags::NodeKind::Method
                    })
                    .unwrap();
                for (expression, target) in [
                    ("render", function),
                    ("Alias", token),
                    ("parent.verify", verify),
                ] {
                    assert!(
                        graph
                            .edges
                            .iter()
                            .any(|edge| edge.path == "src/api/child.rs"
                                && edge.evidence == expression
                                && edge.dst == target.id),
                        "{expression}: {graph:#?}"
                    );
                }
                assert!(
                    graph
                        .coverage
                        .iter()
                        .any(|row| row.path == "src/api/child.rs"
                            && row.expression == "FilePath::new"
                            && row.status == "external"
                            && row.evidence.contains("std.path.Path")),
                    "{graph:#?}"
                );
                assert!(
                    graph
                        .coverage
                        .iter()
                        .any(|row| row.path == "src/api/child.rs"
                            && row.expression == "missing"
                            && row.status == "unresolved"),
                    "{graph:#?}"
                );
            }
            // INV-RUST-INTEGRATION-CRATE-ROOT: `crate::` in an integration-test binary names that
            // binary's root and its `#[path]` modules, never `src/lib.rs` or a sibling binary.
            Case::PathModulesAndTestCrateRootsResolveWithinTheirOwningBinary => {
                let facts: BTreeMap<_, _> = [
        ("src/lib.rs", "pub struct Shared;\npub mod both;\n"),
        ("src/both.rs", "pub use crate::Shared;\n"),
        ("tests/two.rs", "#[path = \"../dual/shared.rs\"]\nmod shared;\n#[path = \"../src/both.rs\"]\nmod both;\nuse crate::both::Shared;\n"),
        ("tests/three.rs", "#[path = \"../dual/shared.rs\"]\nmod shared;\n"),
        ("dual/shared.rs", "use crate::Shared;\nmod inner;\n"),
        ("dual/shared/inner.rs", "use crate::Shared;\n"),
        ("tests/same.rs", "mod a { use self::foo; } mod b { #[path = \"b_foo.rs\"] mod foo; } mod c { #[path = \"c_bar.rs\"] mod bar; use self::bar::Item; use self::bar::hidden::Item as Secret; } mod d { use self::qux; #[path = \"d_qux.rs\"] mod qux; }\n"),
        ("tests/c/c_bar.rs", "pub struct Item;\nmod hidden { pub struct Item; }\n"),
        ("tests/a/foo.rs", ""),
        ("tests/b/b_foo.rs", ""),
        ("tests/d/d_qux.rs", ""),
        ("outside.rs", "pub struct Decoy;\n"),
        ("tests/bin.rs", "#[path = \"common/mod.rs\"]\npub mod common;\n#[path = \"bin/harness.rs\"]\nmod fixture;\n#[allow(dead_code)]\n#[path = r\"bin/user.rs\"]\nmod user;\n#[path = \"custom/shared.rs\"]\nmod custom;\npub use common::cli;\n#[path = \"../../outside.rs\"]\nmod outside;\n#[path = \"bin/mod.rs\"]\npub mod nested;\npub fn decoy() {}\nuse crate::nested::decoy as picked;\n"),
        ("tests/bin/mod.rs", ""),
        ("tests/common/mod.rs", "pub mod cli;\npub struct Shared;\n"),
        ("tests/common/cli.rs", "pub fn run_cli() {}\nuse crate::fixture::Harness;\n"),
        ("tests/bin/harness.rs", "pub struct Harness;\n"),
        ("tests/bin/user.rs", "use crate::fixture::Harness;\nuse crate::common::Shared;\nuse crate::cli::run_cli;\nuse crate::b::Thing;\nfn go() { run_cli(); }\n"),
        ("tests/custom/shared.rs", "use crate::common::Shared;\n"),
        ("tests/b.rs", "pub struct Thing;\n"),
        ("tests/other.rs", "#[path = \"common/mod.rs\"]\nmod common;\n#[path = \"other/thing.rs\"]\nmod b;\n#[path = \"other/user.rs\"]\nmod user;\n"),
        ("tests/other/thing.rs", "pub struct Thing;\n"),
        ("tests/other/user.rs", "use crate::b::Thing;\n"),
        ("tests/suite.rs", "#[path = \"suite/mod.rs\"]\nmod suite;\npub struct Root;\n"),
        ("tests/suite/mod.rs", "pub mod support;\npub mod case;\nuse self::extra;\n"),
        ("tests/suite/extra.rs", "use crate::Root;\n"),
        ("tests/suite/support.rs", "pub fn helper() {}\n"),
        ("tests/suite/case.rs", "use crate::suite::support::helper;\nuse crate::Root;\nfn go() { helper(); }\n"),
        ("tests/nested.rs", "mod nested { pub mod common; pub mod user; }\nmod group {\n    #[path = \"../shared/helper.rs\"]\n    mod helper;\n}\n#[path = \"../shared_src/outer.rs\"]\nmod outer;\n#[cfg(any())]\nmod disabled {\n    #[doc = \"gone\"]\n    #[path = \"../shared/gone.rs\"]\n    pub mod gone;\n}\n#[cfg_attr(unix, path = \"other\")]\nmod conditional {\n    #[path = \"../shared/also.rs\"]\n    mod also;\n}\n#[cfg(feature = \"x\")]\nmod enabled {\n    #[doc = \"kept\"]\n    #[allow(unused)]\n    #[path = r\"../shared/kept.rs\"]\n    pub mod kept;\n}\n#[cfg(all())]\n#[path = \"shared/all.rs\"]\nmod all;\n#[cfg(not(any()))]\n#[path = \"shared/not_any.rs\"]\nmod not_any;\n#[cfg(any(any(), feature = \"x\"))]\n#[path = \"shared/any_x.rs\"]\nmod any_x;\n#[cfg(not(all()))]\n#[path = \"shared/not_all.rs\"]\nmod not_all;\n"),
        ("tests/nested/common.rs", "pub fn base() {}\n"),
        ("tests/nested/user.rs", "use crate::nested::common::base;\nfn go() { base(); }\n"),
        ("tests/shared/helper.rs", "pub fn help() {}\n"),
        ("shared_src/outer.rs", "use crate::nested::common::base;\nfn go() { base(); }\n"),
        ("tests/shared/gone.rs", ""),
        ("tests/shared/also.rs", ""),
        ("tests/shared/kept.rs", ""),
        ("tests/shared/all.rs", ""),
        ("tests/shared/not_any.rs", ""),
        ("tests/shared/any_x.rs", ""),
        ("tests/shared/not_all.rs", ""),
        ("tests/link.rs", "#[path = \"link/recv/typed.rs\"]\nmod typed;\n"),
        ("tests/link/recv/typed.rs", "pub fn shared() {}\n#[cfg(feature = \"lang-rust\")]\n#[path = \"../../recv/rust/mod.rs\"]\nmod rust;\n"),
        ("tests/recv/rust/mod.rs", "mod iter;\n"),
        ("tests/recv/rust/iter.rs", "use super::super::*;\n"),
        ("tests/lang.rs", "#[path = \"lang/mod.rs\"]\nmod lang;\npub(crate) use lang::support;\n#[path = \"fm/mod.rs\"]\nmod manifests;\n"),
        ("tests/lang/mod.rs", "pub(crate) mod support;\n"),
        ("tests/lang/support.rs", "pub(crate) struct Cold;\n"),
        ("tests/fm/mod.rs", "mod support;\nmod finite;\n"),
        ("tests/fm/support.rs", ""),
        ("tests/fm/finite.rs", "mod support;\n"),
        ("tests/fm/finite/support.rs", "use super::*;\npub(super) use crate::support::Cold;\n"),
    ].into_iter().map(|(path, source)| (path.to_owned(), ast::extract(path, "rust", source).unwrap())).collect();
                let graph = linker::link(&facts);
                let id = |path: &str, name: &str| {
                    facts[path]
                        .nodes
                        .iter()
                        .find(|node| node.name == name)
                        .unwrap()
                        .id
                        .clone()
                };
                // INV-RUST-INTEGRATION-CRATE-ROOT: only the owning binary root's items and
                // bindings carry `crate::`, also in files its `mod` chain includes from outside
                // `tests/` (each import edge names the exact providing file); a sibling binary, an
                // undeclared member, an ambiguous shared file, `use self::name` without `mod`, a
                // `mod` under `cfg(any())` or `cfg_attr`, and an escaping `#[path]` bind nothing.
                #[rustfmt::skip]
                let rows = [
                    ("tests/bin.rs", "bin/harness.rs", Some("tests/bin/harness.rs")),
                    ("tests/bin/user.rs", "crate::fixture::Harness", Some("tests/bin/harness.rs")),
                    ("tests/bin/user.rs", "crate::common::Shared", Some("tests/common/mod.rs")),
                    ("tests/bin/user.rs", "crate::cli::run_cli", Some("tests/common/cli.rs")),
                    ("tests/custom/shared.rs", "crate::common::Shared", Some("tests/common/mod.rs")),
                    ("tests/other/user.rs", "crate::b::Thing", Some("tests/other/thing.rs")),
                    ("tests/suite.rs", "suite/mod.rs", Some("tests/suite/mod.rs")),
                    ("tests/suite/case.rs", "crate::suite::support::helper", Some("tests/suite/support.rs")),
                    ("tests/suite/case.rs", "crate::Root", Some("tests/suite.rs")),
                    ("tests/nested.rs", "../shared/helper.rs", Some("tests/shared/helper.rs")),
                    ("tests/nested.rs", "self::common", Some("tests/nested/common.rs")),
                    ("tests/nested/user.rs", "crate::nested::common::base", Some("tests/nested/common.rs")),
                    ("shared_src/outer.rs", "crate::nested::common::base", Some("tests/nested/common.rs")),
                    ("tests/nested.rs", "../shared/kept.rs", Some("tests/shared/kept.rs")),
                    ("tests/nested.rs", "shared/all.rs", Some("tests/shared/all.rs")),
                    ("tests/nested.rs", "shared/not_any.rs", Some("tests/shared/not_any.rs")),
                    ("tests/nested.rs", "shared/any_x.rs", Some("tests/shared/any_x.rs")),
                    ("tests/same.rs", "b_foo.rs", Some("tests/b/b_foo.rs")),
                    ("tests/same.rs", "c_bar.rs", Some("tests/c/c_bar.rs")),
                    ("tests/same.rs", "self::bar::Item", Some("tests/c/c_bar.rs")),
                    ("tests/same.rs", "d_qux.rs", Some("tests/d/d_qux.rs")),
                    ("tests/same.rs", "self::qux", Some("tests/d/d_qux.rs")),
                    ("tests/recv/rust/iter.rs", "super::super::*", Some("tests/link/recv/typed.rs")),
                    ("tests/fm/finite/support.rs", "crate::support::Cold", Some("tests/lang/support.rs")),
                    ("tests/nested.rs", "../shared/gone.rs", None),
                    ("tests/nested.rs", "../shared/also.rs", None),
                    ("tests/suite/extra.rs", "crate::Root", None),
                    ("tests/bin/user.rs", "crate::b::Thing", None),
                    ("tests/common/cli.rs", "crate::fixture::Harness", None),
                    ("tests/bin.rs", "../../outside.rs", None),
                    ("tests/nested.rs", "shared/not_all.rs", None),
                    ("tests/same.rs", "self::foo", None),
                    ("tests/same.rs", "self::bar::hidden::Item", None),
                    ("tests/bin.rs", "crate::nested::decoy", None),
                    ("tests/two.rs", "crate::both::Shared", None),
                    ("dual/shared.rs", "crate::Shared", None),
                    ("dual/shared/inner.rs", "crate::Shared", None),
                    ("src/both.rs", "crate::Shared", None),
                ];
                for (path, expression, provider) in rows {
                    let targets: Vec<_> = graph
                        .edges
                        .iter()
                        .filter(|edge| {
                            edge.path == path
                                && edge.kind == "imports"
                                && edge.evidence == expression
                        })
                        .map(|edge| edge.dst.as_str())
                        .collect();
                    let provider = provider.map(|file| format!("module:{file}"));
                    assert_eq!(
                        targets,
                        Vec::from_iter(provider.as_deref()),
                        "{expression}: {graph:#?}"
                    );
                    let status = if provider.is_some() {
                        "resolved"
                    } else {
                        "unresolved"
                    };
                    assert!(
                        graph.coverage.iter().any(|row| row.path == path
                            && row.expression == expression
                            && row.status == status),
                        "{expression}: {graph:#?}"
                    );
                }
                let library = [
                    id("src/lib.rs", "Shared"),
                    id("outside.rs", "Decoy"),
                    "module:outside.rs".to_owned(),
                ];
                assert!(
                    !graph.edges.iter().any(|edge| edge.path != "outside.rs"
                        && !edge.path.starts_with("src/")
                        && library.contains(&edge.dst)),
                    "{graph:#?}"
                );
                // Each bound import selects the exact named symbol its caller then calls.
                for (path, callee_path, callee) in [
                    ("tests/bin/user.rs", "tests/common/cli.rs", "run_cli"),
                    ("tests/suite/case.rs", "tests/suite/support.rs", "helper"),
                    ("tests/nested/user.rs", "tests/nested/common.rs", "base"),
                    ("shared_src/outer.rs", "tests/nested/common.rs", "base"),
                ] {
                    let (caller, callee) = (id(path, "go"), id(callee_path, callee));
                    assert!(
                        graph.edges.iter().any(|edge| edge.kind == "calls"
                            && edge.src == caller
                            && edge.dst == callee),
                        "{path}: {graph:#?}"
                    );
                }
            }
            // A `use` inside `#[cfg(test)] mod tests` binds there; `#[cfg(test)] use` in a production
            // module stays out of the module's bindings.
            Case::CfgTestModuleImportsBindInsideTheTestModule => {
                let facts: BTreeMap<_, _> = [
        ("src/lib.rs", "mod owners;\npub mod codec;\npub use codec::Encoder;\n#[cfg(test)]\nuse std::collections::HashMap;\nfn helper() {}\n#[cfg(test)]\nmod tests {\n    use super::*;\n    use super::helper;\n    use std::path::PathBuf;\n    fn t(e: Encoder) { let _ = PathBuf::from(\"x\"); e.encode(); helper(); }\n}\n"),
        ("src/codec.rs", "pub struct Encoder;\nimpl Encoder { pub fn encode(&self) {} }\n"),
        ("src/owners.rs", "mod a {\n    fn helper() {}\n    mod t { use super::helper; fn x() { helper(); } }\n}\nmod b {\n    fn helper() {} use super::a::helper as sibling;\n    mod t { use super::helper; use crate::owners::a::helper as other; fn y() { helper(); other(); } }\n}\nmod c {\n    mod supervisor { pub fn helper() {} }\n    use self::supervisor::helper;\n    fn z() { helper(); }\n}\nmod d { mod hidden { pub fn helper() {} } mod stash; }\nmod e { use super::d::hidden::helper; use crate::owners::d::hidden::helper as other; use super::d::stash::helper as third; use crate::owners::d::stash::helper as fourth; }\n#[cfg(any())] fn pick() {}\n#[cfg(not(any()))] fn pick() {}\nfn w() { pick(); }\n"),
        ("src/owners/d/stash.rs", "pub fn helper() {}\n"),
    ].into_iter().map(|(path, source)| (path.to_owned(), ast::extract(path, "rust", source).unwrap())).collect();
                assert!(
                    !facts["src/lib.rs"]
                        .references
                        .iter()
                        .any(|reference| reference.kind == "imports"
                            && reference.alias.as_deref() == Some("HashMap")),
                    "{facts:#?}"
                );
                let graph = linker::link(&facts);
                let encode = facts["src/codec.rs"]
                    .nodes
                    .iter()
                    .find(|node| node.name == "encode")
                    .unwrap();
                for (expression, status) in [
                    ("super::*", "resolved"),
                    ("super::helper", "resolved"),
                    ("std::path::PathBuf", "external"),
                    ("PathBuf::from", "external"),
                    ("e.encode", "resolved"),
                ] {
                    assert!(
                        graph.coverage.iter().any(|row| row.path == "src/lib.rs"
                            && row.expression == expression
                            && row.status == status),
                        "{expression}: {graph:#?}"
                    );
                }
                assert!(
                    graph.edges.iter().any(|edge| edge.kind == "calls"
                        && edge.evidence == "e.encode"
                        && edge.dst == encode.id),
                    "{graph:#?}"
                );
                // The same `use super::helper` text in two inline owners binds each owner's own
                // private `helper`, `self::supervisor` is no `super`, and a sibling or unrelated
                // module cannot import another module's private item through any prefix.
                let owners = &facts["src/owners.rs"].nodes;
                let node = |line: usize, name: &str| {
                    owners
                        .iter()
                        .find(|node| node.line == line && node.name == name)
                        .unwrap()
                        .id
                        .as_str()
                };
                let calls = |caller: &str| -> Vec<&str> {
                    graph
                        .edges
                        .iter()
                        .filter(|edge| edge.kind == "calls" && edge.src == caller)
                        .map(|edge| edge.dst.as_str())
                        .collect()
                };
                assert_eq!(calls(node(3, "x")), [node(2, "helper")], "{graph:#?}");
                assert_eq!(calls(node(7, "y")), [node(6, "helper")], "{graph:#?}");
                assert_eq!(calls(node(12, "z")), [node(10, "helper")], "{graph:#?}");
                // `cfg(any())` never holds, so its sibling under `cfg(not(any()))` is the target.
                assert_eq!(calls(node(18, "w")), [node(17, "pick")], "{graph:#?}");
                for expression in [
                    "crate::owners::a::helper",
                    "super::a::helper",
                    "super::d::hidden::helper",
                    "crate::owners::d::hidden::helper",
                    "super::d::stash::helper",
                    "crate::owners::d::stash::helper",
                ] {
                    assert!(
                        graph.coverage.iter().any(|row| row.path == "src/owners.rs"
                            && row.expression == expression
                            && row.status == "unresolved"),
                        "{expression}: {graph:#?}"
                    );
                }
            }
        }
    }
}
