//! AC-5 contract matrix: lexical type-only scoping, runtime import cycles, lazy exports, and
//! declarative web links, proven over one persisted workspace.

use crate::common::Workspace;

const FILES: &[(&str, &str)] = &[
    ("pkg/__init__.py", ""),
    ("pkg/model.py", "class T:\n    def run(self): pass\nclass U:\n    def run(self): pass\n"),
    ("pkg/shadow.py", "from typing import TYPE_CHECKING\nif TYPE_CHECKING:\n    from pkg.model import T\nelse:\n    from pkg.model import T\nif TYPE_CHECKING:\n    from pkg.model import U\ndef f():\n    T().run()\ndef g():\n    from pkg.model import U\n    U().run()\ndef bad():\n    U().run()\n"),
    ("pkg/typed_a.py", "from typing import TYPE_CHECKING\nif TYPE_CHECKING:\n    from pkg.typed_b import B\nclass A: pass\n"),
    ("pkg/typed_b.py", "from pkg.typed_a import A\nclass B: pass\n"),
    ("pkg/local_a.py", "class C: pass\ndef f():\n    from pkg.local_b import D\n"),
    ("pkg/local_b.py", "from pkg.local_a import C, f\nclass D: pass\n"),
    ("pkg/loop_a.py", "from pkg.loop_b import F\nclass E: pass\n"),
    ("pkg/loop_b.py", "from pkg.loop_a import E\nclass F: pass\n"),
    ("lazy/__init__.py", "def __getattr__(name: str) -> object:\n    if name in {\"Widget\"}:\n        from lazy_impl import widget\n        return getattr(widget, name)\n    msg = f\"no {name!r}\"\n    raise AttributeError(msg)\n"),
    ("lazy_impl/__init__.py", ""),
    ("lazy_impl/widget.py", "class Widget: pass\n"),
    ("use_lazy.py", "from lazy import Widget\nWidget()\n"),
    ("schema.json", "{\"$defs\": {\"Foo\": {}, \"a/b\": {}}, \"components\": {\"schemas\": {\"Bar\": {}}},\n \"x\": {\"$ref\": \"#/$defs/Foo\"}, \"y\": {\"$ref\": \"#/components/schemas/Bar\"},\n \"z\": {\"$ref\": \"#/$defs/a~1b\"}, \"m\": {\"$ref\": \"#/$defs/Missing\"}}\n"),
    ("api.yaml", "components:\n  schemas:\n    Pet:\n      type: object\npaths:\n  schema:\n    $ref: '#/components/schemas/Pet'\n"),
    ("css/tokens.css", ":root { --brand: red; }\n"),
    ("css/button.css", ".b { color: var(--brand); margin: var(--own); gap: var(--absent); }\n:root { --own: 1; }\n"),
    ("css/bundle.css", "@import \"tokens.css\";\n@import \"button.css\";\n"),
    ("web/page.html", "<script src=\"a.js\"></script>\n<script src=\"b.js\"></script>\n<script>function inline_global() {}\nconst cfg = { run() {}, go() { this.run(); } };</script>\n<script type=\"module\">function module_only() {}</script>\n<button hx-get=\"/items/{{ item.id }}\">x</button>\n{% include \"./parts/card.html\" %}\n"),
    ("web/parts/card.html", "{% include \"../page.html\" %}\n"),
    ("web/a.js", "function shared() {}\n"),
    ("web/b.js", "shared(); inline_global(); module_only();\n"),
    // A runtime import after a type-only one keeps the cycle, in either language.
    ("pkg/rt_a.py", "from typing import TYPE_CHECKING\nif TYPE_CHECKING:\n    from pkg.rt_b import N\nelse:\n    from pkg.rt_b import N\nclass M: pass\n"),
    ("pkg/rt_b.py", "from pkg.rt_a import M\nclass N: pass\n"),
    ("pkg/ts/a.ts", "import type { B } from \"./b\";\nimport { mk } from \"./b\";\nexport class A {}\n"),
    ("pkg/ts/b.ts", "import { A } from \"./a\";\nexport interface B {}\nexport function mk() {}\n"),
    ("web/g.js", "const ns = { go() {} };\nconst m = { go() { this.stop();\n  [1].forEach(() => this.stop()); }, stop: function () {} };\nconst s = { ...base, go() { this.stop(); }, stop() {} };\nconst n = { stop() {}, run() { [1].forEach(function () { this.stop(); }); } };\nconst w = { go() { this.stop();\n  this.keep(); }, stop() {}, keep() {} };\nm.version = 2;\nfunction patch() { w.stop = other; }\n"),
    ("web/alpine.html", "<script src=\"a.js\"></script>\n<script src=\"g.js\"></script>\n<div x-data=\"{ toggle() {} }\">\n<button @click=\"toggle()\">a</button><button x-on:click=\"shared()\">b</button>\n</div>\n<button onclick=\"ns.go()\">c</button>\n<script>shared(); ns.go();</script>\n<script type=\"module\">shared();</script>\n<button onclick=\"w.stop(); w.keep()\">d</button>\n"),
    ("jin/pyproject.toml", "[project]\nname = \"j\"\nversion = \"0\"\ndependencies = [\"jinja2\"]\n"),
    ("jin/app.py", "import os\nfrom jinja2 import Environment, FileSystemLoader\nenv = Environment(loader=FileSystemLoader(os.path.join(os.path.dirname(__file__), \"templates\")))\n"),
    ("jin/templates/nested/n.html", "{% include './partials/card.html' %}\n{{ rows|selectattr('a') }}\n"),
    ("jin/templates/partials/card.html", "x\n"),
    ("package.json", "{\"dependencies\": {\"alpinejs\": \"^3\"}}\n"),
];

