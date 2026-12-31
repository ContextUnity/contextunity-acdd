//! Transport-neutral `CodeCommand` layer shared by CLI and MCP code/lint/query surfaces
//! (`INV-CODE-COMMAND-SINGLE-OWNER`).

use super::super::common::build_state_engine_config;
#[cfg(feature = "lint")]
use super::super::lint_domain::{resolve_cli_lint_diff, write_lint_allow_file, GatedCategories};
#[cfg(feature = "lint")]
use acdd_code::lint_contract::{LintCategory, LintSeverity};
#[cfg(feature = "lint")]
use acdd_code::spectrum::lint as db_lint;
use acdd_code::spectrum::traversal::{GraphQueryOptions, ImpactDirection, TraversalOptions};
use acdd_code::{reader::codemap::CodeMapReader, store::IndexError};
use acdd_core::config::Adapter;
use acdd_core::git::primary_worktree_root;
use acdd_core::response::{CoverageOptions, QueryOptions};
use acdd_core::subsystems::SubsystemId;
use serde_json::Value;
#[cfg(feature = "lint")]
use serde_json::{json, Map};
use std::path::Path;

/// Budget-exhaustion hint when `error` wraps [`IndexError::OperationInterrupted`].
pub(crate) fn budget_exhaustion_hint(error: &anyhow::Error) -> Option<String> {
    let intr = error.chain().find_map(|cause| {
        cause
            .downcast_ref::<IndexError>()
            .and_then(IndexError::operation_interrupt)
    })?;
    let header = match intr.duration {
        Some(duration) => format!(
            "Graph query exceeded the {} SQLite budget.",
            acdd_core::contracts::limits::format_budget_duration(duration)
        ),
        None => "Graph query exceeded its SQLite budget.".to_owned(),
    };
    Some(format!(
        "{header} Narrow the selector to an indexed symbol or path, reduce traversal depth, and retry; reducing the page limit alone may not reduce query work. For diagnostic totals, use code_map_analyze with target='' (cycles are omitted by default); for cycles, analyze a smaller path with include_cycles=true."
    ))
}

/// Workspace facts every [`CodeCommand`] executes against.
pub(crate) struct CodeEnv<'a> {
    pub(crate) root: &'a Path,
    pub(crate) adapter: &'a Adapter,
    pub(crate) lint: &'a acdd_code::lint_contract::ArchitectureConfig,
    pub(crate) state_db: Option<&'a Path>,
    pub(crate) code_db: Option<&'a Path>,
}

/// Generic `code_map_query` / `acdd query run` request.
pub(crate) struct CodeQuery<'a> {
    pub(crate) operation: &'a str,
    pub(crate) sql: Option<&'a str>,
    pub(crate) selector: Option<&'a str>,
    pub(crate) path: Option<&'a str>,
    pub(crate) level: Option<&'a str>,
    pub(crate) min_lines: Option<usize>,
    pub(crate) depth: u32,
    pub(crate) direction: ImpactDirection,
    pub(crate) coverage: CoverageOptions,
    pub(crate) page: &'a QueryOptions,
}

/// `code_map_impact` / `acdd query impact` request.
pub(crate) struct CodeImpact<'a> {
    pub(crate) selector: Option<&'a str>,
    pub(crate) changes: Option<&'a str>,
    pub(crate) path: Option<&'a str>,
    pub(crate) traversal: TraversalOptions<'a>,
}

