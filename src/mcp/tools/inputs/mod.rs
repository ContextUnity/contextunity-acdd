#![expect(
    missing_docs,
    reason = "doc comments become JSON Schema descriptions in LLM tool prompts; omit on skipped aliases, flattened wrappers, and enum variants"
)]

use crate::format::OutputFormat;
use acdd_core::contracts::facts::AnalyzeMode;
use acdd_core::contracts::model::ReadMode;
use acdd_core::ports::code_client::{CodeSearchScope, LintCategoryWire, LintSeverityWire};
use acdd_core::response::{
    Detail, QueryOptions, ResponsePolicy, SourceOptions, SymbolClassification,
};
use schemars::JsonSchema;
use serde::Deserialize;

pub mod state;
use state::output_format_schema;

fn yes() -> bool {
    true
}
fn depth() -> u32 {
    2
}
fn impact_depth() -> u32 {
    1
}
fn inbound() -> String {
    "inbound".into()
}

fn aliased_value<'a>(
    canonical: Option<&'a str>,
    aliases: &[Option<&'a str>],
    name: &str,
) -> anyhow::Result<Option<&'a str>> {
    let mut values = canonical
        .into_iter()
        .chain(aliases.iter().copied().flatten());
    let value = values.next();
    anyhow::ensure!(values.next().is_none(), "duplicate field `{name}`");
    Ok(value)
}

fn aliased_string<'a>(
    canonical: &'a str,
    aliases: &[Option<&'a str>],
    name: &str,
) -> anyhow::Result<&'a str> {
    Ok(
        aliased_value((!canonical.is_empty()).then_some(canonical), aliases, name)?
            .unwrap_or(canonical),
    )
}

fn resolve_selector_alias<'a>(
    selector: Option<&'a str>,
    symbol: Option<&'a str>,
) -> anyhow::Result<&'a str> {
    Ok(aliased_value(selector, &[symbol], "selector")?.unwrap_or(""))
}

fn analyze_mode_schema(_: &mut schemars::SchemaGenerator) -> schemars::Schema {
    let modes: Vec<&str> = AnalyzeMode::ALL.iter().map(AnalyzeMode::as_str).collect();
    serde_json::json!({ "type": "string", "enum": modes })
        .try_into()
        .expect("analyze mode schema is a JSON object")
}

/// Host-owned layered reader input shared by MCP tool handlers.
#[derive(Debug, Clone, Default, Deserialize, JsonSchema)]
pub struct ReadRequest {
    /// Relative file path.
    pub path: Option<String>,
    /// Batch file paths.
    #[serde(default)]
    pub paths: Option<Vec<String>>,
    /// Symbol selector (auto -> snippet).
    pub selector: Option<String>,
    /// auto|lines|raw|search|delta|snippet|outline.
    #[serde(default)]
    #[schemars(with = "String")]
    pub mode: ReadMode,
    /// 1-based first line.
    pub start_line: Option<usize>,
    /// Max lines.
    pub line_count: Option<usize>,
    /// Search pattern (literal unless regex).
    pub pattern: Option<String>,
    /// Regex search.
    #[serde(default)]
    pub regex: bool,
    /// Context lines per side.
    pub context: Option<usize>,
    /// Git rev for delta.
    pub baseline: Option<String>,
    /// Include Hints footer.
    #[serde(default)]
    pub include_hints: bool,
}

impl ReadRequest {
    /// Resolve automatic mode without requiring an index.
    #[must_use]
    pub fn resolved_mode(&self) -> ReadMode {
        match self.mode {
            ReadMode::Auto if self.selector.is_some() => ReadMode::Snippet,
            ReadMode::Auto if self.pattern.is_some() => ReadMode::Search,
            ReadMode::Auto => ReadMode::Lines,
            mode => mode,
        }
    }
}