#[cfg(all(
    feature = "lang-python",
    feature = "lang-html",
    feature = "lang-css",
    feature = "lang-json",
    feature = "lang-yaml",
    feature = "lang-typescript"
))]
#[test]
fn lexical_type_only_scopes_and_declarative_web_links() {
    let workspace = Workspace::with_files(FILES);
    workspace.build();
    let conn = workspace.open();

    let mut statement = conn
        .prepare(
            "SELECT rc.status, r.name FROM resolution_coverage rc \
             JOIN path_dictionary p USING(path_id) \
             JOIN coverage_expressions e USING(expression_id) \
             JOIN coverage_reasons r USING(reason_id) \
             WHERE p.path=?1 AND rc.line=?2 AND e.expression=?3",
        )
        .unwrap();
    for (path, line, expression, status, reason) in [
        // A runtime `else:` or function-local import shadows the type-only binding.
        ("pkg/shadow.py", 9, "T", "resolved", "unclassified"),
        ("pkg/shadow.py", 12, "U", "resolved", "unclassified"),
        ("pkg/shadow.py", 14, "U", "unresolved", "type_only_import"),
        ("use_lazy.py", 2, "Widget", "resolved", "unclassified"),
        ("schema.json", 2, "$defs.Foo", "resolved", "unclassified"),
        (
            "schema.json",
            2,
            "components.schemas.Bar",
            "resolved",
            "unclassified",
        ),
        ("schema.json", 3, "$defs.a/b", "resolved", "unclassified"),
        (
            "schema.json",
            3,
            "$defs.Missing",
            "unresolved",
            "no_lexical_candidate",
        ),
        (
            "api.yaml",
            7,
            "components.schemas.Pet",
            "resolved",
            "unclassified",
        ),
        ("css/button.css", 1, "--brand", "resolved", "unclassified"),
        ("css/button.css", 1, "--own", "resolved", "unclassified"),
        (
            "css/button.css",
            1,
            "--absent",
            "unresolved",
            "no_lexical_candidate",
        ),
        ("web/page.html", 4, "this.run", "resolved", "unclassified"),
        (
            "web/page.html",
            6,
            "GET /items/{{ item.id }}",
            "unresolved",
            "dynamic_callee",
        ),
        ("web/b.js", 1, "shared", "resolved", "unclassified"),
        ("web/b.js", 1, "inline_global", "resolved", "unclassified"),
        // ES module declarations never enter the page's global scope.
        (
            "web/b.js",
            1,
            "module_only",
            "unresolved",
            "no_lexical_candidate",
        ),
        // `this.<member>` of a literal binds whatever the member's value form.
        ("web/g.js", 2, "this.stop", "resolved", "unclassified"),
        ("web/g.js", 3, "this.stop", "resolved", "unclassified"),
        (
            "web/g.js",
            4,
            "this.stop",
            "unresolved",
            "no_lexical_candidate",
        ),
        (
            "web/g.js",
            5,
            "this.stop",
            "unresolved",
            "no_lexical_candidate",
        ),
        // Only a write that can replace the member itself unbinds it, here and across the page.
        (
            "web/g.js",
            6,
            "this.stop",
            "unresolved",
            "no_lexical_candidate",
        ),
        ("web/g.js", 7, "this.keep", "resolved", "unclassified"),
        (
            "web/alpine.html",
            9,
            "w.stop",
            "unresolved",
            "no_lexical_candidate",
        ),
        ("web/alpine.html", 9, "w.keep", "resolved", "unclassified"),
        // All classic code of a page sees its scripts' globals; `x-data` members bind handlers.
        ("web/alpine.html", 4, "toggle", "resolved", "unclassified"),
        ("web/alpine.html", 4, "shared", "resolved", "unclassified"),
        ("web/alpine.html", 6, "ns.go", "resolved", "unclassified"),
        ("web/alpine.html", 7, "shared", "resolved", "unclassified"),
        ("web/alpine.html", 7, "ns.go", "resolved", "unclassified"),
        (
            "web/alpine.html",
            8,
            "shared",
            "unresolved",
            "no_lexical_candidate",
        ),
        (
            "jin/templates/nested/n.html",
            2,
            "template.filter.selectattr",
            "external",
            "language_builtin",
        ),
    ] {
        let rows = statement
            .query_map((path, line, expression), |row| {
                Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?))
            })
            .unwrap()
            .collect::<rusqlite::Result<Vec<_>>>()
            .unwrap();
        assert_eq!(
            rows,
            [(status.to_owned(), reason.to_owned())],
            "{path}:{line} {expression}"
        );
    }

    for (source, target) in [
        ("web/page.html", "web/parts/card.html"),
        ("web/parts/card.html", "web/page.html"),
        // Jinja resolves `./` from the loader root, not from the including template.
        (
            "jin/templates/nested/n.html",
            "jin/templates/partials/card.html",
        ),
    ] {
        let includes: i64 = conn
            .query_row(
                "SELECT count(*) FROM edges e JOIN nodes s ON s.node_hash=e.src_hash \
                 JOIN nodes d ON d.node_hash=e.dst_hash WHERE e.kind='includes' \
                 AND s.id='module:'||?1 AND d.id='module:'||?2",
                [source, target],
                |row| row.get(0),
            )
            .unwrap();
        assert_eq!(includes, 1, "{source} includes {target}");
    }

    let options = acdd_core::response::QueryOptions::resolve(
        &acdd_core::response::ResponsePolicy::default(),
        None,
        0,
        None,
        None,
    )
    .unwrap();
    let cycles = crate::common::analyze_summary(&conn, "pkg", Some(true), &options).unwrap();
    // Genuine runtime cycles remain; type-only and function-local imports add none.
    let cycles = &cycles["cycles"];
    assert_eq!(cycles["total"], 3, "{cycles}");
}

