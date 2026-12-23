#![cfg(feature = "lang-python")]

use acdd_index::models::{Facts, Graph};
use acdd_index::{ast, docs};
use std::collections::{BTreeMap, BTreeSet};
use std::{
    alloc::{GlobalAlloc, Layout, System},
    cell::Cell,
};

struct LookupAllocationProbe;

thread_local! {
    static LOOKUP_ALLOCATION: Cell<(usize, usize)> = const { Cell::new((0, 0)) };
}

#[global_allocator]
static LOOKUP_ALLOCATOR: LookupAllocationProbe = LookupAllocationProbe;

fn record_lookup_allocation(size: usize, align: usize, pointer: *mut u8) {
    if align == 1 && !pointer.is_null() {
        #[expect(
            clippy::let_underscore_must_use,
            reason = "thread-local storage is gone during thread teardown; those allocations are not counted"
        )]
        let _ = LOOKUP_ALLOCATION.try_with(|probe| {
            let (selected_size, count) = probe.get();
            if selected_size != 0 && size == selected_size {
                probe.set((selected_size, count + 1));
            }
        });
    }
}

unsafe impl GlobalAlloc for LookupAllocationProbe {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        let pointer = unsafe { System.alloc(layout) };
        record_lookup_allocation(layout.size(), layout.align(), pointer);
        pointer
    }

    unsafe fn alloc_zeroed(&self, layout: Layout) -> *mut u8 {
        let pointer = unsafe { System.alloc_zeroed(layout) };
        record_lookup_allocation(layout.size(), layout.align(), pointer);
        pointer
    }

    unsafe fn dealloc(&self, pointer: *mut u8, layout: Layout) {
        unsafe { System.dealloc(pointer, layout) };
    }

    unsafe fn realloc(&self, pointer: *mut u8, layout: Layout, size: usize) -> *mut u8 {
        let pointer = unsafe { System.realloc(pointer, layout, size) };
        record_lookup_allocation(size, layout.align(), pointer);
        pointer
    }
}

fn measured_lookup_allocations<T>(size: usize, operation: impl FnOnce() -> T) -> (T, usize) {
    struct ResetProbe;
    impl Drop for ResetProbe {
        fn drop(&mut self) {
            LOOKUP_ALLOCATION.with(|probe| probe.set((0, 0)));
        }
    }
    LOOKUP_ALLOCATION.with(|probe| {
        assert_eq!(probe.get().0, 0, "allocation measurements must not nest");
        probe.set((size, 0));
    });
    let reset = ResetProbe;
    let result = operation();
    let allocations = LOOKUP_ALLOCATION.with(|probe| probe.get().1);
    drop(reset);
    (result, allocations)
}