fn has_unsafe_symlink_ancestor(path: &std::path::Path) -> bool {
    path.ancestors().any(|component| {
        !acdd_core::fs::path_identity::is_system_root_symlink(component)
            && std::fs::symlink_metadata(component)
                .is_ok_and(|metadata| metadata.file_type().is_symlink())
    })
}

fn relativize_workspace_input(raw: &str, root: &std::path::Path) -> Option<String> {
    let candidate = std::path::Path::new(raw);
    let has_parent_dir = candidate
        .components()
        .any(|part| part == std::path::Component::ParentDir);
    if !candidate.is_absolute() || has_parent_dir || has_unsafe_symlink_ancestor(candidate) {
        return None;
    }
    if let Ok(rel) = candidate.strip_prefix(root) {
        return Some(rel.to_string_lossy().into_owned());
    }
    if let (Some(canon_path), Ok(canon_root)) = (
        acdd_core::fs::path_identity::canonicalize_with_missing_tail(candidate),
        acdd_core::fs::path_identity::canonicalize_path(root),
    ) {
        if let Ok(rel) = canon_path.strip_prefix(&canon_root) {
            return Some(rel.to_string_lossy().into_owned());
        }
    }
    let root_trimmed = root.to_string_lossy();
    let rest = raw.strip_prefix(root_trimmed.trim_end_matches('/'))?;
    if rest.is_empty() {
        return Some(String::new());
    }
    rest.starts_with([std::path::MAIN_SEPARATOR, '/'])
        .then(|| rest[1..].to_owned())
}

fn parse_search_scope(raw: &str) -> anyhow::Result<CodeSearchScope> {
    match raw.trim().to_ascii_lowercase().as_str() {
        "code" => Ok(CodeSearchScope::Code),
        "docs" => Ok(CodeSearchScope::Docs),
        // `CodeSearchScope` currently only defines All|Code|Docs.
        "rules" | "config" | "all" => Ok(CodeSearchScope::All),
        other => anyhow::bail!(
            "unsupported search scope '{other}'; expected one of: all, code, docs, rules, config"
        ),
    }
}

#[derive(Default, Deserialize, JsonSchema)]
/// Shared pagination, detail, worktree, and format options.
pub struct PageInput {
    /// Page size (1..=100).
    pub limit: Option<usize>,
    #[serde(default)]
    /// Item offset.
    pub offset: usize,
    /// compact or full.
    pub detail: Option<Detail>,
    /// Include file:// URIs.
    pub file_uris: Option<bool>,
    /// Paging generation token.
    pub generation: Option<String>,
    /// Worktree path/name.
    pub worktree: Option<String>,
    /// markdown or json.
    #[serde(default)]
    #[schemars(schema_with = "output_format_schema")]
    pub format: Option<OutputFormat>,
}
#[derive(Clone, Copy, Default)]
pub(super) struct PageUriOptions {
    file_uris: Option<bool>,
    detail: Option<Detail>,
}

impl PageUriOptions {
    pub(super) fn enabled(self, policy: &ResponsePolicy) -> bool {
        self.file_uris.unwrap_or_else(|| {
            policy.file_uris || self.detail.unwrap_or(policy.detail) == Detail::Full
        })
    }
}

impl PageInput {
    pub(super) fn output_format(&self) -> OutputFormat {
        self.format.unwrap_or_default()
    }

    pub(super) fn uri_options(&self, default_detail: Option<Detail>) -> PageUriOptions {
        PageUriOptions {
            file_uris: self.file_uris,
            detail: self.detail.or(default_detail),
        }
    }

