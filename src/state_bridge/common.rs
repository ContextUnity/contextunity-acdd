//! Shared leaf constants, path/adapter resolution, SQLite read helpers, and state execution helpers for `state_bridge`.

use acdd_core::config::{Adapter, SpecConfig, ACDD_CONFIG_FILE};
use acdd_core::errors::{AcddError, ErrorCode};
use acdd_core::format::sha256_hex;
use acdd_core::fs::checked_child;
use acdd_core::git::{git_command, git_common_dir, primary_worktree_root};
use acdd_core::path_policy::{
    expand_glob_braces, glob_matches, normalize_rel_path, scopes_overlap, WorkspacePathPolicy,
};
use acdd_core::ports::{
    CompositeDomainProvider, DomainActionResult, DomainCheckReq, DomainProvider,
};
use acdd_core::subsystems::SubsystemId;
use acdd_index::db::{CodeMapReader, LockedCodeMapSession};
use acdd_index::scanner::{nested_files_ignoring, skips_rel_path, WalkOptions};
use acdd_spec::SpecStatus;
use acdd_state::context::budget::pack_json_lens;
use acdd_state::usecases::{
    StateCommand, StateCommandOutput, StateEngine, StateEngineConfig, StateQuery, StateQueryEngine,
    StateQueryOutput,
};
use serde_json::{json, Value};
use std::collections::{BTreeMap, BTreeSet};
use std::fs;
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
        let enabled = if id == SubsystemId::Code.as_str()
            || id == SubsystemId::Docs.as_str()
            || id == SubsystemId::Spec.as_str()
        {
            config.modules.is_enabled(id)
        } else {
            config.modules.is_domain_enabled(id)
        };
        flags.insert(id.to_owned(), enabled);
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
            let root_canon = acdd_core::fs::canonicalize_macos_var(root);
            let primary_canon = acdd_core::fs::canonicalize_macos_var(&primary);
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

#[allow(clippy::too_many_arguments)]
pub(crate) fn execute_state_command_with_budget(
    root: &Path,
    worktree: &Path,
    state_db: Option<&Path>,
    code_db: Option<&Path>,
    config: &Adapter,
    providers: Arc<CompositeDomainProvider>,
    cmd: StateCommand,
    explicit_config: bool,
    claim_envelope_budget: Option<acdd_state::usecases::ClaimEnvelopeBudget>,
) -> Result<StateCommandOutput, AcddError> {
    if let StateCommand::Snapshot(req) = &cmd {
        acdd_core::fs::check_git_entry_no_symlinks(root)
            .map_err(|e| AcddError::new(ErrorCode::ExternalGitDrift, e.to_string()))?;
        let wt = req.worktree.as_deref().unwrap_or(worktree);
        acdd_core::fs::check_git_entry_no_symlinks(wt)
            .map_err(|e| AcddError::new(ErrorCode::ExternalGitDrift, e.to_string()))?;
    }
    let mut engine_cfg = state_engine_config(root, worktree, state_db, code_db, config)?;
    engine_cfg.claim_envelope_budget = claim_envelope_budget;
    if let StateCommand::Snapshot(req) = cmd {
        return acdd_state::usecases::execute_snapshot_readonly(&engine_cfg, req);
    }
    let engine = StateEngine::open(engine_cfg, providers)?;
    if explicit_config {
        engine.execute_with_source_config(cmd, config)
    } else {
        engine.execute(cmd)
    }
}

