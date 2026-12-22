use super::*;

fn check_invalid_format_overview(
    client: &mut McpTestHarness,
    mut arguments: Value,
    invalid_format: &Value,
    context: &str,
    failures: &mut Vec<String>,
) {
    arguments["format"] = invalid_format.clone();
    let (wire_bytes, response) = client
        .call("code_map_overview", arguments)
        .expect("MCP transport");
    let is_error = response["result"]["isError"] == true;
    let error_code = response["result"]["content"][0]["text"]
        .as_str()
        .and_then(|text| serde_json::from_str::<Value>(text).ok())
        .and_then(|value| value["error"]["code"].as_str().map(str::to_owned))
        .unwrap_or_default();
    if wire_bytes > 1024 || !is_error || error_code != "INVALID_FORMAT" {
        failures.push(format!(
            "{context}: {wire_bytes} wire bytes, isError={is_error}, code={error_code:?}"
        ));
    }
}

fn overview_workspace_root(v: &Value) -> String {
    crate::json_array(&v["metadata"])
        .iter()
        .find(|item| item["key"] == "workspace_root")
        .unwrap()["value"]
        .as_str()
        .unwrap()
        .to_string()
}

fn claim_worktree_fixture() -> (
    Workspace,
    std::path::PathBuf,
    std::path::PathBuf,
    McpTestHarness,
) {
    let workspace = Workspace::with_files(&[
        ("acdd.yaml", "roots:\n  - src\n"),
        ("src/main.rs", "pub fn primary_func() {}\n"),
    ]);
    std::fs::create_dir_all(workspace.path("src")).unwrap();

    let worktree_dir = workspace.path(".worktrees/021-task");
    std::fs::create_dir_all(worktree_dir.join("src")).unwrap();
    std::fs::write(
        worktree_dir.join("src/semantic.rs"),
        "pub fn semantic_worktree_func() {}\n",
    )
    .unwrap();
    let selected_config = worktree_dir.join("acdd.yaml");
    std::fs::write(&selected_config, "roots: [src]\n").unwrap();

    let client = McpTestHarness::new(&workspace).expect("MCP initialize");
    (workspace, worktree_dir, selected_config, client)
}

