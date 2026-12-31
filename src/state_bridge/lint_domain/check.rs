use super::super::common::{code_provider_for, resolve_worktree_adapter};
use super::common::LintDomainProvider;
use acdd_core::errors::{AcddError, ErrorCode};
use acdd_core::ports::code_client::{
    CodeProviderClient, CodeRequest, CodeResponse, DomainCheckSpecWire, EffectiveAdapterWire,
    LintCheckParamsWire,
};
use acdd_core::ports::{DomainCheckOutcome, DomainCheckReq, FreshnessObservation};
use anyhow::Result;
use serde_json::Value;

fn parse_lint_check_params(params: &Value) -> Result<LintCheckParamsWire> {
    if params.is_null() {
        return Ok(LintCheckParamsWire::default());
    }
    serde_json::from_value(params.clone()).map_err(|err| {
        AcddError::new(
            ErrorCode::WorkflowSchemaInvalid,
            format!("invalid lint.lint parameters: {err}"),
        )
        .into()
    })
}

impl LintDomainProvider {
    fn call_lint_rpc(
        &self,
        params: &Value,
        req: &DomainCheckReq,
        freshness: bool,
    ) -> Result<CodeResponse> {
        let wire_params = parse_lint_check_params(params)?;
        let adapter = EffectiveAdapterWire::from_adapter(&resolve_worktree_adapter(
            &self.root,
            &req.worktree,
            &self.config,
        )?);
        let client = code_provider_for(&self.root, &req.worktree, self.code_db.as_deref());
        let rpc = if freshness {
            CodeRequest::ObserveFreshness {
                spec: DomainCheckSpecWire::LintLint(wire_params),
                adapter,
                req: req.clone(),
            }
        } else {
            CodeRequest::RunDomainCheck {
                spec: DomainCheckSpecWire::LintLint(wire_params),
                adapter,
                req: req.clone(),
            }
        };
        Ok(client.call(&rpc)?)
    }

    pub(super) fn observe_lint_freshness(
        &self,
        params: &Value,
        req: &DomainCheckReq,
    ) -> Result<FreshnessObservation> {
        match self.call_lint_rpc(params, req, true)? {
            CodeResponse::FreshnessObservation(obs) => Ok(obs),
            other => anyhow::bail!("unexpected lint.lint freshness response: {other:?}"),
        }
    }

    pub(super) fn run_lint_check(
        &self,
        params: &Value,
        req: &DomainCheckReq,
    ) -> Result<DomainCheckOutcome> {
        match self.call_lint_rpc(params, req, false)? {
            CodeResponse::DomainCheckOutcome(outcome) => Ok(outcome),
            other => anyhow::bail!("unexpected lint.lint response: {other:?}"),
        }
    }
}
