//! Host bridge wiring `acdd-core`, `acdd-index`, and `acdd-state`.

pub(crate) mod code_domain;
mod common;
mod diff_paths;
pub(crate) mod docs_domain;
#[cfg(feature = "lint")]
pub(crate) mod lint_domain;
mod overview;
pub mod services;
pub(crate) mod spec_collection;
pub(crate) mod spec_domain;
mod specs_digest;
mod worktree_db;
mod worktree_scope;

#[cfg(test)]
pub(crate) use common::state_engine_config;
pub use common::InvocationSettings;
pub(crate) use overview::overview;
#[cfg(not(feature = "lint"))]
pub(crate) use services::lint_not_compiled;
pub use services::{
    active_node_context, build_domain_providers, compiled_subsystems, lint_if_enabled,
    WorkspaceServices,
};
pub(crate) use worktree_db::open_strict_readonly_code_snapshot;

use acdd_core::config::Adapter;
use acdd_core::errors::{AcddError, ErrorCode};
use acdd_core::git::primary_worktree_root;
use acdd_core::platform::telemetry::WorktreeSpanContext;
use acdd_core::subsystems::SubsystemId;
use acdd_index::lint_config::LintConfig;
use acdd_state::types::NodeStatus;
use std::path::Path;

/// Inputs for resolving the target checkout directory and optional active run for `acdd exec`.
#[derive(Debug, Clone)]
pub struct ExecResolveInput<'a> {
    /// Explicit `-C` / `--root` passed on the CLI (`ValueSource::CommandLine`).
    pub explicit_cli_root: Option<&'a Path>,
    /// Ambient `ACDD_WORKSPACE_ROOT` environment value when `--root`/`-C` was not passed on CLI.
    pub env_workspace_root: Option<&'a Path>,
    /// Ambient `ACDD_WORKTREE` fallback when `--root`/`-C` and `ACDD_WORKSPACE_ROOT` are absent.
    pub env_worktree: Option<&'a Path>,
    /// Optional global `--config` / `ACDD_CONFIG` override.
    pub explicit_config: Option<&'a Path>,
    /// Optional global `--state-db` / `ACDD_STATE_DB` override.
    pub explicit_state_db: Option<&'a Path>,
    /// Optional `--worker <id>` claim selector.
    pub worker: Option<&'a str>,
    /// Optional `--run <id|name>` (or `ACDD_RUN`) selector.
    pub run_selector: Option<&'a str>,
    /// Whether `--run` came from the CLI rather than `ACDD_RUN`.
    pub run_from_cli: bool,
    /// Process current working directory.
    pub cwd: &'a Path,
}

/// Resolved target checkout directory and optional bound active run for `acdd exec`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ExecTarget {
    /// Canonical checkout directory in which to execute the child command.
    pub worktree: std::path::PathBuf,
    /// Active `run_id` bound to the resolved target, if any.
    pub run_id: Option<acdd_core::contracts::ids::RunId>,
}

fn canonical_existing_dir(path: &Path) -> Result<std::path::PathBuf, AcddError> {
    let canon = path.canonicalize().map_err(|err| {
        AcddError::new(
            ErrorCode::ExternalGitDrift,
            format!("checkout path '{}' is unavailable: {err}", path.display()),
        )
    })?;
    let canon = acdd_core::fs::path_identity::canonicalize_macos_var(&canon);
    if !canon.is_dir() {
        return Err(AcddError::new(
            ErrorCode::ExternalGitDrift,
            format!("checkout path '{}' is not a directory", canon.display()),
        ));
    }
    Ok(canon)
}

fn load_exec_adapter(root: &Path, explicit_config: Option<&Path>) -> Result<Adapter, AcddError> {
    let config_path = explicit_config.map(|cfg| {
        if cfg.is_absolute() {
            cfg.to_path_buf()
        } else {
            root.join(cfg)
        }
    });
    acdd_core::config::load_adapter(root, config_path.as_deref())
}

fn resolve_exec_state_db(
    primary: &Path,
    root: &Path,
    explicit_state_db: Option<&Path>,
    adapter: &Adapter,
) -> Result<std::path::PathBuf, AcddError> {
    if let Some(path) = explicit_state_db {
        let resolved = if path.is_absolute() {
            path.to_path_buf()
        } else {
            root.join(path)
        };
        return Ok(acdd_core::config::resolve_effective_state_db_path(
            primary,
            Some(&resolved),
            adapter,
        ));
    }
    if primary == root {
        return Ok(acdd_core::config::resolve_effective_state_db_path(
            primary, None, adapter,
        ));
    }
    common::resolve_effective_state_db_with_fallback(root, None, adapter)
}

