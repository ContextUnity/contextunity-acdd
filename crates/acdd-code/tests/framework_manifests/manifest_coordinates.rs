use super::*;

/// Distribution aliases, lockfile coordinates (`uv.lock`, `Cargo.lock`, `package-lock.json`, `go.sum`), and scoped
/// `@scope/pkg` names classify as manifest dependencies without any source walk or exclude rule.
#[test]
fn lockfile_and_alias_coordinate_matrix() {
    const ALIASES: [(&str, &str); 12] = [
        ("python-dotenv", "dotenv"),
        ("psycopg2-binary", "psycopg2"),
        ("PyYAML", "yaml"),
        ("grpcio", "grpc"),
        ("protobuf", "google.protobuf.message"),
        ("beautifulsoup4", "bs4"),
        ("python-telegram-bot", "telegram"),
        ("python-jose", "jose"),
        ("argon2-cffi", "argon2"),
        ("ag-ui-protocol", "ag_ui"),
        ("psycopg[pool]>=3", "psycopg_pool"),
        ("django-treebeard", "treebeard"),
    ];
    let requirements: String = ALIASES
        .iter()
        .map(|(dist, _)| format!("{dist}\n"))
        .collect();
    let uv_lock = "[[package]]\nname = \"app\"\nversion = \"0\"\nsource = { editable = \".\" }\ndependencies = [{ name = \"httpx\" }, { name = \"shared\" }]\n\n[[package]]\nname = \"shared\"\nversion = \"0\"\nsource = { editable = \"shared\" }\ndependencies = [{ name = \"rich\" }]\n\n[[package]]\nname = \"httpx\"\nversion = \"1\"\nsource = { registry = \"https://pypi.org/simple\" }\ndependencies = [{ name = \"anyio\" }]\n";
    let cargo_lock = "[[package]]\nname = \"serde-json\"\nversion = \"1\"\nsource = \"registry+https://github.com/rust-lang/crates.io-index\"\n\n[[package]]\nname = \"local-member\"\nversion = \"0.1.0\"\n";
    let package_lock =
        r#"{"lockfileVersion":3,"packages":{"node_modules/@scope/pkg":{"version":"1"}}}"#;
    let go_sum = "github.com/acme/lib v1.0.0 h1:abc=\ngithub.com/acme/lib v1.0.0/go.mod h1:def=\n";

    // (label, family profile, manifests, module, importer, expected origin or None)
    type Row<'a> = (
        &'a str,
        &'a str,
        Vec<(&'a str, &'a str)>,
        &'a str,
        &'a str,
        Option<&'a str>,
    );
    let mut rows: Vec<Row<'_>> = Vec::new();
    #[cfg(feature = "lang-python")]
    {
        for (dist, module) in ALIASES {
            rows.push((
                dist,
                "python",
                vec![("requirements.txt", &requirements)],
                module,
                "app/main.py",
                Some("requirements.txt"),
            ));
        }
        rows.extend([
            (
                "alias typo",
                "python",
                vec![("requirements.txt", requirements.as_str())],
                "dotenvv",
                "app/main.py",
                None,
            ),
            (
                "alias is not a foreign scope leak",
                "python",
                vec![
                    ("other/requirements.txt", "pyyaml\n"),
                    ("app/pyproject.toml", "[project]\nname = \"app\"\n"),
                ],
                "yaml",
                "app/main.py",
                None,
            ),
            (
                "uv.lock registry package",
                "python",
                vec![("uv.lock", uv_lock)],
                "httpx",
                "app/main.py",
                Some("uv.lock"),
            ),
            (
                "uv.lock transitive package",
                "python",
                vec![("uv.lock", uv_lock)],
                "anyio",
                "app/main.py",
                Some("uv.lock"),
            ),
            (
                "uv.lock local member is no dependency",
                "python",
                vec![("uv.lock", uv_lock)],
                "app",
                "app/main.py",
                None,
            ),
            (
                "uv.lock local-to-local edge is no dependency",
                "python",
                vec![("uv.lock", uv_lock)],
                "shared",
                "app/main.py",
                None,
            ),
            (
                "uv.lock keeps a local member's third-party dependency",
                "python",
                vec![("uv.lock", uv_lock)],
                "rich",
                "app/main.py",
                Some("uv.lock"),
            ),
        ]);
    }
    #[cfg(feature = "lang-rust")]
    rows.extend([
        (
            "Cargo.lock registry package",
            "rust",
            vec![("Cargo.lock", cargo_lock)],
            "serde_json::Value",
            "src/lib.rs",
            Some("Cargo.lock"),
        ),
        (
            "Cargo.lock path member",
            "rust",
            vec![("Cargo.lock", cargo_lock)],
            "local_member::x",
            "src/lib.rs",
            None,
        ),
    ]);
    #[cfg(feature = "lang-typescript")]
    rows.extend([
        (
            "scoped lock package",
            "typescript",
            vec![("package-lock.json", package_lock)],
            "@scope/pkg/sub",
            "src/a.ts",
            Some("package-lock.json"),
        ),
        (
            "scope is not stripped",
            "typescript",
            vec![("package-lock.json", package_lock)],
            "pkg",
            "src/a.ts",
            None,
        ),
    ]);
    #[cfg(feature = "lang-go")]
    rows.push((
        "go.sum module",
        "go",
        vec![("go.sum", go_sum)],
        "github.com/acme/lib/sub",
        "main.go",
        Some("go.sum"),
    ));
    let _ = (package_lock, go_sum, cargo_lock);

    for (label, family, manifests, module, importer, expected) in rows {
        let registry = FrameworkHarness::from_manifests(&manifests)
            .unwrap()
            .registry;
        let profile = languages::require(family).unwrap();
        let actual = registry.classification_for_path(profile, module, importer);
        let expected = expected.map_or("external dependency".to_owned(), |origin| {
            format!("external dependency (manifest: {origin})")
        });
        assert_eq!(actual.as_deref(), Some(expected.as_str()), "{label}");
    }

    // A scope is named by its manifest, never by the lockfile next to it.
    let mut named: Vec<(&str, [(&str, &str); 2])> = Vec::new();
    #[cfg(feature = "lang-python")]
    named.push((
        "python",
        [
            ("pyproject.toml", "[project]\nname = \"a\"\n"),
            ("uv.lock", uv_lock),
        ],
    ));
    #[cfg(feature = "lang-go")]
    named.push((
        "go",
        [("go.mod", "module example.com/a\n"), ("go.sum", go_sum)],
    ));
    for (family, manifests) in named {
        let registry = FrameworkHarness::from_manifests(&manifests)
            .unwrap()
            .registry;
        let family = languages::require(family).unwrap().family();
        assert_eq!(
            registry.undeclared_by_nearest_manifest(family, "ghost", "app/main.x"),
            Some(manifests[0].0)
        );
    }
}