/// Execute a read-only [`StateQuery`] against the workspace state query engine (`SQLITE_OPEN_READ_ONLY`)
/// using caller-supplied [`CompositeDomainProvider`] and optional `--state-db` / `--db` overrides.
pub fn execute_state_query(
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

/// Resolve the configured [`acdd_state::workflow::ProofDef`] for a gate node (`SQLITE_OPEN_READ_ONLY`).
pub(crate) fn resolve_gate_proof(
    root: &Path,
    worktree: &Path,
    state_db: Option<&Path>,
    code_db: Option<&Path>,
    config: &Adapter,
    run: Option<&str>,
    node: &str,
) -> Result<acdd_state::workflow::ProofDef, AcddError> {
    let engine_cfg = state_engine_config(root, worktree, state_db, code_db, config)?;
    let engine =
        StateQueryEngine::open_read_only(engine_cfg, Arc::new(CompositeDomainProvider::default()))?;
    engine.resolve_gate_proof(run, node)
}

pub(super) fn worktree_code_db_candidate(
    root: &Path,
    worktree: &Path,
    code_db: Option<&Path>,
) -> (PathBuf, PathBuf) {
    let primary = primary_worktree_root(worktree)
        .or_else(|| primary_worktree_root(root))
        .unwrap_or_else(|| root.to_path_buf());
    let wt_override: Option<PathBuf> = code_db.filter(|p| p.is_absolute()).and_then(|p| {
        let canon = acdd_core::fs::canonicalize_macos_var(p);
        canon
            .strip_prefix(acdd_core::fs::canonicalize_macos_var(worktree))
            .or_else(|_| canon.strip_prefix(acdd_core::fs::canonicalize_macos_var(&primary)))
            .or_else(|_| canon.strip_prefix(acdd_core::fs::canonicalize_macos_var(root)))
            .ok()
            .map(Path::to_path_buf)
    });
    let primary_override: Option<PathBuf> = code_db.filter(|p| p.is_absolute()).and_then(|p| {
        let canon = acdd_core::fs::canonicalize_macos_var(p);
        canon
            .strip_prefix(acdd_core::fs::canonicalize_macos_var(worktree))
            .or_else(|_| canon.strip_prefix(acdd_core::fs::canonicalize_macos_var(root)))
            .ok()
            .map(Path::to_path_buf)
    });
    let wt_candidate =
        acdd_core::config::resolve_code_db_path(worktree, wt_override.as_deref().or(code_db));
    let primary_candidate =
        acdd_core::config::resolve_code_db_path(&primary, primary_override.as_deref().or(code_db));
    (wt_candidate, primary_candidate)
}

pub(super) fn open_code_db_readonly(
    root: &Path,
    worktree: &Path,
    code_db: Option<&Path>,
) -> Option<CodeMapReader> {
    let (wt_candidate, primary_candidate) = worktree_code_db_candidate(root, worktree, code_db);
    for candidate in [wt_candidate, primary_candidate] {
        if candidate.is_file() {
            if let Ok(reader) = CodeMapReader::open_raw_confined_readonly(&candidate) {
                return Some(reader);
            }
        }
    }
    None
}

/// Strictly non-mutating, non-blocking read-only snapshot admission with primary-worktree fallback.
pub(crate) fn open_strict_readonly_code_snapshot(
    root: &Path,
    worktree: &Path,
    code_db: Option<&Path>,
) -> Option<LockedCodeMapSession> {
    let (wt_candidate, primary_candidate) = worktree_code_db_candidate(root, worktree, code_db);
    let primary_root = primary_worktree_root(worktree)
        .or_else(|| primary_worktree_root(root))
        .unwrap_or_else(|| root.to_path_buf());
    if wt_candidate.is_file() {
        if let Ok(locked) =
            LockedCodeMapSession::open_strict_readonly_snapshot(&wt_candidate, worktree, None)
        {
            return Some(locked);
        }
    }
    if primary_candidate != wt_candidate && primary_candidate.is_file() {
        if let Ok(locked) = LockedCodeMapSession::open_strict_readonly_snapshot(
            &primary_candidate,
            &primary_root,
            None,
        ) {
            return Some(locked);
        }
    }
    None
}

pub(super) fn local_adapter_path_for_worktree(
    root: &Path,
    worktree: &Path,
    fallback: &Adapter,
) -> Option<PathBuf> {
    let abs = fallback.adapter_path.as_deref()?;
    let canon = acdd_core::fs::canonicalize_macos_var(abs);
    let primary = primary_worktree_root(worktree).or_else(|| primary_worktree_root(root));
    let rel = canon
        .strip_prefix(acdd_core::fs::canonicalize_macos_var(worktree))
        .ok()
        .or_else(|| {
            canon
                .strip_prefix(acdd_core::fs::canonicalize_macos_var(root))
                .ok()
        })
        .or_else(|| {
            primary.as_deref().and_then(|p| {
                canon
                    .strip_prefix(acdd_core::fs::canonicalize_macos_var(p))
                    .ok()
            })
        })?;
    acdd_core::fs::checked_child(worktree, rel)
        .ok()
        .filter(|p| p.is_file())
}

pub(crate) fn resolve_worktree_adapter(
    root: &Path,
    worktree: &Path,
    fallback: &Adapter,
) -> anyhow::Result<Adapter> {
    let local_path = local_adapter_path_for_worktree(root, worktree, fallback);
    let has_default = acdd_core::fs::checked_child(worktree, Path::new(ACDD_CONFIG_FILE))
        .is_ok_and(|p| p.is_file());
    if local_path.is_some() || has_default {
        return acdd_core::config::load_adapter(worktree, local_path.as_deref()).map_err(|err| {
            anyhow::anyhow!(AcddError::new(
                ErrorCode::WorkflowSchemaInvalid,
                format!("failed to load worktree adapter: {err}"),
            ))
        });
    }
    Ok(fallback.clone())
}

pub(super) fn combine_file_hashes(file_hashes: &BTreeMap<String, String>) -> String {
    let mut buf = String::new();
    for (path, digest) in file_hashes {
        buf.push_str(path);
        buf.push(':');
        buf.push_str(digest);
        buf.push('\n');
    }
    sha256_hex(buf.as_bytes())
}

pub(super) fn collect_spec_selectors<'a>(
    spec: &'a Option<String>,
    specs: &'a Option<Vec<String>>,
) -> Vec<&'a str> {
    let mut selectors = Vec::new();
    if let Some(ref single) = spec {
        selectors.push(single.trim());
    }
    if let Some(ref many) = specs {
        for s in many {
            selectors.push(s.trim());
        }
    }
    selectors
}

