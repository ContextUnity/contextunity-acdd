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

fn state_db_override_for(primary: &Path, configured: PathBuf) -> Option<PathBuf> {
    let default_state_db = primary.join(".acdd/state.sqlite");
    (configured != default_state_db).then_some(configured)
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
    let configured = resolve_effective_state_db_with_fallback(root, state_db, config)?;
    let state_db_override = state_db_override_for(&primary, configured);
    let allowed_binary_extensions = config.limits.normalized_allowed_binary_extensions()?;
    Ok(assemble_state_engine_config(
        primary,
        worktree,
        state_db_override,
        code_db,
        config,
        allowed_binary_extensions,
    ))
}

fn assemble_state_engine_config(
    primary: PathBuf,
    worktree: &Path,
    state_db_override: Option<PathBuf>,
    code_db: Option<&Path>,
    adapter: &Adapter,
    allowed_binary_extensions: Option<std::collections::BTreeSet<String>>,
) -> StateEngineConfig {
    let code_db_path = (adapter.modules.is_subsystem_enabled(SubsystemId::Code)
        || adapter.modules.is_subsystem_enabled(SubsystemId::Docs))
    .then(|| acdd_core::config::resolve_code_db_path(&primary, code_db));
    StateEngineConfig {
        workspace_root: primary,
        worktree: worktree.to_path_buf(),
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
        allowed_binary_extensions,
        claim_envelope_budget: None,
    }
}

pub(crate) fn unsupported_domain_action(
    domain: &str,
    action: &str,
) -> std::result::Result<DomainActionResult, AcddError> {
    Err(AcddError::new(
        ErrorCode::DomainCapabilityUnavailable,
        format!("{domain} domain does not expose action '{action}'"),
    ))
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
    let state_db_override = state_db_override_for(&primary, state_db.to_path_buf());
    let allowed_binary_extensions = adapter // allow-discard: invalid extensions already rejected by adapter load
        .limits
        .normalized_allowed_binary_extensions()
        .ok()
        .flatten();
    assemble_state_engine_config(
        primary,
        root,
        state_db_override,
        code_db,
        adapter,
        allowed_binary_extensions,
    )
}

// --- SubprocessCodeProvider (shared across code_domain, lint_domain, docs_domain per #4153) ---

use acdd_core::ports::code_client::{
    read_ndjson_frame, write_ndjson_frame, CodeHandshake, CodeProviderClient, CodeRequest,
    CodeResponse, MAX_CODE_RPC_FRAME_BYTES,
};
use std::ffi::OsStr;
use std::io::{BufReader, Read};
use std::process::{Child, Command, Stdio};
use std::sync::{mpsc, Mutex};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

/// Canonical executable name for the standalone code-provider binary.
const CODE_PROVIDER_BIN: &str = "acdd-code";

const MAX_STDERR_BYTES: u64 = 4096;

fn find_worktree_adapter_path(root: &Path, worktree: &Path, fallback: &Adapter) -> Option<PathBuf> {
    let explicit = fallback.adapter_path.as_deref().and_then(|abs| {
        if acdd_core::fs::path_identity::canonicalize_macos_var(worktree)
            == acdd_core::fs::path_identity::canonicalize_macos_var(root)
        {
            return abs.is_file().then(|| abs.to_path_buf());
        }
        let rel = abs.strip_prefix(root).ok()?;
        // allow-discard: fall back to default acdd.yaml when remapped path escapes worktree
        acdd_core::fs::confined_io::checked_child(worktree, rel)
            .ok()
            .filter(|p| p.is_file())
    });
    // allow-discard: fall back to host adapter when default acdd.yaml is absent or unconfined
    let default_cfg = acdd_core::fs::confined_io::checked_child(
        worktree,
        Path::new(acdd_core::config::ACDD_CONFIG_FILE),
    )
    .ok()
    .filter(|p| p.is_file());
    explicit.or(default_cfg)
}

/// Loads a worktree-local `acdd.yaml` (or remapped explicit `fallback.adapter_path`) via pure `acdd-core`
/// regardless of whether `worktree == root`. Fails closed with `WorkflowSchemaInvalid` on parse/load errors,
/// and returns `Ok(fallback.clone())` only when no adapter file exists on disk in `worktree`.
pub(crate) fn resolve_worktree_adapter(
    root: &Path,
    worktree: &Path,
    fallback: &Adapter,
) -> Result<Adapter, AcddError> {
    let Some(cfg_path) = find_worktree_adapter_path(root, worktree, fallback) else {
        return Ok(fallback.clone());
    };
    let loaded = acdd_core::config::load_adapter(worktree, Some(&cfg_path))
        .map_err(|err| AcddError::new(ErrorCode::WorkflowSchemaInvalid, err.to_string()))?;
    Ok(loaded)
}

/// Pure-FS check for whether either a worktree or primary `code-map.sqlite` exists on disk.
pub(crate) fn has_code_index_candidate(
    root: &Path,
    worktree: &Path,
    explicit_db: Option<&Path>,
) -> bool {
    let (wt_db, primary_db) =
        super::worktree_db::worktree_code_db_candidate(root, worktree, explicit_db);
    wt_db.is_file() || primary_db.is_file()
}

