use crate::languages::{harness::ExtractorHarness, PersistedWorkspaceHarness};
use acdd_code::languages;
use std::collections::BTreeSet;

struct Fixture {
    id: &'static str,
    feature: &'static str,
    enabled: bool,
    path: &'static str,
    source: &'static str,
}

const FIXTURES: &[Fixture] = &[
    Fixture {
        id: "html",
        feature: "lang-html",
        enabled: cfg!(feature = "lang-html"),
        path: "sample.html",
        source: "<html><body><p>marker</p></body></html>\n",
    },
    Fixture {
        id: "yaml",
        feature: "lang-yaml",
        enabled: cfg!(feature = "lang-yaml"),
        path: "sample.yaml",
        source: "marker: true\n",
    },
    Fixture {
        id: "toml",
        feature: "lang-toml",
        enabled: cfg!(feature = "lang-toml"),
        path: "sample.toml",
        source: "marker = true\n",
    },
    Fixture {
        id: "bash",
        feature: "lang-bash",
        enabled: cfg!(feature = "lang-bash"),
        path: "sample.sh",
        source: "marker() { :; }\n",
    },
    Fixture {
        id: "css",
        feature: "lang-css",
        enabled: cfg!(feature = "lang-css"),
        path: "sample.css",
        source: "marker { color: red; }\n",
    },
    Fixture {
        id: "json",
        feature: "lang-json",
        enabled: cfg!(feature = "lang-json"),
        path: "sample.json",
        source: "{\"marker\": 1}\n",
    },
    Fixture {
        id: "python",
        feature: "lang-python",
        enabled: cfg!(feature = "lang-python"),
        path: "sample.py",
        source: "def marker(): pass\n",
    },
    Fixture {
        id: "rust",
        feature: "lang-rust",
        enabled: cfg!(feature = "lang-rust"),
        path: "sample.rs",
        source: "pub fn marker() {}\n",
    },
    Fixture {
        id: "typescript",
        feature: "lang-typescript",
        enabled: cfg!(feature = "lang-typescript"),
        path: "sample.ts",
        source: "export function marker() {}\n",
    },
    Fixture {
        id: "javascript",
        feature: "lang-typescript",
        enabled: cfg!(feature = "lang-typescript"),
        path: "sample.js",
        source: "export function marker() {}\n",
    },
    Fixture {
        id: "vue",
        feature: "lang-vue",
        enabled: cfg!(feature = "lang-vue"),
        path: "sample.vue",
        source: "<script>function marker() {}</script>\n",
    },
    Fixture {
        id: "proto",
        feature: "lang-proto",
        enabled: cfg!(feature = "lang-proto"),
        path: "sample.proto",
        source: "syntax = \"proto3\";\nmessage marker {}\n",
    },
    Fixture {
        id: "go",
        feature: "lang-go",
        enabled: cfg!(feature = "lang-go"),
        path: "sample.go",
        source: "package sample\nfunc marker() {}\n",
    },
    Fixture {
        id: "java",
        feature: "lang-java",
        enabled: cfg!(feature = "lang-java"),
        path: "Sample.java",
        source: "class Sample { void marker() {} }\n",
    },
    Fixture {
        id: "csharp",
        feature: "lang-csharp",
        enabled: cfg!(feature = "lang-csharp"),
        path: "Sample.cs",
        source: "class Sample { void marker() {} }\n",
    },
    Fixture {
        id: "kotlin",
        feature: "lang-kotlin",
        enabled: cfg!(feature = "lang-kotlin"),
        path: "sample.kt",
        source: "fun marker() {}\n",
    },
    Fixture {
        id: "php",
        feature: "lang-php",
        enabled: cfg!(feature = "lang-php"),
        path: "sample.php",
        source: "<?php function marker() {}\n",
    },
    Fixture {
        id: "ruby",
        feature: "lang-ruby",
        enabled: cfg!(feature = "lang-ruby"),
        path: "sample.rb",
        source: "def marker; 1; end\n",
    },
    Fixture {
        id: "c",
        feature: "lang-c",
        enabled: cfg!(feature = "lang-c"),
        path: "sample.c",
        source: "int marker(void) { return 1; }\n",
    },
    Fixture {
        id: "cpp",
        feature: "lang-cpp",
        enabled: cfg!(feature = "lang-cpp"),
        path: "sample.cpp",
        source: "int marker() { return 1; }\n",
    },
];

