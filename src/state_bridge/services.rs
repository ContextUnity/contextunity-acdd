//! Canonical host workspace service facade (`WorkspaceServices`) unifying
//! adapter loading, domain provider assembly, `acdd-state` dispatch, and `CodeMapReader` admission.

use super::{
    code_domain::{lint_if_enabled, CodeDomainProvider},
    common::{
        build_composite_providers, build_state_engine_config,
        execute_state_query as run_state_query, state_engine_config,
    },
    docs_domain::DocsDomainProvider,
    spec_domain::SpecDomainProvider,
};
use acdd_code::pipeline as writer;
use acdd_code::{
    reader::codemap::{CodeMapReader, LockedCodeMapSession},
    store::IndexError,
};
use acdd_core::config::{load_adapter_report, Adapter};
use acdd_core::errors::{AcddError, ErrorCode};
use acdd_core::git::primary_worktree_root;
use acdd_core::ports::{CompositeDomainProvider, DomainProvider};
use acdd_core::subsystems::{ResolvedSubsystems, SubsystemId};
use acdd_state::types::NodeStatus;
use acdd_state::usecases::{
    ClaimEnvelopeBudget, StateCommand, StateCommandOutput, StateEngine, StateQuery,
    StateQueryEngine, StateQueryOutput,
};
use std::path::{Path, PathBuf};
use std::sync::Arc;

/// Build the composite [`CompositeDomainProvider`] for the workspace (`code`, `docs`, `spec`, and optional external providers)
/// honoring an optional explicit `code_db` override.
///
/// Built-in `code`, `docs`, and `spec` follow `config.modules.is_enabled(...)` (default-on unless disabled);
/// external providers follow `config.modules.is_domain_enabled(id)` (default-off unless `modules.domains.<id>: true`).
pub fn build_domain_providers(
    root: &Path,
    config: &Adapter,
    lint: &acdd_code::lint_contract::ArchitectureConfig,
    code_db: Option<&Path>,
    extra_providers: Vec<Arc<dyn DomainProvider>>,
) -> Result<Arc<CompositeDomainProvider>, AcddError> {
    let code_db_owned = acdd_core::config::resolve_custom_db_path(root, code_db);
    let code = Arc::new(CodeDomainProvider::with_code_db(
        root.to_path_buf(),
        config.clone(),
        lint.clone(),
        code_db_owned.clone(),
    ));
    let mut providers: Vec<Arc<dyn DomainProvider>> = vec![
        code.clone(),
        #[cfg(feature = "lint")]
        Arc::new(super::lint_domain::LintDomainProvider::with_code_db(
            root.to_path_buf(),
            config.clone(),
            lint.clone(),
            code_db_owned.clone(),
        )),
        Arc::new(DocsDomainProvider::with_code_db(
            root.to_path_buf(),
            config.clone(),
            lint.clone(),
            code_db_owned,
        )),
        Arc::new(SpecDomainProvider::new(root.to_path_buf(), config.clone())),
    ];
    providers.extend(extra_providers);
    build_composite_providers(config, providers, Some(code))
}

pub(super) fn resolve_worktree_active_run_node(
    state_db: &Path,
    worktree: &Path,
    predicate: &dyn Fn(&acdd_state::types::GateNodeRecord) -> bool,
) -> std::result::Result<
    Option<(
        acdd_state::types::RunRecord,
        acdd_state::types::RunGraphSnapshot,
        acdd_state::types::GateNodeRecord,
    )>,
    AcddError,
> {
    let Some((run, graph)) =
        acdd_state::usecases::queries::resolve_active_run_graph_for_worktree_readonly(
            state_db, worktree,
        )?
    else {
        return Ok(None);
    };
    let wt_canon = acdd_core::fs::path_identity::canonicalize_macos_var(worktree);
    let wt_canon_str = wt_canon.to_string_lossy();
    let wt_raw_str = worktree.to_string_lossy();
    let matches_wt = |candidate: Option<&str>| {
        candidate.is_some_and(|w| {
            w == wt_canon_str.as_ref()
                || w == wt_raw_str.as_ref()
                || acdd_core::fs::path_identity::canonicalize_macos_var(Path::new(w)) == wt_canon
        })
    };
    let active_node = graph
        .nodes
        .iter()
        .find(|n| predicate(n) && matches_wt(n.worktree.as_deref()))
        .or_else(|| {
            if matches_wt(run.worktree.as_deref()) {
                let mut candidates = graph.nodes.iter().filter(|n| predicate(n));
                let first = candidates.next();
                if candidates.next().is_none() {
                    first
                } else {
                    None
                }
            } else {
                None
            }
        })
        .cloned();
    Ok(active_node.map(|node| (run, graph, node)))
}

