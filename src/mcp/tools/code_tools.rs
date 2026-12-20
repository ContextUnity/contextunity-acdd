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
    format::{attach_response_presentation_uris, DiscoveryKind, OperationKind, OutputFormat},
    state_bridge::{self, CodeCommand, CodeQuery},
};
use acdd_core::response::{CoverageOptions, Detail, ResponsePolicy};
use acdd_core::subsystems::{SubsystemId, ToolId};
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
                if let (Some(DiscoveryKind::Overview), Ok(value)) = (discovery, &mut value) {
                    if !value.get("workspace_root").is_some_and(Value::is_string) {
                        value["workspace_root"] =
                            serde_json::json!(server.root.display().to_string());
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

pub(super) async fn code_map_overview(server: &Server, p: OverviewInput) -> CallToolResult {
    let format = p.page.output_format();
    responding_blocking(server, Presentation { output_format: format, uri_options: p.page.uri_options(None), operation: OperationKind::Navigation, title: ToolId::CodeMapOverview.as_str(), explain: None, discovery: Some(DiscoveryKind::Overview) }, move |server, adapter, policy| {
        let path = p.path()?;
        let page = p.page.resolve(policy, None)?;
        let lint = server.lint(adapter)?;
        let mut result = server.read_with_adapter(adapter, |c| {
            state_bridge::overview(c, &server.root, Some(adapter), state_bridge::lint_if_enabled(adapter, &lint), p.aspects.as_deref(), path, &page)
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
            title: ToolId::CodeMapInspect.as_str(),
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
            title: ToolId::AcddRead.as_str(),
            explain: None,
            discovery: None,
        },
        move |server, adapter, policy| {
            p.normalize(&server.root)?;
            let page = p.page.resolve(policy, None)?;
            let source = p
                .source_input
                .resolve_with(policy, p.page.generation.as_deref(), None)?;
            // allow-discard: read works without active node context
            let node_ctx = crate::state_bridge::active_node_context(
                &server.root,
                adapter,
                server.state_db(),
                Some(&server.db),
            )
            .ok()
            .flatten();
            let lint = server.lint(adapter)?;
            let read = |reader: Option<&acdd_index::db::CodeMapReader>| {
                acdd_index::reader::acdd_read_tool_with_digest(
                    &server.root,
                    acdd_index::reader::ReadConfig {
                        adapter,
                        lint: &lint,
                    },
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
            title: ToolId::AcddSearch.as_str(),
            explain: None,
            discovery: Some(DiscoveryKind::Search),
        },
        move |server, adapter, policy| {
            let _ = p.pattern()?;
            let _ = p.path()?;
            let scope = p.resolve_scope()?;
            let code_ok = adapter.modules.is_subsystem_enabled(SubsystemId::Code);
            let docs_ok = adapter.modules.is_subsystem_enabled(SubsystemId::Docs);
            ensure_search_scope_enabled(scope, code_ok, docs_ok)?;
            let lint = server.lint(adapter)?;
            server.read_with_adapter(adapter, |c| {
                let default_detail =
                    (p.page.limit.unwrap_or(policy.page_size) > 10).then_some(Detail::Compact);
                let page = p.page.resolve(policy, default_detail)?;
                execute_acdd_search_read(&server.root, c, &p, &page, adapter, &lint, format)
            })
        },
    )
    .await
}

fn execute_acdd_search_read(
    root: &std::path::Path,
    c: &acdd_index::db::CodeMapReader,
    p: &SearchSymbols,
    page: &acdd_core::response::QueryOptions,
    adapter: &acdd_index::scanner::Adapter,
    lint: &acdd_index::lint_config::LintConfig,
    format: OutputFormat,
) -> anyhow::Result<Value> {
    let pattern = p.pattern()?;
    let code_ok = adapter.modules.is_subsystem_enabled(SubsystemId::Code);
    let docs_ok = adapter.modules.is_subsystem_enabled(SubsystemId::Docs);

    let path = p.path()?;
    let scope = p.resolve_scope()?;
    let doc_sections = || -> anyhow::Result<Value> {
        let docs = c.search_docs_with_options(
            pattern,
            &reader::DocSearchOptions {
                doc_type: p.doc_type.as_deref(),
                component: path.filter(|s| !s.is_empty()),
                include_excerpt: p.include_excerpt,
                page,
            },
        )?;
        Ok(docs.get("sections").cloned().unwrap_or_default())
    };
    let search_opts = symbols::SearchOptions {
        kind: p.kind.as_deref(),
        classification: p.classification,
        path: path.filter(|path| !path.is_empty()),
        include_docs: p.include_docs,
        exact: p.exact,
        page,
    };
    let federated = |scope| {
        c.search_federated(
            root,
            pattern,
            &search_opts,
            &symbols::FederatedSearch {
                scope,
                include_preview: p.include_preview,
                include_pulse: p.include_pulse.unwrap_or(true),
                lint: state_bridge::lint_if_enabled(adapter, lint),
            },
        )
    };
    let mut res = if scope == symbols::SearchScope::Docs
        || (scope == symbols::SearchScope::All && !code_ok && docs_ok)
    {
        let sections = doc_sections()?;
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
        let mut combined = federated(symbols::SearchScope::Code)?;
        for extra in [symbols::SearchScope::Rules, symbols::SearchScope::Config] {
            let key = extra.as_str();
            if let Some(bucket) = federated(extra)?.get(key).cloned() {
                combined[key] = bucket;
            }
        }
        if docs_ok {
            let sections = doc_sections()?;
            combined["docs"] = sections.clone();
            combined["sections"] = sections;
        }
        combined["scope"] = serde_json::json!("all");
        combined
    } else {
        federated(scope)?
    };
    if p.group_by_file {
        group_search_nodes_by_file(&mut res);
    }
    if format == OutputFormat::Markdown {
        res["request_scope"] = serde_json::json!({
            "workspace_root": root.display().to_string(),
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
}

fn ensure_search_scope_enabled(
    scope: symbols::SearchScope,
    code_ok: bool,
    docs_ok: bool,
) -> anyhow::Result<()> {
    match scope {
        symbols::SearchScope::Code | symbols::SearchScope::Rules | symbols::SearchScope::Config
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

pub(super) async fn code_map_impact(server: &Server, p: Impact) -> CallToolResult {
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
        move |server, adapter, policy| {
            let selector = p.selector()?;
            let path = p.path()?;
            let page = p.page.resolve(policy, None)?;
            let lint = server.lint(adapter)?;
            let command = CodeCommand::Impact(state_bridge::CodeImpact {
                selector,
                changes: p.changes.as_deref(),
                path,
                traversal: traversal::TraversalOptions {
                    depth: p.depth,
                    direction: p.direction.parse::<traversal::ImpactDirection>()?,
                    mode: traversal::TraversalMode::parse_optional(p.mode.as_deref()),
                    edge_types: p.edge_types.as_deref(),
                    page: &page,
                },
            });
            let env = code_env(server, adapter, &lint);
            server.read_with_adapter(adapter, |c| Ok(command.execute(&env, c)?.1))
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
            title: ToolId::CodeMapExplain.as_str(),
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
            title: ToolId::CodeMapQuery.as_str(),
            explain: None,
            discovery,
        },
        move |server, adapter, policy, operation| {
            let selector = p.selector()?;
            let path = p.path()?;
            let lint = server.lint(adapter)?;
            if let Some(target) = p.target.as_deref() {
                anyhow::ensure!(
                    matches!(p.operation.trim(), "untested" | "duplicates" | "dead_tails"),
                    "target is supported only for untested, duplicates, and dead_tails"
                );
                anyhow::ensure!(
                    selector.is_none_or(|s| s == target)
                        && p.query.as_deref().is_none_or(|s| s == target)
                        && path.is_none_or(|s| s == target),
                    "target conflicts with selector, query, or path"
                );
            }
            let page = p.page.resolve(policy, None)?;
            let command = CodeCommand::Query(CodeQuery {
                operation: &p.operation,
                sql: p.sql.as_deref(),
                selector: p.target.as_deref().or(selector),
                path,
                level: p.level.as_deref(),
                min_lines: p.min_lines,
                depth: p.depth,
                direction: traversal::ImpactDirection::parse_optional(p.direction.as_deref())?,
                coverage: CoverageOptions {
                    include_coverage: p.include_coverage,
                },
                page: &page,
            });
            let env = code_env(server, adapter, &lint);
            server.read_with_adapter(adapter, |c| {
                let (mode, mut result) = command.execute(&env, c)?;
                if mode == state_bridge::QueryMode::Sql {
                    *operation = OperationKind::Sql;
                }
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
            title: ToolId::CodeMapAnalyze.as_str(),
            explain: None,
            discovery: None,
        },
        move |server, adapter, policy, operation| {
            let target = p.target()?;
            let lint = server.lint(adapter)?;
            server.read_with_adapter(adapter, |c| {
                let options = p.page.resolve(policy, None)?;
                let command = CodeCommand::Analyze(state_bridge::AnalyzeDispatchInput {
                    target,
                    mode: p.mode.as_deref(),
                    to: p.to.as_deref(),
                    base: p.base.as_deref(),
                    include_cycles: p.include_cycles,
                    lint: p.lint,
                    page: &options,
                });
                let (mode, result) = command.execute(&code_env(server, adapter, &lint), c)?;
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
            title: ToolId::CodeMapLint.as_str(),
            explain: None,
            discovery: None,
        },
        move |server, adapter, policy| run_lint_tool(server, adapter, policy, &p),
    )
    .await
}

/// `code_map_lint` body; a binary built without the `lint` feature answers `FEATURE_NOT_COMPILED`.
#[cfg(feature = "lint")]
fn run_lint_tool(
    server: &Server,
    adapter: &scanner::Adapter,
    policy: &ResponsePolicy,
    p: &Lint,
) -> anyhow::Result<Value> {
    let page = p.page.resolve(policy, None)?;
    let lint = server.lint(adapter)?;
    let command = CodeCommand::Lint(state_bridge::CodeLint {
        target: p.target()?.map(str::trim).filter(|s| !s.is_empty()),
        categories: p.categories.as_deref(),
        rule_ids: p.rules.as_deref().unwrap_or_default(),
        severity: p.severity,
        action: if p.list_rules {
            state_bridge::LintAction::ListRules
        } else {
            state_bridge::LintAction::Run
        },
        no_baseline: p.no_baseline,
        diff: state_bridge::LintDiffSelector {
            staged: p.staged,
            changed: p.changed,
            base: p.base.as_deref(),
        },
        allow_file: None,
        reuse: acdd_index::db::lint::ReportReuse::Persisted,
        page: &page,
    });
    server.read_with_adapter(adapter, |c| {
        Ok(command.execute(&code_env(server, adapter, &lint), c)?.1)
    })
}

#[cfg(not(feature = "lint"))]
fn run_lint_tool(
    _: &Server,
    _: &scanner::Adapter,
    _: &ResponsePolicy,
    _: &Lint,
) -> anyhow::Result<Value> {
    Err(state_bridge::lint_not_compiled().into())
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
            title: ToolId::AstGrepSearch.as_str(),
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
            title: ToolId::GetDoc.as_str(),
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
            let snapshot = (topic == "lint")
                .then(|| readonly_snapshot(server))
                .flatten();
            guide::run_with_adapter(
                &server.root,
                &topic,
                p.force,
                adapter,
                &server.lint(adapter)?,
                snapshot.as_ref().map(|session| session.reader()),
            )
        },
    )
    .await
}

fn code_env<'a>(
    server: &'a Server,
    adapter: &'a scanner::Adapter,
    lint: &'a acdd_index::lint_config::LintConfig,
) -> state_bridge::CodeEnv<'a> {
    state_bridge::CodeEnv {
        root: &server.root,
        adapter,
        lint,
        state_db: server.state_db(),
        code_db: Some(&server.db),
    }
}
