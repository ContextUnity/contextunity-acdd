use super::super::{
    response,
    server::{ReadKey, Server},
};
use super::inputs::{
    Analyze, Ast, Explain, GetDoc, Guide, Impact, Inspect, Lint, OverviewInput, PageUriOptions,
    Query, SearchSymbols, Snippet,
};
use crate::{
    engine::guide,
    format::{
        attach_document_presentation_uris, attach_lint_presentation_uris, attach_presentation_uris,
        attach_traversal_presentation_uris, DiscoveryKind, OperationKind, OutputFormat,
    },
    state_bridge,
};
use acdd_core::response::{CoverageOptions, Detail, ResponsePolicy};
use acdd_core::subsystems::SubsystemId;
use acdd_index::{
    db::{reader, symbols, traversal},
    scanner,
};
use rmcp::model::CallToolResult;
use serde_json::Value;

/// Strict read-only snapshot of the request worktree's code-map, resolved by the
/// `state_bridge` owner (worktree first, primary checkout fallback).
fn readonly_snapshot(server: &Server) -> Option<acdd_index::db::LockedCodeMapSession> {
    state_bridge::open_strict_readonly_code_snapshot(
        server.request_workspace_root().unwrap_or(&server.root),
        &server.root,
        Some(&server.db),
    )
}

fn resolve_symbol_view_options(
    page_input: &super::inputs::PageInput,
    source_input: &super::inputs::SourceInput,
    include_coverage: bool,
    policy: &ResponsePolicy,
) -> anyhow::Result<(
    acdd_core::response::QueryOptions,
    acdd_core::response::SourceOptions,
    CoverageOptions,
)> {
    let page = page_input.resolve(policy, None)?;
    let source =
        source_input.resolve_with(policy, page_input.generation.as_deref(), Some(false))?;
    let coverage = CoverageOptions { include_coverage };
    Ok((page, source, coverage))
}

/// Per-request presentation inputs shared by every MCP response.
struct Presentation {
    output_format: OutputFormat,
    uri_options: PageUriOptions,
    operation: OperationKind,
    title: &'static str,
    explain: Option<bool>,
    discovery: Option<DiscoveryKind>,
}

async fn responding_blocking(
    server: &Server,
    presentation: Presentation,
    run: impl FnOnce(&Server, &scanner::Adapter, &ResponsePolicy) -> anyhow::Result<Value>
        + Send
        + 'static,
) -> CallToolResult {
    let run = move |server: &Server, adapter: &_, policy: &_, _: &mut OperationKind| {
        run(server, adapter, policy)
    };
    responding_blocking_resolved(server, presentation, run).await
}

