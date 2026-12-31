//! Shared MCP presentation, response decoding, and direction/SQL helpers for `code_tools`.

use crate::{
    format::{attach_response_presentation_uris, DiscoveryKind, OperationKind, OutputFormat},
    mcp::{
        response,
        server::{CallAdmissionMeta, Server},
        tools::inputs::PageUriOptions,
    },
};
use acdd_core::{
    config::Adapter,
    ports::code_client::{CodeLintOp, CodeRequest, CodeResponse},
    response::{Detail, ResponsePolicy},
};
use rmcp::model::CallToolResult;
use serde_json::{json, Value};

/// Per-request presentation inputs shared by every MCP response.
pub(super) struct Presentation {
    pub(super) output_format: OutputFormat,
    pub(super) uri_options: PageUriOptions,
    pub(super) operation: OperationKind,
    pub(super) title: &'static str,
    pub(super) explain: Option<bool>,
    pub(super) discovery: Option<DiscoveryKind>,
}

pub(super) async fn responding_blocking(
    server: &Server,
    presentation: Presentation,
    run: impl FnOnce(&Server, &Adapter, &ResponsePolicy) -> anyhow::Result<Value> + Send + 'static,
) -> CallToolResult {
    let run = move |server: &Server, adapter: &_, policy: &_, _: &mut OperationKind| {
        run(server, adapter, policy)
    };
    responding_blocking_resolved(server, presentation, run).await
}

/// Like [`responding_blocking`], but `run` may replace `operation` once its mode is resolved.
pub(super) async fn responding_blocking_resolved(
    server: &Server,
    presentation: Presentation,
    run: impl FnOnce(&Server, &Adapter, &ResponsePolicy, &mut OperationKind) -> anyhow::Result<Value>
        + Send
        + 'static,
) -> CallToolResult {
    let server = server.clone();
    let (output_format, operation, title) = (
        presentation.output_format,
        presentation.operation,
        presentation.title,
    );
    match tokio::task::spawn_blocking(move || {
        responding_with_presentation(&server, presentation, |adapter, policy, operation| {
            run(&server, adapter, policy, operation)
        })
    })
    .await
    {
        Ok(res) => res,
        Err(err) => response::result_for(
            Err(anyhow::anyhow!("MCP blocking task failed: {err}")),
            &ResponsePolicy::default(),
            output_format,
            operation,
            title,
            None,
        ),
    }
}

fn responding_with_presentation(
    server: &Server,
    presentation: Presentation,
    run: impl FnOnce(&Adapter, &ResponsePolicy, &mut OperationKind) -> anyhow::Result<Value>,
) -> CallToolResult {
    let Presentation {
        output_format,
        uri_options,
        mut operation,
        title,
        explain,
        discovery,
    } = presentation;
    match server.adapter_snapshot() {
        Ok(adapter) => {
            let mut value = run(&adapter, &adapter.response, &mut operation);
            if output_format == OutputFormat::Markdown {
                let include_uris = uri_options.enabled(&adapter.response);
                if let (Some(DiscoveryKind::Overview), Ok(value)) = (discovery, &mut value) {
                    if !value.get("workspace_root").is_some_and(Value::is_string) {
                        value["workspace_root"] = json!(server.root.display().to_string());
                    }
                }
                if let (true, Ok(value)) = (include_uris, &mut value) {
                    attach_response_presentation_uris(
                        &server.root,
                        &adapter,
                        value,
                        title,
                        operation,
                        discovery,
                    );
                }
            }
            response::result_for_presented(
                value,
                &adapter.response,
                output_format,
                operation,
                title,
                explain,
                discovery,
            )
        }
        Err(error) => response::result_for_presented(
            Err(error),
            &ResponsePolicy::default(),
            output_format,
            operation,
            title,
            explain,
            discovery,
        ),
    }
}

pub(super) fn attach_admission_meta(
    val: &mut Value,
    admission: CallAdmissionMeta,
) -> anyhow::Result<()> {
    let Some(obj) = val.as_object_mut() else {
        return Ok(());
    };
    if let Some(freshness) = admission.freshness {
        obj.insert("freshness".into(), serde_json::to_value(freshness)?);
    }
    if !admission.diagnostics.is_empty() {
        obj.insert(
            "diagnostics".into(),
            serde_json::to_value(admission.diagnostics)?,
        );
    }
    Ok(())
}

pub(super) fn call_code_value(
    server: &Server,
    req: &CodeRequest,
    tool: &str,
) -> anyhow::Result<Value> {
    let (resp, admission) = server.call_code_with_refresh(req)?;
    let mut val = decode_code_value(resp, tool)?;
    attach_admission_meta(&mut val, admission)?;
    Ok(val)
}

pub(super) fn detail_as_str(detail: Detail) -> &'static str {
    match detail {
        Detail::Compact => "compact",
        Detail::Full => "full",
    }
}

pub(super) use crate::state_bridge::code_domain::read_surface::selector_failure_err;

fn unwrap_data_envelope(val: Value) -> Value {
    val.get("data").cloned().unwrap_or(val)
}

fn insert_if_some<T: serde::Serialize>(
    obj: &mut serde_json::Map<String, Value>,
    key: &str,
    val: Option<T>,
) {
    if let Some(v) = val {
        obj.insert(key.to_owned(), json!(v));
    }
}

fn insert_if_non_empty<T: serde::Serialize>(
    obj: &mut serde_json::Map<String, Value>,
    key: &str,
    vals: &[T],
) {
    if !vals.is_empty() {
        obj.insert(key.to_owned(), json!(vals));
    }
}

