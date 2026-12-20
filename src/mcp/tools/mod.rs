mod code_tools;
mod dispatch;
/// Typed MCP tool request schemas.
pub mod inputs;
mod state_tools;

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
        description = "Execute a canonical active-run state lifecycle command (`start`, `extend_scope`, `reopen`, `sync`, `subtask`, `snapshot`, `clear`, `run`, `swarm_claim`) or read-only active-run query (`status`, `list`, `show`, `next`, `context`, `observability`, `swarm_pulse`, `swarm_wait`). Use CLI `acdd roadmap` or `acdd draft` for spec planning/authoring. Read-only actions operate over `SQLITE_OPEN_READ_ONLY` with zero database creation."
    )]
    async fn acdd_state(&self, Parameters(p): Parameters<StateInput>) -> CallToolResult {
        state_tools::acdd_state(self, p).await
    }

    #[tool(
        description = "Atomically claim or re-claim a ready/active gate node (or auto-select the next ready node when `node` is omitted). Returns budgeted `ClaimResp` with mandatory contract/guidance, unresolved findings, dependency receipts, blackboard messages, and context lenses."
    )]
    async fn acdd_claim(&self, Parameters(p): Parameters<ClaimInput>) -> CallToolResult {
        state_tools::acdd_claim(self, p).await
    }

    #[tool(
        description = "Execute gate verification (`command`, `call`, `checks`, and admitted scope barrier) for a claimed node, recording an execution-digest-bound trace for `acdd_submit`."
    )]
    async fn acdd_verify(&self, Parameters(p): Parameters<VerifyInput>) -> CallToolResult {
        state_tools::acdd_verify(self, p).await
    }

    #[tool(
        description = "Submit `pass` or `reject` for a claimed gate node. Passing verifies trace freshness (`execution_digest`, `candidate_tree`), `independent_from`, `immutable`, and `need:`; `reject` requires structured `rejection_findings` (optional `kind`, defaulting to `defect`, routed via the gate's `fail:` policy). For large JSON proofs (> 8 KiB) prefer CLI `acdd submit ... --evidence @.acdd/tmp/<name>.json` with exact unquoted `task_ref` keys."
    )]
    async fn acdd_submit(&self, Parameters(p): Parameters<SubmitInput>) -> CallToolResult {
        state_tools::acdd_submit(self, p).await
    }

    #[tool(
        description = "Read (`StateQuery::BlackboardRead`), post (`StateCommand::BlackboardPost`), or wait (`StateQuery::BlackboardWait`, default `mentions_only: true`) on run-, thread-, or `@mention`-scoped blackboard entries."
    )]
    async fn acdd_blackboard(&self, Parameters(p): Parameters<BlackboardInput>) -> CallToolResult {
        state_tools::acdd_blackboard(self, p).await
    }

    #[tool(
        description = "Workspace root, counts, languages, and resolution coverage, including paged coverage_by_workspace counts from the indexed primary and linked workspace snapshot. Pass optional path to scope overview counts, languages, and files to a directory or file prefix. Uses server worktree routing; pass worktree for explicit selection."
    )]
    async fn code_map_overview(&self, Parameters(p): Parameters<OverviewInput>) -> CallToolResult {
        code_tools::code_map_overview(self, p).await
    }

    #[tool(
        description = "Compact symbol record: signature, docstring, container, call counts, and at most five direct call previews per direction. Accepts 'symbol' as an alias for 'selector' and 'file_path' as an alias for 'path'. include_coverage adds paged resolution evidence. Source stays off unless show_source is true. Source continuation requires the previous page's generation."
    )]
    async fn code_map_inspect(&self, Parameters(p): Parameters<Inspect>) -> CallToolResult {
        code_tools::code_map_inspect(self, p).await
    }

    #[tool(
        description = "Read code/config slices (`selector`/`symbol`, `outline`, `delta`, `search`, or bounded `lines`). Prefer `selector` (digest-verified complete symbol body) or `outline` first, and pass `detail=\"full\"` (48 KiB) when a larger slice is needed rather than many small line pages; continue truncated reads with `next_start_line` / `next_path_index`. Read tools never write files. Read Markdown docs (`docs/**`, ADRs, `AGENTS.md`, specs) via `get_doc` / `acdd_search(scope=\"docs\")`. Auto selects snippet for symbol/selector, search for pattern, otherwise lines."
    )]
    async fn acdd_read(&self, Parameters(p): Parameters<Snippet>) -> CallToolResult {
        code_tools::acdd_read(self, p).await
    }

    #[tool(
        description = "Unified federated search across code symbols, indexed Markdown docs, rules (ARCH-*/INV-*), and config (scope: 'code' [default], 'docs', 'rules', 'config', or 'all'). Supports kind, classification, path/component, doc_type, include_excerpt, exact, takes:Type/returns:Type, and prefix* matching. Symbol hits include inbound_callers counts and inspect_selector arguments."
    )]
    async fn acdd_search(&self, Parameters(p): Parameters<SearchSymbols>) -> CallToolResult {
        code_tools::acdd_search(self, p).await
    }

    #[tool(
        description = "Transitive reachability from one selector or a Git change view (staged, unstaged, or head). Provide exactly one of selector or changes. inbound (default) lists dependents; outbound lists dependencies. Each reached depth-one node includes the persisted edge endpoints, kind, path, line, direction, confidence, and occurrence count; full detail adds edge evidence. Change views bind every page to the graph, selected diff, and verified postimages, and report unmapped changes explicitly."
    )]
    async fn code_map_impact(&self, Parameters(p): Parameters<Impact>) -> CallToolResult {
        code_tools::code_map_impact(self, p).await
    }

    #[tool(
        description = "Symbol summary plus paged incoming and outgoing edges of every kind. The embedded call summary shows counts and at most five direct call previews per direction. direction defaults to both. Source continuation requires the previous page's generation."
    )]
    async fn code_map_explain(&self, Parameters(p): Parameters<Explain>) -> CallToolResult {
        code_tools::code_map_explain(self, p).await
    }

    #[tool(
        description = "Bounded graph operation or one read-only SELECT/WITH. Supports tests (covering test cases or tested dependencies), prove_removal (indexed removal check for a symbol or file), untested, implementations, slice, unwired, duplicates, and dead_tails (phantom_tested, dead_tails, dangling_calls)."
    )]
    async fn code_map_query(&self, Parameters(p): Parameters<Query>) -> CallToolResult {
        code_tools::code_map_query(self, p).await
    }

    #[tool(
        description = "Read-only diagnostics over indexed facts. Default mode='summary' reports workspace/path diagnostics, untested public surface, stored syntax diagnostics (lint=true), cycles (include_cycles=true), or read-only SQL. Optional mode='hotspots'|'boundary'|'path'|'entrypoints'|'diff_impact'|'cochange'|'file_domains'|'score' runs PageRank hotspots, module boundary, shortest path (with to), entrypoints, Git diff impact, co-change analysis (with optional base), file-domain cohesion classification (multi_domain, oversized_callables, cohesive), or 6-axis Architecture Cleanliness Score (with optional base for exact baseline deltas)."
    )]
    async fn code_map_analyze(&self, Parameters(p): Parameters<Analyze>) -> CallToolResult {
        code_tools::code_map_analyze(self, p).await
    }

    #[tool(
        description = "Run unified architectural, graph hygiene, syntax, and documentation lint rules across the workspace or a target path/glob, or pass `list_rules=true` to list the active rule catalog with origin and fix text. Default categories: arch, syntax, docs. Pass `no_baseline=true` to list every callable above the cognitive complexity limit without Git baseline suppression."
    )]
    async fn code_map_lint(&self, Parameters(p): Parameters<Lint>) -> CallToolResult {
        code_tools::code_map_lint(self, p).await
    }

    #[tool(
        description = "Tree-sitter structural search over admitted source (default limit: 15). Language profiles declare complete_syntax, declaration_without_body, fragment_probe, and attribute capabilities. $NAME captures one syntax node; $$$SEQ captures a syntax-node sequence. language must be a compiled profile id (e.g. 'python', 'rust', 'typescript') or omitted to infer from path or search compatible indexed languages in scope. Call acdd_guide with topic=ast for the profile capability matrix and examples."
    )]
    async fn ast_grep_search(&self, Parameters(p): Parameters<Ast>) -> CallToolResult {
        code_tools::ast_grep_search(self, p).await
    }

    #[tool(
        description = "Canonical reader for indexed Markdown (`docs/**`, ADRs, `AGENTS.md`, specs). Returns full text by default (`detail=full`); pass `detail=compact` for a heading outline or `section` for one section. A missing path or section is an error."
    )]
    async fn get_doc(&self, Parameters(p): Parameters<GetDoc>) -> CallToolResult {
        code_tools::get_doc(self, p).await
    }

    #[tool(description = "Built-in guide. The default topic is query.")]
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