/// Builds a [`SubprocessCodeProvider`] bound to `worktree` and its worktree code DB path.
pub(crate) fn code_provider_for(
    root: &Path,
    worktree: &Path,
    explicit_db: Option<&Path>,
) -> SubprocessCodeProvider {
    let (wt_db, _primary_db) =
        super::worktree_db::worktree_code_db_candidate(root, worktree, explicit_db);
    SubprocessCodeProvider::new(worktree.to_path_buf(), wt_db)
}

/// Discovers `acdd-code` next to the running `acdd` binary first, then on `PATH`.
pub(crate) fn discover_code_provider_binary() -> Result<PathBuf, AcddError> {
    let exe_dir = std::env::current_exe()
        .ok()
        .and_then(|p| p.parent().map(Path::to_path_buf));
    resolve_binary_in(exe_dir.as_deref(), std::env::var_os("PATH").as_deref())
}

fn is_executable_file(candidate: &Path) -> bool {
    let Ok(meta) = std::fs::metadata(candidate) else {
        return false;
    };
    if !meta.is_file() {
        return false;
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        meta.permissions().mode() & 0o111 != 0
    }
    #[cfg(not(unix))]
    {
        true
    }
}

fn sibling_in_exe_dir(dir: &Path, filename: &str) -> Option<PathBuf> {
    if !dir.is_absolute() {
        return None;
    }
    let sibling = dir.join(filename);
    if is_executable_file(&sibling) {
        return Some(sibling);
    }
    let profile_dir = match dir.file_name().and_then(OsStr::to_str) {
        Some("deps") => dir.parent(),
        Some("out") => dir
            .ancestors()
            .skip(2)
            .take(2)
            .find(|p| p.file_name() == Some(OsStr::new("build")))
            .and_then(Path::parent),
        _ => None,
    }?;
    let candidate = profile_dir.join(filename);
    is_executable_file(&candidate).then_some(candidate)
}

/// Canonical sibling binary resolver: checks executable beside `current_exe_dir` first,
/// then searches only absolute, non-empty `path_env` entries (never relative `./<binary>`).
pub(crate) fn resolve_sibling_binary(
    binary: &str,
    current_exe_dir: Option<&Path>,
    path_env: Option<&OsStr>,
) -> Result<PathBuf, AcddError> {
    let filename = format!("{binary}{}", std::env::consts::EXE_SUFFIX);
    if let Some(found) = current_exe_dir.and_then(|dir| sibling_in_exe_dir(dir, &filename)) {
        return Ok(found);
    }
    if let Some(paths) = path_env {
        for dir in std::env::split_paths(paths) {
            if dir.as_os_str().is_empty() || !dir.is_absolute() {
                continue;
            }
            let candidate = dir.join(&filename);
            if is_executable_file(&candidate) {
                return Ok(candidate);
            }
        }
    }
    Err(AcddError::new(
        ErrorCode::SiblingBinaryMissing,
        format!("sibling binary '{binary}' was not found beside the current executable or on PATH"),
    )
    .with_hint(format!(
        "install '{filename}' next to `acdd` or ensure it is executable on PATH"
    )))
}

fn resolve_binary_in(
    exe_dir: Option<&Path>,
    path_var: Option<&OsStr>,
) -> Result<PathBuf, AcddError> {
    resolve_sibling_binary(CODE_PROVIDER_BIN, exe_dir, path_var)
}

fn map_provider_error(code: &str, message: &str) -> AcddError {
    let err_code = code.parse::<ErrorCode>().unwrap_or(ErrorCode::StorageError);
    AcddError::new(err_code, message.to_owned())
}

/// Runs `acdd-code --root <root> [--db <db>] lint eval` as a confined subprocess and returns its raw JSON stdout.
pub(crate) fn run_code_lint_eval(
    root: &Path,
    explicit_db: Option<&Path>,
    rules: Option<&[String]>,
) -> Result<Vec<u8>, AcddError> {
    let binary = discover_code_provider_binary()?;
    let mut cmd = Command::new(&binary);
    cmd.arg("--root").arg(root);
    if let Some(db) = explicit_db {
        cmd.arg("--db").arg(db);
    }
    cmd.arg("lint").arg("eval");
    if let Some(rules) = rules.filter(|r| !r.is_empty()) {
        cmd.arg("--rule").arg(rules.join(","));
    }
    let out = cmd.output().map_err(|err| {
        AcddError::new(
            ErrorCode::SiblingBinaryMissing,
            format!("failed to spawn '{}': {err}", binary.display()),
        )
    })?;
    if out.status.success() {
        return Ok(out.stdout);
    }
    if out.status.code() == Some(1)
        && !out.stdout.is_empty()
        && serde_json::from_slice::<serde_json::Value>(&out.stdout).is_ok()
    {
        return Ok(out.stdout);
    }
    let stderr = String::from_utf8_lossy(&out.stderr);
    let trimmed = stderr.trim();
    let code = if trimmed.contains("DB_WORKSPACE_ROOT_MISMATCH") {
        ErrorCode::DbWorkspaceRootMismatch
    } else if trimmed.contains("FEATURE_DISABLED:") {
        ErrorCode::FeatureDisabled
    } else {
        ErrorCode::StorageError
    };
    Err(AcddError::new(
        code,
        if trimmed.is_empty() {
            format!("acdd-code lint eval failed with status {}", out.status)
        } else {
            trimmed.to_owned()
        },
    ))
}

