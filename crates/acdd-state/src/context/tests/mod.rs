pub(super) use super::budget::{MAX_BLACKBOARD_CHARS, MAX_BLACKBOARD_ITEMS};
pub(super) use super::*;
pub(super) use crate::types::{
    BlackboardRecord, BlackboardStatus, BlackboardTopic, FindingItem, FindingSeverity,
    GateNodeRecord, IsolationMode, NodeKind, NodeStatus, RejectionFindings, RejectionKind,
    RunRecord, RunStatus,
};
pub(super) use crate::workflow::{
    resolve_workflow_ref_with_dirs,
    schema::{GateGuidanceRef, GuidanceEntry, InlineGuidance},
    AgentDef, GateDef, ResolvedWorkflow,
};
pub(super) use acdd_core::contracts::ids::{
    CommitOid, GateId, NodeCursor, RunId, RunName, TaskRef, TreeOid, WorkerId,
};
pub(super) use acdd_core::errors::ErrorCode;
pub(super) use acdd_core::path_policy::WorkspacePathPolicy;
pub(super) use acdd_core::ports::{
    CompositeDomainProvider, ContextCapability, ContextScopeMode, DomainActionReq,
    DomainActionResult, DomainCapabilities, DomainCheckOutcome, DomainCheckReq, DomainContextReq,
    DomainProvider,
};
pub(super) use acdd_core::spec::document::TaskSpec;
pub(super) use acdd_core::spec::{InvariantsState, Receipt, SpecDocument, SpecStatus};
pub(super) use serde_json::{json, Value};
pub(super) use std::collections::BTreeMap;
pub(super) use std::path::PathBuf;
pub(super) use std::sync::Arc;

mod budget_and_guidance;
mod seams_and_manifest;

pub(super) struct LensMockProvider {
    pub(super) domain: String,
    pub(super) lenses: BTreeMap<String, Value>,
}

impl DomainProvider for LensMockProvider {
    fn domain_id(&self) -> &str {
        &self.domain
    }

    fn capabilities(&self) -> DomainCapabilities {
        DomainCapabilities {
            context: self
                .lenses
                .keys()
                .filter(|k| !k.contains('.'))
                .map(|k| ContextCapability {
                    name: k.clone(),
                    scope_mode: if self.domain == "code"
                        && matches!(k.as_str(), "symbols" | "tests")
                    {
                        ContextScopeMode::NodeOnly
                    } else {
                        ContextScopeMode::Admitted
                    },
                    default_paths_key: (self.domain == "docs" && k == "invariants")
                        .then(|| "docs".to_owned()),
                    input_schema: acdd_core::contracts::schema::SchemaDef::object(),
                })
                .collect(),
            supports_collection_context: self.domain == "docs",
            ..DomainCapabilities::default()
        }
    }

    fn execute_action(
        &self,
        _action: &str,
        _params: &Value,
        _idempotency_key: &str,
        _req: &DomainActionReq,
    ) -> Result<DomainActionResult, AcddError> {
        Err(AcddError::new(
            ErrorCode::DomainCapabilityUnavailable,
            "unused",
        ))
    }

    fn run_check(
        &self,
        _check: &str,
        _params: &Value,
        _req: &DomainCheckReq,
    ) -> Result<DomainCheckOutcome, AcddError> {
        Err(AcddError::new(
            ErrorCode::DomainCapabilityUnavailable,
            "unused",
        ))
    }

    fn provide_context(&self, lens: &str, _req: &DomainContextReq) -> Result<Value, AcddError> {
        self.lenses.get(lens).cloned().ok_or_else(|| {
            AcddError::new(
                ErrorCode::DomainCapabilityUnavailable,
                format!("missing lens '{lens}'"),
            )
        })
    }
}

