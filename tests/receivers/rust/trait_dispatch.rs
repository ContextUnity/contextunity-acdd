use super::*;

#[test]
fn visible_trait_dispatch_matrix() {
    #[derive(Clone, Copy, Debug)]
    enum Case {
        TraitMethodsRequireVisibleProvenTraits,
        TraitDefaultMethodsRequireAVisibleConcreteImpl,
        ClosedTraitObjectDispatchEmitsBoundedPossibleCalls,
    }
    for case in [
        Case::TraitMethodsRequireVisibleProvenTraits,
        Case::TraitDefaultMethodsRequireAVisibleConcreteImpl,
        Case::ClosedTraitObjectDispatchEmitsBoundedPossibleCalls,
    ] {
        match case {
            // rust_trait_methods_require_visible_proven_traits
            Case::TraitMethodsRequireVisibleProvenTraits => {
                let facts: BTreeMap<_, _> = [
        ("src/model.rs", "pub struct Service;"),
        ("src/traits.rs", "pub trait Work { fn work(&self); }"),
        ("src/operations.rs", "use crate::model::Service; use crate::traits::Work;\nimpl Work for Service { fn work(&self) {} }"),
        ("src/client.rs", "use crate::model::Service; use crate::traits::Work;\nfn run(client: &Service) { client.work(); }"),
        ("src/no_trait.rs", "use crate::model::Service;\nfn run(client: &Service) { client.work(); }"),
        ("src/hidden_trait.rs", "use crate::model::Service;\nmod hidden { pub trait Hidden { fn hidden(&self); } }\nimpl hidden::Hidden for Service { fn hidden(&self) {} }\nfn run(client: &Service) { client.hidden(); }"),
    ].into_iter().map(|(path, source)| (path.to_owned(), ast::extract(path, "rust", source).unwrap())).collect();
                let graph = linker::link(&facts);
                assert!(
                    graph
                        .coverage
                        .iter()
                        .any(|coverage| coverage.path == "src/client.rs"
                            && coverage.expression == "client.work"
                            && coverage.status == "resolved"),
                    "{facts:#?}\n{graph:#?}"
                );
                assert!(graph
                    .coverage
                    .iter()
                    .any(|coverage| coverage.path == "src/no_trait.rs"
                        && coverage.expression == "client.work"
                        && coverage.status == "unresolved"));
                assert!(graph
                    .coverage
                    .iter()
                    .any(|coverage| coverage.path == "src/hidden_trait.rs"
                        && coverage.expression == "client.hidden"
                        && coverage.status == "unresolved"));
            }
            // rust_trait_default_methods_require_a_visible_concrete_impl
            Case::TraitDefaultMethodsRequireAVisibleConcreteImpl => {
                let facts: BTreeMap<_, _> = [
        ("src/model.rs", "pub struct Service;"),
        (
            "src/traits.rs",
            "pub trait Work { fn work(&self) {} fn overridden(&self) {} fn required(&self); }",
        ),
        (
            "src/operations.rs",
            "use crate::model::Service; use crate::traits::Work;\nimpl Work for Service { fn overridden(&self) {} fn required(&self) {} }",
        ),
        (
            "src/client.rs",
            "use crate::model::Service; use crate::traits::Work;\nfn run(client: &Service) { client.work(); client.overridden(); client.required(); }",
        ),
        (
            "src/no_trait.rs",
            "use crate::model::Service;\nfn run(client: &Service) { client.work(); }",
        ),
        (
            "src/no_impl.rs",
            "use crate::traits::Work;\nstruct Other;\nfn run(other: &Other) { other.work(); }",
        ),
    ]
    .into_iter()
    .map(|(path, source)| (path.to_owned(), ast::extract(path, "rust", source).unwrap()))
    .collect();
                let graph = linker::link(&facts);
                let default_method = facts["src/traits.rs"]
                    .nodes
                    .iter()
                    .find(|node| {
                        node.name == "work"
                            && node.kind == acdd_index::models::tags::NodeKind::Method
                    })
                    .unwrap();
                let implementations = &facts["src/operations.rs"].nodes;
                for (expression, target) in [
                    ("client.work", default_method),
                    (
                        "client.overridden",
                        implementations
                            .iter()
                            .find(|node| {
                                node.name == "overridden"
                                    && node.kind == acdd_index::models::tags::NodeKind::Method
                            })
                            .unwrap(),
                    ),
                    (
                        "client.required",
                        implementations
                            .iter()
                            .find(|node| {
                                node.name == "required"
                                    && node.kind == acdd_index::models::tags::NodeKind::Method
                            })
                            .unwrap(),
                    ),
                ] {
                    assert!(
                        graph.edges.iter().any(|edge| edge.path == "src/client.rs"
                            && edge.kind == "calls"
                            && edge.evidence == expression
                            && edge.dst == target.id),
                        "{graph:#?}"
                    );
                }
                assert!(graph
                    .coverage
                    .iter()
                    .any(|coverage| coverage.path == "src/no_trait.rs"
                        && coverage.expression == "client.work"
                        && coverage.status == "unresolved"));
                assert!(graph
                    .coverage
                    .iter()
                    .any(|coverage| coverage.path == "src/no_impl.rs"
                        && coverage.expression == "other.work"
                        && coverage.status == "unresolved"));
            }
            // ADR 0010: a closed `dyn Trait` set (overrides, inherited defaults, primitive impls)
            // yields id-ordered `possible_calls` beside the declaration `calls` edge. A blanket
            // generic, opaque-receiver, or macro-generated impl, or more than
            // MAX_CANDIDATE_BRANCH_JOINS impls (even sharing one default body), leaves the set
            // open: unresolved, declaration edge only.
            Case::ClosedTraitObjectDispatchEmitsBoundedPossibleCalls => {
                let path = "src/codec.rs";
                let shared = |name: &str, count: usize| -> String {
                    (0..count)
                        .map(|index| match index {
                            0 => format!("struct {name}0; impl {name} for {name}0 {{ fn run(&self) {{}} }}\n"),
                            _ => format!("struct {name}{index}; impl {name} for {name}{index} {{}}\n"),
                        })
                        .collect()
                };
                let source = format!(
                    "trait Encode {{ fn encode(&self); fn twice(&self) {{ self.encode() }} }}\nstruct Unit;\nimpl Encode for Unit {{ fn encode(&self) {{}} }}\nimpl Encode for u64 {{ fn encode(&self) {{}} }}\nfn dispatch(item: &dyn Encode, unit: Unit) {{ item.encode(); item.twice(); unit.encode(); }}\ntrait Open {{ fn go(&self); }}\ntrait Marker {{}}\nimpl<T: Marker> Open for T {{ fn go(&self) {{}} }}\nimpl Open for Unit {{ fn go(&self) {{}} }}\nfn open(item: &dyn Open) {{ item.go(); }}\ntrait Opaque {{ fn hide(&self); }}\nimpl Opaque for &Unit {{ fn hide(&self) {{}} }}\nimpl Opaque for u64 {{ fn hide(&self) {{}} }}\nfn opaque(item: &dyn Opaque) {{ item.hide(); }}\ntrait Eight {{ fn run(&self) {{}} }}\n{}fn eight(item: &dyn Eight) {{ item.run(); }}\ntrait Nine {{ fn run(&self) {{}} }}\n{}fn nine(item: &dyn Nine) {{ item.run(); }}\ntrait Make {{ fn make(&self); }}\nmacro_rules! make_impl {{ ($ty:ty) => {{ impl Make for $ty {{ fn make(&self) {{}} }} }}; }}\nstruct Made;\nimpl Make for Unit {{ fn make(&self) {{}} }}\nmake_impl!(Made);\nfn made(item: &dyn Make) {{ item.make(); }}\n",
                    shared("Eight", 8),
                    shared("Nine", 9)
                );
                let facts = ast::extract(path, "rust", &source).unwrap();
                assert!(facts.errors.is_empty(), "{facts:#?}");
                let id = |line: usize, name: &str| {
                    facts
                        .nodes
                        .iter()
                        .find(|node| node.line == line && node.name == name)
                        .unwrap()
                        .id
                        .clone()
                };
                let graph = linker::link(&BTreeMap::from([(path.to_owned(), facts.clone())]));
                let targets = |kind: &str, line: usize, evidence: &str| -> Vec<String> {
                    let edges = graph.edges.iter();
                    edges
                        .filter(|edge| {
                            edge.kind == kind && edge.line == line && edge.evidence == evidence
                        })
                        .map(|edge| edge.dst.clone())
                        .collect()
                };
                for (line, evidence, dispatch, possible, calls) in [
                    (
                        5,
                        "item.encode",
                        Some("resolved"),
                        vec![id(3, "encode"), id(4, "encode")],
                        vec![id(1, "encode")],
                    ),
                    (
                        5,
                        "item.twice",
                        Some("resolved"),
                        vec![],
                        vec![id(1, "twice")],
                    ),
                    (5, "unit.encode", None, vec![], vec![id(3, "encode")]),
                    (10, "item.go", Some("unresolved"), vec![], vec![id(6, "go")]),
                    (
                        14,
                        "item.hide",
                        Some("unresolved"),
                        vec![],
                        vec![id(11, "hide")],
                    ),
                    (
                        24,
                        "item.run",
                        Some("resolved"),
                        vec![id(16, "run")],
                        vec![id(15, "run")],
                    ),
                    (
                        35,
                        "item.run",
                        Some("unresolved"),
                        vec![],
                        vec![id(25, "run")],
                    ),
                    (
                        41,
                        "item.make",
                        Some("unresolved"),
                        vec![],
                        vec![id(36, "make")],
                    ),
                ] {
                    assert_eq!(
                        targets("possible_calls", line, evidence),
                        possible,
                        "{evidence}@{line}: {graph:#?}"
                    );
                    assert_eq!(
                        targets("calls", line, evidence),
                        calls,
                        "{evidence}@{line}: {graph:#?}"
                    );
                    let statuses: Vec<_> = graph
                        .coverage
                        .iter()
                        .filter(|row| row.line == line && row.expression == "trait_object_dispatch")
                        .map(|row| row.status.as_str())
                        .collect();
                    if let Some(status) = dispatch {
                        assert!(
                            !statuses.is_empty() && statuses.iter().all(|s| *s == status),
                            "{evidence}@{line}: {graph:#?}"
                        );
                    }
                }
            }
        }
    }
}

