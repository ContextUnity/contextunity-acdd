use acdd_core::config::SpecConfig;
use acdd_core::contracts::ids::{
    CommitOid, RunId, RunName, SubtaskRef, TaskRef, TreeOid, WorkerId,
};
use acdd_core::contracts::schema::{AdditionalPropertiesDef, SchemaDef};
use acdd_core::errors::{AcddError, ErrorCode};
use acdd_core::git::git_command;
use acdd_core::ports::{
    ActionCapability, CheckCapability, CompositeDomainProvider, ContextCapability, DomainActionReq,
    DomainActionResult, DomainCapabilities, DomainCheckOutcome, DomainCheckReq, DomainContextReq,
    DomainProvider, DomainToolDef, DomainToolOutput, DomainToolReq,
};
use acdd_core::response::ResponsePolicy;
use acdd_core::spec::{
    materialize_ephemeral_goal_spec_with_options, InvariantsState, SubtaskStatus,
};
use acdd_core::subsystems::{SubsystemId, SubsystemRegistry};
use acdd_state::context::ClaimResp;
use acdd_state::git_ops::commit::current_head_commit;
use acdd_state::types::{
    GateNodeRecord, IsolationMode, NodeKind, NodeStatus, RunGraphSnapshot, RunRecord, RunStatus,
    RunTombstoneRecord, StoragePreconditions, SubmitAction, SubtaskRecord, TaskDependencyRecord,
    TerminalStatus,
};
use acdd_state::usecases::dto::{
    ClaimReq, ClearReq, StartReq, StartResp, SubmitReq, SubmitResp, VerifyReq, VerifyResp,
};
use acdd_state::usecases::{StateCommand, StateCommandOutput, StateEngine, StateEngineConfig};
use acdd_state::workflow::{resolve_optional_workflow_ref_with_dirs, CommandDef};
use serde_json::{json, Value};
use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::Arc;
use tempfile::TempDir;

/// Lightweight [`DomainProvider`] stub parameterized by domain id and capabilities.
pub struct StubDomainProvider {
    id: String,
    caps: DomainCapabilities,
}

impl StubDomainProvider {
    pub fn new(id: impl Into<String>, caps: DomainCapabilities) -> Self {
        Self {
            id: id.into(),
            caps,
        }
    }
}

impl DomainProvider for StubDomainProvider {
    fn domain_id(&self) -> &str {
        &self.id
    }

    fn capabilities(&self) -> DomainCapabilities {
        self.caps.clone()
    }

    fn execute_action(
        &self,
        _action: &str,
        _params: &Value,
        _idempotency_key: &str,
        _req: &DomainActionReq,
    ) -> Result<DomainActionResult, AcddError> {
        Ok(DomainActionResult {
            summary: "ok".to_owned(),
            output: json!({}),
        })
    }

    fn run_check(
        &self,
        _check: &str,
        _params: &Value,
        _req: &DomainCheckReq,
    ) -> Result<DomainCheckOutcome, AcddError> {
        Ok(DomainCheckOutcome::Passed {
            summary: "ok".to_owned(),
            diagnostics: Vec::new(),
            execution_digest_salt: None,
        })
    }

    fn provide_context(&self, _lens: &str, _req: &DomainContextReq) -> Result<Value, AcddError> {
        Ok(json!({}))
    }

    fn call_tool(
        &self,
        _tool: &str,
        _args: &Value,
        _req: &DomainToolReq,
    ) -> Result<DomainToolOutput, AcddError> {
        Ok(DomainToolOutput::Json(json!({"ok": true})))
    }
}

pub struct MockHttpProvider {
    tool_calls: AtomicUsize,
    action_calls: AtomicUsize,
    lookup_calls: AtomicUsize,
    unsalted_check: AtomicBool,
    fail_check: AtomicBool,
    index_gen: AtomicUsize,
    assert_repo_lock_free: std::sync::Mutex<Option<PathBuf>>,
    seen_check_paths: std::sync::Mutex<BTreeMap<String, Vec<String>>>,
}