#[test]
fn registry_and_extraction_match_the_compiled_feature_contract() {
    let expected: BTreeSet<_> = FIXTURES
        .iter()
        .filter(|fixture| fixture.enabled)
        .map(|fixture| fixture.id)
        .chain(["sql"])
        .collect();
    assert_eq!(
        languages::profiles()
            .map(|p| p.id())
            .collect::<BTreeSet<_>>(),
        expected
    );
    let all_features: BTreeSet<_> = FIXTURES.iter().map(|fixture| fixture.feature).collect();
    assert_eq!(
        languages::AVAILABLE_LANGUAGE_FEATURES
            .iter()
            .copied()
            .collect::<BTreeSet<_>>(),
        all_features,
        "AVAILABLE_LANGUAGE_FEATURES must only contain Cargo-declared lang-* features"
    );
    let features: BTreeSet<_> = FIXTURES
        .iter()
        .filter(|fixture| fixture.enabled)
        .map(|fixture| fixture.feature)
        .collect();
    assert_eq!(
        languages::ENABLED_LANGUAGE_FEATURES
            .iter()
            .copied()
            .collect::<BTreeSet<_>>(),
        features
    );
    for fixture in FIXTURES {
        assert_eq!(
            acdd_code::languages::for_path(fixture.path.as_ref()).map(|p| (p.id(), false)),
            fixture.enabled.then_some((fixture.id, false)),
            "{}",
            fixture.id
        );
        let extractor = ExtractorHarness::for_lang(fixture.id).at_path(fixture.path);
        let facts = extractor.try_extract(fixture.source);
        if fixture.enabled {
            let facts = facts.unwrap();
            assert!(
                facts.errors.is_empty(),
                "{}: {:?}",
                fixture.id,
                facts.errors
            );
            assert!(
                facts.nodes.iter().any(|node| {
                    if fixture.id == "html" {
                        node.id == "module:sample.html"
                            && node.kind == acdd_code::models::tags::NodeKind::Module
                    } else {
                        node.name == "marker"
                    }
                }),
                "{}",
                fixture.id
            );
        } else {
            let error = facts.unwrap_err().to_string();
            assert!(error.contains("disabled"), "{error}");
            assert!(error.contains(fixture.feature), "{error}");
            assert!(error.contains("compiled languages:"), "{error}");
            let error = acdd_code::languages::require(fixture.id)
                .and_then(|profile| profile.create_parser(fixture.path))
                .map(|_| ())
                .map_err(|error| error.to_string())
                .unwrap_err();
            assert!(error.contains(fixture.feature), "{error}");
        }
    }
    for bogus in ["unknown", "semantic", "manifests", "dependency_registry"] {
        let err = ExtractorHarness::for_lang(bogus)
            .at_path(&format!("sample.{bogus}"))
            .try_extract("")
            .unwrap_err()
            .to_string();
        assert!(err.contains("unknown AST language"), "{bogus}: {err}");
        assert!(err.contains("sql"), "{bogus}: {err}");
    }
}

