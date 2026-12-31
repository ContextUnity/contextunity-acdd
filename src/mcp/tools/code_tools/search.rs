//! `acdd_search` execution: scope gating, `CodeRequest::Search` delegation, and file grouping.

use super::super::inputs::SearchSymbols;
use crate::{format::OutputFormat, mcp::server::Server};
use acdd_core::config::Adapter;
use acdd_core::ports::code_client::{CodeRequest, CodeResponse, CodeSearchScope};
use acdd_core::response::QueryOptions;
use acdd_core::subsystems::SubsystemId;
use serde_json::{json, Value};

fn scope_as_str(scope: CodeSearchScope) -> &'static str {
    match scope {
        CodeSearchScope::All => "all",
        CodeSearchScope::Code => "code",
        CodeSearchScope::Docs => "docs",
    }
}

#[expect(
    clippy::too_many_arguments,
    clippy::fn_params_excessive_bools,
    reason = "maps directly onto CodeRequest::Search wire fields"
)]
pub(super) fn build_search_request(
    query: String,
    scope: CodeSearchScope,
    path: Option<String>,
    kind: Option<String>,
    limit: Option<usize>,
    exact: bool,
    offset: Option<usize>,
    generation: Option<String>,
    detail: Option<String>,
    scope_name: Option<String>,
    include_preview: bool,
    classification: Option<String>,
    include_pulse: bool,
    include_excerpt: bool,
    doc_type: Option<String>,
) -> CodeRequest {
    CodeRequest::Search {
        query,
        scope,
        path,
        kind,
        limit,
        exact,
        offset,
        generation,
        detail,
        scope_name,
        include_preview,
        classification,
        include_pulse,
        include_excerpt,
        doc_type,
    }
}

fn decode_search_response(
    resp: CodeResponse,
) -> anyhow::Result<acdd_core::ports::code_client::SearchResultView> {
    match resp {
        CodeResponse::Search(view) => Ok(view),
        CodeResponse::SelectorError(err) => Err(super::shared::selector_failure_err(err)),
        CodeResponse::Error { code, message } => Err(anyhow::anyhow!("{code}: {message}")),
        other => Err(anyhow::anyhow!(
            "unexpected code provider response for search: {other:?}"
        )),
    }
}

fn enrich_search_payload(
    res: &mut Value,
    view: &acdd_core::ports::code_client::SearchResultView,
    p: &SearchSymbols,
    page: &QueryOptions,
    effective_scope: CodeSearchScope,
    scope_label: &str,
    pattern: &str,
) {
    let Some(obj) = res.as_object_mut() else {
        return;
    };
    obj.insert("pattern".into(), json!(pattern));
    if let Some(c) = p.classification {
        obj.insert("classification".into(), json!(c.as_str()));
    }
    if p.scope.is_some() {
        obj.insert("scope".into(), json!(scope_label));
    }
    if !obj.contains_key("nodes")
        && matches!(
            effective_scope,
            CodeSearchScope::Code | CodeSearchScope::All
        )
    {
        let items: Vec<Value> = view
            .matches
            .iter()
            .map(|m| serde_json::to_value(m).unwrap_or(Value::Null))
            .collect();
        obj.insert(
            "nodes".into(),
            json!({
                "total": view.total,
                "offset": page.offset,
                "limit": page.limit,
                "has_more": view.total > (page.offset.saturating_add(items.len()) as u64),
                "items": items,
                "generation": view.generation,
            }),
        );
    }
    if obj.contains_key("nodes")
        || obj.contains_key("docs")
        || obj.contains_key("rules")
        || obj.contains_key("config")
    {
        obj.remove("matches");
        obj.remove("total");
    }
}