fn reap_and_stderr(child: &mut Child, stderr_h: Option<JoinHandle<String>>) -> String {
    drop(child.kill());
    drop(child.wait());
    let s = stderr_h.and_then(|h| h.join().ok()).unwrap_or_default();
    if s.trim().is_empty() {
        String::new()
    } else {
        format!("; stderr: {}", s.trim())
    }
}

/// Spawns a persistent `acdd-code stdio-serve` child process with sanitized `ACDD_*` env.
pub(crate) fn spawn_code_stdio_child(
    root: &Path,
    db: &Path,
    cache_dir: Option<&Path>,
) -> Result<std::process::Child, AcddError> {
    let binary = discover_code_provider_binary()?;
    let mut cmd = std::process::Command::new(&binary);
    cmd.arg("--root").arg(root);
    let default_db = acdd_core::config::resolve_code_db_path(root, None);
    if db != default_db {
        cmd.arg("--db").arg(db);
    }
    cmd.arg("stdio-serve")
        .current_dir(root)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::inherit());
    let acdd_keys: Vec<_> = std::env::vars_os()
        .map(|(key, _)| key)
        .filter(|key| key.to_str().is_some_and(|k| k.starts_with("ACDD_")))
        .collect();
    for key in acdd_keys {
        cmd.env_remove(key);
    }
    if let Some(dir) = cache_dir {
        cmd.env("ACDD_EXTRACTION_CACHE_DIR", dir);
    }
    cmd.spawn().map_err(|err| {
        AcddError::new(
            ErrorCode::SiblingBinaryMissing,
            format!("failed to spawn '{}': {err}", binary.display()),
        )
    })
}

/// Isolated oneshot subprocess adapter implementing [`CodeProviderClient`].
pub struct SubprocessCodeProvider {
    root: PathBuf,
    db: PathBuf,
    explicit_binary: Option<PathBuf>,
    timeout: Duration,
    verified_handshake: Mutex<Option<CodeHandshake>>,
}

impl SubprocessCodeProvider {
    /// Creates a provider discovering `acdd-code` next to `current_exe()` or on `PATH`.
    #[must_use]
    pub fn new(root: PathBuf, db: PathBuf) -> Self {
        Self {
            root,
            db,
            explicit_binary: None,
            timeout: acdd_core::contracts::limits::QueryBudgetClass::WorkspaceScan.duration(),
            verified_handshake: Mutex::new(None),
        }
    }

    /// Creates a provider bound to an explicit `acdd-code` binary path.
    #[cfg(any(test, feature = "test-support"))]
    #[must_use]
    pub fn with_binary(root: PathBuf, db: PathBuf, binary: PathBuf) -> Self {
        Self {
            root,
            db,
            explicit_binary: Some(binary),
            timeout: acdd_core::contracts::limits::QueryBudgetClass::WorkspaceScan.duration(),
            verified_handshake: Mutex::new(None),
        }
    }

    #[cfg(test)]
    fn with_timeout(mut self, timeout: Duration) -> Self {
        self.timeout = timeout;
        self
    }

    fn resolve_binary(&self) -> Result<PathBuf, AcddError> {
        match &self.explicit_binary {
            Some(path) if path.is_file() => Ok(path.clone()),
            Some(path) => Err(AcddError::new(
                ErrorCode::SiblingBinaryMissing,
                format!(
                    "configured code provider binary '{}' does not exist",
                    path.display()
                ),
            )),
            None => discover_code_provider_binary(),
        }
    }

    /// Validates the remote `acdd-code` protocol and `ENGINE_SCHEMA_VERSION` handshake once per instance.
    pub fn verify_handshake(&self) -> Result<CodeHandshake, AcddError> {
        if let Ok(guard) = self.verified_handshake.lock() {
            if let Some(hs) = *guard {
                return Ok(hs);
            }
        }
        let expected = CodeHandshake::current()?;
        let binary = self.resolve_binary()?;
        let resp = self.run_oneshot(
            &binary,
            "stdio-oneshot",
            &CodeRequest::Handshake { client: expected },
        )?;
        match resp {
            CodeResponse::Handshake { server } => {
                server.check_compatibility(&expected)?;
                if let Ok(mut guard) = self.verified_handshake.lock() {
                    *guard = Some(server);
                }
                Ok(server)
            }
            CodeResponse::Error { code, message } => Err(map_provider_error(&code, &message)),
            other => Err(AcddError::new(
                ErrorCode::CodeProviderVersionSkew,
                format!("unexpected handshake response from acdd-code: {other:?}"),
            )),
        }
    }