/// Subsystems this binary compiles: declared rows whose cargo feature is enabled (unknown features fail closed).
pub fn compiled_subsystems() -> ResolvedSubsystems {
    ResolvedSubsystems::with_features(|feature| feature == "lint" && cfg!(feature = "lint"))
}

/// Typed `FEATURE_NOT_COMPILED` error a lint surface returns from a binary built without the `lint` feature.
#[cfg(not(feature = "lint"))]
pub(crate) fn lint_not_compiled() -> AcddError {
    let message = acdd_core::subsystems::not_compiled_message(SubsystemId::Lint);
    AcddError::new(ErrorCode::FeatureNotCompiled, message)
}

/// Resolve read-only active `in_progress` node scope/policy context for `acdd_read`.
pub fn active_node_context(
    root: &Path,
    adapter: &Adapter,
    state_db: Option<&Path>,
    code_db: Option<&Path>,
) -> anyhow::Result<Option<acdd_code::reader::env::ActiveNodeContext>> {
    if !adapter.modules.is_subsystem_enabled(SubsystemId::State) {
        return Ok(None);
    }
    let primary = primary_worktree_root(root).unwrap_or_else(|| root.to_path_buf());
    let state_db = acdd_core::config::resolve_effective_state_db_path(&primary, state_db, adapter);
    let Some((run, graph, node)) = resolve_worktree_active_run_node(&state_db, root, &|n| {
        n.status == NodeStatus::InProgress && n.kind == acdd_state::types::NodeKind::Gate
    })?
    else {
        return Ok(None);
    };
    let node_cursor = acdd_core::contracts::ids::NodeCursor::from_node_id(node.node_id.as_str())?;
    let admitted_scope = acdd_state::machine::container_scope(&graph, &node);
    let profile =
        serde_json::from_str::<acdd_state::workflow::ResolvedWorkflow>(&run.profile_json).ok();
    let protected_paths = profile
        .as_ref()
        .map(|p| p.protected_paths.clone())
        .unwrap_or_default();
    let has_command = profile
        .as_ref()
        .and_then(|profile| {
            let gate_def = acdd_state::usecases::queries::find_profile_gate_def_for_node_ref(
                &graph, profile, &node,
            )?;
            Some(
                gate_def
                    .command
                    .as_ref()
                    .is_some_and(|cmd| profile.commands.contains_key(cmd)),
            )
        })
        .unwrap_or(false);

    let engine_cfg = build_state_engine_config(primary, root, &state_db, code_db, adapter);
    let path_policy = acdd_state::usecases::queries::build_path_policy_readonly(
        &engine_cfg,
        &[],
        Some(&run),
        Some(&engine_cfg.worktree),
    )?;

    Ok(Some(acdd_code::reader::env::ActiveNodeContext {
        run_id: run.run_id,
        node_cursor,
        is_root_gate: node.kind == acdd_state::types::NodeKind::Gate && node.task_ref.is_none(),
        is_in_place: node.isolation == acdd_state::types::IsolationMode::InPlace,
        baseline_commit: node.baseline_commit.as_ref().map(|c| c.as_str().to_owned()),
        claim_tree: node.claim_tree.as_ref().map(|t| t.as_str().to_owned()),
        admitted_scope,
        protected_paths,
        path_policy,
        has_command,
    }))
}

/// Canonical composition root for CLI and MCP workspace operations.
#[derive(Clone)]
pub struct WorkspaceServices {
    workspace_root: PathBuf,
    target_root: PathBuf,
    state_db: Option<PathBuf>,
    code_db: Option<PathBuf>,
    adapter: Arc<Adapter>,
    lint: Arc<acdd_code::lint_contract::ArchitectureConfig>,
    providers: Arc<CompositeDomainProvider>,
}

impl WorkspaceServices {
    /// Construct a [`WorkspaceServices`] instance and assemble its domain providers.
    pub fn new(
        workspace_root: PathBuf,
        target_root: PathBuf,
        state_db: Option<PathBuf>,
        code_db: Option<PathBuf>,
        adapter: Arc<Adapter>,
        lint: Arc<acdd_code::lint_contract::ArchitectureConfig>,
    ) -> Result<Self, AcddError> {
        let providers = build_domain_providers(
            &workspace_root,
            &adapter,
            &lint,
            code_db.as_deref(),
            Vec::new(),
        )?;
        Ok(Self {
            workspace_root,
            target_root,
            state_db,
            code_db,
            adapter,
            lint,
            providers,
        })
    }