/// One code-map operation, built by a transport and executed by [`CodeCommand::execute`].
pub(crate) enum CodeCommand<'a> {
    Query(CodeQuery<'a>),
    Analyze(AnalyzeDispatchInput<'a>),
    Impact(CodeImpact<'a>),
    #[cfg(feature = "lint")]
    Lint(CodeLint<'a>),
}

impl CodeCommand<'_> {
    /// Execute against `reader`, returning the payload and whether it ran as SQL or a named operation.
    pub(crate) fn execute(
        &self,
        env: &CodeEnv<'_>,
        reader: &CodeMapReader,
    ) -> anyhow::Result<(QueryMode, Value)> {
        match self {
            Self::Query(query) => query.execute(env, reader),
            Self::Impact(i) => Ok((
                QueryMode::Named,
                reader.impact_with_path_options(
                    env.root,
                    i.selector,
                    i.changes,
                    i.path,
                    &i.traversal,
                )?,
            )),
            Self::Analyze(input) => dispatch_analyze(
                reader,
                env.root,
                env.adapter,
                env.lint,
                env.state_db,
                env.code_db,
                input,
            ),
            #[cfg(feature = "lint")]
            Self::Lint(lint) => Ok((QueryMode::Named, lint.execute(env, reader)?)),
        }
    }
}

impl CodeQuery<'_> {
    fn execute(
        &self,
        env: &CodeEnv<'_>,
        reader: &CodeMapReader,
    ) -> anyhow::Result<(QueryMode, Value)> {
        let request = resolve_query_request(reader, self.operation, self.sql, self.selector)?;
        let value = if request.operation.trim() == "duplicates" {
            reader.duplicates_paged(
                request.selector,
                self.path,
                self.level,
                self.min_lines,
                self.page,
            )?
        } else {
            reader.query_with_path_options(
                request.operation,
                request.selector,
                self.path,
                &GraphQueryOptions {
                    lint: lint_if_enabled(env.adapter, env.lint),
                    depth: self.depth,
                    direction: self.direction,
                    coverage: self.coverage,
                    page: self.page,
                },
            )?
        };
        Ok((request.mode, value))
    }
}

/// Resolve the canonical [`acdd_core::path_policy::WorkspacePathPolicy`] for `root`
/// in read-only mode (never creating `state.sqlite` when absent; failing closed on unreadable
/// or corrupt existing state databases).
fn resolve_workspace_path_policy(
    root: &Path,
    adapter: &Adapter,
    state_db: Option<&Path>,
    code_db: Option<&Path>,
) -> anyhow::Result<acdd_core::path_policy::WorkspacePathPolicy> {
    let primary = primary_worktree_root(root).unwrap_or_else(|| root.to_path_buf());
    let resolved_state_db =
        acdd_core::config::resolve_effective_state_db_path(&primary, state_db, adapter);
    let engine_cfg = build_state_engine_config(primary, root, &resolved_state_db, code_db, adapter);
    acdd_state::usecases::queries::build_path_policy_readonly(
        &engine_cfg,
        &[],
        None,
        Some(&engine_cfg.worktree),
    )
    .map_err(anyhow::Error::from)
}

/// Resolved `code_map_query` / `code_map_analyze` mode; SQLite's parser decides bare text, never keywords.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum QueryMode {
    /// Read-only SQL over the code map.
    Sql,
    /// Named graph operation or analysis.
    Named,
}

/// Typed `code_map_query` / `acdd query run` request resolved once for CLI and MCP.
pub(crate) struct QueryRequest<'a> {
    pub(crate) mode: QueryMode,
    /// Effective graph operation (`"sql"` in SQL mode).
    pub(crate) operation: &'a str,
    /// Effective selector (the SQL statement in SQL mode).
    pub(crate) selector: Option<&'a str>,
}

/// Whether SQLite parses `text` as SQL (read-only or not); the index decides, never keywords.
fn parses_as_sql(reader: &acdd_code::reader::codemap::CodeMapReader, text: &str) -> bool {
    !matches!(
        reader.classify_sql(text),
        acdd_code::reader::diagnostics::SqlStatementClass::NotSql
    )
}