pub(super) fn collect_profile_dir_files(
    worktree: &Path,
    ignored_names: &BTreeSet<String>,
    dirs: &[String],
    max_depth: usize,
) -> Vec<PathBuf> {
    let options = WalkOptions {
        max_depth: Some(max_depth),
        ..WalkOptions::default()
    };
    dirs.iter()
        .filter_map(|dir| checked_child(worktree, Path::new(dir)).ok())
        .filter(|abs_dir| abs_dir.is_dir())
        .flat_map(|abs_dir| {
            nested_files_ignoring(worktree, &abs_dir, options, ignored_names.clone())
        })
        .collect()
}

pub(super) fn effective_baseline_ref(baseline_ref: Option<&str>) -> &str {
    baseline_ref
        .map(str::trim)
        .filter(|s| !s.is_empty() && !s.starts_with('-'))
        .unwrap_or("HEAD")
}

pub(super) fn collect_git_diff_paths(
    worktree: &Path,
    policy: &WorkspacePathPolicy,
    baseline: &str,
    diff_filter: &str,
    predicate: impl Fn(&str) -> bool,
) -> Vec<String> {
    collect_git_diff_paths_raw(worktree, baseline, diff_filter, |norm| {
        policy.is_candidate_included(norm) && predicate(norm)
    })
}

fn is_non_meta_rel(norm: &str) -> bool {
    !norm.starts_with(".git/") && !norm.starts_with(".acdd/")
}

fn collect_nul_git_paths_raw(
    worktree: &Path,
    args: &[&str],
    predicate: impl Fn(&str) -> bool,
) -> Vec<String> {
    if !worktree.join(".git").exists() && git_common_dir(worktree).is_err() {
        return Vec::new();
    }
    let Ok(out) = git_command(worktree, args) else {
        return Vec::new();
    };
    if !out.status.success() {
        return Vec::new();
    }
    let mut paths = BTreeSet::new();
    for raw in out.stdout.split(|b| *b == 0).filter(|b| !b.is_empty()) {
        let rel = String::from_utf8_lossy(raw);
        if let Some(norm) = normalize_rel_path(&rel) {
            if predicate(&norm) {
                paths.insert(norm);
            }
        }
    }
    paths.into_iter().collect()
}

fn collect_git_diff_paths_raw(
    worktree: &Path,
    baseline: &str,
    diff_filter: &str,
    predicate: impl Fn(&str) -> bool,
) -> Vec<String> {
    if baseline.starts_with('-') {
        return Vec::new();
    }
    collect_nul_git_paths_raw(
        worktree,
        &[
            "diff",
            "--name-only",
            diff_filter,
            "--no-renames",
            "-z",
            baseline,
            "--",
        ],
        predicate,
    )
}

/// Collect workspace-relative staged changes (`--cached`) against `HEAD`.
pub(super) fn collect_staged_diff_paths(worktree: &Path) -> BTreeSet<String> {
    collect_nul_git_paths_raw(
        worktree,
        &[
            "diff",
            "--cached",
            "--name-only",
            "--diff-filter=ACMR",
            "--no-renames",
            "-z",
            "--",
        ],
        is_non_meta_rel,
    )
    .into_iter()
    .collect()
}