impl MockHttpProvider {
    pub fn new() -> Self {
        Self {
            tool_calls: AtomicUsize::new(0),
            action_calls: AtomicUsize::new(0),
            lookup_calls: AtomicUsize::new(0),
            unsalted_check: AtomicBool::new(false),
            fail_check: AtomicBool::new(false),
            index_gen: AtomicUsize::new(0),
            assert_repo_lock_free: std::sync::Mutex::new(None),
            seen_check_paths: std::sync::Mutex::default(),
        }
    }

    /// Changed paths the engine handed to the last run of `check`, if it ran.
    pub fn seen_check_paths(&self, check: &str) -> Option<Vec<String>> {
        self.seen_check_paths.lock().unwrap().get(check).cloned()
    }

    pub fn set_assert_repo_lock_free(&self, lock_path: PathBuf) {
        *self.assert_repo_lock_free.lock().unwrap() = Some(lock_path);
    }

    pub fn set_unsalted_check(&self, v: bool) {
        self.unsalted_check.store(v, Ordering::SeqCst);
    }
    pub fn set_fail_check(&self, v: bool) {
        self.fail_check.store(v, Ordering::SeqCst);
    }
    pub fn set_index_gen(&self, v: usize) {
        self.index_gen.store(v, Ordering::SeqCst);
    }
    pub fn index_gen(&self) -> usize {
        self.index_gen.load(Ordering::SeqCst)
    }
    pub fn tool_calls(&self) -> usize {
        self.tool_calls.load(Ordering::SeqCst)
    }
    pub fn action_calls(&self) -> usize {
        self.action_calls.load(Ordering::SeqCst)
    }
    pub fn lookup_calls(&self) -> usize {
        self.lookup_calls.load(Ordering::SeqCst)
    }

    fn evaluate_check(&self) -> DomainCheckOutcome {
        if self.fail_check.load(Ordering::SeqCst) {
            return DomainCheckOutcome::Failed {
                summary: "headers check failed".to_owned(),
                diagnostics: vec!["live endpoint unhealthy".to_owned()],
            };
        }
        let salt = (!self.unsalted_check.load(Ordering::SeqCst)).then(|| "http-salt-v1".to_owned());
        DomainCheckOutcome::Passed {
            summary: "headers valid".to_owned(),
            diagnostics: Vec::new(),
            execution_digest_salt: salt,
        }
    }

    /// Record the handed paths; the observing `scan` check salts over their live contents.
    fn observe_check(&self, check: &str, req: &DomainCheckReq) -> DomainCheckOutcome {
        self.seen_check_paths
            .lock()
            .unwrap()
            .insert(check.to_owned(), req.changed_paths.clone());
        let mut outcome = self.evaluate_check();
        if let (
            "scan",
            DomainCheckOutcome::Passed {
                execution_digest_salt: Some(salt),
                ..
            },
        ) = (check, &mut outcome)
        {
            for path in &req.changed_paths {
                let body = fs::read_to_string(req.worktree.join(path)).unwrap_or_default();
                salt.push_str(&format!(";{path}={body}"));
            }
        }
        outcome
    }
}

pub fn required_string_schema(field: &str) -> SchemaDef {
    let mut schema = SchemaDef::object();
    schema
        .properties
        .insert(field.to_owned(), SchemaDef::string());
    schema.required = vec![field.to_owned()];
    schema
}

pub fn strict_string_schema(field: &str) -> SchemaDef {
    let mut schema = required_string_schema(field);
    schema.additional_properties = Some(AdditionalPropertiesDef::Boolean(false));
    schema
}

pub fn empty_checks(names: &[&str]) -> Vec<CheckCapability> {
    names
        .iter()
        .map(|&name| CheckCapability {
            name: name.to_owned(),
            input_schema: SchemaDef::object(),
            observes_changed_paths: false,
        })
        .collect()
}

pub fn action_cap(
    name: &str,
    input_schema: SchemaDef,
    supports_result_lookup: bool,
) -> ActionCapability {
    ActionCapability {
        name: name.to_owned(),
        input_schema,
        mutating: true,
        supports_result_lookup,
    }
}

pub fn probe_tool(description: &str, input_schema: SchemaDef) -> DomainToolDef {
    DomainToolDef {
        name: "probe".to_owned(),
        description: description.to_owned(),
        input_schema,
        read_only: true,
    }
}

impl DomainProvider for MockHttpProvider {
    fn domain_id(&self) -> &str {
        "http"
    }