pub(super) fn base_request() -> ClaimContextRequest {
    let run_id = RunId::new("run-1").unwrap();
    let worker_id = WorkerId::new("w1").unwrap();
    let tree = TreeOid::new("1".repeat(40)).unwrap();
    let commit = CommitOid::new("2".repeat(40)).unwrap();
    let mut profile = ResolvedWorkflow::default();
    profile.guidance.insert(
        "g1".to_owned(),
        GuidanceEntry::Text("Follow rules".to_owned()),
    );
    profile
        .agents
        .insert("builder".to_owned(), AgentDef::default());

    let gate = GateDef {
        id: "build".to_owned(),
        agent: Some("builder".to_owned()),
        guidance: vec![GateGuidanceRef::Slot("g1".to_owned())],
        context: vec!["code.symbols".into(), "code.tests".into()],
        ..Default::default()
    };

    let run = RunRecord {
        run_id: run_id.clone(),
        run_name: RunName::new("r1").unwrap(),
        collection: Some("milestones".to_owned()),
        workspace: "/tmp/ws".to_owned(),
        profile_id: acdd_core::contracts::ids::ProfileId::new("code").unwrap(),
        profile_json: "{}".to_owned(),
        spec_path: Some("docs/milestones/AC-001.md".to_owned()),
        spec_id: None,
        spec_digest: "a".repeat(64),
        attached_specs: Vec::new(),
        is_ephemeral: false,
        isolation: IsolationMode::Worktree,
        target_base: Some("main".to_owned()),
        target_base_commit: Some(commit),
        branch: Some("milestone/r1".to_owned()),
        worktree: Some("/tmp/ws".to_owned()),
        trace_id: "3".repeat(32).parse().expect("valid trace id"),
        status: RunStatus::Active,
        cancellation_reason: None,
        root_cycle_count: 0,
        generation: 1,
        created_at: "2026-11-17T10:00:00.000Z".to_owned(),
        completed_at: None,
    };

    let node = GateNodeRecord {
        run_id: run_id.clone(),
        node_id: acdd_core::contracts::ids::NodeId::new("task:t1:build").unwrap(),
        parent_id: Some(acdd_core::contracts::ids::NodeId::new("task:t1").unwrap()),
        kind: NodeKind::Gate,
        task_ref: Some(TaskRef::new("t1").unwrap()),
        gate_id: acdd_core::contracts::ids::NodeGateId::new("build").unwrap(),
        seq_order: 1,
        status: NodeStatus::InProgress,
        node_version: 1,
        isolation: IsolationMode::Worktree,
        attempt: 0,
        cycle_count: 0,
        max_attempts: 3,
        claim_revision: 1,
        contract_revision: 1,
        worker_id: Some(worker_id.clone()),
        session_fingerprint: None,
        branch: None,
        worktree: Some("/tmp/ws".to_owned()),
        baseline_commit: None,
        claim_tree: Some(tree.clone()),
        accepted_tree: None,
        accepted_definition_digest: None,
        tags: vec!["default".to_owned()],
        invariants: InvariantsState::default(),
        scope: vec!["src/**".to_owned()],
        extended_scope: Vec::new(),
        active_span_id: None,
        last_session_id: None,
        reuse_count: 0,
        last_context_tokens: None,
    };

    let spec = SpecDocument {
        id: "AC-001".to_owned(),
        title: "Test Spec".to_owned(),
        doc_type: "contract".to_owned(),
        workflow: None,
        status: SpecStatus::Active,
        cancellation_reason: None,
        spec: Some("Root spec".to_owned()),
        goal: None,
        depends_on: Vec::new(),
        owners: Vec::new(),
        invariants: Vec::new(),
        acceptance_criteria: Vec::new(),
        guidance: None,
        required_skills: Vec::new(),
        repositories: Vec::new(),
        linked_to: Vec::new(),
        closure: None,
        spec_deltas: Vec::new(),
        fields: BTreeMap::new(),
        tasks: vec![TaskSpec {
            task_ref: TaskRef::new("t1").unwrap(),
            target: Some("Implement feature".to_owned()),
            spec: Some("Details".to_owned()),
            scope: vec!["src/**".to_owned()],
            extended_scope: Vec::new(),
            depends_on: Vec::new(),
            tags: vec!["default".to_owned()],
            invariants: Vec::new(),
            acceptance_criteria: vec!["Works".to_owned()],
            contract_revision: 1,
            status: SpecStatus::Active,
            subtasks: Vec::new(),
            receipt: None,
        }],
        items: BTreeMap::new(),
        body: String::new(),
        digest: "b".repeat(64),
    };

    ClaimContextRequest {
        run,
        node,
        gate,
        profile,
        spec: Some(spec),
        live_subtasks: Vec::new(),
        claim_revision: 1,
        worker_id,
        worktree: PathBuf::from("/tmp/ws"),
        candidate_tree: tree,
        candidate_object_dir: None,
        path_policy: WorkspacePathPolicy::default(),
        unresolved_findings: None,
        failed_trace_log_tail: None,
        pre_task_slice: None,
        dependency_receipts: Vec::new(),
        blackboard_items: Vec::new(),
        context_reset_required: false,
        review_cycles: None,
        shard_baseline_ref: None,
        rejected_claim_trees: Vec::new(),
        reserved_task_scopes: Vec::new(),
        response_max_bytes: CLAIM_DEFAULT_MAX_BYTES,
        hard_max_bytes: None,
        full_detail: false,
        proof_pointers: Vec::new(),
        budget: None,
        full_claim_path: None,
    }
}
