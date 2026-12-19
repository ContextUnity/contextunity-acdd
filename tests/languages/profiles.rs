use crate::languages::harness::ExtractorHarness;
use crate::languages::PersistedWorkspaceHarness;
use acdd_index::ast;
use std::fs;

#[cfg(feature = "lang-typescript")]
mod legacy_hooks;

#[cfg(all(
    feature = "lang-python",
    feature = "lang-rust",
    feature = "lang-typescript"
))]
mod baseline;
#[cfg(all(feature = "lang-python", feature = "lang-rust"))]
mod cache;

fn persisted_graph(w: &PersistedWorkspaceHarness) -> Vec<Vec<String>> {
    let conn = w.open();
    [
        "SELECT id||'|'||qualname||'|'||details FROM nodes ORDER BY id",
        "SELECT (SELECT id FROM nodes WHERE node_hash=edge_occurrences.src_hash)||'|'||(SELECT id FROM nodes WHERE node_hash=edge_occurrences.dst_hash)||'|'||kind||'|'||(SELECT path FROM path_dictionary WHERE path_id=edge_occurrences.owner_id)||'|'||line||'|'||(SELECT evidence FROM coverage_evidence WHERE evidence_id=edge_occurrences.confidence_id) FROM edge_occurrences ORDER BY (SELECT path FROM path_dictionary WHERE path_id=edge_occurrences.owner_id),(SELECT id FROM nodes WHERE node_hash=edge_occurrences.src_hash),(SELECT id FROM nodes WHERE node_hash=edge_occurrences.dst_hash),kind,line",
        "SELECT (SELECT path FROM path_dictionary WHERE path_id=resolution_coverage.path_id)||'|'||line||'|'||(SELECT expression FROM coverage_expressions WHERE expression_id=resolution_coverage.expression_id)||'|'||status||'|'||(SELECT evidence FROM coverage_evidence WHERE evidence_id=resolution_coverage.evidence_id) FROM resolution_coverage ORDER BY (SELECT path FROM path_dictionary WHERE path_id=resolution_coverage.path_id),line,(SELECT expression FROM coverage_expressions WHERE expression_id=resolution_coverage.expression_id),status,(SELECT evidence FROM coverage_evidence WHERE evidence_id=resolution_coverage.evidence_id)",
    ].iter().map(|sql| {
        conn.prepare(sql).unwrap().query_map([], |r|r.get(0)).unwrap().collect::<Result<Vec<String>,_>>().unwrap()
    }).collect()
}

#[cfg(all(
    feature = "lang-python",
    feature = "lang-rust",
    feature = "lang-typescript",
    feature = "lang-go",
    feature = "lang-kotlin"
))]
mod call_site_facts;
mod tier2_parity;
#[cfg(all(
    feature = "lang-python",
    feature = "lang-rust",
    feature = "lang-typescript"
))]
mod type_reference_facts;
mod workspaces;

#[cfg(feature = "lang-rust")]
mod forwarding;

#[cfg(any(
    feature = "lang-python",
    feature = "lang-rust",
    feature = "lang-typescript"
))]
#[test]
fn module_conventions_are_language_specific() {
    for (path, language, expected) in [
        #[cfg(feature = "lang-python")]
        ("pkg/index.py", "python", "pkg.index"),
        #[cfg(feature = "lang-python")]
        ("pkg/mod.py", "python", "pkg.mod"),
        #[cfg(feature = "lang-python")]
        ("pkg/__init__.py", "python", "pkg"),
        #[cfg(feature = "lang-typescript")]
        ("pkg/index.ts", "typescript", "pkg"),
        #[cfg(feature = "lang-typescript")]
        ("pkg/mod.ts", "typescript", "pkg.mod"),
        #[cfg(feature = "lang-rust")]
        ("pkg/mod.rs", "rust", "pkg"),
        #[cfg(feature = "lang-rust")]
        ("pkg/index.rs", "rust", "pkg.index"),
    ] {
        let f = ExtractorHarness::for_lang(language)
            .at_path(path)
            .extract("");
        assert_eq!(f.nodes[0].qualname, expected, "{path}");
    }
}

mod imports;