    fn capabilities(&self) -> DomainCapabilities {
        let probe_schema = strict_string_schema("url");
        let dispatch_schema = required_string_schema("target");
        DomainCapabilities {
            actions: vec![
                action_cap("dispatch", dispatch_schema.clone(), true),
                action_cap("blind_mutate", dispatch_schema, false),
            ],
            checks: {
                let mut checks = empty_checks(&["headers", "bump_gen", "scan"]);
                checks[2].observes_changed_paths = true;
                checks
            },
            context: vec![ContextCapability::simple("endpoint_summary")],
            supports_collection_context: false,
            tools: vec![probe_tool("Probe HTTP endpoint metadata", probe_schema)],
        }
    }

    fn execute_action(
        &self,
        action: &str,
        params: &Value,
        idempotency_key: &str,
        _req: &DomainActionReq,
    ) -> Result<DomainActionResult, AcddError> {
        self.action_calls.fetch_add(1, Ordering::SeqCst);
        Ok(DomainActionResult {
            summary: format!("http.{action} executed"),
            output: json!({ "idempotency_key": idempotency_key, "params": params }),
        })
    }

    fn lookup_action_result(
        &self,
        action: &str,
        idempotency_key: &str,
    ) -> Result<Option<DomainActionResult>, AcddError> {
        self.lookup_calls.fetch_add(1, Ordering::SeqCst);
        if let Some(lock_path) = self.assert_repo_lock_free.lock().unwrap().as_ref() {
            let guard = acdd_core::platform::lock::acquire_exclusive_bounded(
                lock_path,
                std::time::Duration::ZERO,
                std::time::Duration::ZERO,
            );
            assert!(
                guard.is_ok(),
                "repo.lock '{}' must be released before lookup_action_result: {:?}",
                lock_path.display(),
                guard.err()
            );
        }
        if action == "dispatch" {
            Ok(Some(DomainActionResult {
                summary: format!("recovered {action}"),
                output: json!({ "recovered_key": idempotency_key }),
            }))
        } else {
            Ok(None)
        }
    }

    fn run_check(
        &self,
        check: &str,
        _params: &Value,
        req: &DomainCheckReq,
    ) -> Result<DomainCheckOutcome, AcddError> {
        if check == "bump_gen" {
            self.index_gen.fetch_add(1, Ordering::SeqCst);
        }
        Ok(self.observe_check(check, req))
    }

    fn observe_freshness(
        &self,
        check: &str,
        _params: &Value,
        req: &DomainCheckReq,
    ) -> Result<acdd_core::ports::FreshnessObservation, AcddError> {
        let idx = self.index_gen.load(Ordering::SeqCst);
        let index_generation = (idx > 0).then(|| format!("gen-{idx}"));
        match self.observe_check(check, req) {
            DomainCheckOutcome::Passed {
                execution_digest_salt,
                ..
            } => Ok(acdd_core::ports::FreshnessObservation::Passed {
                index_generation,
                execution_digest_salt,
            }),
            DomainCheckOutcome::Failed { summary, .. } => {
                Ok(acdd_core::ports::FreshnessObservation::Failed { summary })
            }
        }
    }

    fn provide_context(&self, lens: &str, _req: &DomainContextReq) -> Result<Value, AcddError> {
        Ok(json!({ "lens": lens, "status": "ok" }))
    }

    fn call_tool(
        &self,
        tool: &str,
        args: &Value,
        req: &DomainToolReq,
    ) -> Result<DomainToolOutput, AcddError> {
        self.tool_calls.fetch_add(1, Ordering::SeqCst);
        let mut obj = serde_json::Map::new();
        obj.insert("tool".to_owned(), json!(tool));
        obj.insert(
            "url".to_owned(),
            args.get("url").cloned().unwrap_or(Value::Null),
        );
        obj.insert("status".to_owned(), json!(200));
        if let Some(ref wt) = req.worktree {
            obj.insert(
                "worktree".to_owned(),
                json!(wt.to_string_lossy().into_owned()),
            );
        }
        Ok(DomainToolOutput::Json(Value::Object(obj)))
    }
}

pub fn make_temp_dir(label: &str) -> TempDir {
    tempfile::Builder::new()
        .prefix(&format!("acdd-usecases-{label}-"))
        .tempdir()
        .expect("create tempdir")
}