    fn build_provider_command(&self, binary: &Path, subcommand: &str) -> Command {
        let mut cmd = Command::new(binary);
        cmd.arg("--root").arg(&self.root);
        let default_db = acdd_core::config::resolve_code_db_path(&self.root, None);
        if self.db != default_db {
            cmd.arg("--db").arg(&self.db);
        }
        cmd.arg(subcommand)
            .current_dir(&self.root)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        let cache_dir = std::env::var_os("ACDD_EXTRACTION_CACHE_DIR");
        for (key, _) in std::env::vars_os() {
            if key.to_str().is_some_and(|k| k.starts_with("ACDD_")) {
                cmd.env_remove(key);
            }
        }
        if let Some(dir) = cache_dir {
            cmd.env("ACDD_EXTRACTION_CACHE_DIR", dir);
        }
        cmd
    }

    fn spawn_stderr_drain(stderr: Option<std::process::ChildStderr>) -> Option<JoinHandle<String>> {
        stderr.map(|mut err_pipe| {
            std::thread::spawn(move || {
                let mut buf = Vec::new();
                if let Err(err) = (&mut err_pipe).take(MAX_STDERR_BYTES).read_to_end(&mut buf) {
                    return format!("(failed reading stderr: {err})");
                }
                drop(std::io::copy(&mut err_pipe, &mut std::io::sink()));
                String::from_utf8_lossy(&buf).into_owned()
            })
        })
    }

    fn spawn_frame_reader(
        stdout: std::process::ChildStdout,
        expected_frames: usize,
    ) -> mpsc::Receiver<Result<Vec<CodeResponse>, AcddError>> {
        let (frame_tx, frame_rx) = mpsc::channel();
        std::thread::spawn(move || {
            let mut reader = BufReader::new(stdout);
            let mut frames = Vec::with_capacity(expected_frames);
            for _ in 0..expected_frames {
                match read_ndjson_frame::<_, CodeResponse>(&mut reader, MAX_CODE_RPC_FRAME_BYTES) {
                    Ok(Some(resp)) => frames.push(resp),
                    Ok(None) => break,
                    Err(err) => {
                        drop(frame_tx.send(Err(err)));
                        return;
                    }
                }
            }
            drop(frame_tx.send(Ok(frames)));
        });
        frame_rx
    }

    fn run_frames(
        &self,
        binary: &Path,
        subcommand: &str,
        requests: &[&CodeRequest],
    ) -> Result<Vec<CodeResponse>, AcddError> {
        let mut cmd = self.build_provider_command(binary, subcommand);
        let mut child = cmd.spawn().map_err(|err| {
            AcddError::new(
                ErrorCode::SiblingBinaryMissing,
                format!("failed to spawn '{}': {err}", binary.display()),
            )
        })?;
        // Drain stderr concurrently (capped in memory, remaining discarded) to prevent pipe deadlock.
        let stderr_handle = Self::spawn_stderr_drain(child.stderr.take());
        let deadline = Instant::now() + self.timeout;
        let write_err = child.stdin.take().and_then(|mut stdin| {
            requests
                .iter()
                .find_map(|req| write_ndjson_frame(&mut stdin, req, MAX_CODE_RPC_FRAME_BYTES).err())
        });
        let Some(stdout) = child.stdout.take() else {
            let s = reap_and_stderr(&mut child, stderr_handle);
            return Err(AcddError::new(
                ErrorCode::StorageError,
                format!("acdd-code stdout pipe missing{s}"),
            ));
        };
        let frame_rx = Self::spawn_frame_reader(stdout, requests.len());
        let remaining = deadline.saturating_duration_since(Instant::now());
        let frames_res = match frame_rx.recv_timeout(remaining) {
            Ok(res) => res,
            Err(_) => {
                let s = reap_and_stderr(&mut child, stderr_handle);
                return Err(AcddError::new(
                    ErrorCode::StorageError,
                    format!(
                        "acdd-code timed out after {}ms{s}",
                        self.timeout.as_millis()
                    ),
                ));
            }
        };
        let mut poll_step = 0u32;
        let status = loop {
            match child.try_wait() {
                Ok(Some(st)) => break st,
                Ok(None) if Instant::now() >= deadline => {
                    let s = reap_and_stderr(&mut child, stderr_handle);
                    return Err(AcddError::new(
                        ErrorCode::StorageError,
                        format!(
                            "acdd-code timed out after {}ms{s}",
                            self.timeout.as_millis()
                        ),
                    ));
                }
                Ok(None) => {
                    if poll_step == 0 {
                        std::thread::yield_now();
                    } else {
                        let sleep_us = (100u64 << (poll_step - 1).min(5)).min(2_000);
                        std::thread::sleep(Duration::from_micros(sleep_us));
                    }
                    poll_step = poll_step.saturating_add(1);
                }
                Err(err) => {
                    let suffix = reap_and_stderr(&mut child, stderr_handle);
                    return Err(AcddError::new(
                        ErrorCode::StorageError,
                        format!("wait acdd-code: {err}{suffix}"),
                    ));
                }
            }
        };
        let stderr_suffix = stderr_handle
            .and_then(|h| h.join().ok())
            .filter(|s| !s.trim().is_empty())
            .map_or_else(String::new, |s| format!("; stderr: {}", s.trim()));
        if let Ok(frames) = frames_res {
            if !frames.is_empty()
                && (write_err.is_none()
                    || matches!(frames.first(), Some(CodeResponse::Error { .. })))
            {
                return Ok(frames);
            }
            if let Some(err) = write_err {
                return Err(AcddError::new(
                    err.code,
                    format!("{}{stderr_suffix}", err.message),
                ));
            }
            return Err(AcddError::new(
                ErrorCode::StorageError,
                format!("acdd-code exited ({status}) with empty response{stderr_suffix}"),
            ));
        }
        if let Some(err) = write_err {
            return Err(AcddError::new(
                err.code,
                format!("{}{stderr_suffix}", err.message),
            ));
        }
        let frames = frames_res
            .map_err(|err| AcddError::new(err.code, format!("{}{stderr_suffix}", err.message)))?;
        if frames.is_empty() {
            return Err(AcddError::new(
                ErrorCode::StorageError,
                format!("acdd-code exited ({status}) with empty response{stderr_suffix}"),
            ));
        }
        Ok(frames)
    }

