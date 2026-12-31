use super::shared::{call_code_value, detail_as_str, responding_blocking, Presentation};
use crate::state_bridge::code_domain::command::{parse_explain_direction, parse_impact_direction};
use crate::{
    engine::guide,
    format::{DiscoveryKind, OperationKind, OutputFormat},
    mcp::{
        response,
        server::Server,
        tools::inputs::{
            Ast, Explain, GetDoc, Guide, Impact, Inspect, PageInput, PageUriOptions, SourceInput,
        },
    },
};
use acdd_core::{
    ports::code_client::{CodeDocDetail, CodeRequest},
    response::{Detail, QueryOptions, ResponsePolicy, SourceOptions},
    subsystems::ToolId,
};
use rmcp::model::CallToolResult;
use serde_json::{json, Value};

const DEFAULT_AST_SEARCH_LIMIT: usize = 15;

fn nav_presentation(
    format: OutputFormat,
    uri_options: PageUriOptions,
    tool: ToolId,
    explain: Option<bool>,
    discovery: Option<DiscoveryKind>,
) -> Presentation {
    Presentation {
        output_format: format,
        uri_options,
        operation: OperationKind::Navigation,
        title: tool.as_str(),
        explain,
        discovery,
    }
}

fn attach_md_scope(result: &mut Value, format: OutputFormat, scope: Value) {
    if format == OutputFormat::Markdown {
        result["request_scope"] = scope;
    }
}

fn resolve_nav_page_and_source(
    page_input: &PageInput,
    source_input: &SourceInput,
    policy: &ResponsePolicy,
) -> anyhow::Result<(QueryOptions, SourceOptions, &'static str)> {
    let page = page_input.resolve(policy, None)?;
    let source =
        source_input.resolve_with(policy, page_input.generation.as_deref(), Some(false))?;
    let detail_str = detail_as_str(page.detail);
    Ok((page, source, detail_str))
}

pub(in super::super) async fn code_map_inspect(server: &Server, p: Inspect) -> CallToolResult {
    let format = p.page.output_format();
    responding_blocking(
        server,
        nav_presentation(
            format,
            p.page.uri_options(None),
            ToolId::CodeMapInspect,
            Some(false),
            Some(DiscoveryKind::Inspect),
        ),
        move |server, _adapter, policy| {
            let selector = p.selector()?;
            let path = p.path()?;
            let (page, source, detail_str) =
                resolve_nav_page_and_source(&p.page, &p.source_input, policy)?;
            let req = CodeRequest::Inspect {
                selector: selector.to_owned(),
                path: path.map(str::to_owned),
                limit: Some(page.limit),
                offset: Some(page.offset),
                generation: page.generation.clone(),
                show_source: p.source_input.show_source,
                leading_lines: Some(source.leading_lines),
                max_body_lines: Some(source.max_body_lines),
                source_offset: Some(source.offset),
                detail: Some(detail_str.to_owned()),
                show_doc: Some(p.show_doc),
                include_coverage: p.include_coverage,
            };
            let mut result = call_code_value(server, &req, ToolId::CodeMapInspect.as_str())?;
            attach_md_scope(
                &mut result,
                format,
                json!({
                    "workspace_root": server.root.display().to_string(),
                    "selector": selector,
                    "path": path,
                }),
            );
            Ok(result)
        },
    )
    .await
}

pub(in super::super) async fn code_map_impact(server: &Server, p: Impact) -> CallToolResult {
    let format = p.page.output_format();
    let uri_options = p.page.uri_options(None);
    responding_blocking(
        server,
        Presentation {
            output_format: format,
            uri_options,
            operation: OperationKind::Navigation,
            title: ToolId::CodeMapImpact.as_str(),
            explain: None,
            discovery: None,
        },
        move |server, _adapter, policy| {
            let selector = p.selector()?;
            let path = p.path()?;
            let page = p.page.resolve(policy, None)?;
            let req = CodeRequest::Impact {
                selector: selector.map(str::to_owned),
                changes: p.changes.clone(),
                path: path.map(str::to_owned),
                direction: parse_impact_direction(&p.direction)?,
                depth: Some(p.depth),
                limit: Some(page.limit),
                offset: Some(page.offset),
                generation: page.generation.clone(),
            };
            call_code_value(server, &req, ToolId::CodeMapImpact.as_str())
        },
    )
    .await
}

pub(in super::super) async fn code_map_explain(server: &Server, p: Explain) -> CallToolResult {
    let format = p.page.output_format();
    let uri_options = p.page.uri_options(None);
    responding_blocking(
        server,
        Presentation {
            output_format: format,
            uri_options,
            operation: OperationKind::Navigation,
            title: ToolId::CodeMapExplain.as_str(),
            explain: Some(true),
            discovery: None,
        },
        move |server, _adapter, policy| {
            let selector = p.selector()?;
            let path = p.path()?;
            let (page, source, detail_str) =
                resolve_nav_page_and_source(&p.page, &p.source_input, policy)?;
            let req = CodeRequest::Explain {
                selector: selector.to_owned(),
                path: path.map(str::to_owned),
                direction: parse_explain_direction(p.direction.as_deref())?,
                limit: Some(page.limit),
                offset: Some(page.offset),
                generation: page.generation.clone(),
                show_source: p.source_input.show_source,
                leading_lines: Some(source.leading_lines),
                max_body_lines: Some(source.max_body_lines),
                source_offset: Some(source.offset),
                detail: Some(detail_str.to_owned()),
                show_doc: Some(p.show_doc),
                include_coverage: p.include_coverage,
            };
            call_code_value(server, &req, ToolId::CodeMapExplain.as_str())
        },
    )
    .await
}