#[test]
fn linker_borrows_arena_keys_and_reuses_qualified_lookup_storage() {
    let pool = rayon::ThreadPoolBuilder::new()
        .num_threads(1)
        .build()
        .unwrap();
    let alias = "a".repeat(257);
    let parameter = "p".repeat(263);
    let function = "q".repeat(49);
    let mut failures = Vec::new();
    for (label, source, allocation_size, permitted_allocations, expression, status) in [
        (
            "import alias",
            format!("from a import Foo as {alias}\n"),
            alias.len(),
            0,
            "Foo",
            "resolved",
        ),
        (
            "single parameter binding",
            format!("def run({parameter}, hidden):\n    hidden()\n"),
            parameter.len(),
            0,
            "hidden",
            "unresolved",
        ),
        (
            "qualified lexical lookup",
            format!("def {function}():\n    return absent()\n"),
            "buf.".len() + function.len(),
            1,
            "absent",
            "unresolved",
        ),
    ] {
        let facts = BTreeMap::from([
            (
                "a.py".to_owned(),
                ast::extract("a.py", "python", "class Foo:\n    pass\n").unwrap(),
            ),
            (
                "buf.py".to_owned(),
                ast::extract("buf.py", "python", &source).unwrap(),
            ),
        ]);
        let baseline = pool.install(|| crate::common::link_facts(&facts));
        let (graph, allocations) = pool.install(|| {
            measured_lookup_allocations(allocation_size, || crate::common::link_facts(&facts))
        });
        assert_eq!(
            serde_json::to_value((&graph.edges, &graph.coverage)).unwrap(),
            serde_json::to_value((&baseline.edges, &baseline.coverage)).unwrap(),
            "{label}: allocation optimization must preserve graph ordering and evidence"
        );
        assert!(
            graph.coverage.iter().any(|coverage| {
                coverage.path == "buf.py"
                    && coverage.expression == expression
                    && coverage.status == status
            }),
            "{label}: the measured production path must retain its resolution status"
        );
        if label == "import alias" {
            assert!(facts["buf.py"]
                .references
                .iter()
                .any(|reference| reference.alias.as_deref() == Some(alias.as_str())));
            assert!(graph
                .edges
                .iter()
                .any(|edge| edge.path == "buf.py" && edge.kind == "imports"));
        } else if label == "single parameter binding" {
            assert!(facts["buf.py"].nodes.iter().any(|node| {
                crate::common::assertions::projected_node_details(&facts["buf.py"], node)
                    ["bindings"]
                    .as_array()
                    .is_some_and(|bindings| bindings.iter().any(|binding| binding == &parameter))
            }));
            assert!(graph.coverage.iter().any(|coverage| {
                coverage.expression == "hidden"
                    && coverage.status == "unresolved"
                    && coverage.evidence.is_empty()
            }));
        } else {
            assert!(facts["buf.py"]
                .nodes
                .iter()
                .any(|node| { node.name == function && node.qualname.len() == allocation_size }));
            assert!(!graph.edges.iter().any(|edge| edge.kind == "calls"));
        }
        if allocations > permitted_allocations {
            failures.push(format!(
                "{label}: {allocations} name/scope-sized allocations ({allocation_size} bytes); permitted {permitted_allocations}"
            ));
        }
    }
    for (source, expected_lines, unresolved_line) in [
        (
            "from a import Foo\ndef run():\n    receiver = Foo()\n    receiver.method()\n",
            vec![4],
            None,
        ),
        (
            "from a import Foo\ndef run():\n    receiver = Foo()\n    receiver.method()\n    receiver = unknown()\n    receiver.method()\n    receiver = Foo()\n    receiver.method()\n",
            vec![4, 8],
            Some(6),
        ),
    ] {
        let facts = BTreeMap::from([
            (
                "a.py".to_owned(),
                ast::extract("a.py", "python", "class Foo:\n    def method(self): pass\n")
                    .unwrap(),
            ),
            (
                "buf.py".to_owned(),
                ast::extract("buf.py", "python", source).unwrap(),
            ),
        ]);
        let graph = pool.install(|| crate::common::link_facts(&facts));
        let method = facts["a.py"]
            .nodes
            .iter()
            .find(|node| node.name == "method")
            .unwrap();
        let lines: Vec<_> = graph
            .edges
            .iter()
            .filter(|edge| edge.kind == "calls" && edge.dst == method.id)
            .map(|edge| edge.line)
            .collect();
        assert_eq!(lines, expected_lines);
        if let Some(line) = unresolved_line {
            assert!(graph.coverage.iter().any(|coverage| {
                coverage.line == line
                    && coverage.expression == "receiver.method"
                    && coverage.status == "unresolved"
            }));
        }
    }
    assert!(failures.is_empty(), "{}", failures.join("\n"));
}

fn fixture() -> BTreeMap<String, Facts> {
    let mut facts = BTreeMap::new();
    for (path, source) in [
        ("a.py", "class Foo:\n    def method(self): pass\n"),
        ("b.py", "class Foo:\n    def method(self): pass\n"),
        ("consumer.py", "from a import Foo\ndef run(obj):\n    obj.method()\n    Foo.method()\n    Foo.method()\n"),
    ] {
        facts.insert(path.into(), ast::extract(path, "python", source).unwrap());
    }
    facts.insert(
        "docs/api.md".into(),
        Facts {
            docs: docs::extract_with_details_with_zones(
                "docs/api.md",
                "# API\n`Foo.method`\n",
                0.,
                &[],
                None,
            )
            .unwrap()
            .into_iter()
            .map(|(doc, _)| doc)
            .collect(),
            ..Facts::default()
        },
    );
    facts
}
fn calls(graph: &Graph) -> Vec<(&str, &str, usize)> {
    graph
        .edges
        .iter()
        .filter(|e| e.kind == "calls")
        .map(|e| (e.path.as_str(), e.dst.as_str(), e.line))
        .collect()
}