#[test]
fn mcp_worktree_selectors_preserve_primary_aliases_and_ignore_claims() {
    let (workspace, worktree_dir, selected_config, mut client) = claim_worktree_fixture();

    // 1. Without claim and without worktree parameter -> returns primary workspace
    let overview_primary = client
        .payload(
            "code_map_overview",
            json!({"aspects":["counts","metadata"]}),
        )
        .expect("MCP tool should succeed");
    assert_eq!(
        overview_workspace_root(&overview_primary),
        workspace.root().canonicalize().unwrap().to_str().unwrap()
    );

    // 2. Explicit worktree parameter -> scopes to worktree and auto-indexes
    let wt_str = worktree_dir.to_str().unwrap();
    let selected_index = worktree_dir.join(".acdd/code-map.sqlite");
    assert!(!selected_index.exists());
    let invalid_formats = [
        ("escaping string", json!("\0".repeat(2_000))),
        ("non-string", json!(false)),
    ];
    let mut invalid_policy_failures = Vec::new();
    std::fs::write(
        &selected_config,
        "roots: [src]\nresponse:\n  max_output_bytes: 1024\n",
    )
    .unwrap();
    for (label, invalid_format) in &invalid_formats {
        check_invalid_format_overview(
            &mut client,
            json!({"worktree": wt_str}),
            invalid_format,
            &format!("explicit selected root {label}"),
            &mut invalid_policy_failures,
        );
        if selected_index.exists() {
            invalid_policy_failures.push(format!(
                "explicit selected root {label} created its index before rejection"
            ));
        }
    }
    assert!(
        invalid_policy_failures.is_empty(),
        "selected-root invalid-format contract failed: {}",
        invalid_policy_failures.join("; ")
    );
    std::fs::write(&selected_config, "roots: [src]\n").unwrap();

    let overview_wt = client
        .payload(
            "code_map_overview",
            json!({"worktree": wt_str, "aspects":["counts","metadata"]}),
        )
        .expect("MCP tool should succeed");
    assert_eq!(
        overview_workspace_root(&overview_wt),
        worktree_dir.canonicalize().unwrap().to_str().unwrap()
    );

    // Search in worktree finds semantic_worktree_func
    let search_wt = client
        .search(
            "semantic_worktree_func",
            json!({ "exact": true, "worktree": wt_str}),
        )
        .expect("MCP tool should succeed");
    assert_eq!(search_wt["nodes"]["total"], 1);
    assert_eq!(
        search_wt["nodes"]["items"][0]["name"],
        "semantic_worktree_func"
    );
    workspace.write("task/src/lib.rs", "pub fn local_shadow() {}\n");

    for alias in ["021-task", "task", "021", "21", "021-ta", "1-tas"] {
        let result = client
            .search(
                "semantic_worktree_func",
                json!({ "exact":true, "worktree":alias}),
            )
            .expect("MCP tool should succeed");
        assert_eq!(result["nodes"]["total"], 1, "alias {alias}: {result}");
    }
    let explicit = client
        .payload(
            "acdd_search",
            json!({"worktree":"./task", "pattern":"local_shadow", "exact":true}),
        )
        .expect("MCP tool should succeed");
    assert_eq!(explicit["nodes"]["items"][0]["name"], "local_shadow");

    // Search in primary does NOT find semantic_worktree_func
    let search_primary = client
        .search("semantic_worktree_func", json!({ "exact": true}))
        .expect("MCP tool should succeed");
    assert_eq!(search_primary["nodes"]["total"], 0);

    // 3. Invalid worktree parameter -> returns tool error (empty string defaults to primary root)
    let default_root = client
        .payload("code_map_overview", json!({"worktree": ""}))
        .expect("empty worktree defaults to primary");
    assert_eq!(
        overview_workspace_root(&default_root),
        workspace.root().canonicalize().unwrap().to_str().unwrap()
    );
    for invalid in ["nonexistent_dir_12345", "src/main.rs"] {
        let (_, invalid_res) = client
            .call("code_map_overview", json!({"worktree": invalid}))
            .expect("MCP transport");
        assert_eq!(invalid_res["result"]["isError"], true);
        assert!(
            invalid_res["result"]["content"][0]["text"]
                .as_str()
                .unwrap_or("")
                .contains("WORKTREE_NOT_FOUND"),
            "{invalid_res}"
        );
    }

    // Active claims cannot redirect an omitted worktree selector.
    let tasks_db_path = workspace.path(".acdd/tasks.sqlite");
    std::fs::create_dir_all(tasks_db_path.parent().unwrap()).unwrap();
    let claims = rusqlite::Connection::open(&tasks_db_path).unwrap();
    claims
        .execute_batch("CREATE TABLE tasks(task_id TEXT PRIMARY KEY, milestone_ref TEXT, descriptor TEXT, status TEXT); CREATE TABLE task_claims(task_id TEXT, revision INTEGER, worker_id TEXT, worktree TEXT, claimed_at INTEGER, ended INTEGER, PRIMARY KEY(task_id, revision));")
        .unwrap();
    let canonical_wt = worktree_dir.canonicalize().unwrap();
    claims
        .execute(
            "INSERT INTO task_claims(task_id, revision, worker_id, worktree, claimed_at, ended) VALUES(?1, 1, ?2, ?3, ?4, 0)",
            rusqlite::params![
                "021-task",
                "worker-1",
                canonical_wt.to_str().unwrap(),
                1000_i64
            ],
        )
        .unwrap();

    std::fs::write(
        &selected_config,
        "roots: [src]\nresponse:\n  max_output_bytes: 1024\n",
    )
    .unwrap();
    workspace.write(
        "acdd.yaml",
        "roots: [src]\nresponse:\n  max_output_bytes: 1024\n",
    );
    let invalid_formats = [
        ("escaping string", json!("\0".repeat(2_000))),
        ("non-string", json!(false)),
    ];
    let mut invalid_policy_failures = Vec::new();
    let index_before_auto_rejection = fs::read(&selected_index).unwrap();
    let tasks_db_before_auto_rejection = fs::read(&tasks_db_path).unwrap();
    for (label, invalid_format) in &invalid_formats {
        check_invalid_format_overview(
            &mut client,
            json!({}),
            invalid_format,
            &format!("default server root {label}"),
            &mut invalid_policy_failures,
        );
        if fs::read(&selected_index).ok().as_deref() != Some(index_before_auto_rejection.as_slice())
        {
            invalid_policy_failures.push(format!(
                "default server root {label} changed another root's index during rejection"
            ));
        }
        if fs::read(&tasks_db_path).ok().as_deref()
            != Some(tasks_db_before_auto_rejection.as_slice())
        {
            invalid_policy_failures.push(format!(
                "default server root {label} changed task database bytes during rejection"
            ));
        }
    }
    assert!(
        invalid_policy_failures.is_empty(),
        "selected-root invalid-format contract failed: {}",
        invalid_policy_failures.join("; ")
    );
    std::fs::write(&selected_config, "roots: [src]\n").unwrap();
    workspace.write("acdd.yaml", "roots: [src]\n");

    // Active claims never change the default server root.
    let overview_auto = client
        .payload(
            "code_map_overview",
            json!({"aspects":["counts","metadata"]}),
        )
        .expect("MCP tool should succeed");
    assert_eq!(
        overview_workspace_root(&overview_auto),
        workspace.root().canonicalize().unwrap().to_str().unwrap()
    );

    // Default searches retain the primary corpus with active claims.
    let search_auto = client
        .search("semantic_worktree_func", json!({ "exact": true}))
        .expect("MCP tool should succeed");
    assert_eq!(search_auto["nodes"]["total"], 0);

    // Multiple claims, including path aliases, cannot redirect the server.
    claims
        .execute(
            "INSERT INTO task_claims(task_id, revision, worker_id, worktree, claimed_at, ended) VALUES(?1, 1, ?2, ?3, ?4, 0)",
            rusqlite::params![
                "same-tree",
                "worker-2",
                std::path::Path::new(".worktrees/021-task/../021-task")
                    .to_str()
                    .unwrap(),
                2000_i64
            ],
        )
        .unwrap();
    assert_eq!(
        overview_workspace_root(
            &client
                .payload("code_map_overview", json!({"aspects":["metadata"]}))
                .expect("MCP tool should succeed")
        ),
        workspace.root().canonicalize().unwrap().to_str().unwrap()
    );

    let other = workspace.path(".worktrees/022-task");
    fs::create_dir_all(other.join("src")).unwrap();
    fs::write(other.join("src/lib.rs"), "pub fn other_tree() {}\n").unwrap();
    claims
        .execute(
            "INSERT INTO task_claims(task_id, revision, worker_id, worktree, claimed_at, ended) VALUES(?1, 1, ?2, ?3, ?4, 0)",
            rusqlite::params!["other-tree", "worker-3", other.to_str().unwrap(), 3000_i64],
        )
        .unwrap();
    for arguments in [json!({"worktree":"task"}), json!({"worktree":"02"})] {
        let (_, response) = client
            .call("code_map_overview", arguments)
            .expect("MCP transport");
        assert_eq!(response["result"]["isError"], true, "{response}");
        assert!(
            response["result"]["content"][0]["text"]
                .as_str()
                .unwrap()
                .contains("WORKTREE_AMBIGUOUS"),
            "{response}"
        );
    }
    assert_eq!(
        overview_workspace_root(
            &client
                .payload(
                    "code_map_overview",
                    json!({"worktree":"021-task", "aspects":["metadata"]})
                )
                .expect("MCP tool should succeed")
        ),
        canonical_wt.to_str().unwrap()
    );
    assert_eq!(
        overview_workspace_root(
            &client
                .payload(
                    "code_map_overview",
                    json!({"worktree":".", "aspects":["metadata"]})
                )
                .expect("MCP tool should succeed")
        ),
        workspace.root().canonicalize().unwrap().to_str().unwrap()
    );
    claims
        .execute(
            "UPDATE task_claims SET ended=1 WHERE task_id != ?1",
            ["021-task"],
        )
        .unwrap();

    // Ending a claim also leaves the server root unchanged.
    claims
        .execute(
            "UPDATE task_claims SET ended=?1 WHERE task_id=?2",
            rusqlite::params![true, "021-task"],
        )
        .unwrap();
    let overview_ended = client
        .payload(
            "code_map_overview",
            json!({"aspects":["counts","metadata"]}),
        )
        .expect("MCP tool should succeed");
    assert_eq!(
        overview_workspace_root(&overview_ended),
        workspace.root().canonicalize().unwrap().to_str().unwrap()
    );
    client.finish().expect("server must finish successfully");
}