/// Like [`responding_blocking`], but `run` may replace `operation` once its mode is resolved.
async fn responding_blocking_resolved(
    server: &Server,
    presentation: Presentation,
    run: impl FnOnce(
            &Server,
            &scanner::Adapter,
            &ResponsePolicy,
            &mut OperationKind,
        ) -> anyhow::Result<Value>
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
    run: impl FnOnce(&scanner::Adapter, &ResponsePolicy, &mut OperationKind) -> anyhow::Result<Value>,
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
                if discovery == Some(DiscoveryKind::Overview) {
                    if let Ok(value) = &mut value {
                        if !value.get("workspace_root").is_some_and(Value::is_string) {
                            value["workspace_root"] =
                                serde_json::json!(server.root.display().to_string());
                        }
                    }
                }
                if include_uris {
                    if let (Some(kind), Ok(value)) = (discovery, &mut value) {
                        attach_presentation_uris(&server.root, &adapter, value, kind);
                    } else if matches!(title, "search_docs" | "get_doc") {
                        if let Ok(value) = &mut value {
                            attach_document_presentation_uris(&server.root, &adapter, value, title);
                        }
                    } else if title == "code_map_lint" {
                        if let Ok(value) = &mut value {
                            attach_lint_presentation_uris(&server.root, &adapter, value);
                        }
                    }
                    if operation == OperationKind::Navigation
                        && discovery.is_none()
                        && matches!(
                            title,
                            "code_map_impact"
                                | "code_map_explain"
                                | "code_map_analyze"
                                | "code_map_query"
                        )
                    {
                        if let Ok(value) = &mut value {
                            attach_traversal_presentation_uris(&server.root, &adapter, value);
                        }
                    }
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

pub(super) async fn code_map_overview(server: &Server, p: OverviewInput) -> CallToolResult {
    let format = p.page.output_format();
    responding_blocking(server, Presentation { output_format: format, uri_options: p.page.uri_options(None), operation: OperationKind::Navigation, title: "code_map_overview", explain: None, discovery: Some(DiscoveryKind::Overview) }, move |server, adapter, policy| {
        let path = p.path()?;
        let page = p.page.resolve(policy, None)?;
        let mut result = server.read_with_adapter(adapter, |c| {
            state_bridge::overview(c, &server.root, Some(adapter), p.aspects.as_deref(), path, &page)
        })?;
        if format == OutputFormat::Markdown {
            result["request_scope"] = serde_json::json!({"workspace_root": server.root.display().to_string(), "aspects": p.aspects, "path": path});
        }
        Ok(result)
    }).await
}

pub(super) async fn code_map_inspect(server: &Server, p: Inspect) -> CallToolResult {
    let format = p.page.output_format();
    responding_blocking(
        server,
        Presentation {
            output_format: format,
            uri_options: p.page.uri_options(None),
            operation: OperationKind::Navigation,
            title: "code_map_inspect",
            explain: Some(false),
            discovery: Some(DiscoveryKind::Inspect),
        },
        move |server, adapter, policy| {
            let selector = p.selector()?;
            let path = p.path()?;
            let (page, source, coverage) =
                resolve_symbol_view_options(&p.page, &p.source_input, p.include_coverage, policy)?;
            let mut result = server.read_with_adapter(adapter, |c| {
                let mut result = c.inspect_with_path_options(
                    &server.root,
                    selector,
                    path,
                    &symbols::InspectOptions {
                        show_doc: p.show_doc,
                        source: &source,
                        coverage,
                        page: &page,
                    },
                )?;
                if format == OutputFormat::Markdown && p.show_doc && page.detail == Detail::Full {
                    c.attach_inspect_document_contents(&mut result)?;
                }
                Ok(result)
            })?;
            if format == OutputFormat::Markdown {
                result["request_scope"] = serde_json::json!({
                    "workspace_root": server.root.display().to_string(),
                    "selector": selector,
                    "path": path,
                });
            }
            Ok(result)
        },
    )
    .await
}

pub(super) async fn acdd_read(server: &Server, mut p: Snippet) -> CallToolResult {
    let format = p.page.output_format();
    let uri_options = p.page.uri_options(None);
    responding_blocking(
        server,
        Presentation {
            output_format: format,
            uri_options,
            operation: OperationKind::Navigation,
            title: "acdd_read",
            explain: None,
            discovery: None,
        },
        move |server, adapter, policy| {
            p.normalize(&server.root)?;
            let page = p.page.resolve(policy, None)?;
            let source = p
                .source_input
                .resolve_with(policy, p.page.generation.as_deref(), None)?;
            let node_ctx = crate::state_bridge::active_node_context(
                &server.root,
                adapter,
                server.state_db(),
                Some(&server.db),
            )
            .ok()
            .flatten();
            let read = |reader: Option<&acdd_index::db::CodeMapReader>| {
                acdd_index::reader::acdd_read_tool_with_digest(
                    &server.root,
                    adapter,
                    &p.read,
                    &page,
                    &source,
                    reader,
                    node_ctx.as_ref(),
                )
            };
            let mode = p.read.resolved_mode();
            let mut result = if mode == acdd_core::contracts::model::ReadMode::Delta {
                let locked = readonly_snapshot(server);
                read(locked.as_ref().map(|s| s.reader()))?
            } else {
                let structural = p.read.requires_index(adapter)?;
                if structural {
                    server.read_with_adapter(adapter, |conn| read(Some(conn)))?
                } else if server.db.is_file()
                    && (adapter.modules.is_subsystem_enabled(SubsystemId::Code)
                        || adapter.modules.is_subsystem_enabled(SubsystemId::Docs))
                {
                    server
                        .read_with_adapter(adapter, |conn| read(Some(conn)))
                        .or_else(|_| read(None))?
                } else {
                    read(None)?
                }
            };
            if let Ok(mut dedup) = server.read_dedup.lock() {
                let req_key = format!(
                    "{:?}|{:?}|{:?}|{:?}|{:?}|{:?}|{:?}|{:?}|{:?}|{:?}|{:?}|{:?}|{:?}|{:?}|{:?}",
                    mode,
                    p.read.selector,
                    p.read.pattern,
                    p.read.regex,
                    p.read.start_line,
                    p.read.line_count,
                    p.read.context,
                    p.read.baseline,
                    p.page.generation,
                    source,
                    page.detail,
                    page.limit,
                    page.offset,
                    format,
                    p.read.include_hints,
                );
                dedup.apply(
                    ReadKey {
                        workspace_root: &server.root,
                        req_key: &req_key,
                        mode,
                        start_line: p.read.start_line,
                        line_count: p.read.line_count,
                    },
                    &mut result,
                );
            }
            Ok(result)
        },
    )
    .await
}

pub(super) async fn acdd_search(server: &Server, p: SearchSymbols) -> CallToolResult {
    let format = p.page.output_format();
    let uri_options = p.page.uri_options(None);
    responding_blocking(
        server,
        Presentation {
            output_format: format,
            uri_options,
            operation: OperationKind::Navigation,
            title: "acdd_search",
            explain: None,
            discovery: Some(DiscoveryKind::Search),
        },
        move |server, adapter, policy| {
            let pattern = p.pattern()?;
            let path = p.path()?;
            let scope = p.resolve_scope()?;
            let code_ok = adapter.modules.is_subsystem_enabled(SubsystemId::Code);
            let docs_ok = adapter.modules.is_subsystem_enabled(SubsystemId::Docs);
            match scope {
                symbols::SearchScope::Code
                | symbols::SearchScope::Rules
                | symbols::SearchScope::Config
                    if !code_ok =>
                {
                    anyhow::bail!(
                        "FEATURE_DISABLED: acdd_search scope '{}' requires enabled 'code' subsystem",
                        scope.as_str()
                    );
                }
                symbols::SearchScope::Docs if !docs_ok => {
                    anyhow::bail!(
                        "FEATURE_DISABLED: acdd_search scope 'docs' requires enabled 'docs' subsystem"
                    );
                }
                symbols::SearchScope::All if !code_ok && !docs_ok => {
                    anyhow::bail!(
                        "FEATURE_DISABLED: acdd_search requires enabled 'code' or 'docs' subsystem"
                    );
                }
                _ => {}
            }
            server.read_with_adapter(adapter, |c| {
                let default_detail =
                    (p.page.limit.unwrap_or(policy.page_size) > 10).then_some(Detail::Compact);
                let page = p.page.resolve(policy, default_detail)?;
                let run_docs = |c: &acdd_index::db::CodeMapReader| -> anyhow::Result<Value> {
                    c.search_docs_with_options(
                        pattern,
                        &reader::DocSearchOptions {
                            doc_type: p.doc_type.as_deref(),
                            component: path.filter(|s| !s.is_empty()),
                            include_excerpt: p.include_excerpt,
                            page: &page,
                        },
                    )
                    .map_err(anyhow::Error::from)
                };
                let search_opts = symbols::SearchOptions {
                    kind: p.kind.as_deref(),
                    classification: p.classification,
                    path: path.filter(|path| !path.is_empty()),
                    include_docs: p.include_docs,
                    exact: p.exact,
                    page: &page,
                };
                let mut res = if scope == symbols::SearchScope::Docs
                    || (scope == symbols::SearchScope::All && !code_ok && docs_ok)
                {
                    let docs = run_docs(c)?;
                    let sections = docs.get("sections").cloned().unwrap_or_default();
                    serde_json::json!({
                        "pattern": pattern,
                        "scope": scope.as_str(),
                        "docs": sections,
                        "sections": sections,
                    })
                } else if scope == symbols::SearchScope::All
                    && code_ok
                    && (!docs_ok || p.doc_type.is_some() || p.include_excerpt)
                {
                    let mut combined = c.search_federated(
                        &server.root,
                        pattern,
                        symbols::SearchScope::Code,
                        &search_opts,
                        p.include_preview,
                        p.include_pulse.unwrap_or(true),
                    )?;
                    for extra in [symbols::SearchScope::Rules, symbols::SearchScope::Config] {
                        let sub = c.search_federated(
                            &server.root,
                            pattern,
                            extra,
                            &search_opts,
                            p.include_preview,
                            p.include_pulse.unwrap_or(true),
                        )?;
                        let key = extra.as_str();
                        if let Some(bucket) = sub.get(key).cloned() {
                            combined[key] = bucket;
                        }
                    }
                    if docs_ok {
                        let docs = run_docs(c)?;
                        let sections = docs.get("sections").cloned().unwrap_or_default();
                        combined["docs"] = sections.clone();
                        combined["sections"] = sections;
                    }
                    combined["scope"] = serde_json::json!("all");
                    combined
                } else {
                    c.search_federated(
                        &server.root,
                        pattern,
                        scope,
                        &search_opts,
                        p.include_preview,
                        p.include_pulse.unwrap_or(true),
                    )?
                };
                if p.group_by_file {
                    if let Some(items) = res
                        .get_mut("nodes")
                        .and_then(|nodes| nodes.get_mut("items"))
                        .and_then(Value::as_array_mut)
                    {
                        let mut grouped: std::collections::BTreeMap<String, Vec<Value>> =
                            std::collections::BTreeMap::new();
                        for mut item in items.drain(..) {
                            let path = item["path"].as_str().unwrap_or("").to_string();
                            if let Some(object) = item.as_object_mut() {
                                object.remove("path");
                            }
                            grouped.entry(path).or_default().push(item);
                        }
                        res["nodes"]["grouped_by_file"] =
                            serde_json::to_value(grouped).unwrap_or_default();
                    }
                }
                if format == OutputFormat::Markdown {
                    res["request_scope"] = serde_json::json!({
                        "workspace_root": server.root.display().to_string(),
                        "pattern": pattern,
                        "scope": scope.as_str(),
                        "kind": p.kind,
                        "classification": p.classification.map(acdd_core::response::SymbolClassification::as_str),
                        "path": path,
                        "exact": p.exact,
                        "include_docs": p.include_docs,
                    });
                }
                Ok(res)
            })
        },
    )
    .await
}

pub(super) async fn code_map_impact(server: &Server, p: Impact) -> CallToolResult {
    let format = p.page.output_format();
    let uri_options = p.page.uri_options(None);
    responding_blocking(
        server,
        Presentation {
            output_format: format,
            uri_options,
            operation: OperationKind::Navigation,
            title: "code_map_impact",
            explain: None,
            discovery: None,
        },
        move |server, adapter, policy| {
            let selector = p.selector()?;
            let path = p.path()?;
            let page = p.page.resolve(policy, None)?;
            server.read_with_adapter(adapter, |c| {
                let direction = p.direction.parse::<traversal::ImpactDirection>()?;
                let mode = traversal::TraversalMode::parse_optional(p.mode.as_deref());
                Ok(c.impact_with_path_options(
                    &server.root,
                    selector,
                    p.changes.as_deref(),
                    path,
                    &traversal::TraversalOptions {
                        depth: p.depth,
                        direction,
                        mode,
                        edge_types: p.edge_types.as_deref(),
                        page: &page,
                    },
                )?)
            })
        },
    )
    .await
}

pub(super) async fn code_map_explain(server: &Server, p: Explain) -> CallToolResult {
    let format = p.page.output_format();
    let uri_options = p.page.uri_options(None);
    responding_blocking(
        server,
        Presentation {
            output_format: format,
            uri_options,
            operation: OperationKind::Navigation,
            title: "code_map_explain",
            explain: Some(true),
            discovery: None,
        },
        move |server, adapter, policy| {
            let selector = p.selector()?;
            let path = p.path()?;
            let (page, source, coverage) =
                resolve_symbol_view_options(&p.page, &p.source_input, p.include_coverage, policy)?;
            server.read_with_adapter(adapter, |c| {
                let direction = reader::ExplainDirection::parse_optional(p.direction.as_deref())?;
                Ok(c.explain_with_path_options(
                    &server.root,
                    selector,
                    path,
                    &symbols::SymbolExplainOptions {
                        explain: reader::ExplainOptions {
                            direction,
                            show_doc: p.show_doc,
                            page: &page,
                        },
                        source: &source,
                        coverage,
                    },
                )?)
            })
        },
    )
    .await
}

pub(super) async fn code_map_query(server: &Server, p: Query) -> CallToolResult {
    let format = p.page.output_format();
    let is_inspect = p.sql.is_none() && p.operation.trim() == "inspect";
    let discovery = is_inspect.then_some(DiscoveryKind::Inspect);
    let uri_options = p.page.uri_options(None);
    responding_blocking_resolved(
        server,
        Presentation {
            output_format: format,
            uri_options,
            operation: OperationKind::Navigation,
            title: "code_map_query",
            explain: None,
            discovery,
        },
        move |server, adapter, policy, operation| {
            let selector = p.selector()?;
            let path = p.path()?;
            server.read_with_adapter(adapter, |c| {
                let request = state_bridge::resolve_query_request(
                    c,
                    &p.operation,
                    p.sql.as_deref(),
                    selector,
                )?;
                let (effective_op, effective_selector) = match request.mode {
                    state_bridge::QueryMode::Sql => {
                        *operation = OperationKind::Sql;
                        (request.operation, request.selector)
                    }
                    state_bridge::QueryMode::Named => {
                        (request.operation, p.target.as_deref().or(selector))
                    }
                };
                let page = p.page.resolve(policy, None)?;
                if p.target.is_some()
                    && effective_op.trim() != "untested"
                    && effective_op.trim() != "duplicates"
                    && effective_op.trim() != "dead_tails"
                {
                    anyhow::bail!(
                        "target is supported only for untested, duplicates, and dead_tails"
                    );
                }
                if let Some(target) = p.target.as_deref() {
                    anyhow::ensure!(
                        selector.is_none_or(|s| s == target)
                            && p.query.as_deref().is_none_or(|s| s == target)
                            && path.is_none_or(|s| s == target),
                        "target conflicts with selector, query, or path"
                    );
                }
                let mut result = if effective_op.trim() == "duplicates" {
                    c.duplicates_paged(
                        effective_selector,
                        path,
                        p.level.as_deref(),
                        p.min_lines,
                        &page,
                    )?
                } else {
                    c.query_with_path_options(
                        effective_op,
                        effective_selector,
                        path,
                        &traversal::GraphQueryOptions {
                            depth: p.depth,
                            direction: traversal::ImpactDirection::parse_optional(
                                p.direction.as_deref(),
                            )?,
                            coverage: CoverageOptions {
                                include_coverage: p.include_coverage,
                            },
                            page: &page,
                        },
                    )?
                };
                if is_inspect && format == OutputFormat::Markdown && page.detail == Detail::Full {
                    c.attach_inspect_document_contents(&mut result)?;
                }
                Ok(result)
            })
        },
    )
    .await
}

pub(super) async fn code_map_analyze(server: &Server, p: Analyze) -> CallToolResult {
    let format = p.page.output_format();
    let uri_options = p.page.uri_options(None);
    responding_blocking_resolved(
        server,
        Presentation {
            output_format: format,
            uri_options,
            operation: OperationKind::Navigation,
            title: "code_map_analyze",
            explain: None,
            discovery: None,
        },
        move |server, adapter, policy, operation| {
            let target = p.target()?;
            server.read_with_adapter(adapter, |c| {
                let options = p.page.resolve(policy, None)?;
                let (mode, result) = state_bridge::dispatch_analyze(
                    c,
                    &server.root,
                    adapter,
                    server.state_db(),
                    Some(&server.db),
                    &state_bridge::AnalyzeDispatchInput {
                        target,
                        mode: p.mode.as_deref(),
                        to: p.to.as_deref(),
                        base: p.base.as_deref(),
                        include_cycles: p.include_cycles,
                        lint: p.lint,
                        page: &options,
                    },
                )?;
                if mode == state_bridge::QueryMode::Sql {
                    *operation = OperationKind::Sql;
                }
                Ok(result)
            })
        },
    )
    .await
}

pub(super) async fn code_map_lint(server: &Server, p: Lint) -> CallToolResult {
    let format = p.page.output_format();
    let uri_options = p.page.uri_options(None);
    responding_blocking(
        server,
        Presentation {
            output_format: format,
            uri_options,
            operation: OperationKind::Navigation,
            title: "code_map_lint",
            explain: None,
            discovery: None,
        },
        move |server, adapter, policy| {
            let target = p.target()?.map(str::trim).filter(|s| !s.is_empty());
            let page = p.page.resolve(policy, None)?;
            server.read_with_adapter(adapter, |c| {
                let rule_ids: Option<Vec<String>> = p.rules.as_ref().map(|list| {
                    list.iter()
                        .map(|r| r.trim().to_owned())
                        .filter(|r| !r.is_empty())
                        .collect()
                });
                anyhow::ensure!(
                    !(p.list_rules && p.no_baseline),
                    "no_baseline cannot be combined with list_rules"
                );
                if p.list_rules {
                    let catalog = acdd_index::db::lint::rule_catalog(
                        Some(c),
                        Some(&adapter.architecture),
                        p.categories.as_deref(),
                        rule_ids.as_deref().filter(|r| !r.is_empty()),
                        p.severity,
                    )?;
                    return Ok(serde_json::to_value(&catalog)?);
                }
                let req = acdd_index::db::lint::LintRequest {
                    target,
                    paths: None,
                    categories: p.categories.as_deref(),
                    rule_ids: rule_ids.as_deref().filter(|r| !r.is_empty()),
                    minimum_severity: p.severity,
                    architecture: Some(&adapter.architecture),
                    workspace_root: Some(&server.root),
                    page: &page,
                };
                let diff = acdd_index::db::lint::LintDiffContext {
                    no_baseline: p.no_baseline,
                    ..Default::default()
                };
                Ok(c.run_lint_with_diff(&req, Some(&diff))?)
            })
        },
    )
    .await
}

const DEFAULT_AST_SEARCH_LIMIT: usize = 15;

pub(super) async fn ast_grep_search(server: &Server, p: Ast) -> CallToolResult {
    let format = p.page.output_format();
    let uri_options = p.page.uri_options(None);
    responding_blocking(
        server,
        Presentation {
            output_format: format,
            uri_options,
            operation: OperationKind::Navigation,
            title: "ast_grep_search",
            explain: None,
            discovery: Some(DiscoveryKind::Ast),
        },
        move |server, adapter, policy| {
            let pattern = p.pattern()?;
            let path = p.path()?;
            server.read_with_adapter(adapter, |conn| {
                let languages = conn.resolve_ast_languages(
                    &server.root,
                    adapter,
                    pattern,
                    p.language.as_deref(),
                    path,
                )?;
                let lang_refs: Vec<&str> = languages.iter().map(String::as_str).collect();
                let mut options = p.page.resolve(policy, None)?;
                if p.page.limit.is_none() {
                    options.limit = DEFAULT_AST_SEARCH_LIMIT.min(policy.page_size).max(1);
                }
                let mut result = conn.search_paged_languages_with_adapter(
                    &server.root,
                    adapter,
                    pattern,
                    &lang_refs,
                    path,
                    &options,
                )?;
                let language_label = languages.join(", ");
                result["pattern"] = serde_json::json!(pattern);
                result["language"] = serde_json::json!(language_label);
                if format == OutputFormat::Markdown {
                    result["request_scope"] = serde_json::json!({
                        "workspace_root": server.root.display().to_string(),
                        "pattern": pattern,
                        "language": language_label,
                        "path": path,
                    });
                }
                Ok(result)
            })
        },
    )
    .await
}

pub(super) async fn get_doc(server: &Server, p: GetDoc) -> CallToolResult {
    let format = p.page.output_format();
    let uri_options = p.page.uri_options(Some(Detail::Full));
    responding_blocking(
        server,
        Presentation {
            output_format: format,
            uri_options,
            operation: OperationKind::Navigation,
            title: "get_doc",
            explain: None,
            discovery: None,
        },
        move |server, adapter, policy| {
            let mut page = p.page.resolve(policy, None)?;
            if p.page.detail.is_none() {
                page.detail = Detail::Full;
            }
            server.read_with_adapter(adapter, |c| {
                Ok(c.get_doc_paged(
                    p.path_or_id()?,
                    p.section.as_deref(),
                    p.include_candidates,
                    &page,
                )?)
            })
        },
    )
    .await
}

pub(super) async fn acdd_guide(server: &Server, p: Guide) -> CallToolResult {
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
                "acdd_guide",
                None,
            ),
            Err(err) => response::result_for(
                Err(anyhow::anyhow!("MCP guide blocking task failed: {err}")),
                &ResponsePolicy::default(),
                format,
                OperationKind::Guide,
                "acdd_guide",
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
            title: "acdd_guide",
            explain: None,
            discovery: None,
        },
        move |server, adapter, _| {
            let snapshot = (topic == "lint")
                .then(|| readonly_snapshot(server))
                .flatten();
            guide::run_with_adapter(
                &server.root,
                &topic,
                p.force,
                adapter,
                snapshot.as_ref().map(|session| session.reader()),
            )
        },
    )
    .await
}
