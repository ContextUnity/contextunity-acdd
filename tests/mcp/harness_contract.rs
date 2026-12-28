use crate::cli::run_cli;
use crate::common::{
    assertions::{assert_command_succeeded, assert_rpc_succeeded, mcp_payload},
    mcp_client::in_process_server,
    Workspace,
};
use crate::harness::McpTestHarness;

#[test]
fn malformed_handshake_preserves_the_real_server_failure_through_finish() {
    use crate::harness::HarnessError;
    let workspace = Workspace::with_files(&[]);
    let mut client = McpTestHarness::spawn(workspace.root(), &workspace.db(), "handshake-failure")
        .expect("real server fixture");
    let error = client
        .request("tools/list", json!({}))
        .expect_err("server must reject missing initialize");
    assert!(
        matches!(error, HarnessError::Server { phase: "serve", ref cause } if cause.contains("expect initialized request")),
        "{error}"
    );
    let finished = client
        .finish()
        .expect_err("finish must retain the same server failure");
    assert!(
        matches!(finished, HarnessError::Server { phase: "serve", ref cause } if cause.contains("expect initialized request")),
        "{finished}"
    );
}

#[test]
fn cancellation_after_the_last_response_is_reported_by_finish() {
    use crate::harness::HarnessError;
    let workspace = Workspace::with_files(&[]);
    let mut client =
        McpTestHarness::spawn(workspace.root(), &workspace.db(), "cancellation-failure")
            .expect("real server fixture");
    let initialized = client
        .request_value(
            "initialize",
            json!({
                "protocolVersion":"2025-03-26", "capabilities":{},
                "clientInfo":{"name":"in-process-test","version":"1"}
            }),
        )
        .expect("initialize real server");
    assert!(initialized.get("error").is_none(), "{initialized}");
    client
        .notify("notifications/initialized", json!({}))
        .expect("notify initialized");
    let response = client
        .request_value("tools/list", json!({}))
        .expect("real tools response");
    assert!(response["result"]["tools"].is_array(), "{response}");
    let receiver = client
        .server_control
        .take()
        .expect("server exposes its cancellation token");
    let cancellation = client.block_on(async {
        tokio::time::timeout(std::time::Duration::from_secs(5), receiver)
            .await
            .expect("server cancellation token should arrive")
            .expect("server cancellation channel should remain open")
    });
    cancellation.cancel();
    client.block_on(async {
        tokio::time::timeout(std::time::Duration::from_secs(5), async {
            while client
                .server_task
                .as_ref()
                .is_some_and(|task| !task.is_finished())
            {
                tokio::task::yield_now().await;
            }
        })
        .await
        .expect("cancelled service should finish");
    });
    let error = client
        .finish()
        .expect_err("late cancellation must not be green");
    assert!(
        matches!(error, HarnessError::Server { phase: "waiting", ref cause } if cause == "Cancelled"),
        "{error}"
    );
}
use serde_json::{json, Value};

#[test]
fn shared_mcp_harness_supports_server_rpc_and_cli_seams() {
    let workspace = Workspace::with_files(&[("service.py", "def entry(): return 1\n")]);
    crate::harness::build_workspace(&workspace);

    let server =
        in_process_server(&workspace).with_cache_dir(workspace.path(".acdd/extraction-cache"));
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
    let stored_nodes = server
        .read(|reader| {
            let res = reader.query_with_path_options(
                "sql",
                Some("SELECT count(*) AS cnt FROM nodes"),
                None,
                &opts,
            )?;
            Ok(res["rows"]["items"][0]["cnt"].clone())
        })
        .unwrap();
    assert!(stored_nodes.as_i64().unwrap() > 0);

    let mut client = McpTestHarness::from_server(server);
    let response = client
        .request_value("tools/list", json!({}))
        .expect("MCP transport");
    assert_rpc_succeeded(&response);
    assert!(!response["result"]["tools"].as_array().unwrap().is_empty());
    let (_, response) = client
        .call(
            "acdd_search",
            json!({"pattern":"entry","exact":true,"format":"json"}),
        )
        .expect("MCP transport");
    let payload: Value = mcp_payload(&response);
    assert_eq!(payload["nodes"]["total"], 1);
    client.finish().expect("server must finish successfully");

    let output = run_cli(&workspace, &["build"]);
    assert_command_succeeded(&output);
}