/// Resolve the query mode: explicit `operation="sql"` or `sql` selects SQL; otherwise bare
/// operation text (or the selector when no operation is named) is SQL only when SQLite parses it.
///
/// # Errors
///
/// Fails closed on `sql` combined with a selector, a non-`sql` operation combined with `sql`,
/// and SQL operation text combined with a separate selector.
pub(crate) fn resolve_query_request<'a>(
    reader: &acdd_code::reader::codemap::CodeMapReader,
    operation: &'a str,
    sql: Option<&'a str>,
    selector: Option<&'a str>,
) -> anyhow::Result<QueryRequest<'a>> {
    let op = operation.trim();
    anyhow::ensure!(sql.is_none() || selector.is_none(), "duplicate field `sql`");
    let sql_request = |statement| QueryRequest {
        mode: QueryMode::Sql,
        operation: "sql",
        selector: statement,
    };
    if sql.is_some() || op == "sql" {
        anyhow::ensure!(
            op.is_empty() || op == "sql",
            "operation '{op}' conflicts with sql"
        );
        return Ok(sql_request(sql.or(selector)));
    }
    if op.is_empty() {
        return Ok(match selector.filter(|text| parses_as_sql(reader, text)) {
            Some(statement) => sql_request(Some(statement)),
            None => QueryRequest {
                mode: QueryMode::Named,
                operation,
                selector,
            },
        });
    }
    if !parses_as_sql(reader, operation) {
        return Ok(QueryRequest {
            mode: QueryMode::Named,
            operation,
            selector,
        });
    }
    anyhow::ensure!(
        selector.is_none(),
        "SQL operation text conflicts with selector; pass operation='sql' with the statement as the selector"
    );
    Ok(sql_request(Some(operation)))
}

/// Shared MCP/CLI input for canonical `code_map_analyze` / `acdd query analyze` dispatch.
pub(crate) struct AnalyzeDispatchInput<'a> {
    /// Relative file/directory target or read-only SQL statement (empty for workspace scope).
    pub(crate) target: &'a str,
    /// Optional analysis mode (`summary`, `hotspots`, `boundary`, `path`, `entrypoints`, `diff_impact`, `cochange`).
    pub(crate) mode: Option<&'a str>,
    /// Optional destination selector for `mode="path"`.
    pub(crate) to: Option<&'a str>,
    /// Optional Git base ref for `mode="diff_impact"` or `mode="cochange"`.
    pub(crate) base: Option<&'a str>,
    /// Optional cycle detection flag (`mode="summary"`).
    pub(crate) include_cycles: Option<bool>,
    /// Stored syntax diagnostics only (`mode="summary"`).
    pub(crate) lint: bool,
    /// Resolved pagination and detail policy.
    pub(crate) page: &'a acdd_core::response::QueryOptions,
}

/// Canonical shared owner dispatching `code_map_analyze` and CLI `acdd query analyze`.
pub(crate) fn dispatch_analyze(
    reader: &acdd_code::reader::codemap::CodeMapReader,
    root: &Path,
    adapter: &Adapter,
    lint: &acdd_code::lint_contract::ArchitectureConfig,
    state_db: Option<&Path>,
    code_db: Option<&Path>,
    input: &AnalyzeDispatchInput<'_>,
) -> anyhow::Result<(QueryMode, serde_json::Value)> {
    use acdd_code::spectrum::analyze::{AnalyzeMode, AnalyzeRequest};
    use acdd_code::spectrum::traversal::{GraphQueryOptions, ImpactDirection};
    let mode = input
        .mode
        .map(str::parse::<AnalyzeMode>)
        .transpose()?
        .unwrap_or_default();
    #[cfg(not(feature = "lint"))]
    if input.lint {
        return Err(crate::state_bridge::lint_not_compiled().into());
    }
    #[cfg(feature = "lint")]
    if input.lint {
        anyhow::ensure!(
            mode == AnalyzeMode::Summary,
            "lint=true cannot be combined with mode='{}'",
            mode.as_str()
        );
        anyhow::ensure!(
            input.include_cycles != Some(true),
            "lint=true cannot be combined with include_cycles=true"
        );
        anyhow::ensure!(
            input.to.is_none() && input.base.is_none(),
            "lint=true cannot be combined with 'to' or 'base'"
        );
        return Ok((
            QueryMode::Named,
            reader.syntax_paged(input.target, input.page)?,
        ));
    }
    anyhow::ensure!(
        input.include_cycles != Some(true) || mode == AnalyzeMode::Summary,
        "include_cycles=true is only supported for mode='summary'"
    );
    anyhow::ensure!(
        input.to.is_none() || mode == AnalyzeMode::Path,
        "'to' is only supported for mode='path'"
    );
    anyhow::ensure!(
        input.base.is_none()
            || matches!(
                mode,
                AnalyzeMode::DiffImpact | AnalyzeMode::Cochange | AnalyzeMode::Score
            ),
        "'base' is only supported for mode='diff_impact', 'cochange', or 'score'"
    );
    if input.mode.is_none() && parses_as_sql(reader, input.target) {
        let options = GraphQueryOptions {
            lint: None,
            depth: 2,
            direction: ImpactDirection::Inbound,
            coverage: Default::default(),
            page: input.page,
        };
        let rows = reader.query_with_path_options("sql", Some(input.target), None, &options)?;
        return Ok((QueryMode::Sql, rows));
    }
    let policy = if matches!(mode, AnalyzeMode::DiffImpact | AnalyzeMode::Cochange) {
        Some(resolve_workspace_path_policy(
            root, adapter, state_db, code_db,
        )?)
    } else {
        None
    };
    if mode == AnalyzeMode::Score {
        if let Some(base_ref) = input.base {
            let summary = super::score_baseline::run_score_with_baseline(
                reader,
                root,
                lint_if_enabled(adapter, lint),
                input.target,
                base_ref,
                input.page,
            )?;
            return Ok((QueryMode::Named, summary));
        }
    }
    let summary = reader.analyze_with_mode(&AnalyzeRequest {
        mode,
        target: input.target,
        to: input.to,
        include_cycles: input.include_cycles,
        page: input.page,
        root: Some(root),
        base: input.base,
        policy: policy.as_ref(),
        lint: lint_if_enabled(adapter, lint),
    })?;
    Ok((QueryMode::Named, summary))
}

