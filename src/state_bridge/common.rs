//! Shared leaf constants, path/adapter resolution, SQLite read helpers, and state execution helpers for `state_bridge`.

use acdd_core::config::Adapter;
use acdd_core::errors::{AcddError, ErrorCode};
use acdd_core::git::primary_worktree_root;
use acdd_core::ports::{CompositeDomainProvider, DomainActionResult, DomainProvider};
use acdd_core::subsystems::SubsystemId;
use acdd_state::usecases::{StateEngineConfig, StateQuery, StateQueryEngine, StateQueryOutput};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;

/// Explicit CLI/MCP invocation settings replacing legacy `acdd_tasks::tasks::configuration::InvocationSettings`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct InvocationSettings {
    /// Primary workspace root.
    pub root: PathBuf,
    /// Explicit `--config` / `acdd.yaml` path override.
    pub config: Option<PathBuf>,
    /// Explicit `--workflow` override.
    pub workflow: Option<PathBuf>,
    /// Explicit `--state-db` override.
    pub state_db: Option<PathBuf>,
    /// Resolved `code-map.sqlite` path.
    pub code_db: PathBuf,
}

/// Mandatory instruction banner emitted in `paths.instructions` to direct workers to scoped `AGENTS.md` files.
pub(super) const DOCS_INSTRUCTIONS_DIRECTIVE: &str =
    "MANDATORY: read repository rules for respective scope.";
/// Maximum fallback invariants returned when `code-map.sqlite` has no scope-matched `governs` edges or `admitted_scope` is empty.
pub(super) const DOCS_INVARIANT_FALLBACK_ITEM_LIMIT: usize = 8;
/// Maximum rule summary characters kept per entry in `docs.invariants` so full rules stay readable without mid-word clipping.
pub(super) const DOCS_INVARIANT_MAX_RULE_CHARS: usize = 400;
/// Maximum declarations per file below which private helpers remain visible alongside public symbols in `code.symbols`.
pub(super) const CODE_SYMBOLS_SMALL_FILE_PRIVATE_THRESHOLD: usize = 5;
/// Maximum scoped symbol entries retained in `code.symbols` after per-file round-robin ranking.
pub(super) const CODE_SYMBOLS_MAX_ITEMS: usize = 20;
/// Maximum single-line signature character length kept per entry in `code.symbols`.
pub(super) const CODE_SYMBOLS_MAX_SIG_CHARS: usize = 120;
/// Maximum scoped files queried against the indexed test graph when building `code.tests`.
pub(super) const CODE_TESTS_LENS_SCOPED_FILE_LIMIT: usize = 10;
/// Maximum inbound test entries fetched per scoped file from the indexed test graph in `code.tests`.
pub(super) const CODE_TESTS_LENS_PAGE_SIZE: usize = 25;
/// Maximum inbound graph test entries retained per scoped file before interleaving sibling files in `code.tests`.
pub(super) const CODE_TESTS_PER_FILE_GRAPH_LIMIT: usize = 8;
/// Maximum total unique-path test entries retained in `code.tests` per claim context.
pub(super) const CODE_TESTS_MAX_ITEMS: usize = 8;
/// Maximum external-caller symbol entries (and callers per entry) retained in `code.external_callers` per claim context.
pub(super) const CODE_EXTERNAL_CALLERS_MAX_ITEMS: usize = 5;
/// Maximum candidate call edges rendered in `code.seam` reachability failure diagnostics.
pub(super) const CODE_SEAM_DIAGNOSTIC_EDGE_LIMIT: usize = 10;

/// Collapse whitespace into a single line and truncate cleanly at a UTF-8 word boundary within `max_chars`.
pub(super) fn truncate_single_line(text: &str, max_chars: usize) -> String {
    let collapsed = text.split_whitespace().collect::<Vec<_>>().join(" ");
    let mut chars = collapsed.chars();
    let prefix: String = chars.by_ref().take(max_chars).collect();
    if chars.next().is_some() {
        let trimmed = prefix
            .rfind(char::is_whitespace)
            .filter(|&idx| idx * 2 >= prefix.len())
            .map_or(prefix.as_str(), |idx| prefix[..idx].trim_end());
        format!("{trimmed}...")
    } else {
        prefix
    }
}