#[test]
fn mcp_claim_and_next_preserve_worker_independence_and_session_metadata() {
    let workspace = crate::harness::session_workspace();
    let root_rules = "# Rules\n\nKeep shared interfaces stable.\n";
    let local_rules = format!(
        "# Source rules\n\nKeep domain checks in their owner.\n{}",
        "\t\\\"🦀".repeat(2_000)
    );
    let long_root = format!(
        "{root_rules}{}",
        "Keep changes within the task scope. ".repeat(40)
    );
    let long_local = format!(
        "# Source rules\n\nKeep domain checks in their owner.\n{}",
        "Use the owning domain's test harness. ".repeat(40)
    );
    let config = |cap| {
        format!("roots: [src/]\nspecs:\n  milestones:\n    path: docs/milestones\nresponse:\n  max_output_bytes: {cap}\n")
    };
    for (next, cap, root_source, local_source, descendants) in [
        (false, 4096, root_rules, local_rules.as_str(), 0),
        (true, 2048, long_root.as_str(), long_local.as_str(), 0),
        (true, 2048, long_root.as_str(), long_local.as_str(), 9),
    ] {
        workspace.write("acdd.yaml", &config(8192));
        workspace.write("AGENTS.md", root_source);
        workspace.write("src/AGENTS.md", local_source);
        if descendants > 0 {
            let path = "docs/milestones/010-session.md";
            let spec = std::fs::read_to_string(workspace.path(path)).unwrap();
            workspace.write(
                path,
                &spec.replace("scope: [src/]", "scope: [src/, tests/]"),
            );
        }
        for index in 0..descendants {
            workspace.write(format!("src/{index}/AGENTS.md"), local_source);
        }
        let mut builder =
            McpTestHarness::with_session(&workspace, "builder-session").expect("MCP initialize");
        builder
            .payload(
                "acdd_state",
                json!({"action":"start","spec_path":"docs/milestones/010-session.md","in_place":true}),
            )
            .expect("MCP start should succeed");
        let claim_args = json!({
            "node":"first.build","worker_id":"builder","worktree":workspace.root(),"format":"json"
        });
        if cap < 8192 {
            // Bind the candidate with the normal config before changing the response budget.
            builder
                .payload("acdd_claim", claim_args.clone())
                .expect("initial MCP claim should succeed");
            workspace.write("acdd.yaml", &config(cap));
        }
        #[cfg(unix)]
        let fifo = (descendants > 0).then(|| {
            use std::os::unix::ffi::OsStrExt;
            let path = workspace.path("TESTS.md");
            let name = std::ffi::CString::new(path.as_os_str().as_bytes()).unwrap();
            // SAFETY: The NUL-terminated path lives through the synchronous syscall.
            assert_eq!(unsafe { libc::mkfifo(name.as_ptr(), 0o600) }, 0);
            path
        });
        let claim = builder.call("acdd_claim", claim_args);
        #[cfg(unix)]
        if let Some(fifo) = fifo {
            if claim.is_err() {
                // Release a blocked reader on request timeout before dropping the harness.
                std::fs::OpenOptions::new()
                    .read(true)
                    .write(true)
                    .open(&fifo)
                    .unwrap();
            }
            std::fs::remove_file(fifo).unwrap();
        }
        let (bytes, response) = claim.expect("MCP claim should succeed");
        let build_claim: Value = mcp_payload(&response);
        assert_eq!(
            build_claim["node_cursor"]["Task"]["gates"][0], "build",
            "{build_claim}"
        );
        assert!(bytes <= cap, "claim response used {bytes} bytes");
        assert_eq!(build_claim["context_lenses"].as_object().unwrap().len(), 1);
        let instructions = &build_claim["context_lenses"]["paths.instructions"];
        assert_eq!(
            instructions["directive"],
            "MANDATORY: read repository rules for respective scope."
        );
        let items = instructions["items"].as_array().unwrap();
        if descendants > 0 {
            assert_eq!(instructions["total"], 11);
            assert!(items.iter().all(|item| item["path"] != "TESTS.md"));
        }
        for path in ["src/AGENTS.md", "AGENTS.md"] {
            let item = items
                .iter()
                .find(|item| item["path"] == path)
                .unwrap_or_else(|| panic!("missing {path} in items (cap={cap}, descendants={descendants}, bytes={bytes}): {build_claim}"));
            assert!(
                item.get("uri").is_none()
                    && item.get("title").is_none()
                    && item.get("content").is_none()
                    && item.get("headings").is_none()
            );
        }
        let (compact_bytes, compact_resp) = builder
            .call(
                "acdd_claim",
                json!({
                    "node": "first.build",
                    "worker_id": "builder",
                    "worktree": workspace.root(),
                    "format": "json"
                }),
            )
            .expect("compact idempotent MCP claim should succeed");
        let compact_payload = mcp_payload(&compact_resp);
        assert!(
            compact_bytes <= 24_576 && compact_payload["total_bytes"].as_u64().unwrap() <= 24_576,
            "default acdd_claim exceeded 24,576 bytes: frame={compact_bytes}, payload={compact_payload}"
        );
        let full_claim = builder
            .payload(
                "acdd_claim",
                json!({
                    "node": "first.build",
                    "worker_id": "builder",
                    "worktree": workspace.root(),
                    "detail": "full",
                    "format": "json"
                }),
            )
            .expect("detail=full MCP claim should succeed");
        assert!(full_claim["total_bytes"].as_u64().unwrap() <= 49_152);

        workspace.write("acdd.yaml", &config(8192));
        builder
            .payload(
                "acdd_submit",
                json!({
                    "node":"first.build",
                    "action":"pass",
                    "worker_id":"builder",
                    "claim_revision":build_claim["claim_revision"],
                }),
            )
            .expect("MCP submit should succeed");
        let mut reviewer =
            McpTestHarness::with_session(&workspace, "review-session").expect("MCP initialize");
        if next {
            let next_out = reviewer
                .payload(
                    "acdd_state",
                    json!({"action":"next","worktree":workspace.root(),"format":"json"}),
                )
                .expect("MCP next should succeed");
            assert_eq!(next_out["waves"], json!([["first"]]), "{next_out}");
        } else {
            let same_claim = reviewer
                .payload(
                    "acdd_claim",
                    json!({"node":"first.review","worker_id":"builder","worktree":workspace.root(),"format":"json"}),
                )
                .expect("MCP claim as builder");
            reviewer
                .payload(
                    "acdd_verify",
                    json!({"node":"first.review","worker_id":"builder","worktree":workspace.root()}),
                )
                .expect("MCP verify should succeed");
            let (_, same) = reviewer
                .call(
                    "acdd_submit",
                    json!({
                        "node":"first.review",
                        "action":"pass",
                        "worker_id":"builder",
                        "claim_revision":same_claim["claim_revision"],
                        "worktree":workspace.root(),
                        "format":"json",
                    }),
                )
                .expect("MCP transport");
            assert!(
                same.to_string().contains("TASK_REVIEW_NOT_INDEPENDENT"),
                "{same}"
            );
        }
        let claimed = reviewer
            .payload(
                "acdd_claim",
                json!({"node":"first.review","worker_id":"reviewer","force":!next,"steal_remote":!next,"worktree":workspace.root()}),
            )
            .expect("MCP reviewer claim should succeed");
        assert_eq!(
            claimed["node_cursor"]["Task"]["gates"][0], "review",
            "{claimed}"
        );
        let persisted = crate::sqlite_fixture::claim_session_fingerprint(
            &workspace,
            "task:first:review",
            claimed["claim_revision"].as_u64().unwrap(),
        )
        .unwrap();
        assert_eq!(persisted, "review-session");
        reviewer
            .payload("acdd_state", json!({"action":"clear","force":true}))
            .expect("MCP clear should succeed");
        builder.finish().expect("server must finish successfully");
        reviewer.finish().expect("server must finish successfully");
    }
}

