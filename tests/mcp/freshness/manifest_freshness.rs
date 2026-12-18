use super::*;
use acdd_core::contracts::facts::UnresolvedReason;

fn discovery_package_fixture() -> anyhow::Result<(Workspace, Workspace, McpTestHarness)> {
    let linked_packages = Workspace::with_files(&[(
        "weird+%#1/pyproject.toml",
        "[project]\nname = 'linked-manifest-package'\n",
    )]);
    let packages = Workspace::with_files(&[
        (
            "rust/Cargo.toml",
            "[package]\nname = 'manifest-cargo-package'\nversion = '0.1.0'\ndescription = 'Declared crate description'\n",
        ),
        (
            "python/pyproject.toml",
            "[project]\nname = 'manifest-python-package'\nversion = '0.1.0'\ndescription = 'Declared Python description'\n",
        ),
        (
            "poetry/pyproject.toml",
            "[tool.poetry]\nname = 'manifest-poetry-package'\nversion = '0.1.0'\ndescription = 'Declared Poetry description'\n",
        ),
        (
            "javascript/package.json",
            "{\"name\":\"manifest-npm-workspace\",\"workspaces\":[\"packages/*\"]}",
        ),
        (
            "javascript/packages/child/package.json",
            "{\"name\":\"manifest-npm-child\",\"description\":\"Declared npm description\"}",
        ),
        (
            "pnpm/package.json",
            "{\"name\":\"manifest-pnpm-workspace\"}",
        ),
        ("pnpm/pnpm-workspace.yaml", "packages:\n  - 'packages/*'\n"),
        (
            "pnpm/packages/child/package.json",
            "{\"name\":\"manifest-pnpm-child\"}",
        ),
        (
            "yarn/package.json",
            "{\"name\":\"manifest-yarn-workspace\",\"workspaces\":[\"packages/*\"]}",
        ),
        ("yarn/yarn.lock", "# yarn lockfile v1\n"),
        (
            "yarn/packages/child/package.json",
            "{\"name\":\"manifest-yarn-child\"}",
        ),
        (
            "go/go.mod",
            "module example.org/manifest-go-module\n\ngo 1.22\n",
        ),
        ("directory-only/unit.py", "def directory_marker(): pass\n"),
        ("broken/Cargo.toml", "this is not valid TOML = [\n"),
        (
            "unsupported/pyproject.toml",
            "[tool.black]\nline-length = 88\n",
        ),
        (
            "configured-ignored/Cargo.toml",
            "[package]\nname='configured-ignored-package'\nversion='0.1.0'\n",
        ),
        (
            "gitignored/Cargo.toml",
            "[package]\nname='gitignored-package'\nversion='0.1.0'\n",
        ),
        (
            "docs/guide.md",
            "---\ntitle: Discovery documentation hub\ndoc_type: guide\n---\n# Discovery documentation hub\nDeclared guide.\n",
        ),
        (
            "docs/milestones/010-discovery.md",
            "---\nid: m-discovery-fixture\ntitle: Discovery active milestone\ndoc_type: milestone\nstatus: active\n---\n# Discovery active milestone\n",
        ),
        (".gitignore", "gitignored/\n.acdd/\n"),
        (
            ".acdd/workflows/default.yaml",
            "version: 2\ngit:\n  isolation: in_place\n  worktrees: manual\nagents:\n  worker: { mode: subagent }\ngates:\n  - id: verify\n    agent: worker\n    proof: none\n",
        ),
    ]);
    packages.write(
        "acdd.yaml",
        &format!(
            "specs:\n  milestones:\n    path: docs/milestones\nignore: [configured-ignored]\nlinked_workspaces:\n  - name: library\n    path: '{}'\n    roots: [.]\n",
            linked_packages.root().display()
        ),
    );
    packages.seed_git()?;
    let start = crate::cli::run_cli_json(
        &packages,
        &[
            "start",
            "docs/milestones/010-discovery.md",
            "--in-place",
            "--name",
            "m-discovery-fixture",
        ],
    );
    anyhow::ensure!(
        start.status.success(),
        "discovery fixture start failed: {}",
        String::from_utf8_lossy(&start.stderr)
    );
    drop(crate::harness::build_workspace(&packages));
    let client = McpTestHarness::new(&packages)?;
    Ok((packages, linked_packages, client))
}