#[test]
fn automatic_registry_has_unique_languages_and_extensions() {
    use acdd_index::languages;
    let profiles: Vec<_> = languages::profiles().collect();
    for profile in profiles {
        for extension in profile.extensions() {
            let path = format!("sample.{extension}");
            assert_eq!(
                languages::for_path(std::path::Path::new(&path))
                    .unwrap()
                    .id(),
                profile.id()
            );
            if profile.has_grammar() {
                profile.create_parser(&path).unwrap();
                // Compile and validate every declared node kind against this exact grammar (TS and TSX separately).
                let mut facts = acdd_index::models::Facts::default();
                ast::parse::parse_file(profile, &path, "", "sample", &mut facts).unwrap_or_else(
                    |err| {
                        panic!(
                            "profile '{}' grammar '{}' failed: {err}",
                            profile.id(),
                            path
                        )
                    },
                );
                if let Some(spec) = profile.syntax_grammar_spec() {
                    let grammar = profile.grammar(&path);
                    for (group, names) in [
                        ("pattern_wrappers", spec.pattern_wrappers),
                        ("expression_wrappers", spec.expression_wrappers),
                    ] {
                        for name in names {
                            let id = grammar.id_for_node_kind(name, true);
                            assert!(
                                grammar.node_kind_for_id(id) == Some(*name)
                                    && grammar.node_kind_is_named(id),
                                "profile '{}' ({path}) declares unknown {group} kind '{name}'",
                                profile.id()
                            );
                        }
                    }
                    for name in spec.pattern_wrappers {
                        assert!(
                            !spec.expression_wrappers.contains(name),
                            "profile '{}' duplicates '{name}' in pattern_wrappers and expression_wrappers",
                            profile.id()
                        );
                    }
                    // Also note: all other spec groups (metrics, bindings, logical_ops, callable_scopes)
                    // are validated fail-closed inside SyntaxGrammarSpec::compile() exercised by parse_file above.
                    if let Some(bindings) = spec.bindings {
                        for name in bindings.callable_scopes {
                            assert!(
                                spec.scopes.contains(name),
                                "profile '{}' callable_scopes kind '{name}' missing from scopes",
                                profile.id()
                            );
                        }
                    }
                }
            } else {
                assert!(profile.create_parser(&path).is_err());
            }
        }
    }

    // Languages without metrics/binding capability tables emit no complexity or fingerprint details.
    for (lang, path, src) in [
        ("json", "data.json", "{\"a\": 1}"),
        ("yaml", "cfg.yaml", "a: 1\n"),
    ] {
        if acdd_index::languages::by_id(lang).is_none() {
            continue;
        }
        let mut facts = ExtractorHarness::for_lang(lang).at_path(path).extract(src);
        assert!(
            facts.take_fingerprints().is_empty(),
            "{lang} without metrics table must emit no fingerprints"
        );
        for node in &facts.nodes {
            assert!(
                node.detail_get(acdd_index::models::details::NodeDetailKey::COGNITIVE_COMPLEXITY)
                    .is_none(),
                "{lang} without metrics table must emit no complexity on {}",
                node.id
            );
        }
    }

    // Bash restores base dd221198 metrics parity (complexity, nesting, statement skeletons).
    #[cfg(feature = "lang-bash")]
    {
        let mut facts = ExtractorHarness::for_lang("bash")
            .at_path("branch.sh")
            .extract("f() { if [ -n \"$1\" ] && [ -n \"$2\" ]; then for x in 1 2; do echo \"$x\"; done; elif [ -z \"$1\" ]; then echo empty; else echo other; fi; }\n");
        let f = facts.nodes.iter().find(|n| n.name == "f").expect("bash f");
        assert!(
            f.detail_get(acdd_index::models::details::NodeDetailKey::COGNITIVE_COMPLEXITY)
                .and_then(|v| v.as_u64())
                .unwrap_or(0)
                >= 4,
            "bash f must retain branching complexity: {f:?}"
        );
        assert!(
            !facts.take_fingerprints().is_empty(),
            "bash f must emit statement fingerprints"
        );
    }

    // Same grammar node-kind name ("function_definition") drives distinct emitted behavior across profiles:
    // Python tracks it via ModuleExportEnter (scopes module export/lazy tracking and emits LAZY_EXPORTS); C/C++ do not.
    #[cfg(all(feature = "lang-python", feature = "lang-c", feature = "lang-cpp"))]
    {
        let py_facts = ExtractorHarness::for_lang("python")
            .at_path("pkg/__init__.py")
            .extract("__all__ = ['ItemA', 'ItemB']\nimport importlib\ndef __getattr__(name):\n    if name in __all__:\n        return importlib.import_module(f'.{name}', __name__)\n    raise AttributeError(name)\n");
        let c_facts = ExtractorHarness::for_lang("c")
            .at_path("a.c")
            .extract("int c_fn(void) { int x = 1; return x; }\n");
        let cpp_facts = ExtractorHarness::for_lang("cpp")
            .at_path("a.cpp")
            .extract("int cpp_fn() { int x = 1; return x; }\n");
        let mod_has_lazy = |facts: &acdd_index::models::Facts| {
            facts
                .nodes
                .iter()
                .find(|n| n.kind == acdd_index::models::tags::NodeKind::Module)
                .and_then(|m| m.details.get("lazy_exports"))
                .and_then(|v| v.as_array())
                .is_some_and(|arr| arr.iter().any(|v| v["name"].as_str() == Some("ItemA")))
        };
        assert!(
            mod_has_lazy(&py_facts),
            "Python function_definition must participate in module export/lazy tracking"
        );
        assert!(
            !mod_has_lazy(&c_facts) && !mod_has_lazy(&cpp_facts),
            "C/C++ function_definition must not trigger Python module export/lazy tracking"
        );
        assert!(
            c_facts
                .nodes
                .iter()
                .find(|n| n.name == "c_fn")
                .expect("c_fn")
                .binding_names()
                .any(|b| b == "x")
                && cpp_facts
                    .nodes
                    .iter()
                    .find(|n| n.name == "cpp_fn")
                    .expect("cpp_fn")
                    .binding_names()
                    .any(|b| b == "x"),
            "C/C++ function_definition binds local x"
        );
    }

    // Go short_var_declaration and assignment-only expression_list bind identifiers,
    // and func_literal (in scopes + callable_scopes) isolates inner bindings.
    #[cfg(feature = "lang-go")]
    {
        let facts = ExtractorHarness::for_lang("go")
            .at_path("bindings.go")
            .extract("package p\nfunc f() {\n  x := 1\n  a, b = pair()\n  fn := func(inner int) { y := inner; _ = y }\n  _ = x; _ = a; _ = b; _ = fn\n}\n");
        let f = facts
            .nodes
            .iter()
            .find(|n| n.name == "f")
            .expect("function f");
        let bound: Vec<&str> = f.binding_names().collect();
        for expected in ["a", "b", "fn", "x"] {
            assert!(
                bound.contains(&expected),
                "Go function f missing binding '{expected}': {bound:?}"
            );
        }
        let rebound: Vec<&str> = f.rebinding_names().collect();
        for expected in ["a", "b", "x"] {
            assert!(
                rebound.contains(&expected),
                "Go function f missing rebinder '{expected}': {rebound:?}"
            );
        }
        assert!(
            !bound.contains(&"inner") && !bound.contains(&"y"),
            "Go func_literal must act as a callable binding boundary: {bound:?}"
        );
    }

    // PHP arrow_function (in scopes + callable_scopes) isolates inner parameters.
    #[cfg(feature = "lang-php")]
    {
        let facts = ExtractorHarness::for_lang("php")
            .at_path("arrow.php")
            .extract("<?php\nfunction outer() { $f = fn($inner) => $inner; }\n");
        let outer = facts
            .nodes
            .iter()
            .find(|n| n.name == "outer")
            .expect("PHP outer");
        let bound: Vec<&str> = outer.binding_names().collect();
        assert!(
            bound.contains(&"$f") && !bound.contains(&"$inner"),
            "PHP arrow_function must isolate $inner from outer bindings: {bound:?}"
        );
    }

    // Kotlin lambda_literal is not in scopes/callable_scopes and must not isolate inner bindings.
    // Tested at module scope because Kotlin function_declaration has no `body` field in tree-sitter-kotlin-0.3.8.
    #[cfg(feature = "lang-kotlin")]
    {
        let facts = ExtractorHarness::for_lang("kotlin")
            .at_path("lambda.kt")
            .extract("val f = { x: Int -> val y = x; y }\n");
        let module = facts
            .nodes
            .iter()
            .find(|n| n.kind == acdd_index::models::tags::NodeKind::Module)
            .expect("Kotlin module");
        let bound: Vec<&str> = module.binding_names().collect();
        assert!(
            bound.contains(&"f") && bound.contains(&"y"),
            "Kotlin lambda_literal must not act as a callable binding boundary: {bound:?}"
        );
    }

    // Restored baseline metrics parity (Java ternary, Kotlin do-while).
    #[cfg(feature = "lang-java")]
    {
        let facts = ExtractorHarness::for_lang("java")
            .at_path("Ternary.java")
            .extract("class T { int f(int x) { return x > 0 ? 1 : 0; } }\n");
        let f = facts.nodes.iter().find(|n| n.name == "f").expect("Java f");
        assert!(
            f.detail_get(acdd_index::models::details::NodeDetailKey::COGNITIVE_COMPLEXITY)
                .and_then(|v| v.as_u64())
                .unwrap_or(0)
                >= 1,
            "Java ternary_expression must contribute cognitive complexity: {f:?}"
        );
    }
    #[cfg(feature = "lang-kotlin")]
    {
        let facts = ExtractorHarness::for_lang("kotlin")
            .at_path("DoWhile.kt")
            .extract("fun f(x: Int) { var i = x; do { i -= 1 } while (i > 0) }\n");
        let f = facts
            .nodes
            .iter()
            .find(|n| n.name == "f")
            .expect("Kotlin f");
        assert!(
            f.detail_get(acdd_index::models::details::NodeDetailKey::COGNITIVE_COMPLEXITY)
                .and_then(|v| v.as_u64())
                .unwrap_or(0)
                >= 1,
            "Kotlin do_while_statement must contribute cognitive complexity: {f:?}"
        );
        // Kotlin when_expression is not a branch/nest in dd221198 base parity.
        let when_facts = ExtractorHarness::for_lang("kotlin")
            .at_path("When.kt")
            .extract("fun kw(alpha: Int): Int { return when (alpha) { 1 -> 2; else -> 3 } }\n");
        let kw = when_facts
            .nodes
            .iter()
            .find(|n| n.name == "kw")
            .expect("Kotlin kw");
        assert_eq!(
            kw.detail_get(acdd_index::models::details::NodeDetailKey::COGNITIVE_COMPLEXITY)
                .and_then(|v| v.as_u64()),
            None,
            "Kotlin when_expression must match base parity (0 complexity): {kw:?}"
        );
    }

    // C++ alternative logical tokens `and` / `or` increment cognitive complexity.
    #[cfg(feature = "lang-cpp")]
    {
        let facts = ExtractorHarness::for_lang("cpp")
            .at_path("logic.cpp")
            .extract("int f(int a, int b, int c) { return (a and b) or c; }\n");
        let f = facts.nodes.iter().find(|n| n.name == "f").expect("cpp f");
        assert!(
            f.detail_get(acdd_index::models::details::NodeDetailKey::COGNITIVE_COMPLEXITY)
                .and_then(|v| v.as_u64())
                .unwrap_or(0)
                >= 2,
            "C++ and/or tokens must contribute cognitive complexity: {f:?}"
        );
    }

    // Vue embedded script variants route through their exact TS/JS spec in both parse and AST search.
    #[cfg(feature = "lang-vue")]
    {
        let vue = acdd_index::languages::require("vue").unwrap();
        let deadline = || std::time::Instant::now() + std::time::Duration::from_secs(30);
        for (path, search_path, script, src) in [
            (
                "Comp.vue",
                "Comp.vue",
                "export function a(x: number): number { return x; }",
                "<script lang=\"ts\">export function a(x: number): number { return x; }</script>\n",
            ),
            (
                "Plain.vue",
                "Plain.js",
                "export function b() { return 2; }",
                "<script>export function b() { return 2; }</script>\n",
            ),
        ] {
            let mut facts = acdd_index::models::Facts::default();
            ast::parse::parse_file(vue, path, src, path, &mut facts)
                .unwrap_or_else(|e| panic!("Vue {path} failed: {e}"));
            assert!(
                facts.errors.is_empty(),
                "Vue {path} errors: {:?}",
                facts.errors
            );
            let hits = ast::search::PreparedAstMatcher::new("vue", script)
                .unwrap()
                .search_page(script, search_path, 0, 5, deadline())
                .unwrap()
                .items;
            assert!(!hits.is_empty(), "Vue AST search failed for {search_path}");
        }
        // Verify JS grammar branch (.js) is distinct from TS grammar branch (.vue) on search.
        let ts_only = "export interface Foo { a: number }";
        let ts_hits = ast::search::PreparedAstMatcher::new("vue", ts_only)
            .unwrap()
            .search_page(ts_only, "Comp.vue", 0, 5, deadline())
            .unwrap()
            .items;
        assert!(!ts_hits.is_empty(), "Vue TS branch must match interface");
        let js_err = ast::search::PreparedAstMatcher::new("vue", ts_only)
            .unwrap()
            .search_page(ts_only, "Plain.js", 0, 5, deadline())
            .map(|p| p.items)
            .expect_err("Vue JS branch (.js) must reject TS-only interface");
        assert!(
            js_err
                .to_string()
                .contains("AST pattern is unsupported for vue"),
            "unexpected Vue JS error: {js_err}"
        );
    }
}