fn resolve_exec_checkout_target(
    checkout: std::path::PathBuf,
    primary: std::path::PathBuf,
    explicit_config: Option<&Path>,
    explicit_state_db: Option<&Path>,
) -> Result<ExecTarget, AcddError> {
    let adapter_root = if explicit_config.is_some()
        || checkout.join(acdd_core::config::ACDD_CONFIG_FILE).is_file()
    {
        &checkout
    } else {
        &primary
    };
    let adapter = load_exec_adapter(adapter_root, explicit_config)?;
    let run_id = if adapter.modules.is_subsystem_enabled(SubsystemId::State) {
        let state_db = resolve_exec_state_db(&primary, &checkout, explicit_state_db, &adapter)?;
        acdd_state::usecases::queries::resolve_active_run_for_worktree_readonly(
            &state_db, &checkout,
        )?
        .map(|run| run.run_id)
    } else {
        None
    };
    Ok(ExecTarget {
        worktree: checkout,
        run_id,
    })
}

fn resolve_exec_run_target(
    run: &acdd_state::types::RunRecord,
    primary: &Path,
) -> Result<ExecTarget, AcddError> {
    let raw_wt = run.worktree.as_deref().map(Path::new).unwrap_or(primary);
    let worktree = canonical_existing_dir(raw_wt)?;
    Ok(ExecTarget {
        worktree,
        run_id: Some(run.run_id.clone()),
    })
}

fn resolve_exec_worker_target(
    state_db: &Path,
    primary: &Path,
    raw_worker: &str,
) -> Result<ExecTarget, AcddError> {
    let worker_id = acdd_core::contracts::ids::WorkerId::new(raw_worker)?;
    let claims =
        acdd_state::usecases::queries::active_worker_claims_readonly(state_db, &worker_id)?;
    match claims.len() {
        0 => Err(AcddError::new(
            ErrorCode::RunSelectorAmbiguous,
            format!("no active in_progress gate found claimed by worker '{worker_id}'"),
        )
        .with_hint("pass -C <worktree>, --run <run_id|run_name>, or claim a gate first")),
        1 => {
            let claim = claims.into_iter().next().expect("checked len == 1");
            let raw_wt = claim.worktree.as_deref().map(Path::new).unwrap_or(primary);
            Ok(ExecTarget {
                worktree: canonical_existing_dir(raw_wt)?,
                run_id: Some(claim.run_id),
            })
        }
        _ => {
            let candidates: Vec<String> = claims
                .iter()
                .map(|c| {
                    let wt = c
                        .worktree
                        .as_deref()
                        .map(|w| acdd_core::fs::path_identity::canonicalize_macos_var(Path::new(w)))
                        .unwrap_or_else(|| primary.to_path_buf());
                    format!("{}:{} -> {}", c.run_id, c.node_id, wt.display())
                })
                .collect();
            Err(AcddError::new(
                ErrorCode::RunSelectorAmbiguous,
                format!(
                    "worker '{worker_id}' has {} active in_progress claims: {}",
                    claims.len(),
                    candidates.join(", ")
                ),
            )
            .with_hint("pass -C <worktree> or --run <run_id|run_name> to disambiguate"))
        }
    }
}