#[test]
fn same_server_refreshes_non_source_manifests_outside_source_roots() {
    let ws = Workspace::with_files(&[
        ("acdd.yaml", "roots: [src]\n"),
        (
            "src/consumer.py",
            "import novel_library\ndef run(): return novel_library.fetch()\n",
        ),
    ]);
    let server = in_process_server(&ws);
    let page = acdd_core::response::QueryOptions::resolve(
        &acdd_core::response::ResponsePolicy::default(),
        Some(10),
        0,
        None,
        None,
    )
    .unwrap();
    let opts = acdd_index::db::traversal::GraphQueryOptions {
        lint: None,
        depth: 1,
        direction: acdd_index::db::traversal::ImpactDirection::Inbound,
        coverage: acdd_core::response::CoverageOptions::default(),
        page: &page,
    };
    let evidence = || {
        server
            .read(|reader| {
                let ev = reader.query_with_path_options(
                    "sql",
                    Some("SELECT status,reason_id,(SELECT evidence FROM coverage_evidence WHERE evidence_id=resolution_coverage.evidence_id) AS ev FROM resolution_coverage WHERE (SELECT expression FROM coverage_expressions WHERE expression_id=resolution_coverage.expression_id)='novel_library'"),
                    None,
                    &opts,
                )?;
                Ok(json!({
                    "row": ev["rows"]["items"][0].clone(),
                    "manifest_digest": reader.manifest_digest()?,
                }))
            })
            .unwrap()
    };
    let before = evidence();
    let typed = json!({"status": "external", "reason_id": UnresolvedReason::MissingIndexedImport.id(), "ev": "novel_library"});
    assert_eq!(before["row"], typed);
    ws.write("requirements-dev.txt", "novel_library>=1\n");
    invalidate_mcp_connection_cache(&server.db).unwrap();
    let after = evidence();
    assert_eq!(after["row"], typed);
    assert_ne!(before["manifest_digest"], after["manifest_digest"]);
    assert_eq!(after["freshness"]["refresh"], "rebuild");
    fs::remove_file(ws.path("requirements-dev.txt")).unwrap();
    invalidate_mcp_connection_cache(&server.db).unwrap();
    let removed = evidence();
    assert_eq!(removed["manifest_digest"], before["manifest_digest"]);
    assert_eq!(removed["row"], typed);
}

