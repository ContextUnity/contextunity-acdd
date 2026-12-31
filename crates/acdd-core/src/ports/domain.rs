use super::capabilities::{DomainCapabilities, DomainToolOutput};
use super::validation::{ConfigScope, ConfigValidation};
use crate::contracts::ids::{GateId, NodeCursor, RunId, TaskRef, TreeOid, WorkerId};
use crate::errors::{AcddError, ErrorCode};
use crate::path_policy::WorkspacePathPolicy;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::BTreeMap;
use std::path::PathBuf;

type Result<T> = std::result::Result<T, AcddError>;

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

/// Pure segment-boundary symbol selector normalizing `::` to `.`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SymbolSelector {
    raw: String,
    normalized: String,
}

impl SymbolSelector {
    /// Creates a selector from a raw symbol name or qualified path (`pkg::fn` or `pkg.fn`).
    #[must_use]
    pub fn new(raw: &str) -> Self {
        let trimmed = raw.trim().to_owned();
        let normalized = trimmed.replace("::", ".");
        Self {
            raw: trimmed,
            normalized,
        }
    }

    /// Returns `true` when `name` or `qualname` matches exactly or by `.` segment suffix.
    #[must_use]
    pub fn matches(&self, name: &str, qualname: &str) -> bool {
        if self.raw.is_empty() {
            return false;
        }
        let matches_suffix = |candidate: &str| {
            let norm = candidate.trim().replace("::", ".");
            norm == self.normalized
                || norm
                    .strip_suffix(self.normalized.as_str())
                    .is_some_and(|prefix| prefix.ends_with('.'))
        };
        matches_suffix(qualname) || matches_suffix(name)
    }
}

/// Canonical `SchemaDef` for the `lint.lint` gate check input parameters.
#[must_use]
pub fn lint_check_input_schema() -> crate::contracts::schema::SchemaDef {
    use crate::contracts::schema::{AdditionalPropertiesDef, SchemaDef};
    use crate::ports::code_client::{LintCategoryWire, LintSeverityWire};
    let mut category_item = SchemaDef::string();
    category_item.enum_values = Some(
        LintCategoryWire::ALL
            .iter()
            .map(|c| Value::String(c.as_str().to_owned()))
            .collect(),
    );
    let mut severity_schema = SchemaDef::string();
    severity_schema.enum_values = Some(
        LintSeverityWire::ALL
            .iter()
            .map(|s| Value::String(s.as_str().to_owned()))
            .collect(),
    );
    let mut non_empty_str = SchemaDef::string();
    non_empty_str.min_length = Some(1);
    let mut root = SchemaDef::object();
    root.properties
        .insert("categories".to_owned(), SchemaDef::array(category_item));
    root.properties
        .insert("severity".to_owned(), severity_schema);
    root.properties
        .insert("rules".to_owned(), SchemaDef::array(non_empty_str.clone()));
    root.properties.insert("target".to_owned(), non_empty_str);
    root.additional_properties = Some(AdditionalPropertiesDef::Boolean(false));
    root
}

/// Request context passed to `DomainProvider::run_check`.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq, JsonSchema)]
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
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq, JsonSchema)]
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
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq, JsonSchema)]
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
        ))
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
        ))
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
        ))
    }

    fn provide_context(&self, lens: &str, _req: &DomainContextReq) -> Result<Value> {
        Err(AcddError::new(
            ErrorCode::DomainCapabilityUnavailable,
            format!(
                "context lens '{}.{}' is unavailable on noop domain provider",
                self.domain_id, lens
            ),
        ))
    }
}

/// Collapse whitespace into a single line and truncate cleanly at a UTF-8 word boundary within `max_chars`.
#[must_use]
pub fn truncate_single_line(text: &str, max_chars: usize) -> String {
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

#[cfg(test)]
mod tests {
    use super::SymbolSelector;

    #[test]
    fn symbol_selector_normalizes_and_enforces_segment_boundary() {
        let cases = [
            ("billing::charge", "charge", "src.billing.charge", true),
            ("billing::charge", "charge", "billing.charge", true),
            ("lling::charge", "charge", "src.billing.charge", false),
            ("charge", "charge", "src.billing.charge", true),
            ("charge", "recharge", "src.billing.recharge", false),
            ("a::b::c", "c", "x.a.b.c", true),
            ("a::b::c", "c", "x.ab.c", false),
        ];
        for (raw, name, qualname, expected) in cases {
            assert_eq!(
                SymbolSelector::new(raw).matches(name, qualname),
                expected,
                "selector={raw} name={name} qualname={qualname}"
            );
        }
    }
}