/// Read-only resolution of the target worktree and active `run_id` for `acdd exec`
/// without creating `.acdd/state.sqlite` or opening it read-write.
pub fn resolve_exec_target(input: &ExecResolveInput<'_>) -> Result<ExecTarget, AcddError> {
    if let Some(raw_root) = input.explicit_cli_root {
        let checkout = canonical_existing_dir(raw_root)?;
        let primary = acdd_state::usecases::lifecycle::resolve_repo_layout_optional(&checkout)?
            .map(|l| l.primary_worktree)
            .unwrap_or_else(|| checkout.clone());
        return resolve_exec_checkout_target(
            checkout,
            primary,
            input.explicit_config,
            input.explicit_state_db,
        );
    }

    let cwd_canon = canonical_existing_dir(input.cwd)?;
    if let Some(layout) = acdd_state::usecases::lifecycle::resolve_repo_layout_optional(&cwd_canon)?
    {
        if layout.target_worktree != layout.primary_worktree {
            return resolve_exec_checkout_target(
                layout.target_worktree,
                layout.primary_worktree,
                input.explicit_config,
                input.explicit_state_db,
            );
        }
    }

    if input.env_workspace_root.is_none() && input.worker.is_none() && !input.run_from_cli {
        if let Some(env_wt) = input.env_worktree {
            let wt_canon = canonical_existing_dir(env_wt)?;
            if let Some(layout) =
                acdd_state::usecases::lifecycle::resolve_repo_layout_optional(&wt_canon)?
            {
                if layout.target_worktree != layout.primary_worktree {
                    return resolve_exec_checkout_target(
                        layout.target_worktree,
                        layout.primary_worktree,
                        input.explicit_config,
                        input.explicit_state_db,
                    );
                }
            }
        }
    }

    let anchor_raw = input
        .env_workspace_root
        .or(input.env_worktree)
        .unwrap_or(cwd_canon.as_path());
    let anchor = canonical_existing_dir(anchor_raw)?;
    let primary = acdd_state::usecases::lifecycle::resolve_repo_layout_optional(&anchor)?
        .map(|l| l.primary_worktree)
        .unwrap_or_else(|| anchor.clone());
    let adapter = load_exec_adapter(&primary, input.explicit_config)?;
    if !adapter.modules.is_subsystem_enabled(SubsystemId::State) {
        return Err(AcddError::new(
            ErrorCode::FeatureDisabled,
            "state subsystem is disabled in modules:",
        ));
    }
    let state_db = resolve_exec_state_db(&primary, &anchor, input.explicit_state_db, &adapter)?;
    let engine_cfg =
        services::build_state_engine_config(primary.clone(), &primary, &state_db, None, &adapter);

    if let Some(raw_worker) = input.worker {
        return resolve_exec_worker_target(&state_db, &primary, raw_worker);
    }

    if let Some(run_sel) = input.run_selector {
        let run = acdd_state::usecases::queries::resolve_active_run_readonly(&engine_cfg, run_sel)?;
        return resolve_exec_run_target(&run, &primary);
    }

    let active_runs = acdd_state::usecases::queries::list_active_runs_readonly(&state_db)?;
    match active_runs.len() {
        0 => Err(AcddError::new(
            ErrorCode::RunSelectorAmbiguous,
            "no active run found for this workspace",
        )
        .with_hint(
            "pass -C <worktree>, --run <run_id|run_name>, --worker <id>, or start a run with 'acdd start'",
        )),
        1 => {
            let run = active_runs.into_iter().next().expect("checked len == 1");
            resolve_exec_run_target(&run, &primary)
        }
        _ => {
            let candidates: Vec<String> = active_runs
                .iter()
                .map(|r| {
                    format!(
                        "{} ({}) -> {}",
                        r.run_id,
                        r.run_name,
                        r.worktree.as_deref().unwrap_or("<in_place>")
                    )
                })
                .collect();
            Err(AcddError::new(
                ErrorCode::RunSelectorAmbiguous,
                format!(
                    "{} active runs exist; target is ambiguous: {}",
                    active_runs.len(),
                    candidates.join(", ")
                ),
            )
            .with_hint("pass -C <worktree>, --run <run_id|run_name>, or --worker <id>"))
        }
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
    let engine_cfg =
        services::build_state_engine_config(primary, root, &resolved_state_db, code_db, adapter);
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
fn parses_as_sql(reader: &acdd_index::db::CodeMapReader, text: &str) -> bool {
    !matches!(
        reader.classify_sql(text),
        acdd_index::db::reader::SqlStatementClass::NotSql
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
    reader: &acdd_index::db::CodeMapReader,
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
    reader: &acdd_index::db::CodeMapReader,
    root: &Path,
    adapter: &Adapter,
    lint: &LintConfig,
    state_db: Option<&Path>,
    code_db: Option<&Path>,
    input: &AnalyzeDispatchInput<'_>,
) -> anyhow::Result<(QueryMode, serde_json::Value)> {
    use acdd_index::db::analyze::{AnalyzeMode, AnalyzeRequest};
    use acdd_index::db::traversal::{GraphQueryOptions, ImpactDirection};
    let mode = input
        .mode
        .map(str::parse::<AnalyzeMode>)
        .transpose()?
        .unwrap_or_default();
    #[cfg(not(feature = "lint"))]
    if input.lint {
        return Err(lint_not_compiled().into());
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
        input.base.is_none() || matches!(mode, AnalyzeMode::DiffImpact | AnalyzeMode::Cochange),
        "'base' is only supported for mode='diff_impact' or 'cochange'"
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

/// Resolve the active W3C span context (`trace_id`, `span_id`) for `worktree` in read-only mode,
/// honoring an optional explicit `--state-db` override.
pub fn resolve_worktree_span_context(
    root: &Path,
    worktree: &Path,
    state_db: Option<&Path>,
    config: &Adapter,
) -> Result<Option<WorktreeSpanContext>, AcddError> {
    if !config.modules.is_subsystem_enabled(SubsystemId::State) {
        return Err(AcddError::new(
            ErrorCode::FeatureDisabled,
            "state subsystem is disabled in modules:",
        ));
    }
    let resolved_state_db =
        common::resolve_effective_state_db_with_fallback(root, state_db, config)?;
    let resolved =
        services::resolve_worktree_active_run_node(&resolved_state_db, worktree, &|n| {
            n.status == NodeStatus::InProgress && n.active_span_id.is_some()
        })?;
    Ok(resolved.and_then(|(run, _, node)| {
        node.active_span_id
            .as_ref()
            .map(|span_id| WorktreeSpanContext {
                run_id: run.run_id.clone(),
                node_id: node.node_id.clone(),
                trace_id: run.trace_id.clone(),
                span_id: span_id.clone(),
            })
    }))
}
