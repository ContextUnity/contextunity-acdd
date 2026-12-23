use acdd_index::models::{Edge, Facts};
use std::collections::BTreeMap;

#[test]
fn public_linker_preserves_edge_data_and_orders_edges_stably() {
    let unusual = Edge {
        src: "source-α".into(),
        dst: "target-β".into(),
        kind: "calls".into(),
        path: "z/文件.rs".into(),
        line: 17,
        evidence: "evidence-дані".into(),
        confidence: "exact".into(),
        in_loop: false,
    };
    use acdd_index::models::compact_graph::{CompactEdge, CompactGraph};
    for invalid in [
        Edge {
            kind: "custom-kind-雪".into(),
            ..unusual.clone()
        },
        Edge {
            confidence: "confidence-🧭".into(),
            ..unusual.clone()
        },
    ] {
        assert!(CompactEdge::try_from(&invalid).is_err());
        let mut graph = CompactGraph::default();
        assert!(graph.try_push_public_edge(&invalid).is_err());
        assert!(graph.edges.is_empty());
        let invalid_facts = BTreeMap::from([(
            "input.rs".to_owned(),
            Facts {
                edges: vec![invalid],
                ..Facts::default()
            },
        )]);
        assert!(std::panic::catch_unwind(|| crate::common::link_facts(&invalid_facts)).is_err());
    }
    let earlier = Edge {
        path: "a/файл.rs".into(),
        ..unusual.clone()
    };
    let facts = BTreeMap::from([(
        "input.rs".to_owned(),
        Facts {
            edges: vec![unusual.clone(), earlier.clone()],
            ..Facts::default()
        },
    )]);

    let linked = crate::common::link_facts(&facts);
    assert_eq!(linked.edges.len(), 2);
    assert_eq!(linked.edges[0].path, earlier.path);
    assert_eq!(linked.edges[1].path, unusual.path);
    assert_eq!(
        serde_json::to_vec(&linked.edges[0]).unwrap(),
        serde_json::to_vec(&earlier).unwrap()
    );
    assert_eq!(
        serde_json::to_vec(&linked.edges[1]).unwrap(),
        serde_json::to_vec(&unusual).unwrap()
    );

    // Deterministic SymbolId and linked edge assignment across repeated runs.
    use acdd_index::interner::LinkerInterner;
    use acdd_index::models::Node;
    let node_a = Node {
        native_semantic: None,
        id: "func:a.rs:alpha".into(),
        path: "a.rs".into(),
        language: acdd_index::models::tags::LanguageId::Rust,
        kind: acdd_index::models::tags::NodeKind::Function,
        name: "alpha".into(),
        qualname: "alpha".into(),
        line: 1,
        end_line: 3,
        is_test: false,
        generated: false,
        details: serde_json::json!({}),
    };
    let node_b = Node {
        native_semantic: None,
        id: "func:b.rs:beta".into(),
        path: "b.rs".into(),
        language: acdd_index::models::tags::LanguageId::Rust,
        kind: acdd_index::models::tags::NodeKind::Function,
        name: "beta".into(),
        qualname: "beta".into(),
        line: 1,
        end_line: 3,
        is_test: false,
        generated: false,
        details: serde_json::json!({}),
    };
    let call_edge = Edge {
        src: node_a.id.clone(),
        dst: node_b.id.clone(),
        kind: "calls".into(),
        path: "a.rs".into(),
        line: 2,
        evidence: "direct".into(),
        confidence: "exact".into(),
        in_loop: false,
    };
    let catalog_one = BTreeMap::from([
        (
            "a.rs".to_owned(),
            Facts {
                nodes: vec![node_a.clone()],
                edges: vec![call_edge.clone()],
                ..Facts::default()
            },
        ),
        (
            "b.rs".to_owned(),
            Facts {
                nodes: vec![node_b.clone()],
                ..Facts::default()
            },
        ),
    ]);
    let catalog_two = BTreeMap::from([
        (
            "b.rs".to_owned(),
            Facts {
                nodes: vec![node_b],
                ..Facts::default()
            },
        ),
        (
            "a.rs".to_owned(),
            Facts {
                nodes: vec![node_a],
                edges: vec![call_edge],
                ..Facts::default()
            },
        ),
    ]);
    let interner_one = LinkerInterner::from_catalog(&catalog_one);
    let interner_two = LinkerInterner::from_catalog(&catalog_two);
    for sym in ["func:a.rs:alpha", "func:b.rs:beta"] {
        assert_eq!(
            interner_one.lookup_symbol(sym),
            interner_two.lookup_symbol(sym),
            "SymbolId for {sym} must remain deterministic across repeated runs"
        );
    }
    let run_one = crate::common::link_facts(&catalog_one);
    let run_two = crate::common::link_facts(&catalog_two);
    assert_eq!(
        serde_json::to_vec(&run_one.edges).unwrap(),
        serde_json::to_vec(&run_two.edges).unwrap()
    );
}