pub(in super::super) async fn ast_grep_search(server: &Server, p: Ast) -> CallToolResult {
    let format = p.page.output_format();
    let uri_options = p.page.uri_options(None);
    responding_blocking(
        server,
        Presentation {
            output_format: format,
            uri_options,
            operation: OperationKind::Navigation,
            title: ToolId::AstGrepSearch.as_str(),
            explain: None,
            discovery: Some(DiscoveryKind::Ast),
        },
        move |server, _adapter, policy| {
            let pattern = p.pattern()?;
            let path = p.path()?;
            let mut options = p.page.resolve(policy, None)?;
            if p.page.limit.is_none() {
                options.limit = DEFAULT_AST_SEARCH_LIMIT.min(policy.page_size).max(1);
            }
            let req = CodeRequest::AstGrep {
                pattern: pattern.to_owned(),
                language: p.language.clone(),
                path: path.map(str::to_owned),
                limit: Some(options.limit),
                offset: Some(options.offset),
                generation: options.generation.clone(),
            };
            let mut result = call_code_value(server, &req, ToolId::AstGrepSearch.as_str())?;
            result["pattern"] = json!(pattern);
            if result
                .get("language")
                .and_then(Value::as_str)
                .is_none_or(str::is_empty)
            {
                result["language"] = json!(p.language.as_deref().unwrap_or(""));
            }
            if format == OutputFormat::Markdown {
                let resolved_lang = result
                    .get("language")
                    .and_then(Value::as_str)
                    .unwrap_or_default()
                    .to_owned();
                result["request_scope"] = json!({
                    "workspace_root": server.root.display().to_string(),
                    "pattern": pattern,
                    "language": resolved_lang,
                    "path": path,
                });
            }
            Ok(result)
        },
    )
    .await
}

pub(in super::super) async fn get_doc(server: &Server, p: GetDoc) -> CallToolResult {
    let format = p.page.output_format();
    let uri_options = p.page.uri_options(Some(Detail::Full));
    responding_blocking(
        server,
        Presentation {
            output_format: format,
            uri_options,
            operation: OperationKind::Navigation,
            title: ToolId::GetDoc.as_str(),
            explain: None,
            discovery: None,
        },
        move |server, _adapter, policy| {
            let mut page = p.page.resolve(policy, None)?;
            if p.page.detail.is_none() {
                page.detail = Detail::Full;
            }
            let detail = match page.detail {
                Detail::Full => CodeDocDetail::Full,
                Detail::Compact => CodeDocDetail::Compact,
            };
            let req = CodeRequest::GetDoc {
                target: p.path_or_id()?.to_owned(),
                section: p.section.clone(),
                detail,
                limit: Some(page.limit),
                offset: Some(page.offset),
                generation: page.generation.clone(),
                include_candidates: p.include_candidates,
            };
            call_code_value(server, &req, ToolId::GetDoc.as_str())
        },
    )
    .await
}

pub(in super::super) async fn acdd_guide(server: &Server, p: Guide) -> CallToolResult {
    let format = p.format.unwrap_or_default();
    let topic = p
        .topic
        .as_deref()
        .map(str::trim)
        .filter(|t| !t.is_empty())
        .unwrap_or("query")
        .to_owned();
    if topic == "init" {
        let root = server.root.clone();
        let force = p.force;
        return match tokio::task::spawn_blocking(move || guide::run(&root, &topic, force)).await {
            Ok(result) => response::result_for(
                result,
                &ResponsePolicy::default(),
                format,
                OperationKind::Guide,
                ToolId::AcddGuide.as_str(),
                None,
            ),
            Err(err) => response::result_for(
                Err(anyhow::anyhow!("MCP guide blocking task failed: {err}")),
                &ResponsePolicy::default(),
                format,
                OperationKind::Guide,
                ToolId::AcddGuide.as_str(),
                None,
            ),
        };
    }
    responding_blocking(
        server,
        Presentation {
            output_format: format,
            uri_options: PageUriOptions::default(),
            operation: OperationKind::Guide,
            title: ToolId::AcddGuide.as_str(),
            explain: None,
            discovery: None,
        },
        move |server, adapter, _| {
            let provider = crate::state_bridge::code_provider_for(
                &server.root,
                &server.root,
                Some(&server.db),
            );
            guide::run_with_adapter(&server.root, &topic, p.force, adapter, Some(&provider))
        },
    )
    .await
}