#[test]
fn mcp_submission_uses_claimed_worker_proof_across_transports() {
    for automatic in [false, true] {
        let workspace = crate::harness::session_workspace();
        let mut builder =
            McpTestHarness::with_session(&workspace, "builder-session").expect("MCP initialize");
        builder
            .payload(
                "acdd_state",
                json!({"action":"start","spec_path":"docs/milestones/010-session.md","in_place":true}),
            )
            .expect("MCP start should succeed");
        let build_claim = builder
            .payload(
                "acdd_claim",
                json!({"node":"first.build","worker_id":"builder","worktree":workspace.root()}),
            )
            .expect("MCP claim should succeed");
        builder
            .payload(
                "acdd_submit",
                json!({
                    "node":"first.build",
                    "action":"pass",
                    "worker_id":"builder",
                    "claim_revision":build_claim["claim_revision"],
                }),
            )
            .expect("MCP submit should succeed");
        let mut reviewer =
            McpTestHarness::with_session(&workspace, "review-session").expect("MCP initialize");
        let review_claim = reviewer
            .payload(
                "acdd_claim",
                json!({"node":"first.review","worker_id":"reviewer","worktree":workspace.root()}),
            )
            .expect("MCP reviewer claim should succeed");
        if automatic {
            let (_, response) = reviewer
                .call(
                    "acdd_submit",
                    json!({"node":"first.review","action":"pass","worker_id":"reviewer","claim_revision":review_claim["claim_revision"],"worktree":workspace.root()}),
                )
                .expect("MCP transport");
            assert!(
                response.to_string().contains("TASK_PROOF_UNOBSERVED"),
                "{response}"
            );
        }
        reviewer
            .payload(
                "acdd_verify",
                json!({"node":"first.review","worker_id":"reviewer","worktree":workspace.root()}),
            )
            .expect("MCP verify should succeed");
        assert_eq!(
            reviewer
                .payload(
                    "acdd_state",
                    json!({"action":"show","node":"first.review","worktree":workspace.root(),"format":"json"})
                )
                .expect("MCP show should succeed")["node"]["node_id"],
            "task:first:review"
        );
        let mut second_transport =
            McpTestHarness::with_session(&workspace, "review-session").expect("MCP initialize");
        let submitted = second_transport
            .payload(
                "acdd_submit",
                json!({
                    "node":"first.review",
                    "action":"pass",
                    "worker_id":"reviewer",
                    "claim_revision":review_claim["claim_revision"],
                    "worktree":workspace.root(),
                }),
            )
            .expect("MCP submit across transport should succeed");
        assert_eq!(
            submitted["node_cursor"]["Task"]["gates"][0], "review",
            "{submitted}"
        );
        builder.finish().expect("server must finish successfully");
        reviewer.finish().expect("server must finish successfully");
        second_transport
            .finish()
            .expect("server must finish successfully");
    }
}

#[test]
fn mcp_session_context_is_absent_from_schemas_and_rejected_in_json() {
    let workspace = Workspace::with_files(&[]);
    crate::harness::build_workspace(&workspace);
    let mut client =
        McpTestHarness::with_session(&workspace, "trusted-session").expect("MCP initialize");
    let catalog = client
        .request_value("tools/list", json!({}))
        .expect("MCP transport");
    for name in [
        "acdd_claim",
        "acdd_submit",
        "acdd_state",
        "acdd_verify",
        "acdd_blackboard",
    ] {
        let schema = catalog["result"]["tools"]
            .as_array()
            .unwrap()
            .iter()
            .find(|tool| tool["name"] == name)
            .unwrap()["inputSchema"]
            .clone();
        assert_eq!(
            schema["type"], "object",
            "{name} root schema must remain type=object: {schema}"
        );
        assert!(
            schema.get("oneOf").is_none() && schema.get("anyOf").is_none(),
            "{name} root schema must not use oneOf/anyOf: {schema}"
        );
        assert!(
            !schema.to_string().contains("session_fingerprint"),
            "{name}: {schema}"
        );
        if name == "acdd_state" {
            let state_schema = schema.to_string();
            assert!(
                state_schema.contains("\"snapshot\"") && !state_schema.contains("\"label\""),
                "acdd_state schema must expose snapshots without legacy labels: {schema}"
            );
        }
        if name == "acdd_submit" {
            let kind_schema = &schema["$defs"]["RejectionKind"];
            let kind_str = if kind_schema.is_null() {
                schema["properties"]["rejection_findings"]["properties"]["kind"].to_string()
            } else {
                kind_schema.to_string()
            };
            assert!(
                schema.to_string().contains("\"kind\"")
                    && kind_str.contains("\"string\"")
                    && !kind_str.contains("\"enum\""),
                "acdd_submit schema must expose open string rejection_findings.kind: {schema}"
            );
        }
        let mut arguments = match name {
            "acdd_claim" => {
                json!({"node":"first.build","worker_id":"builder","worktree":workspace.root()})
            }
            "acdd_submit" => {
                json!({"node":"first.build","action":"pass","worker_id":"builder"})
            }
            "acdd_verify" => {
                json!({"node":"first.build","worktree":workspace.root()})
            }
            "acdd_blackboard" => {
                json!({"action":"read","worktree":workspace.root()})
            }
            _ => json!({"action":"next","worktree":workspace.root()}),
        };
        arguments["session_fingerprint"] = json!("spoof");
        let (_, response) = client.call(name, arguments).expect("MCP transport");
        assert!(
            response["error"].is_object() || response["result"]["isError"] == true,
            "{response}"
        );
        assert!(
            response.to_string().contains("rejected_arguments")
                && response.to_string().contains("session_fingerprint"),
            "{response}"
        );
    }
    client.finish().expect("server must finish successfully");
}