/// Collect workspace-relative tracked changes against `baseline_ref` (or `HEAD`) plus untracked
/// non-ignored files in `worktree`. Works uniformly for code, docs, workflows, and instructions.
pub(super) fn collect_active_diff_paths(
    worktree: &Path,
    baseline_ref: Option<&str>,
) -> BTreeSet<String> {
    let baseline = effective_baseline_ref(baseline_ref);
    let mut paths: BTreeSet<String> =
        collect_git_diff_paths_raw(worktree, baseline, "--diff-filter=ACMR", is_non_meta_rel)
            .into_iter()
            .collect();
    paths.extend(collect_nul_git_paths_raw(
        worktree,
        &["ls-files", "--others", "--exclude-standard", "-z"],
        is_non_meta_rel,
    ));
    paths
}

pub(super) fn is_active_collection_spec_rel(rel: &str, col_cfg: &SpecConfig) -> bool {
    let Some(norm) = normalize_rel_path(rel) else {
        return false;
    };
    norm.ends_with(".md") && col_cfg.matches_rel_path(&norm) && !col_cfg.is_ignored_rel_path(&norm)
}

pub(super) fn compute_specs_digest(
    worktree: &Path,
    adapter: &Adapter,
    params: &Value,
    req: &DomainCheckReq,
    meta_key: &str,
) -> String {
    let mut digests: BTreeMap<String, String> = BTreeMap::new();
    let mut record_file = |rel: &str| {
        if let Ok(abs) = checked_child(worktree, Path::new(rel)) {
            if fs::symlink_metadata(&abs).is_ok_and(|m| m.is_file()) {
                if let Ok(bytes) = fs::read(&abs) {
                    digests.insert(rel.to_owned(), sha256_hex(&bytes));
                }
            }
        }
    };
    record_file(ACDD_CONFIG_FILE);
    record_file(".acdd/workflows/default.yaml");
    let profile_files = |dirs| collect_profile_dir_files(worktree, &adapter.ignored_names, dirs, 3);
    for path in profile_files(&adapter.workflows_dirs)
        .into_iter()
        .chain(profile_files(&adapter.specs_dirs))
    {
        if let Ok(rel) = path.strip_prefix(worktree) {
            let rel_str = rel.to_string_lossy().replace('\\', "/");
            record_file(&rel_str);
        }
    }
    let effective_cols = acdd_spec::effective_spec_collections(&adapter.specs);
    let col_dirs: Vec<(&SpecConfig, PathBuf)> = effective_cols
        .values()
        .flat_map(|col| {
            let dirs = col.resolve_dirs(worktree).unwrap_or_default();
            dirs.into_iter().map(move |dir| (col, dir))
        })
        .collect();
    let dirs = col_dirs.iter().map(|(_, dir)| dir.as_path());
    let gitignored: Vec<PathBuf> = gitignored_root_rels(worktree, &adapter.ignored_names, dirs)
        .into_iter()
        .map(|rel| worktree.join(rel))
        .collect();
    for (col, dir) in &col_dirs {
        let walked = nested_files_ignoring(
            worktree,
            dir,
            WalkOptions::default(),
            adapter.ignored_names.clone(),
        );
        for path in walked.chain(gitignored.iter().filter(|p| p.starts_with(dir)).cloned()) {
            let in_ignored_dir = path.strip_prefix(dir).ok().is_some_and(|below| {
                below.parent().is_some_and(|parent| {
                    parent.iter().any(|part| {
                        part.to_str()
                            .is_some_and(|name| col.is_ignored_dir_name(name))
                    })
                })
            });
            let Some(name) = path.file_name().and_then(|name| name.to_str()) else {
                continue;
            };
            if path.extension().and_then(|e| e.to_str()) == Some("md")
                && !in_ignored_dir
                && !col.is_ignored_entry_name(name)
            {
                if let Ok(rel) = path.strip_prefix(worktree) {
                    let rel_str = rel.to_string_lossy().replace('\\', "/");
                    if is_active_collection_spec_rel(&rel_str, col) {
                        record_file(&rel_str);
                    }
                }
            }
        }
    }
    let meta = json!({
        "params": params,
        "changed_paths": req.changed_paths,
        "admitted_scope": req.admitted_scope,
    });
    digests.insert(meta_key.to_owned(), sha256_hex(meta.to_string().as_bytes()));
    combine_file_hashes(&digests)
}

