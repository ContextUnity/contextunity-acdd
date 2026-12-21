use crate::cache_fixture::{CacheFixture, RebuildCause};
use crate::harness::McpTestHarness;
use acdd_index::pipeline;
use serde_json::json;

#[test]
fn mcp_cold_and_adapter_rebuilds_succeed_without_extraction_cache_dir() {
    let workspace = CacheFixture::new();
    let directory = workspace.directory();
    let mut client = McpTestHarness::new(&workspace).expect("MCP initialize");
    for changed in [false, true] {
        if changed {
            workspace.write("acdd.yaml", "roots: [src]\nadapter_version: changed\n");
        }
        let result = client
            .payload("code_map_overview", json!({}))
            .expect("MCP tool should succeed");
        assert_eq!(result["freshness"]["refresh"], "rebuild");
        assert!(
            !directory.exists(),
            "retired ExtractionCache directory must not be created (adapter_changed={changed})"
        );
        assert_eq!(
            client
                .payload("acdd_search", json!({"pattern":"isolated","exact":true}))
                .expect("MCP tool should succeed")["nodes"]["total"],
            1
        );
    }
    client.finish().expect("server must finish successfully");
}

#[test]
fn shared_server_constructor_cold_admission_creates_no_extraction_cache_dir() {
    let workspace = CacheFixture::new();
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
    let symbols = crate::common::mcp_client::in_process_server(&workspace)
        .read(|reader| {
            let res = reader.query_with_path_options(
                "sql",
                Some("SELECT count(*) AS cnt FROM nodes WHERE name='isolated'"),
                None,
                &opts,
            )?;
            Ok(serde_json::json!({"symbols": res["rows"]["items"][0]["cnt"]}))
        })
        .expect("admit real shared server");
    assert_eq!(symbols["symbols"], 1);
    assert!(workspace.db().is_file());
    assert!(!workspace.directory().exists());
}

fn assert_isolated_cache(workspace: &CacheFixture, directory: &std::path::Path, label: &str) {
    assert!(
        workspace.db().is_file(),
        "{label}: rebuilt index database must exist"
    );
    assert!(
        !directory.exists(),
        "{label}: retired ExtractionCache directory must not be created"
    );
    assert_eq!(workspace.isolated_symbol_count().unwrap(), 1, "{label}");
}

fn prepare_fallback_case(case: RebuildCause) -> (CacheFixture, std::path::PathBuf, &'static str) {
    let workspace = CacheFixture::new();
    workspace.prepare_fallback(case);
    let directory = workspace.directory();
    (workspace, directory, case.changed_path())
}

#[test]
fn every_delta_rebuild_fallback_preserves_the_explicit_cache_directory() {
    for case in RebuildCause::ALL {
        let (workspace, directory, changed) = prepare_fallback_case(case);
        let result = pipeline::delta_with_selection(
            workspace.root(),
            &workspace.db(),
            &[changed.into()],
            None,
            Some(&directory),
        )
        .unwrap();
        assert!(result.is_object(), "{case:?}: {result}");
        assert_isolated_cache(&workspace, &directory, &format!("{case:?}"));
    }
}

#[test]
fn concurrent_workspace_delta_fallbacks_use_distinct_local_caches() {
    let first = CacheFixture::new();
    let second = CacheFixture::new();
    second.copy_source_from(&first);
    for workspace in [&first, &second] {
        workspace.build();
        workspace.write("requirements.txt", "requests>=2.1\n");
    }
    let counts = std::thread::scope(|scope| {
        let handles = [&first, &second].map(|workspace| {
            scope.spawn(move || {
                workspace.delta(&["src/main.rs"]);
                (
                    workspace.isolated_symbol_count().unwrap(),
                    workspace.directory().exists(),
                )
            })
        });
        handles.map(|handle| handle.join().unwrap())
    });
    assert_eq!(counts[0].0, 1);
    assert_eq!(counts[1].0, 1);
    assert!(!counts[0].1);
    assert!(!counts[1].1);
    assert_ne!(first.db(), second.db());
}

#[test]
fn cli_build_and_query_auto_build_succeed_without_extraction_cache() {
    for args in [vec!["build"], vec!["query", "overview"]] {
        let workspace = CacheFixture::new();
        let mut json_args = vec!["--format", "json"];
        json_args.extend_from_slice(&args);
        let output = crate::common::cli::run_cli(&workspace, &json_args);
        crate::common::assertions::assert_command_succeeded(&output);
        assert!(serde_json::from_slice::<serde_json::Value>(&output.stdout)
            .unwrap()
            .is_object());
        assert!(!workspace.directory().exists(), "{args:?}");
        assert_eq!(workspace.isolated_symbol_count().unwrap(), 1);
    }
}

#[test]
fn cli_delta_fallbacks_write_only_the_configured_workspace_cache() {
    for case in RebuildCause::ALL {
        let (workspace, directory, changed) = prepare_fallback_case(case);
        let output = crate::common::cli::run_cli(
            &workspace,
            &["--format", "json", "delta", "--modified", changed],
        );
        crate::common::assertions::assert_command_succeeded(&output);
        assert!(serde_json::from_slice::<serde_json::Value>(&output.stdout)
            .unwrap()
            .is_object());
        assert_isolated_cache(&workspace, &directory, &format!("CLI {case:?}"));
    }
}

