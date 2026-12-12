#![cfg(any(
    feature = "lang-python",
    feature = "lang-rust",
    feature = "lang-typescript",
    feature = "lang-go"
))]

#[cfg(feature = "lang-python")]
mod scope_allocations {
    use std::alloc::{GlobalAlloc, Layout, System};
    use std::cell::Cell;

    struct Probe;

    thread_local! {
        static SELECTED: Cell<(usize, usize)> = const { Cell::new((0, 0)) };
    }

    #[global_allocator]
    static ALLOCATOR: Probe = Probe;

    fn record(size: usize, align: usize, pointer: *mut u8) {
        if align == 1 && !pointer.is_null() {
            let _ = SELECTED.try_with(|selected| {
                let (expected, count) = selected.get();
                if expected != 0 && size == expected {
                    selected.set((expected, count + 1));
                }
            });
        }
    }

    unsafe impl GlobalAlloc for Probe {
        unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
            let pointer = unsafe { System.alloc(layout) };
            record(layout.size(), layout.align(), pointer);
            pointer
        }

        unsafe fn alloc_zeroed(&self, layout: Layout) -> *mut u8 {
            let pointer = unsafe { System.alloc_zeroed(layout) };
            record(layout.size(), layout.align(), pointer);
            pointer
        }

        unsafe fn dealloc(&self, pointer: *mut u8, layout: Layout) {
            unsafe { System.dealloc(pointer, layout) };
        }

        unsafe fn realloc(&self, pointer: *mut u8, layout: Layout, size: usize) -> *mut u8 {
            let pointer = unsafe { System.realloc(pointer, layout, size) };
            record(size, layout.align(), pointer);
            pointer
        }
    }

    pub(super) fn measure<T>(size: usize, operation: impl FnOnce() -> T) -> (T, usize) {
        struct Reset;
        impl Drop for Reset {
            fn drop(&mut self) {
                SELECTED.with(|selected| selected.set((0, 0)));
            }
        }
        SELECTED.with(|selected| {
            assert_eq!(selected.get().0, 0);
            selected.set((size, 0));
        });
        let reset = Reset;
        let result = operation();
        let count = SELECTED.with(|selected| selected.get().1);
        drop(reset);
        (result, count)
    }
}

#[cfg(feature = "lang-go")]
#[test]
fn test_go_ast_extractor() {
    let source = r#"
package main

import "fmt"

type Server struct {
    port int
}

func (s *Server) Start() {
    fmt.Println(s.port)
}

func Run() {
    s := &Server{port: 8080}
    s.Start()
}
"#;
    let facts = crate::languages::harness::ExtractorHarness::for_lang("go")
        .at_path("main.go")
        .extract(source);
    assert!(facts.nodes.iter().any(|n| n.name == "Server"));
    assert!(facts
        .nodes
        .iter()
        .any(|n| n.kind == acdd_index::models::tags::NodeKind::Method && n.name == "Start"));
    assert!(facts
        .nodes
        .iter()
        .any(|n| n.kind == acdd_index::models::tags::NodeKind::Function && n.name == "Run"));
}

#[cfg(feature = "lang-python")]
#[test]
fn python_member_access_callee_does_not_emit_duplicate_reference() {
    let source = r#"
class ServiceClient:
    def fetch(self, endpoint: str) -> dict:
        return self._send_request(endpoint)

    def _send_request(self, endpoint: str) -> dict:
        return {"status": "ok"}
"#;
    let facts = crate::languages::harness::ExtractorHarness::for_lang("python")
        .at_path("service.py")
        .extract(source);
    let send_request_refs: Vec<_> = facts
        .references
        .iter()
        .filter(|r| r.expression == "self._send_request")
        .collect();
    assert_eq!(
        send_request_refs.len(),
        1,
        "Expected exactly 1 relation for self._send_request, got {:?}",
        send_request_refs
    );
    assert_eq!(send_request_refs[0].kind, "calls");

    let workspace = crate::languages::PersistedWorkspaceHarness::new();
    let scope = format!("project_{}", "s".repeat(211));
    workspace.write(
        format!("{scope}/pyproject.toml"),
        "[project]\nname = 'scope-probe'\nversion = '0.1.0'\n",
    );
    let dependencies = acdd_index::languages::dependency_registry::DependencyRegistry::collect(
        Some(workspace.root()),
    );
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
        let facts = crate::languages::harness::ExtractorHarness::for_lang("python")
            .at_path(&path)
            .extract(&source);
        assert_eq!(
            facts
                .references
                .iter()
                .filter(|reference| reference.expression == "self._send_request")
                .count(),
            count,
        );
        let target = facts
            .nodes
            .iter()
            .find(|node| node.name == "_send_request")
            .unwrap()
            .id
            .clone();
        let all = std::collections::BTreeMap::from([(path, facts)]);
        let (graph, copies) = pool.install(|| {
            let _ = acdd_index::linker::link_with_registry(
                &all,
                None,
                Some(workspace.root()),
                &dependencies,
            );
            scope_allocations::measure(scope.len(), || {
                acdd_index::linker::link_with_registry(
                    &all,
                    None,
                    Some(workspace.root()),
                    &dependencies,
                )
            })
        });
        assert_eq!(
            graph
                .edges
                .iter()
                .filter(|edge| edge.kind == "calls" && edge.dst == target)
                .count(),
            count,
            "every member call must retain its exact target",
        );
        assert_eq!(
            graph
                .coverage
                .iter()
                .filter(|coverage| coverage.expression == "self._send_request"
                    && coverage.status == "resolved")
                .count(),
            count,
        );
        scope_copies.push(copies);
    }
    assert!(
        scope_copies[1] <= scope_copies[0],
        "assertion failed: package-scope preparation must be per file, not per member reference: {scope_copies:?}",
    );
}