fn decode_lint_rules(
    rules_evaluated: usize,
    rules: Vec<acdd_core::ports::code_client::LintRuleView>,
    disabled_rules: Vec<acdd_core::ports::code_client::DisabledRuleView>,
    skipped_categories: Vec<acdd_core::ports::code_client::LintSkippedCategoryView>,
) -> Value {
    let (repository_count, embedded_count) =
        rules.iter().fold((0usize, 0usize), |(repo, emb), rule| {
            match rule.origin.as_str() {
                "repository" => (repo + 1, emb),
                "embedded" => (repo, emb + 1),
                _ => (repo, emb),
            }
        });
    let mut obj = serde_json::Map::new();
    obj.insert("mode".to_owned(), json!("rule_catalog"));
    obj.insert("total".to_owned(), json!(rules_evaluated));
    obj.insert("repository_count".to_owned(), json!(repository_count));
    obj.insert("embedded_count".to_owned(), json!(embedded_count));
    obj.insert("rules".to_owned(), json!(rules));
    insert_if_non_empty(&mut obj, "disabled_rules", &disabled_rules);
    insert_if_non_empty(&mut obj, "skipped_categories", &skipped_categories);
    Value::Object(obj)
}

fn build_lint_summary(summary: &acdd_core::ports::code_client::LintSummary) -> Value {
    let mut summary_obj = serde_json::Map::new();
    summary_obj.insert("rules_evaluated".to_owned(), json!(summary.rules_evaluated));
    summary_obj.insert("total".to_owned(), json!(summary.errors + summary.warnings));
    summary_obj.insert("errors".to_owned(), json!(summary.errors));
    summary_obj.insert("warnings".to_owned(), json!(summary.warnings));
    insert_if_some(&mut summary_obj, "suppressed", summary.suppressed);
    Value::Object(summary_obj)
}

fn decode_lint_detail(resp: CodeResponse) -> Value {
    let CodeResponse::LintDetail {
        lint_op,
        generation,
        summary,
        findings,
        rules,
        allow_entries,
        total,
        offset,
        limit,
        has_more,
        next_offset,
        categories,
        disabled_rules,
        skipped_categories,
        skipped_rules,
        partial_rules,
        diff_reuse_hints,
    } = resp
    else {
        unreachable!("decode_lint_detail called with non-LintDetail response");
    };
    if matches!(lint_op, CodeLintOp::Rules) {
        return decode_lint_rules(
            summary.rules_evaluated,
            rules,
            disabled_rules,
            skipped_categories,
        );
    }
    let mut obj = serde_json::Map::new();
    obj.insert("mode".to_owned(), json!("lint"));
    obj.insert("generation".to_owned(), json!(generation));
    obj.insert("summary".to_owned(), build_lint_summary(&summary));
    obj.insert("items".to_owned(), json!(findings));
    obj.insert("allow_entries".to_owned(), json!(allow_entries));
    insert_if_non_empty(&mut obj, "categories", &categories);
    insert_if_some(&mut obj, "total", total);
    insert_if_some(&mut obj, "offset", offset);
    insert_if_some(&mut obj, "limit", limit);
    insert_if_some(&mut obj, "has_more", has_more);
    insert_if_some(&mut obj, "next_offset", next_offset);
    insert_if_non_empty(&mut obj, "skipped_categories", &skipped_categories);
    insert_if_non_empty(&mut obj, "skipped_rules", &skipped_rules);
    insert_if_non_empty(&mut obj, "partial_rules", &partial_rules);
    insert_if_non_empty(&mut obj, "diff_reuse_hints", &diff_reuse_hints);
    Value::Object(obj)
}

pub(super) fn decode_code_value(resp: CodeResponse, tool: &str) -> anyhow::Result<Value> {
    match resp {
        CodeResponse::SelectorError(err) => Err(selector_failure_err(err)),
        CodeResponse::Error { code, message } => Err(anyhow::anyhow!("{code}: {message}")),
        CodeResponse::FullOverview(v) => Ok(unwrap_data_envelope(serde_json::to_value(v)?)),
        CodeResponse::Overview(v) => Ok(serde_json::to_value(v)?),
        CodeResponse::Inspect(v) => Ok(serde_json::to_value(v)?),
        CodeResponse::Explain(v) => Ok(serde_json::to_value(v)?),
        CodeResponse::Impact(v) => Ok(unwrap_data_envelope(serde_json::to_value(v)?)),
        CodeResponse::GraphQuery(v) => Ok(unwrap_data_envelope(serde_json::to_value(v)?)),
        CodeResponse::AnalyzeDetail(v) => {
            Ok(unwrap_data_envelope(serde_json::to_value(&v.payload)?))
        }
        CodeResponse::Analyze(v) => Ok(serde_json::to_value(v)?),
        CodeResponse::Search(v) => Ok(serde_json::to_value(v)?),
        lint @ CodeResponse::LintDetail { .. } => Ok(decode_lint_detail(lint)),
        CodeResponse::Lint(v) => Ok(serde_json::to_value(v)?),
        CodeResponse::AstGrep(v) => Ok(serde_json::to_value(v)?),
        CodeResponse::GetDoc(v) => Ok(serde_json::to_value(v)?),
        other => Err(anyhow::anyhow!(
            "unexpected code provider response for {tool}: {other:?}"
        )),
    }
}
