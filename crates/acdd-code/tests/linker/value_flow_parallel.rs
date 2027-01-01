#[cfg(feature = "lang-python")]
use acdd_code::linker::value_flow::{SemanticResolver, Symbol, SymbolRole, ValueFlowIndex};
#[cfg(feature = "lang-python")]
use acdd_code::{
    models::{Facts, Node},
    semantic::types::{
        model::ValueFlowFacts,
        primitives::{SourcePosition, TypeExpr},
    },
};
#[cfg(feature = "lang-python")]
use std::collections::BTreeMap;

#[cfg(feature = "lang-python")]
fn assert_finite_timings(timings: acdd_code::models::compact_graph::LinkerTimings) {
    for (name, ms) in [
        ("interner_ms", timings.interner_ms),
        ("namespace_ms", timings.namespace_ms),
        ("inheritance_ms", timings.inheritance_ms),
        ("semantic_context_ms", timings.semantic_context_ms),
        ("value_flow_ms", timings.value_flow_ms),
        ("resolve_ms", timings.resolve_ms),
        ("framework_ms", timings.framework_ms),
        ("merge_ms", timings.merge_ms),
    ] {
        assert!(ms.is_finite() && ms >= 0.0, "{name} was {ms}");
    }
}

#[cfg(feature = "lang-python")]
fn assert_populated_timings(timings: acdd_code::models::compact_graph::LinkerTimings) {
    assert_finite_timings(timings);
    assert!(
        timings.value_flow_ms > 0.0 && timings.resolve_ms > 0.0,
        "expected populated non-zero value_flow_ms and resolve_ms, got {timings:?}"
    );
}