pub(super) fn budget_scored_items(kind: &str, items: Vec<(u64, Value)>, max_bytes: usize) -> Value {
    let mut envelope = serde_json::Map::new();
    envelope.insert("kind".to_owned(), json!(kind));
    pack_json_lens(envelope, items.into_iter(), max_bytes).0
}

#[derive(Default)]
pub(super) struct FrontmatterMeta {
    pub(super) id: Option<String>,
    pub(super) title: Option<String>,
    pub(super) scopes: Vec<String>,
}

pub(super) struct SpecCollectionEntry {
    pub(super) doc_id: String,
    pub(super) rel_path: String,
    pub(super) item_heading_ref: Option<String>,
    pub(super) item_ref: Option<String>,
    pub(super) explicit_scopes: Vec<String>,
    pub(super) explicit_symbols: Vec<String>,
    pub(super) is_global_fallback: bool,
    pub(super) title: String,
    pub(super) payload: Value,
}

pub(super) struct SpecMemoryOverlap {
    pub(super) spec_id: String,
    pub(super) item_ref: String,
    pub(super) summary: String,
    pub(super) path: String,
}

pub(super) fn push_json_scope_values(val: Option<&Value>, out: &mut Vec<String>) {
    match val {
        Some(Value::String(s)) => {
            let trimmed = s.trim();
            if !trimmed.is_empty() && !out.iter().any(|existing| existing == trimmed) {
                out.push(trimmed.to_owned());
            }
        }
        Some(Value::Array(items)) => {
            for item in items {
                push_json_scope_values(Some(item), out);
            }
        }
        _ => {}
    }
}

pub(super) fn is_global_wildcard(pattern: &str) -> bool {
    matches!(pattern.trim(), "**" | "*" | "**/*")
}

pub(super) fn scalar_json_preview(val: &Value) -> Option<String> {
    match val {
        Value::String(s) => {
            let trimmed = s.trim();
            (!trimmed.is_empty()).then(|| trimmed.to_owned())
        }
        Value::Number(n) => Some(n.to_string()),
        Value::Bool(b) => Some(b.to_string()),
        _ => None,
    }
}

pub(super) fn summarize_spec_item_fields(
    fields: &BTreeMap<String, Value>,
    item_schema: Option<&acdd_spec::schema::SpecItemSchemaDef>,
    fallback_title: &str,
) -> String {
    let mut pairs: Vec<(&str, String)> = Vec::new();
    if let Some(schema) = item_schema {
        for req_key in &schema.fields.required {
            if let Some(val) = fields.get(req_key).and_then(scalar_json_preview) {
                pairs.push((req_key.as_str(), val));
            }
        }
    }
    if pairs.is_empty() {
        for (k, v) in fields {
            if let Some(val) = scalar_json_preview(v) {
                pairs.push((k.as_str(), val));
            }
        }
    }
    match pairs.as_slice() {
        [] => fallback_title.to_owned(),
        [(_, single)] => single.clone(),
        many => many
            .iter()
            .map(|(k, v)| format!("{k}={v}"))
            .collect::<Vec<_>>()
            .join(", "),
    }
}

pub(super) fn parse_frontmatter_metadata(markdown: &str) -> FrontmatterMeta {
    let mut meta = FrontmatterMeta::default();
    let Some(rest) = markdown
        .strip_prefix("---\n")
        .or_else(|| markdown.strip_prefix("---\r\n"))
    else {
        return meta;
    };
    let Some((header, _)) = rest.split_once("\n---") else {
        return meta;
    };
    let Ok(yaml) = serde_yaml::from_str::<Value>(header) else {
        return meta;
    };
    let non_empty_str = |key: &str| {
        yaml.get(key)
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_owned)
    };
    meta.id = non_empty_str("id");
    meta.title = non_empty_str("title");
    push_json_scope_values(yaml.get("scope"), &mut meta.scopes);
    push_json_scope_values(yaml.get("owners"), &mut meta.scopes);
    meta
}

