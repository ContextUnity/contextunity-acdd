//! Host `LintDomainProvider` (`domain_id = "lint"`): the `lint.lint` gate check, the
//! `lint.edit_pulse` context lens, and lint configuration validation.

mod categories;
mod check;
mod common;
mod edit_pulse;
mod validation;

pub(crate) use categories::GatedCategories;
pub(crate) use check::{ensure_fresh_worktree_index, resolve_cli_lint_diff, write_lint_allow_file};
pub use common::LintDomainProvider;

use acdd_core::errors::{AcddError, ErrorCode};
use acdd_core::ports::{
    CheckCapability, ConfigScope, ConfigValidation, ContextCapability, DomainActionReq,
    DomainActionResult, DomainCapabilities, DomainCheckOutcome, DomainCheckReq, DomainContextReq,
    DomainProvider, FreshnessObservation,
};
use acdd_core::subsystems::SubsystemId;
use serde_json::Value;

fn unknown(kind: &str, name: &str) -> AcddError {
    AcddError::new(
        ErrorCode::DomainCapabilityUnavailable,
        format!("unknown lint {kind} 'lint.{name}'"),
    )
}

impl DomainProvider for LintDomainProvider {
    fn domain_id(&self) -> &str {
        SubsystemId::Lint.as_str()
    }

    fn capabilities(&self) -> DomainCapabilities {
        let decl = SubsystemId::Lint.decl();
        DomainCapabilities {
            actions: Vec::new(),
            checks: decl
                .checks
                .iter()
                .map(|check| CheckCapability {
                    name: check.name.to_owned(),
                    input_schema: acdd_code::lint_contract::lint_check_input_schema(),
                    observes_changed_paths: check.observes_changed_paths,
                })
                .collect(),
            context: decl
                .lenses
                .iter()
                .map(|&name| ContextCapability::simple(name))
                .collect(),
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
    ) -> std::result::Result<DomainActionResult, AcddError> {
        super::common::unsupported_domain_action(SubsystemId::Lint.as_str(), action)
    }

    fn run_check(
        &self,
        check: &str,
        params: &Value,
        req: &DomainCheckReq,
    ) -> std::result::Result<DomainCheckOutcome, AcddError> {
        match check {
            "lint" => self
                .run_lint_check(params, req)
                .map_err(|e| super::to_acdd_err(e, ErrorCode::GateVerificationFailed)),
            _ => Err(unknown("check", check)),
        }
    }

    fn observe_freshness(
        &self,
        check: &str,
        params: &Value,
        req: &DomainCheckReq,
    ) -> std::result::Result<FreshnessObservation, AcddError> {
        match check {
            "lint" => self
                .observe_lint_freshness(params, req)
                .map_err(|e| super::to_acdd_err(e, ErrorCode::GateVerificationFailed)),
            _ => Err(unknown("check", check)),
        }
    }

    fn validate_config(
        &self,
        scope: &ConfigScope<'_>,
    ) -> std::result::Result<Option<ConfigValidation>, AcddError> {
        self.validate_config_scope(scope)
            .map_err(|e| super::to_acdd_err(e, ErrorCode::DomainCapabilityUnavailable))
    }

    fn provide_context(
        &self,
        lens: &str,
        req: &DomainContextReq,
    ) -> std::result::Result<Value, AcddError> {
        match lens {
            "edit_pulse" => self
                .provide_edit_pulse(req)
                .map_err(|e| super::to_acdd_err(e, ErrorCode::DomainCapabilityUnavailable)),
            _ => Err(unknown("context lens", lens)),
        }
    }
}