#[cfg(any(
    feature = "lang-java",
    feature = "lang-csharp",
    feature = "lang-kotlin",
    feature = "lang-php",
    feature = "lang-ruby",
    feature = "lang-c",
    feature = "lang-cpp"
))]
mod popular;

fn count(conn: &rusqlite::Connection, sql: &str) -> i64 {
    conn.query_row(sql, [], |row| row.get(0)).unwrap()
}

#[test]
fn declarative_grammar_types_and_profile_linker_matrix() {
    use acdd_index::languages::{
        CallForm, DeclarationRole, ImportKind, SyntaxGrammarSpec, Visibility,
    };
    use acdd_index::models::tags::NodeKind;

    for (role, expected_kind) in [
        (DeclarationRole::Function, NodeKind::Function),
        (DeclarationRole::Method, NodeKind::Method),
        (DeclarationRole::Constructor, NodeKind::Constructor),
        (DeclarationRole::Class, NodeKind::Class),
        (DeclarationRole::Struct, NodeKind::Struct),
        (DeclarationRole::Enum, NodeKind::Enum),
        (DeclarationRole::Interface, NodeKind::Interface),
        (DeclarationRole::Trait, NodeKind::Trait),
        (DeclarationRole::Impl, NodeKind::Impl),
        (DeclarationRole::Module, NodeKind::Module),
        (DeclarationRole::Field, NodeKind::Field),
        (DeclarationRole::Property, NodeKind::Property),
        (DeclarationRole::Constant, NodeKind::Constant),
        (DeclarationRole::Variable, NodeKind::Variable),
        (DeclarationRole::Type, NodeKind::Type),
        (DeclarationRole::Namespace, NodeKind::Namespace),
        (DeclarationRole::Macro, NodeKind::Macro),
    ] {
        assert_eq!(role.node_kind(), expected_kind);
        assert_eq!(role.as_str(), expected_kind.as_str());
        assert_eq!(DeclarationRole::parse(role.as_str()), Some(role));
    }
    assert_eq!(DeclarationRole::parse("unknown_kind"), None);

    let spec = SyntaxGrammarSpec {
        declaration_roles: &[("fn_item", DeclarationRole::Function)],
        call_forms: &[("call", CallForm::Direct)],
        import_forms: &[("use", ImportKind::Static)],
        visibility_modifiers: &[("pub", Visibility::Public)],
        typed_bindings: &["let_declaration"],
        constructors: &["new_expr"],
        member_calls: &["method_call"],
        heritage: &["extends_clause"],
        conditionals: &["if_expr"],
        ..SyntaxGrammarSpec::DEFAULT
    };
    assert_eq!(spec.declaration_roles.len(), 1);
    assert_eq!(spec.call_forms[0].1, CallForm::Direct);
    assert_eq!(spec.import_forms[0].1, ImportKind::Static);
    assert_eq!(spec.visibility_modifiers[0].1, Visibility::Public);

    // W5 profile capability matrix: parser_slot, diagnostic_scope, inline_script_language, TypeExpr display.
    #[cfg(feature = "lang-typescript")]
    for (id, path, slot) in [
        ("typescript", "a.ts", "typescript"),
        ("typescript", "a.tsx", "typescript-tsx"),
        ("typescript", "a.js", "javascript"),
        ("typescript", "a.jsx", "javascript"),
        ("typescript", "a.mjs", "javascript"),
        ("typescript", "a.cjs", "javascript"),
        ("javascript", "a.js", "javascript"),
        #[cfg(feature = "lang-vue")]
        ("vue", "a.vue", "typescript"),
        #[cfg(feature = "lang-vue")]
        ("vue", "a.tsx", "typescript-tsx"),
        #[cfg(feature = "lang-vue")]
        ("vue", "a.mjs", "javascript"),
    ] {
        let profile = acdd_index::languages::require(id).unwrap();
        assert_eq!(profile.parser_slot(path), slot, "{id} {path}");
    }
    #[cfg(feature = "lang-html")]
    {
        let html = acdd_index::languages::require("html").unwrap();
        assert_eq!(html.inline_script_language(), Some("javascript"));
        assert!(html.diagnostic_scope().contains("HTML grammar"));
    }
    #[cfg(feature = "lang-vue")]
    assert!(acdd_index::languages::require("vue")
        .unwrap()
        .diagnostic_scope()
        .contains("embedded JavaScript/TypeScript"));
}

