use super::{
    query::looks_like_sql_query,
    shared::{
        call_code_value, decode_code_value, detail_as_str, responding_blocking,
        responding_blocking_resolved, Presentation,
    },
};
use crate::{
    format::OperationKind,
    mcp::{
        server::Server,
        tools::inputs::{Analyze, Lint},
    },
};
use acdd_core::{
    contracts::{facts::AnalyzeMode, ids::RuleId},
    ports::code_client::{CodeGraphOp, CodeLintOp, CodeRequest, CodeResponse, LintCategoryWire},
    response::QueryOptions,
    subsystems::ToolId,
};
use rmcp::model::CallToolResult;
use serde_json::{json, Value};
use std::str::FromStr;

fn run_analyze_lint(
    server: &Server,
    p: &Analyze,
    target: &str,
    raw_mode: Option<&str>,
    page: &QueryOptions,
) -> anyhow::Result<Value> {
    if let Some(m) = raw_mode {
        anyhow::bail!("lint=true cannot be combined with mode='{m}'");
    }
    if p.to.is_some() || p.include_cycles.is_some() || p.base.is_some() {
        anyhow::bail!("lint=true cannot be combined with mode, to, base, or include_cycles");
    }
    let req = CodeRequest::GraphQuery {
        query_op: CodeGraphOp::Syntax,
        selector: Some(target.to_owned()),
        path: (!target.is_empty()).then(|| target.to_owned()),
        depth: None,
        limit: Some(page.limit),
        offset: Some(page.offset),
        generation: page.generation.clone(),
        direction: None,
        include_coverage: false,
    };
    call_code_value(server, &req, ToolId::CodeMapAnalyze.as_str())
}

fn run_analyze_sql(
    server: &Server,
    p: &Analyze,
    target: &str,
    page: &QueryOptions,
    operation: &mut OperationKind,
) -> anyhow::Result<Value> {
    if p.to.is_some() {
        anyhow::bail!("'to' is only supported for mode='path'");
    }
    if p.base.is_some() {
        anyhow::bail!(
            "'base' is only supported for mode='score', 'worktree_diff', or 'diff_impact'"
        );
    }
    *operation = OperationKind::Sql;
    let req = CodeRequest::GraphQuery {
        query_op: CodeGraphOp::Sql,
        selector: Some(target.to_owned()),
        path: None,
        depth: None,
        limit: Some(page.limit),
        offset: Some(page.offset),
        generation: page.generation.clone(),
        direction: None,
        include_coverage: false,
    };
    call_code_value(server, &req, ToolId::CodeMapAnalyze.as_str())
}

fn run_analyze_score(
    server: &Server,
    p: &Analyze,
    target: &str,
    page: &QueryOptions,
) -> anyhow::Result<Value> {
    let req = CodeRequest::Score {
        target: target.to_owned(),
        include_suggestions: false,
        limit: Some(page.limit),
    };
    let resp = server.call_code(&req)?;
    let mut val = match resp {
        CodeResponse::Score(result) => {
            let mut v = serde_json::to_value(&result.scorecard)?;
            if let Some(obj) = v.as_object_mut() {
                obj.insert("mode".to_owned(), json!("score"));
                if !result.suggestions.is_empty() {
                    obj.insert(
                        "rule_suggestions".to_owned(),
                        serde_json::to_value(&result.suggestions)?,
                    );
                }
            }
            v
        }
        other => decode_code_value(other, ToolId::CodeMapAnalyze.as_str())?,
    };
    if let Some(base_ref) = p.base.as_deref() {
        let provider =
            crate::state_bridge::code_provider_for(&server.root, &server.root, Some(&server.db));
        let report = crate::state_bridge::code_domain::run_score_with_baseline_typed(
            &provider,
            &server.root,
            target,
            base_ref,
        )?;
        if let Some(obj) = val.as_object_mut() {
            obj.insert("baseline_ref".to_owned(), json!(report.baseline_ref));
            obj.insert("baseline_oid".to_owned(), json!(report.baseline_oid));
            obj.insert("before".to_owned(), serde_json::to_value(&report.before)?);
            obj.insert("delta".to_owned(), serde_json::to_value(&report.delta)?);
        }
    }
    Ok(val)
}