#[test]
fn mcp_worktree_selectors_ignore_state_db_and_config_changes() {
    let (workspace, worktree_dir, _selected_config, mut client) = claim_worktree_fixture();
    let other = workspace.path(".worktrees/022-task");
    fs::create_dir_all(other.join("src")).unwrap();
    fs::write(other.join("src/lib.rs"), "pub fn other_tree() {}\n").unwrap();
    let _claims =
        TaskClaimsFixture::worktrees_only(&workspace, ".acdd/tasks.sqlite", &[&worktree_dir]);
    let _alternate =
        TaskClaimsFixture::worktrees_only(&workspace, ".acdd/alternate-tasks.sqlite", &[&other]);

    // Changing state-store settings does not select a different code corpus.
    workspace.write(
        "acdd.yaml",
        "roots: [src]\nstate_db: .acdd/alternate-state.sqlite\n",
    );
    let primary = workspace.root().canonicalize().unwrap();
    assert_eq!(
        overview_workspace_root(
            &client
                .payload("code_map_overview", json!({"aspects":["metadata"]}))
                .expect("MCP tool should succeed")
        ),
        primary.to_str().unwrap()
    );

    // Missing, empty, and changed configuration retain the same default root.
    for (configuration, expected) in [
        (None, &primary),
        (Some("{}\n"), &primary),
        (None, &primary),
        (
            Some("roots: [src]\nstate_db: .acdd/alternate-state.sqlite\n"),
            &primary,
        ),
    ] {
        match configuration {
            Some(content) => workspace.write("acdd.yaml", content),
            None => workspace.remove("acdd.yaml"),
        }
        assert_eq!(
            overview_workspace_root(
                &client
                    .payload("code_map_overview", json!({"aspects":["metadata"]}))
                    .expect("MCP tool should succeed")
            ),
            expected.to_str().unwrap(),
            "configuration {configuration:?}"
        );
    }

    #[cfg(unix)]
    {
        let alias = workspace.path(".acdd/alias-state.sqlite");
        std::os::unix::fs::symlink("alternate-state.sqlite", &alias).unwrap();
        workspace.write(
            "acdd.yaml",
            "roots: [src]\nstate_db: .acdd/alias-state.sqlite\n",
        );
        for (target, expected) in [
            ("alternate-state.sqlite", primary.clone()),
            ("state.sqlite", primary.clone()),
            ("missing-state.sqlite", primary.clone()),
        ] {
            fs::remove_file(&alias).unwrap();
            std::os::unix::fs::symlink(target, &alias).unwrap();
            assert_eq!(
                overview_workspace_root(
                    &client
                        .payload("code_map_overview", json!({"aspects":["metadata"]}))
                        .expect("MCP tool should succeed")
                ),
                expected.to_str().unwrap(),
                "state DB symlink target {target}"
            );
        }
    }

    workspace.write("acdd.yaml", "roots: [src]\nstate_db: [invalid]\n");
    let (_, malformed) = client
        .call("code_map_overview", json!({}))
        .expect("MCP transport");
    assert_eq!(malformed["result"]["isError"], true, "{malformed}");
    let err_text = malformed["result"]["content"][0]["text"].as_str().unwrap();
    assert!(
        err_text.contains("ACDD_WORKFLOW_SCHEMA_INVALID")
            && err_text.contains("invalid type: sequence, expected a string"),
        "{malformed}"
    );
    // An explicit target does not depend on the primary state-store configuration.
    assert_eq!(
        client
            .search(
                "semantic_worktree_func",
                json!({ "exact":true, "worktree":"021-task" })
            )
            .expect("MCP tool should succeed")["nodes"]["total"],
        1
    );
    workspace.write(
        "acdd.yaml",
        "roots: [src]\nstate_db: .acdd/alternate-state.sqlite\n",
    );
    assert_eq!(
        overview_workspace_root(
            &client
                .payload("code_map_overview", json!({"aspects":["metadata"]}))
                .expect("MCP tool should succeed")
        ),
        primary.to_str().unwrap()
    );
    workspace.write(".worktrees/task/src/lib.rs", "pub fn exact_only() {}\n");
    let exact = client
        .payload(
            "acdd_search",
            json!({"worktree":"task", "pattern":"exact_only", "exact":true}),
        )
        .expect("MCP tool should succeed");
    assert_eq!(exact["nodes"]["items"][0]["name"], "exact_only");
    client.finish().expect("server must finish successfully");
}