#[cfg(feature = "lang-go")]
#[test]
fn generic_linker_resolves_multi_file_module_prefix_and_external_alias() {
    let conn = crate::languages::harness::index_in_memory(&[
        ("go.mod", "module example.com/app\n\ngo 1.22\n"),
        ("pkg/a.go", "package pkg\n\nfunc Alpha() {}\n"),
        ("pkg/b.go", "package pkg\n\nfunc Beta() {}\n"),
        (
            "cmd/main.go",
            "package main\n\nimport (\n  \"example.com/app/pkg\"\n  ext \"github.com/ext/lib\"\n)\n\nfunc run() {\n  pkg.Alpha()\n  pkg.Beta()\n  ext.Ping()\n}\n",
        ),
    ]);

    let mut import_stmt = conn
        .prepare(
            "SELECT (SELECT id FROM nodes WHERE node_hash=edge_occurrences.dst_hash)
             FROM edge_occurrences
             WHERE (SELECT path FROM path_dictionary WHERE path_id=edge_occurrences.owner_id)='cmd/main.go'
               AND kind='imports'
             ORDER BY 1",
        )
        .unwrap();
    let imported: Vec<String> = import_stmt
        .query_map([], |row| row.get(0))
        .unwrap()
        .collect::<Result<_, _>>()
        .unwrap();
    assert_eq!(
        imported.len(),
        2,
        "prefixed Go multi-file package import must resolve both package files: {imported:?}"
    );
    assert!(imported.iter().any(|dst| dst.contains("pkg/a.go")));
    assert!(imported.iter().any(|dst| dst.contains("pkg/b.go")));

    let mut call_stmt = conn
        .prepare(
            "SELECT (SELECT id FROM nodes WHERE node_hash=edge_occurrences.dst_hash)
             FROM edge_occurrences
             WHERE (SELECT path FROM path_dictionary WHERE path_id=edge_occurrences.owner_id)='cmd/main.go'
               AND kind='calls'
             ORDER BY 1",
        )
        .unwrap();
    let calls: Vec<String> = call_stmt
        .query_map([], |row| row.get(0))
        .unwrap()
        .collect::<Result<_, _>>()
        .unwrap();
    assert!(
        calls
            .iter()
            .any(|dst| dst.contains("pkg/a.go") && dst.contains("Alpha")),
        "expected call to Alpha in pkg/a.go: {calls:?}"
    );
    assert!(
        calls
            .iter()
            .any(|dst| dst.contains("pkg/b.go") && dst.contains("Beta")),
        "expected call to Beta in pkg/b.go: {calls:?}"
    );

    let external_ping: i64 = count(
        &conn,
        "SELECT count(*) FROM resolution_coverage
         WHERE (SELECT path FROM path_dictionary WHERE path_id=resolution_coverage.path_id)='cmd/main.go'
           AND status='external'
           AND (SELECT expression FROM coverage_expressions WHERE expression_id=resolution_coverage.expression_id)='ext.Ping'",
    );
    assert_eq!(
        external_ping, 1,
        "external Go import alias calls must be classified as external"
    );

    #[cfg(feature = "lang-php")]
    {
        let php_conn = crate::languages::harness::index_in_memory(&[
            (
                "composer.json",
                "{\"autoload\":{\"psr-4\":{\"App\\\\\":\"src/\"}}}\n",
            ),
            ("src/Service/User.php", "<?php\nclass User {}\n"),
            ("public/index.php", "<?php\nuse App\\Service\\User;\n"),
        ]);
        let resolved: i64 = count(
            &php_conn,
            "SELECT count(*) FROM edge_occurrences
             WHERE (SELECT path FROM path_dictionary WHERE path_id=edge_occurrences.owner_id)='public/index.php'
               AND kind='imports'
               AND (SELECT id FROM nodes WHERE node_hash=edge_occurrences.dst_hash) LIKE '%src/Service/User.php%'",
        );
        assert!(
            resolved >= 1,
            "PSR-4 composer.json prefix must resolve src/Service/User.php"
        );
    }

    #[cfg(feature = "lang-csharp")]
    {
        let cs_conn = crate::languages::harness::index_in_memory(&[
            (
                "App.csproj",
                "<Project Sdk=\"Microsoft.NET.Sdk\"><PropertyGroup><RootNamespace>Acme.Core</RootNamespace></PropertyGroup></Project>\n",
            ),
            (
                "Billing.cs",
                "namespace Acme.Core.Billing { public class Invoice {} }\n",
            ),
            ("Program.cs", "using Acme.Core.Billing;\nclass Program {}\n"),
        ]);
        let resolved: i64 = count(
            &cs_conn,
            "SELECT count(*) FROM edge_occurrences
             WHERE (SELECT path FROM path_dictionary WHERE path_id=edge_occurrences.owner_id)='Program.cs'
               AND kind='imports'
               AND (SELECT id FROM nodes WHERE node_hash=edge_occurrences.dst_hash) LIKE '%Billing.cs%'",
        );
        assert!(
            resolved >= 1,
            ".csproj RootNamespace prefix must resolve Billing.cs"
        );
    }
}

