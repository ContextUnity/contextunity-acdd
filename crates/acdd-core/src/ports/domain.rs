use super::capabilities::{DomainCapabilities, DomainToolOutput};
use super::validation::{ConfigScope, ConfigValidation};
use crate::contracts::ids::{GateId, NodeCursor, RunId, TaskRef, TreeOid, WorkerId};
use crate::errors::{AcddError, ErrorCode};
use crate::path_policy::WorkspacePathPolicy;
use anyhow::Result;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::BTreeMap;
use std::path::PathBuf;

/// Request context passed to `DomainProvider::execute_action`.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct DomainActionReq {
    /// Active run identifier.
    pub run_id: RunId,
    /// Cursor of the gate invoking the action.
    pub node_cursor: NodeCursor,
    /// Gate identifier.
    pub gate_id: GateId,
    /// Active claiming worker if claimed.
    pub worker_id: Option<WorkerId>,
    /// Primary repository workspace root.
    pub workspace_root: PathBuf,
    /// Worktree directory where the gate runs.
    pub worktree: PathBuf,
    /// Admitted write scope globs/paths for the active node.
    pub admitted_scope: Vec<String>,
}

/// Result returned by `DomainProvider::execute_action` and `lookup_action_result`.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct DomainActionResult {
    /// Short summary recorded in trace/artifact logs.
    pub summary: String,
    /// Structured action output payload.
    #[serde(default)]
    pub output: Value,
}

/// Request context passed to `DomainProvider::run_check`.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct DomainCheckReq {
    /// Active run identifier.
    pub run_id: RunId,
    /// Cursor of the gate executing the check.
    pub node_cursor: NodeCursor,
    /// Gate identifier.
    pub gate_id: GateId,
    /// Primary repository workspace root.
    pub workspace_root: PathBuf,
    /// Worktree directory where live files are inspected.
    pub worktree: PathBuf,
    /// Admitted scope globs/paths for the active node.
    pub admitted_scope: Vec<String>,
    /// Candidate changed paths relative to `worktree`.
    pub changed_paths: Vec<String>,
    /// Optional test target supplied via `--test` or prior `contract` proof.
    pub test_target: Option<String>,
    /// Workspace path policy for candidate/scope/engine-managed filtering.
    #[serde(default)]
    pub path_policy: WorkspacePathPolicy,
    /// Optional commit or tree OID representing claim-time baseline (`HEAD` when absent).
    #[serde(default)]
    pub baseline_ref: Option<String>,
    /// Effective task/node tags for domain checks (e.g. `["docs"]`).
    #[serde(default)]
    pub node_tags: Vec<String>,
    /// Blueprint `outgoing_seams` contract references declared for this task (empty on run-level gates).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub deferred_public_seams: Vec<String>,
    /// Optional active candidate tree OID for the claimed/inspected node.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub candidate_tree: Option<TreeOid>,
    /// Accepted (or claim-time) `TreeOid`s of sibling gates/containers in the same shard (`gate_id -> tree`).
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub gate_trees: BTreeMap<String, TreeOid>,
}

/// Fail-closed check verdict (`Passed | Failed`, never `NotApplicable`).
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub enum DomainCheckOutcome {
    /// The check passed; optional salt is folded into `execution_digest`, and optional
    /// non-blocking diagnostics (e.g. Diff X-Ray hints) are forwarded to `VerifyResp`.
    Passed {
        /// Human-readable verification summary.
        summary: String,
        /// Optional non-blocking diagnostics surfaced on passing verification.
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        diagnostics: Vec<String>,
        /// Optional live-index generation or file-digest salt bound into `execution_digest`.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        execution_digest_salt: Option<String>,
    },
    /// The check failed with concrete diagnostics.
    Failed {
        /// Failure summary.
        summary: String,
        /// Detailed failure diagnostics.
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        diagnostics: Vec<String>,
    },
}