#[test]
fn mcp_worktree_selectors_admit_linked_workspaces_and_reject_escapes() {
    let linked = Workspace::with_files(&[("src/lib.rs", "pub fn linked_fn() {}\n")]);
    let external = Workspace::with_files(&[("src/lib.rs", "pub fn external_fn() {}\n")]);
    let linked_root = linked.root().canonicalize().unwrap();
    let workspace = Workspace::with_files(&[
        (
            "acdd.yaml",
            &format!(
                "roots: [src]\nlinked_workspaces:\n  - name: backend\n    path: {}\n    roots: [src]\n",
                linked_root.display()
            ),
        ),
        ("src/main.rs", "pub fn primary_func() {}\n"),
    ]);
    let primary_root = workspace.root().canonicalize().unwrap();
    let mut client = McpTestHarness::new(&workspace).expect("MCP initialize");
    let selected_root = |client: &mut McpTestHarness, selector: &str| -> Result<String, String> {
        let (_, response) = client
            .call(
                "code_map_overview",
                json!({"worktree": selector, "aspects": ["metadata"], "format": "json"}),
            )
            .expect("MCP transport");
        let text = response["result"]["content"][0]["text"].as_str().unwrap();
        if response["result"]["isError"] == true {
            return Err(text.to_owned());
        }
        let payload: Value = serde_json::from_str(text).unwrap();
        Ok(crate::json_array(&payload["metadata"])
            .iter()
            .find(|item| item["key"] == "workspace_root")
            .unwrap()["value"]
            .as_str()
            .unwrap()
            .to_owned())
    };

    for (selector, expected) in [
        ("   ", &primary_root),
        ("backend", &linked_root),
        (linked_root.to_str().unwrap(), &linked_root),
    ] {
        assert_eq!(
            selected_root(&mut client, selector).as_deref(),
            Ok(expected.to_str().unwrap()),
            "selector {selector:?}"
        );
    }

    let outside = external.root().canonicalize().unwrap();
    let mut rejected = vec![(outside.to_str().unwrap(), "WORKTREE_NOT_FOUND")];
    #[cfg(unix)]
    {
        fs::create_dir_all(workspace.path(".worktrees")).unwrap();
        std::os::unix::fs::symlink(&outside, workspace.path(".worktrees/98765432-escaped"))
            .unwrap();
        rejected.extend([
            ("98765432-escaped", "WORKTREE_NOT_FOUND"),
            ("98765432", "WORKTREE_NOT_FOUND"),
            (".worktrees/98765432-escaped", "EXTERNAL_GIT_DRIFT"),
        ]);
    }
    for (selector, code) in rejected {
        let error = selected_root(&mut client, selector).expect_err(selector);
        assert!(error.contains(code), "{selector}: {error}");
    }

    #[cfg(unix)]
    {
        let sym_repo = Workspace::new();
        sym_repo.run_git(&["init"]).unwrap();
        std::os::unix::fs::symlink(&outside, sym_repo.path(".worktrees")).unwrap();
        let mut sym_client = McpTestHarness::new(&sym_repo).expect("MCP initialize");
        for selector in ["unrelated-external", ".git"] {
            let error = selected_root(&mut sym_client, selector).expect_err(selector);
            assert!(error.contains("WORKTREE_NOT_FOUND"), "{selector}: {error}");
        }
    }
}