    pub(super) fn resolve(
        &self,
        policy: &ResponsePolicy,
        default_detail: Option<Detail>,
    ) -> anyhow::Result<QueryOptions> {
        Ok(QueryOptions::resolve(
            policy,
            self.limit,
            self.offset,
            self.detail.or(default_detail),
            self.generation.clone(),
        )?)
    }
}
#[derive(Default, Deserialize, JsonSchema)]
/// Workspace overview request.
pub struct OverviewInput {
    /// Aspects: counts, components, languages, coverage_by_workspace, cycles, entrypoints, entrypoints_with_tests, topology, compiled_profiles, metadata, discovery, manifest_components, documentation_hubs, milestones.
    pub aspects: Option<Vec<String>>,
    /// Relative dir/file path scope.
    pub path: Option<String>,
    #[schemars(skip)]
    pub file_path: Option<String>,
    #[serde(flatten)]
    pub page: PageInput,
}
impl OverviewInput {
    pub(super) fn path(&self) -> anyhow::Result<Option<&str>> {
        aliased_value(self.path.as_deref(), &[self.file_path.as_deref()], "path")
    }
}
#[derive(Default, Deserialize, JsonSchema)]
/// Source preview options.
pub struct SourceInput {
    /// Include source text.
    pub show_source: Option<bool>,
    /// Leading lines (0..=20).
    pub leading_lines: Option<usize>,
    /// Max source lines (1..=500).
    pub max_body_lines: Option<usize>,
    /// Source line offset.
    #[serde(default)]
    pub source_offset: usize,
}

impl SourceInput {
    pub(super) fn resolve_with(
        &self,
        policy: &ResponsePolicy,
        generation: Option<&str>,
        required: Option<bool>,
    ) -> anyhow::Result<SourceOptions> {
        let source = match required {
            Some(req) => SourceOptions::resolve(
                policy,
                if req { Some(true) } else { self.show_source },
                self.leading_lines,
                self.max_body_lines,
                self.source_offset,
            )?,
            None => SourceOptions::resolve_full_symbol(
                policy,
                self.leading_lines,
                self.max_body_lines,
                self.source_offset,
            )?,
        };
        anyhow::ensure!(
            source.has_valid_paging_anchor(generation),
            "source continuation requires generation from the previous preview; pass the previous page's generation or restart at source_offset=0"
        );
        Ok(source)
    }
}

#[derive(Deserialize, JsonSchema)]
/// Symbol inspection request.
pub struct Inspect {
    /// Symbol ID/name or path:name/line.
    #[serde(default)]
    pub selector: Option<String>,
    #[schemars(skip)]
    pub symbol: Option<String>,
    /// Relative path scope.
    pub path: Option<String>,
    #[schemars(skip)]
    pub file_path: Option<String>,
    #[serde(default = "yes")]
    /// Include linked docs.
    pub show_doc: bool,
    /// Include resolution coverage.
    #[serde(default)]
    pub include_coverage: bool,
    #[serde(flatten)]
    pub source_input: SourceInput,
    #[serde(flatten)]
    pub page: PageInput,
}
impl Inspect {
    pub(super) fn selector(&self) -> anyhow::Result<&str> {
        resolve_selector_alias(self.selector.as_deref(), self.symbol.as_deref())
    }

    pub(super) fn path(&self) -> anyhow::Result<Option<&str>> {
        aliased_value(self.path.as_deref(), &[self.file_path.as_deref()], "path")
    }
}

#[derive(Debug, Clone, Deserialize, JsonSchema)]
#[serde(untagged)]
/// Line range (e.g. "100-200") or integer count.
pub enum LinesInput {
    /// Line count limit as an integer.
    Integer(usize),
    /// Explicit inclusive line range string (`start-end`).
    String(String),
}