#[test]
fn imported_class_keeps_unknown_receivers_unknown_with_or_without_docs() {
    let mut facts = fixture();
    let graph = crate::common::link_facts(&facts);
    let target = facts["a.py"]
        .nodes
        .iter()
        .find(|n| n.name == "method")
        .unwrap();
    assert_eq!(
        calls(&graph),
        [
            ("consumer.py", target.id.as_str(), 4),
            ("consumer.py", target.id.as_str(), 5)
        ]
    );
    assert!(graph
        .coverage
        .iter()
        .any(|c| c.expression == "obj.method" && c.status == "unresolved"));
    let owners = BTreeSet::from(["consumer.py".to_owned()]);
    let scoped = crate::common::link_facts_with_root(&facts, Some(&owners), None);
    assert_eq!(calls(&graph), calls(&scoped));
    facts.remove("docs/api.md");
    assert_eq!(calls(&graph), calls(&crate::common::link_facts(&facts)));
}

#[test]
fn documentary_links_require_unique_candidates_and_keep_exact_precedence() {
    let mut facts = fixture();
    assert_eq!(
        facts
            .values()
            .flat_map(|f| &f.nodes)
            .filter(|n| n.name == "method")
            .count(),
        2
    );
    let graph = crate::common::link_facts_with_root(
        &facts,
        Some(&BTreeSet::from(["docs/api.md".to_owned()])),
        None,
    );
    assert!(!graph
        .edges
        .iter()
        .any(|e| matches!(e.kind.as_str(), "documents" | "references_doc")));
    facts.get_mut("docs/api.md").unwrap().docs = docs::extract_with_details_with_zones(
        "docs/api.md",
        "# API\n`a.Foo.method`\n",
        0.,
        &[],
        None,
    )
    .unwrap()
    .into_iter()
    .map(|(doc, _)| doc)
    .collect();
    let graph = crate::common::link_facts(&facts);
    let targets: Vec<_> = graph
        .edges
        .iter()
        .filter(|e| e.kind == "documents")
        .map(|e| &e.dst)
        .collect();
    assert_eq!(
        targets,
        [&facts["a.py"]
            .nodes
            .iter()
            .find(|n| n.name == "method")
            .unwrap()
            .id]
    );
    facts.remove("b.py");
    facts.get_mut("docs/api.md").unwrap().docs = docs::extract_with_details_with_zones(
        "docs/api.md",
        "# API\n`Foo.method`\n",
        0.,
        &[],
        None,
    )
    .unwrap()
    .into_iter()
    .map(|(doc, _)| doc)
    .collect();
    let graph = crate::common::link_facts(&facts);
    let targets: Vec<_> = graph
        .edges
        .iter()
        .filter(|e| e.kind == "documents")
        .map(|e| &e.dst)
        .collect();
    assert_eq!(
        targets,
        [&facts["a.py"]
            .nodes
            .iter()
            .find(|n| n.name == "method")
            .unwrap()
            .id]
    );
}