#[test]
fn language_profile_edge_cases_contract_matrix() {
    #[cfg(feature = "lang-rust")]
    {
        let rust = languages::by_id("rust").unwrap();
        for cargo_only in [
            "Node",
            "Parser",
            "Error",
            "Value",
            "Graph",
            "Query",
            "Connection",
            "Row",
        ] {
            assert!(
                !rust.builtin_type(cargo_only),
                "Cargo short type `{cargo_only}` must not be a Rust stdlib builtin"
            );
        }
        for std_type in ["Option", "Vec", "String", "HashMap", "BTreeMap"] {
            assert!(
                rust.builtin_type(std_type),
                "expected stdlib type `{std_type}`"
            );
        }
        assert!(languages::programming::rust::is_registered_rust_type(
            "rusqlite::Connection"
        ));
        assert!(!languages::programming::rust::is_registered_rust_type(
            "rusqlite::Parser"
        ));
    }

    #[cfg(feature = "lang-php")]
    {
        let graph = ExtractorHarness::for_lang("php")
            .at_path("app.php")
            .linked("<?php\nfunction helper() {}\nfunction run($helper) { helper(); }\n");
        assert!(
            graph
                .coverage
                .iter()
                .any(|row| row.expression == "helper" && row.status == "resolved"),
            "PHP parameter `$helper` must not shadow function call `helper()`: {:#?}",
            graph.coverage
        );
    }

    #[cfg(feature = "lang-c")]
    {
        let c = languages::by_id("c").unwrap();
        assert_eq!(
            c.normalize_import("src/main.c", "\"dir.v1/config\"")
                .map(|p| p.namespace),
            Some("src.dir.v1.config".to_owned())
        );
        assert_eq!(
            c.normalize_import("src/main.c", "\"dir.v1/config.h\"")
                .map(|p| p.namespace),
            Some("src.dir.v1.config".to_owned())
        );
    }

    #[cfg(feature = "lang-proto")]
    {
        let proto = languages::by_id("proto").unwrap();
        let root_rel = proto
            .normalize_import("protos/order.proto", "protos/auth.proto")
            .unwrap();
        assert_eq!(root_rel.namespace, "protos.auth");
        assert!(!root_rel.relative);
        let sibling = proto
            .normalize_import("protos/order.proto", "auth.proto")
            .unwrap();
        assert_eq!(sibling.namespace, "protos.auth");
        assert!(sibling.relative);
        assert_eq!(
            proto.module_name_for_source("protos/a.proto", "packageFoo;\nmessage M {}\n"),
            "protos.a"
        );
    }

    #[cfg(feature = "lang-go")]
    {
        let go = languages::by_id("go").unwrap();
        assert_eq!(
            go.module_name_for_source("pkg/a.go", "// comment\npackageFoo\nfunc f() {}\n"),
            "pkg"
        );
        assert_eq!(
            go.module_name_for_source("foo/mybar/a.go", "package bar // inline\n"),
            "foo.mybar.bar"
        );
    }

    #[cfg(feature = "lang-kotlin")]
    {
        let kt = languages::by_id("kotlin").unwrap();
        assert_eq!(
            kt.module_name_for_source(
                "src/App.kt",
                "package com.acme.app; // trailing comment\nclass App\n"
            ),
            "com.acme.app"
        );
    }
}

#[test]
fn scanner_and_database_keep_documents_and_only_compiled_languages() {
    let workspace = PersistedWorkspaceHarness::new();
    for fixture in FIXTURES {
        workspace.write(fixture.path, fixture.source);
    }
    workspace.write(
        "README.md",
        "# Feature fixture\n\nDocuments remain available.\n",
    );
    let conn = workspace.build_and_open();
    let files: BTreeSet<String> = conn
        .prepare("SELECT path FROM files")
        .unwrap()
        .query_map([], |row| row.get(0))
        .unwrap()
        .collect::<Result<_, _>>()
        .unwrap();
    let expected: BTreeSet<String> = FIXTURES
        .iter()
        .filter(|fixture| fixture.enabled)
        .map(|fixture| fixture.path.to_owned())
        .chain(["README.md".to_owned()])
        .collect();
    assert_eq!(files, expected);
    let docs: usize = conn
        .query_row(
            "SELECT count(*) FROM nodes WHERE language='markdown'",
            [],
            |row| row.get(0),
        )
        .unwrap();
    assert!(docs > 0);
    let errors: usize = conn
        .query_row("SELECT count(*) FROM errors", [], |row| row.get(0))
        .unwrap();
    assert_eq!(errors, 0);
    let semantic: String = conn
        .query_row(
            "SELECT value FROM metadata WHERE key='index_semantics_version'",
            [],
            |row| row.get(0),
        )
        .unwrap();
    assert_eq!(semantic, acdd_code::models::INDEX_SEMANTICS_VERSION);
}