#[test]
fn rust_computed_and_qualified_callees_keep_opaque_dispatch() {
    let source = "struct Service; trait Work { fn work(&self); }\nimpl Work for Service { fn work(&self) {} }\nfn choose() -> Service { Service {} }\nfn run(client: &Service) { choose().work(); <Service as Work>::work(client); }\nmacro_rules! invoke { () => {} }\nfn macro_call() { invoke!(); }";
    let facts = ast::extract("src/dispatch.rs", "rust", source).unwrap();
    assert!(facts.errors.is_empty(), "{facts:#?}");
    for expression in ["choose().work", "<Service as Work>::work"] {
        assert!(
            facts
                .references
                .iter()
                .any(|reference| reference.kind == "calls"
                    && reference.expression == expression
                    && reference.dynamic),
            "{facts:#?}"
        );
    }
    assert!(
        facts
            .references
            .iter()
            .any(|reference| reference.kind == "calls"
                && reference.expression == "invoke"
                && !reference.dynamic),
        "{facts:#?}"
    );
    let graph = linker::link(&BTreeMap::from([("src/dispatch.rs".to_owned(), facts)]));
    for expression in ["choose().work", "<Service as Work>::work"] {
        assert!(
            graph
                .coverage
                .iter()
                .any(|coverage| coverage.expression == expression
                    && coverage.status == "unresolved"
                    && coverage.evidence.is_empty()),
            "{graph:#?}"
        );
    }
    assert!(
        graph
            .coverage
            .iter()
            .any(|coverage| coverage.expression == "choose" && coverage.status == "resolved"),
        "{graph:#?}"
    );
}

