mod read;
mod search;

use super::super::{response, server::Server};
use super::inputs::{
    Analyze, Ast, Explain, GetDoc, Guide, Impact, Inspect, Lint, OverviewInput, PageUriOptions,
    Query, SearchSymbols, Snippet,
};
use crate::{
    engine::guide,
    format::{attach_response_presentation_uris, DiscoveryKind, OperationKind, OutputFormat},
    state_bridge::{self, CodeCommand, CodeQuery},
};
use acdd_code::{
    scanner,
    spectrum::traversal,
    store::{reader, symbols},
};
use acdd_core::response::{CoverageOptions, Detail, ResponsePolicy};
use acdd_core::subsystems::{SubsystemId, ToolId};
use read::{execute_acdd_read, readonly_snapshot};
use rmcp::model::CallToolResult;
use search::{ensure_search_scope_enabled, execute_acdd_search_read};
use serde_json::Value;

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

pub(super) async fn acdd_read(server: &Server, p: Snippet) -> CallToolResult {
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
        move |server, adapter, policy| execute_acdd_read(server, adapter, policy, format, p),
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
    let rule_ids = p.rules.as_deref().unwrap_or_default();
    let categories =
        acdd_code::lint_contract::LintCategory::with_rule_owners(p.categories.as_deref(), rule_ids);
    let command = CodeCommand::Lint(state_bridge::CodeLint {
        target: p.target()?.map(str::trim).filter(|s| !s.is_empty()),
        categories: categories.as_deref(),
        rule_ids,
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
        reuse: acdd_code::spectrum::lint::ReportReuse::Persisted,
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
    lint: &'a acdd_code::lint_contract::ArchitectureConfig,
) -> state_bridge::CodeEnv<'a> {
    state_bridge::CodeEnv {
        root: &server.root,
        adapter,
        lint,
        state_db: server.state_db(),
        code_db: (server.db != acdd_core::config::resolve_code_db_path(&server.root, None))
            .then_some(server.db.as_path()),
    }
}