fn assert_mcp_rebuild_parity(source_inventory: bool) {
    let workspace = CacheFixture::new();
    let mut client = McpTestHarness::new(&workspace).expect("MCP initialize");
    client
        .payload("code_map_overview", json!({}))
        .expect("MCP tool should succeed");
    let directory = workspace.directory();
    if !source_inventory {
        workspace.write("requirements.txt", "requests>=2.1\n");
    } else {
        workspace.remove("src/main.rs");
        std::fs::create_dir(workspace.path("src/main.rs")).unwrap();
        workspace.write(
            "src/new.rs",
            &format!(
                "pub fn refreshed() {{ let identity = {:?}; }}\n",
                workspace.root()
            ),
        );
    }
    crate::common::mcp_client::invalidate_mcp_connection_cache(&workspace.db()).unwrap();
    let result = client
        .payload("code_map_overview", json!({}))
        .expect("MCP tool should succeed");
    assert_eq!(
        result["freshness"]["refresh"], "rebuild",
        "source_inventory={source_inventory}: {result}"
    );
    assert!(
        !directory.exists(),
        "MCP source_inventory={source_inventory}"
    );
    let symbol = if !source_inventory {
        "isolated"
    } else {
        "refreshed"
    };
    assert_eq!(
        client
            .payload("acdd_search", json!({"pattern":symbol,"exact":true}))
            .expect("MCP tool should succeed")["nodes"]["total"],
        1
    );
    if source_inventory {
        assert_eq!(
            client
                .payload("acdd_search", json!({"pattern":"isolated","exact":true}))
                .expect("MCP tool should succeed")["nodes"]["total"],
            0
        );
    }
    client.finish().expect("server must finish successfully");
}

#[test]
fn mcp_manifest_rebuild_succeeds_without_extraction_cache() {
    assert_mcp_rebuild_parity(false);
}

#[test]
fn mcp_source_inventory_rebuild_succeeds_without_extraction_cache() {
    assert_mcp_rebuild_parity(true);
}

#[test]
fn selected_git_worktrees_keep_the_explicit_session_cache() {
    let workspace = CacheFixture::new();
    workspace.seed_git().expect("seed real Git baseline");
    let linked = workspace.path(".worktrees/049-cache");
    workspace
        .run_git(&[
            "worktree",
            "add",
            "--detach",
            linked
                .to_str()
                .expect("worktree path should be valid UTF-8"),
        ])
        .expect("create real selected worktree");
    // Place a stale legacy per-worktree DB on disk; it must be ignored and untouched.
    let stale_wt_db = linked.join(".acdd/code-map.sqlite");
    std::fs::create_dir_all(stale_wt_db.parent().unwrap()).unwrap();
    let stale_marker = b"stale-legacy-worktree-db-marker";
    std::fs::write(&stale_wt_db, stale_marker).unwrap();
    workspace.write(
        ".worktrees/049-cache/src/main.rs",
        &format!("pub fn selected() {{ let identity = {:?}; }}\n", linked),
    );
    let mut client = McpTestHarness::new(&workspace).expect("MCP initialize");
    // Build the primary index first (linked worktree overlays require a primary base).
    let _primary_search = client
        .payload("acdd_search", json!({"pattern":"main","exact":true}))
        .expect("primary MCP search should build base index");
    let result = client
        .payload(
            "acdd_search",
            json!({"pattern":"selected","exact":true,"worktree":"49"}),
        )
        .expect("MCP tool should succeed despite stale legacy worktree DB");
    assert_eq!(result["nodes"]["total"], 1, "{result}");
    assert!(workspace.db().is_file(), "primary code-map must exist");
    assert!(!workspace.directory().exists());
    assert!(!linked.join(".acdd/extraction-cache").exists());
    assert_eq!(
        std::fs::read(&stale_wt_db).unwrap(),
        stale_marker,
        "stale legacy <wt>/.acdd/code-map.sqlite must remain untouched and never shadow overlay"
    );
    // Warm-cache primary rebuild while overlay file identity stays unchanged:
    // the server must detect primary drift, refresh cleanly, and leave stale DB untouched.
    let overlay_path =
        acdd_index::db::facade::overlay::overlay_path_for_worktree(workspace.root(), &linked)
            .expect("overlay path");
    assert!(overlay_path.is_file(), "overlay must exist after query");
    let overlay_bytes_before = std::fs::read(&overlay_path).expect("read overlay before");
    workspace.write(
        "src/primary_only.rs",
        "pub fn primary_only_after_rebuild() {}\n",
    );
    workspace.build();
    let refreshed = client
        .payload(
            "acdd_search",
            json!({"pattern":"selected","exact":true,"worktree":"49"}),
        )
        .expect("linked query after primary rebuild should succeed");
    assert_eq!(refreshed["nodes"]["total"], 1, "{refreshed}");
    assert_eq!(
        std::fs::read(&stale_wt_db).unwrap(),
        stale_marker,
        "primary rebuild must not overwrite stale legacy local DB"
    );
    assert_ne!(
        std::fs::read(&overlay_path).expect("read overlay after"),
        overlay_bytes_before,
        "overlay should be re-anchored after primary rebuild"
    );
    client.finish().expect("server must finish successfully");
}