pub(super) fn candidate_matches_diff_symbols(
    explicit_symbols: &[String],
    diff_symbols: &BTreeSet<String>,
) -> bool {
    explicit_symbols.iter().any(|raw| {
        let trimmed = raw.trim();
        if trimmed.is_empty() {
            return false;
        }
        let dotted = trimmed.replace("::", ".");
        let suffix = format!(".{dotted}");
        diff_symbols
            .iter()
            .any(|sym| sym == trimmed || sym == &dotted || sym.ends_with(&suffix))
    })
}

fn any_spec_glob_matches(globs: &[String], rel_path: &str) -> bool {
    globs.iter().any(|pattern| {
        expand_glob_braces(pattern).into_iter().any(|variant| {
            glob_matches(&variant, rel_path)
                || variant
                    .strip_prefix("**/")
                    .is_some_and(|rest| glob_matches(rest, rel_path))
        })
    })
}

fn is_markdown_spec_rel(rel: &str) -> bool {
    Path::new(rel)
        .extension()
        .and_then(|ext| ext.to_str())
        .is_some_and(|ext| ext.eq_ignore_ascii_case("md"))
}

fn collect_matching_spec_files(
    root: &Path,
    ignored_names: &BTreeSet<String>,
    dirs: &BTreeSet<PathBuf>,
    globs: &[String],
    predicate: impl Fn(&str) -> bool,
) -> Vec<String> {
    if globs.is_empty() || !root.is_dir() {
        return Vec::new();
    }
    let mut matched: Vec<String> = dirs
        .iter()
        .flat_map(|dir| {
            nested_files_ignoring(root, dir, WalkOptions::default(), ignored_names.clone())
        })
        .filter_map(|path| {
            let rel = path.strip_prefix(root).ok()?.to_str()?;
            normalize_rel_path(rel)
        })
        .chain(gitignored_root_rels(
            root,
            ignored_names,
            dirs.iter().map(PathBuf::as_path),
        ))
        .filter(|rel| is_matching_spec_rel(rel, globs, &predicate))
        .collect();
    matched.sort();
    matched.dedup();
    matched
}

/// Spec-glob match that keeps `.acdd/` out unless a glob names it explicitly.
fn is_matching_spec_rel(rel: &str, globs: &[String], predicate: impl Fn(&str) -> bool) -> bool {
    (!rel.starts_with(".acdd/") || globs.iter().any(|g| g.starts_with(".acdd/")))
        && any_spec_glob_matches(globs, rel)
        && predicate(rel)
}

/// Gitignored untracked regular, non-symlink files below those collection `dirs` that are
/// themselves gitignored (the directory or an ancestor, e.g. `docs/memories/.retro`), which the
/// `.gitignore`-honouring walk hides. Ordinary gitignored files under non-gitignored collection
/// roots and paths pruned by the shared walk skip policy stay excluded.
fn gitignored_root_rels<'a>(
    root: &Path,
    ignored_names: &BTreeSet<String>,
    dirs: impl IntoIterator<Item = &'a Path>,
) -> Vec<String> {
    let candidates: Vec<String> = dirs
        .into_iter()
        .filter_map(|dir| normalize_rel_path(dir.strip_prefix(root).ok()?.to_str()?))
        .collect();
    let ignored = acdd_core::git::filter_gitignored_dirs(root, &candidates);
    let roots: Vec<String> = candidates
        .into_iter()
        .filter(|rel| ignored.contains(rel))
        .collect();
    if roots.is_empty() {
        return Vec::new();
    }
    acdd_core::git::collect_gitignored_untracked_files(root)
        .into_iter()
        .filter(|rel| {
            roots.iter().any(|dir| {
                rel.strip_prefix(dir.as_str())
                    .is_some_and(|below| below.starts_with('/'))
            }) && !skips_rel_path(rel, ignored_names)
                && checked_child(root, Path::new(rel))
                    .is_ok_and(|abs| fs::symlink_metadata(abs).is_ok_and(|meta| meta.is_file()))
        })
        .collect()
}

fn collection_dirs(cols: &BTreeMap<String, SpecConfig>, root: &Path) -> BTreeSet<PathBuf> {
    cols.values()
        .filter_map(|cfg| cfg.resolve_dirs(root).ok())
        .flatten()
        .collect()
}