#[cfg(feature = "lang-typescript")]
#[test]
fn file_activation_signals_persist_binary_v4_and_gate_link_time_implicit_receivers() {
    use acdd_index::languages::dependency_registry::{
        DependencyRegistry, ManifestSource, WorkspaceManifestSources,
    };
    use acdd_index::linker;
    use acdd_index::models::Facts;
    use acdd_index::typed_facts::{decode_facts, encode_facts, TypedFacts};
    use std::collections::BTreeMap;

    let manifest = "[[syntax_rules]]\nid = \"x-data-implicit\"\nlanguage = \"javascript\"\nactivation = [{ kind = \"syntax_attribute\", name = \"x-data\" }]\noperation = { kind = \"implicit_receivers\", names = [\"$el\"] }\n";
    let registry = DependencyRegistry::try_collect_from_sources([WorkspaceManifestSources {
        name: "",
        manifests: &[ManifestSource {
            path: ".acdd/frameworks/alpine-probe.toml",
            source: manifest,
        }],
    }])
    .unwrap();

    let js_source = "function onClick() {\n  $el();\n}\n";
    let mut active_facts = ExtractorHarness::for_lang("javascript")
        .at_path("active.js")
        .extract(js_source);
    active_facts
        .activation_signals
        .syntax_attributes
        .insert("x-data".into());
    let inactive_facts = ExtractorHarness::for_lang("javascript")
        .at_path("inactive.js")
        .extract(js_source);

    // Round-trip both files through the current binary local-facts codec encode_facts / decode_facts before linking.
    let active_blob = encode_facts(&TypedFacts::from_public(active_facts)).unwrap();
    let inactive_blob = encode_facts(&TypedFacts::from_public(inactive_facts)).unwrap();
    assert!(active_blob.starts_with(b"ACDD-LOCAL-FACTS\0\x07"));
    assert!(inactive_blob.starts_with(b"ACDD-LOCAL-FACTS\0\x07"));

    let mut facts_map: BTreeMap<String, Facts> = BTreeMap::new();
    facts_map.insert(
        "active.js".into(),
        decode_facts(&active_blob).unwrap().into_public(),
    );
    facts_map.insert(
        "inactive.js".into(),
        decode_facts(&inactive_blob).unwrap().into_public(),
    );

    let graph = linker::link_with_registry(&facts_map, None, None, &registry);
    let cov = |file: &str| {
        graph
            .coverage
            .iter()
            .find(|c| c.path == file && c.expression == "$el")
            .unwrap_or_else(|| panic!("missing coverage row for {file}: {:?}", graph.coverage))
    };
    let active_cov = cov("active.js");
    assert_eq!(
        active_cov.status, "external",
        "active.js with persisted x-data signal must activate ImplicitReceivers at link time: {active_cov:?}"
    );
    assert!(
        active_cov.evidence.contains("configured implicit receiver"),
        "expected configured implicit receiver evidence for active.js: {active_cov:?}"
    );

    let inactive_cov = cov("inactive.js");
    assert_ne!(
        inactive_cov.status, "external",
        "inactive.js without x-data signal must NOT activate ImplicitReceivers at link time: {inactive_cov:?}"
    );
}