#[cfg(feature = "lang-python")]
#[test]
fn python_import_roots_and_external_reexport_matrix() {
    use acdd_core::contracts::facts::UnresolvedReason;
    use acdd_index::ast::extract_typed;
    use acdd_index::languages::dependency_registry::{
        DependencyRegistry, ManifestSource, WorkspaceManifestSources,
    };
    use acdd_index::linker;

    let manifests = [
        ManifestSource {
            path: "pkg_a/pyproject.toml",
            source: "[project]\nname = \"pkg-a\"\ndependencies = [\"grpcio>=1.0\"]\n[tool.pytest.ini_options]\npythonpath = [\"tests/support\"]\n",
        },
        ManifestSource {
            path: "pkg_a/pyrightconfig.json",
            source: "{ // comment\n  \"extraPaths\": [\"extra_lib\",], }\n",
        },
    ];
    let registry = DependencyRegistry::try_collect_from_sources([WorkspaceManifestSources {
        name: "",
        manifests: &manifests,
    }])
    .unwrap();

    let sources = [
        ("pkg_a/tests/support/helpers.py", "def make_fixture():\n    return 1\n"),
        ("pkg_a/extra_lib/util.py", "def helper():\n    return 2\n"),
        (
            "pkg_a/extra_lib/shared/nested.py",
            "def nested_fn():\n    return 3\n",
        ),
        (
            "pkg_a/extra_lib/private_ns/secret.py",
            "def secret_fn():\n    return 5\n",
        ),
        (
            "pkg_a/tests/test_app.py",
            "from helpers import make_fixture\nfrom util import helper\nfrom shared import nested\n",
        ),
        (
            "pkg_b/tests/test_other.py",
            "from helpers import make_fixture\nfrom private_ns import secret\n",
        ),
        ("pkg_a/reexport.py", "from private_ns import secret\n"),
        ("pkg_a/consumer.py", "from pkg_a.reexport import secret\n"),
        ("pkg_b/reexport.py", "from private_ns import secret\n"),
        ("pkg_b/linked_reexport.py", "from shared import nested\n"),
        (
            "pkg_b/consumer.py",
            "from pkg_b.reexport import secret\nfrom shared.nested import linked_fn\nfrom pkg_b.linked_reexport import nested as linked_nested\n",
        ),
        (
            "[linked]/shared/nested.py",
            "def linked_fn():\n    return 4\n",
        ),
        (
            "pkg_a/compat.py",
            "from grpc import StatusCode\nfrom pathlib import Path\n",
        ),
        ("pkg_a/mid.py", "from pkg_a.compat import StatusCode\n"),
        (
            "pkg_a/app.py",
            "from pkg_a.compat import StatusCode\nfrom pkg_a.compat import Path\nfrom pkg_a.mid import StatusCode as MidStatus\nfrom pkg_a.compat import DoesNotExist\n",
        ),
        ("pkg_a/cycle_a.py", "from pkg_a.cycle_b import Missing\n"),
        ("pkg_a/cycle_b.py", "from pkg_a.cycle_a import Missing\n"),
    ];
    let mut facts = BTreeMap::new();
    for (path, src) in sources {
        facts.insert(path.to_owned(), extract_typed(path, "python", src).unwrap());
    }
    let graph = linker::link_compact_with_typed_registry(&facts, None, None, &registry);

    let find_cov = |path: &str, line: usize, expr: &str| {
        graph
            .coverage
            .iter()
            .find(|c| c.path.as_ref() == path && c.line == line && c.expression == expr)
            .unwrap_or_else(|| {
                panic!(
                    "missing coverage for {path}:{line}:{expr}: {:?}",
                    graph.coverage
                )
            })
    };

    // Configured pytest pythonpath and pyrightconfig extraPaths resolve to workspace modules.
    assert_eq!(
        find_cov("pkg_a/tests/test_app.py", 1, "make_fixture")
            .status
            .as_str(),
        "resolved"
    );
    assert_eq!(
        find_cov("pkg_a/tests/test_app.py", 2, "helper")
            .status
            .as_str(),
        "resolved"
    );
    assert_eq!(
        find_cov("pkg_a/tests/test_app.py", 3, "nested")
            .status
            .as_str(),
        "resolved"
    );
    let nested_mod_id = "module:pkg_a/extra_lib/shared/nested.py";
    let secret_mod_id = "module:pkg_a/extra_lib/private_ns/secret.py";
    assert!(graph.edges.iter().any(|e| {
        e.kind.as_str() == "imports"
            && e.path.as_ref() == "pkg_a/tests/test_app.py"
            && e.dst.as_ref() == nested_mod_id
    }));

    // Allowed namespace-child re-export resolves without AliasTargetMissing.
    assert_eq!(
        find_cov("pkg_a/consumer.py", 1, "secret").status.as_str(),
        "resolved"
    );
    assert!(graph.edges.iter().any(|e| {
        e.kind.as_str() == "imports"
            && e.path.as_ref() == "pkg_a/consumer.py"
            && e.dst.as_ref() == secret_mod_id
    }));

    // Inadmissible local alias must not suppress a valid linked-workspace fallback
    // for direct dotted imports, parentless namespace-child imports, or their re-exports.
    for (path, line, expr) in [
        ("pkg_b/consumer.py", 2, "linked_fn"),
        ("pkg_b/linked_reexport.py", 1, "nested"),
        ("pkg_b/consumer.py", 3, "nested"),
    ] {
        assert_eq!(
            find_cov(path, line, expr).status.as_str(),
            "resolved",
            "{path}:{line}:{expr} failed linked-workspace fallback"
        );
        assert!(
            graph.edges.iter().any(|e| {
                e.kind.as_str() == "imports"
                    && e.path.as_ref() == path
                    && e.line == line
                    && e.dst.as_ref() == "module:[linked]/shared/nested.py"
            }),
            "{path}:{line} missing import edge to module:[linked]/shared/nested.py"
        );
    }

    // Monorepo isolation: pkg_a's pythonpath/extraPaths must not leak into unrelated pkg_b
    // via direct imports, namespace child-module fallbacks, or downstream re-exports.
    for (path, line, expr) in [
        ("pkg_b/tests/test_other.py", 1, "make_fixture"),
        ("pkg_b/tests/test_other.py", 2, "secret"),
        ("pkg_b/consumer.py", 1, "secret"),
    ] {
        assert_ne!(
            find_cov(path, line, expr).status.as_str(),
            "resolved",
            "{path}:{line}:{expr} leaked across monorepo package boundary"
        );
        assert!(
            !graph.edges.iter().any(|e| {
                e.kind.as_str() == "imports"
                    && e.path.as_ref() == path
                    && e.dst.as_ref() == secret_mod_id
            }),
            "{path} emitted forbidden import edge to {secret_mod_id}"
        );
    }

    // External, stdlib, and transitive workspace re-exports report ExternalImportCall
    // (`external_import_call`) rather than AliasTargetMissing.
    for (line, expr, evidence, label) in [
        (1, "StatusCode", "grpc", "direct external re-export"),
        (2, "Path", "pathlib", "stdlib re-export"),
        (3, "StatusCode", "grpc", "transitive external re-export"),
    ] {
        let cov = find_cov("pkg_a/app.py", line, expr);
        assert_eq!(cov.status.as_str(), "external", "{label}: {cov:?}");
        assert_eq!(
            cov.reason,
            UnresolvedReason::ExternalImportCall,
            "{label}: {cov:?}"
        );
        assert_eq!(cov.evidence.as_ref(), evidence, "{label}: {cov:?}");
    }

    // Genuine missing symbol from an indexed internal module still reports AliasTargetMissing.
    let missing = find_cov("pkg_a/app.py", 4, "DoesNotExist");
    assert_eq!(missing.status.as_str(), "unresolved", "{missing:?}");
    assert_eq!(
        missing.reason,
        UnresolvedReason::AliasTargetMissing,
        "{missing:?}"
    );

    // Cyclic re-exports terminate cleanly without false external classification.
    let cycle = find_cov("pkg_a/cycle_a.py", 1, "Missing");
    assert_eq!(cycle.status.as_str(), "unresolved", "{cycle:?}");
    assert_eq!(
        cycle.reason,
        UnresolvedReason::AliasTargetMissing,
        "{cycle:?}"
    );
}

#[path = "lexical_and_web_links.rs"]
mod lexical_and_web_links;
