//! Server-side dispatch for domain checks, freshness, lint validation, refresh, budget facts, and context lenses.

mod budget_and_validation;
mod code_checks_claims;
mod code_checks_seam;
mod code_checks_sig;
mod code_context;
mod code_context_callers;
mod helpers;
mod lint_checks;
mod refresh;
mod scope;
mod seam_state;

use self::budget_and_validation::{handle_context_lens, handle_validate_lint_config};
use self::code_checks_claims::{observe_claims_freshness, run_claims_check};
use self::code_checks_seam::run_seam_check;
use self::code_checks_sig::{observe_signature_scope_freshness, run_signature_scope_check};
use self::helpers::{load_arch_for, reconstruct_adapter};
use self::lint_checks::{observe_lint_freshness, run_lint_check};
use self::seam_state::observe_seam_freshness;
use acdd_core::config::Adapter;
use acdd_core::errors::AcddError;
use acdd_core::ports::code_client::{
    CodeResponse, ConfigValidationWire, ContextLensReqWire, DomainCheckSpecWire,
    EffectiveAdapterWire, ValidateLintScopeWire,
};
use acdd_core::ports::DomainCheckReq;
use std::path::Path;

fn reconstruct_adapter_with_zones(root: &Path, adapter_wire: &EffectiveAdapterWire) -> Adapter {
    let adapter = reconstruct_adapter(adapter_wire);
    match load_arch_for(root, &adapter) {
        Ok(lint) => adapter.with_index_zones(lint.zones),
        Err(_) => adapter,
    }
}

pub(super) fn handle_run_domain_check(
    root: &Path,
    db: &Path,
    spec: &DomainCheckSpecWire,
    adapter_wire: &EffectiveAdapterWire,
    req: &DomainCheckReq,
) -> Result<CodeResponse, AcddError> {
    let adapter = reconstruct_adapter_with_zones(root, adapter_wire);
    let outcome = match spec {
        DomainCheckSpecWire::CodeSeam { target_symbol } => {
            run_seam_check(root, db, &adapter, target_symbol.as_deref(), req)?
        }
        DomainCheckSpecWire::CodeSignatureScope {} => {
            run_signature_scope_check(root, db, &adapter, req)?
        }
        DomainCheckSpecWire::CodeClaims { claims } => {
            run_claims_check(root, db, &adapter, claims, req)?
        }
        DomainCheckSpecWire::LintLint(params) => run_lint_check(root, db, &adapter, params, req)?,
    };
    Ok(CodeResponse::DomainCheckOutcome(outcome))
}

pub(super) fn handle_observe_freshness(
    root: &Path,
    db: &Path,
    spec: &DomainCheckSpecWire,
    adapter_wire: &EffectiveAdapterWire,
    req: &DomainCheckReq,
) -> Result<CodeResponse, AcddError> {
    let adapter = reconstruct_adapter_with_zones(root, adapter_wire);
    let obs = match spec {
        DomainCheckSpecWire::CodeSeam { .. } => observe_seam_freshness(root, db, &adapter, req)?,
        DomainCheckSpecWire::CodeSignatureScope {} => {
            observe_signature_scope_freshness(root, db, &adapter, req)?
        }
        DomainCheckSpecWire::CodeClaims { .. } => observe_claims_freshness(root, db, req)?,
        DomainCheckSpecWire::LintLint(_) => observe_lint_freshness(root, db, &adapter, req)?,
    };
    Ok(CodeResponse::FreshnessObservation(obs))
}

pub(super) fn handle_validate_config(
    root: &Path,
    db: &Path,
    adapter_wire: &EffectiveAdapterWire,
    scope: &ValidateLintScopeWire,
) -> Result<CodeResponse, AcddError> {
    let adapter = reconstruct_adapter(adapter_wire);
    let validation: Option<ConfigValidationWire> =
        handle_validate_lint_config(root, db, &adapter, scope)?;
    Ok(CodeResponse::ValidateLintConfig { validation })
}

pub(super) fn handle_refresh_index(
    root: &Path,
    db: &Path,
    adapter_wire: &EffectiveAdapterWire,
    explicit_db: bool,
) -> Result<CodeResponse, AcddError> {
    let adapter = acdd_code::scanner::load_workspace(root, adapter_wire.adapter_path.as_deref())
        .map(|(a, _)| a)
        .unwrap_or_else(|_| reconstruct_adapter(adapter_wire));
    let outcome = refresh::ensure_fresh_index_outcome(root, db, &adapter, explicit_db)?;
    Ok(CodeResponse::RefreshWorktreeIndex {
        refreshed: outcome.refreshed,
        refresh_kind: outcome.refresh_kind.map(str::to_owned),
        freshness: outcome.freshness,
        diagnostics: outcome.diagnostics,
    })
}

pub(super) use self::budget_and_validation::handle_budget_facts;

pub(super) fn handle_lens(
    root: &Path,
    db: &Path,
    req: &ContextLensReqWire,
) -> Result<CodeResponse, AcddError> {
    Ok(CodeResponse::ContextLens(handle_context_lens(
        root, db, req,
    )?))
}