#[test]
fn mcp_relative_worktrees_custom_dbs_and_extra_providers_contract() {
    use acdd_core::ports::{
        CheckCapability, ContextCapability, DomainActionReq, DomainActionResult,
        DomainCapabilities, DomainCheckOutcome, DomainCheckReq, DomainContextReq, DomainProvider,
        DomainToolOutput, DomainToolReq, FreshnessObservation,
    };
    use contextunity_acdd::{
        mcp::server::Server,
        state_bridge::{build_domain_providers, resolve_worktree_span_context, InvocationSettings},
    };
    use std::sync::Arc;

    struct ProbeProvider;
    impl DomainProvider for ProbeProvider {
        fn domain_id(&self) -> &str {
            "probe"
        }
        fn capabilities(&self) -> DomainCapabilities {
            DomainCapabilities {
                checks: vec![CheckCapability {
                    name: "ping".into(),
                    input_schema: acdd_core::contracts::schema::SchemaDef::object(),
                    observes_changed_paths: false,
                }],
                context: vec![ContextCapability::simple("status")],
                ..DomainCapabilities::default()
            }
        }
        fn execute_action(
            &self,
            _: &str,
            _: &Value,
            _: &str,
            _: &DomainActionReq,
        ) -> Result<DomainActionResult, acdd_core::errors::AcddError> {
            unreachable!()
        }
        fn run_check(
            &self,
            c: &str,
            _: &Value,
            r: &DomainCheckReq,
        ) -> Result<DomainCheckOutcome, acdd_core::errors::AcddError> {
            if c != "ping" {
                return Err(acdd_core::errors::AcddError::new(
                    acdd_core::errors::ErrorCode::DomainCapabilityUnavailable,
                    format!("unexpected check '{c}'"),
                ));
            }
            Ok(DomainCheckOutcome::Passed {
                summary: r.worktree.display().to_string(),
                diagnostics: Vec::new(),
                execution_digest_salt: Some("v1".into()),
            })
        }
        fn observe_freshness(
            &self,
            c: &str,
            _: &Value,
            _: &DomainCheckReq,
        ) -> Result<FreshnessObservation, acdd_core::errors::AcddError> {
            if c != "ping" {
                return Err(acdd_core::errors::AcddError::new(
                    acdd_core::errors::ErrorCode::DomainCapabilityUnavailable,
                    format!("unexpected check '{c}'"),
                ));
            }
            Ok(FreshnessObservation::Passed {
                index_generation: None,
                execution_digest_salt: Some("v1".into()),
            })
        }
        fn provide_context(
            &self,
            l: &str,
            r: &DomainContextReq,
        ) -> Result<Value, acdd_core::errors::AcddError> {
            if l != "status" {
                return Err(acdd_core::errors::AcddError::new(
                    acdd_core::errors::ErrorCode::DomainCapabilityUnavailable,
                    format!("unexpected lens '{l}'"),
                ));
            }
            Ok(json!({ "ok": true, "worktree": r.worktree.display().to_string() }))
        }
        fn call_tool(
            &self,
            _: &str,
            _: &Value,
            _: &DomainToolReq,
        ) -> Result<DomainToolOutput, acdd_core::errors::AcddError> {
            unreachable!()
        }
    }

    let workspace = Workspace::with_files(&[
        ("AGENTS.md", "# Rules\n"),
        (".gitignore", ".acdd/\n"),
        ("acdd.yaml", "roots: [src/]\ndocs: [docs/]\nmodules:\n  domains:\n    probe: true\n"),
        ("src/lib.rs", "pub fn target_fn() -> i32 { 42 }\n#[cfg(test)]\nmod tests { #[test] fn covers_target() { assert_eq!(super::target_fn(), 42); } }\n"),
        ("docs/adr/0001-custom-db.md", "---\ntitle: Custom DB ADR\ndoc_type: adr\n---\n# Custom DB ADR\n"),
        (".acdd/workflows/default.yaml", "version: 2\ngit:\n  isolation: in_place\n  worktrees: manual\npaths:\n  adrs: [\"docs/adr/**\"]\nagents:\n  worker: {mode: subagent}\ngates:\n  - id: execute\n    agent: worker\n    proof: none\n    checks: []\n    context: [paths.adrs]\n    save:\n      handoff:\n        commit_scope: false\n        archive: false\n        prune: true\n"),
    ]);
    workspace.seed_git().unwrap();
    let rel_wt = workspace.path(".worktrees/wt-rel");
    workspace
        .run_git(&["worktree", "add", "--detach", rel_wt.to_str().unwrap()])
        .unwrap();
    let (custom_code_db, wt_code_db, custom_state_db) = (
        workspace.path(".acdd/custom-code.sqlite"),
        rel_wt.join(".acdd/custom-code.sqlite"),
        workspace.path(".acdd/custom-state.sqlite"),
    );
    crate::harness::with_build_permit(|| workspace.build_to(&custom_code_db));
    crate::harness::with_build_permit(|| {
        acdd_index::pipeline::build(&rel_wt, &wt_code_db, None).unwrap();
    });

    let server = Server::new(workspace.root().to_path_buf(), custom_code_db.clone())
        .with_cache_dir(workspace.path(".acdd/extraction-cache"))
        .with_session_fingerprint("rel-wt-session".into())
        .with_invocation_settings(InvocationSettings {
            root: workspace.root().to_path_buf(),
            config: None,
            workflow: None,
            state_db: Some(custom_state_db.clone()),
            code_db: custom_code_db.clone(),
        });
    let invoke_server = |srv: &Server, id: i64, name: &str, args: Value| -> (bool, String) {
        McpTestHarness::invoke_server_direct(srv, id, name, args)
    };
    let call_raw = |id: i64, name: &str, args: Value| -> (bool, String) {
        invoke_server(&server, id, name, args)
    };
    let call_json = |id: i64, name: &str, args: Value| -> Value {
        let (is_err, text) = call_raw(id, name, args.clone());
        assert!(!is_err, "{name}({args}) failed: {text}");
        serde_json::from_str(&text).unwrap()
    };

    let (canon_wt, canon_root) = (
        rel_wt.canonicalize().unwrap(),
        workspace.root().canonicalize().unwrap(),
    );
    let adapter = acdd_index::scanner::load_adapter_with_lint(workspace.root(), None).unwrap();
    for (idx, (label, wt_sel, exp_wt)) in [
        ("rel", ".worktrees/wt-rel", &canon_wt),
        ("bare", "wt-rel", &canon_wt),
        ("dot", ".", &canon_root),
    ]
    .iter()
    .enumerate()
    {
        let base = i64::try_from(idx * 10 + 1).unwrap();
        let run_id = call_json(base, "acdd_state", json!({"action":"start","goal":label,"run_name":format!("run-{label}"),"scope":["src/lib.rs"],"in_place":true,"worktree":wt_sel,"format":"json"}))["run"]["run_id"].as_str().unwrap().to_owned();
        assert_eq!(
            call_json(
                base + 1,
                "acdd_state",
                json!({"action":"status","run":&run_id,"worktree":wt_sel,"format":"json"})
            )["run"]["run_id"],
            run_id
        );
        let claim = call_json(
            base + 2,
            "acdd_claim",
            json!({"run":&run_id,"node":"execute","worker_id":"builder","worktree":wt_sel,"format":"json"}),
        );
        assert!(claim["context_lenses"]["paths.adrs"]["items"]
            .as_array()
            .is_some_and(|a| a.iter().any(|i| i["path"] == "docs/adr/0001-custom-db.md")));
        assert_eq!(
            resolve_worktree_span_context(
                workspace.root(),
                exp_wt,
                Some(&custom_state_db),
                &adapter
            )
            .unwrap()
            .unwrap()
            .run_id
            .as_str(),
            run_id
        );
        assert_eq!(
            call_json(
                base + 3,
                "acdd_read",
                json!({"path":"src/lib.rs","worktree":wt_sel,"format":"json"})
            )["in_write_scope"],
            "ALLOWED"
        );
        let post = call_json(
            base + 4,
            "acdd_blackboard",
            json!({"action":"post","run":&run_id,"topic":"notes","payload":label,"worktree":wt_sel,"format":"json"}),
        );
        assert_eq!(
            call_json(
                base + 5,
                "acdd_blackboard",
                json!({"action":"read","run":&run_id,"worktree":wt_sel,"format":"json"})
            )["items"][0]["id"],
            post["entry"]["id"]
        );
        if idx == 0 {
            // Cross-checkout `--worktree` override must fail closed on both MCP `acdd_verify` and `acdd_submit`.
            let (v_err, v_text) = call_raw(
                base + 8,
                "acdd_verify",
                json!({"run":&run_id,"node":"execute","worker_id":"builder","claim_revision":claim["claim_revision"],"worktree":".","format":"json"}),
            );
            assert!(
                v_err && v_text.contains("EXTERNAL_GIT_DRIFT"),
                "expected MCP acdd_verify cross-checkout override rejection: {v_text}"
            );
            let (s_err, s_text) = call_raw(
                base + 9,
                "acdd_submit",
                json!({"run":&run_id,"node":"execute","action":"pass","worker_id":"builder","claim_revision":claim["claim_revision"],"worktree":".","format":"json"}),
            );
            assert!(
                s_err && s_text.contains("EXTERNAL_GIT_DRIFT"),
                "expected MCP acdd_submit cross-checkout override rejection: {s_text}"
            );
        }
        assert_eq!(
            call_json(
                base + 6,
                "acdd_verify",
                json!({"run":&run_id,"node":"execute","worker_id":"builder","claim_revision":claim["claim_revision"],"worktree":wt_sel,"format":"json"})
            )["passed"],
            json!(true)
        );
        let sub = call_json(
            base + 7,
            "acdd_submit",
            json!({"run":&run_id,"node":"execute","action":"pass","worker_id":"builder","claim_revision":claim["claim_revision"],"worktree":wt_sel,"format":"json"}),
        );
        assert!(sub["run_completed"] == json!(true) || sub["node_cursor"].is_object());
    }
    assert!(
        custom_state_db.is_file()
            && !workspace.path(".acdd/state.sqlite").exists()
            && !workspace.path(".acdd/code-map.sqlite").exists()
            && !rel_wt.join(".acdd/code-map.sqlite").exists()
    );

    let check_req = DomainCheckReq {
        run_id: "custom-db-check".parse().unwrap(),
        node_cursor: "execute".parse().unwrap(),
        gate_id: "execute".parse().unwrap(),
        workspace_root: workspace.root().to_path_buf(),
        worktree: canon_wt.clone(),
        admitted_scope: vec!["src/lib.rs".into()],
        changed_paths: vec![],
        test_target: Some("src/lib.rs::covers_target".into()),
        path_policy: Default::default(),
        baseline_ref: None,
        node_tags: vec![],
        deferred_public_seams: vec![],
        candidate_tree: None,
        gate_trees: Default::default(),
    };
    let custom_providers = build_domain_providers(
        workspace.root(),
        &adapter,
        &crate::common::lint_of(workspace.root(), &adapter),
        Some(custom_code_db.as_path()),
        vec![Arc::new(ProbeProvider)],
    )
    .unwrap();
    assert_eq!(
        custom_providers
            .provide_context(
                "probe.status",
                &DomainContextReq {
                    run_id: "custom-db-check".parse().unwrap(),
                    node_cursor: "execute".parse().unwrap(),
                    gate_id: "execute".parse().unwrap(),
                    workspace_root: workspace.root().to_path_buf(),
                    worktree: canon_wt.clone(),
                    admitted_scope: vec!["src/lib.rs".into()],
                    target: None,
                    max_bytes: 16_384,
                    path_policy: Default::default(),
                    baseline_ref: None,
                    candidate_tree: None,
                    candidate_object_dir: None,
                    rejected_claim_trees: Vec::new(),
                    reserved_task_scopes: Vec::new(),
                    lens_globs: Vec::new(),
                    citation_text: None,
                    params: Value::Null,
                }
            )
            .unwrap(),
        json!({ "ok": true, "worktree": canon_wt.display().to_string() })
    );
    assert!(matches!(
        custom_providers
            .run_check("probe.ping", &json!({}), &check_req)
            .unwrap(),
        DomainCheckOutcome::Passed { .. }
    ));
    let default_providers = build_domain_providers(
        workspace.root(),
        &adapter,
        &crate::common::lint_of(workspace.root(), &adapter),
        None,
        Vec::new(),
    )
    .unwrap();
    let FreshnessObservation::Passed {
        execution_digest_salt: Some(custom_salt),
        ..
    } = custom_providers
        .observe_freshness("code.seam", &json!({}), &check_req)
        .unwrap()
    else {
        panic!("expected custom salt");
    };
    let FreshnessObservation::Passed {
        execution_digest_salt: Some(default_salt),
        ..
    } = default_providers
        .observe_freshness("code.seam", &json!({}), &check_req)
        .unwrap()
    else {
        panic!("expected default salt");
    };
    assert!(
        !custom_salt.contains("index_generation=no-index")
            && default_salt.contains("index_generation=no-index")
    );
    let adrs = custom_providers
        .provide_context(
            "paths.adrs",
            &DomainContextReq {
                run_id: "custom-db-check".parse().unwrap(),
                node_cursor: "execute".parse().unwrap(),
                gate_id: "execute".parse().unwrap(),
                workspace_root: workspace.root().to_path_buf(),
                worktree: canon_wt,
                admitted_scope: vec!["src/lib.rs".into()],
                target: None,
                max_bytes: 16_384,
                path_policy: Default::default(),
                baseline_ref: None,
                candidate_tree: None,
                candidate_object_dir: None,
                rejected_claim_trees: Vec::new(),
                reserved_task_scopes: Vec::new(),
                lens_globs: vec!["docs/adr/**".to_owned()],
                citation_text: None,
                params: Value::Null,
            },
        )
        .unwrap();
    assert!(adrs["items"]
        .as_array()
        .is_some_and(|a| a.iter().any(|i| i["path"] == "docs/adr/0001-custom-db.md")));
}