/// Lockfiles stay discovered through the production collector when `roots` narrows the source walk or `ignore`
/// excludes the lockfile or the directory holding it (nested, so only the confined lockfile inventory can find it).
#[test]
fn lockfiles_are_read_independently_of_source_exclusion() {
    let uv = "[[package]]\nname = \"httpx\"\nversion = \"1\"\nsource = { registry = \"x\" }\n";
    let cargo = "[[package]]\nname = \"serde-json\"\nversion = \"1\"\nsource = \"registry+x\"\n";
    let npm = r#"{"lockfileVersion":3,"packages":{"node_modules/lodash":{"version":"1"},"node_modules/@scope/pkg":{"version":"1"}}}"#;
    let pnpm =
        "lockfileVersion: '9.0'\npackages:\n  lodash@4.0.0:\n    resolution: {integrity: x}\n  '@scope/pkg@1.0.0':\n    resolution: {integrity: x}\n";
    // (label, family, acdd.yaml, lockfile path, lockfile source, module, importer)
    let mut rows: Vec<(&str, &str, &str, &str, &str, &str, &str)> = Vec::new();
    #[cfg(feature = "lang-python")]
    rows.extend([
        (
            "uv roots narrower",
            "python",
            "roots: [src]\n",
            "uv.lock",
            uv,
            "httpx",
            "src/app.py",
        ),
        (
            "uv file ignored",
            "python",
            "ignore: [uv.lock]\n",
            "uv.lock",
            uv,
            "httpx",
            "app.py",
        ),
        (
            "uv dir ignored",
            "python",
            "ignore: [vendor]\n",
            "vendor/svc/uv.lock",
            uv,
            "httpx",
            "vendor/svc/app.py",
        ),
    ]);
    #[cfg(feature = "lang-rust")]
    rows.push((
        "cargo dir ignored",
        "rust",
        "ignore: [vendor]\n",
        "vendor/svc/Cargo.lock",
        cargo,
        "serde_json::Value",
        "vendor/svc/src/lib.rs",
    ));
    #[cfg(feature = "lang-typescript")]
    rows.extend([
        (
            "npm dir ignored",
            "typescript",
            "ignore: [vendor]\n",
            "vendor/web/package-lock.json",
            npm,
            "lodash",
            "vendor/web/a.ts",
        ),
        (
            "pnpm dir ignored",
            "typescript",
            "ignore: [vendor]\n",
            "vendor/web/pnpm-lock.yaml",
            pnpm,
            "lodash",
            "vendor/web/a.ts",
        ),
    ]);
    #[cfg(feature = "lang-go")]
    rows.push((
        "go.sum dir ignored",
        "go",
        "ignore: [vendor]\n",
        "vendor/svc/go.sum",
        "github.com/acme/lib v1.0.0 h1:abc=\n",
        "github.com/acme/lib/sub",
        "vendor/svc/main.go",
    ));
    // `go.sum` is admitted only when the Go profile is compiled in.
    assert_eq!(
        acdd_code::languages::dependency_registry::is_dependency_manifest_filename("go.sum"),
        cfg!(feature = "lang-go")
    );
    let _ = (uv, cargo, npm, pnpm);
    for (label, family, yaml, lockfile, source, module, importer) in rows {
        let ws = FrameworkHarness::persisted(&[
            ("acdd.yaml", yaml),
            (lockfile, source),
            (importer, "x = 1\n"),
        ]);
        let registry = DependencyRegistry::collect(Some(ws.root()));
        let profile = languages::require(family).unwrap();
        assert_eq!(
            registry
                .classification_for_path(profile, module, importer)
                .as_deref(),
            Some(format!("external dependency (manifest: {lockfile})").as_str()),
            "{label}"
        );
    }

    // Through the real build and lint: an excluded root lockfile attests the import of an admitted subproject
    // source, stays out of the indexed sources, and leaves an undeclared import reported.
    // (family, [subproject manifest, excluded lockfile, importer], attested module, undeclared module)
    type Row<'a> = (&'a str, [(&'a str, &'a str); 3], &'a str, &'a str);
    let mut built: Vec<Row<'_>> = Vec::new();
    #[cfg(feature = "lang-python")]
    built.push((
        "python",
        [
            ("svc/pyproject.toml", "[project]\nname = \"svc\"\n"),
            ("uv.lock", uv),
            ("svc/app.py", "import httpx\nimport ghost\n"),
        ],
        "httpx",
        "ghost",
    ));
    #[cfg(feature = "lang-rust")]
    built.push((
        "rust",
        [
            ("svc/Cargo.toml", "[package]\nname = \"svc\"\n"),
            ("Cargo.lock", cargo),
            (
                "svc/src/lib.rs",
                "use serde_json::Value;\nuse ghost::Thing;\n",
            ),
        ],
        "serde_json::Value",
        "ghost::Thing",
    ));
    #[cfg(feature = "lang-typescript")]
    built.extend(
        [("package-lock.json", npm), ("pnpm-lock.yaml", pnpm)].map(|lockfile| {
            (
                "typescript",
                [
                    ("svc/package.json", "{\"name\":\"svc\"}"),
                    lockfile,
                    (
                        "svc/a.ts",
                        "import { x } from '@scope/pkg/sub';\nimport { y } from 'ghost';\n",
                    ),
                ],
                "@scope/pkg/sub",
                "ghost",
            )
        }),
    );
    #[cfg(feature = "lang-go")]
    built.push((
        "go",
        [
            ("svc/go.mod", "module example.com/svc\n"),
            ("go.sum", "github.com/acme/lib v1.0.0 h1:abc=\n"),
            ("svc/main.go", "package main\n\nimport (\n\t\"github.com/acme/lib/sub\"\n\t\"github.com/ghost/x\"\n)\n\nfunc main() { sub.A(); x.B() }\n"),
        ],
        "github.com/acme/lib/sub",
        "github.com/ghost/x",
    ));
    for (family, files, module, ghost) in built {
        let [_, (lockfile, _), (importer, _)] = files;
        let ws = FrameworkHarness::persisted(&files);
        ws.write("acdd.yaml", &format!("roots: [.]\nignore: [{lockfile}]\n"));
        let found = unresolved_imports(&ws);
        assert_eq!(
            found,
            [(importer.to_owned(), ghost.to_owned())],
            "{lockfile}"
        );
        let conn = ws.open();
        // The published snapshot is bound to a registry that names the lockfile as the import's origin.
        let registry = DependencyRegistry::collect(Some(ws.root()));
        assert_eq!(
            registry
                .classification_for_path(languages::require(family).unwrap(), module, importer)
                .as_deref(),
            Some(format!("external dependency (manifest: {lockfile})").as_str())
        );
        let digest = query_rows(
            &conn,
            "SELECT value FROM metadata WHERE key='manifest_digest'",
        );
        assert_eq!(digest, [registry.digest()], "{lockfile}");
        let indexed = query_rows(&conn, "SELECT path FROM files");
        assert!(!indexed.iter().any(|path| path == lockfile), "{indexed:?}");
    }

    // Another checkout under `.worktrees` never reaches this workspace's registry.
    #[cfg(feature = "lang-python")]
    {
        let ws = FrameworkHarness::persisted(&[("uv.lock", uv), (".worktrees/x/uv.lock", uv)]);
        let digest = || {
            DependencyRegistry::collect(Some(ws.root()))
                .digest()
                .to_owned()
        };
        let before = digest();
        ws.write(".worktrees/x/uv.lock", "# edited\n");
        assert_eq!(digest(), before);
        ws.write("uv.lock", "# edited\n");
        assert_ne!(digest(), before);
    }
}

