mod code_tools;
mod dispatch;
/// Typed MCP tool request schemas.
pub mod inputs;
mod state_tools;
mod suggestions;

use inputs::state::{BlackboardInput, ClaimInput, StateInput, SubmitInput, VerifyInput};
use inputs::{
    Analyze, Ast, Explain, GetDoc, Guide, Impact, Inspect, Lint, OverviewInput, Query,
    SearchSymbols, Snippet,
};

use super::server::Server;
use rmcp::{
    handler::server::wrapper::Parameters, model::CallToolResult, tool, tool_handler, tool_router,
    ServerHandler,
};

#[tool_router]
impl Server {
    #[tool(
        description = "Active-run state lifecycle commands and read-only queries. Use CLI acdd roadmap/draft for planning."
    )]
    async fn acdd_state(&self, Parameters(p): Parameters<StateInput>) -> CallToolResult {
        state_tools::acdd_state(self, p).await
    }

    #[tool(
        description = "Claim or re-claim a ready/active gate node (auto-selects next ready if node omitted)."
    )]
    async fn acdd_claim(&self, Parameters(p): Parameters<ClaimInput>) -> CallToolResult {
        state_tools::acdd_claim(self, p).await
    }

    #[tool(
        description = "Run gate verification (command, call, checks, scope barrier) and record trace for acdd_submit."
    )]
    async fn acdd_verify(&self, Parameters(p): Parameters<VerifyInput>) -> CallToolResult {
        state_tools::acdd_verify(self, p).await
    }

    #[tool(
        description = "Submit pass or reject for a claimed gate. For proofs >8 KiB use CLI acdd submit --evidence @file."
    )]
    async fn acdd_submit(&self, Parameters(p): Parameters<SubmitInput>) -> CallToolResult {
        state_tools::acdd_submit(self, p).await
    }

    #[tool(description = "Read, post, or wait on run/thread/@mention blackboard entries.")]
    async fn acdd_blackboard(&self, Parameters(p): Parameters<BlackboardInput>) -> CallToolResult {
        state_tools::acdd_blackboard(self, p).await
    }

    #[tool(
        description = "Workspace counts, languages, and coverage snapshot; optional path prefix scope."
    )]
    async fn code_map_overview(&self, Parameters(p): Parameters<OverviewInput>) -> CallToolResult {
        code_tools::code_map_overview(self, p).await
    }

    #[tool(
        description = "Symbol metadata, signature, doc, call counts, direct call previews, and optional source."
    )]
    async fn code_map_inspect(&self, Parameters(p): Parameters<Inspect>) -> CallToolResult {
        code_tools::code_map_inspect(self, p).await
    }

    #[tool(
        description = "Read code/config (selector, outline, delta, search, lines). Use get_doc for Markdown docs. See acdd_guide(topic=code)."
    )]
    async fn acdd_read(&self, Parameters(p): Parameters<Snippet>) -> CallToolResult {
        code_tools::acdd_read(self, p).await
    }

    #[tool(
        description = "Federated search across code, docs, rules, and config (default scope: code)."
    )]
    async fn acdd_search(&self, Parameters(p): Parameters<SearchSymbols>) -> CallToolResult {
        code_tools::acdd_search(self, p).await
    }

    #[tool(
        description = "Transitive dependents (inbound) or dependencies (outbound) from a selector or Git changes."
    )]
    async fn code_map_impact(&self, Parameters(p): Parameters<Impact>) -> CallToolResult {
        code_tools::code_map_impact(self, p).await
    }

    #[tool(description = "Symbol summary with paged incoming/outgoing edges of all kinds.")]
    async fn code_map_explain(&self, Parameters(p): Parameters<Explain>) -> CallToolResult {
        code_tools::code_map_explain(self, p).await
    }

    #[tool(
        description = "Graph ops (tests, prove_removal, untested, implementations, slice, unwired, duplicates, dead_tails) or read-only SQL. See acdd_guide(topic=query)."
    )]
    async fn code_map_query(&self, Parameters(p): Parameters<Query>) -> CallToolResult {
        code_tools::code_map_query(self, p).await
    }

    #[tool(
        description = "Read-only diagnostics: summary, hotspots, boundary, path, entrypoints, diff_impact, cochange, file_domains, score, worktree_diff."
    )]
    async fn code_map_analyze(&self, Parameters(p): Parameters<Analyze>) -> CallToolResult {
        code_tools::code_map_analyze(self, p).await
    }

    #[tool(
        description = "Run arch, syntax, docs, or graph hygiene lint rules, or list_rules=true for rule catalog."
    )]
    async fn code_map_lint(&self, Parameters(p): Parameters<Lint>) -> CallToolResult {
        code_tools::code_map_lint(self, p).await
    }

    #[tool(
        description = "Tree-sitter structural search ($NAME, $$$SEQ). See acdd_guide(topic=ast) for profiles."
    )]
    async fn ast_grep_search(&self, Parameters(p): Parameters<Ast>) -> CallToolResult {
        code_tools::ast_grep_search(self, p).await
    }

    #[tool(
        description = "Read indexed Markdown docs/ADRs/specs (default detail=full; detail=compact for outline)."
    )]
    async fn get_doc(&self, Parameters(p): Parameters<GetDoc>) -> CallToolResult {
        code_tools::get_doc(self, p).await
    }

    #[tool(description = "Built-in ACDD guide (default topic: query).")]
    async fn acdd_guide(&self, Parameters(p): Parameters<Guide>) -> CallToolResult {
        code_tools::acdd_guide(self, p).await
    }
}

#[tool_handler]
impl ServerHandler for Server {
    fn get_info(&self) -> rmcp::model::ServerConfig {
        dispatch::get_info(self)
    }

    fn get_tool(&self, name: &str) -> Option<rmcp::model::Tool> {
        dispatch::get_tool(self, name)
    }

    async fn list_tools(
        &self,
        _request: Option<rmcp::model::PaginatedRequestParams>,
        context: rmcp::service::RequestContext<rmcp::RoleServer>,
    ) -> Result<rmcp::model::ListToolsResult, rmcp::ErrorData> {
        dispatch::list_tools(self, context).await
    }

    async fn call_tool(
        &self,
        request: rmcp::model::CallToolRequestParams,
        context: rmcp::service::RequestContext<rmcp::RoleServer>,
    ) -> Result<rmcp::model::CallToolResponse, rmcp::ErrorData> {
        dispatch::call_tool(self, request, context).await
    }
}