#[derive(Deserialize, JsonSchema)]
/// Layered code/config reader request.
pub struct Snippet {
    #[serde(flatten)]
    pub read: ReadRequest,
    #[schemars(skip)]
    pub symbol: Option<String>,
    #[schemars(skip)]
    pub file_path: Option<String>,
    #[schemars(skip)]
    pub end_line: Option<usize>,
    #[schemars(skip)]
    pub lines: Option<LinesInput>,
    #[schemars(skip)]
    pub max_lines: Option<usize>,
    #[schemars(skip)]
    pub query: Option<String>,
    #[serde(flatten)]
    pub source_input: SourceInput,
    #[serde(flatten)]
    pub page: PageInput,
}
impl Snippet {
    pub(super) fn normalize(&mut self, root: &std::path::Path) -> anyhow::Result<()> {
        let read = &self.read;
        let selector = aliased_value(
            read.selector.as_deref(),
            &[self.symbol.as_deref()],
            "selector",
        )?
        .map(str::to_owned);
        let path = aliased_value(read.path.as_deref(), &[self.file_path.as_deref()], "path")?
            .map(str::to_owned);
        let pattern = aliased_value(read.pattern.as_deref(), &[self.query.as_deref()], "pattern")?
            .map(str::to_owned);
        let (mut start_line, mut line_count) = (read.start_line, read.line_count);
        match self.lines.take() {
            None => {}
            Some(LinesInput::Integer(count)) => {
                line_count = line_count.or(Some(count));
            }
            Some(LinesInput::String(s)) => {
                let trimmed = s.trim();
                if let Some((start_s, end_s)) = trimmed
                    .split_once('-')
                    .or_else(|| trimmed.split_once(".."))
                    .or_else(|| trimmed.split_once(':'))
                {
                    let invalid = || {
                        anyhow::anyhow!("invalid lines range '{s}': expected positive START-END with END >= START")
                    };
                    let start = start_s.trim().parse::<usize>().map_err(|_| invalid())?;
                    let end = end_s.trim().parse::<usize>().map_err(|_| invalid())?;
                    anyhow::ensure!(start > 0 && end >= start, "{}", invalid());
                    start_line = start_line.or(Some(start));
                    line_count = line_count.or(Some(end.saturating_sub(start) + 1));
                } else {
                    let count = trimmed.parse::<usize>().map_err(|_| {
                        anyhow::anyhow!(
                            "invalid lines '{s}': expected a positive count or START-END range"
                        )
                    })?;
                    anyhow::ensure!(count > 0, "invalid lines '{s}': count must be positive");
                    line_count = line_count.or(Some(count));
                }
            }
        }
        if line_count.is_none() {
            line_count = self.max_lines.take();
        }
        if let Some(end) = self.end_line.take() {
            let start = start_line.unwrap_or(1);
            anyhow::ensure!(
                end > 0 && end >= start,
                "invalid end_line: expected a positive last line >= start_line"
            );
            start_line = start_line.or(Some(1));
            line_count = line_count.or(Some(end.saturating_sub(start) + 1));
        }
        let strip = |p: String| relativize_workspace_input(&p, root).unwrap_or(p);
        let path = path.map(strip);
        let paths = read
            .paths
            .as_ref()
            .map(|ps| ps.iter().cloned().map(strip).collect());
        self.read = ReadRequest {
            selector,
            path,
            paths,
            pattern,
            start_line,
            line_count,
            ..std::mem::take(&mut self.read)
        };
        Ok(())
    }
}

#[derive(Deserialize, JsonSchema)]
/// Symbol relationship explanation request.
pub struct Explain {
    /// Symbol ID/name or path:name/line.
    #[serde(default)]
    pub selector: Option<String>,
    #[schemars(skip)]
    pub symbol: Option<String>,
    /// Relative path scope.
    pub path: Option<String>,
    #[schemars(skip)]
    pub file_path: Option<String>,
    /// incoming|outgoing|both.
    pub direction: Option<String>,
    #[serde(default = "yes")]
    /// Include linked docs.
    pub show_doc: bool,
    /// Include resolution coverage.
    #[serde(default)]
    pub include_coverage: bool,
    #[serde(flatten)]
    pub source_input: SourceInput,
    #[serde(flatten)]
    pub page: PageInput,
}
impl Explain {
    pub(super) fn selector(&self) -> anyhow::Result<&str> {
        resolve_selector_alias(self.selector.as_deref(), self.symbol.as_deref())
    }