#[test]
fn cross_layer_seams_endpoint_vue_alpine() {
    let conn = crate::languages::harness::index_in_memory(&[
        // Existing Nuxt builtins require actual project activation.
        (
            "package.json",
            r#"{"name":"cross-layer-seam","dependencies":{"nuxt":"3.21.9","vue":"3.5.0","alpinejs":"3.14.9"}}"#,
        ),
        ("nuxt.config.ts", "export default defineNuxtConfig({});\n"),
        // 1. Python Django backend route + view
        (
            "urls.py",
            "from django.urls import path\ndef order_list(request): pass\nurlpatterns = [\n    path('api/v1/orders/', order_list, name='order-list'),\n]\n",
        ),
        // 2. TypeScript client calling endpoint via fetch
        (
            "api.ts",
            "export async function fetchOrders() {\n    return fetch('/api/v1/orders/');\n}\n",
        ),
        // 3. HTML calling endpoint via HTMX and Alpine.js component
        (
            "index.html",
            concat!(
                "<div>\n",
                "  <button hx-get=\"/api/v1/orders/\">Load</button>\n",
                "  <div x-data=\"{ draft: null, save() { this.draft = 1; } }\">\n",
                "    <button @click=\"save()\">Save</button>\n",
                "  </div>\n",
                "</div>\n",
            ),
        ),
        // 4. Pinia store
        (
            "stores/admin.ts",
            "export function useAdminStore() {\n    return { bookmarks: [] };\n}\n",
        ),
        // 5. Vue component explicitly imports its store and uses an activated Nuxt builtin.
        (
            "Admin.vue",
            concat!(
                "<script setup>\n",
                "import { useAdminStore } from './stores/admin';\n",
                "const adminStore = useAdminStore();\n",
                "navigateTo('/dashboard');\n",
                "</script>\n",
                "<template><div>Admin</div></template>\n",
            ),
        ),
    ]);

    // Verify calls_endpoint edges
    let endpoint_edges: Vec<String> = conn
        .prepare("SELECT kind FROM edges WHERE kind='calls_endpoint'")
        .unwrap()
        .query_map([], |row| row.get(0))
        .unwrap()
        .collect::<Result<_, _>>()
        .unwrap();
    assert!(
        !endpoint_edges.is_empty(),
        "calls_endpoint edges must exist"
    );

    // Verify the explicit Vue store import reaches its indexed provider.
    let admin_store_coverage: String = conn
        .query_row(
            "SELECT resolution FROM dependencies WHERE symbol='useAdminStore'",
            [],
            |row| row.get(0),
        )
        .unwrap();
    assert_eq!(admin_store_coverage, "resolved");
    let canonical_store: String = conn.query_row("SELECT n.id FROM nodes n JOIN path_dictionary p ON p.path_id=n.path_id WHERE p.path='stores/admin.ts' AND n.name='useAdminStore'", [], |row| row.get(0)).unwrap();
    let store_targets: Vec<String> = conn.prepare("SELECT d.id FROM edge_occurrences e JOIN nodes d ON d.node_hash=e.dst_hash JOIN path_dictionary p ON p.path_id=e.owner_id WHERE p.path='Admin.vue' AND e.kind='calls' AND d.name='useAdminStore' ORDER BY d.id").unwrap().query_map([], |row| row.get(0)).unwrap().collect::<Result<_, _>>().unwrap();
    assert_eq!(
        store_targets,
        [canonical_store],
        "explicit store import preserves the actual cross-layer call"
    );

    // Verify Nuxt builtin resolution (navigateTo -> external)
    let navigate_coverage: String = conn
        .query_row(
            "SELECT c.status FROM resolution_coverage c JOIN coverage_expressions x ON x.expression_id=c.expression_id WHERE x.expression='navigateTo'",
            [],
            |row| row.get(0),
        )
        .unwrap();
    assert_eq!(navigate_coverage, "external");

    // Verify Alpine @click handler island was extracted
    let alpine_handler_count: usize = conn
        .query_row(
            "SELECT count(*) FROM nodes WHERE kind='template_scope' AND name LIKE 'alpine_%'",
            [],
            |row| row.get(0),
        )
        .unwrap();
    assert!(
        alpine_handler_count >= 1,
        "Alpine directive islands must be extracted"
    );

    // Verify impact / reachability traversal from order_list reaches client callers
    let view_node_id: String = conn
        .query_row(
            "SELECT id FROM nodes WHERE name='order_list' AND path_id=(SELECT path_id FROM path_dictionary WHERE path='urls.py')",
            [],
            |row| row.get(0),
        )
        .unwrap();
    let options = acdd_code::spectrum::traversal::TraversalOptions {
        depth: 4,
        direction: acdd_code::spectrum::traversal::ImpactDirection::Inbound,
        mode: acdd_code::spectrum::traversal::TraversalMode::Calls,
        edge_types: None,
        page: &acdd_core::response::QueryOptions::resolve(
            &acdd_core::response::ResponsePolicy::default(),
            Some(50),
            0,
            Some(acdd_core::response::Detail::Compact),
            None,
        )
        .unwrap(),
    };
    let impact = acdd_code::spectrum::traversal::impact::traverse_with_path_options(
        &conn,
        &view_node_id,
        None,
        &options,
    )
    .unwrap();
    let impacted_items = impact["nodes"]["items"].as_array().expect("impact items");
    let impacted_paths: Vec<&str> = impacted_items
        .iter()
        .filter_map(|item| item["path"].as_str())
        .collect();
    assert!(
        impacted_paths.contains(&"api.ts") || impacted_paths.contains(&"index.html"),
        "Inbound impact of backend view must reach frontend callers (api.ts or index.html), got: {:?}",
        impacted_paths
    );
}