pub fn git_ok(dir: &Path, args: &[&str]) -> String {
    let out = git_command(dir, args).expect("spawn git");
    assert!(
        out.status.success(),
        "git {args:?} in '{}' failed:\nstdout: {}\nstderr: {}",
        dir.display(),
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );
    String::from_utf8_lossy(&out.stdout).trim_end().to_owned()
}

pub fn init_git_repo(dir: &Path, branch: &str) -> CommitOid {
    fs::create_dir_all(dir).expect("create repo dir");
    git_ok(dir, &["init", "-b", branch]);
    git_ok(dir, &["config", "user.email", "test@contextunity.local"]);
    git_ok(dir, &["config", "user.name", "ACDD Test"]);
    git_ok(dir, &["config", "commit.gpgsign", "false"]);
    fs::create_dir_all(dir.join("src")).unwrap();
    fs::write(dir.join("README.md"), "# Test Repo\n").unwrap();
    fs::write(dir.join("src/lib.rs"), "pub fn base() -> i32 { 1 }\n").unwrap();
    fs::write(dir.join(".gitignore"), ".acdd/\n.worktrees/\n").unwrap();
    git_ok(dir, &["add", "README.md", "src/lib.rs", ".gitignore"]);
    git_ok(dir, &["commit", "-m", "initial commit"]);
    current_head_commit(dir).expect("initial head commit")
}

pub fn default_collections() -> BTreeMap<String, SpecConfig> {
    BTreeMap::from([(
        "milestones".to_owned(),
        SpecConfig {
            path: Some("docs/milestones".to_owned()),
            prefixes: vec!["AC".to_owned(), "M".to_owned()],
            ..Default::default()
        },
    )])
}

pub fn base_config(root: &Path) -> StateEngineConfig {
    StateEngineConfig {
        workspace_root: root.to_path_buf(),
        worktree: root.to_path_buf(),
        state_db_override: None,
        code_db_path: None,
        spec_collections: default_collections(),
        workflows_dirs: Vec::new(),
        linked_workspaces: BTreeMap::new(),
        modules: SubsystemRegistry::default(),
        response_policy: ResponsePolicy::default(),
        retain_traces: 5,
        max_snapshot_file_bytes: None,
        allowed_binary_extensions: None,
        claim_envelope_budget: None,
    }
}

pub fn build_provider_with_mock(
    modules: &SubsystemRegistry,
) -> (Arc<MockHttpProvider>, Arc<CompositeDomainProvider>) {
    build_provider_with_budget_spans(modules, None)
}

struct StubCodeClaimsProvider;

impl DomainProvider for StubCodeClaimsProvider {
    fn domain_id(&self) -> &str {
        "code"
    }

    fn capabilities(&self) -> DomainCapabilities {
        DomainCapabilities {
            actions: Vec::new(),
            checks: vec![CheckCapability {
                name: "claims".to_owned(),
                input_schema: SchemaDef::object(),
                observes_changed_paths: false,
            }],
            context: Vec::new(),
            supports_collection_context: false,
            tools: Vec::new(),
        }
    }

    fn execute_action(
        &self,
        action: &str,
        _params: &Value,
        _idempotency_key: &str,
        _req: &DomainActionReq,
    ) -> Result<DomainActionResult, AcddError> {
        Err(AcddError::new(
            ErrorCode::DomainCapabilityUnavailable,
            format!("unsupported stub code action '{action}'"),
        ))
    }

    fn run_check(
        &self,
        check: &str,
        params: &Value,
        _req: &DomainCheckReq,
    ) -> Result<DomainCheckOutcome, AcddError> {
        if check != "claims" {
            return Err(AcddError::new(
                ErrorCode::DomainCapabilityUnavailable,
                format!("unsupported stub code check '{check}'"),
            ));
        }
        let held: Vec<String> = params
            .get("symbols")
            .and_then(Value::as_array)
            .into_iter()
            .flatten()
            .enumerate()
            .filter_map(|(idx, e)| {
                let s = e
                    .as_str()
                    .or_else(|| e.get("symbol").and_then(Value::as_str))?;
                (s.contains("missing") || s.contains("unresolved") || s.contains("renamed"))
                    .then(|| format!("[CLAIM_HELD] [claim:{idx}] unresolved symbol '{s}'"))
            })
            .collect();
        if held.is_empty() {
            Ok(DomainCheckOutcome::Passed {
                summary: "stub code.claims passed".to_owned(),
                diagnostics: Vec::new(),
                execution_digest_salt: None,
            })
        } else {
            Ok(DomainCheckOutcome::Failed {
                summary: format!("CLAIM_HELD: {} unverified symbol(s)", held.len()),
                diagnostics: held,
            })
        }
    }

