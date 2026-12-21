use crate::cache_fixture::{entries, global_copies, CacheFixture, RebuildCause};
use crate::harness::McpTestHarness;
use acdd_index::pipeline;
use serde_json::json;

#[test]
fn mcp_cold_and_adapter_rebuilds_keep_extractions_in_the_session_cache() {
    let workspace = CacheFixture::new();
    let directory = workspace.path(".acdd/extraction-cache");
    let mut client = McpTestHarness::new(&workspace).expect("MCP initialize");
    for changed in [false, true] {
        if changed {
            workspace.clear_cache();
            workspace.write("acdd.yaml", "roots: [src]\nadapter_version: changed\n");
        }
        let result = client
            .payload("code_map_overview", json!({}))
            .expect("MCP tool should succeed");
        assert_eq!(result["freshness"]["refresh"], "rebuild");
        let cached = entries(&directory);
        assert!(!cached.is_empty(), "adapter_changed={changed}");
        assert!(global_copies(&cached).is_empty(), "{cached:?}");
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
fn shared_server_constructor_keeps_cold_admission_in_the_workspace_cache() {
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
    let cached = entries(&workspace.path(".acdd/extraction-cache"));
    assert!(!cached.is_empty());
    assert!(global_copies(&cached).is_empty(), "{cached:?}");
}

fn assert_isolated_cache(workspace: &CacheFixture, directory: &std::path::Path, label: &str) {
    let cached = entries(directory);
    assert!(!cached.is_empty(), "{label}");
    assert!(global_copies(&cached).is_empty(), "{label}: {cached:?}");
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
        workspace.clear_cache();
        workspace.write("requirements.txt", "requests>=2.1\n");
    }
    let cached = std::thread::scope(|scope| {
        let handles = [&first, &second].map(|workspace| {
            scope.spawn(move || {
                workspace.delta(&["src/main.rs"]);
                entries(&workspace.path(".acdd/extraction-cache"))
            })
        });
        handles.map(|handle| handle.join().unwrap())
    });
    assert!(!cached[0].is_empty());
    assert_eq!(cached[0], cached[1]);
    assert!(global_copies(&cached[0]).is_empty());
    assert_ne!(
        first.path(".acdd/extraction-cache"),
        second.path(".acdd/extraction-cache")
    );
}

#[test]
fn cli_build_and_query_auto_build_capture_output_with_local_extraction_caches() {
    for args in [vec!["build"], vec!["query", "overview"]] {
        let workspace = CacheFixture::new();
        let mut json_args = vec!["--format", "json"];
        json_args.extend_from_slice(&args);
        let output = crate::common::cli::run_cli(&workspace, &json_args);
        crate::common::assertions::assert_command_succeeded(&output);
        assert!(serde_json::from_slice::<serde_json::Value>(&output.stdout)
            .unwrap()
            .is_object());
        let cached = entries(&workspace.path(".acdd/extraction-cache"));
        assert!(!cached.is_empty(), "{args:?}");
        assert!(global_copies(&cached).is_empty(), "{args:?}: {cached:?}");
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

fn assert_mcp_rebuild_keeps_session_cache(source_inventory: bool) {
    let workspace = CacheFixture::new();
    let mut client = McpTestHarness::new(&workspace).expect("MCP initialize");
    client
        .payload("code_map_overview", json!({}))
        .expect("MCP tool should succeed");
    let directory = workspace.path(".acdd/extraction-cache");
    workspace.clear_cache();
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
    let cached = entries(&directory);
    assert!(
        !cached.is_empty(),
        "MCP source_inventory={source_inventory}"
    );
    assert!(
        global_copies(&cached).is_empty(),
        "MCP source_inventory={source_inventory}: {cached:?}"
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
fn mcp_manifest_rebuild_keeps_the_session_cache() {
    assert_mcp_rebuild_keeps_session_cache(false);
}

#[test]
fn mcp_source_inventory_rebuild_keeps_the_session_cache() {
    assert_mcp_rebuild_keeps_session_cache(true);
}

#[test]
fn an_unwritable_explicit_cache_remains_best_effort_without_global_fallback() {
    let first = CacheFixture::new();
    let mut client = McpTestHarness::new(&first).expect("MCP initialize");
    client
        .payload("code_map_overview", json!({}))
        .expect("MCP tool should succeed");
    let expected_entries = entries(&first.path(".acdd/extraction-cache"));
    assert!(!expected_entries.is_empty());
    let blocked = CacheFixture::new();
    blocked.copy_source_from(&first);
    blocked.write(".acdd/extraction-cache", "blocked cache\n");
    client.finish().expect("server must finish successfully");
    let mut client = McpTestHarness::new(&blocked).expect("MCP initialize");
    assert_eq!(
        client
            .payload("acdd_search", json!({"pattern":"isolated","exact":true}))
            .expect("MCP tool should succeed")["nodes"]["total"],
        1
    );
    assert_eq!(
        std::fs::read(blocked.path(".acdd/extraction-cache")).unwrap(),
        b"blocked cache\n"
    );
    assert!(global_copies(&expected_entries).is_empty());
    client.finish().expect("server must finish successfully");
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
        .expect("MCP tool should succeed");
    assert_eq!(result["nodes"]["total"], 1, "{result}");
    let cached = entries(&workspace.path(".acdd/extraction-cache"));
    assert!(!cached.is_empty());
    assert!(global_copies(&cached).is_empty());
    assert!(!linked.join(".acdd/extraction-cache").exists());
    assert!(
        !linked.join(".acdd/code-map.sqlite").exists(),
        "linked worktree MCP query must not create a full per-worktree code-map.sqlite"
    );
    // Warm-cache primary rebuild while overlay file identity stays unchanged:
    // the server must detect primary drift, refresh cleanly, and never create a local DB.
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
    assert!(
        !linked.join(".acdd/code-map.sqlite").exists(),
        "primary rebuild must not trigger local linked DB creation"
    );
    assert_ne!(
        std::fs::read(&overlay_path).expect("read overlay after"),
        overlay_bytes_before,
        "overlay should be re-anchored after primary rebuild"
    );
    client.finish().expect("server must finish successfully");
}
