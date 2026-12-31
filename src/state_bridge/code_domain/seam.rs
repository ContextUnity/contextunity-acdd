//! Thin host adapter for `code.seam` delegating to `acdd-code` over [`SubprocessCodeProvider`].

use super::super::common::{code_provider_for, resolve_worktree_adapter};
use super::common::CodeDomainProvider;
use acdd_core::ports::code_client::{
    CodeProviderClient, CodeRequest, CodeResponse, DomainCheckSpecWire, EffectiveAdapterWire,
};
use acdd_core::ports::{DomainCheckOutcome, DomainCheckReq, FreshnessObservation};
use anyhow::Result;
use serde_json::Value;

impl CodeDomainProvider {
    fn seam_adapter(&self, req: &DomainCheckReq) -> Result<EffectiveAdapterWire> {
        Ok(EffectiveAdapterWire::from_adapter(
            &resolve_worktree_adapter(&self.root, &req.worktree, &self.config)?,
        ))
    }

    pub(super) fn observe_seam_freshness(
        &self,
        params: &Value,
        req: &DomainCheckReq,
    ) -> Result<FreshnessObservation> {
        let client = code_provider_for(&self.root, &req.worktree, self.code_db.as_deref());
        let resp = client.call(&CodeRequest::ObserveFreshness {
            spec: DomainCheckSpecWire::CodeSeam {
                target_symbol: extract_target_symbol(params),
            },
            adapter: self.seam_adapter(req)?,
            req: req.clone(),
        })?;
        match resp {
            CodeResponse::FreshnessObservation(obs) => Ok(obs),
            other => anyhow::bail!("unexpected code.seam freshness response: {other:?}"),
        }
    }

    pub(super) fn run_seam_check(
        &self,
        params: &Value,
        req: &DomainCheckReq,
    ) -> Result<DomainCheckOutcome> {
        let client = code_provider_for(&self.root, &req.worktree, self.code_db.as_deref());
        let resp = client.call(&CodeRequest::RunDomainCheck {
            spec: DomainCheckSpecWire::CodeSeam {
                target_symbol: extract_target_symbol(params),
            },
            adapter: self.seam_adapter(req)?,
            req: req.clone(),
        })?;
        match resp {
            CodeResponse::DomainCheckOutcome(outcome) => Ok(outcome),
            other => anyhow::bail!("unexpected code.seam response: {other:?}"),
        }
    }
}

fn extract_target_symbol(params: &Value) -> Option<String> {
    params
        .get("target_symbol")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_owned)
}