    fn observe_freshness(
        &self,
        _check: &str,
        _params: &Value,
        _req: &DomainCheckReq,
    ) -> Result<acdd_core::ports::FreshnessObservation, AcddError> {
        Ok(acdd_core::ports::FreshnessObservation::Passed {
            index_generation: None,
            execution_digest_salt: None,
        })
    }

    fn provide_context(&self, lens: &str, _req: &DomainContextReq) -> Result<Value, AcddError> {
        Err(AcddError::new(
            ErrorCode::DomainCapabilityUnavailable,
            format!("unsupported stub code lens '{lens}'"),
        ))
    }
}

struct StubDocsSpecsProvider;

impl DomainProvider for StubDocsSpecsProvider {
    fn domain_id(&self) -> &str {
        "docs"
    }

    fn capabilities(&self) -> DomainCapabilities {
        DomainCapabilities {
            actions: Vec::new(),
            checks: vec![CheckCapability {
                name: "specs".to_owned(),
                input_schema: SchemaDef::object(),
                observes_changed_paths: true,
            }],
            context: Vec::new(),
            supports_collection_context: false,
            tools: Vec::new(),
        }
    }

    fn execute_action(
        &self,
        action: &str,
        _params: &Value,
        _idempotency_key: &str,
        _req: &DomainActionReq,
    ) -> Result<DomainActionResult, AcddError> {
        Err(AcddError::new(
            ErrorCode::DomainCapabilityUnavailable,
            format!("unsupported stub docs action '{action}'"),
        ))
    }

    fn run_check(
        &self,
        check: &str,
        _params: &Value,
        _req: &DomainCheckReq,
    ) -> Result<DomainCheckOutcome, AcddError> {
        if check != "specs" {
            return Err(AcddError::new(
                ErrorCode::DomainCapabilityUnavailable,
                format!("unsupported stub docs check '{check}'"),
            ));
        }
        Ok(DomainCheckOutcome::Passed {
            summary: "stub docs.specs passed".to_owned(),
            diagnostics: Vec::new(),
            execution_digest_salt: None,
        })
    }

    fn observe_freshness(
        &self,
        _check: &str,
        _params: &Value,
        _req: &DomainCheckReq,
    ) -> Result<acdd_core::ports::FreshnessObservation, AcddError> {
        Ok(acdd_core::ports::FreshnessObservation::Passed {
            index_generation: None,
            execution_digest_salt: None,
        })
    }

    fn provide_context(&self, lens: &str, _req: &DomainContextReq) -> Result<Value, AcddError> {
        Err(AcddError::new(
            ErrorCode::DomainCapabilityUnavailable,
            format!("unsupported stub docs lens '{lens}'"),
        ))
    }
}

/// Mock-provider composite that also registers a content-bound budget facts provider.
pub fn build_provider_with_budget_spans(
    modules: &SubsystemRegistry,
    budget_spans: Option<Arc<dyn acdd_core::ports::BudgetSpansProvider>>,
) -> (Arc<MockHttpProvider>, Arc<CompositeDomainProvider>) {
    let mock = Arc::new(MockHttpProvider::new());
    let mut flags = modules.domains.clone();
    flags.insert(
        "code".to_owned(),
        modules.is_subsystem_enabled(SubsystemId::Code),
    );
    flags.insert(
        "docs".to_owned(),
        modules.is_subsystem_enabled(SubsystemId::Docs),
    );
    flags.entry("http".to_owned()).or_insert(true);
    let composite = CompositeDomainProvider::with_module_flags(
        vec![
            mock.clone() as Arc<dyn DomainProvider>,
            Arc::new(StubCodeClaimsProvider) as Arc<dyn DomainProvider>,
            Arc::new(StubDocsSpecsProvider) as Arc<dyn DomainProvider>,
        ],
        flags,
    )
    .expect("build CompositeDomainProvider")
    .with_budget_spans(budget_spans);
    (mock, Arc::new(composite))
}