pub(super) fn collect_spec_collection_entries(
    workspace_root: &Path,
    worktree: &Path,
    worktree_adapter: &Adapter,
    name: &str,
) -> Result<Vec<SpecCollectionEntry>, AcddError> {
    let effective_cols = acdd_spec::effective_spec_collections(&worktree_adapter.specs);
    if acdd_spec::matching_spec_collections(&effective_cols, name).is_empty() {
        return Err(AcddError::new(
            ErrorCode::WorkflowSchemaInvalid,
            format!("unknown spec collection 'specs.{name}'"),
        ));
    }
    let col_globs: Vec<String> = effective_cols
        .values()
        .flat_map(|cfg| cfg.patterns().into_iter().map(str::to_owned))
        .collect();
    let is_active_spec = |rel: &str| {
        is_markdown_spec_rel(rel)
            && effective_cols
                .values()
                .any(|cfg| is_active_collection_spec_rel(rel, cfg))
    };
    let ignored_names = &worktree_adapter.ignored_names;
    let worktree_matched = collect_matching_spec_files(
        worktree,
        ignored_names,
        &collection_dirs(&effective_cols, worktree),
        &col_globs,
        is_active_spec,
    );
    let mut seen_rels: BTreeSet<String> = worktree_matched.iter().cloned().collect();
    let mut sources: Vec<(PathBuf, String)> = worktree_matched
        .into_iter()
        .map(|rel| (worktree.to_path_buf(), rel))
        .collect();
    if acdd_core::fs::canonicalize_macos_var(workspace_root)
        != acdd_core::fs::canonicalize_macos_var(worktree)
    {
        let primary_dirs = collection_dirs(&effective_cols, workspace_root);
        let primary_dirs = primary_dirs.iter().map(PathBuf::as_path);
        for rel in gitignored_root_rels(workspace_root, ignored_names, primary_dirs) {
            if is_matching_spec_rel(&rel, &col_globs, is_active_spec)
                && seen_rels.insert(rel.clone())
            {
                sources.push((workspace_root.to_path_buf(), rel));
            }
        }
    }
    let mut entries = Vec::with_capacity(sources.len());
    for (source_root, rel) in sources {
        let Ok(text) = acdd_core::fs::read_confined_utf8(&source_root, Path::new(&rel)) else {
            continue;
        };
        let owning_col_key = acdd_spec::match_spec_collection(&effective_cols, &rel);
        let owning_col = owning_col_key
            .as_deref()
            .and_then(|k| effective_cols.get(k).map(|cfg| (k, cfg)));
        let Ok(doc) = acdd_spec::parse_spec_with_collections(&text, owning_col, &effective_cols)
        else {
            continue;
        };
        let belongs = acdd_spec::schema::spec_matches_selector(
            doc.spec.as_deref(),
            owning_col_key.as_deref(),
            name,
            &effective_cols,
        );
        if !belongs || doc.status == SpecStatus::Cancelled {
            continue;
        }
        let meta = parse_frontmatter_metadata(&text);
        let mut doc_scopes = meta.scopes;
        for owner in &doc.owners {
            if !doc_scopes.contains(owner) {
                doc_scopes.push(owner.clone());
            }
        }
        for task in &doc.tasks {
            for scope in &task.scope {
                if !doc_scopes.contains(scope) {
                    doc_scopes.push(scope.clone());
                }
            }
        }
        let title = if doc.title.trim().is_empty() {
            rel.clone()
        } else {
            doc.title.clone()
        };
        if !doc.items.values().any(|v| !v.is_empty()) {
            let is_global_fallback =
                doc_scopes.is_empty() || doc_scopes.iter().any(|s| is_global_wildcard(s));
            entries.push(SpecCollectionEntry {
                doc_id: doc.id.clone(),
                rel_path: rel.clone(),
                item_heading_ref: None,
                item_ref: None,
                explicit_scopes: doc_scopes,
                explicit_symbols: Vec::new(),
                is_global_fallback,
                title: title.clone(),
                payload: json!({
                    "spec_id": doc.id,
                    "id": doc.id,
                    "title": title,
                    "path": rel,
                    "status": doc.status,
                }),
            });
        } else {
            let resolved_schema = acdd_spec::schema::resolve_spec_schema(
                doc.spec.as_deref(),
                owning_col,
                &effective_cols,
            )
            .ok();
            for (item_col_key, items_vec) in &doc.items {
                let item_schema = resolved_schema
                    .as_ref()
                    .and_then(|s| s.items.get(item_col_key));
                for spec_item in items_vec {
                    if spec_item.status == SpecStatus::Cancelled {
                        continue;
                    }
                    let mut item_scopes = Vec::new();
                    push_json_scope_values(spec_item.fields.get("scope"), &mut item_scopes);
                    push_json_scope_values(spec_item.fields.get("owners"), &mut item_scopes);
                    let mut explicit_symbols = Vec::new();
                    push_json_scope_values(spec_item.fields.get("symbols"), &mut explicit_symbols);
                    let explicit_scopes = if item_scopes.is_empty() {
                        doc_scopes.clone()
                    } else {
                        item_scopes
                    };
                    let is_global_fallback = explicit_scopes.is_empty()
                        || explicit_scopes.iter().any(|s| is_global_wildcard(s));
                    let item_ref = spec_item.item_ref.as_str();
                    let summary =
                        summarize_spec_item_fields(&spec_item.fields, item_schema, title.as_str());
                    entries.push(SpecCollectionEntry {
                        doc_id: doc.id.clone(),
                        rel_path: rel.clone(),
                        item_heading_ref: Some(format!("{}: {item_ref}", spec_item.item)),
                        item_ref: Some(item_ref.to_owned()),
                        explicit_scopes,
                        explicit_symbols,
                        is_global_fallback,
                        title: summary.clone(),
                        payload: json!({
                            "spec_id": doc.id,
                            "ref": item_ref,
                            "summary": summary,
                            "path": rel,
                            "status": spec_item.status,
                        }),
                    });
                }
            }
        }
    }
    Ok(entries)
}

