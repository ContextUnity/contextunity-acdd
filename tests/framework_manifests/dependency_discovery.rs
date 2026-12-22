use super::*;

#[test]
fn manifest_discovery_matrix() {
    #[derive(Clone, Copy, Debug)]
    enum Case {
        #[cfg(feature = "lang-python")]
        NestedManifestsClassifyBorrowedPackagePrefixes,
        #[cfg(feature = "lang-python")]
        CustomAdapterCollectsEnabledLinkedManifestsAndRespectsIgnoredNames,
        #[cfg(feature = "lang-typescript")]
        NpmLockfileDiscoveryRespectsWorkspaceAndIgnoredDirectories,
    }
    let owner = FrameworkHarness::persisted(&[]);
    for case in [
        #[cfg(feature = "lang-python")]
        Case::NestedManifestsClassifyBorrowedPackagePrefixes,
        #[cfg(feature = "lang-python")]
        Case::CustomAdapterCollectsEnabledLinkedManifestsAndRespectsIgnoredNames,
        #[cfg(feature = "lang-typescript")]
        Case::NpmLockfileDiscoveryRespectsWorkspaceAndIgnoredDirectories,
    ] {
        match case {
            #[cfg(feature = "lang-python")]
            // nested_manifests_classify_borrowed_package_prefixes
            Case::NestedManifestsClassifyBorrowedPackagePrefixes => {
                let files = &[
                    (
                        "packages/tool/requirements-dev.txt",
                        "novel_library>=1.0\\n",
                    ),
                    (
                        "node_modules/ignored/requirements.txt",
                        "ignored_package\\n",
                    ),
                ];
                let root = owner.path("nested-prefix");
                for (path, source) in files {
                    owner.write(format!("nested-prefix/{path}"), source);
                }
                let registry = DependencyRegistry::collect(Some(&root));
                let profile = languages::require("python").unwrap();
                assert_eq!(
                    registry.classification(profile, "novel_library.client"),
                    Some("external dependency (manifest)")
                );
                assert_eq!(
                    registry.classification(profile, "novel_library_other"),
                    Some("external dependency")
                );
                assert_eq!(
                    registry.classification(profile, "ignored_package"),
                    Some("external dependency")
                );
                assert_eq!(
                    registry.classification(profile, "pathlib.Path"),
                    Some("standard library")
                );
            }
            #[cfg(feature = "lang-python")]
            // custom_adapter_collects_enabled_linked_manifests_and_respects_ignored_names
            Case::CustomAdapterCollectsEnabledLinkedManifestsAndRespectsIgnoredNames => {
                let registry = FrameworkHarness::discover_with_custom_adapter(
                    &owner,
                    &[("excluded/requirements.txt", "ignored_package\n")],
                    &[(
                        "nested/pyproject.toml",
                        "[project]\ndependencies = ['linked-package>=1']\n",
                    )],
                    &[("requirements.txt", "disabled_package\n")],
                );
                let profile = languages::require("python").unwrap();
                assert_eq!(
                    registry.classification(profile, "linked_package.client"),
                    Some("external dependency (manifest)")
                );
                assert_eq!(
                    registry.classification(profile, "disabled_package"),
                    Some("external dependency")
                );
                assert_eq!(
                    registry.classification(profile, "ignored_package"),
                    Some("external dependency")
                );
            }
            #[cfg(feature = "lang-typescript")]
            // npm_lockfile_discovery_respects_workspace_and_ignored_directories
            Case::NpmLockfileDiscoveryRespectsWorkspaceAndIgnoredDirectories => {
                let registry = FrameworkHarness::discover_with_custom_adapter(
        &owner,
        &[
            (
                "package-lock.json",
                r#"{"lockfileVersion":3,"packages":{"node_modules/axios":{"version":"1"}}}"#,
            ),
            ("nested/yarn.lock", "axios@^2.0.0:\n  version \"2.0.0\"\n"),
            (
                "excluded/package-lock.json",
                r#"{"lockfileVersion":3,"packages":{"node_modules/ignored-only":{"version":"1"}}}"#,
            ),
            (
                "node_modules/vendor/package-lock.json",
                r#"{"lockfileVersion":3,"packages":{"node_modules/vendor-only":{"version":"1"}}}"#,
            ),
        ],
        &[(
            "pnpm-lock.yaml",
            "lockfileVersion: '9.0'\npackages:\n  '@vue/runtime-core@3.5.0':\n    resolution: {integrity: sha512-example}\n",
        )],
        &[("yarn.lock", "disabled-only@^1.0.0:\n  version \"1.0.0\"\n")],
    );
                let profile = languages::require("typescript").unwrap();
                for module in ["axios", "@vue/runtime-core/jsx-runtime"] {
                    assert_eq!(
                        registry.classification(profile, module),
                        Some("external dependency (manifest)"),
                        "{module}"
                    );
                }
                assert_eq!(
                    registry.classification_for_path(profile, "axios", "consumer.ts"),
                    Some("external dependency (manifest: package-lock.json)".to_owned())
                );
                assert_eq!(
                    registry.classification_for_path(profile, "axios", "nested/consumer.ts"),
                    Some("external dependency (manifest: nested/yarn.lock)".to_owned())
                );
                assert_eq!(
                    registry.classification_for_path(
                        profile,
                        "@vue/runtime-core/jsx-runtime",
                        "[enabled]/consumer.ts"
                    ),
                    Some("external dependency (manifest: [enabled]/pnpm-lock.yaml)".to_owned())
                );
                assert_eq!(
                    registry.classification_for_path(profile, "axios", "[enabled]/consumer.ts"),
                    Some("external dependency".to_owned())
                );
                // Lockfiles are read independently of source exclusion (AC-3), so an excluded directory's
                // lockfile still attests its own scope; only dependency directories and disabled workspaces stay out.
                assert_eq!(
                    registry.classification_for_path(
                        profile,
                        "ignored-only",
                        "excluded/consumer.ts"
                    ),
                    Some("external dependency (manifest: excluded/package-lock.json)".to_owned())
                );
                for module in ["vendor-only", "disabled-only"] {
                    assert_eq!(
                        registry.classification(profile, module),
                        Some("external dependency"),
                        "{module}"
                    );
                }
            }
        }
    }
}

