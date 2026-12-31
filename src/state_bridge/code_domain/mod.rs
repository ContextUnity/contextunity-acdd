//! Host `CodeDomainProvider` (`domain_id = "code"`) implementation.

mod budget_facts;
mod claims;
mod command;
mod common;
mod context;
mod diff_bounds;
mod provider;

mod review_signals;
#[cfg(test)]
mod review_signals_tests;
mod score_baseline;
mod seam;
mod signature_scope;

pub(crate) use command::{
    budget_exhaustion_hint, lint_if_enabled, AnalyzeDispatchInput, CodeCommand, CodeEnv,
    CodeImpact, CodeQuery, QueryMode,
};
#[cfg(feature = "lint")]
pub(crate) use command::{trimmed_rule_ids, CodeLint, LintAction, LintDiffSelector};
pub use common::CodeDomainProvider;
pub(crate) use provider::execution_digest_salt;
#[cfg(any(test, feature = "test-support"))]
pub use provider::SubprocessCodeProvider;
pub(crate) use score_baseline::run_score_with_baseline_typed;

use acdd_core::contracts::schema::SchemaDef;
use acdd_core::errors::{AcddError, ErrorCode};
use acdd_core::ports::{
    CheckCapability, ContextCapability, ContextScopeMode, DomainActionReq, DomainActionResult,
    DomainCapabilities, DomainCheckOutcome, DomainCheckReq, DomainContextReq, DomainProvider,
    FreshnessObservation,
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
                        "seam" | "signature_scope" | "claims" => SchemaDef::object(),
                        "score" => {
                            let mut schema = SchemaDef::object();
                            schema
                                .properties
                                .insert("min_delta".to_owned(), SchemaDef::of_type("number"));
                            schema
                        }
                        "diff_bounds" => diff_bounds::diff_bounds_schema(),
                        other => unreachable!("code check '{other}' has no schema binding"),
                    },
                    observes_changed_paths: check.observes_changed_paths,
                })
                .collect(),
            context: decl
                .lenses
                .iter()
                .map(|&name| match name {
                    "symbols" | "tests" => {
                        let mut input_schema = SchemaDef::object();
                        if name == "symbols" {
                            input_schema.properties.insert(
                                acdd_state::context::REFERENCE_PATTERNS_PARAM.to_owned(),
                                SchemaDef::array(SchemaDef::string()),
                            );
                        }
                        ContextCapability {
                            name: name.to_owned(),
                            scope_mode: ContextScopeMode::NodeOnly,
                            default_paths_key: None,
                            input_schema,
                        }
                    }
                    "external_callers" | "review_signals" => ContextCapability::simple(name),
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
    ) -> std::result::Result<DomainActionResult, AcddError> {
        super::common::unsupported_domain_action(SubsystemId::Code.as_str(), action)
    }

    fn run_check(
        &self,
        check: &str,
        params: &Value,
        req: &DomainCheckReq,
    ) -> std::result::Result<DomainCheckOutcome, AcddError> {
        match check {
            "seam" => self.run_seam_check(params, req),
            "signature_scope" => self.run_signature_scope_check(req),
            "claims" => self.run_claims_check(params, req),
            "score" => self.run_score_check(params, req),
            "diff_bounds" => diff_bounds::run_diff_bounds_check(params, req),
            _ => {
                return Err(AcddError::new(
                    ErrorCode::DomainCapabilityUnavailable,
                    format!("unknown code check 'code.{check}'"),
                ));
            }
        }
        .map_err(|e| super::to_acdd_err(e, ErrorCode::GateVerificationFailed))
    }

    fn observe_freshness(
        &self,
        check: &str,
        params: &Value,
        req: &DomainCheckReq,
    ) -> std::result::Result<FreshnessObservation, AcddError> {
        let res: Result<FreshnessObservation> = match check {
            "seam" => self.prepare_seam_state(req).map(|state| {
                let salt = state.salt();
                FreshnessObservation::Passed {
                    index_generation: Some(state.index_gen),
                    execution_digest_salt: Some(salt),
                }
            }),
            "signature_scope" => {
                self.observe_signature_scope_state(req)
                    .map(|(_, index_gen, _, live_digest)| {
                        let salt =
                            provider::execution_digest_salt(&index_gen, &live_digest, None, None);
                        FreshnessObservation::Passed {
                            index_generation: Some(index_gen),
                            execution_digest_salt: Some(salt),
                        }
                    })
            }
            "claims" => self.observe_claims_freshness(req).map(|(index_gen, salt)| {
                FreshnessObservation::Passed {
                    index_generation: Some(index_gen),
                    execution_digest_salt: Some(salt),
                }
            }),
            "score" => self.observe_score_freshness(params, req),
            "diff_bounds" => diff_bounds::observe_diff_bounds_freshness(params, req),
            _ => {
                return Err(AcddError::new(
                    ErrorCode::DomainCapabilityUnavailable,
                    format!("unknown code check 'code.{check}'"),
                ));
            }
        };
        res.map_err(|e| super::to_acdd_err(e, ErrorCode::GateVerificationFailed))
    }

    fn provide_context(
        &self,
        lens: &str,
        req: &DomainContextReq,
    ) -> std::result::Result<Value, AcddError> {
        match lens {
            "symbols" => self.provide_symbols(req),
            "tests" => self.provide_tests(req),
            "external_callers" => self.provide_external_callers(req),
            "review_signals" => Ok(self.provide_review_signals(req)),
            _ => {
                return Err(AcddError::new(
                    ErrorCode::DomainCapabilityUnavailable,
                    format!("unknown code context lens 'code.{lens}'"),
                ));
            }
        }
        .map_err(|e| super::to_acdd_err(e, ErrorCode::DomainCapabilityUnavailable))
    }
}
