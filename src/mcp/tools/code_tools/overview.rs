use super::shared::{attach_admission_meta, decode_code_value, responding_blocking, Presentation};
use crate::{
    format::{DiscoveryKind, OperationKind, OutputFormat},
    mcp::{server::Server, tools::inputs::OverviewInput},
};
use acdd_core::{
    config::Adapter,
    ports::code_client::CodeRequest,
    response::QueryOptions,
    subsystems::{SubsystemId, ToolId},
};
use rmcp::model::CallToolResult;
use serde_json::{json, Value};

fn unavailable_active_runs(cause: impl Into<String>) -> Value {
    json!({
        "availability": "unavailable",
        "cause": cause.into(),
        "items": [],
        "field": "active_runs",
    })
}

fn overview_active_runs(server: &Server, adapter: &Adapter, page: &QueryOptions) -> Value {
    if !adapter.modules.is_subsystem_enabled(SubsystemId::State) {
        return unavailable_active_runs("state module is disabled in acdd.yaml");
    }
    let state_db = match acdd_state::usecases::deps::try_resolve_effective_state_db(
        &server.root,
        server.state_db(),
    ) {
        Ok(path) => path,
        Err(err) => return unavailable_active_runs(err.to_string()),
    };
    if !state_db.is_file() {
        return json!({
            "availability": "available",
            "total": 0,
            "offset": page.offset,
            "limit": page.limit,
            "items": [],
            "omitted": 0,
            "continuation_available": false,
            "generation": Value::Null,
        });
    }
    match acdd_state::usecases::queries::list_active_runs_readonly(&state_db) {
        Ok(runs) => {
            let total = runs.len();
            let start = page.offset.min(total);
            let end = start.saturating_add(page.limit).min(total);
            let items: Vec<Value> = runs[start..end]
                .iter()
                .map(|r| {
                    json!({
                        "run_id": r.run_id,
                        "run_name": r.run_name,
                        "collection": r.collection,
                        "profile_id": r.profile_id,
                        "isolation": r.isolation.as_str(),
                        "spec_path": r.spec_path,
                        "status": r.status.as_str(),
                        "worktree": r.worktree,
                        "created_at": r.created_at,
                    })
                })
                .collect();
            let omitted = total.saturating_sub(end);
            json!({
                "availability": "available",
                "total": total,
                "offset": page.offset,
                "limit": page.limit,
                "items": items,
                "omitted": omitted,
                "continuation_available": end < total,
                "generation": Value::Null,
            })
        }
        Err(err) => unavailable_active_runs(err.to_string()),
    }
}

pub(in super::super) async fn code_map_overview(
    server: &Server,
    p: OverviewInput,
) -> CallToolResult {
    let format = p.page.output_format();
    responding_blocking(
        server,
        Presentation {
            output_format: format,
            uri_options: p.page.uri_options(None),
            operation: OperationKind::Navigation,
            title: ToolId::CodeMapOverview.as_str(),
            explain: None,
            discovery: Some(DiscoveryKind::Overview),
        },
        move |server, adapter, policy| {
            let path = p.path()?;
            let page = p.page.resolve(policy, None)?;
            let req = CodeRequest::FullOverview {
                path: path.map(str::to_owned),
                aspects: p.aspects.clone().unwrap_or_default(),
                limit: Some(page.limit),
                offset: Some(page.offset),
                generation: page.generation.clone(),
            };
            let (resp, admission) = server.call_code_with_refresh(&req)?;
            let mut result = decode_code_value(resp, ToolId::CodeMapOverview.as_str())?;
            if !result.get("workspace_root").is_some_and(Value::is_string) {
                result["workspace_root"] = json!(server.root.display().to_string());
            }
            if path.is_none() {
                if let Some(discovery) = result.get_mut("discovery").and_then(Value::as_object_mut)
                {
                    discovery.insert(
                        "active_runs".into(),
                        overview_active_runs(server, adapter, &page),
                    );
                }
            }
            attach_admission_meta(&mut result, admission)?;
            if format == OutputFormat::Markdown {
                result["request_scope"] = json!({
                    "workspace_root": server.root.display().to_string(),
                    "aspects": p.aspects,
                    "path": path,
                });
            }
            Ok(result)
        },
    )
    .await
}