    pub(super) fn path(&self) -> anyhow::Result<Option<&str>> {
        aliased_value(self.path.as_deref(), &[self.file_path.as_deref()], "path")
    }
}
#[expect(
    clippy::struct_excessive_bools,
    reason = "independent search flags on the MCP wire schema"
)]
#[derive(Deserialize, JsonSchema)]
/// Federated search request.
pub struct SearchSymbols {
    /// Search pattern or query (`*` lists symbols in scope).
    #[serde(default)]
    pub pattern: String,
    #[schemars(skip)]
    pub query: Option<String>,
    /// code|docs|rules|config|all.
    pub scope: Option<String>,
    /// Exact name/qualname match.
    #[serde(default)]
    pub exact: bool,
    /// Symbol kind filter.
    pub kind: Option<String>,
    /// production|test|documentation.
    pub classification: Option<SymbolClassification>,
    /// Relative path/dir scope.
    pub path: Option<String>,
    #[schemars(skip)]
    pub file_path: Option<String>,
    /// Doc component prefix (implies scope=docs).
    pub component: Option<String>,
    /// Doc frontmatter type (implies scope=docs).
    pub doc_type: Option<String>,
    /// Include doc match excerpt (implies scope=docs).
    #[serde(default)]
    pub include_excerpt: bool,
    /// Group hits by file.
    #[serde(default)]
    pub group_by_file: bool,
    /// Include doc nodes in code search.
    #[serde(default)]
    pub include_docs: bool,
    /// Include source previews.
    #[serde(default)]
    pub include_preview: bool,
    /// Include graph_pulse on top hit.
    pub include_pulse: Option<bool>,
    #[serde(flatten)]
    pub page: PageInput,
}
impl SearchSymbols {
    pub(super) fn pattern(&self) -> anyhow::Result<&str> {
        aliased_string(&self.pattern, &[self.query.as_deref()], "pattern")
    }

    pub(super) fn path(&self) -> anyhow::Result<Option<&str>> {
        aliased_value(
            self.path.as_deref(),
            &[self.file_path.as_deref(), self.component.as_deref()],
            "path",
        )
    }

    pub(super) fn resolve_scope(&self) -> anyhow::Result<CodeSearchScope> {
        match self
            .scope
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
        {
            Some(raw) => parse_search_scope(raw),
            None if self.doc_type.is_some() || self.component.is_some() || self.include_excerpt => {
                Ok(CodeSearchScope::Docs)
            }
            None => Ok(CodeSearchScope::Code),
        }
    }
}
#[derive(Deserialize, JsonSchema)]
/// Impact traversal request.
pub struct Impact {
    /// Symbol selector (one of selector or changes).
    pub selector: Option<String>,
    #[schemars(skip)]
    pub symbol: Option<String>,
    /// Git view: staged|unstaged|head.
    pub changes: Option<String>,
    /// Relative path scope.
    pub path: Option<String>,
    #[schemars(skip)]
    pub file_path: Option<String>,
    /// inbound|outbound.
    #[serde(default = "inbound")]
    pub direction: String,
    #[serde(default = "impact_depth")]
    /// Max depth.
    pub depth: u32,
    /// calls|data-flow|all.
    pub mode: Option<String>,
    /// Edge kinds filter.
    pub edge_types: Option<Vec<String>>,
    #[serde(flatten)]
    pub page: PageInput,
}
impl Impact {
    pub(super) fn selector(&self) -> anyhow::Result<Option<&str>> {
        aliased_value(
            self.selector.as_deref(),
            &[self.symbol.as_deref()],
            "selector",
        )
    }