    /// Single host adapter loader: the zone-bound adapter of the canonicalized `root`
    /// under an optional explicit config.
    pub fn load_adapter(root: &Path, explicit_config: Option<&Path>) -> anyhow::Result<Adapter> {
        let root = acdd_code::scanner::canonical_root(root)?;
        Ok(acdd_code::scanner::load_adapter_with_lint(
            &root,
            explicit_config,
        )?)
    }

    /// Construct [`WorkspaceServices`] for validation, falling back to `Adapter::default()`
    /// if `acdd.yaml` cannot be parsed so `acdd_state::validate` emits structured diagnostics.
    pub fn for_validation(root: &Path, explicit_config: Option<&Path>) -> Result<Self, AcddError> {
        let adapter = match load_adapter_report(root, explicit_config) {
            Ok(report) => Arc::new(report.adapter),
            Err(_) => Arc::new(Adapter::default()),
        };
        // The lint provider validation loads and reports lint configuration itself.
        let root_buf = root.to_path_buf();
        Self::new(
            root_buf.clone(),
            root_buf,
            None,
            None,
            adapter,
            Arc::default(),
        )
    }

    /// Construct [`WorkspaceServices`] with pre-assembled [`CompositeDomainProvider`].
    pub fn with_providers(
        workspace_root: PathBuf,
        target_root: PathBuf,
        state_db: Option<PathBuf>,
        code_db: Option<PathBuf>,
        adapter: Arc<Adapter>,
        lint: Arc<acdd_code::lint_contract::ArchitectureConfig>,
        providers: Arc<CompositeDomainProvider>,
    ) -> Self {
        Self {
            workspace_root,
            target_root,
            state_db,
            code_db,
            adapter,
            lint,
            providers,
        }
    }

    /// Borrow the primary workspace root path.
    pub fn workspace_root(&self) -> &Path {
        &self.workspace_root
    }

    /// Borrow the target worktree root path.
    pub fn target_root(&self) -> &Path {
        &self.target_root
    }

    /// Borrow the loaded workspace `Adapter` configuration.
    pub fn adapter(&self) -> &Adapter {
        &self.adapter
    }

    /// Borrow the lint configuration loaded with the workspace adapter.
    pub fn lint(&self) -> &acdd_code::lint_contract::ArchitectureConfig {
        &self.lint
    }

    /// Lint governance for code queries, absent while the lint subsystem is disabled.
    pub fn lint_if_enabled(&self) -> Option<&acdd_code::lint_contract::ArchitectureConfig> {
        lint_if_enabled(&self.adapter, &self.lint)
    }

    /// Returns a subprocess [`SubprocessCodeProvider`] bound to this service's target worktree and code DB.
    #[cfg(any(test, feature = "test-support"))]
    #[must_use]
    pub fn code_provider(&self) -> super::code_domain::SubprocessCodeProvider {
        let db =
            acdd_core::config::resolve_code_db_path(&self.target_root, self.code_db.as_deref());
        super::code_domain::SubprocessCodeProvider::new(self.target_root.clone(), db)
    }

    /// Borrow the assembled [`CompositeDomainProvider`].
    pub fn providers(&self) -> &CompositeDomainProvider {
        &self.providers
    }

    /// Return a clone bound to a specific `target_root` worktree while reusing assembled providers.
    pub fn with_target_root(&self, target_root: PathBuf) -> Self {
        Self {
            workspace_root: self.workspace_root.clone(),
            target_root,
            state_db: self.state_db.clone(),
            code_db: self.code_db.clone(),
            adapter: Arc::clone(&self.adapter),
            lint: Arc::clone(&self.lint),
            providers: Arc::clone(&self.providers),
        }
    }

    /// Execute a read-only [`StateQuery`] without opening write handles.
    pub fn execute_state_query(&self, query: StateQuery) -> Result<StateQueryOutput, AcddError> {
        run_state_query(
            &self.workspace_root,
            &self.target_root,
            self.state_db.as_deref(),
            self.code_db.as_deref(),
            &self.adapter,
            Arc::clone(&self.providers),
            query,
        )
    }