#[test]
fn mcp_verify_diff_xray_cochange_and_reuse_hint_parity() {
    use contextunity_acdd::mcp::server::Server;

    // Real passing CLI/MCP `VerifyResp` Diff X-Ray parity (both `[xray.cochange]` and `[xray.reuse_hint]`, zero mocks).
    let xray_ws = Workspace::with_files(&[
        (
            "Cargo.toml",
            "[package]\nname = \"xray_mcp\"\nversion = \"0.1.0\"\nedition = \"2021\"\n",
        ),
        (
            "src/lib.rs",
            "pub mod base;\npub mod sibling;\npub mod probe;\n",
        ),
        (
            "src/base.rs",
            "pub fn shared_target(v: i32) -> i32 { v + 1 }\n\
             pub fn shared_helper(v: i32) -> i32 { v * 2 }\n\
             pub fn canonical_owner(x: i32) -> i32 {\n\
                 let a = x + 10;\n\
                 let b = a * 20;\n\
                 let c = b - 30;\n\
                 let d = c + 40;\n\
                 let e = d * 50;\n\
                 let f = e - 60;\n\
                 shared_target(f) + shared_helper(f)\n\
             }\n\
             pub fn caller_one(x: i32) -> i32 { canonical_owner(x) + 1 }\n",
        ),
        (
            "src/sibling.rs",
            "use crate::base::shared_target;\npub fn untouched_sibling(x: i32) -> i32 { shared_target(x + 9) }\n",
        ),
        (
            "src/probe.rs",
            "use crate::base::shared_target;\npub fn placeholder(x: i32) -> i32 { shared_target(x) }\n",
        ),
        (
            ".acdd/workflows/xray.yaml",
            "version: 2\ninherit: none\ngit: { isolation: in_place, worktrees: manual }\n\
             commands:\n  ok: { command: \"true\" }\n\
             gates:\n  - id: execute\n    proof: command\n    command: ok\n    checks: [{ check: lint.lint, with: { categories: [duplicates] } }]\n",
        ),
    ]);
    let xray_git = |args: &[&str]| {
        let out = std::process::Command::new("git")
            .current_dir(xray_ws.root())
            .args(args)
            .output()
            .unwrap();
        assert!(
            out.status.success(),
            "git {args:?}: {}",
            String::from_utf8_lossy(&out.stderr)
        );
    };
    xray_git(&["init", "-b", "main"]);
    xray_git(&["config", "user.name", "Test"]);
    xray_git(&["config", "user.email", "t@e.com"]);
    xray_git(&["config", "commit.gpgsign", "false"]);
    xray_git(&["add", "."]);
    xray_git(&["commit", "-m", "init xray"]);
    crate::harness::build_workspace(&xray_ws);
    let xray_server = Server::new(xray_ws.root().to_path_buf(), xray_ws.db())
        .with_cache_dir(xray_ws.path(".acdd/extraction-cache"));
    let call_xray = |id: i64, name: &str, args: Value| -> String {
        let (is_err, text) =
            McpTestHarness::invoke_server_direct(&xray_server, id, name, args.clone());
        assert!(!is_err, "{name}({args}) failed: {text}");
        text
    };
    let xray_start: Value = serde_json::from_str(&call_xray(
        201,
        "acdd_state",
        json!({"action":"start","goal":"xray parity","workflow":".acdd/workflows/xray.yaml","scope":["src/probe.rs"],"in_place":true,"format":"json"}),
    ))
    .unwrap();
    let xray_rid = xray_start["run"]["run_id"].as_str().unwrap().to_owned();
    let xray_claim: Value = serde_json::from_str(&call_xray(
        202,
        "acdd_claim",
        json!({"run":&xray_rid,"node":"execute","worker_id":"builder-xray","format":"json"}),
    ))
    .unwrap();
    // Edit src/probe.rs to partially overlap canonical_owner (0.45..0.80 -> [xray.reuse_hint])
    // while sharing `shared_target` with untouched `src/sibling.rs` (-> [xray.cochange]).
    xray_ws.write(
        "src/probe.rs",
        "use crate::base::{shared_helper, shared_target};\n\
         pub fn probe_fn(x: i32) -> i32 {\n\
             let a = x + 10;\n\
             let b = a * 20;\n\
             let c = b - 30;\n\
             let d = c + 40;\n\
             let extra = shared_helper(d) + 777;\n\
             let extra2 = extra * 3;\n\
             shared_target(extra2)\n\
         }\n",
    );
    let xray_verify_json_text = call_xray(
        203,
        "acdd_verify",
        json!({"run":&xray_rid,"node":"execute","worker_id":"builder-xray","claim_revision":xray_claim["claim_revision"],"format":"json"}),
    );
    let xray_verify_json: Value = serde_json::from_str(&xray_verify_json_text).unwrap();
    assert_eq!(xray_verify_json["passed"], json!(true));
    let diags: Vec<&str> = xray_verify_json["check_results"][0]["diagnostics"]
        .as_array()
        .expect("diagnostics array")
        .iter()
        .filter_map(|v| v.as_str())
        .collect();
    assert!(
        diags
            .iter()
            .any(|d| d.starts_with("[xray.cochange]") && d.contains("src/sibling.rs")),
        "expected [xray.cochange] on passing MCP VerifyResp: {diags:?}"
    );
    assert!(
        diags
            .iter()
            .any(|d| d.starts_with("[xray.reuse_hint]") && d.contains("canonical_owner")),
        "expected [xray.reuse_hint] on passing MCP VerifyResp: {diags:?}"
    );
    let xray_verify_md = call_xray(
        204,
        "acdd_verify",
        json!({"run":&xray_rid,"node":"execute","worker_id":"builder-xray","claim_revision":xray_claim["claim_revision"],"format":"markdown"}),
    );
    let claim_rev_str = xray_claim["claim_revision"]
        .as_u64()
        .expect("claim_revision")
        .to_string();
    let cli_verify_args = [
        "verify",
        "execute",
        "--run",
        xray_rid.as_str(),
        "--worker",
        "builder-xray",
        "--claim-revision",
        claim_rev_str.as_str(),
    ];
    let cli_verify_json_out = crate::cli::run_cli_json(&xray_ws, &cli_verify_args);
    assert!(
        cli_verify_json_out.status.success(),
        "CLI verify JSON failed: {}",
        String::from_utf8_lossy(&cli_verify_json_out.stderr)
    );
    let cli_verify_envelope: Value =
        serde_json::from_slice(&cli_verify_json_out.stdout).expect("CLI VerifyResp JSON");
    let cli_verify_json = cli_verify_envelope
        .get("Verify")
        .unwrap_or(&cli_verify_envelope);
    assert_eq!(cli_verify_json["passed"], json!(true));
    assert_eq!(cli_verify_json["passed"], xray_verify_json["passed"]);
    assert_eq!(
        cli_verify_json["execution_digest"], xray_verify_json["execution_digest"],
        "CLI and MCP execution_digest must match"
    );
    assert_eq!(
        cli_verify_json["check_results"][0]["diagnostics"],
        xray_verify_json["check_results"][0]["diagnostics"],
        "CLI and MCP VerifyResp Diff X-Ray diagnostics must match"
    );
    let cli_verify_md_out = crate::cli::run_cli(&xray_ws, &cli_verify_args);
    assert!(
        cli_verify_md_out.status.success(),
        "CLI verify markdown failed: {}",
        String::from_utf8_lossy(&cli_verify_md_out.stderr)
    );
    let cli_verify_md = String::from_utf8_lossy(&cli_verify_md_out.stdout);
    let strip_log_relpath = |md: &str| -> String {
        md.trim_end()
            .lines()
            .filter(|line| !line.starts_with("- **log_relpath**:"))
            .collect::<Vec<_>>()
            .join("\n")
    };
    assert_ne!(
        cli_verify_json["log_relpath"], xray_verify_json["log_relpath"],
        "repeated verify attempts in the same claim revision must use unique log_relpath"
    );
    assert_eq!(
        strip_log_relpath(&xray_verify_md),
        strip_log_relpath(&cli_verify_md),
        "MCP and CLI markdown rendering of passing VerifyResp Diff X-Ray must be identical"
    );
}