pub fn empty_preconditions(expected_run_generation: u64) -> StoragePreconditions {
    StoragePreconditions {
        expected_run_generation,
        expected_node_versions: Vec::new(),
        expected_claim_revision: None,
        expected_contract_revision: None,
        expected_worker_id: None,
        required_predecessor_trees: Vec::new(),
    }
}

pub fn sample_tombstone(
    run_id: &str,
    run_name: &str,
    spec_id: Option<&str>,
    status: TerminalStatus,
    archive_path: Option<&str>,
) -> RunTombstoneRecord {
    RunTombstoneRecord {
        run_id: RunId::new(run_id).unwrap(),
        run_name: RunName::new(run_name).unwrap(),
        collection: Some("milestones".to_owned()),
        workspace: "default".to_owned(),
        spec_id: spec_id.map(|s| acdd_core::contracts::ids::SpecId::new(s).unwrap()),
        title: format!("{run_name} title"),
        profile_id: acdd_core::contracts::ids::ProfileId::new("default").unwrap(),
        is_ephemeral: false,
        generation: 1,
        terminal_status: status,
        target_base: None,
        target_base_commit: None,
        archive_path: archive_path.map(str::to_owned),
        closed_commit: None,
        cleanup_pending: false,
        cleanup_manifest: Vec::new(),
        summary_json: "{}".to_owned(),
        metrics_json: "{}".to_owned(),
        closed_at: "2026-11-17T10:00:00.000Z".to_owned(),
    }
}

pub fn start_run(eng: &StateEngine, req: StartReq) -> Result<StartResp, AcddError> {
    match eng.execute(StateCommand::Start(req))? {
        StateCommandOutput::Start(resp) => Ok(*resp),
        other => panic!("expected StartResp, got {other:?}"),
    }
}

#[expect(clippy::too_many_arguments, reason = "mirrors ClaimReq fields")]
pub fn claim_node(
    eng: &StateEngine,
    rid: &str,
    node: &str,
    worker: &str,
    fp: Option<&str>,
    force: bool,
    steal_remote: bool,
    wt: Option<PathBuf>,
) -> Result<ClaimResp, AcddError> {
    match eng.execute(StateCommand::Claim(ClaimReq {
        run: Some(rid.to_owned()),
        node: Some(node.to_owned()),
        worker_id: WorkerId::new(worker).unwrap(),
        session_fingerprint: fp.map(str::to_owned),
        force,
        steal_remote,
        worktree: wt,
        detail: acdd_core::response::Detail::Compact,
    }))? {
        StateCommandOutput::Claim(resp) => Ok(*resp),
        other => panic!("expected ClaimResp, got {other:?}"),
    }
}

pub fn verify_node(
    eng: &StateEngine,
    rid: &str,
    node: &str,
    worker: &str,
    test_target: Option<&str>,
    claim_revision: Option<u32>,
) -> Result<VerifyResp, AcddError> {
    match eng.execute(StateCommand::Verify(VerifyReq {
        run: Some(rid.to_owned()),
        node: node.to_owned(),
        worker_id: Some(WorkerId::new(worker).unwrap()),
        test_target: test_target.map(str::to_owned),
        claim_revision,
        worktree: None,
    }))? {
        StateCommandOutput::Verify(resp) => Ok(resp),
        other => panic!("expected VerifyResp, got {other:?}"),
    }
}

pub fn pass_review_json(contours: &[&str], summary: &str) -> Value {
    let map: serde_json::Map<String, Value> = contours
        .iter()
        .map(|c| {
            (
                (*c).to_owned(),
                json!({
                    "applicable": true,
                    "evidence": "verified"
                }),
            )
        })
        .collect();
    json!({
        "decision": "pass",
        "contours": map,
        "summary": summary,
    })
}