    fn run_oneshot(
        &self,
        binary: &Path,
        subcommand: &str,
        request: &CodeRequest,
    ) -> Result<CodeResponse, AcddError> {
        let mut frames = self.run_frames(binary, subcommand, &[request])?;
        Ok(frames.remove(0))
    }
}

impl CodeProviderClient for SubprocessCodeProvider {
    fn call(&self, request: &CodeRequest) -> Result<CodeResponse, AcddError> {
        if matches!(request, CodeRequest::Handshake { .. }) {
            let server = self.verify_handshake()?;
            return Ok(CodeResponse::Handshake { server });
        }
        let already_verified = self
            .verified_handshake
            .lock()
            .ok()
            .and_then(|g| *g)
            .is_some();
        let binary = self.resolve_binary()?;
        let is_readonly_fast_path = matches!(
            request,
            CodeRequest::EditPulse { .. } | CodeRequest::HookProbe { .. }
        );
        let resp = if already_verified {
            let subcommand = if matches!(request, CodeRequest::HookProbe { .. }) {
                "hook-probe"
            } else {
                "stdio-oneshot"
            };
            self.run_oneshot(&binary, subcommand, request)?
        } else if is_readonly_fast_path {
            let expected = CodeHandshake::current()?;
            let hs_req = CodeRequest::Handshake { client: expected };
            let mut frames = self.run_frames(&binary, "stdio-serve", &[&hs_req, request])?;
            match frames.remove(0) {
                CodeResponse::Handshake { server } => {
                    server.check_compatibility(&expected)?;
                    if let Ok(mut guard) = self.verified_handshake.lock() {
                        *guard = Some(server);
                    }
                }
                CodeResponse::Error { code, message } => {
                    return Err(map_provider_error(&code, &message));
                }
                other => {
                    return Err(AcddError::new(
                        ErrorCode::CodeProviderVersionSkew,
                        format!("unexpected handshake response from acdd-code: {other:?}"),
                    ));
                }
            }
            frames.into_iter().next().ok_or_else(|| {
                AcddError::new(
                    ErrorCode::StorageError,
                    "acdd-code stdio-serve exited after handshake without answering request",
                )
            })?
        } else {
            self.verify_handshake()?;
            self.run_oneshot(&binary, "stdio-oneshot", request)?
        };
        match resp {
            CodeResponse::Error { code, message } => Err(map_provider_error(&code, &message)),
            ok => Ok(ok),
        }
    }
}

#[cfg(test)]
pub(super) struct TestDirGuard(pub(super) PathBuf);

#[cfg(test)]
impl Drop for TestDirGuard {
    fn drop(&mut self) {
        drop(std::fs::remove_dir_all(&self.0));
    }
}

#[cfg(test)]
pub(super) fn test_git(dir: &Path, args: &[&str]) {
    let env = [
        ("GIT_AUTHOR_NAME", "t"),
        ("GIT_AUTHOR_EMAIL", "t@t"),
        ("GIT_COMMITTER_NAME", "t"),
        ("GIT_COMMITTER_EMAIL", "t@t"),
    ];
    acdd_core::git::run_git_raw(dir, args, None, &env, None)
        .unwrap_or_else(|e| panic!("git {args:?}: {e}"));
}

#[cfg(test)]
pub(super) fn init_primary_and_linked_worktree(prefix: &str) -> (TestDirGuard, PathBuf, PathBuf) {
    let base = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join(format!("target/{prefix}-{}", std::process::id()));
    drop(std::fs::remove_dir_all(&base));
    let guard = TestDirGuard(base.clone());
    let primary = base.join("primary");
    let linked = base.join("linked");
    std::fs::create_dir_all(&primary).expect("mkdir primary");
    (guard, primary, linked)
}