    /// Execute a mutating [`StateCommand`] with optional claim envelope budget.
    pub fn execute_state_command(
        &self,
        cmd: StateCommand,
        explicit_config: bool,
        claim_envelope_budget: Option<ClaimEnvelopeBudget>,
    ) -> Result<StateCommandOutput, AcddError> {
        if let StateCommand::Snapshot(req) = &cmd {
            for root in [
                &self.workspace_root,
                req.worktree.as_ref().unwrap_or(&self.target_root),
            ] {
                acdd_core::fs::confined_dirs::check_git_entry_no_symlinks(root)
                    .map_err(|e| AcddError::new(ErrorCode::ExternalGitDrift, e.to_string()))?;
            }
        }
        let mut engine_cfg = state_engine_config(
            &self.workspace_root,
            &self.target_root,
            self.state_db.as_deref(),
            self.code_db.as_deref(),
            &self.adapter,
        )?;
        engine_cfg.claim_envelope_budget = claim_envelope_budget;
        if let StateCommand::Snapshot(req) = cmd {
            return acdd_state::usecases::execute_snapshot_readonly(&engine_cfg, req);
        }
        let engine = StateEngine::open(engine_cfg, Arc::clone(&self.providers))?;
        if explicit_config {
            engine.execute_with_source_config(cmd, &self.adapter)
        } else {
            engine.execute(cmd)
        }
    }

    /// Resolve a gate node's configured [`acdd_state::workflow::ProofDef`] read-only.
    pub fn resolve_gate_proof(
        &self,
        run: Option<&str>,
        node: &str,
    ) -> Result<acdd_state::workflow::ProofDef, AcddError> {
        let engine_cfg = state_engine_config(
            &self.workspace_root,
            &self.target_root,
            self.state_db.as_deref(),
            self.code_db.as_deref(),
            &self.adapter,
        )?;
        StateQueryEngine::open_read_only(engine_cfg, Arc::new(CompositeDomainProvider::default()))?
            .resolve_gate_proof(run, node)
    }

    /// Open the code map, refreshing live worktree edits first (the policy MCP admission applies).
    pub fn open_fresh_codemap(
        &self,
        explicit_config: Option<&Path>,
    ) -> anyhow::Result<LockedCodeMapSession> {
        #[cfg(feature = "lint")]
        {
            let db = self.code_db_path()?;
            super::lint_domain::ensure_fresh_worktree_index(
                &self.workspace_root,
                &db,
                &self.adapter,
                explicit_config,
                None,
                self.code_db.is_some(),
            )?;
            if let Some(session) = self.open_linked_overlay_session(&db)? {
                return Ok(session);
            }
            Ok(CodeMapReader::open_locked(&db, &self.workspace_root)?)
        }
        #[cfg(not(feature = "lint"))]
        self.open_or_rebuild_codemap(explicit_config)
    }

    /// Open a generation-locked [`LockedCodeMapSession`] on the workspace code-map without rebuilding.
    pub fn open_locked_codemap(&self) -> Result<LockedCodeMapSession, IndexError> {
        let db = self.code_db_path().map_err(IndexError::from_anyhow)?;
        if let Some(session) = self
            .open_linked_overlay_session(&db)
            .map_err(IndexError::from_anyhow)?
        {
            return Ok(session);
        }
        CodeMapReader::open_locked(&db, &self.workspace_root)
    }

    fn open_linked_overlay_session(
        &self,
        db: &Path,
    ) -> anyhow::Result<Option<LockedCodeMapSession>> {
        if self.code_db.is_some() {
            return Ok(None);
        }
        let default_wt_db = acdd_core::config::resolve_code_db_path(&self.workspace_root, None);
        if db != default_wt_db {
            return Ok(None);
        }
        let (_, primary_candidate) = super::worktree_db::worktree_code_db_candidate(
            &self.workspace_root,
            &self.target_root,
            self.code_db.as_deref(),
        );
        if let Some((base_db, overlay_path)) = super::worktree_db::linked_worktree_overlay_paths(
            &self.workspace_root,
            &primary_candidate,
        ) {
            return Ok(Some(LockedCodeMapSession::open_with_overlay(
                &base_db,
                &overlay_path,
            )?));
        }
        let Some(primary) =
            acdd_code::store::facade::overlay::boundary_entry(&self.workspace_root, None)?
        else {
            return Ok(None);
        };
        if primary_candidate.is_file() {
            return Ok(Some(CodeMapReader::open_locked(
                &primary_candidate,
                &primary,
            )?));
        }
        anyhow::bail!(
            "PRIMARY_INDEX_MISSING: primary code-map not found at '{}'; run 'acdd build' in the primary worktree first",
            primary_candidate.display()
        );
    }

