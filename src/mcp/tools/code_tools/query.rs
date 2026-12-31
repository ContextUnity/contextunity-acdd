use super::shared::{call_code_value, responding_blocking_resolved, Presentation};
use crate::state_bridge::code_domain::command::{parse_explain_direction, parse_impact_direction};
use crate::{
    format::{DiscoveryKind, OperationKind},
    mcp::{server::Server, tools::inputs::Query},
};
use acdd_core::{
    ports::code_client::{CodeGraphOp, CodeRequest, CodeSearchScope},
    response::QueryOptions,
    subsystems::ToolId,
};
use rmcp::model::CallToolResult;
use serde_json::Value;

pub(super) fn looks_like_sql_query(target: &str) -> bool {
    let mut s = target.trim_start();
    loop {
        if let Some(rest) = s.strip_prefix(';') {
            s = rest.trim_start();
        } else if let Some(rest) = s.strip_prefix("/*") {
            let Some(end) = rest.find("*/") else {
                return false;
            };
            s = rest[end + 2..].trim_start();
        } else if let Some(rest) = s.strip_prefix("--") {
            match rest.find('\n') {
                Some(nl) => s = rest[nl + 1..].trim_start(),
                None => return false,
            }
        } else {
            break;
        }
    }
    let head: String = s
        .chars()
        .take_while(|c| c.is_ascii_alphanumeric() || *c == '_')
        .map(|c| c.to_ascii_uppercase())
        .collect();
    let has_following_ws = s[head.len()..]
        .chars()
        .next()
        .is_some_and(char::is_whitespace);
    matches!(
        head.as_str(),
        "SELECT"
            | "VALUES"
            | "WITH"
            | "INSERT"
            | "UPDATE"
            | "DELETE"
            | "DROP"
            | "ALTER"
            | "CREATE"
            | "PRAGMA"
            | "ATTACH"
            | "VACUUM"
            | "REINDEX"
            | "BEGIN"
            | "COMMIT"
            | "ROLLBACK"
            | "SAVEPOINT"
            | "RELEASE"
            | "DETACH"
            | "REPLACE"
    ) || (has_following_ws && matches!(head.as_str(), "EXPLAIN" | "ANALYZE"))
}

fn parse_graph_op(raw: &str) -> anyhow::Result<CodeGraphOp> {
    match raw.trim().to_ascii_lowercase().as_str() {
        "sql" => Ok(CodeGraphOp::Sql),
        "untested" => Ok(CodeGraphOp::Untested),
        "implementations" => Ok(CodeGraphOp::Implementations),
        "slice" => Ok(CodeGraphOp::Slice),
        "unwired" => Ok(CodeGraphOp::Unwired),
        "duplicates" => Ok(CodeGraphOp::Duplicates),
        "dead_tails" => Ok(CodeGraphOp::DeadTails),
        "tests" => Ok(CodeGraphOp::Tests),
        "prove_removal" => Ok(CodeGraphOp::ProveRemoval),
        "syntax" => Ok(CodeGraphOp::Syntax),
        other => anyhow::bail!(
            "unknown operation '{other}'; supported: overview,inspect,explain,impact,slice,unwired,sql,untested,implementations,duplicates,dead_tails,tests,prove_removal,syntax"
        ),
    }
}

fn validate_query_target(
    p: &Query,
    selector: Option<&str>,
    path: Option<&str>,
) -> anyhow::Result<()> {
    let Some(target) = p.target.as_deref() else {
        return Ok(());
    };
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
    Ok(())
}

fn call_sql_query(
    server: &Server,
    p: &Query,
    sql_text: Option<String>,
    path: Option<&str>,
    page: &QueryOptions,
    operation: &mut OperationKind,
) -> anyhow::Result<Value> {
    *operation = OperationKind::Sql;
    let req = CodeRequest::GraphQuery {
        query_op: CodeGraphOp::Sql,
        selector: sql_text,
        path: path.map(str::to_owned),
        depth: Some(p.depth),
        limit: Some(page.limit),
        offset: Some(page.offset),
        generation: page.generation.clone(),
        direction: None,
        include_coverage: p.include_coverage,
    };
    call_code_value(server, &req, ToolId::CodeMapQuery.as_str())
}

