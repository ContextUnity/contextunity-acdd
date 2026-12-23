#![cfg(any(
    feature = "lang-python",
    feature = "lang-rust",
    feature = "lang-typescript"
))]

use acdd_index::ast;
use acdd_index::models::{Facts, Graph};
use std::collections::BTreeMap;

#[cfg(any(feature = "lang-python", feature = "lang-typescript"))]
#[path = "persistence.rs"]
mod persistence;

fn linked(files: &[(&str, &str, &str)]) -> (BTreeMap<String, Facts>, Graph) {
    let facts: BTreeMap<_, _> = files
        .iter()
        .map(|(path, language, source)| {
            (
                (*path).to_owned(),
                ast::extract(path, language, source).unwrap(),
            )
        })
        .collect();
    let graph = crate::common::link_facts(&facts);
    (facts, graph)
}

fn call<'a>(graph: &'a Graph, expression: &str) -> &'a acdd_index::models::types::Coverage {
    graph
        .coverage
        .iter()
        .find(|coverage| coverage.expression == expression)
        .unwrap()
}

#[cfg(all(
    feature = "lang-go",
    feature = "lang-java",
    feature = "lang-kotlin",
    feature = "lang-csharp",
    feature = "lang-cpp",
    feature = "lang-php",
    feature = "lang-ruby"
))]
#[test]
fn tier_two_profiles_resolve_declared_class_methods() {
    let cases = [
        (
            "go",
            "service.go",
            "package service\ntype Worker struct {}\nfunc (w *Worker) Run() {}\nfunc Call(w Worker) { w.Run() }\n",
            "w.Run",
        ),
        (
            "java",
            "Service.java",
            "class Worker { void run() {} } class Service { void call(Worker w) { w.run(); } }",
            "w.run",
        ),
        (
            "kotlin",
            "Service.kt",
            "class Worker {\n    fun run() {}\n}\nfun call(w: Worker) { w.run() }\n",
            "w.run",
        ),
        (
            "csharp",
            "Service.cs",
            "class Worker { void Run() {} } class Service { void Call(Worker w) { w.Run(); } }",
            "w.Run",
        ),
        (
            "cpp",
            "service.cpp",
            "class Worker {\npublic:\n    void run() {}\n};\nvoid call(Worker w) { w.run(); }\n",
            "w.run",
        ),
        (
            "php",
            "service.php",
            "<?php class Worker { public function run() {} } function call(Worker $w) { $w->run(); }",
            "$w.run",
        ),
        (
            "ruby",
            "service.rb",
            "class Worker\n  def run; end\n  def call; self.run; end\nend\n",
            "self.run",
        ),
    ];
    for (language, path, source, expression) in cases {
        let (_, graph) = linked(&[(path, language, source)]);
        let coverage = graph
            .coverage
            .iter()
            .find(|coverage| coverage.expression == expression)
            .unwrap_or_else(|| panic!("{language}: missing `{expression}` coverage: {graph:#?}"));
        assert_eq!(coverage.status, "resolved", "{language}: {graph:#?}");
    }
}

#[cfg(feature = "lang-java")]
#[test]
fn tier_two_inheritance_resolves_base_in_another_file() {
    let (facts, graph) = linked(&[
        ("Base.java", "java", "class Base { void run() {} }"),
        (
            "Child.java",
            "java",
            "class Child extends Base { void call(Child c) { c.run(); } }",
        ),
    ]);
    assert_inferred(&facts, &graph, "c.run", "run");

    let (facts, graph) = linked(&[
        ("[one]/Base.java", "java", "class Base { void run() {} }"),
        (
            "[one]/Child.java",
            "java",
            "class Child extends Base { void call(Child c) { c.run(); } }",
        ),
        ("[two]/Base.java", "java", "class Base { void run() {} }"),
    ]);
    let target = facts["[one]/Base.java"]
        .nodes
        .iter()
        .find(|node| node.name == "run")
        .unwrap();
    assert!(graph
        .edges
        .iter()
        .any(|edge| edge.dst == target.id && edge.evidence == "c.run"));

    let (_, graph) = linked(&[
        ("Base.java", "java", "class Base { void run() {} }"),
        ("Other.java", "java", "class Base { void run() {} }"),
        (
            "Child.java",
            "java",
            "class Child extends Base { void call(Child c) { c.run(); } }",
        ),
    ]);
    assert_ne!(call(&graph, "c.run").status, "resolved");
}