    pub(super) fn path(&self) -> anyhow::Result<Option<&str>> {
        aliased_value(self.path.as_deref(), &[self.file_path.as_deref()], "path")
    }
}
#[derive(Deserialize, JsonSchema)]
/// Graph operation or read-only SQL query.
pub struct Query {
    /// sql|tests|prove_removal|untested|implementations|slice|unwired|duplicates|dead_tails.
    #[serde(default)]
    pub operation: String,
    /// Symbol selector (or SQL when operation=sql).
    pub selector: Option<String>,
    #[schemars(skip)]
    pub symbol: Option<String>,
    /// Read-only SELECT/WITH SQL (see acdd_guide(topic=query) for schema).
    pub sql: Option<String>,
    #[schemars(skip)]
    pub query: Option<String>,
    /// File/dir scope for untested, duplicates, dead_tails.
    pub target: Option<String>,
    /// Duplicates level: symbol|file.
    pub level: Option<String>,
    /// Min statements for duplicates.
    pub min_lines: Option<usize>,
    /// Relative path scope.
    pub path: Option<String>,
    #[schemars(skip)]
    pub file_path: Option<String>,
    /// inbound|outbound.
    pub direction: Option<String>,
    /// Include resolution coverage.
    #[serde(default)]
    pub include_coverage: bool,
    #[serde(default = "depth")]
    /// Max graph depth.
    pub depth: u32,
    #[serde(flatten)]
    pub page: PageInput,
}
impl Query {
    pub(super) fn selector(&self) -> anyhow::Result<Option<&str>> {
        aliased_value(
            self.selector.as_deref(),
            &[self.symbol.as_deref(), self.query.as_deref()],
            "selector",
        )
    }

    pub(super) fn path(&self) -> anyhow::Result<Option<&str>> {
        aliased_value(self.path.as_deref(), &[self.file_path.as_deref()], "path")
    }
}
#[derive(Deserialize, JsonSchema)]
/// Diagnostic analysis request.
pub struct Analyze {
    /// Relative file/dir target or SQL (omit for workspace).
    #[serde(default)]
    pub target: String,
    #[schemars(skip)]
    pub path: Option<String>,
    #[schemars(skip)]
    pub file_path: Option<String>,
    #[schemars(skip)]
    pub selector: Option<String>,
    /// Analysis mode.
    #[schemars(schema_with = "analyze_mode_schema")]
    pub mode: Option<String>,
    /// Destination selector for mode=path.
    pub to: Option<String>,
    /// Git base ref for diff_impact/cochange/score.
    pub base: Option<String>,
    /// Include dependency cycles.
    pub include_cycles: Option<bool>,
    /// Include stored syntax diagnostics.
    #[serde(default)]
    pub lint: bool,
    #[serde(flatten)]
    pub page: PageInput,
}
impl Analyze {
    pub(super) fn target(&self) -> anyhow::Result<&str> {
        Ok(aliased_value(
            (!self.target.is_empty()).then_some(self.target.as_str()),
            &[
                self.path.as_deref(),
                self.file_path.as_deref(),
                self.selector.as_deref(),
            ],
            "target",
        )?
        .unwrap_or(""))
    }
}
#[derive(Deserialize, JsonSchema)]
/// Structural AST search request.
pub struct Ast {
    /// AST pattern ($NAME, $$$SEQ).
    #[serde(default)]
    pub pattern: String,
    #[schemars(skip)]
    pub query: Option<String>,
    /// Language profile ID (e.g. rust, python, typescript).
    pub language: Option<String>,
    /// Relative file/dir scope.
    pub path: Option<String>,
    #[schemars(skip)]
    pub file_path: Option<String>,
    #[serde(flatten)]
    pub page: PageInput,
}
impl Ast {
    pub(super) fn pattern(&self) -> anyhow::Result<&str> {
        aliased_string(&self.pattern, &[self.query.as_deref()], "pattern")
    }