/// Runs `arch.unresolved_import` over a built workspace, returning `(path, module)` per finding.
fn unresolved_imports(ws: &Workspace) -> Vec<(String, String)> {
    ws.build();
    let conn = ws.open();
    let arch = acdd_code::lint_contract::lint_file::architecture_from_lint_yaml(&[(
        "t.yaml",
        "settings:\n  arch.unresolved_import:\n    enabled: true\n",
    )])
    .unwrap();
    let ids = ["arch.unresolved_import".to_owned()];
    let page = acdd_core::response::QueryOptions {
        limit: 50,
        offset: 0,
        detail: Default::default(),
        generation: None,
    };
    let result = acdd_code::spectrum::lint::run_lint_with_diff(
        &conn,
        &acdd_code::spectrum::lint::LintRequest {
            target: None,
            paths: None,
            categories: Some(acdd_code::lint_contract::LintCategory::ALL),
            rule_ids: Some(&ids),
            minimum_severity: None,
            architecture: Some(&arch),
            workspace_root: Some(ws.root()),
            page: &page,
        },
        None,
    )
    .unwrap();
    let mut found: Vec<_> = result["items"]
        .as_array()
        .unwrap()
        .iter()
        .map(|item| {
            let message = item["message"].as_str().unwrap();
            let module = message.split('\'').nth(1).unwrap();
            (item["path"].as_str().unwrap().to_owned(), module.to_owned())
        })
        .collect();
    found.sort();
    found
}