pub(super) fn execute_acdd_search_read(
    server: &Server,
    p: &SearchSymbols,
    page: &QueryOptions,
    adapter: &Adapter,
    format: OutputFormat,
) -> anyhow::Result<Value> {
    let pattern = p.pattern()?;
    let code_ok = adapter.modules.is_subsystem_enabled(SubsystemId::Code);
    let docs_ok = adapter.modules.is_subsystem_enabled(SubsystemId::Docs);
    let path = p.path()?;
    let scope = p.resolve_scope()?;
    ensure_search_scope_enabled(scope, code_ok, docs_ok)?;

    let effective_scope = match scope {
        CodeSearchScope::All if !code_ok && docs_ok => CodeSearchScope::Docs,
        CodeSearchScope::All if code_ok && !docs_ok => CodeSearchScope::Code,
        other => other,
    };
    let explicit_scope = p
        .scope
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_ascii_lowercase);
    let scope_label = match explicit_scope.as_deref() {
        Some("rules") => "rules",
        Some("config") => "config",
        _ => scope_as_str(effective_scope),
    };

    let req = build_search_request(
        pattern.to_owned(),
        effective_scope,
        path.filter(|s| !s.is_empty()).map(str::to_owned),
        p.kind.clone(),
        Some(page.limit),
        p.exact,
        Some(page.offset),
        page.generation.clone(),
        Some(super::shared::detail_as_str(page.detail).to_owned()),
        Some(scope_label.to_owned()),
        p.include_preview,
        p.classification.map(|c| c.as_str().to_owned()),
        p.include_pulse.unwrap_or(page.offset == 0),
        p.include_excerpt,
        p.doc_type.clone(),
    );
    let (resp, admission) = server.call_code_with_refresh(&req)?;
    let view = decode_search_response(resp)?;

    let mut res = serde_json::to_value(&view)?;
    enrich_search_payload(
        &mut res,
        &view,
        p,
        page,
        effective_scope,
        scope_label,
        pattern,
    );
    super::shared::attach_admission_meta(&mut res, admission)?;
    if p.group_by_file {
        group_search_nodes_by_file(&mut res);
    }
    if format == OutputFormat::Markdown {
        res["request_scope"] = json!({
            "workspace_root": server.root.display().to_string(),
            "pattern": pattern,
            "scope": scope_label,
            "kind": p.kind,
            "classification": p.classification.map(acdd_core::response::SymbolClassification::as_str),
            "path": path,
            "exact": p.exact,
            "include_docs": p.include_docs,
        });
    }
    Ok(res)
}

pub(super) fn ensure_search_scope_enabled(
    scope: CodeSearchScope,
    code_ok: bool,
    docs_ok: bool,
) -> anyhow::Result<()> {
    match scope {
        CodeSearchScope::Code if !code_ok => {
            anyhow::bail!(
                "FEATURE_DISABLED: acdd_search scope '{}' requires enabled 'code' subsystem",
                scope_as_str(scope)
            );
        }
        CodeSearchScope::Docs if !docs_ok => {
            anyhow::bail!(
                "FEATURE_DISABLED: acdd_search scope 'docs' requires enabled 'docs' subsystem"
            );
        }
        CodeSearchScope::All if !code_ok && !docs_ok => {
            anyhow::bail!(
                "FEATURE_DISABLED: acdd_search requires enabled 'code' or 'docs' subsystem"
            );
        }
        _ => Ok(()),
    }
}

fn group_search_nodes_by_file(res: &mut Value) {
    let Some(items) = res
        .get_mut("nodes")
        .and_then(|nodes| nodes.get_mut("items"))
        .and_then(Value::as_array_mut)
    else {
        return;
    };
    let mut grouped: std::collections::BTreeMap<String, Vec<Value>> =
        std::collections::BTreeMap::new();
    for mut item in items.drain(..) {
        let path = item["path"].as_str().unwrap_or("").to_string();
        if let Some(object) = item.as_object_mut() {
            object.remove("path");
        }
        grouped.entry(path).or_default().push(item);
    }
    res["nodes"]["grouped_by_file"] = serde_json::to_value(grouped).unwrap_or_default();
}