fn assert_inferred(facts: &BTreeMap<String, Facts>, graph: &Graph, expression: &str, method: &str) {
    assert_eq!(
        call(graph, expression).status,
        "resolved",
        "{:?}\n{facts:#?}",
        call(graph, expression)
    );
    let target = facts
        .values()
        .flat_map(|facts| &facts.nodes)
        .find(|node| node.kind == acdd_index::models::tags::NodeKind::Method && node.name == method)
        .unwrap();
    assert!(graph.edges.iter().any(|edge| edge.kind == "calls"
        && edge.dst == target.id
        && edge.evidence == expression
        && edge.confidence == "inferred"));
}

#[cfg(feature = "lang-python")]
#[test]
fn typed_local_and_imported_receivers_resolve_actual_methods() {
    let (facts, graph) = linked(&[
        ("service.py", "python", "class Worker:\n    def get(self): return 1\n"),
        ("consumer.py", "python", "from service import Worker as Service\ndef run(client: Service): return client.get()\n"),
    ]);
    assert_inferred(&facts, &graph, "client.get", "get");
    let (facts, graph) = linked(&[("service.py", "python", "class Worker:\n    def get(self): return 1\ndef run(client: 'Worker'):\n    def nested(): return client.get()\n    return nested()\n")]);
    assert_inferred(&facts, &graph, "client.get", "get");
}

#[cfg(feature = "lang-python")]
#[test]
fn typed_external_receivers_retain_actual_import_provenance() {
    let (_, graph) = linked(&[("consumer.py", "python", "import pytest\nfrom unknown_vendor import Client as Service\ndef run(monkeypatch: pytest.MonkeyPatch, client: Service):\n    monkeypatch.setattr('name', 1)\n    return client.get()\n")]);
    assert_eq!(call(&graph, "monkeypatch.setattr").status, "external");
    assert_eq!(call(&graph, "monkeypatch.setattr").evidence, "pytest");
    assert_eq!(call(&graph, "client.get").status, "external");
    assert_eq!(call(&graph, "client.get").evidence, "unknown_vendor");
    assert!(!graph
        .edges
        .iter()
        .any(|edge| edge.evidence == "client.get" || edge.evidence == "monkeypatch.setattr"));
}

#[cfg(feature = "lang-python")]
#[test]
fn receiver_rebinding_shadowing_and_unspecified_types_stay_unresolved() {
    for (body, expected_status) in [
        ("def run(client: Worker, other):\n    client = other\n    return client.get()\n", "unresolved"),
        ("def run(client): return client.get()\n", "unresolved"),
        ("def run(client: Worker):\n    def nested(client): return client.get()\n    return nested(client)\n", "unresolved"),
        ("def run(client: Worker | Other): return client.get()\n", "unresolved"),
        ("def run(*client: Worker): return client.get()\n", "unresolved"),
        // In Python **client: Worker binds client as dict[str, Worker], so .get() is dict.get (external), never Worker.get.
        ("def run(**client: Worker): return client.get()\n", "external"),
        ("def outer(Worker):\n    def inner(client: Worker): return client.get()\n    return inner\n", "unresolved"),
    ] {
        let source = format!("class Worker:\n    def get(self): return 1\n{body}");
        let (_, graph) = linked(&[("service.py", "python", &source)]);
        assert_eq!(call(&graph, "client.get").status, expected_status, "{source}");
        assert!(!graph.edges.iter().any(|edge| edge.evidence == "client.get"), "{source}");
    }
}

#[cfg(feature = "lang-python")]
#[test]
fn ambiguous_receiver_type_never_selects_one_imported_class() {
    let (_, graph) = linked(&[
        ("first.py", "python", "class Worker:\n    def get(self): return 1\n"),
        ("second.py", "python", "class Worker:\n    def get(self): return 2\n"),
        ("consumer.py", "python", "from first import Worker as Service\nfrom second import Worker as Service\ndef run(client: Service): return client.get()\n"),
    ]);
    assert_eq!(call(&graph, "client.get").status, "ambiguous");
    assert!(!graph.edges.iter().any(|edge| edge.evidence == "client.get"));
}

#[cfg(feature = "lang-rust")]
#[test]
fn rust_reference_parameter_resolves_method_with_inferred_confidence() {
    let (facts, graph) = linked(&[(
        "service.rs",
        "rust",
        "struct Worker; impl Worker { fn get(&self) {} } fn run(client: &Worker) { client.get(); }",
    )]);
    assert_inferred(&facts, &graph, "client.get", "get");
}

#[cfg(feature = "lang-typescript")]
#[test]
fn typescript_parameter_resolves_method_with_inferred_confidence() {
    let (facts, graph) = linked(&[(
        "service.ts",
        "typescript",
        "class Worker { get() {} } function run(client: Worker) { client.get(); }",
    )]);
    assert_inferred(&facts, &graph, "client.get", "get");
}

