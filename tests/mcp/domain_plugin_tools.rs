//! Plugin domain tool listing, validation, output parity, and capability gating through the MCP server handler.

use acdd_core::contracts::schema::{AdditionalPropertiesDef, SchemaDef};
use acdd_core::ports::{
    is_builtin_mcp_tool, DomainActionReq, DomainActionResult, DomainCapabilities,
    DomainCheckOutcome, DomainCheckReq, DomainContextReq, DomainProvider, DomainToolDef,
    DomainToolOutput, DomainToolReq,
};
use contextunity_acdd::mcp::server::Server;
use rmcp::model::{CallToolRequestParams, CallToolResponse, CallToolResult, NumberOrString};
use rmcp::service::{serve_directly, Peer, RequestContext, RoleServer};
use rmcp::ServerHandler;
use serde_json::Value;
use std::collections::BTreeSet;
use std::path::PathBuf;
use std::sync::Arc;

struct MockHttpProvider;
impl DomainProvider for MockHttpProvider {
    fn domain_id(&self) -> &str {
        "http"
    }
    fn capabilities(&self) -> DomainCapabilities {
        let mut schema = SchemaDef::object();
        schema.properties.insert("url".into(), SchemaDef::string());
        schema
            .properties
            .insert("oversize".into(), SchemaDef::of_type("boolean"));
        schema.required = vec!["url".into()];
        schema.additional_properties = Some(AdditionalPropertiesDef::Boolean(false));
        DomainCapabilities {
            tools: vec![DomainToolDef {
                name: "probe".into(),
                description: "Probe an HTTP endpoint".into(),
                input_schema: schema,
                read_only: true,
            }],
            ..DomainCapabilities::default()
        }
    }
    fn execute_action(
        &self,
        _action: &str,
        _params: &Value,
        _idempotency_key: &str,
        _req: &DomainActionReq,
    ) -> anyhow::Result<DomainActionResult> {
        unreachable!()
    }
    fn run_check(
        &self,
        _check: &str,
        _params: &Value,
        _req: &DomainCheckReq,
    ) -> anyhow::Result<DomainCheckOutcome> {
        unreachable!()
    }
    fn provide_context(&self, _lens: &str, _req: &DomainContextReq) -> anyhow::Result<Value> {
        unreachable!()
    }
    fn call_tool(
        &self,
        tool: &str,
        args: &Value,
        _req: &DomainToolReq,
    ) -> anyhow::Result<DomainToolOutput> {
        anyhow::ensure!(tool == "probe");
        let url = args["url"].as_str().unwrap_or("");
        if args["oversize"].as_bool() == Some(true) {
            return Ok(DomainToolOutput::Markdown("x".repeat(200_000)));
        }
        if args["url"] == "json_out" {
            return Ok(DomainToolOutput::Json(
                serde_json::json!({"status": 200, "url": url}),
            ));
        }
        Ok(DomainToolOutput::Markdown(format!(
            "# Probe\n\nOK: {url}\n"
        )))
    }
}

async fn make_peer_ctx(
    id: i64,
) -> (
    rmcp::service::RunningService<RoleServer, Server>,
    tokio::io::DuplexStream,
    RequestContext<RoleServer>,
) {
    let (client, transport) = tokio::io::duplex(4096);
    let (reader, writer) = tokio::io::split(transport);
    let dummy = Server::new(PathBuf::new(), PathBuf::new());
    let running = serve_directly(dummy, (reader, writer), None);
    let peer: Peer<RoleServer> = running.peer().clone();
    let ctx = RequestContext::new(NumberOrString::Number(id), peer);
    (running, client, ctx)
}

async fn call_raw(
    server: &Server,
    name: &str,
    args: Value,
    ctx: RequestContext<RoleServer>,
) -> CallToolResult {
    let req = CallToolRequestParams::new(name.to_owned())
        .with_arguments(args.as_object().cloned().unwrap_or_default());
    let CallToolResponse::Complete(res) = server.call_tool(req, ctx).await.unwrap() else {
        panic!("expected complete CallToolResponse");
    };
    res
}