#[test]
#[cfg(feature = "lang-python")]
fn parallel_value_flow_wavefront_parity_and_linker_timings() {
    use acdd_code::languages::dependency_registry::DependencyRegistry;
    use acdd_code::linker::link_compact_catalog_with_timings;
    use acdd_code::models::compact_graph::{CompactGraph, LinkerTimings};
    use acdd_code::semantic::typed_facts::{SymbolCatalog, TypedFacts};

    let dependencies = DependencyRegistry::default();
    let budget = 256 * 1024 * 1024;

    // 1. Empty and below-threshold catalogs succeed sequentially with finite LinkerTimings.
    let (empty_graph, empty_timings) =
        link_compact_catalog_with_timings(&SymbolCatalog::default(), None, &dependencies, budget);
    assert!(empty_graph.edges.is_empty());
    assert_finite_timings(empty_timings);

    // 1b. Isolated field-only multi-hop chain (no inferred-return changes) converges across rounds.
    {
        let mut fc = SymbolCatalog::default();
        let src = "class Store:\n    def save(self):\n        pass\nclass Holder:\n    def __init__(self, peer: Holder):\n        self.a = Store()\n        self.b = peer.a\n        self.c = peer.b\ndef use_chain(h: Holder):\n    item = h.c\n    item.save()\n";
        let facts = acdd_code::ast::extract("field_chain.py", "python", src).unwrap();
        assert!(facts.errors.is_empty(), "{:?}", facts.errors);
        fc.insert_typed("field_chain.py".into(), TypedFacts::from_public(facts));
        let (fc_graph, fc_timings) =
            link_compact_catalog_with_timings(&fc, None, &dependencies, budget);
        assert_populated_timings(fc_timings);
        assert!(
            fc_graph.edges.iter().any(|e| e.kind.as_str() == "calls"
                && e.evidence.as_str() == "item.save"
                && fc.files["field_chain.py"]
                    .facts
                    .nodes
                    .iter()
                    .any(|n| n.id == e.dst.as_ref() && n.qualname.ends_with("Store.save"))),
            "expected field-only 3-hop item.save -> Store.save: {:#?}",
            fc_graph.edges
        );
    }

    // 1c. Verify >= 1024 owner cutoff genuinely dispatches across Rayon worker threads while
    // below-cutoff stays serial on the calling thread.
    #[cfg(feature = "test-support")]
    {
        use std::{collections::HashSet, sync::Mutex, thread::ThreadId};
        struct ThreadProbe(Mutex<HashSet<ThreadId>>);
        impl<'a> SemanticResolver<'a> for ThreadProbe {
            fn resolve_symbol(
                &self,
                _: &'a Node,
                _: &str,
                _: SourcePosition,
                _: SymbolRole,
            ) -> Symbol<'a> {
                if self.0.lock().unwrap().insert(std::thread::current().id()) {
                    std::thread::yield_now();
                }
                Symbol::Unknown
            }
        }
        let make_probe_map = |count: usize| -> BTreeMap<String, Facts> {
            (0..count)
                .map(|i| {
                    let path = format!("probe_{i:04}.py");
                    let node = Node {
                        native_semantic: None,
                        id: format!("n_{i}"),
                        kind: acdd_code::models::tags::NodeKind::Function,
                        name: format!("f_{i}"),
                        qualname: format!("probe_{i:04}.f_{i}"),
                        path: path.clone(),
                        line: 1,
                        end_line: 2,
                        is_test: false,
                        language: acdd_code::models::tags::LanguageId::Python,
                        generated: false,
                        details: serde_json::json!({"value_flow": ValueFlowFacts {
                            return_type: Some(TypeExpr::Named { name: "Thing".into() }),
                            ..Default::default()
                        }}),
                    };
                    (
                        path,
                        Facts {
                            nodes: vec![node],
                            ..Default::default()
                        },
                    )
                })
                .collect()
        };
        let pool4 = rayon::ThreadPoolBuilder::new()
            .num_threads(4)
            .build()
            .unwrap();
        let (small, large) = (make_probe_map(16), make_probe_map(1024));
        let (small_probe, large_probe) =
            (ThreadProbe(Mutex::default()), ThreadProbe(Mutex::default()));
        pool4.install(|| {
            let _ = ValueFlowIndex::build_parallel_from_map(&small, &small_probe);
            let _ = ValueFlowIndex::build_parallel_from_map(&large, &large_probe);
        });
        assert_eq!(
            small_probe.0.lock().unwrap().len(),
            1,
            "below-cutoff must run serially"
        );
        assert!(
            large_probe.0.lock().unwrap().len() > 1,
            ">= 1024 owners must dispatch across Rayon threads"
        );
    }

    let build_catalog = |reverse_names: bool| -> SymbolCatalog {
        let pkg = |idx: usize, suffix: &str| {
            let tag = if reverse_names { 999 - idx } else { idx };
            format!("pkg_{tag:03}_{suffix}")
        };
        let mut catalog = SymbolCatalog::default();
        let insert_py = |catalog: &mut SymbolCatalog, module: &str, src: &str| {
            let path = format!("{module}.py");
            let facts = acdd_code::ast::extract(&path, "python", src).unwrap();
            assert!(facts.errors.is_empty(), "{path}: {:?}", facts.errors);
            catalog.insert_typed(path, TypedFacts::from_public(facts));
        };

        let store_mod = pkg(0, "store");
        let hop1_mod = pkg(1, "hop1");
        let hop2_mod = pkg(2, "hop2");
        let hop3_mod = pkg(3, "hop3");
        let holder_mod = pkg(4, "holder");
        let writer_mod = pkg(5, "writer");
        let consumer_mod = pkg(6, "consumer");

        insert_py(
            &mut catalog,
            &store_mod,
            "class Store:\n    def save(self):\n        pass\n\nclass Alt:\n    def save(self):\n        pass\n\nclass Query:\n    def step(self) -> \"Query\":\n        return self\n    def done16(self):\n        pass\n",
        );
        // 3-hop cross-file inferred return chain (requires > 1 Jacobi fixed-point iteration).
        insert_py(
            &mut catalog,
            &hop1_mod,
            &format!("from {store_mod} import Store\n\ndef make_hop1():\n    return Store()\n"),
        );
        insert_py(
            &mut catalog,
            &hop2_mod,
            &format!(
                "from {hop1_mod} import make_hop1\n\ndef make_hop2():\n    return make_hop1()\n"
            ),
        );
        insert_py(
            &mut catalog,
            &hop3_mod,
            &format!(
                "from {hop2_mod} import make_hop2\n\ndef make_hop3():\n    return make_hop2()\n"
            ),
        );
        // Cross-file class field populated from the inferred chain.
        insert_py(
            &mut catalog,
            &holder_mod,
            &format!(
                "from {hop3_mod} import make_hop3\n\nclass Holder:\n    def __init__(self):\n        s = make_hop3()\n        a = s\n        b = a\n        self.store = b\n\ndef get_holder_store(h: Holder):\n    return h.store\n"
            ),
        );
        // Second file writing to Holder.store with the same type (tests multi-owner field merge).
        insert_py(
            &mut catalog,
            &writer_mod,
            &format!(
                "from {holder_mod} import Holder\nfrom {hop2_mod} import make_hop2\n\ndef seed(h: Holder):\n    h.store = make_hop2()\n"
            ),
        );
        // Consumer exercising multi-hop return, field read, >10-hop local rebind & alias chains, rebinds, and branch join.
        let rebind_chain: String = (0..16).map(|_| "    q = q.step()\n").collect();
        let alias_chain: String = (1..=15)
            .map(|i| format!("    a{i} = a{}\n", i - 1))
            .collect();
        insert_py(
            &mut catalog,
            &consumer_mod,
            &format!(
                "from {holder_mod} import Holder, get_holder_store\nfrom {hop2_mod} import make_hop2\nfrom {hop3_mod} import make_hop3\nfrom {store_mod} import Alt, Query\n\ndef run(flag):\n    h = Holder()\n    v0 = get_holder_store(h)\n    v1 = v0\n    v2 = v1\n    v2.save()\n    r = make_hop3()\n    r.save()\n    q = Query()\n{rebind_chain}    q.done16()\n    a0 = make_hop3()\n{alias_chain}    a15.save()\n    rebound = Alt()\n    rebound = make_hop3()\n    rebound.save()\n    consistent = make_hop3()\n    if flag:\n        consistent = make_hop2()\n    consistent.save()\n    if flag:\n        joined = make_hop3()\n    else:\n        joined = Alt()\n    joined.save()\n"
            ),
        );
        // Pad past the >= 1024 owner parallel wavefront threshold across independent files.
        for i in 0..260 {
            let m = pkg(10 + i, "pad");
            insert_py(
                &mut catalog,
                &m,
                &format!(
                    "from {hop2_mod} import make_hop2\n\ndef f0_{i}():\n    x = make_hop2()\n    return x\n\ndef f1_{i}():\n    y = f0_{i}()\n    y.save()\n\ndef f2_{i}():\n    pass\n"
                ),
            );
        }
        let owner_count: usize = catalog.files.values().map(|f| f.facts.nodes.len()).sum();
        assert!(
            owner_count >= 1024,
            "expected >= 1024 owners, got {owner_count}"
        );
        catalog
    };

    let canonical = build_catalog(false);
    let reversed = build_catalog(true);

    let run_in_pool = |threads: usize, catalog: &SymbolCatalog| -> (CompactGraph, LinkerTimings) {
        let pool = rayon::ThreadPoolBuilder::new()
            .num_threads(threads)
            .build()
            .unwrap();
        pool.install(|| link_compact_catalog_with_timings(catalog, None, &dependencies, budget))
    };

    let (graph_1t, timings_1t) = run_in_pool(1, &canonical);
    let (graph_4t, timings_4t) = run_in_pool(4, &canonical);
    let (graph_rev_4t, timings_rev_4t) = run_in_pool(4, &reversed);

    assert_populated_timings(timings_1t);
    assert_populated_timings(timings_4t);
    assert_populated_timings(timings_rev_4t);

    let edge_tuples = |graph: &CompactGraph| {
        graph
            .edges
            .iter()
            .map(|e| {
                (
                    e.src.as_ref().to_owned(),
                    e.dst.as_ref().to_owned(),
                    e.kind,
                    e.path.as_ref().to_owned(),
                    e.line,
                    e.evidence.as_str().to_owned(),
                    e.confidence,
                    e.in_loop,
                )
            })
            .collect::<Vec<_>>()
    };
    let coverage_tuples = |graph: &CompactGraph| {
        graph
            .coverage
            .iter()
            .map(|c| {
                (
                    c.path.as_ref().to_owned(),
                    c.line,
                    c.span,
                    c.expression.clone(),
                    c.status.as_str().to_owned(),
                    c.reason,
                    c.evidence.as_ref().to_owned(),
                    c.in_loop,
                )
            })
            .collect::<Vec<_>>()
    };

    // 2. 1-thread == 4-thread bit-identical CompactGraph edges & coverage.
    assert_eq!(edge_tuples(&graph_1t), edge_tuples(&graph_4t));
    assert_eq!(coverage_tuples(&graph_1t), coverage_tuples(&graph_4t));

    // 3. Verify multi-hop cross-file return/field/rebind calls resolved (non-vacuous).
    let consumer_calls = |catalog: &SymbolCatalog, graph: &CompactGraph| {
        let mut out: Vec<(String, String, String, usize)> = graph
            .edges
            .iter()
            .filter(|e| {
                matches!(e.kind.as_str(), "calls" | "possible_calls")
                    && e.path.ends_with("_consumer.py")
            })
            .map(|e| {
                let dst = catalog
                    .files
                    .values()
                    .flat_map(|f| &f.facts.nodes)
                    .find(|n| n.id == e.dst.as_ref())
                    .expect("dst node exists");
                let tail: Vec<_> = dst.qualname.rsplit('.').take(2).collect();
                let target = if tail.len() == 2 {
                    let owner_part = tail[1]
                        .strip_prefix("pkg_")
                        .and_then(|rest| rest.split_once('_'))
                        .map_or(tail[1], |(_, suffix)| suffix);
                    format!("{owner_part}.{}", tail[0])
                } else {
                    tail[0].to_owned()
                };
                (
                    e.kind.as_str().to_owned(),
                    e.evidence.as_str().to_owned(),
                    target,
                    e.line,
                )
            })
            .collect();
        out.sort();
        out
    };
    let calls_canonical = consumer_calls(&canonical, &graph_4t);
    let calls_reversed = consumer_calls(&reversed, &graph_rev_4t);
    assert!(
        calls_canonical
            .iter()
            .any(|(k, ev, dst, _)| k == "calls" && ev == "v2.save" && dst == "Store.save"),
        "expected multi-hop field+alias v2.save -> Store.save: {calls_canonical:#?}"
    );
    assert!(
        calls_canonical
            .iter()
            .any(|(k, ev, dst, _)| k == "calls" && ev == "r.save" && dst == "Store.save"),
        "expected 3-hop inferred return r.save -> Store.save: {calls_canonical:#?}"
    );
    assert!(
        calls_canonical
            .iter()
            .any(|(k, ev, dst, _)| k == "calls" && ev == "q.done16" && dst == "Query.done16"),
        "expected >10-hop intra-owner rebind chain q.done16 -> Query.done16: {calls_canonical:#?}"
    );
    assert!(
        calls_canonical
            .iter()
            .any(|(k, ev, dst, _)| k == "calls" && ev == "a15.save" && dst == "Store.save"),
        "expected 15-hop intra-owner alias chain after 3-hop inferred return a15.save -> Store.save: {calls_canonical:#?}"
    );
    assert!(
        calls_canonical
            .iter()
            .any(|(k, ev, dst, _)| k == "calls" && ev == "rebound.save" && dst == "Store.save")
            && calls_canonical
                .iter()
                .all(|(_, ev, dst, _)| !(ev == "rebound.save" && dst == "Alt.save")),
        "expected unconditional rebind rebound.save -> Store.save only: {calls_canonical:#?}"
    );
    assert!(
        calls_canonical
            .iter()
            .any(|(k, ev, dst, _)| k == "possible_calls"
                && ev == "consistent.save"
                && dst == "Store.save"),
        "expected conditional rebind consistent.save -> Store.save: {calls_canonical:#?}"
    );
    assert!(
        calls_canonical
            .iter()
            .any(|(k, ev, dst, _)| k == "possible_calls"
                && ev == "joined.save"
                && dst == "Store.save")
            && calls_canonical
                .iter()
                .any(|(k, ev, dst, _)| k == "possible_calls"
                    && ev == "joined.save"
                    && dst == "Alt.save"),
        "expected branch join joined.save -> Store.save & Alt.save: {calls_canonical:#?}"
    );

    // 4. Shuffled/reversed file order produces identical complete edge and coverage content.
    let normalize_tag = |s: &str, reverse: bool| -> String {
        if !reverse {
            return s.to_owned();
        }
        let (mut out, mut rest) = (String::with_capacity(s.len()), s);
        while let Some(pos) = rest.find("pkg_") {
            out.push_str(&rest[..pos]);
            let after = &rest[pos + 4..];
            if after.len() >= 4
                && after.as_bytes()[3] == b'_'
                && after[..3].bytes().all(|b| b.is_ascii_digit())
            {
                out.push_str(&format!(
                    "pkg_{:03}_",
                    999 - after[..3].parse::<usize>().unwrap()
                ));
                rest = &after[4..];
            } else {
                out.push_str("pkg_");
                rest = after;
            }
        }
        out.push_str(rest);
        out
    };
    let normalized_edges = |catalog: &SymbolCatalog, graph: &CompactGraph, reverse: bool| {
        let qual: BTreeMap<&str, String> = catalog
            .files
            .values()
            .flat_map(|f| &f.facts.nodes)
            .map(|n| (n.id.as_str(), normalize_tag(&n.qualname, reverse)))
            .collect();
        let mut out: Vec<_> = graph
            .edges
            .iter()
            .map(|e| {
                (
                    qual[e.src.as_ref()].clone(),
                    qual[e.dst.as_ref()].clone(),
                    e.kind,
                    normalize_tag(e.path.as_ref(), reverse),
                    e.line,
                    e.evidence.as_str().to_owned(),
                    e.confidence,
                    e.in_loop,
                )
            })
            .collect();
        out.sort();
        out
    };
    let normalized_coverage = |graph: &CompactGraph, reverse: bool| {
        let mut out: Vec<_> = graph
            .coverage
            .iter()
            .map(|c| {
                (
                    normalize_tag(c.path.as_ref(), reverse),
                    c.line,
                    c.span,
                    c.expression.clone(),
                    c.status.as_str().to_owned(),
                    c.reason,
                    normalize_tag(c.evidence.as_ref(), reverse),
                    c.in_loop,
                )
            })
            .collect();
        out.sort();
        out
    };
    assert_eq!(calls_canonical, calls_reversed);
    assert_eq!(
        normalized_edges(&canonical, &graph_4t, false),
        normalized_edges(&reversed, &graph_rev_4t, true)
    );
    assert_eq!(
        normalized_coverage(&graph_4t, false),
        normalized_coverage(&graph_rev_4t, true)
    );

    // 5. Sealed 17-domain output_root parity on the >= 1024-owner corpus (1-thread == 4-thread).
    let workspace = crate::common::Workspace::new();
    workspace.write(
        "src/pkg_000_store.py",
        "class Store:\n    def save(self):\n        pass\n",
    );
    workspace.write(
        "src/pkg_001_hop1.py",
        "from pkg_000_store import Store\ndef make_hop1():\n    return Store()\n",
    );
    workspace.write(
        "src/pkg_002_hop2.py",
        "from pkg_001_hop1 import make_hop1\ndef make_hop2():\n    return make_hop1()\n",
    );
    for i in 0..260 {
        workspace.write(
            format!("src/pkg_{:03}_pad.py", 10 + i),
            &format!("from pkg_002_hop2 import make_hop2\ndef f0_{i}():\n    return make_hop2()\ndef f1_{i}():\n    f0_{i}().save()\ndef f2_{i}():\n    pass\n"),
        );
    }
    let [sealed_1t, sealed_4t] = [1, 4].map(|threads| {
        rayon::ThreadPoolBuilder::new()
            .num_threads(threads)
            .build()
            .unwrap()
            .install(|| {
                acdd_code::pipeline::build(
                    &workspace.path("src"),
                    &workspace.path(format!("index-{threads}.sqlite")),
                    None,
                )
                .unwrap()
            })
    });
    assert!(
        sealed_1t.nodes >= Some(1024),
        "expected >= 1024 sealed nodes"
    );
    assert_eq!(sealed_1t.output_root, sealed_4t.output_root);
}