#[cfg(feature = "lang-python")]
#[test]
fn local_annotation_bindings_override_external_imports() {
    let (facts, graph) = linked(&[("consumer.py", "python", "from unknown_vendor import Worker\nclass Worker:\n    def get(self): return 1\ndef run(client: Worker): return client.get()\n")]);
    assert_inferred(&facts, &graph, "client.get", "get");
    let (_, graph) = linked(&[("consumer.py", "python", "from unknown_vendor import Worker\ndef outer(Worker):\n    def run(client: Worker): return client.get()\n    return run\n")]);
    assert_eq!(call(&graph, "client.get").status, "external");
    assert_eq!(call(&graph, "client.get").evidence, "");
}

#[cfg(feature = "lang-python")]
#[test]
fn non_typing_vendor_any_name_retains_external_provenance() {
    let (_, graph) = linked(&[(
        "consumer.py",
        "python",
        "from unknown_vendor import Any\ndef run(client: Any): return client.get()\n",
    )]);
    assert_eq!(call(&graph, "client.get").status, "external");
}

#[cfg(feature = "lang-java")]
#[test]
fn tier2_java_inheritance_resolves_parent_method_with_inferred_confidence() {
    let (facts, graph) = linked(&[(
        "Worker.java",
        "java",
        "class Base { void get() {} }\nclass Child extends Base {}\nclass Runner { void run(Child client) { client.get(); } }\n",
    )]);
    assert_inferred(&facts, &graph, "client.get", "get");
}