#[test]
fn preset_spec_exposes_only_spec_and_docs_tools_without_state_sqlite() {
    let workspace = Workspace::with_files(&[("acdd.yaml", "preset: spec\n")]);
    for (preset, expected_count, expected_subset, forbidden_subset) in [
        (
            "full",
            17usize,
            &["acdd_state", "acdd_search", "get_doc", "acdd_read"][..],
            &[][..],
        ),
        (
            "index",
            12usize,
            &[
                "code_map_overview",
                "ast_grep_search",
                "get_doc",
                "acdd_search",
                "acdd_read",
                "acdd_guide",
            ][..],
            &["acdd_state", "acdd_claim", "acdd_blackboard"][..],
        ),
        (
            "spec",
            4usize,
            &["acdd_guide", "acdd_read", "acdd_search", "get_doc"][..],
            &["acdd_state", "acdd_claim", "code_map_overview"][..],
        ),
        (
            "state",
            8usize,
            &[
                "acdd_state",
                "acdd_claim",
                "acdd_verify",
                "acdd_submit",
                "acdd_blackboard",
                "acdd_search",
                "acdd_read",
                "acdd_guide",
            ][..],
            &["code_map_overview", "get_doc"][..],
        ),
        (
            "minimal",
            3usize,
            &["acdd_search", "acdd_read", "acdd_guide"][..],
            &["acdd_state", "code_map_overview", "get_doc"][..],
        ),
    ] {
        workspace.write("acdd.yaml", &format!("preset: {preset}\n"));
        let mut client = McpTestHarness::spawn(
            workspace.root(),
            &workspace.db(),
            &format!("preset-{preset}"),
        )
        .expect("spawn server");
        let initialized = client
            .request_value(
                "initialize",
                json!({
                    "protocolVersion":"2025-03-26", "capabilities":{},
                    "clientInfo":{"name":"in-process-test","version":"1"}
                }),
            )
            .expect("initialize server");
        assert!(
            initialized.get("error").is_none(),
            "{preset}: {initialized}"
        );
        client
            .notify("notifications/initialized", json!({}))
            .expect("notify initialized");
        let listed = client
            .request_value("tools/list", json!({}))
            .expect("tools/list");
        let mut names: Vec<&str> = listed["result"]["tools"]
            .as_array()
            .expect("tools array")
            .iter()
            .filter_map(|t| t["name"].as_str())
            .collect();
        names.sort_unstable();
        assert_eq!(names.len(), expected_count, "{preset}: {names:?}");
        for req in expected_subset {
            assert!(names.contains(req), "{preset}: missing {req} in {names:?}");
        }
        for forbid in forbidden_subset {
            assert!(
                !names.contains(forbid),
                "{preset}: unexpected {forbid} in {names:?}"
            );
        }
        if preset == "spec" {
            let (_, disabled_resp) = client
                .call("acdd_state", json!({"action": "status"}))
                .expect("MCP transport");
            assert_eq!(disabled_resp["result"]["isError"], true, "{disabled_resp}");
            let msg = disabled_resp["result"]["content"][0]["text"]
                .as_str()
                .unwrap_or("");
            assert!(msg.contains("FEATURE_DISABLED"), "{msg}");
        }
        client.finish().expect("server finishes cleanly");
    }
    assert!(!workspace.path(".acdd/state.sqlite").exists());
}