/// Only module definitions explain an import, and only through scoped provenance: the importer's own manifest
/// scope, an `executionEnvironments[].extraPaths` root of the environment the importer belongs to, a linked
/// workspace source root (even with `lint: false`), or an ancestor lockfile.
#[cfg(feature = "lang-python")]
#[test]
fn scoped_import_provenance_matrix() {
    let project = |name: &str| format!("[project]\nname = \"{name}\"\n");
    let module = |class: &str| format!("class {class}:\n    pass\n");
    let linked = Workspace::with_files(&[
        ("helper.py", "x = 1\n"),
        ("nested/deep.py", "x = 1\n"),
        ("nested/deeper/Widget/util.py", "x = 1\n"),
        ("pkg/__init__.py", "x = 1\n"),
    ]);
    let linked_yaml = format!(
        "roots: [.]\nlinked_workspaces:\n  - name: dep\n    path: '{}'\n    roots: [.]\n    lint: false\n",
        linked.root().display()
    );
    let uv_lock = "[[package]]\nname = \"anyio\"\nversion = \"1\"\nsource = { registry = \"x\" }\n";
    let env_config = r#"{"executionEnvironments":[{"root":"app","extraPaths":["libs"]}]}"#;
    let overlapping = r#"{"executionEnvironments":[{"root":"app","extraPaths":["libs"]},{"root":"app/tools","extraPaths":["other"]}]}"#;
    let toml_env = |root: &str| {
        format!("[project]\nname = \"root\"\n[[tool.pyright.executionEnvironments]]\n{root}extraPaths = [\"libs\"]\n")
    };
    // (label, acdd.yaml, files, expected `(path, module)` findings)
    type Row<'a> = (
        &'a str,
        &'a str,
        Vec<(&'a str, String)>,
        Vec<(&'a str, &'a str)>,
    );
    let rows: Vec<Row<'_>> = vec![
        (
            "sibling subproject helper does not leak",
            "roots: [.]\n",
            vec![
                ("a/pyproject.toml", project("a")),
                ("b/pyproject.toml", project("b")),
                ("b/helper.py", module("Helper")),
                ("a/main.py", "import helper\n".into()),
                ("b/main.py", "import helper\n".into()),
            ],
            vec![("a/main.py", "helper")],
        ),
        (
            "manifestless siblings do not leak",
            "roots: [.]\n",
            vec![
                ("b/helper.py", module("Helper")),
                ("a/main.py", "import helper\n".into()),
                ("b/main.py", "import helper\n".into()),
            ],
            vec![("a/main.py", "helper")],
        ),
        (
            "own scope definition and typo",
            "roots: [.]\n",
            vec![
                ("pyproject.toml", project("root")),
                ("util.py", module("Util")),
                ("main.py", "import util\nimport utill\n".into()),
            ],
            vec![("main.py", "utill")],
        ),
        (
            "a class sharing no module name explains nothing",
            "roots: [.]\n",
            vec![
                ("pyproject.toml", project("root")),
                ("util.py", module("Widget")),
                ("main.py", "import Widget\n".into()),
            ],
            vec![("main.py", "Widget")],
        ),
        (
            "a nested same-name directory and a missing submodule explain nothing",
            "roots: [.]\n",
            vec![
                ("pyproject.toml", project("root")),
                ("nested/deeper/Widget/util.py", module("Widget")),
                ("pkg/__init__.py", module("Pkg")),
                ("src/space/mod.py", module("Mod")),
                (
                    "main.py",
                    "import Widget\nimport pkg.missing\nimport space\n".into(),
                ),
            ],
            vec![("main.py", "Widget"), ("main.py", "pkg.missing")],
        ),
        (
            "overlapping environments select the first declared, never their union",
            "roots: [.]\n",
            vec![
                ("pyproject.toml", project("root")),
                ("pyrightconfig.json", overlapping.into()),
                ("libs/shared.py", module("Shared")),
                ("other/extra.py", module("Extra")),
                ("app/tools/main.py", "import shared\nimport extra\n".into()),
            ],
            vec![("app/tools/main.py", "extra")],
        ),
        (
            "a non-string JSON environment root drops the environment",
            "roots: [.]\n",
            vec![
                ("pyproject.toml", project("root")),
                (
                    "pyrightconfig.json",
                    r#"{"executionEnvironments":[{"root":5,"extraPaths":["libs"]}]}"#.into(),
                ),
                ("libs/shared.py", module("Shared")),
                ("app/main.py", "import shared\n".into()),
            ],
            vec![("app/main.py", "shared")],
        ),
        (
            "a non-string TOML environment root drops the environment",
            "roots: [.]\n",
            vec![
                ("pyproject.toml", toml_env("root = 5\n")),
                ("libs/shared.py", module("Shared")),
                ("app/main.py", "import shared\n".into()),
            ],
            vec![("app/main.py", "shared")],
        ),
        (
            "a missing environment root drops the environment",
            "roots: [.]\n",
            vec![
                ("pyproject.toml", toml_env("")),
                ("libs/shared.py", module("Shared")),
                ("app/main.py", "import shared\n".into()),
            ],
            vec![("app/main.py", "shared")],
        ),
        (
            "executionEnvironments extraPaths admits the environment root",
            "roots: [.]\n",
            vec![
                ("pyproject.toml", project("root")),
                ("pyrightconfig.json", env_config.into()),
                ("libs/pyproject.toml", project("libs")),
                ("libs/shared.py", module("Shared")),
                ("app/main.py", "import shared\n".into()),
            ],
            vec![],
        ),
        (
            "executionEnvironments extraPaths never reach another environment",
            "roots: [.]\n",
            vec![
                ("pyproject.toml", project("root")),
                ("pyrightconfig.json", env_config.into()),
                ("libs/pyproject.toml", project("libs")),
                ("libs/shared.py", module("Shared")),
                ("other/main.py", "import shared\n".into()),
            ],
            vec![("other/main.py", "shared")],
        ),
        (
            "[tool.pyright] executionEnvironments extraPaths admits the environment root",
            "roots: [.]\n",
            vec![
                ("pyproject.toml", toml_env("root = \"app\"\n")),
                ("libs/pyproject.toml", project("libs")),
                ("libs/shared.py", module("Shared")),
                ("app/main.py", "import shared\n".into()),
                ("other/main.py", "import shared\n".into()),
            ],
            vec![("other/main.py", "shared")],
        ),
        (
            "same layout without the extra path fails closed",
            "roots: [.]\n",
            vec![
                ("pyproject.toml", project("root")),
                ("libs/pyproject.toml", project("libs")),
                ("libs/shared.py", module("Shared")),
                ("app/main.py", "import shared\n".into()),
            ],
            vec![("app/main.py", "shared")],
        ),
        (
            "linked workspace source root resolves with lint false",
            linked_yaml.as_str(),
            vec![
                ("pyproject.toml", project("root")),
                (
                    "main.py",
                    "import helper\nimport deep\nimport ghost\nimport Widget\nimport pkg.missing\n"
                        .into(),
                ),
            ],
            vec![
                ("main.py", "Widget"),
                ("main.py", "deep"),
                ("main.py", "ghost"),
                ("main.py", "pkg.missing"),
            ],
        ),
        (
            "root lockfile attests a subproject import",
            "roots: [.]\n",
            vec![
                ("uv.lock", uv_lock.into()),
                ("app/pyproject.toml", project("app")),
                ("app/main.py", "import anyio\n".into()),
            ],
            vec![],
        ),
        (
            "a sibling subproject lockfile attests nothing",
            "roots: [.]\n",
            vec![
                ("a/uv.lock", uv_lock.into()),
                ("a/pyproject.toml", project("a")),
                ("b/pyproject.toml", project("b")),
                ("a/main.py", "import anyio\n".into()),
                ("b/main.py", "import anyio\n".into()),
            ],
            vec![("b/main.py", "anyio")],
        ),
    ];
    for (label, yaml, files, expected) in rows {
        let ws = Workspace::new();
        ws.write("acdd.yaml", yaml);
        for (path, source) in &files {
            ws.write(path, source);
        }
        let expected: Vec<(String, String)> = expected
            .into_iter()
            .map(|(path, module)| (path.to_owned(), module.to_owned()))
            .collect();
        assert_eq!(unresolved_imports(&ws), expected, "{label}");
    }
}