/// Lint governance forwarded to code queries; shared by CLI and MCP so both
/// surfaces omit lint zones and active rules while the lint subsystem is disabled.
pub(crate) fn lint_if_enabled<'a>(
    adapter: &Adapter,
    lint: &'a acdd_code::lint_contract::ArchitectureConfig,
) -> Option<&'a acdd_code::lint_contract::ArchitectureConfig> {
    adapter
        .modules
        .is_subsystem_enabled(SubsystemId::Lint)
        .then_some(lint)
}

/// What a lint request does; the variants are mutually exclusive.
#[cfg(feature = "lint")]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum LintAction {
    Run,
    ListRules,
    WriteAllow,
}

/// Git diff scope narrowing a lint run to changed files.
#[cfg(feature = "lint")]
#[derive(Debug, Clone, Copy, Default)]
pub(crate) struct LintDiffSelector<'a> {
    pub(crate) staged: bool,
    pub(crate) changed: bool,
    pub(crate) base: Option<&'a str>,
}

/// Transport-neutral `acdd lint` / `code_map_lint` request.
#[cfg(feature = "lint")]
pub(crate) struct CodeLint<'a> {
    pub(crate) target: Option<&'a str>,
    pub(crate) categories: Option<&'a [LintCategory]>,
    pub(crate) rule_ids: &'a [String],
    pub(crate) severity: Option<LintSeverity>,
    pub(crate) action: LintAction,
    pub(crate) no_baseline: bool,
    pub(crate) diff: LintDiffSelector<'a>,
    pub(crate) allow_file: Option<&'a Path>,
    /// Which earlier report the run may reuse (`--no-cache` refreshes it).
    pub(crate) reuse: db_lint::ReportReuse,
    pub(crate) page: &'a QueryOptions,
}

