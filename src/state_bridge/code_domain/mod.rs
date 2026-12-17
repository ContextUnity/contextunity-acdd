//! Host `CodeDomainProvider` (`domain_id = "code"`) implementation.

mod budget_facts;
mod common;
mod context;
mod lint;
mod review_signals;
#[cfg(test)]
mod review_signals_tests;
mod seam;
mod signature_scope;
mod validation;

pub use common::CodeDomainProvider;
pub(crate) use lint::{ensure_fresh_worktree_index, resolve_cli_lint_diff, write_lint_allow_file};

use acdd_core::contracts::schema::SchemaDef;
use acdd_core::errors::{AcddError, ErrorCode};
use acdd_core::ports::{
    CheckCapability, ConfigScope, ConfigValidation, ContextCapability, ContextScopeMode,
    DomainActionReq, DomainActionResult, DomainCapabilities, DomainCheckOutcome, DomainCheckReq,
    DomainContextReq, DomainProvider, FreshnessObservation,
};
use acdd_core::subsystems::SubsystemId;
use anyhow::Result;
use serde_json::Value;

impl DomainProvider for CodeDomainProvider {
    fn domain_id(&self) -> &str {
        SubsystemId::Code.as_str()
    }

    fn capabilities(&self) -> DomainCapabilities {
        let decl = SubsystemId::Code.decl();
        DomainCapabilities {
            actions: Vec::new(),
            checks: decl
                .checks
                .iter()
                .map(|check| CheckCapability {
                    name: check.name.to_owned(),
                    input_schema: match check.name {
                        "lint" => acdd_core::lint::lint_check_input_schema(),
                        "seam" | "signature_scope" => SchemaDef::object(),
                        other => unreachable!("code check '{other}' has no schema binding"),
                    },
                    observes_changed_paths: check.observes_changed_paths,
                })
                .collect(),
            context: decl
                .lenses
                .iter()
                .map(|&name| match name {
                    "symbols" | "tests" => ContextCapability {
                        name: name.to_owned(),
                        scope_mode: ContextScopeMode::NodeOnly,
                        default_paths_key: None,
                        input_schema: SchemaDef::object(),
                    },
                    "external_callers" | "edit_pulse" | "review_signals" => {
                        ContextCapability::simple(name)
                    }
                    other => unreachable!("code lens '{other}' has no scope binding"),
                })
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
    ) -> Result<DomainActionResult> {
        super::common::unsupported_domain_action(SubsystemId::Code.as_str(), action)
    }

    fn run_check(
        &self,
        check: &str,
        params: &Value,
        req: &DomainCheckReq,
    ) -> Result<DomainCheckOutcome> {
        match check {
            "seam" => self.run_seam_check(params, req),
            "signature_scope" => self.run_signature_scope_check(req),
            "lint" => self.run_lint_check(params, req),
            _ => Err(AcddError::new(
                ErrorCode::DomainCapabilityUnavailable,
                format!("unknown code check 'code.{check}'"),
            )
            .into()),
        }
    }

    fn observe_freshness(
        &self,
        check: &str,
        params: &Value,
        req: &DomainCheckReq,
    ) -> Result<FreshnessObservation> {
        match check {
            "seam" => {
                let state = self.prepare_seam_state(req)?;
                let salt = state.salt();
                Ok(FreshnessObservation::Passed {
                    index_generation: Some(state.index_gen),
                    execution_digest_salt: Some(salt),
                })
            }
            "signature_scope" => {
                let (_, index_gen, _, live_digest) = self.observe_signature_scope_state(req)?;
                let salt = format!("index_generation={index_gen};live_files_digest={live_digest}");
                Ok(FreshnessObservation::Passed {
                    index_generation: Some(index_gen),
                    execution_digest_salt: Some(salt),
                })
            }
            "lint" => self.observe_lint_freshness(params, req),
            _ => Err(AcddError::new(
                ErrorCode::DomainCapabilityUnavailable,
                format!("unknown code check 'code.{check}'"),
            )
            .into()),
        }
    }

    fn validate_config(&self, scope: &ConfigScope<'_>) -> Result<Option<ConfigValidation>> {
        self.validate_config_scope(scope)
    }

    fn provide_context(&self, lens: &str, req: &DomainContextReq) -> Result<Value> {
        match lens {
            "symbols" => self.provide_symbols(req),
            "tests" => self.provide_tests(req),
            "external_callers" => self.provide_external_callers(req),
            "edit_pulse" => self.provide_edit_pulse(req),
            "review_signals" => Ok(self.provide_review_signals(req)),
            _ => Err(AcddError::new(
                ErrorCode::DomainCapabilityUnavailable,
                format!("unknown code context lens 'code.{lens}'"),
            )
            .into()),
        }
    }
}