/// Root-level manifests join component discovery even when `roots` skips the workspace directory, and only a member
/// that resolves outside the workspace (`..` past the root, or through a symlink) is an out-of-root subproject; a
/// `../sibling` that stays inside the workspace is not.
#[test]
fn manifest_components_include_root_manifests_and_report_out_of_root_members() {
    let ws = FrameworkHarness::persisted(&[
        ("acdd.yaml", "roots: [src, sub, pkg]\n"),
        ("pyproject.toml", "[project]\nname = \"rootpkg\"\n"),
        (
            "Cargo.toml",
            "[workspace]\nmembers = [\"../sibling\", \"inner\"]\n",
        ),
        (
            "sub/Cargo.toml",
            "[workspace]\nmembers = [\"../sibling\"]\n",
        ),
        (
            "pkg/pyproject.toml",
            "[project]\nname = \"pkg\"\n[tool.uv.workspace]\nmembers = [\"../../outside\", \"link\", \"link/*\", \"../sub\"]\n",
        ),
        ("src/lib.py", "x = 1\n"),
    ]);
    #[cfg(unix)]
    std::os::unix::fs::symlink("/", ws.root().join("pkg/link")).unwrap();
    let adapter = acdd_code::scanner::load_adapter_with_lint(ws.root(), None).unwrap();
    let page = acdd_core::response::QueryOptions {
        limit: 20,
        offset: 0,
        detail: Default::default(),
        generation: None,
    };
    let result =
        acdd_code::scanner::discovery::manifest_components(ws.root(), &adapter, &page, "g")
            .unwrap();
    let names: Vec<_> = result["items"]
        .as_array()
        .unwrap()
        .iter()
        .map(|item| item["name"].as_str())
        .collect();
    assert!(names.contains(&Some("rootpkg")), "{result}");
    let escapes: Vec<_> = result["diagnostics"]
        .as_array()
        .unwrap()
        .iter()
        .map(|d| {
            assert_eq!(d["code"], "out_of_root_subproject", "{result}");
            (
                d["manifest_path"].as_str().unwrap(),
                d["reason"].as_str().unwrap(),
            )
        })
        .collect();
    let mut expected = vec![
        (
            "Cargo.toml",
            "workspace member `../sibling` leaves the workspace root",
        ),
        (
            "pkg/pyproject.toml",
            "workspace member `../../outside` leaves the workspace root",
        ),
    ];
    #[cfg(unix)]
    expected.extend([
        (
            "pkg/pyproject.toml",
            "workspace member `link` leaves the workspace root",
        ),
        (
            "pkg/pyproject.toml",
            "workspace member `link/*` leaves the workspace root",
        ),
    ]);
    assert_eq!(escapes, expected, "{result}");
}