#[cfg(feature = "lint")]
impl CodeLint<'_> {
    /// Rule catalog; `reader` is optional so `--list-rules` works without an index.
    pub(crate) fn catalog(
        &self,
        env: &CodeEnv<'_>,
        reader: Option<&CodeMapReader>,
    ) -> anyhow::Result<Value> {
        anyhow::ensure!(
            !self.no_baseline,
            "no_baseline cannot be combined with list_rules"
        );
        let gated = GatedCategories::resolve(&env.adapter.modules, self.categories)?;
        let catalog = db_lint::rule_catalog(
            reader,
            Some(env.lint),
            gated.categories.as_deref(),
            trimmed_rule_ids(self.rule_ids).as_deref(),
            self.severity,
        )?;
        let mut catalog = serde_json::to_value(&catalog)?;
        gated.annotate(&mut catalog);
        Ok(catalog)
    }

    /// Run lint (or list rules) against an admitted `reader`.
    pub(crate) fn execute(
        &self,
        env: &CodeEnv<'_>,
        reader: &CodeMapReader,
    ) -> anyhow::Result<Value> {
        if self.action == LintAction::ListRules {
            return self.catalog(env, Some(reader));
        }
        let gated = GatedCategories::resolve(&env.adapter.modules, self.categories)?;
        let diff_scope = resolve_cli_lint_diff(
            env.root,
            self.diff.staged,
            self.diff.changed,
            self.diff.base,
        )?;
        if diff_scope
            .as_ref()
            .is_some_and(|(paths, _)| paths.is_empty())
        {
            return Ok(self.empty_report(&gated));
        }
        let rule_ids = trimmed_rule_ids(self.rule_ids);
        let request = db_lint::LintRequest {
            target: self.target.map(str::trim).filter(|t| !t.is_empty()),
            paths: diff_scope.as_ref().map(|(paths, _)| paths.as_slice()),
            categories: gated.categories.as_deref(),
            rule_ids: rule_ids.as_deref(),
            minimum_severity: self.severity,
            architecture: Some(env.lint),
            workspace_root: Some(env.root),
            page: self.page,
        };
        let diff = db_lint::LintDiffContext {
            diff_paths: diff_scope
                .as_ref()
                .map_or(&[][..], |(paths, _)| paths.as_slice()),
            baseline_ref: diff_scope.as_ref().and_then(|(_, base)| base.as_deref()),
            custom_allow_path: self.allow_file,
            no_baseline: self.no_baseline,
            staged: self.diff.staged,
            ..Default::default()
        };
        let report = reader.lint_report(&request, Some(&diff), self.reuse)?;
        if self.action != LintAction::WriteAllow {
            let mut page = report.page(&request, Some(&diff))?;
            gated.annotate(&mut page);
            return Ok(page);
        }
        let (rel_path, norm) =
            db_lint::allow::resolve_confined_allow_rel(env.root, self.allow_file)?;
        let all_violations = report.violations_json()?;
        let previous = db_lint::allow::load_allow_file(env.root, self.allow_file)?;
        let allow_obj =
            db_lint::allow::allow_file_from_violation_values(&all_violations, previous.as_ref());
        write_lint_allow_file(env.root, &rel_path, &allow_obj)?;
        let mut response = report.page(&request, Some(&diff))?;
        gated.annotate(&mut response);
        response["allow_baseline"] =
            json!({ "path": norm, "entries": allow_obj.entries.len(), "written": true });
        Ok(response)
    }

    /// Report for a diff scope that touches no files: nothing to lint.
    fn empty_report(&self, gated: &GatedCategories) -> Value {
        let categories = gated
            .categories
            .as_deref()
            .unwrap_or(&LintCategory::DEFAULT_VERIFY);
        let minimum = self.severity.unwrap_or(LintSeverity::Warn);
        let by_category: Map<String, Value> = categories
            .iter()
            .map(|c| (c.as_str().to_owned(), json!(0)))
            .collect();
        let mut empty = json!({
            "mode": "lint",
            "target": self.target.map(str::trim).unwrap_or(""),
            "categories": categories.iter().map(|c| c.as_str()).collect::<Vec<_>>(),
            "minimum_severity": minimum.as_str(),
            "summary": { "total": 0, "errors": 0, "warnings": 0, "rules_evaluated": 0, "by_category": Value::Object(by_category) },
            "items": [], "total": 0, "offset": 0, "limit": self.page.limit, "has_more": false, "next_offset": null, "generation": "",
        });
        gated.annotate(&mut empty);
        empty
    }
}

/// Trim rule-id filters and drop blanks; `None` when no filter remains.
#[cfg(feature = "lint")]
pub(crate) fn trimmed_rule_ids(rules: &[String]) -> Option<Vec<String>> {
    let ids: Vec<String> = rules
        .iter()
        .map(|rule| rule.trim().to_owned())
        .filter(|rule| !rule.is_empty())
        .collect();
    (!ids.is_empty()).then_some(ids)
}