#[cfg(all(feature = "lang-python", feature = "lang-typescript"))]
#[test]
fn value_namespaces_aliases_guards_and_converging_branches_resolve_without_guessing() {
    type Case<'a> = (
        &'a [(&'a str, &'a str, &'a str)],
        &'a [&'a str],
        &'a [&'a str],
    );
    let cases: [Case; 9] = [
        (
            &[
                ("api.ts", "typescript", "export const api = { load() {}, save: () => {}, inner: { deep() {} } };\n"),
                ("use.ts", "typescript", "import { api } from './api';\nexport function call() { api.load(); api.save(); api.deep(); }\n"),
            ],
            &["api.load", "api.save"],
            &["api.deep"],
        ),
        (
            &[
                ("ns.ts", "typescript", "declare const other: any;\nexport const spread = { load() {}, ...other };\nexport const after = { ...other, keep() {} };\nexport const written = { send() {} };\nwritten.send = other;\nexport const twice = { open() {}, open: other };\nexport const one = 1, second = { pull() {} };\nsecond.pull = other;\nexport const nested = { sub: { dip() {} } };\nexport const hidden = { veiled: { low() {} }, veiled: other };\nfunction bare() { veiled.low(); }\n"),
                ("use.ts", "typescript", "import { spread, after, written, twice, second, nested, hidden } from './ns';\nexport function call() { spread.load(); after.keep(); written.send(); twice.open(); second.pull(); nested.sub.dip(); hidden.veiled.low(); }\n"),
            ],
            &["after.keep", "nested.sub.dip"],
            &["spread.load", "written.send", "twice.open", "second.pull", "hidden.veiled.low", "veiled.low"],
        ),
        (
            &[(
                "narrow.ts",
                "typescript",
                "class Foo { run() {} }\nclass Bar { stop() {} halt() {} }\nfunction isFoo(v: unknown): v is Foo { return true; }\nconst h = new Bar();\nfunction outside() { h.halt(); if (isFoo(h)) { h.run(); } h.stop(); }\nfunction rebound(z: unknown) { if (isFoo(z)) { z = other(); z.run(); } }\nfunction parens(c: boolean) { const same = (c ? (new Foo()) : new Foo()); same.run(); }\n",
            )],
            &["h.halt", "h.run", "h.stop", "same.run"],
            &["z.run"],
        ),
        (
            &[(
                "generic.py",
                "python",
                "from typing import TypeGuard, TypeVar\nT = TypeVar('T')\nclass Foo:\n    def run(self): pass\n    def a(self): pass\n    def b(self): pass\nclass Bar:\n    def stop(self): pass\ndef is_foo(v) -> TypeGuard[Foo]: return True\nh = Bar()\ndef outside():\n    if is_foo(h):\n        h.run()\n    h.stop()\ndef create(cls: type[T]) -> T: return cls()\ndef ident(x: T) -> T: return x\ndef pair(x: T, y: T) -> T: return x\ndef rest(x: T, *more: T) -> T: return x\ndef pick(x: T, items: list[T]) -> T: return x\ndef orelse(x: T, y: T | None) -> T: return x\ndef count(x: T, n: int) -> T: return x\ndef use():\n    create(Foo).a()\n    made = ident(Foo())\n    made.b()\n    pair(Foo(), Bar()).run()\n    create(missing).run()\n    rest(Foo(), Bar()).run()\n    pick(Foo(), missing).run()\n    orelse(Foo(), Bar()).run()\n    count(Foo(), 1).a()\n",
            )],
            &["h.run", "h.stop", "create(Foo).a", "made.b", "count(Foo(), 1).a"],
            &["pair(Foo(), Bar()).run", "create(missing).run", "rest(Foo(), Bar()).run", "pick(Foo(), missing).run", "orelse(Foo(), Bar()).run"],
        ),
        (
            &[(
                "generic.ts",
                "typescript",
                "class Foo { a() {} b() {} c() {} }\nclass Bar {}\nfunction create<T>(make: new () => T): T { return new make(); }\nfunction ident<T>(x: T): T { return x; }\nfunction pair<T>(x: T, y: T): T { return x; }\nfunction rest<T>(x: T, ...more: T[]): T { return x; }\nfunction orelse<T>(x: T, y: T | null): T { return x; }\nfunction use() {\n  create(Foo).a();\n  const value = new Foo();\n  ident(value).b();\n  const made = create(Foo);\n  made.c();\n  pair(new Foo(), new Bar()).a();\n  rest(new Foo(), new Bar()).a();\n  orelse(new Foo(), new Bar()).a();\n}\n",
            )],
            &["create(Foo).a", "ident(value).b", "made.c"],
            &["pair(new Foo(), new Bar()).a", "rest(new Foo(), new Bar()).a", "orelse(new Foo(), new Bar()).a"],
        ),
        (
            &[(
                "guards.ts",
                "typescript",
                "class Foo { run() {} stop() {} }\nclass Bar { stop() {} }\ntype Handle = Foo;\nfunction isFoo(v: unknown): v is Foo { return true; }\nfunction alias(h: Handle) { h.run(); }\nfunction narrow(x: unknown) { if (isFoo(x)) { x.run(); } x.stop(); }\nfunction pick(c: boolean) { const same = c ? new Foo() : new Foo(); same.run(); const mixed = c ? new Foo() : new Bar(); mixed.stop(); }\n",
            )],
            &["h.run", "x.run", "same.run"],
            &["x.stop", "mixed.stop"],
        ),
        (
            &[(
                "guards.py",
                "python",
                "from typing import TypeAlias, TypeGuard\nclass Foo:\n    def run(self): pass\n    def stop(self): pass\n    def keep(self): pass\nclass Bar:\n    def stop(self): pass\nHandle: TypeAlias = Foo\ndef is_foo(v) -> TypeGuard[Foo]: return True\ndef plain(v) -> bool: return True\ndef alias(h: Handle):\n    h.run()\ndef narrow(x):\n    if is_foo(x):\n        x.run()\n    x.stop()\ndef fallback(w: Foo):\n    if plain(w):\n        w.keep()\ndef pick(c):\n    same = Foo() if c else Foo()\n    same.run()\n    mixed = Foo() if c else Bar()\n    mixed.stop()\n",
            )],
            &["h.run", "x.run", "w.keep", "same.run"],
            &["x.stop", "mixed.stop"],
        ),
        (
            &[
                ("lib/impl.js", "javascript", "export function hello() {}\n"),
                ("lib/index.js", "javascript", "export { hello as hi } from './impl';\n"),
                ("use.js", "javascript", "import { hi } from './lib';\nexport function call() { hi(); }\n"),
            ],
            &["hi"],
            &[],
        ),
        (
            &[(
                "alias.py",
                "python",
                "class Foo:\n    def run(self): pass\ndef make(): return Foo()\ndef call():\n    build = make\n    build().run()\n",
            )],
            &["build().run"],
            &[],
        ),
    ];
    for (files, resolved, open) in cases {
        let (_, graph) = linked(files);
        for expression in resolved {
            assert_eq!(
                call(&graph, expression).status,
                "resolved",
                "{expression}: {graph:#?}"
            );
        }
        for expression in open {
            assert_ne!(
                call(&graph, expression).status,
                "resolved",
                "{expression}: {graph:#?}"
            );
        }
    }
}

#[cfg(feature = "lang-python")]
#[path = "../../receivers/python/mod.rs"]
mod python;

#[cfg(feature = "lang-rust")]
#[path = "../../receivers/rust/mod.rs"]
mod rust;
