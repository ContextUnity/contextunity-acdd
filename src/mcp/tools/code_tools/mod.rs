mod analyze;
mod nav;
mod overview;
mod query;
mod read;
mod search;
mod shared;

pub(super) use analyze::{code_map_analyze, code_map_lint};
pub(super) use nav::{
    acdd_guide, ast_grep_search, code_map_explain, code_map_impact, code_map_inspect, get_doc,
};
pub(super) use overview::code_map_overview;
pub(super) use query::code_map_query;

use super::super::server::Server;
use super::inputs::{SearchSymbols, Snippet};
use crate::format::{DiscoveryKind, OperationKind};
use acdd_core::response::Detail;
use acdd_core::subsystems::{SubsystemId, ToolId};
use read::execute_acdd_read;
use rmcp::model::CallToolResult;
use search::{ensure_search_scope_enabled, execute_acdd_search_read};
use shared::{responding_blocking, Presentation};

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
            let default_detail =
                (p.page.limit.unwrap_or(policy.page_size) > 10).then_some(Detail::Compact);
            let page = p.page.resolve(policy, default_detail)?;
            execute_acdd_search_read(server, &p, &page, adapter, format)
        },
    )
    .await
}