#[test]
fn mcp_claim_oversized_envelope_aborts_before_committing_json_and_markdown() {
    let workspace = crate::harness::session_workspace();
    workspace.write(
        ".acdd/workflows/quote-heavy.yaml",
        r#"version: 2
inherit: none
agents:
  worker:
    mode: subagent
gates:
  - id: items
    swarm:
      over: input.items
      gates:
        - id: work
          agent: worker
          proof: none
          save: none
"#,
    );
    workspace.write(
        "acdd.yaml",
        "adapter_version: 1\nresponse:\n  max_output_bytes: 8000\n",
    );
    let mut client =
        McpTestHarness::with_session(&workspace, "oversize-session").expect("MCP initialize");
    let quotes = "\"".repeat(1_100);
    let started = client
        .payload(
            "acdd_state",
            json!({
                "action": "start",
                "goal": "oversized quote envelope check",
                "workflow": ".acdd/workflows/quote-heavy.yaml",
                "in_place": true,
                "inputs": { "items": [{ "id": "q1", "payload": quotes }] },
                "worktree": workspace.root(),
                "format": "json"
            }),
        )
        .expect("start should succeed");
    let run_id = started["run"]["run_id"].as_str().unwrap().to_owned();

    for fmt in ["json", "markdown"] {
        let (_, resp) = client
            .call(
                "acdd_claim",
                json!({
                    "run": run_id,
                    "node": "q1.work",
                    "worker_id": "w-quote",
                    "worktree": workspace.root(),
                    "format": fmt
                }),
            )
            .expect("MCP transport");
        // Either reclaimed `inputs` fits within envelope OR failed closed before commit;
        // if it errored, `show` must confirm `q1.work` is still `ready` (unclaimed).
        if resp["result"]["isError"] == true {
            let show = client
                .payload(
                    "acdd_state",
                    json!({
                        "action": "show",
                        "run": run_id,
                        "node": "q1.work",
                        "worktree": workspace.root(),
                        "format": "json"
                    }),
                )
                .expect("show should succeed");
            assert_eq!(
                show["node"]["status"], "ready",
                "failed {fmt} claim must leave gate unclaimed: {show}"
            );
        } else {
            // If it succeeded by reclaiming `inputs`, it must have fit within max_output_bytes
            // without triggering the post-commit `Tool output exceeds the response byte limit` error.
            let text = resp["result"]["content"][0]["text"].as_str().unwrap_or("");
            assert!(
                !text.contains("exceeds the response byte limit"),
                "unexpected post-commit truncation error for {fmt}: {text}"
            );
        }
    }
    client.finish().expect("server finishes cleanly");
}