#[tokio::test]
async fn mcp_18_builtin_tools_and_plugin_tool_contract() {
    let ws = acdd_core::fs::ScopedTempDir::create("acdd-mcp-tools-18tools").unwrap();
    std::fs::write(
        ws.path().join("acdd.yaml"),
        "roots: [.]\nmodules:\n  domains:\n    http: true\n",
    )
    .unwrap();
    let mut server = Server::new(
        ws.path().to_path_buf(),
        ws.path().join(".acdd/code-map.sqlite"),
    );
    server = server.with_extra_domain_providers(vec![Arc::new(MockHttpProvider)]);

    let info = server.get_info();
    assert_eq!(info.server_info.version, env!("CARGO_PKG_VERSION"));
    let instructions = info.instructions.as_deref().unwrap_or("");
    assert!(
        instructions.contains("18 tools"),
        "expected dynamic 17+1=18 tools in instructions: {instructions}"
    );

    let (_running, _client, ctx) = make_peer_ctx(1).await;
    let listed = server.list_tools(None, ctx.clone()).await.unwrap();
    let names: BTreeSet<String> = listed
        .tools
        .iter()
        .map(|t| t.name.as_ref().to_owned())
        .collect();
    assert_eq!(names.len(), 18);
    assert!(names.contains("http_probe"));
    assert_eq!(
        names
            .iter()
            .filter(|name| name.as_str() != "http_probe" && is_builtin_mcp_tool(name))
            .count(),
        17
    );
    for legacy in [
        "code_map_tests",
        "code_map_prove_removal",
        "task_list",
        "task_claim",
        "task_submit",
        "task_manage",
        "task_blackboard",
        "session_checkpoint",
        "forge_guide",
    ] {
        assert!(!names.contains(legacy), "legacy tool {legacy} leaked");
    }

    let plugin_tool = listed
        .tools
        .iter()
        .find(|t| t.name.as_ref() == "http_probe")
        .unwrap();
    assert_eq!(
        plugin_tool
            .annotations
            .as_ref()
            .and_then(|a| a.read_only_hint),
        Some(true)
    );
    assert!(plugin_tool.input_schema["properties"].get("url").is_some());
    assert!(server.get_tool("http_probe").is_some());

    // Typo rejected with Levenshtein suggestion
    let (_, _, c1) = make_peer_ctx(2).await;
    let typo = call_raw(
        &server,
        "http_probe",
        serde_json::json!({"ur": "https://example.com"}),
        c1,
    )
    .await;
    assert_eq!(typo.is_error, Some(true));
    let typo_text = typo.content[0].as_text().unwrap().text.as_str();
    assert!(typo_text.contains("rejected_arguments") && typo_text.contains("url"));

    // Invalid schema type fails closed
    let (_, _, c2) = make_peer_ctx(3).await;
    let bad_type = call_raw(&server, "http_probe", serde_json::json!({"url": 123}), c2).await;
    assert_eq!(bad_type.is_error, Some(true));

    // Markdown & JSON output parity
    let (_, _, c3) = make_peer_ctx(4).await;
    let md = call_raw(
        &server,
        "http_probe",
        serde_json::json!({"url": "https://example.com", "format": "markdown"}),
        c3,
    )
    .await;
    assert_ne!(md.is_error, Some(true));
    assert!(md.content[0]
        .as_text()
        .unwrap()
        .text
        .contains("OK: https://example.com"));

    let (_, _, c4) = make_peer_ctx(5).await;
    let js = call_raw(
        &server,
        "http_probe",
        serde_json::json!({"url": "json_out", "format": "json"}),
        c4,
    )
    .await;
    assert_ne!(js.is_error, Some(true));
    let parsed: Value =
        serde_json::from_str(js.content[0].as_text().unwrap().text.as_str()).unwrap();
    assert_eq!(parsed["status"], 200);

    // Oversized plugin output clamped by response::enforce
    let (_, _, c5) = make_peer_ctx(6).await;
    let big = call_raw(
        &server,
        "http_probe",
        serde_json::json!({"url": "https://example.com", "oversize": true}),
        c5,
    )
    .await;
    assert_eq!(big.is_error, Some(true));
    assert!(big.content[0]
        .as_text()
        .unwrap()
        .text
        .contains("exceeds the response byte limit"));
}

#[tokio::test]
async fn mcp_disabled_http_domain_hides_plugin_tool_and_fails_closed() {
    for (idx, yaml) in [
        "roots: [.]\nmodules:\n  domains:\n    http: false\n",
        "roots: [.]\n",
    ]
    .into_iter()
    .enumerate()
    {
        let ws =
            acdd_core::fs::ScopedTempDir::create(&format!("acdd-mcp-tools-http-{idx}")).unwrap();
        std::fs::write(ws.path().join("acdd.yaml"), yaml).unwrap();
        let mut s = Server::new(
            ws.path().to_path_buf(),
            ws.path().join(".acdd/code-map.sqlite"),
        );
        s = s.with_extra_domain_providers(vec![Arc::new(MockHttpProvider)]);
        let (_, _, ctx) = make_peer_ctx(100 + i64::try_from(idx).unwrap()).await;
        let listed = s.list_tools(None, ctx).await.unwrap();
        assert!(
            !listed.tools.iter().any(|t| t.name.as_ref() == "http_probe"),
            "http_probe should be hidden for {yaml}"
        );
        let (_, _, c2) = make_peer_ctx(200 + i64::try_from(idx).unwrap()).await;
        let res = call_raw(
            &s,
            "http_probe",
            serde_json::json!({"url": "https://example.com"}),
            c2,
        )
        .await;
        assert_eq!(res.is_error, Some(true));
        let text = res.content[0].as_text().unwrap().text.as_str();
        assert!(text.contains("DOMAIN_CAPABILITY_UNAVAILABLE"), "{text}");
        // An unregistered tool whose rejection text mentions "disabled" never takes the plugin route.
        let (_, _, c3) = make_peer_ctx(300 + i64::try_from(idx).unwrap()).await;
        let unregistered = call_raw(&s, "http_disabled", serde_json::json!({}), c3).await;
        assert_eq!(unregistered.is_error, Some(true));
        let text = unregistered.content[0].as_text().unwrap().text.as_str();
        assert!(!text.contains("DOMAIN_CAPABILITY_UNAVAILABLE"), "{text}");
        assert!(!ws.path().join(".acdd/state.sqlite").exists());
    }
}