/// Typed live freshness observation returned by [`DomainProvider::observe_freshness`].
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub enum FreshnessObservation {
    /// Live observation/check passed; optional index generation and digest salt are folded into `execution_digest`.
    Passed {
        /// Optional live-index generation identifier.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        index_generation: Option<String>,
        /// Optional live-index or file-digest salt matching `DomainCheckOutcome::Passed::execution_digest_salt`.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        execution_digest_salt: Option<String>,
    },
    /// Live check failed (`DomainCheckOutcome::Failed`), preventing stale trace reuse.
    Failed {
        /// Failure summary from `DomainCheckOutcome::Failed`.
        summary: String,
    },
}

/// Reserved scope metadata of a sibling task node passed to context lenses.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct DomainTaskScope {
    /// Sibling task reference owning this reserved scope.
    pub task_ref: TaskRef,
    /// Combined admitted scope (`scope ∪ extended_scope`) of the sibling task.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub scope: Vec<String>,
}

/// Request context passed to `DomainProvider::provide_context`.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct DomainContextReq {
    /// Active run identifier.
    pub run_id: RunId,
    /// Cursor of the claimed/inspected node.
    pub node_cursor: NodeCursor,
    /// Gate identifier.
    pub gate_id: GateId,
    /// Primary repository workspace root.
    pub workspace_root: PathBuf,
    /// Worktree directory for the claimed node.
    pub worktree: PathBuf,
    /// Admitted scope globs/paths for the node.
    pub admitted_scope: Vec<String>,
    /// Optional task target identifier/path.
    pub target: Option<String>,
    /// Remaining response byte budget available for this lens.
    pub max_bytes: usize,
    /// Workspace path policy for candidate/scope/engine-managed filtering.
    #[serde(default)]
    pub path_policy: WorkspacePathPolicy,
    /// Optional commit or tree OID representing claim-time baseline (`HEAD` when absent).
    #[serde(default)]
    pub baseline_ref: Option<String>,
    /// Optional active candidate tree OID for the claimed/inspected node.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub candidate_tree: Option<TreeOid>,
    /// Optional temporary object directory holding read-only preview objects.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub candidate_object_dir: Option<PathBuf>,
    /// Chronological non-zero tree OIDs from prior rejected claims on the active node.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub rejected_claim_trees: Vec<TreeOid>,
    /// Reserved scopes of other non-terminal tasks in the run graph.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub reserved_task_scopes: Vec<DomainTaskScope>,
    /// Resolved path globs for `paths.<name>` or `docs.invariants` (`paths.docs`).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub lens_globs: Vec<String>,
    /// Owning Spec body and citation context used for Tier 1 direct ID/title matching.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub citation_text: Option<String>,
    /// Optional `with:` parameters validated against `ContextCapability.input_schema`.
    #[serde(default, skip_serializing_if = "Value::is_null")]
    pub params: Value,
}

/// Request context passed to `DomainProvider::call_tool`.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct DomainToolReq {
    /// Primary repository workspace root.
    pub workspace_root: PathBuf,
    /// Optional target worktree if scoped to an active run/task.
    pub worktree: Option<PathBuf>,
    /// Optional active run identifier.
    pub run_id: Option<RunId>,
    /// Optional active node cursor.
    pub node_cursor: Option<NodeCursor>,
}

/// Service Provider Interface implemented by host (`code`, `docs`) and external domain plugins.
pub trait DomainProvider: Send + Sync {
    /// Unique lowercase/alphanumeric domain identifier (`"code"`, `"docs"`, `"http"`, etc.).
    fn domain_id(&self) -> &str;

    /// Declare all actions, checks, context lenses, and optional plugin tools supported by this provider.
    fn capabilities(&self) -> DomainCapabilities;

    /// Execute a gate `call: <domain>.<action>` step.
    fn execute_action(
        &self,
        action: &str,
        params: &Value,
        idempotency_key: &str,
        req: &DomainActionReq,
    ) -> Result<DomainActionResult>;

    /// Look up the outcome of a previously started mutating action after crash recovery.
    fn lookup_action_result(
        &self,
        _action: &str,
        _idempotency_key: &str,
    ) -> Result<Option<DomainActionResult>> {
        Ok(None)
    }