#[test]
fn package_scope_preparation_is_per_file_not_per_member_reference() {
    use acdd_core::fs::temp::ScopedTempDir;
    use acdd_index::languages::dependency_registry::DependencyRegistry;
    use acdd_index::linker::link_with_registry;

    let dir = ScopedTempDir::create("contextunity-test-scope-alloc").unwrap();
    let scope = format!("project_{}", "s".repeat(211));
    std::fs::create_dir_all(dir.path().join(&scope)).unwrap();
    std::fs::write(
        dir.path().join(format!("{scope}/pyproject.toml")),
        "[project]\nname = 'scope-probe'\nversion = '0.1.0'\n",
    )
    .unwrap();
    let dependencies = DependencyRegistry::collect(Some(dir.path()));
    let pool = rayon::ThreadPoolBuilder::new()
        .num_threads(1)
        .build()
        .unwrap();
    let mut scope_copies = Vec::new();
    for count in [1, 32] {
        let path = format!("{scope}/service.py");
        let source = format!(
            "class ServiceClient:\n    def fetch(self, endpoint: str) -> dict:\n{}    def _send_request(self, endpoint: str) -> dict:\n        return {{'status': 'ok'}}\n",
            "        self._send_request(endpoint)\n".repeat(count),
        );
        let facts = ast::extract(&path, "python", &source).unwrap();
        let all = BTreeMap::from([(path, facts)]);
        let (graph, copies) = pool.install(|| {
            let _ = link_with_registry(&all, None, Some(dir.path()), &dependencies);
            measured_lookup_allocations(scope.len(), || {
                link_with_registry(&all, None, Some(dir.path()), &dependencies)
            })
        });
        assert_eq!(
            graph
                .coverage
                .iter()
                .filter(|c| c.expression == "self._send_request" && c.status == "resolved")
                .count(),
            count,
        );
        scope_copies.push(copies);
    }
    assert!(
        scope_copies[1] <= scope_copies[0],
        "package-scope preparation must be per file, not per member reference: {scope_copies:?}",
    );
}

#[test]
fn typed_receiver_hints_round_trip_and_resolve() {
    use acdd_index::models::ReceiverHint;

    let facts: BTreeMap<String, Facts> = [
        (
            "src/lib.rs",
            "rust",
            "pub struct Service;\n\
             impl Service { pub fn create() -> Self { Service } pub fn work(&self) {} }\n\
             pub struct Holder { pub inner: Service }\n\
             impl Holder { pub fn new() -> Self { Holder { inner: Service } } }\n\
             pub fn through_call() { Service::create().work(); }\n\
             pub fn through_field() { Holder::new().inner.work(); }\n\
             pub fn through_index(items: Vec<Service>) { items[0].work(); }\n\
             pub fn too_deep(h: Holder) { h.a.b.c.d.e.f.g.h.i.j.k()[0].work(); }\n",
        ),
        (
            "app.py",
            "python",
            "class Job:\n    def run(self): pass\ndef make() -> Job:\n    return Job()\ndef main():\n    make().run()\n",
        ),
    ]
    .into_iter()
    .map(|(path, language, source)| {
        (
            path.to_owned(),
            ast::extract(path, language, source).unwrap(),
        )
    })
    .collect();
    let graph = crate::common::link_facts(&facts);
    // A receiver past the persisted nesting bound must not produce an undecodable hint.
    assert!(facts["src/lib.rs"]
        .references
        .iter()
        .any(|reference| matches!(
            reference.receiver_hint,
            Some(ReceiverHint::TypedCallResult {
                value: acdd_index::semantic::types::model::ValueExpr::Unknown,
                ..
            })
        )));

    for (path, expression, target) in [
        ("src/lib.rs", "Service::create().work", "work"),
        ("src/lib.rs", "Holder::new().inner.work", "work"),
        ("src/lib.rs", "items[0].work", "work"),
        ("app.py", "make().run", "run"),
    ] {
        let reference = facts[path]
            .references
            .iter()
            .find(|reference| reference.expression == expression)
            .unwrap_or_else(|| panic!("{expression}: missing reference"));
        let hint = reference
            .receiver_hint
            .clone()
            .unwrap_or_else(|| panic!("{expression}: missing hint"));
        assert!(
            matches!(hint, ReceiverHint::TypedCallResult { .. }),
            "{expression}: {hint:?}"
        );
        let decoded: ReceiverHint =
            serde_json::from_value(serde_json::to_value(&hint).unwrap()).unwrap();
        assert_eq!(
            format!("{decoded:?}"),
            format!("{hint:?}"),
            "{expression}: hint round trip"
        );
        let target = facts[path]
            .nodes
            .iter()
            .find(|node| node.name == target)
            .unwrap();
        assert!(
            calls(&graph).contains(&(path, target.id.as_str(), reference.line)),
            "{expression}: unresolved: {:?}",
            graph.coverage
        );
    }
}