/// Construct a [`CompositeDomainProvider`] applying `config.modules` enablement flags to `providers`.
pub(super) fn build_composite_providers(
    config: &Adapter,
    providers: Vec<Arc<dyn DomainProvider>>,
    budget_spans: Option<Arc<dyn acdd_core::ports::BudgetSpansProvider>>,
) -> Result<Arc<CompositeDomainProvider>, AcddError> {
    let mut flags = BTreeMap::new();
    for provider in &providers {
        let id = provider.domain_id();
        flags.insert(id.to_owned(), config.modules.is_provider_enabled(id));
    }
    let composite = CompositeDomainProvider::with_module_flags(providers, flags)?
        .with_budget_spans(budget_spans);
    Ok(Arc::new(composite))
}

/// Resolve the effective `state.sqlite` path for `root`, falling back to the loaded worktree
/// `config.state_db` only when a secondary worktree's primary checkout fails with
/// `WorkflowSchemaInvalid` due to cross-branch `acdd.yaml` schema drift.
pub(crate) fn resolve_effective_state_db_with_fallback(
    root: &Path,
    state_db: Option<&Path>,
    config: &Adapter,
) -> Result<PathBuf, AcddError> {
    let primary = primary_worktree_root(root).unwrap_or_else(|| root.to_path_buf());
    if let Some(path) = acdd_core::config::resolve_custom_db_path(&primary, state_db) {
        return Ok(path);
    }
    match acdd_state::usecases::deps::try_resolve_effective_state_db(root, None) {
        Ok(path) => Ok(path),
        Err(err) if err.code == ErrorCode::WorkflowSchemaInvalid => {
            let root_canon = acdd_core::fs::path_identity::canonicalize_macos_var(root);
            let primary_canon = acdd_core::fs::path_identity::canonicalize_macos_var(&primary);
            if primary_canon != root_canon {
                Ok(acdd_core::config::resolve_effective_state_db_path(
                    &primary, None, config,
                ))
            } else {
                Err(err)
            }
        }
        Err(err) => Err(err),
    }
}

/// Construct a [`StateEngineConfig`] from workspace root, active worktree, optional `--state-db` / `--db` overrides, and [`Adapter`].
pub(crate) fn state_engine_config(
    root: &Path,
    worktree: &Path,
    state_db: Option<&Path>,
    code_db: Option<&Path>,
    config: &Adapter,
) -> Result<StateEngineConfig, AcddError> {
    let primary = primary_worktree_root(root).unwrap_or_else(|| root.to_path_buf());
    let default_state_db = primary.join(".acdd/state.sqlite");
    let configured = resolve_effective_state_db_with_fallback(root, state_db, config)?;
    let state_db_override = (configured != default_state_db).then_some(configured);
    let linked_workspaces = config
        .linked_workspaces
        .iter()
        .map(|lw| (lw.name.clone(), lw.path.clone()))
        .collect();
    let code_db_path = (config.modules.is_subsystem_enabled(SubsystemId::Code)
        || config.modules.is_subsystem_enabled(SubsystemId::Docs))
    .then(|| acdd_core::config::resolve_code_db_path(&primary, code_db));
    let allowed_binary_extensions = config.limits.normalized_allowed_binary_extensions()?;
    Ok(StateEngineConfig {
        workspace_root: primary,
        worktree: worktree.to_path_buf(),
        state_db_override,
        code_db_path,
        spec_collections: config.specs.clone(),
        workflows_dirs: config.workflows_dirs.clone(),
        linked_workspaces,
        modules: config.modules.clone(),
        response_policy: config.response.clone(),
        retain_traces: config.retain_traces,
        max_snapshot_file_bytes: config.limits.max_snapshot_file_bytes,
        allowed_binary_extensions,
        claim_envelope_budget: None,
    })
}

pub(crate) fn unsupported_domain_action(
    domain: &str,
    action: &str,
) -> anyhow::Result<DomainActionResult> {
    Err(AcddError::new(
        ErrorCode::DomainCapabilityUnavailable,
        format!("{domain} domain does not expose action '{action}'"),
    )
    .into())
}