#[test]
fn discovery_package_overview_and_manifest_components_contract() {
    let mut missing = Vec::new();
    let (packages, linked_packages, mut client) =
        discovery_package_fixture().expect("manifest discovery fixture");
    let hub = client
        .payload("get_doc", json!({"path_or_id":"docs/guide.md"}))
        .expect("MCP tool should succeed");
    let hub_line = hub["sections"]["items"][0]["line"].as_u64().unwrap();
    let overview = client
        .payload("code_map_overview", json!({"limit":100}))
        .expect("MCP tool should succeed");
    assert_eq!(
        overview["discovery"]["active_runs"]["availability"],
        "available"
    );
    let run = overview["discovery"]["active_runs"]["items"]
        .as_array()
        .unwrap()
        .iter()
        .find(|item| item["run_name"] == "m-discovery-fixture")
        .expect("canonical active run row");
    assert_eq!(run["status"], "active");
    assert_eq!(run["spec_path"], "docs/milestones/010-discovery.md");
    let (_, response) = client
        .call(
            "code_map_overview",
            serde_json::json!({"limit":100,"file_uris":true,"format":"markdown"}),
        )
        .expect("MCP transport");
    assert_ne!(response["result"]["isError"], true, "{response}");
    let package_markdown = response["result"]["content"][0]["text"].as_str().unwrap();
    for expected in [
        "manifest-cargo-package",
        "manifest-python-package",
        "manifest-poetry-package",
        "manifest-npm-workspace",
        "manifest-npm-child",
        "manifest-pnpm-workspace",
        "manifest-pnpm-child",
        "manifest-yarn-workspace",
        "manifest-yarn-child",
        "example.org/manifest-go-module",
        "linked-manifest-package",
        "Discovery documentation hub",
        "m-discovery-fixture",
        "status=`active`",
    ] {
        if !package_markdown.contains(expected) {
            missing.push(format!(
                "overview must supply actual admitted manifest/hub identity {expected:?}"
            ));
        }
    }
    for (path, line) in [("docs/guide.md", Some(hub_line)), ("rust", None)] {
        let coordinate = packages.file_uri(path, line.map(|line| line.try_into().unwrap()));
        if !package_markdown.contains(&coordinate) {
            missing.push(format!(
                "overview must resolve the actual coordinate {coordinate}"
            ));
        }
    }
    assert!(!package_markdown.contains("configured-ignored-package"));
    assert!(!package_markdown.contains("gitignored-package"));
    let directory_section = package_markdown
        .split("## Directory components")
        .nth(1)
        .and_then(|section| section.split("\n## ").next())
        .expect("overview directory components section");
    assert!(directory_section.contains("directory-only"));
    let manifest_section = package_markdown
        .split("## Manifest components")
        .nth(1)
        .and_then(|section| section.split("\n## ").next())
        .expect("overview manifest components section");
    assert!(!manifest_section.contains("directory-only"));
    assert!(!package_markdown.contains("directory_marker"));
    assert!(
        package_markdown.contains("malformed_manifest"),
        "{package_markdown}"
    );
    assert!(
        package_markdown.contains("unsupported_manifest_shape"),
        "{package_markdown}"
    );
    assert!(
        package_markdown.contains(&linked_packages.file_uri("weird+%#1/pyproject.toml", None)),
        "linked manifest URI must resolve against its owning root: {package_markdown}"
    );
    let full_manifest_page = &overview["discovery"]["manifest_components"];
    let linked_manifest = full_manifest_page["items"]
        .as_array()
        .unwrap()
        .iter()
        .find(|item| item["name"] == "linked-manifest-package")
        .expect("linked package identity comes from its admitted manifest");
    assert_eq!(linked_manifest["workspace"], "library");
    assert_eq!(linked_manifest["root"], "weird+%#1");
    assert_eq!(linked_manifest["manifest_path"], "weird+%#1/pyproject.toml");

    let (_, scoped_overview_response) = client
        .call(
            "code_map_overview",
            serde_json::json!({"aspects":["manifest_components"],"limit":1,"format":"markdown"}),
        )
        .expect("MCP transport");
    assert_ne!(scoped_overview_response["result"]["isError"], true);
    let scoped_overview = scoped_overview_response["result"]["content"][0]["text"]
        .as_str()
        .expect("aspect-scoped overview Markdown");
    let manifest_continuation = scoped_overview
        .lines()
        .find(|line| line.starts_with("Continue manifest components "))
        .expect("bounded manifest page continuation");
    assert!(
        manifest_continuation.contains("aspects=[\"manifest_components\"]"),
        "overview continuation must retain its aspect selection: {manifest_continuation}"
    );

    let first_page = client
        .payload("code_map_overview", json!({"limit":1}))
        .expect("MCP tool should succeed");
    let components = &first_page["discovery"]["manifest_components"];
    assert_eq!(components["availability"], "available");
    assert_eq!(components["items"].as_array().unwrap().len(), 1);
    assert_eq!(components["limit"], 1);
    assert!(components["has_more"].as_bool().unwrap());
    assert_eq!(components["next_offset"], 1);
    assert_eq!(components["diagnostics_available"], true);
    assert_eq!(components["diagnostics"].as_array().unwrap().len(), 1);
    assert_eq!(components["diagnostic_total"], 2);
    assert_eq!(components["diagnostics_truncated"], true);
    let next_page = client
        .payload(
            "code_map_overview",
            json!({"limit":1,"offset":1,"generation":components["generation"]}),
        )
        .expect("MCP tool should succeed");
    let next_components = &next_page["discovery"]["manifest_components"];
    assert_eq!(next_components["total"], components["total"]);
    assert_eq!(next_components["offset"], 1);
    assert_ne!(next_components["items"][0], components["items"][0]);
    assert!(
        missing.is_empty(),
        "discovery composition contract: {}\n\n{package_markdown}",
        missing.join("\n"),
    );
    client.finish().expect("server must finish successfully");
}

