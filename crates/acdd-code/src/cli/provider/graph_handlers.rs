//! Direct-decode typed handlers for all 10 `CodeGraphOp` queries over `CodeMapReader`.

use super::codec::{index_err_to_response, open_reader, rpc_schema_err};
use acdd_code::reader::diagnostics::SqlStatementClass;
use acdd_code::spectrum::traversal::{GraphQueryOptions, ImpactDirection};
use acdd_core::errors::AcddError;
use acdd_core::ports::code_client::{
    CodeGraphOp, CodeImpactDirection, CodeResponse, GraphQueryPayload,
};
use acdd_core::response::{CoverageOptions, QueryOptions};
use std::path::Path;

pub(super) struct GraphQueryArgs<'a> {
    pub op: CodeGraphOp,
    pub selector: Option<&'a str>,
    pub path: Option<&'a str>,
    pub depth: Option<u32>,
    pub limit: Option<usize>,
    pub offset: Option<usize>,
    pub generation: Option<&'a str>,
    pub direction: Option<CodeImpactDirection>,
    pub include_coverage: bool,
}

pub(super) fn handle_graph_query(
    root: &Path,
    db: &Path,
    args: GraphQueryArgs<'_>,
) -> Result<CodeResponse, AcddError> {
    let reader = open_reader(db, root)?;
    let (adapter, _) = acdd_code::scanner::load_workspace(root, None)?;
    let page = QueryOptions::resolve(
        &adapter.response,
        args.limit,
        args.offset.unwrap_or(0),
        None,
        args.generation.map(str::to_owned),
    )?;
    if args.op == CodeGraphOp::Sql {
        let sql = args
            .selector
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .ok_or_else(|| rpc_schema_err("sql operation requires a SELECT or WITH selector"))?;
        match reader.classify_sql(sql) {
            SqlStatementClass::ReadOnly(_) => {}
            SqlStatementClass::Mutating => {
                return Err(rpc_schema_err(
                    "write or administrative SQL is not allowed; query must be read-only",
                ));
            }
            SqlStatementClass::MultipleStatements => {
                return Err(rpc_schema_err(
                    "exactly one SELECT or WITH statement is allowed",
                ));
            }
            SqlStatementClass::NotSql => {}
        }
    }
    let payload = if args.op == CodeGraphOp::Syntax {
        match reader.syntax_paged(args.path.or(args.selector).unwrap_or(""), &page) {
            Ok(v) => GraphQueryPayload::Syntax(v),
            Err(err) => return index_err_to_response(err),
        }
    } else {
        let dir = match args.direction.unwrap_or(CodeImpactDirection::Inbound) {
            CodeImpactDirection::Inbound => ImpactDirection::Inbound,
            CodeImpactDirection::Outbound => ImpactDirection::Outbound,
        };
        match reader.query_with_path_options(
            args.op.as_str(),
            args.selector,
            args.path,
            &GraphQueryOptions {
                depth: args.depth.unwrap_or(2),
                direction: dir,
                coverage: CoverageOptions {
                    include_coverage: args.include_coverage,
                },
                page: &page,
                lint: None,
            },
        ) {
            Ok(v) => v,
            Err(err) => return index_err_to_response(err),
        }
    };
    Ok(CodeResponse::GraphQuery(payload))
}