#[cfg(feature = "lang-typescript")]
#[test]
fn npm_lockfile_imports_record_manifest_external_origin_in_build() {
    let workspace = crate::languages::PersistedWorkspaceHarness::new();
    workspace.write_all(&[
        (
            "package-lock.json",
            r#"{"lockfileVersion":3,"packages":{"node_modules/@vue/runtime-core":{"version":"3.5.0"},"node_modules/axios":{"version":"1.0.0"},"node_modules/local-link":{"resolved":"packages/local","link":true}}}"#,
        ),
        (
            "consumer.ts",
            "import { createVNode } from '@vue/runtime-core';\nimport axios from 'axios';\nimport local from 'local-link';\nexport const request = () => axios.get('/');\n",
        ),
    ]);
    workspace.build();
    let conn = workspace.open();
    let runtime = coverage_for_expression(&conn, "consumer.ts", "createVNode", None);
    let axios = coverage_for_expression(&conn, "consumer.ts", "default", None);
    let local = coverage_for_expression(&conn, "consumer.ts", "default", Some(3));
    for (rows, subject, line) in [
        (&runtime, "@vue.runtime-core", 1),
        (&axios, "axios", 2),
        (&local, "local-link", 3),
    ] {
        assert!(
            rows.iter()
                .any(|(status, evidence)| status == "external" && evidence == subject),
            "{subject}: {rows:?}"
        );
        assert_eq!(
            crate::support::persisted_reason(
                &conn,
                "consumer.ts",
                Some(line),
                if line == 1 { "createVNode" } else { "default" }
            ),
            acdd_core::contracts::facts::UnresolvedReason::MissingIndexedImport,
            "{subject}"
        );
    }
}