#[test]
fn manifest_component_count_limit_reports_unavailable() {
    let mut bounded_client = McpTestHarness::indexed(&[
        ("acdd.yaml", "roots: [src]\nlimits:\n  max_files: 1\n"),
        ("src/app.py", "def app(): pass\n"),
        ("src/a/requirements.txt", "bounded-a>=1.0\n"),
        ("src/b/requirements.txt", "bounded-b>=1.0\n"),
    ])
    .expect("MCP initialize");
    let bounded_overview = bounded_client
        .payload("code_map_overview", json!({"limit":10}))
        .expect("MCP tool should succeed");
    assert_eq!(
        bounded_overview["discovery"]["manifest_components"]["availability"],
        "unavailable"
    );
    assert_eq!(
        bounded_overview["discovery"]["manifest_components"]["cause"],
        "manifest_file_count_limit"
    );
    bounded_client
        .finish()
        .expect("server must finish successfully");
}

#[test]
fn manifest_changes_trigger_deterministic_rebuild_in_both_admit_and_delta() {
    let ws = Workspace::with_files(&[
        ("acdd.yaml", "roots: [src]\n"),
        ("requirements.txt", "requests>=2.0\n"),
        ("unindexed/requirements.txt", "unindexed_library>=1\n"),
        ("src/app.py", "import requests\n"),
    ]);

    let db = ws.db();
    crate::harness::with_build_permit(|| ws.build_to(&db));
    let initial_digest = crate::sqlite_fixture::manifest_digest_at(&db).unwrap();

    let server = in_process_server(&ws);
    let unchanged = server.read(|_| Ok(json!({}))).unwrap();
    assert_eq!(unchanged["freshness"]["refresh"], "none");
    ws.write("unindexed/requirements.txt", "unindexed_library>=2\n");
    invalidate_mcp_connection_cache(&server.db).unwrap();
    let outside_roots = server.read(|_| Ok(json!({}))).unwrap();
    assert_eq!(outside_roots["freshness"]["refresh"], "none");

    // 1. Change manifest on disk and verify Server::admit performs rebuild
    ws.write("requirements.txt", "requests>=2.1\n");
    let server = in_process_server(&ws);
    let after_admit = server
        .read(|reader| {
            Ok(json!({
                "manifest_digest": reader.manifest_digest()?
            }))
        })
        .unwrap();
    let admit_digest = after_admit["manifest_digest"].as_str().unwrap();
    assert_ne!(admit_digest, initial_digest);

    // 2. Change manifest on disk and verify delta performs rebuild
    ws.write("requirements.txt", "requests>=2.2\n");
    let delta_res = acdd_index::pipeline::delta_with_selection(
        ws.root(),
        &db,
        &[PathBuf::from("src/app.py")],
        None,
        Some(&ws.path(".acdd/extraction-cache")),
    )
    .unwrap();
    assert!(delta_res.is_object());
    let after_delta = crate::sqlite_fixture::manifest_digest_at(&db).unwrap();
    assert_ne!(after_delta, admit_digest);
    assert_ne!(after_delta, initial_digest);
}