fn try_build_alias_request(
    p: &Query,
    op_lower: &str,
    selector: Option<&str>,
    path: Option<&str>,
    page: &QueryOptions,
) -> anyhow::Result<Option<CodeRequest>> {
    let req = match op_lower {
        "inspect" => CodeRequest::Inspect {
            selector: selector.unwrap_or("").to_owned(),
            path: path.map(str::to_owned),
            limit: Some(page.limit),
            offset: Some(page.offset),
            generation: page.generation.clone(),
            show_source: None,
            leading_lines: None,
            max_body_lines: None,
            source_offset: None,
            detail: None,
            show_doc: None,
            include_coverage: p.include_coverage,
        },
        "search" => CodeRequest::Search {
            query: selector.unwrap_or("").to_owned(),
            scope: CodeSearchScope::All,
            path: path.map(str::to_owned),
            kind: None,
            limit: Some(page.limit),
            exact: false,
            offset: Some(page.offset),
            generation: page.generation.clone(),
            detail: None,
            scope_name: Some("all".to_owned()),
            include_preview: false,
            classification: None,
            include_pulse: true,
            include_excerpt: false,
            doc_type: None,
        },
        "overview" | "doctor" => CodeRequest::FullOverview {
            path: path.map(str::to_owned),
            aspects: Vec::new(),
            limit: Some(page.limit),
            offset: Some(page.offset),
            generation: page.generation.clone(),
        },
        "explain" => CodeRequest::Explain {
            selector: selector.unwrap_or("").to_owned(),
            path: path.map(str::to_owned),
            direction: parse_explain_direction(p.direction.as_deref())?,
            limit: Some(page.limit),
            offset: Some(page.offset),
            generation: page.generation.clone(),
            show_source: None,
            leading_lines: None,
            max_body_lines: None,
            source_offset: None,
            detail: None,
            show_doc: None,
            include_coverage: p.include_coverage,
        },
        "impact" => CodeRequest::Impact {
            selector: selector.map(str::to_owned),
            changes: None,
            path: path.map(str::to_owned),
            direction: parse_impact_direction(p.direction.as_deref().unwrap_or(""))?,
            depth: Some(p.depth),
            limit: Some(page.limit),
            offset: Some(page.offset),
            generation: page.generation.clone(),
        },
        _ => return Ok(None),
    };
    Ok(Some(req))
}

fn dispatch_graph_query(
    server: &Server,
    p: &Query,
    selector: Option<&str>,
    path: Option<&str>,
    page: &QueryOptions,
    operation: &mut OperationKind,
) -> anyhow::Result<Value> {
    let query_op = if p.sql.is_some() {
        CodeGraphOp::Sql
    } else {
        parse_graph_op(&p.operation)?
    };
    if query_op == CodeGraphOp::Sql {
        *operation = OperationKind::Sql;
    }
    if query_op == CodeGraphOp::Duplicates {
        if let Some(lvl) = p.level.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
            anyhow::ensure!(
                matches!(lvl, "file" | "symbol"),
                "invalid level '{lvl}'; expected 'file' or 'symbol'"
            );
        }
    }
    let eff_selector = if query_op == CodeGraphOp::Duplicates {
        p.target.as_deref().or(p.level.as_deref()).or(selector)
    } else {
        p.sql.as_deref().or(p.target.as_deref()).or(selector)
    };
    let eff_depth = if query_op == CodeGraphOp::Duplicates {
        p.min_lines
            .and_then(|n| u32::try_from(n).ok())
            .or(Some(p.depth))
    } else {
        Some(p.depth)
    };
    let req = CodeRequest::GraphQuery {
        query_op,
        selector: eff_selector.map(str::to_owned),
        path: path.map(str::to_owned),
        depth: eff_depth,
        limit: Some(page.limit),
        offset: Some(page.offset),
        generation: page.generation.clone(),
        direction: p
            .direction
            .as_deref()
            .map(parse_impact_direction)
            .transpose()?,
        include_coverage: p.include_coverage,
    };
    call_code_value(server, &req, ToolId::CodeMapQuery.as_str())
}

fn execute_code_map_query(
    server: &Server,
    p: &Query,
    page: &QueryOptions,
    operation: &mut OperationKind,
) -> anyhow::Result<Value> {
    let selector = p.selector()?;
    let path = p.path()?;
    validate_query_target(p, selector, path)?;
    if p.sql.is_some() && selector.is_some() {
        anyhow::bail!("duplicate field: specify only one of sql, selector, or query");
    }
    if let Some(sql_text) = p.sql.as_deref() {
        return call_sql_query(server, p, Some(sql_text.to_owned()), path, page, operation);
    }
    let op_trimmed = p.operation.trim();
    let op_is_sql = looks_like_sql_query(op_trimmed);
    if (op_trimmed.is_empty() && p.query.is_some()) || op_is_sql {
        let has_explicit_selector = p.selector.as_deref().is_some_and(|s| !s.trim().is_empty())
            || p.symbol.as_deref().is_some_and(|s| !s.trim().is_empty());
        if op_is_sql && has_explicit_selector {
            anyhow::bail!("SQL operation text conflicts with selector");
        }
        let sql_text = if op_trimmed.is_empty() {
            p.query.clone()
        } else {
            Some(op_trimmed.to_owned())
        };
        return call_sql_query(server, p, sql_text, path, page, operation);
    }
    let op_lower = op_trimmed.to_ascii_lowercase();
    if let Some(req) = try_build_alias_request(p, &op_lower, selector, path, page)? {
        return call_code_value(server, &req, ToolId::CodeMapQuery.as_str());
    }
    dispatch_graph_query(server, p, selector, path, page, operation)
}

pub(in super::super) async fn code_map_query(server: &Server, p: Query) -> CallToolResult {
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
        move |server, _adapter, policy, operation| {
            let page = p.page.resolve(policy, None)?;
            execute_code_map_query(server, &p, &page, operation)
        },
    )
    .await
}
