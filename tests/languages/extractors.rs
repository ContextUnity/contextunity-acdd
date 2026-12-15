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
            #[expect(
                clippy::let_underscore_must_use,
                reason = "thread-local storage is gone during thread teardown; those allocations are not counted"
            )]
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
             fn accessor(a: &mut Acc) { a.items.get_mut(0).unwrap().name = 9; }\n\
             fn alias(a: &mut Acc) { let d = a.items.get_mut(0).unwrap(); d.name = 9; }\n\
             fn element(a: &mut Acc) { for x in a.items.iter_mut() { x.name = 9; } }\n\
             fn entry_default(a: &mut Acc) { *a.counts.entry(1).or_default() += 1; }\n\
             fn rebound_loop(a: &mut Acc, l: &mut Acc) { for x in a.rows.iter_mut() { let x = &mut *l; x.rebound = 1; } }\n\
             fn enumerated(a: &mut Acc) { for (mut i, x) in a.pairs.iter_mut().enumerate() { i += 1; x.paired = 2; } }\n\
             fn user_or_insert(a: &Acc) { a.cache.or_insert(1); }\n\
             fn guard(a: &mut Acc, o: Option<Acc>) { a.cell.set(1); match o { Some(a) if { a.guarded.set(9); true } => { a.armed = 1; } _ => {} } a.after = 2; }\n\
             fn before_after(a: &mut Acc, o: Option<Acc>) { a.first = 1; if let Some(a) = o { a.hidden = 1; } a.last = 2; }\n\
             fn owned_copy(a: &mut Acc) { let mut local = a.row; local.name = 1; let mut moved = local; moved.name = 2; let r = a.rows.get_mut(0).unwrap(); let mut copied = *r; copied.name = 3; let mut paren = (*r); paren.name = 5; let mut nested = ((*r)); nested.name = 6; let mut blk = { *r }; blk.name = 7; for x in a.rows.iter_mut() { let mut c = *x; c.name = 4; } }\n\
             fn reassigned(a: &mut Acc) { let mut x = a.rows.first_mut().unwrap(); x.name = 1; let mut d = Row { name: 0 }; x = &mut d; x.name = 2; }\n\
             fn through(a: &mut Acc) { let v = a.items.get_mut(0).unwrap(); *v = 3; }\n\
             fn entry_alias(a: &mut Acc) { let e = a.counts.entry(1); e.or_insert(2); }\n\
             fn take_loop(a: &mut Acc) { for x in a.rows.iter_mut().take(1) { x.name = 1; } }\n\
             fn closure(a: &mut Acc, l: &Local) { let f = |a: &Local| a.cell.set(1); f(l); a.done = 1; }\n\
             fn block_assignment(a: &mut Acc) { a.first = 1; { let mut a = Acc::new(); a = Acc::new(); a.second = 2; } a.third = 3; }\n\
             fn enum_alias(a: &mut Acc) { let it = a.rows.iter_mut().enumerate(); for (_i, x) in it { x.name = 1; } }\n\
             fn enum_adapter(a: &mut Acc) { for (_i, x) in a.rows.iter_mut().enumerate().take(1) { x.name = 2; } }\n\
             fn through_static() { unsafe { SHARED.balance = 1; } }\n\
             fn delayed(a: &mut Acc) { a.first = 1; { let mut a: Acc; a = Acc::new(); a.second = 2; } a.third = 3; }\n\
             fn enum_take(a: &mut Acc) { let it = a.rows.iter_mut().enumerate(); let taken = it.take(1); for (i, x) in taken { let mut saved = i; let _ = &mut saved; x.name = 1; } }\n\
             fn enum_late(a: &mut Acc) { let it = a.rows.iter_mut(); let indexed = it.enumerate(); for (_i, x) in indexed { x.name = 1; } }\n\
             fn borrowed_alias(a: &mut Acc) { let r = &mut a.rows; let s = r; for x in s { x.name = 1; } }\n\
             fn while_let(a: &mut Acc, mut o: Option<Acc>) { while let Some(a) = o.take() { a.inner = 1; } a.outer = 2; }\n\
             fn labeled(a: &mut Acc, v: Vec<Acc>) { 'outer: for a in v { { a.inner = 1; } break 'outer; } a.outer = 2; }\n\
             fn arm(a: &mut Acc, o: Option<Acc>) { match o { Some(a) => { a.inner = 1; } None => { a.none = 1; } } }\n\
             fn let_else(a: &mut Acc, o: Option<Acc>) { a.first = 1; let Some(a) = o else { return; }; a.inner = 1; }\n\
             fn if_payload(a: &mut Acc) { if let Some(x) = a.rows.get_mut(0) { x.name = 1; } }\n\
             fn while_payload(a: &mut Acc) { while let Some(x) = a.rows.get_mut(0) { x.name = 1; break; } }\n\
             fn else_payload(a: &mut Acc) { let Some(x) = a.rows.get_mut(0) else { return }; x.name = 1; }\n\
             fn arm_payload(a: &mut Acc) { match a.rows.get_mut(0) { Some(x) if x.name > 0 => x.name = 1, _ => {} } }\n\
             fn moved_payload(a: &mut Acc) { let o = a.rows.last_mut(); if let Some(ref mut x) = o { x.name = 1; } }\n\
             fn nested_payload(a: &mut Acc) { if let Some(Wrap(x)) = a.wraps.get_mut(0) { x.name = 1; } if let Some((k, v)) = a.pairs.get_mut(0) { v.name = k; } }\n\
             fn popped(a: &mut Acc) { while let Some(mut x) = a.rows.pop() { x.name = 1; } if let Some(y) = a.rows.first() { y.name = 1; } }\n\
             fn closure_param(a: &mut Acc) { a.rows.iter_mut().for_each(|a| a.name = 1); a.done = 1; }\n\
             fn local(mut n: i64) { n += 1; let mut v = vec![1]; v.push(2); }\n",
            &[
                ("accessor", "a.items.[].name", 19),
                ("alias", "a.items.[].name", 20),
                ("before_after", "a.first", 27),
                ("before_after", "a.last", 27),
                // The `&mut` borrow and the store through its alias.
                ("borrow", "a.balance", 5),
                ("borrow", "a.balance", 5),
                ("block_assignment", "a.first", 34),
                ("block_assignment", "a.third", 34),
                ("closure", "a.done", 33),
                ("enum_adapter", "a.rows.[].name", 36),
                ("enum_alias", "a.rows.[].name", 35),
                ("through_static", "SHARED.balance", 37),
                ("compound", "a.balance", 4),
                ("deposit", "self.balance", 2),
                ("deposit", "self.items", 2),
                ("deref", "a.slot", 13),
                ("element", "a.items.[].name", 21),
                ("entry_alias", "a.counts", 31),
                // The `or_default` store and the compound write through its value.
                ("entry_default", "a.counts", 22),
                ("entry_default", "a.counts", 22),
                ("enumerated", "a.pairs.[].paired", 24),
                ("guard", "a.after", 26),
                ("guard", "a.cell", 26),
                ("indexed", "a.items", 6),
                ("interior", "a.cell", 8),
                ("method", "a.items", 7),
                ("nested", "a.foo.bar", 11),
                ("nested", "a.items.[].name", 11),
                // An owned value moved on, or a pointee copied out of an alias, aliases nothing.
                ("owned_copy", "local.name", 28),
                ("owned_copy", "moved.name", 28),
                ("owned_copy", "c.name", 28),
                ("owned_copy", "copied.name", 28),
                ("owned_copy", "paren.name", 28),
                ("owned_copy", "nested.name", 28),
                ("owned_copy", "blk.name", 28),
                ("plain", "a.balance", 3),
                ("reassigned", "a.rows.[].name", 29),
                ("reassigned", "d.name", 29),
                ("rebound_loop", "l.rebound", 23),
                ("scoped", "a.cell", 18),
                ("stored", "a.m", 16),
                ("stored", "a.map", 16),
                ("stored", "a.v", 16),
                ("take", "a.opt", 9),
                ("take_loop", "a.rows.[].name", 32),
                ("through", "a.items", 30),
                ("turbofish", "a.items", 14),
                ("delayed", "a.first", 38),
                ("delayed", "a.third", 38),
                ("enum_take", "a.rows.[].name", 39),
                ("enum_late", "a.rows.[].name", 40),
                // The `&mut` borrow and the element store through the reference it moves on.
                ("borrowed_alias", "a.rows", 41),
                ("borrowed_alias", "a.rows.[].name", 41),
                ("while_let", "a.outer", 42),
                ("labeled", "a.outer", 43),
                ("arm", "a.none", 44),
                ("let_else", "a.first", 45),
                // A payload pattern binds the element an accessor yields; nested and multi-name
                // patterns and owned values stay as spelled.
                ("if_payload", "a.rows.[].name", 46),
                ("while_payload", "a.rows.[].name", 47),
                ("else_payload", "a.rows.[].name", 48),
                ("arm_payload", "a.rows.[].name", 49),
                ("moved_payload", "a.rows.[].name", 50),
                ("nested_payload", "v.name", 51),
                ("nested_payload", "x.name", 51),
                ("popped", "a.rows", 52),
                ("popped", "x.name", 52),
                ("popped", "y.name", 52),
                ("closure_param", "a.done", 53),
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
             def alias(a):\n    d = a.items[0]\n    d.name = 1\n\
             def loop(a):\n    for x in a.items:\n        x.name = 1\n\
             def rebind(a):\n    a.first = 1\n    a = Other()\n    a.second = 2\n\
             def capture(a):\n    x = a\n    def inner(a):\n        x.first = 1\n\
             def annotation_only(a):\n    a: Other\n    a.first = 1\n\
             def with_shadow(a):\n    a.first = 1\n    with open() as a:\n        a.inner = 1\n    a.after = 2\n\
             def def_shadow(a):\n    a.first = 1\n    def a():\n        pass\n    a.second = 2\n\
             def class_shadow(a):\n    class a:\n        pass\n    a.second = 2\n\
             def walrus(a):\n    if (a := Other()):\n        a.second = 2\n\
             def class_body(a):\n    class C:\n        a = Other()\n    a.third = 3\n\
             def local(n):\n    n += 1\n    v = [1]\n    v.append(2)\n",
            &[
                ("alias", "a.items.[].name", 24),
                ("annotated_value", "a.balance", 17),
                ("annotation_only", "a.first", 38),
                ("compound", "a.balance", 9),
                ("deposit", "self.balance", 4),
                ("deposit", "self.items", 5),
                ("indexed", "a.items", 11),
                ("loop", "a.items.[].name", 27),
                ("method", "a.items", 13),
                ("nested", "a.items.[].name", 19),
                ("plain", "a.balance", 7),
                ("rebind", "a.first", 29),
                ("with_shadow", "a.first", 40),
                ("def_shadow", "a.first", 45),
                ("class_body", "a.third", 59),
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
             function alias(a: Acc) { const d = a.items[0]; d.name = 1; }\n\
             function loop(a: Acc) { for (const x of a.items) { x.name = 1; } }\n\
             function rebind(a: Acc) { a.first = 1; a = other(); a.second = 2; }\n\
             function block(a: Acc) { { const a = mk(); a.inner = 1; } a.outer = 2; }\n\
             function capture(a: Acc) { const x = a; return function inner(a: Other) { x.first = 1; }; }\n\
             function var_block(a: Acc) { a.first = 1; { var a = mk(); a.second = 2; } a.third = 3; }\n\
             function block_assignment(a: Acc) { a.first = 1; { let a = mk(); a = mk(); a.second = 2; } a.third = 3; }\n\
             function class_block(a: Acc) { { class a { static second = 0; } a.second = 1; } a.third = 2; }\n\
             function delayed(a: Acc) { a.first = 1; { let a: Other; a = mk(); a.second = 2; } a.third = 3; }\n\
             function for_shadow(a: Acc) { for (let a = mk(); a; ) { a.second = 2; } a.third = 3; }\n\
             function switch_shadow(a: Acc, k: number) { switch (k) { case 1: let a = mk(); a.second = 2; } a.third = 3; }\n\
             function fn_shadow(a: Acc) { { function a() {} a.second = 2; } a.third = 3; }\n\
             function abstract_shadow(a: Acc) { { abstract class a { static second = 0; } a.second = 1; } a.third = 2; }\n\
             function destructure(a: Acc, o: Other) { { const { a } = o; a.second = 2; } a.third = 3; }\n\
             function caught(a: Acc) { try { } catch (a) { a.second = 2; } a.third = 3; }\n\
             function concise(a: Acc) { const f = (a: Other) => a.second = 2; a.third = 3; }\n\
             function gen_expr(a: Acc) { const g = function* (a: Other) { a.second = 2; yield 1; }; a.third = 3; }\n\
             function gen_decl(a: Acc) { function* h(a: Other) { a.second = 2; } a.third = 3; }\n\
             function async_expr(a: Acc) { const k = async function (a: Other) { a.second = 2; }; a.third = 3; }\n\
             function obj_method(a: Acc) { const o = { m(a: Other) { a.second = 2; } }; a.third = 3; }\n\
             function setter(a: Acc) { class K { set v(a: Other) { a.second = 2; } } a.third = 3; }\n\
             function static_var(a: Acc) { class S { static { var a = mk(); a.second = 2; } } a.third = 3; }\n\
             function local(n: number) { n += 1; const v = [1]; v.push(2); }\n",
            &[
                ("alias", "a.items.[].name", 9),
                ("block", "a.outer", 12),
                ("compound", "a.balance", 4),
                ("del", "a.balance", 7),
                ("deposit", "this.balance", 2),
                ("deposit", "this.items", 2),
                ("indexed", "a.items", 5),
                ("loop", "a.items.[].name", 10),
                ("method", "a.items", 6),
                ("plain", "a.balance", 3),
                ("rebind", "a.first", 11),
                ("var_block", "a.first", 14),
                ("block_assignment", "a.first", 15),
                ("block_assignment", "a.third", 15),
                ("class_block", "a.third", 16),
                ("delayed", "a.first", 17),
                ("delayed", "a.third", 17),
                ("for_shadow", "a.third", 18),
                ("switch_shadow", "a.third", 19),
                ("fn_shadow", "a.third", 20),
                ("abstract_shadow", "a.third", 21),
                ("destructure", "a.third", 22),
                ("caught", "a.third", 23),
                ("concise", "a.third", 24),
                // The arrow writes through its own parameter.
                ("f", "a.second", 24),
                // Every callable form writes through its own parameter, never the outer one.
                ("gen_expr", "a.third", 25),
                ("g", "a.second", 25),
                ("gen_decl", "a.third", 26),
                ("h", "a.second", 26),
                ("async_expr", "a.third", 27),
                ("k", "a.second", 27),
                ("obj_method", "a.third", 28),
                ("m", "a.second", 28),
                ("setter", "a.third", 29),
                ("v", "a.second", 29),
                ("static_var", "a.third", 30),
            ][..],
        ),
        (
            "vue",
            "Acc.vue",
            "<script setup lang=\"ts\">\nfunction island(a: Acc) { const x = a.items[0]; x.name = 1; }\n</script>\n",
            &[("island", "a.items.[].name", 2)][..],
        ),
        (
            "html",
            "acc.html",
            "<script>\nfunction island(a) { const x = a.items[0]; x.name = 1; }\n</script>\n",
            &[("island", "a.items.[].name", 2)][..],
        ),
    ];
    // Predecessor trees on the same thread whose bindings (`SHARED`, `x`, `d`) span the probe's
    // byte offsets; the paddings are the historical windows that leaked across trees.
    let predecessors = [0, 104, 108, 112, 512].map(|pad| {
        format!(
            "pub fn one(wrong: &mut First) {{ let SHARED = wrong; let x = SHARED; let d = x; /*{}*/ }}\n",
            "0".repeat(pad)
        )
    });
    let mutates = |facts: &acdd_index::models::Facts| {
        let mut rows: Vec<(String, String, usize)> = facts
            .references
            .iter()
            .filter(|r| r.kind == "mutates")
            .filter_map(|r| {
                let owner = facts.nodes.iter().find(|n| n.id == r.source)?;
                (owner.name != "Acc").then(|| (owner.name.clone(), r.expression.clone(), r.line))
            })
            .collect();
        rows.sort();
        rows
    };
    for (lang, path, source, expected) in cases {
        let harness = ExtractorHarness::for_lang(lang).at_path(path);
        let isolated = mutates(&harness.extract(source));
        for predecessor in &predecessors {
            ExtractorHarness::for_lang("rust")
                .at_path("pre.rs")
                .extract(predecessor);
            assert_eq!(mutates(&harness.extract(source)), isolated, "{lang}: order");
        }
        let mut expected: Vec<(String, String, usize)> = expected
            .iter()
            .map(|&(w, e, line)| (w.to_owned(), e.to_owned(), line))
            .collect();
        expected.sort();
        assert_eq!(isolated, expected, "{lang}: mutates references");
    }
}