    pub(super) fn path(&self) -> anyhow::Result<Option<&str>> {
        aliased_value(self.path.as_deref(), &[self.file_path.as_deref()], "path")
    }
}
#[derive(Deserialize, JsonSchema)]
/// Markdown document retrieval request.
pub struct GetDoc {
    /// Document path or ID.
    #[serde(default)]
    pub path_or_id: String,
    #[schemars(skip)]
    pub path: Option<String>,
    #[schemars(skip)]
    pub file_path: Option<String>,
    #[schemars(skip)]
    pub doc_id: Option<String>,
    #[schemars(skip)]
    pub selector: Option<String>,
    /// Exact section title.
    pub section: Option<String>,
    /// Include ambiguous symbol candidates.
    #[serde(default)]
    pub include_candidates: bool,
    #[serde(flatten)]
    pub page: PageInput,
}
impl GetDoc {
    pub(super) fn path_or_id(&self) -> anyhow::Result<&str> {
        aliased_string(
            &self.path_or_id,
            &[
                self.path.as_deref(),
                self.file_path.as_deref(),
                self.doc_id.as_deref(),
                self.selector.as_deref(),
            ],
            "path_or_id",
        )
    }
}
#[derive(Default, Deserialize, JsonSchema)]
/// Unified lint request.
#[expect(clippy::struct_excessive_bools, reason = "independent MCP lint flags")]
pub struct Lint {
    /// Relative file, dir, or glob target.
    pub target: Option<String>,
    #[schemars(skip)]
    pub path: Option<String>,
    #[schemars(skip)]
    pub file_path: Option<String>,
    /// Categories (default: arch, syntax, docs).
    pub categories: Option<Vec<LintCategoryWire>>,
    /// Exact rule IDs.
    pub rules: Option<Vec<String>>,
    /// Min severity: warn|error.
    pub severity: Option<LintSeverityWire>,
    /// List active rules instead of running lint.
    #[serde(default)]
    pub list_rules: bool,
    /// Ignore Git baseline suppression.
    #[serde(default)]
    pub no_baseline: bool,
    /// Staged changes only.
    #[serde(default)]
    pub staged: bool,
    /// Working-tree changes only.
    #[serde(default)]
    pub changed: bool,
    /// Changes against Git ref.
    pub base: Option<String>,
    #[serde(flatten)]
    pub page: PageInput,
}
#[cfg(feature = "lint")]
impl Lint {
    pub(super) fn target(&self) -> anyhow::Result<Option<&str>> {
        aliased_value(
            self.target.as_deref(),
            &[self.path.as_deref(), self.file_path.as_deref()],
            "target",
        )
    }
}
#[derive(Deserialize, JsonSchema)]
/// Built-in guide request.
pub struct Guide {
    #[serde(default)]
    /// query|lifecycle|acdd|gates|subtasks|code|docs|ast|lint|adapter|init|validate.
    pub topic: Option<String>,
    #[serde(default)]
    /// Overwrite files when topic=init.
    pub force: bool,
    /// Worktree path/name.
    pub worktree: Option<String>,
    /// markdown or json.
    #[serde(default)]
    #[schemars(schema_with = "output_format_schema")]
    pub format: Option<OutputFormat>,
}

#[cfg(test)]
mod tests {
    use super::state::{StateInput, SubmitInput};
    use serde_json::json;

    #[test]
    fn submit_custom_evidence_is_optional_and_state_accepts_inputs_event() {
        let submit_schema = serde_json::to_value(schemars::schema_for!(SubmitInput)).unwrap();
        let required = submit_schema["required"].as_array().unwrap();
        assert!(
            !required.iter().any(|v| v == "custom_evidence"),
            "custom_evidence must not be required in SubmitInput schema: {submit_schema}"
        );

        let parsed: StateInput = serde_json::from_value(json!({
            "action": "start",
            "goal": "check inputs",
            "inputs": {"shards": ["a", "b"]},
            "event": {"kind": "push"}
        }))
        .unwrap();
        assert!(!parsed.action.is_read_only());
        assert_eq!(parsed.inputs, Some(json!({"shards": ["a", "b"]})));
        assert_eq!(parsed.event, Some(json!({"kind": "push"})));
    }
}