pub fn pass_req(
    rid: &str,
    node: &str,
    worker: &str,
    rev: Option<u32>,
    allow_main: bool,
) -> SubmitReq {
    SubmitReq {
        run: Some(rid.to_owned()),
        node: node.to_owned(),
        action: SubmitAction::Pass,
        worker_id: WorkerId::new(worker).unwrap(),
        claim_revision: rev,
        test_target: None,
        rejection_findings: None,
        custom_evidence: None,
        verified_invariants: Vec::new(),
        summary: None,
        allow_main,
        worktree: None,
    }
}

pub fn submit_req(eng: &StateEngine, req: SubmitReq) -> Result<SubmitResp, AcddError> {
    match eng.execute(StateCommand::Submit(Box::new(req)))? {
        StateCommandOutput::Submit(resp) => Ok(*resp),
        other => panic!("expected SubmitResp, got {other:?}"),
    }
}

pub fn clear_run(eng: &StateEngine, rid: &str) {
    eng.execute(StateCommand::Clear(ClearReq {
        run: Some(rid.to_owned()),
        reason: None,
        force: true,
        purge: false,
    }))
    .unwrap();
}

pub fn write_profile(root: &Path, name: &str, yaml: &str) -> String {
    let dir = root.join(".acdd/workflows");
    fs::create_dir_all(&dir).unwrap();
    fs::write(dir.join(name), yaml).unwrap();
    format!(".acdd/workflows/{name}")
}

