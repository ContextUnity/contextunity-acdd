//! Thin host adapter for `code.signature_scope` delegating to `acdd-code` over [`SubprocessCodeProvider`].

use super::super::common::{code_provider_for, resolve_worktree_adapter};
use super::common::CodeDomainProvider;
use acdd_core::ports::code_client::{
    CodeProviderClient, CodeRequest, CodeResponse, DomainCheckSpecWire, EffectiveAdapterWire,
};
use acdd_core::ports::{DomainCheckOutcome, DomainCheckReq, FreshnessObservation};
use anyhow::Result;

impl CodeDomainProvider {
    fn sig_adapter(&self, req: &DomainCheckReq) -> Result<EffectiveAdapterWire> {
        Ok(EffectiveAdapterWire::from_adapter(
            &resolve_worktree_adapter(&self.root, &req.worktree, &self.config)?,
        ))
    }

    pub(super) fn observe_signature_scope_freshness(
        &self,
        req: &DomainCheckReq,
    ) -> Result<FreshnessObservation> {
        let client = code_provider_for(&self.root, &req.worktree, self.code_db.as_deref());
        let resp = client.call(&CodeRequest::ObserveFreshness {
            spec: DomainCheckSpecWire::CodeSignatureScope {},
            adapter: self.sig_adapter(req)?,
            req: req.clone(),
        })?;
        match resp {
            CodeResponse::FreshnessObservation(obs) => Ok(obs),
            other => {
                anyhow::bail!("unexpected code.signature_scope freshness response: {other:?}")
            }
        }
    }

    pub(super) fn run_signature_scope_check(
        &self,
        req: &DomainCheckReq,
    ) -> Result<DomainCheckOutcome> {
        let client = code_provider_for(&self.root, &req.worktree, self.code_db.as_deref());
        let resp = client.call(&CodeRequest::RunDomainCheck {
            spec: DomainCheckSpecWire::CodeSignatureScope {},
            adapter: self.sig_adapter(req)?,
            req: req.clone(),
        })?;
        match resp {
            CodeResponse::DomainCheckOutcome(outcome) => Ok(outcome),
            other => anyhow::bail!("unexpected code.signature_scope response: {other:?}"),
        }
    }
}