/// Execute a read-only [`StateQuery`] against the workspace state query engine (`SQLITE_OPEN_READ_ONLY`)
/// using caller-supplied [`CompositeDomainProvider`] and optional `--state-db` / `--db` overrides.
pub(crate) fn execute_state_query(
    root: &Path,
    worktree: &Path,
    state_db: Option<&Path>,
    code_db: Option<&Path>,
    config: &Adapter,
    providers: Arc<CompositeDomainProvider>,
    query: StateQuery,
) -> Result<StateQueryOutput, AcddError> {
    let engine_cfg = state_engine_config(root, worktree, state_db, code_db, config)?;
    let engine = StateQueryEngine::open_read_only(engine_cfg, providers)?;
    engine.query(query)
}

#[cfg(test)]
#[test]
fn budget_items_packs_ordered_candidates_within_budget() {
    use acdd_core::format::json::estimate_json_bytes;
    use acdd_state::context::budget::pack_json_lens;
    use serde_json::{json, Value};

    let scored_of = |items: Vec<Value>| -> Vec<(u64, Value)> {
        let total = items.len();
        items
            .into_iter()
            .enumerate()
            .map(|(index, item)| (u64::try_from(total - index).unwrap_or(u64::MAX), item))
            .collect()
    };
    let budget_scored_items = |kind: &str, items: Vec<(u64, Value)>, max_bytes: usize| {
        pack_json_lens([("kind", json!(kind))], items.into_iter(), max_bytes).0
    };
    let items = vec![json!("a".repeat(100)), json!("é"), json!("b")];
    let expected = json!({"kind":"symbols", "items":["é", "b"], "total":3, "truncated":true});
    let budget = estimate_json_bytes(&expected);
    let result = budget_scored_items("symbols", scored_of(items), budget);
    assert_eq!(result, expected);
    assert_eq!(estimate_json_bytes(&result), budget);
    let complete = json!({"kind":"symbols", "items":["b", "c"], "total":2, "truncated":false});
    let complete_size = estimate_json_bytes(&complete);
    for (budget, expected) in [
        (complete_size, complete),
        (
            complete_size - 1,
            json!({"kind":"symbols", "items":["b"], "total":2, "truncated":true}),
        ),
    ] {
        assert_eq!(
            budget_scored_items("symbols", scored_of(vec![json!("b"), json!("c")]), budget),
            expected
        );
    }
    let scored = budget_scored_items(
        "symbols",
        vec![
            (10, json!("low-value-wide")),
            (500, json!("hi-1")),
            (500, json!("hi-2")),
        ],
        estimate_json_bytes(
            &json!({"kind":"symbols","items":["hi-1","hi-2"],"total":3,"truncated":true}),
        ),
    );
    assert_eq!(scored["items"], json!(["hi-1", "hi-2"]));
    assert_eq!(scored["truncated"], true);
    let empty = budget_scored_items("symbols", scored_of(vec![json!("oversized")]), 0);
    assert_eq!(empty["items"], json!([]));
    assert_eq!(empty["truncated"], true);
}

pub(super) fn build_state_engine_config(
    primary: PathBuf,
    root: &Path,
    state_db: &Path,
    code_db: Option<&Path>,
    adapter: &Adapter,
) -> StateEngineConfig {
    let default_state_db = primary.join(".acdd/state.sqlite");
    let state_db_override = (state_db != default_state_db).then(|| state_db.to_path_buf());
    let code_db_path = (adapter.modules.is_subsystem_enabled(SubsystemId::Code)
        || adapter.modules.is_subsystem_enabled(SubsystemId::Docs))
    .then(|| acdd_core::config::resolve_code_db_path(&primary, code_db));
    StateEngineConfig {
        workspace_root: primary,
        worktree: root.to_path_buf(),
        state_db_override,
        code_db_path,
        spec_collections: adapter.specs.clone(),
        workflows_dirs: adapter.workflows_dirs.clone(),
        linked_workspaces: adapter
            .linked_workspaces
            .iter()
            .map(|lw| (lw.name.clone(), lw.path.clone()))
            .collect(),
        modules: adapter.modules.clone(),
        response_policy: adapter.response.clone(),
        retain_traces: adapter.retain_traces,
        max_snapshot_file_bytes: adapter.limits.max_snapshot_file_bytes,
        allowed_binary_extensions: adapter // allow-discard: invalid extensions already rejected by adapter load
            .limits
            .normalized_allowed_binary_extensions()
            .ok()
            .flatten(),
        claim_envelope_budget: None,
    }
}