#[test]
fn extractors_collect_activation_signals_and_deterministic_facts_table() {
    use crate::languages::harness::ExtractorHarness;
    use acdd_index::typed_facts::TypedFacts;

    for (lang, path, source, injected_signal) in [
        #[cfg(feature = "lang-html")]
        (
            "html",
            "active.html",
            "<div x-data=\"{}\"></div>",
            Some("x-data"),
        ),
        #[cfg(feature = "lang-html")]
        ("html", "plain.html", "<div>plain</div>", None),
        #[cfg(feature = "lang-python")]
        (
            "python",
            "app.py",
            "def build(x: int) -> int:\n    return x\n",
            None,
        ),
        #[cfg(feature = "lang-go")]
        (
            "go",
            "pkg/util.go",
            "package pkg\nfunc Alpha() int { return 1 }\n",
            None,
        ),
    ] {
        let first = ExtractorHarness::for_lang(lang)
            .at_path(path)
            .extract(source);
        let second = ExtractorHarness::for_lang(lang)
            .at_path(path)
            .extract(source);
        let first_keys: Vec<_> = first
            .nodes
            .iter()
            .map(|n| (&n.id, &n.kind, &n.qualname, n.line))
            .collect();
        let second_keys: Vec<_> = second
            .nodes
            .iter()
            .map(|n| (&n.id, &n.kind, &n.qualname, n.line))
            .collect();
        assert_eq!(first_keys, second_keys, "{path}");
        if let Some(attr) = injected_signal {
            assert!(
                first.activation_signals.syntax_attributes.contains(attr),
                "{path} expected collected activation signal `{attr}` in {:?}",
                first.activation_signals.syntax_attributes
            );
        } else {
            assert!(first.activation_signals.is_empty(), "{path}");
        }
        let expected_signals = first.activation_signals.clone();
        let mut encoded = Vec::new();
        TypedFacts::from_public(first).encode_with_string_table(&mut encoded);
        let mut cursor = 0;
        let decoded = TypedFacts::decode_with_string_table(&encoded, &mut cursor)
            .expect("decode typed facts")
            .into_public();
        assert_eq!(decoded.activation_signals, expected_signals, "{path}");
    }
}