#[test]
fn raw_import_specifier_identity_and_precedence_matrix() {
    type Row<'a> = (&'a str, Vec<(&'a str, &'a str)>, Vec<(&'a str, &'a str)>);
    let mut rows: Vec<Row<'_>> = Vec::new();
    #[cfg(feature = "lang-typescript")]
    rows.extend([
        (
            "node stdlib subpaths pass",
            vec![(
                "src/io.ts",
                "import { readFile } from 'node:fs/promises';\nimport { stat } from 'fs/promises';\nimport { ReadableStream } from 'node:stream/web';\nimport { spec } from 'node:test/reporters';\nimport { DatabaseSync } from 'node:sqlite';\nexport const refs = [readFile, stat, ReadableStream, spec, DatabaseSync];\n",
            )],
            vec![],
        ),
        (
            "invalid node/scoped subpaths fail with raw slash specifier and node pkg never matches node:",
            vec![
                ("package.json", r#"{"dependencies":{"node":"1.0.0"}}"#),
                (
                    "src/bad.ts",
                    "import { a } from 'node:fs/nope';\nimport { b } from 'fs/nope';\nimport { c } from 'node:node:sqlite';\nimport { d } from 'sqlite';\nimport { e } from 'fs-extra/promises';\nimport { f } from '@scope/pkg/subpath';\nexport const refs = [a, b, c, d, e, f];\n",
                ),
            ],
            vec![
                ("src/bad.ts", "@scope/pkg/subpath"),
                ("src/bad.ts", "fs-extra/promises"),
                ("src/bad.ts", "fs/nope"),
                ("src/bad.ts", "node:fs/nope"),
                ("src/bad.ts", "node:node:sqlite"),
                ("src/bad.ts", "sqlite"),
            ],
        ),
        (
            "workspace fs and stream modules win over stdlib",
            vec![
                ("fs.ts", "export const localFs = 1;\n"),
                ("stream/index.ts", "export const localStream = 2;\n"),
                (
                    "src/app.ts",
                    "import { localFs } from 'fs';\nimport { localStream } from 'stream';\nimport { readFile } from 'node:fs/promises';\nexport const refs = [localFs, localStream, readFile];\n",
                ),
            ],
            vec![],
        ),
        (
            "nested package workspace imports with .js and .vue extensions resolve",
            vec![
                ("package.json", r#"{"name":"root"}"#),
                (
                    "web/package.json",
                    r#"{"name":"web","dependencies":{"vue":"3"}}"#,
                ),
                ("web/src/lib/foo.ts", "export const foo = 1;\n"),
                ("web/lib/bar.js", "export const bar = 2;\n"),
                #[cfg(feature = "lang-vue")]
                (
                    "web/components/Foo.vue",
                    "<script setup lang=\"ts\">export const vueFoo = 3;</script>\n",
                ),
                (
                    "web/src/app.ts",
                    #[cfg(feature = "lang-vue")]
                    "import { foo } from 'src/lib/foo.js';\nimport { foo as foo2 } from 'src/lib/foo';\nimport { bar } from 'lib/bar.js';\nimport { bar as bar2 } from 'lib/bar';\nimport Foo from 'components/Foo.vue';\nexport const refs = [foo, foo2, bar, bar2, Foo];\n",
                    #[cfg(not(feature = "lang-vue"))]
                    "import { foo } from 'src/lib/foo.js';\nimport { foo as foo2 } from 'src/lib/foo';\nimport { bar } from 'lib/bar.js';\nimport { bar as bar2 } from 'lib/bar';\nexport const refs = [foo, foo2, bar, bar2];\n",
                ),
            ],
            vec![],
        ),
    ]);
    #[cfg(feature = "lang-ruby")]
    rows.push((
        "ruby workspace require with .rb extension resolves",
        vec![
            ("rb/Gemfile", "source 'https://rubygems.org'\n"),
            ("rb/lib/util/str.rb", "module Str; end\n"),
            ("rb/app.rb", "require 'lib/util/str.rb'\n"),
        ],
        vec![],
    ));
    #[cfg(feature = "lang-csharp")]
    rows.push((
        "csharp root csproj RootNamespace block-scoped namespace resolves",
        vec![
            (
                "Acme.csproj",
                "<Project Sdk=\"Microsoft.NET.Sdk\"><PropertyGroup><RootNamespace>Acme</RootNamespace></PropertyGroup></Project>\n",
            ),
            (
                "Models/U.cs",
                "namespace Acme.Models { public class U {} }\n",
            ),
            (
                "M.cs",
                "using Acme.Models; namespace Acme { class M { U u; } }\n",
            ),
        ],
        vec![],
    ));
    #[cfg(feature = "lang-go")]
    rows.push((
        "go stdlib passes and missing module keeps slashes",
        vec![
            ("go.mod", "module example.com/app\n"),
            (
                "main.go",
                "package main\n\nimport (\n\t\"net/http\"\n\t\"encoding/json\"\n\t\"database/sql\"\n\t\"github.com/acme/missing/sub\"\n)\n\nfunc main() { _, _, _, _ = http.StatusOK, json.Marshal, sql.Open, sub.Run }\n",
            ),
        ],
        vec![("main.go", "github.com/acme/missing/sub")],
    ));
    #[cfg(any(feature = "lang-c", feature = "lang-cpp"))]
    rows.push((
        "c/cpp system and declared headers pass, undeclared keeps raw slash",
        vec![
            ("CMakeLists.txt", "find_package(openssl REQUIRED)\n"),
            (
                "src/main.c",
                "#include <sys/types.h>\n#include <arpa/inet.h>\n#include <openssl/ssl.h>\n#include <missing/foo.h>\n#include \"gone.h\"\nint main(void) { return 0; }\n",
            ),
        ],
        vec![("src/main.c", "missing/foo.h")],
    ));
    for (label, files, expected) in rows {
        let ws = FrameworkHarness::persisted(&files);
        let expected: Vec<(String, String)> = expected
            .into_iter()
            .map(|(p, m)| (p.to_owned(), m.to_owned()))
            .collect();
        assert_eq!(unresolved_imports(&ws), expected, "{label}");
        if label == "workspace fs and stream modules win over stdlib" {
            let conn = ws.open();
            let targets = query_rows(
                &conn,
                "SELECT DISTINCT dp.path FROM edge_occurrences e JOIN nodes s ON s.node_hash=e.src_hash JOIN path_dictionary sp ON sp.path_id=s.path_id JOIN nodes d ON d.node_hash=e.dst_hash JOIN path_dictionary dp ON dp.path_id=d.path_id WHERE e.kind='imports' AND sp.path='src/app.ts' AND d.kind='module' ORDER BY 1",
            );
            assert_eq!(targets, ["fs.ts", "stream/index.ts"], "{label}");
        }
    }
}

/// A primary-workspace template `{% load %}` resolves a tag library exported by a linked workspace; a library the
/// primary scope defines itself wins over linked exports, and two linked exports of one name stay ambiguous.
#[cfg(feature = "lang-python")]
#[test]
fn linked_workspace_template_library_stitches_load() {
    const LIBRARY: &str = "from django import template\nregister = template.Library()\n\n@register.simple_tag\ndef shout(value):\n    return value\n";
    // (label, linked workspaces exporting `shared_tags`, local export, expected coverage status, exact provider path)
    let rows = [
        ("no export stays unresolved", 0, false, "unresolved", None),
        (
            "one linked export resolves",
            1,
            false,
            "resolved",
            Some("[tags0]/templatetags/shared_tags.py"),
        ),
        (
            "local export wins over linked",
            1,
            true,
            "resolved",
            Some("templatetags/shared_tags.py"),
        ),
        (
            "two linked exports are ambiguous",
            2,
            false,
            "ambiguous",
            None,
        ),
    ];
    for (label, exports, local, expected, provider) in rows {
        let linked: Vec<Workspace> = (0..exports.max(1))
            .map(|index| {
                let linked = Workspace::new();
                linked.write(
                    "pyproject.toml",
                    "[project]\nname = \"tags\"\ndependencies = [\"django\"]\n",
                );
                if index < exports {
                    linked.write("templatetags/shared_tags.py", LIBRARY);
                }
                linked
            })
            .collect();
        let entries: String = linked
            .iter()
            .enumerate()
            .map(|(index, linked)| {
                format!(
                    "  - name: tags{index}\n    path: '{}'\n    roots: [.]\n",
                    linked.root().display()
                )
            })
            .collect();
        let ws = Workspace::new();
        ws.write(
            "acdd.yaml",
            &format!("roots: [.]\nlinked_workspaces:\n{entries}"),
        );
        ws.write(
            "pyproject.toml",
            "[project]\nname = \"site\"\ndependencies = [\"django\"]\n",
        );
        if local {
            ws.write("templatetags/shared_tags.py", LIBRARY);
        }
        ws.write(
            "templates/page.html",
            "{% load shared_tags %}\n{% shout 'x' %}\n",
        );
        ws.build();
        let conn = ws.open();
        let status = coverage_statuses_for_path(&conn, "templates/page.html", "shared_tags");
        assert_eq!(status, [expected], "{label}");
        // The load targets the library module and the tag its registered function, and nothing else.
        let targets = query_rows(
            &conn,
            "SELECT DISTINCT e.kind||' '||dp.path||' '||d.kind FROM edge_occurrences e JOIN nodes s ON s.node_hash=e.src_hash JOIN path_dictionary sp ON sp.path_id=s.path_id JOIN nodes d ON d.node_hash=e.dst_hash JOIN path_dictionary dp ON dp.path_id=d.path_id WHERE sp.path='templates/page.html' AND dp.path LIKE '%.py' ORDER BY 1",
        );
        let expected: Vec<String> = provider
            .into_iter()
            .flat_map(|path| {
                [
                    format!("imports {path} module"),
                    format!("references {path} function"),
                ]
            })
            .collect();
        assert_eq!(targets, expected, "{label}");
    }
}