#[test]
fn mcp_worktree_selectors_resolve_numeric_and_prefix_aliases() {
    let workspace = Workspace::with_files(&[
        ("acdd.yaml", "roots: [src]\n"),
        ("src/main.rs", "pub fn primary_func() {}\n"),
    ]);
    for (name, symbol) in [
        ("021-task", "semantic_worktree_func"),
        ("023-sql-schema-topology", "schema_only"),
        ("060-acdd", "acdd_only"),
        ("099-tail-021", "tail_only"),
        ("099-tail-schema", "suffix_only"),
    ] {
        workspace.write(
            format!(".worktrees/{name}/src/lib.rs"),
            &format!("pub fn {symbol}() {{}}\n"),
        );
        workspace.write(format!(".worktrees/{name}/acdd.yaml"), "roots: [src]\n");
    }
    let mut client = McpTestHarness::new(&workspace).expect("MCP initialize");
    for &(alias, name, symbol) in &[
        ("023", "023-sql-schema-topology", "schema_only"),
        ("23", "023-sql-schema-topology", "schema_only"),
        ("023-sql", "023-sql-schema-topology", "schema_only"),
        ("topology", "023-sql-schema-topology", "schema_only"),
        ("sql-schema", "023-sql-schema-topology", "schema_only"),
        ("060", "060-acdd", "acdd_only"),
        ("60", "060-acdd", "acdd_only"),
        ("021", "021-task", "semantic_worktree_func"),
        ("schema", "099-tail-schema", "suffix_only"),
    ] {
        let overview = client
            .payload(
                "code_map_overview",
                json!({"worktree":alias, "aspects":["metadata"]}),
            )
            .expect("MCP tool should succeed");
        assert_eq!(
            overview_workspace_root(&overview),
            workspace
                .path(format!(".worktrees/{name}"))
                .canonicalize()
                .unwrap()
                .to_str()
                .unwrap(),
            "selector {alias}"
        );
        let result = client
            .payload(
                "acdd_search",
                json!({"worktree":alias, "pattern":symbol, "exact":true}),
            )
            .expect("MCP tool should succeed");
        assert_eq!(
            result["nodes"]["items"][0]["name"], symbol,
            "{alias}: {result}"
        );
    }
    client.finish().expect("server must finish successfully");
}