fn validate_analyze_flags(p: &Analyze, mode: AnalyzeMode) -> anyhow::Result<()> {
    if p.to.is_some() && mode != AnalyzeMode::Path {
        anyhow::bail!("'to' is only supported for mode='path'");
    }
    if p.include_cycles.is_some() && mode != AnalyzeMode::Summary {
        anyhow::bail!("include_cycles=true is only supported for mode='summary'");
    }
    if p.base.is_some()
        && !matches!(
            mode,
            AnalyzeMode::Score | AnalyzeMode::DiffImpact | AnalyzeMode::Cochange
        )
    {
        anyhow::bail!("'base' is only supported for mode='diff_impact', 'cochange', or 'score'");
    }
    Ok(())
}

fn check_state_db_for_diff_mode(server: &Server, mode: AnalyzeMode) -> anyhow::Result<()> {
    if !matches!(mode, AnalyzeMode::DiffImpact | AnalyzeMode::Cochange) {
        return Ok(());
    }
    match acdd_state::usecases::deps::try_resolve_effective_state_db(
        &server.root,
        server.state_db(),
    ) {
        Ok(state_db) if state_db.is_file() => {
            acdd_state::usecases::queries::list_active_runs_readonly(&state_db)?;
        }
        Ok(_) => {}
        Err(err) => {
            eprintln!("code_map_analyze active-runs precheck skipped: {err}");
        }
    }
    Ok(())
}

fn execute_code_map_analyze(
    server: &Server,
    p: &Analyze,
    page: &QueryOptions,
    operation: &mut OperationKind,
) -> anyhow::Result<Value> {
    let target = p.target()?;
    let raw_mode = p.mode.as_deref().map(str::trim).filter(|s| !s.is_empty());
    if p.lint {
        return run_analyze_lint(server, p, target, raw_mode, page);
    }
    if raw_mode.is_none() && looks_like_sql_query(target) {
        return run_analyze_sql(server, p, target, page, operation);
    }
    let mode = match raw_mode {
        Some(raw) => AnalyzeMode::from_str(raw)?,
        None => AnalyzeMode::Summary,
    };
    if mode == AnalyzeMode::Score {
        return run_analyze_score(server, p, target, page);
    }
    validate_analyze_flags(p, mode)?;
    check_state_db_for_diff_mode(server, mode)?;
    let req = CodeRequest::AnalyzeDetail {
        mode,
        target: target.to_owned(),
        to: p.to.clone(),
        include_cycles: p.include_cycles,
        base: p.base.clone(),
        limit: Some(page.limit),
        offset: Some(page.offset),
        generation: page.generation.clone(),
        detail: Some(detail_as_str(page.detail).to_owned()),
    };
    call_code_value(server, &req, ToolId::CodeMapAnalyze.as_str())
}

pub(in super::super) async fn code_map_analyze(server: &Server, p: Analyze) -> CallToolResult {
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
        move |server, _adapter, policy, operation| {
            let page = p.page.resolve(policy, None)?;
            execute_code_map_analyze(server, &p, &page, operation)
        },
    )
    .await
}

pub(in super::super) async fn code_map_lint(server: &Server, p: Lint) -> CallToolResult {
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
        move |server, _adapter, _policy| {
            let categories: Vec<String> = p
                .categories
                .as_deref()
                .unwrap_or_default()
                .iter()
                .map(|c: &LintCategoryWire| c.as_str().to_owned())
                .collect();
            let rule_ids: Vec<RuleId> = p
                .rules
                .as_deref()
                .unwrap_or_default()
                .iter()
                .map(|raw| RuleId::new(raw.trim().to_owned()))
                .collect::<Result<Vec<_>, _>>()?;
            let rule_id = rule_ids.first().cloned();
            let target = p
                .target()?
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(str::to_owned);
            let (diff_paths, baseline_ref, staged) =
                crate::state_bridge::diff_paths::resolve_lint_diff_scope(
                    &server.root,
                    p.staged,
                    p.changed,
                    p.base.as_deref(),
                )?;
            let req = CodeRequest::LintDetail {
                lint_op: if p.list_rules {
                    CodeLintOp::Rules
                } else {
                    CodeLintOp::Report
                },
                categories,
                path: target,
                rule_id,
                allow_path: None,
                rule_ids,
                minimum_severity: p.severity,
                diff_paths,
                baseline_ref,
                staged,
                no_baseline: false,
                no_cache: false,
                limit: p.page.limit,
                offset: Some(p.page.offset),
                generation: p.page.generation.clone(),
            };
            call_code_value(server, &req, ToolId::CodeMapLint.as_str())
        },
    )
    .await
}