#[cfg(feature = "lang-python")]
#[test]
fn dependency_registry_digest_is_stable_across_worktrees() {
    let workspace = Workspace::new();
    let first_root = workspace.path("commerce");
    let second_root = workspace.path("commerce-worktree-b");
    for root in ["commerce", "commerce-worktree-b"] {
        workspace.write(
            format!("{root}/pyproject.toml"),
            "[project]\nname='commerce-fixture'\ndependencies=['django']\n",
        );
        workspace.write(
            format!("{root}/.acdd/frameworks/django.toml"),
            "replace = true\n",
        );
        #[cfg(feature = "lang-rust")]
        {
            workspace.write(
                format!("{root}/Cargo.toml"),
                "[package]\nname='commerce-fixture'\nversion='0.1.0'\n",
            );
            workspace.write(format!("{root}/src/lib.rs"), "pub mod api;\n");
            workspace.write(format!("{root}/src/api.rs"), "pub fn route() {}\n");
            std::fs::create_dir_all(workspace.path(format!("{root}/tests"))).unwrap();
        }
    }

    let collect = |root: &std::path::Path| {
        DependencyRegistry::try_collect_with_scan_config(root, None).unwrap()
    };
    let first = collect(&first_root);
    let second = collect(&second_root);
    assert_eq!(
        first.digest(),
        second.digest(),
        "identical manifests must produce one registry digest across worktree roots"
    );

    workspace.write(
        "commerce/pyproject.toml",
        "[project]\nname='commerce-fixture'\ndependencies=['django', 'fastapi']\n",
    );
    let changed = collect(&first_root);
    assert_ne!(
        changed.digest(),
        second.digest(),
        "manifest content changes must produce a new registry digest"
    );

    workspace.write("commerce/acdd.yaml", "roots: [src]\n");
    workspace.write(
        "commerce/unindexed/requirements.txt",
        "outside_source_roots>=1\n",
    );
    let adapter = acdd_index::scanner::load_adapter_with_lint(&first_root, None).unwrap();
    let cold =
        DependencyRegistry::try_collect_with_paths(&first_root, Some(&adapter), &[]).unwrap();
    let admission =
        DependencyRegistry::try_collect_with_scan_config(&first_root, Some(&adapter)).unwrap();
    assert_eq!(
        cold.digest(),
        admission.digest(),
        "cold and admission discovery must exclude manifests outside configured source roots"
    );
    workspace.write(
        "commerce/unindexed/requirements.txt",
        "outside_source_roots>=2\n",
    );
    let unchanged =
        DependencyRegistry::try_collect_with_scan_config(&first_root, Some(&adapter)).unwrap();
    assert_eq!(cold.digest(), unchanged.digest());
}