    /// Open a generation-locked [`LockedCodeMapSession`], rebuilding the index if missing or stale.
    pub fn open_or_rebuild_codemap(
        &self,
        explicit_config: Option<&Path>,
    ) -> anyhow::Result<LockedCodeMapSession> {
        let root = &self.workspace_root;
        let db = &self.code_db_path()?;
        if let Some(session) = self.open_linked_overlay_session(db)? {
            return Ok(session);
        }
        writer::validate_code_map_target(root, db, explicit_config)?;
        let rebuild = || writer::build(root, db, explicit_config);
        match CodeMapReader::open_locked(db, root) {
            Ok(session) => {
                let selected = acdd_code::scanner::load_adapter_with_lint(root, explicit_config)?;
                let persisted = session.reader().read_policy(root)?;
                if selected.digest != persisted.digest
                    || selected.adapter_path != persisted.adapter_path
                    || selected.linked_workspaces != persisted.linked_workspaces
                {
                    drop(session);
                    rebuild()?;
                    return Ok(CodeMapReader::open_locked(db, root)?);
                }
                Ok(session)
            }
            Err(err) => {
                let msg = err.to_string();
                if err.is_rebuild_required() || !db.exists() {
                    eprintln!(
                        "ACDD index incompatible or missing ({msg}); auto-rebuilding for {}...",
                        root.display()
                    );
                    rebuild()?;
                    Ok(CodeMapReader::open_locked(db, root)?)
                } else {
                    Err(err.into())
                }
            }
        }
    }

    /// The one code-map location both open policies resolve (`code_db` override or the default).
    ///
    /// An explicit database built for another workspace fails closed before any overlay or rebuild decision.
    fn code_db_path(&self) -> anyhow::Result<PathBuf> {
        let db =
            acdd_core::config::resolve_code_db_path(&self.workspace_root, self.code_db.as_deref());
        if self.code_db.is_some()
            || db != acdd_core::config::resolve_code_db_path(&self.workspace_root, None)
        {
            CodeMapReader::ensure_workspace_identity(&db, &self.workspace_root)?;
        }
        Ok(db)
    }

    /// Open a strictly non-mutating, non-blocking read-only snapshot with primary-worktree fallback.
    ///
    /// An explicit `--db` built for another workspace fails closed (`DB_WORKSPACE_ROOT_MISMATCH`).
    pub fn open_strict_readonly_codemap(&self) -> anyhow::Result<Option<LockedCodeMapSession>> {
        self.ensure_explicit_db_identity()?;
        Ok(super::worktree_db::open_strict_readonly_code_snapshot(
            &self.workspace_root,
            &self.target_root,
            self.code_db.as_deref(),
        ))
    }

    /// Fail closed when an explicit `--db` belongs to another workspace; a no-op for the default path.
    pub fn ensure_explicit_db_identity(&self) -> anyhow::Result<()> {
        self.code_db_path().map(drop)
    }

    /// Resolve read-only active `in_progress` node scope/policy context for `acdd_read`.
    pub fn active_node_context(
        &self,
    ) -> anyhow::Result<Option<acdd_code::reader::env::ActiveNodeContext>> {
        active_node_context(
            &self.target_root,
            &self.adapter,
            self.state_db.as_deref(),
            self.code_db.as_deref(),
        )
    }
}

#[cfg(all(test, not(feature = "lint")))]
mod compiled_out_lint {
    use super::*;
    use acdd_core::subsystems::{SubsystemRegistry, ToolId};

    /// A binary without the `lint` feature: presets report lint compiled out; explicit enablement, workflow
    /// references, CLI dispatch, and MCP calls fail `FEATURE_NOT_COMPILED`.
    #[test]
    fn compiled_out_lint_fails_explicit_use_and_reports_presets() {
        compiled_subsystems().install_compiled();
        let mut modules = SubsystemRegistry::default();
        assert!(!modules.is_subsystem_enabled(SubsystemId::Lint));
        assert_eq!(modules.compiled_out_names(), Some(vec!["lint"]));
        let tool =
            acdd_core::subsystems::disabled_tool_error(ToolId::CodeMapLint.as_str(), &modules);
        assert_eq!(
            tool.map(|err| err.code),
            Some(ErrorCode::FeatureNotCompiled)
        );
        assert_eq!(lint_not_compiled().code, ErrorCode::FeatureNotCompiled);
        assert!(acdd_core::subsystems::not_compiled_error("lint").is_some());
        // Enabling lint keeps the typed code through the anyhow chain CLI and MCP downcast.
        modules.enabled.insert("lint".into());
        let surfaced = anyhow::Error::from(modules.validate().unwrap_err());
        let typed = surfaced
            .chain()
            .find_map(|cause| cause.downcast_ref::<AcddError>())
            .unwrap();
        assert_eq!(
            (typed.code, typed.exit_code()),
            (ErrorCode::FeatureNotCompiled, 2)
        );
    }
}