pub fn build_rich_graph(
    root: &Path,
    run_id_str: &str,
    isolation: IsolationMode,
) -> RunGraphSnapshot {
    let mut non_domain_modules = SubsystemRegistry::default();
    non_domain_modules.disabled.insert("code".to_owned());
    non_domain_modules.disabled.insert("docs".to_owned());
    let mut profile =
        resolve_optional_workflow_ref_with_dirs(None, None, Some(&non_domain_modules), None)
            .expect("resolve default workflow");
    for cmd in ["test", "build_check", "verify_all"] {
        profile
            .commands
            .insert(cmd.to_owned(), CommandDef::Script("true".into()));
    }
    let run_id = RunId::new(run_id_str).unwrap();
    let run_name = RunName::new("sample-run").unwrap();
    let t1 = TaskRef::new("t1").unwrap();
    let t2 = TaskRef::new("t2").unwrap();
    let spec_rel = "docs/milestones/AC-001-sample.md";
    let spec_content = materialize_ephemeral_goal_spec_with_options(
        &run_id,
        &run_name,
        "Sample goal",
        profile.workflow_id.as_str(),
        &["src/**".to_owned()],
        &[],
        true,
    )
    .expect("render spec");
    fs::create_dir_all(root.join("docs/milestones")).unwrap();
    fs::write(root.join(spec_rel), &spec_content).unwrap();

    let dummy_tree = TreeOid::new("fedcba9876543210fedcba9876543210fedcba98").unwrap();
    let run = RunRecord {
        run_id: run_id.clone(),
        run_name,
        collection: Some("milestones".to_owned()),
        workspace: "default".to_owned(),
        profile_id: profile.workflow_id.clone(),
        profile_json: serde_json::to_string(&profile).expect("serialize profile"),
        spec_path: Some(spec_rel.to_owned()),
        spec_id: None,
        spec_digest: "deadbeef".repeat(8),
        attached_specs: Vec::new(),
        is_ephemeral: false,
        isolation,
        target_base: None,
        target_base_commit: None,
        branch: None,
        worktree: Some(root.display().to_string()),
        trace_id: "0123456789abcdef0123456789abcdef"
            .parse()
            .expect("valid trace id"),
        status: RunStatus::Active,
        cancellation_reason: None,
        root_cycle_count: 0,
        generation: 1,
        created_at: "2026-11-17T10:00:00.000Z".to_owned(),
        completed_at: None,
    };

    let make_node = |node_id: &str,
                     parent_id: Option<&str>,
                     kind: NodeKind,
                     task_ref: Option<TaskRef>,
                     gate_id: &str,
                     seq_order: u32,
                     status: NodeStatus,
                     scope: Vec<String>| GateNodeRecord {
        run_id: run_id.clone(),
        node_id: acdd_core::contracts::ids::NodeId::new(node_id).unwrap(),
        parent_id: parent_id.map(|p| acdd_core::contracts::ids::NodeId::new(p).unwrap()),
        kind,
        task_ref,
        gate_id: acdd_core::contracts::ids::NodeGateId::new(gate_id).unwrap(),
        seq_order,
        status,
        node_version: 1,
        isolation,
        attempt: 0,
        cycle_count: 0,
        max_attempts: 3,
        claim_revision: 0,
        contract_revision: 1,
        worker_id: None,
        session_fingerprint: None,
        branch: None,
        worktree: Some(root.display().to_string()),
        baseline_commit: None,
        claim_tree: Some(dummy_tree.clone()),
        accepted_tree: None,
        accepted_definition_digest: None,
        tags: vec!["default".to_owned()],
        invariants: InvariantsState::default(),
        scope,
        extended_scope: Vec::new(),
        active_span_id: None,
        last_session_id: None,
        reuse_count: 0,
        last_context_tokens: None,
    };

    let nodes = vec![
        make_node(
            "tasks#0",
            None,
            NodeKind::Container,
            None,
            "tasks",
            0,
            NodeStatus::Ready,
            Vec::new(),
        ),
        make_node(
            "task:t1",
            Some("tasks#0"),
            NodeKind::Container,
            Some(t1.clone()),
            "__task__",
            1,
            NodeStatus::Ready,
            vec!["crates/a/**".to_owned()],
        ),
        make_node(
            "task:t1:build",
            Some("task:t1"),
            NodeKind::Gate,
            Some(t1.clone()),
            "build",
            2,
            NodeStatus::Ready,
            vec!["crates/a/**".to_owned()],
        ),
        make_node(
            "task:t1:review",
            Some("task:t1"),
            NodeKind::Gate,
            Some(t1),
            "review",
            3,
            NodeStatus::Pending,
            vec!["crates/a/**".to_owned()],
        ),
        make_node(
            "task:t2",
            Some("tasks#0"),
            NodeKind::Container,
            Some(t2.clone()),
            "__task__",
            4,
            NodeStatus::Pending,
            vec!["crates/b/**".to_owned()],
        ),
        make_node(
            "task:t2:build",
            Some("task:t2"),
            NodeKind::Gate,
            Some(t2.clone()),
            "build",
            5,
            NodeStatus::Pending,
            vec!["crates/b/**".to_owned()],
        ),
        make_node(
            "root:handoff",
            None,
            NodeKind::Gate,
            None,
            "handoff",
            6,
            NodeStatus::Pending,
            Vec::new(),
        ),
    ];

    RunGraphSnapshot {
        run,
        nodes,
        dependencies: vec![TaskDependencyRecord {
            run_id: run_id.clone(),
            task_ref: t2,
            depends_on_workspace: "default".to_owned(),
            depends_on_run_id: run_id.clone(),
            depends_on_ref: acdd_core::contracts::ids::DepTaskTarget::Task(
                TaskRef::new("t1").unwrap(),
            ),
            satisfied: false,
        }],
        subtasks: vec![SubtaskRecord {
            run_id,
            node_id: acdd_core::contracts::ids::NodeId::new("task:t1").unwrap(),
            subtask_ref: SubtaskRef::new("s1").unwrap(),
            seq_order: 0,
            title: "Implement seam".to_owned(),
            status: SubtaskStatus::Pending,
            evidence: None,
            updated_at: "2026-11-17T10:00:00.000Z".to_owned(),
        }],
        claims: Vec::new(),
        traces: Vec::new(),
        artifacts: Vec::new(),
    }
}

pub fn reader_for(cfg: &StateEngineConfig) -> acdd_state::store::sqlite::SqliteStateReader {
    acdd_state::store::sqlite::SqliteStateReader::new(cfg.resolved_state_db_path().0)
}

pub fn backend_for(cfg: &StateEngineConfig) -> acdd_state::store::sqlite::SqliteStateBackend {
    acdd_state::store::sqlite::SqliteStateBackend::open_with_options(cfg.sqlite_options(None))
        .unwrap()
}

pub fn query_with(
    cfg: &StateEngineConfig,
    provider: &Arc<CompositeDomainProvider>,
    query: acdd_state::usecases::StateQuery,
) -> Result<acdd_state::usecases::StateQueryOutput, AcddError> {
    acdd_state::usecases::StateQueryEngine::open_read_only(cfg.clone(), provider.clone())?
        .query(query)
}