#[cfg(all(
    feature = "lang-python",
    feature = "lang-typescript",
    feature = "test-support"
))]
#[test]
fn source_registry_scope_parity_matrix() {
    use acdd_index::languages::dependency_registry::{ManifestSource, WorkspaceManifestSources};

    const MANIFESTS: &[(&str, &str)] = &[
        ("requirements.txt", "django\nfastapi\n"),
        ("nested/requirements.txt", ""),
        (
            "package.json",
            "{\"name\":\"primary\",\"dependencies\":{\"vue\":\"3\"}}",
        ),
        (
            "package-lock.json",
            "{\"lockfileVersion\":3,\"packages\":{\"node_modules/vue\":{\"version\":\"3\"}}}",
        ),
        (
            ".acdd/frameworks/django.toml",
            "[[route_calls]]\ncallee='LocalRoute'\nmethod='GET'\npath_argument=0\nhandler_argument=1\n",
        ),
        (".acdd/frameworks/fastapi.yaml", "enabled: true\n"),
    ];
    const SOURCES: &[(&str, &str)] = &[
        ("app.py", "from fastapi import FastAPI\nclass Record: pass\napp=FastAPI()\n@app.get('/records/', response_model=Record)\ndef records(): return []\nLocalRoute('/local/', records)\n"),
        ("nested/app.py", "class Record: pass\nclass View:\n    model=Record\n"),
    ];
    let extract = |registry: &DependencyRegistry, files: &[(&str, &str)]| {
        files
            .iter()
            .map(|&(path, source)| {
                let role = acdd_core::file_roles::classify_path(path);
                ast::extract_typed_with_registry(path, "python", source, role, registry)
                    .map(|facts| (path.to_owned(), facts))
            })
            .collect::<anyhow::Result<BTreeMap<_, _>>>()
            .unwrap()
    };
    let link =
        |facts: &BTreeMap<_, _>, registry: &DependencyRegistry| -> acdd_index::models::Graph {
            linker::link_compact_with_typed_registry(facts, None, None, registry).into()
        };

    let tmp = Workspace::new();
    let workspace = tmp.path("primary");
    let linked = tmp.path("linked");
    for (rel, content) in MANIFESTS {
        tmp.write(format!("primary/{rel}"), content);
    }
    tmp.write("linked/requirements.txt", "fastapi\n");

    for name in [
        "my-service",
        "two words",
        "команда",
        "a/b",
        "[other]",
        "../other",
    ] {
        tmp.write(
            "primary/acdd.yaml",
            &format!(
                "roots: [.]\nlinked_workspaces:\n  - name: '{name}'\n    path: '{}'\n    roots: [.]\n",
                linked.display()
            ),
        );
        let main: Vec<_> = MANIFESTS
            .iter()
            .map(|&(path, source)| ManifestSource { path, source })
            .collect();
        let linked_sources = [ManifestSource {
            path: "requirements.txt",
            source: "fastapi\n",
        }];
        let source = DependencyRegistry::try_collect_from_sources([
            WorkspaceManifestSources {
                name: "",
                manifests: &main,
            },
            WorkspaceManifestSources {
                name,
                manifests: &linked_sources,
            },
        ])
        .unwrap();
        let adapter = acdd_index::scanner::load_adapter_with_lint(&workspace, None).unwrap();
        let disk =
            DependencyRegistry::try_collect_with_scan_config(&workspace, Some(&adapter)).unwrap();
        assert_eq!(source.digest(), disk.digest());
        for (path, pack) in [
            ("app.py", "django"),
            ("nested/app.py", "django"),
            (&format!("[{name}]/app.py"), "fastapi"),
        ] {
            assert_eq!(
                source.framework_scope_projection(path, pack),
                disk.framework_scope_projection(path, pack)
            );
        }
        let source_facts = extract(&source, SOURCES);
        let disk_facts = extract(&disk, SOURCES);
        for (path, facts) in &source_facts {
            assert_eq!(
                serde_json::to_value(facts.clone().into_public()).unwrap(),
                serde_json::to_value(disk_facts[path].clone().into_public()).unwrap()
            );
        }
        let actual = link(&source_facts, &source);
        let expected = link(&disk_facts, &disk);
        assert_eq!(
            serde_json::to_value(&actual.edges).unwrap(),
            serde_json::to_value(expected.edges).unwrap()
        );
        assert_eq!(
            serde_json::to_value(&actual.coverage).unwrap(),
            serde_json::to_value(expected.coverage).unwrap()
        );
        let nodes = &source_facts["app.py"].facts.nodes;
        let route = nodes
            .iter()
            .find(|node| node.name == "GET /records/")
            .unwrap();
        let handler = nodes.iter().find(|node| node.name == "records").unwrap();
        assert!(actual
            .edges
            .iter()
            .any(|edge| edge.kind == "handles" && edge.src == route.id && edge.dst == handler.id));
        assert!(actual.edges.iter().any(|edge| edge.kind == "uses_model"));
        assert!(!actual
            .edges
            .iter()
            .any(|edge| edge.kind == "uses_model" && edge.src.contains("nested/app.py")));
        if !matches!(name, "a/b" | "../other") {
            let app = format!("[{name}]/app.py");
            let nested = format!("[{name}]/nested/app.py");
            let files = [
                (app.as_str(), SOURCES[0].1),
                (nested.as_str(), SOURCES[1].1),
            ];
            let actual_facts = extract(&source, &files);
            let expected_facts = extract(&disk, &files);
            let actual = link(&actual_facts, &source);
            let expected = link(&expected_facts, &disk);
            assert_eq!(
                serde_json::to_value(&actual.edges).unwrap(),
                serde_json::to_value(&expected.edges).unwrap(),
                "{name}"
            );
            assert_eq!(
                serde_json::to_value(&actual.coverage).unwrap(),
                serde_json::to_value(&expected.coverage).unwrap(),
                "{name}"
            );
            let nodes = &actual_facts[&app].facts.nodes;
            let route = nodes
                .iter()
                .find(|node| node.name == "GET /records/")
                .unwrap();
            let handler = nodes.iter().find(|node| node.name == "records").unwrap();
            let model = nodes.iter().find(|node| node.name == "Record").unwrap();
            for (kind, src, dst) in [
                ("handles", &route.id, &handler.id),
                ("uses_model", &handler.id, &model.id),
            ] {
                assert_eq!(
                    actual
                        .edges
                        .iter()
                        .filter(|edge| edge.kind == kind && edge.src == *src && edge.dst == *dst)
                        .count(),
                    1,
                    "{name}: exact linked {kind} target"
                );
            }
            let view = actual_facts[&nested]
                .facts
                .nodes
                .iter()
                .find(|node| node.name == "View")
                .unwrap();
            assert!(
                !actual
                    .edges
                    .iter()
                    .any(|edge| edge.kind == "uses_model" && edge.src == view.id),
                "{name}: linked FastAPI scope must not activate primary Django policy"
            );
        }
    }
}