#[test]
fn wildcard_generic_default_and_macro_trait_delegation_resolve() {
    let facts: BTreeMap<_, _> = [
        (
            "src/traits.rs",
            "pub trait Work { fn work(&self); }\npub trait Borrowed<'a> { fn borrow_work(&self); }\n#[macro_export]\nmacro_rules! delegate_work {\n    ($ty:ty) => {\n        impl $crate::traits::Work for $ty { fn work(&self) {} }\n    };\n}\n",
        ),
        (
            "src/private_macros.rs",
            "pub trait PrivTrait { fn priv_work(&self); }\nmacro_rules! secret_delegate { ($ty:ty) => { impl $crate::private_macros::PrivTrait for $ty { fn priv_work(&self) {} } }; }\n",
        ),
        (
            "src/dup_a.rs",
            "pub trait DupA { fn dup_work(&self); }\n#[macro_export]\nmacro_rules! dup_macro { ($ty:ty) => { impl $crate::dup_a::DupA for $ty { fn dup_work(&self) {} } }; }\n",
        ),
        (
            "src/dup_b.rs",
            "pub trait DupB { fn dup_work(&self); }\n#[macro_export]\nmacro_rules! dup_macro { ($ty:ty) => { impl $crate::dup_b::DupB for $ty { fn dup_work(&self) {} } }; }\n",
        ),
        (
            "src/model.rs",
            "use super::traits::*;\nuse super::private_macros::PrivTrait;\nuse super::dup_a::*;\nuse super::dup_b::*;\npub struct Service;\nimpl Default for Service { fn default() -> Self { Self } }\nimpl Work for Service { fn work(&self) {} }\nimpl<'a> Borrowed<'a> for Service { fn borrow_work(&self) {} }\npub struct Delegated;\nimpl Delegated { pub fn new() -> Self { Self } }\ncrate::traits::delegate_work!(Delegated);\nsecret_delegate!(Delegated);\ndup_macro!(Delegated);\nfn run_wild(svc: &Service) { svc.work(); svc.borrow_work(); let def = Service::default(); def.work(); }\n#[cfg(test)]\nmod tests {\n    use crate::traits::Work;\n    use crate::private_macros::PrivTrait;\n    use crate::dup_a::DupA;\n    use crate::model::Delegated;\n    fn check() { Delegated::new().work(); Delegated::new().priv_work(); Delegated::new().dup_work(); }\n}\n",
        ),
    ]
    .into_iter()
    .map(|(path, source)| (path.to_owned(), ast::extract(path, "rust", source).unwrap()))
    .collect();
    let graph = linker::link(&facts);
    for (expr, expected) in [
        ("svc.work", "resolved"),
        ("svc.borrow_work", "resolved"),
        ("Service::default", "resolved"),
        ("def.work", "resolved"),
        ("Delegated::new().work", "resolved"),
        ("Delegated::new().priv_work", "unresolved"),
        ("Delegated::new().dup_work", "unresolved"),
    ] {
        assert!(
            graph
                .coverage
                .iter()
                .any(|c| c.path == "src/model.rs" && c.expression == expr && c.status == expected),
            "expected {expected} for {expr}: {graph:#?}"
        );
    }
}