#[cfg(test)]
pub(super) fn commit_and_add_linked_worktree(primary: &Path, linked: &Path) {
    test_git(primary, &["init", "-b", "main"]);
    test_git(primary, &["add", "."]);
    test_git(primary, &["commit", "-m", "init"]);
    test_git(
        primary,
        &["worktree", "add", "-b", "wt", linked.to_str().unwrap()],
    );
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn provider_salt_discovery_and_error_mapping_matrix() {
        let missing = resolve_binary_in(None, Some(OsStr::new(""))).unwrap_err();
        assert_eq!(missing.code, ErrorCode::SiblingBinaryMissing);

        let layout = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join(format!("target/acdd-layout-{}", std::process::id()));
        drop(std::fs::remove_dir_all(&layout));
        let _layout_guard = TestDirGuard(layout.clone());
        let profile = layout.join("target/debug");
        let bin = profile.join(format!(
            "{CODE_PROVIDER_BIN}{}",
            std::env::consts::EXE_SUFFIX
        ));
        let deps_dir = profile.join("deps");
        let out_dir = profile.join("build/pkg-hash/out");
        let nested_out_dir = profile.join("build/pkg/hash/out");
        for dir in [&deps_dir, &out_dir, &nested_out_dir] {
            std::fs::create_dir_all(dir).expect("mkdir");
        }
        std::fs::write(&bin, b"").expect("bin");
        // Non-executable file must be rejected on Unix before chmod +x.
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            assert_eq!(
                resolve_binary_in(Some(&deps_dir), Some(OsStr::new("/usr/bin:/bin")))
                    .unwrap_err()
                    .code,
                ErrorCode::SiblingBinaryMissing
            );
            std::fs::set_permissions(&bin, std::fs::Permissions::from_mode(0o755)).expect("chmod");
        }
        for dir in [&deps_dir, &out_dir, &nested_out_dir] {
            let found = resolve_binary_in(Some(dir), Some(OsStr::new("/usr/bin:/bin"))).unwrap();
            assert_eq!(found, bin);
        }
        // Relative or empty PATH entries (and relative exe_dir) must never execute `./acdd-code`.
        let rel_profile = Path::new("target/debug");
        assert_eq!(
            resolve_binary_in(Some(rel_profile), Some(OsStr::new("")))
                .unwrap_err()
                .code,
            ErrorCode::SiblingBinaryMissing
        );
        for unsafe_path in [":", ".:", "target/debug", "./target/debug", "/nonexistent:"] {
            assert_eq!(
                resolve_binary_in(None, Some(OsStr::new(unsafe_path)))
                    .unwrap_err()
                    .code,
                ErrorCode::SiblingBinaryMissing,
                "unsafe PATH '{unsafe_path}' must not resolve relative binary"
            );
        }

        let provider = SubprocessCodeProvider::with_binary(
            PathBuf::from("."),
            PathBuf::from(".acdd/code-map.sqlite"),
            PathBuf::from("/nonexistent/acdd-code-missing"),
        );
        assert_eq!(
            provider.verify_handshake().unwrap_err().code,
            ErrorCode::SiblingBinaryMissing
        );

        let fallback = acdd_core::config::Adapter::default();
        let resolved_same =
            resolve_worktree_adapter(Path::new("."), Path::new("."), &fallback).unwrap();
        let expected_local = acdd_core::config::load_adapter(Path::new("."), None).unwrap();
        assert_eq!(resolved_same.docs, expected_local.docs);
        let missing_wt = Path::new("/nonexistent/acdd-wt-missing");
        let resolved_missing =
            resolve_worktree_adapter(Path::new("."), missing_wt, &fallback).unwrap();
        assert_eq!(resolved_missing.digest, fallback.digest);
        let wt_provider = code_provider_for(Path::new("."), missing_wt, None);
        assert_eq!(
            wt_provider.db,
            acdd_core::config::resolve_code_db_path(missing_wt, None)
        );
        assert_eq!(wt_provider.root, missing_wt.to_path_buf());

        let cases = [
            (
                "CODE_PROVIDER_VERSION_SKEW",
                ErrorCode::CodeProviderVersionSkew,
            ),
            ("SIBLING_BINARY_MISSING", ErrorCode::SiblingBinaryMissing),
            ("AMBIGUOUS_SELECTOR", ErrorCode::AmbiguousSelector),
            (
                ErrorCode::WorkflowSchemaInvalid.as_str(),
                ErrorCode::WorkflowSchemaInvalid,
            ),
            ("OTHER", ErrorCode::StorageError),
        ];
        for (raw, expected) in cases {
            assert_eq!(map_provider_error(raw, "msg").code, expected);
        }

        let services = crate::state_bridge::WorkspaceServices::with_providers(
            PathBuf::from("."),
            PathBuf::from("."),
            None,
            Some(PathBuf::from(".acdd/code-map.sqlite")),
            std::sync::Arc::new(acdd_core::config::Adapter::default()),
            std::sync::Arc::new(
                acdd_core::ports::CompositeDomainProvider::with_module_flags(
                    Vec::new(),
                    std::collections::BTreeMap::new(),
                )
                .expect("empty composite provider"),
            ),
        );
        let svc_provider = services.code_provider();
        assert_eq!(svc_provider.root, PathBuf::from("."));
        assert_eq!(svc_provider.db, PathBuf::from("./.acdd/code-map.sqlite"));

        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let d = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
                .join(format!("target/acdd-prov-{}", std::process::id()));
            drop(std::fs::remove_dir_all(&d));
            std::fs::create_dir_all(&d).expect("mkdir");
            let hs = CodeHandshake::current().expect("handshake");
            let ok = format!("{{\"kind\":\"handshake\",\"server\":{{\"protocol_version\":{},\"engine_schema_version\":{}}}}}", hs.protocol_version, hs.engine_schema_version);
            let bad = ok.replace(
                &hs.engine_schema_version.to_string(),
                &(hs.engine_schema_version + 1).to_string(),
            );
            let cases = [
                ("skew", format!("read _; printf '%s\\n' '{bad}'"), "CodeProviderVersionSkew"),
                ("err", format!("while IFS= read -r l; do case \"$l\" in *handshake*) printf '%s\\n' '{ok}';; *) printf '%s\\n' '{{\"kind\":\"error\",\"code\":\"AMBIGUOUS_SELECTOR\",\"message\":\"boom\"}}';; esac; done"), "AmbiguousSelector"),
                ("over", format!("read _; printf '%{}s\\n' '' | tr ' ' x", MAX_CODE_RPC_FRAME_BYTES + 16), "WorkflowSchemaInvalid"),
                ("hang", "sleep 5".to_owned(), "timed out"),
                ("linger", format!("read _; printf '%s\\n' '{ok}'; sleep 5"), "timed out"),
                ("flood", format!("read _; head -c 200000 /dev/zero | tr '\\0' e >&2; printf '%s\\n' '{ok}'"), ""),
                ("early", "echo early-boom >&2; exit 1".to_owned(), "early-boom"),
            ];
            for (n, body, want) in cases {
                let b = d.join(n);
                std::fs::write(&b, format!("#!/bin/sh\n{body}\n")).expect("write");
                std::fs::set_permissions(&b, std::fs::Permissions::from_mode(0o755))
                    .expect("chmod");
                let ms = if n == "hang" || n == "linger" {
                    150
                } else {
                    2000
                };
                let p = SubprocessCodeProvider::with_binary(d.to_path_buf(), d.join("db"), b)
                    .with_timeout(Duration::from_millis(ms));
                let r = if n == "err" {
                    p.call(&CodeRequest::Overview { path: None }).map(|_| ())
                } else {
                    p.verify_handshake().map(|_| ())
                };
                assert!(
                    want.is_empty() && r.is_ok() || format!("{:?}", r.unwrap_err()).contains(want),
                    "{n}"
                );
            }
            drop(std::fs::remove_dir_all(&d));
        }
    }

    #[test]
    fn subprocess_linked_overlay_observe_is_lock_free_and_tracks_generation() {
        use acdd_core::contracts::ids::{GateId, NodeCursor, RunId};
        use acdd_core::path_policy::WorkspacePathPolicy;
        use acdd_core::ports::code_client::{
            DomainCheckSpecWire, EffectiveAdapterWire, LintCheckParamsWire,
        };
        use acdd_core::ports::{DomainCheckOutcome, DomainCheckReq, FreshnessObservation};

        fn parse_salt_field<'a>(salt: &'a str, key: &str) -> &'a str {
            salt.split(';')
                .find_map(|p| p.strip_prefix(key).and_then(|v| v.strip_prefix('=')))
                .unwrap_or_else(|| panic!("missing {key} in {salt}"))
        }
        fn list_rel_tree(root: &Path) -> Vec<String> {
            let mut out = Vec::new();
            let mut stack = vec![root.to_path_buf()];
            while let Some(dir) = stack.pop() {
                if let Ok(rd) = std::fs::read_dir(&dir) {
                    for ent in rd.flatten() {
                        let p = ent.path();
                        if p.is_dir() {
                            stack.push(p);
                        } else if let Ok(rel) = p.strip_prefix(root) {
                            out.push(rel.to_string_lossy().replace('\\', "/"));
                        }
                    }
                }
            }
            out.sort();
            out
        }

        let (_cleanup, primary, linked) = init_primary_and_linked_worktree("acdd-linked-subproc");
        std::fs::create_dir_all(primary.join("src")).expect("mkdir");
        std::fs::write(primary.join("acdd.yaml"), "roots:\n  - src\n").expect("cfg");
        std::fs::write(primary.join("src/lib.rs"), "pub fn a() -> i32 { 1 }\n").expect("lib");
        commit_and_add_linked_worktree(&primary, &linked);

        let prov_primary = code_provider_for(&primary, &primary, None);
        match prov_primary
            .call(&CodeRequest::Build {
                output: None,
                adapter_path: None,
                full: false,
            })
            .expect("primary build")
        {
            CodeResponse::Build(_) => {}
            other => panic!("unexpected build resp: {other:?}"),
        }

        let adapter = acdd_core::config::load_adapter(&linked, None).expect("adapter");
        let adapter_wire = EffectiveAdapterWire::from_adapter(&adapter);
        let req = DomainCheckReq {
            run_id: RunId::new("r1").unwrap(),
            node_cursor: NodeCursor::root(vec![GateId::new("lint").unwrap()]).unwrap(),
            gate_id: GateId::new("lint").unwrap(),
            workspace_root: primary.clone(),
            worktree: linked.clone(),
            admitted_scope: vec!["src/lib.rs".to_owned()],
            changed_paths: vec!["src/lib.rs".to_owned()],
            test_target: None,
            path_policy: WorkspacePathPolicy::default(),
            baseline_ref: Some("HEAD".to_owned()),
            node_tags: Vec::new(),
            deferred_public_seams: Vec::new(),
            candidate_tree: None,
            gate_trees: BTreeMap::new(),
        };
        let lint_spec = DomainCheckSpecWire::LintLint(LintCheckParamsWire::default());
        let prov_linked = code_provider_for(&primary, &linked, None);

        std::fs::write(linked.join("src/lib.rs"), "pub fn a() -> i32 { 2 }\n").expect("edit 1");
        let salt1 = match prov_linked
            .call(&CodeRequest::RunDomainCheck {
                spec: lint_spec.clone(),
                adapter: adapter_wire.clone(),
                req: req.clone(),
            })
            .expect("lint 1")
        {
            CodeResponse::DomainCheckOutcome(DomainCheckOutcome::Passed {
                execution_digest_salt: Some(s),
                ..
            }) => s,
            other => panic!("unexpected lint 1 resp: {other:?}"),
        };
        let oid1 = parse_salt_field(&salt1, "base_tree_oid").to_owned();
        let gen1 = parse_salt_field(&salt1, "overlay_generation").to_owned();
        assert!(!oid1.is_empty());
        assert!(!gen1.is_empty());

        // Delete primary lock and composed overlay cache/lock; ObserveFreshness must recreate NONE.
        let primary_acdd = primary.join(".acdd");
        let primary_lock = primary_acdd.join("code-map.sqlite.lock");
        drop(std::fs::remove_file(&primary_lock));
        let overlays_dir = primary_acdd.join("overlays");
        if let Ok(rd) = std::fs::read_dir(&overlays_dir) {
            for ent in rd.flatten() {
                let name = ent.file_name().to_string_lossy().into_owned();
                if name.ends_with(".composed.sqlite") || name.ends_with(".composed.sqlite.lock") {
                    drop(std::fs::remove_file(ent.path()));
                }
            }
        }
        let before_primary = list_rel_tree(&primary_acdd);
        let before_linked = list_rel_tree(&linked);
        let obs_salt = match prov_linked
            .call(&CodeRequest::ObserveFreshness {
                spec: lint_spec.clone(),
                adapter: adapter_wire.clone(),
                req: req.clone(),
            })
            .expect("observe 1")
        {
            CodeResponse::FreshnessObservation(FreshnessObservation::Passed {
                execution_digest_salt: Some(s),
                ..
            }) => s,
            other => panic!("unexpected observe 1 resp: {other:?}"),
        };
        let after_primary = list_rel_tree(&primary_acdd);
        let after_linked = list_rel_tree(&linked);
        assert_eq!(parse_salt_field(&obs_salt, "base_tree_oid"), oid1.as_str());
        assert_eq!(
            parse_salt_field(&obs_salt, "overlay_generation"),
            gen1.as_str()
        );
        assert!(!primary_lock.exists(), "observe recreated primary .lock");
        assert_eq!(before_primary, after_primary, "observe mutated .acdd tree");
        assert_eq!(before_linked, after_linked, "observe mutated linked tree");

        std::fs::write(linked.join("src/lib.rs"), "pub fn a() -> i32 { 3 }\n").expect("edit 2");
        let salt2 = match prov_linked
            .call(&CodeRequest::RunDomainCheck {
                spec: lint_spec.clone(),
                adapter: adapter_wire.clone(),
                req: req.clone(),
            })
            .expect("lint 2")
        {
            CodeResponse::DomainCheckOutcome(DomainCheckOutcome::Passed {
                execution_digest_salt: Some(s),
                ..
            }) => s,
            other => panic!("unexpected lint 2 resp: {other:?}"),
        };
        let gen2 = parse_salt_field(&salt2, "overlay_generation").to_owned();
        assert_ne!(salt1, salt2);
        assert_eq!(parse_salt_field(&salt2, "base_tree_oid"), oid1.as_str());
        assert_ne!(gen2.as_str(), gen1.as_str());

        let obs_salt2 = match prov_linked
            .call(&CodeRequest::ObserveFreshness {
                spec: lint_spec,
                adapter: adapter_wire,
                req,
            })
            .expect("observe 2")
        {
            CodeResponse::FreshnessObservation(FreshnessObservation::Passed {
                execution_digest_salt: Some(s),
                ..
            }) => s,
            other => panic!("unexpected observe 2 resp: {other:?}"),
        };
        assert_eq!(parse_salt_field(&obs_salt2, "base_tree_oid"), oid1.as_str());
        assert_eq!(
            parse_salt_field(&obs_salt2, "overlay_generation"),
            gen2.as_str()
        );
    }
}