#[test]
#[cfg(all(
    feature = "lang-rust",
    feature = "lang-python",
    feature = "lang-typescript"
))]
fn mutation_references_cover_every_write_shape_per_language() {
    use crate::languages::harness::ExtractorHarness;

    // (language, path, source, expected (writer, mutated member path)); reads and locals stay absent.
    let cases = [
        (
            "rust",
            "lib.rs",
            "struct Acc { balance: i64, name: String, opt: Option<i64>, items: Vec<i64>, cell: std::cell::Cell<i64> }\n\
             impl Acc { fn deposit(&mut self, n: i64) { self.balance += n; self.items.push(n); } }\n\
             fn plain(a: &mut Acc) { a.balance = 1; }\n\
             fn compound(a: &mut Acc) { a.balance += 1; }\n\
             fn borrow(a: &mut Acc) { let r = &mut a.balance; *r += 1; }\n\
             fn indexed(a: &mut Acc) { a.items[0] = 1; }\n\
             fn method(a: &mut Acc) { a.items.push(2); }\n\
             fn interior(a: &Acc) { a.cell.set(3); }\n\
             fn take(a: &mut Acc) { a.opt.take(); }\n\
             fn read(a: &Acc) -> bool { a.name.replace('x', 'y').is_empty() && a.items.contains(&a.balance) && a.items.len() > 0 }\n\
             fn nested(a: &mut Acc, i: usize) { a.items[i].name = 1; a.foo\n    .bar = 1; }\n\
             fn deref(a: &mut Acc) { *a.slot = 1; }\n\
             fn turbofish(a: &mut Acc) { a.items.push::<i64>(2); }\n\
             fn reborrow(a: &mut Acc) { let _ = (a.items.iter_mut(), a.opt.as_mut(), a.map.entry(1), a.map.get_mut(&1)); }\n\
             fn stored(a: &mut Acc) { *a.map.get_mut(&1).unwrap() = 5; for x in a.v.iter_mut() { *x = 2; } a.m.entry(1).or_insert(2); }\n\
             fn shadowed(a: &mut Acc) { let a = Acc::new(); a.balance = 1; }\n\
             fn scoped(a: &mut Acc, o: Option<Acc>) { a.cell.set(1); if let Some(mut a) = o { a.balance = 2; } match o { Some(a) => a.balance = 3, None => {} } }\n\
             fn local(mut n: i64) { n += 1; let mut v = vec![1]; v.push(2); }\n",
            &[
                ("borrow", "a.balance"),
                ("compound", "a.balance"),
                ("deposit", "self.balance"),
                ("deposit", "self.items"),
                ("deref", "a.slot"),
                ("indexed", "a.items"),
                ("interior", "a.cell"),
                ("method", "a.items"),
                ("nested", "a.foo.bar"),
                ("nested", "a.items.[].name"),
                ("plain", "a.balance"),
                ("scoped", "a.cell"),
                ("stored", "a.m"),
                ("stored", "a.map"),
                ("stored", "a.v"),
                ("take", "a.opt"),
                ("turbofish", "a.items"),
            ][..],
        ),
        (
            "python",
            "acc.py",
            "class Acc:\n    balance = 0\n    def deposit(self, n):\n        self.balance += n\n        self.items.append(n)\n\
             def plain(a):\n    a.balance = 1\n\
             def compound(a):\n    a.balance += 1\n\
             def indexed(a):\n    a.items[0] = 1\n\
             def method(a):\n    a.items.append(2)\n\
             def annotated(a):\n    a.balance: int\n\
             def annotated_value(a):\n    a.balance: int = 1\n\
             def nested(a):\n    a.items[0].name = 1\n\
             def read(a):\n    return a.balance + len(a.items)\n\
             def local(n):\n    n += 1\n    v = [1]\n    v.append(2)\n",
            &[
                ("annotated_value", "a.balance"),
                ("compound", "a.balance"),
                ("deposit", "self.balance"),
                ("deposit", "self.items"),
                ("indexed", "a.items"),
                ("method", "a.items"),
                ("nested", "a.items.[].name"),
                ("plain", "a.balance"),
            ][..],
        ),
        (
            "typescript",
            "acc.ts",
            "class Acc { balance = 0; items: number[] = [];\n  deposit(n: number) { this.balance += n; this.items.push(n); } }\n\
             function plain(a: Acc) { a.balance = 1; }\n\
             function compound(a: Acc) { a.balance += 1; }\n\
             function indexed(a: Acc) { a.items[0] = 1; }\n\
             function method(a: Acc) { a.items.push(2); }\n\
             function del(a: Acc) { delete a.balance; }\n\
             function read(a: Acc) { return a.balance + a.items.length + (!a.balance ? -a.balance : 0); }\n\
             function local(n: number) { n += 1; const v = [1]; v.push(2); }\n",
            &[
                ("compound", "a.balance"),
                ("del", "a.balance"),
                ("deposit", "this.balance"),
                ("deposit", "this.items"),
                ("indexed", "a.items"),
                ("method", "a.items"),
                ("plain", "a.balance"),
            ][..],
        ),
    ];
    for (lang, path, source, expected) in cases {
        let facts = ExtractorHarness::for_lang(lang)
            .at_path(path)
            .extract(source);
        let mut actual: Vec<(String, String)> = facts
            .references
            .iter()
            .filter(|r| r.kind == "mutates")
            .filter_map(|r| {
                let owner = facts.nodes.iter().find(|n| n.id == r.source)?;
                (owner.name != "Acc").then(|| (owner.name.clone(), r.expression.clone()))
            })
            .collect();
        actual.sort();
        actual.dedup();
        let expected: Vec<(String, String)> = expected
            .iter()
            .map(|(w, e)| ((*w).to_owned(), (*e).to_owned()))
            .collect();
        assert_eq!(actual, expected, "{lang}: mutates references");
    }
}