    /// Execute a gate `checks: [<domain>.<check>]` verifier.
    fn run_check(
        &self,
        check: &str,
        params: &Value,
        req: &DomainCheckReq,
    ) -> Result<DomainCheckOutcome>;

    /// Observe freshness/digest inputs for a `checks: [<domain>.<check>]` verifier.
    ///
    /// By default, delegates to [`DomainProvider::run_check`] and distinguishes a passing
    /// check ([`FreshnessObservation::Passed`]) from a failing check ([`FreshnessObservation::Failed`])
    /// so `acdd submit` never confuses a failed check with an unsalted pass.
    fn observe_freshness(
        &self,
        check: &str,
        params: &Value,
        req: &DomainCheckReq,
    ) -> Result<FreshnessObservation> {
        match self.run_check(check, params, req)? {
            DomainCheckOutcome::Passed {
                execution_digest_salt,
                ..
            } => Ok(FreshnessObservation::Passed {
                index_generation: None,
                execution_digest_salt,
            }),
            DomainCheckOutcome::Failed { summary, .. } => {
                Ok(FreshnessObservation::Failed { summary })
            }
        }
    }

    /// Materialize a `context: [<domain>.<lens>]` section for `ClaimResp` / `ShowResp`.
    fn provide_context(&self, lens: &str, req: &DomainContextReq) -> Result<Value>;

    /// Validate configuration files this provider owns (default: owns nothing, `Ok(None)`).
    ///
    /// `Ok(None)` means the scope is not owned by this provider; errors are reported by the
    /// composite as failing findings, never swallowed.
    fn validate_config(&self, _scope: &ConfigScope<'_>) -> Result<Option<ConfigValidation>> {
        Ok(None)
    }

    /// Optional read-only domain health projection for `acdd swarm pulse`.
    fn swarm_health(&self, _run_id: &str, _container: Option<&str>) -> Result<Option<Value>> {
        Ok(None)
    }

    /// Invoke an optional plugin tool registered under `<domain>_<name>`.
    fn call_tool(
        &self,
        _tool: &str,
        _args: &Value,
        _req: &DomainToolReq,
    ) -> Result<DomainToolOutput> {
        Err(AcddError::new(
            ErrorCode::DomainCapabilityUnavailable,
            format!(
                "domain '{}' does not implement plugin tools",
                self.domain_id()
            ),
        )
        .into())
    }
}

/// Fail-closed domain provider stub that exposes no capabilities and rejects every invocation.
#[cfg(test)]
#[derive(Debug, Clone)]
pub struct NoopDomainProvider {
    domain_id: String,
}

#[cfg(test)]
impl Default for NoopDomainProvider {
    fn default() -> Self {
        Self {
            domain_id: "noop".to_owned(),
        }
    }
}

#[cfg(test)]
impl DomainProvider for NoopDomainProvider {
    fn domain_id(&self) -> &str {
        &self.domain_id
    }

    fn capabilities(&self) -> DomainCapabilities {
        DomainCapabilities::default()
    }

    fn execute_action(
        &self,
        action: &str,
        _params: &Value,
        _idempotency_key: &str,
        _req: &DomainActionReq,
    ) -> Result<DomainActionResult> {
        Err(AcddError::new(
            ErrorCode::DomainCapabilityUnavailable,
            format!(
                "action '{}.{}' is unavailable on noop domain provider",
                self.domain_id, action
            ),
        )
        .into())
    }

    fn run_check(
        &self,
        check: &str,
        _params: &Value,
        _req: &DomainCheckReq,
    ) -> Result<DomainCheckOutcome> {
        Err(AcddError::new(
            ErrorCode::DomainCapabilityUnavailable,
            format!(
                "check '{}.{}' is unavailable on noop domain provider",
                self.domain_id, check
            ),
        )
        .into())
    }

    fn provide_context(&self, lens: &str, _req: &DomainContextReq) -> Result<Value> {
        Err(AcddError::new(
            ErrorCode::DomainCapabilityUnavailable,
            format!(
                "context lens '{}.{}' is unavailable on noop domain provider",
                self.domain_id, lens
            ),
        )
        .into())
    }
}