#[test]
fn disabled_modules_hide_tools_and_readonly_state_queries_never_create_state_db() {
    let workspace = Workspace::with_files(&[("acdd.yaml", "roots: [.]\n")]);
    let mut client = McpTestHarness::new(&workspace).expect("MCP server");
    for (tool, arguments) in [
        ("acdd_state", json!({"action": "status"})),
        ("acdd_state", json!({"action": "list"})),
        ("acdd_state", json!({"action": "next"})),
        ("acdd_state", json!({"action": "observability"})),
        ("acdd_state", json!({"action": "context"})),
        ("acdd_blackboard", json!({"action": "read"})),
    ] {
        #[expect(
            clippy::let_underscore_must_use,
            reason = "the query outcome is irrelevant; only the absence of state.sqlite is asserted"
        )]
        let _ = client.call(tool, arguments);
        assert!(
            !workspace.path(".acdd/state.sqlite").exists(),
            "read-only query {tool} must not create state.sqlite"
        );
    }

    for (disabled, hidden, call, arguments) in [
        (
            "[state]",
            &[
                "acdd_state",
                "acdd_claim",
                "acdd_verify",
                "acdd_submit",
                "acdd_blackboard",
            ][..],
            "acdd_state",
            json!({"action": "status"}),
        ),
        (
            "[code]",
            &["code_map_overview", "ast_grep_search"][..],
            "acdd_search",
            json!({"pattern": "main", "scope": "code"}),
        ),
        (
            "[docs]",
            &["get_doc"][..],
            "acdd_search",
            json!({"pattern": "readme", "scope": "docs"}),
        ),
        (
            "[code, docs]",
            &["code_map_overview", "get_doc"][..],
            "acdd_search",
            json!({"pattern": "main", "scope": "all"}),
        ),
    ] {
        let isolated = Workspace::with_files(&[(
            "acdd.yaml",
            &format!("roots: [.]\nmodules:\n  disabled: {disabled}\n"),
        )]);
        let mut client = McpTestHarness::new(&isolated).expect("MCP server");
        let listed = client
            .request_value("tools/list", json!({}))
            .expect("tools/list");
        let names: Vec<&str> = listed["result"]["tools"]
            .as_array()
            .expect("tools array")
            .iter()
            .filter_map(|tool| tool["name"].as_str())
            .collect();
        for tool in hidden {
            assert!(
                !names.contains(tool),
                "{tool} must be hidden for disabled {disabled}"
            );
        }
        let (_, response) = client.call(call, arguments).expect("MCP transport");
        assert_eq!(
            response["result"]["isError"], true,
            "{disabled}: {response}"
        );
        let text = response["result"]["content"][0]["text"].as_str().unwrap();
        assert!(text.contains("FEATURE_DISABLED"), "{disabled}: {text}");
        assert!(!isolated.path(".acdd/state.sqlite").exists());
    }
}