pub(super) fn collect_memory_owner_overlaps(
    workspace_root: &Path,
    worktree: &Path,
    worktree_adapter: &Adapter,
    target_paths: &[String],
    target_symbols: &BTreeSet<String>,
) -> Vec<SpecMemoryOverlap> {
    if target_paths.is_empty() && target_symbols.is_empty() {
        return Vec::new();
    }
    let Ok(entries) =
        collect_spec_collection_entries(workspace_root, worktree, worktree_adapter, "memories")
    else {
        return Vec::new();
    };
    let mut overlaps = Vec::new();
    for entry in entries {
        let non_global_scopes: Vec<String> = entry
            .explicit_scopes
            .into_iter()
            .filter(|s| !is_global_wildcard(s))
            .collect();
        let scope_hit = !target_paths.is_empty()
            && !non_global_scopes.is_empty()
            && scopes_overlap(target_paths, &non_global_scopes);
        let symbol_hit = !target_symbols.is_empty()
            && candidate_matches_diff_symbols(&entry.explicit_symbols, target_symbols);
        if scope_hit || symbol_hit {
            overlaps.push(SpecMemoryOverlap {
                spec_id: entry.doc_id.clone(),
                item_ref: entry.item_ref.unwrap_or(entry.doc_id),
                summary: entry.title,
                path: entry.rel_path,
            });
        }
    }
    overlaps
}

#[cfg(test)]
#[test]
fn budget_items_packs_ordered_candidates_within_budget() {
    use acdd_core::format::estimate_json_bytes;

    let scored_of = |items: Vec<Value>| -> Vec<(u64, Value)> {
        let total = items.len();
        items
            .into_iter()
            .enumerate()
            .map(|(index, item)| (u64::try_from(total - index).unwrap_or(u64::MAX), item))
            .collect()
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

#[cfg(test)]
#[test]
fn worktree_code_db_candidate_resolves_absolute_override_per_root() {
    let primary = Path::new("/ws-primary");
    let nested = primary.join(".worktrees/wt");
    let own_db = nested.join(".acdd/code.sqlite");
    let primary_db = primary.join(".acdd/code.sqlite");
    // (worktree, code_db, expected worktree candidate, expected primary candidate)
    for (code_db, wt_expected, primary_expected) in [
        (Some(&own_db), own_db.clone(), primary_db.clone()),
        (Some(&primary_db), own_db.clone(), primary_db.clone()),
        // A worktree nested under the primary checkout keeps its own default candidate.
        (
            None,
            nested.join(".acdd/code-map.sqlite"),
            primary.join(".acdd/code-map.sqlite"),
        ),
    ] {
        let (wt, pr) = worktree_code_db_candidate(primary, &nested, code_db.map(PathBuf::as_path));
        assert_eq!(wt, wt_expected, "worktree candidate for {code_db:?}");
        assert_eq!(pr, primary_expected, "primary candidate for {code_db:?}");
    }
}