#[cfg(all(
    feature = "lang-html",
    feature = "lang-css",
    feature = "lang-typescript"
))]
#[test]
fn page_and_bundle_globals_relink_on_delta_as_on_a_cold_build() {
    const PAGE: &str = "<script src=\"a.js\"></script>\n<script src=\"b.js\"></script>\n";
    const BUNDLE: &str = "@import \"tokens.css\";\n@import \"button.css\";\n";
    let workspace = Workspace::with_files(&[
        ("web/page.html", PAGE),
        ("web/a.js", "function shared() {}\n"),
        ("web/b.js", "shared();\n"),
        ("css/tokens.css", ":root { --brand: red; }\n"),
        ("css/button.css", ".b { color: var(--brand); }\n"),
        ("css/bundle.css", BUNDLE),
    ]);
    workspace.build();
    let coverage = |database: &std::path::Path| {
        let conn = acdd_code::store::reader::open(database, workspace.root()).unwrap();
        let mut statement = conn
            .prepare(
                "SELECT p.path, rc.line, e.expression, rc.status FROM resolution_coverage rc \
                 JOIN path_dictionary p USING(path_id) \
                 JOIN coverage_expressions e USING(expression_id) ORDER BY 1,2,3,4",
            )
            .unwrap();
        statement
            .query_map([], |row| {
                Ok((
                    row.get::<_, String>(0)?,
                    row.get::<_, i64>(1)?,
                    row.get::<_, String>(2)?,
                    row.get::<_, String>(3)?,
                ))
            })
            .unwrap()
            .collect::<rusqlite::Result<Vec<_>>>()
            .unwrap()
    };
    for (path, content) in [
        ("web/page.html", "<script src=\"b.js\"></script>\n"),
        ("web/page.html", PAGE),
        ("web/b.js", "shared(); shared();\n"),
        ("css/bundle.css", "@import \"button.css\";\n"),
        ("css/bundle.css", BUNDLE),
    ] {
        workspace.write(path, content);
        workspace.delta(&[path]);
        let cold = workspace.path(".acdd/cold.sqlite");
        crate::common::remove_file_if_exists(&cold);
        workspace.build_to(&cold);
        assert_eq!(
            coverage(&workspace.db()),
            coverage(&cold),
            "{path}: {content}"
        );
    }
}
