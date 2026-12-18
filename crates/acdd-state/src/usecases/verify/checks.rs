//! Domain `checks:` execution and freshness observation for `verify`.

use crate::types::CheckResultRecord;
use crate::workflow::GateDef;
use acdd_core::errors::{AcddError, ErrorCode};
use acdd_core::ports::{
    CompositeDomainProvider, DomainCheckOutcome, DomainCheckReq, FreshnessObservation,
};

pub(super) type GateChecksOutput = (Vec<CheckResultRecord>, Option<String>, Option<String>);

pub(crate) fn split_qualified_check(check: &str) -> Result<(&str, &str), AcddError> {
    check.split_once('.').ok_or_else(|| {
        AcddError::new(
            ErrorCode::WorkflowSchemaInvalid,
            format!("check '{check}' must be qualified as '<domain>.<check>'"),
        )
    })
}

pub(super) fn run_gate_checks(
    provider: &CompositeDomainProvider,
    gate_def: &GateDef,
    req: &DomainCheckReq,
) -> Result<GateChecksOutput, AcddError> {
    let mut results = gate_def
        .checks
        .iter()
        .map(|chk| run_check(provider, &chk.check, &chk.with, req))
        .collect::<Result<Vec<_>, _>>()?;
    let mut index_generations = Vec::new();
    let mut salts = Vec::new();
    for (chk, result) in gate_def.checks.iter().zip(&mut results) {
        if !result.passed {
            continue;
        }
        if matches!(
            chk.check.as_str(),
            "docs.specs" | "docs.links" | "spec.deltas_applied"
        ) {
            if let Some(ref salt) = result.execution_digest_salt {
                salts.push(format!("{}:{salt}", chk.check));
                continue;
            }
        }
        let (index_generation, salt) =
            observe_check_freshness(provider, &chk.check, &chk.with, req)?;
        if let Some(gen) = index_generation {
            index_generations.push(format!("{}:{gen}", chk.check));
        }
        if let Some(ref salt) = salt {
            salts.push(format!("{}:{salt}", chk.check));
        }
        result.execution_digest_salt = salt;
    }

    let combined_index_gen = combine_check_observations(&index_generations);
    let combined_salt = combine_check_observations(&salts);
    Ok((results, combined_index_gen, combined_salt))
}

/// Runs one qualified domain check into its result record; provider errors fail the gate.
fn run_check(
    provider: &CompositeDomainProvider,
    check: &str,
    with: &serde_json::Value,
    req: &DomainCheckReq,
) -> Result<CheckResultRecord, AcddError> {
    let (domain, check_name) = split_qualified_check(check)?;
    let (passed, summary, diagnostics, execution_digest_salt) =
        match provider.run_check(check, with, req) {
            Ok(DomainCheckOutcome::Passed {
                summary,
                diagnostics,
                execution_digest_salt,
            }) => (true, summary, diagnostics, execution_digest_salt),
            Ok(DomainCheckOutcome::Failed {
                summary,
                diagnostics,
            }) => (false, summary, diagnostics, None),
            Err(err) => {
                return Err(provider_error(
                    &err,
                    &format!("domain check '{check}' errored"),
                ))
            }
        };
    Ok(CheckResultRecord {
        domain: domain.to_owned(),
        check: check_name.to_owned(),
        passed,
        summary,
        diagnostics,
        execution_digest_salt,
    })
}

/// Observes post-check freshness of a passed check as `(index_generation, execution_digest_salt)`.
fn observe_check_freshness(
    provider: &CompositeDomainProvider,
    check: &str,
    with: &serde_json::Value,
    req: &DomainCheckReq,
) -> Result<(Option<String>, Option<String>), AcddError> {
    match provider.observe_freshness(check, with, req) {
        Ok(FreshnessObservation::Passed {
            index_generation,
            execution_digest_salt,
        }) => Ok((index_generation, execution_digest_salt)),
        Ok(FreshnessObservation::Failed { summary }) => Err(AcddError::new(
            ErrorCode::GateVerificationFailed,
            format!("domain check '{check}' freshness failed after checks: {summary}"),
        )),
        Err(err) => Err(provider_error(
            &err,
            &format!("domain check '{check}' freshness errored"),
        )),
    }
}

/// Preserves a typed provider error, else reports `context` as a gate verification failure.
fn provider_error(err: &anyhow::Error, context: &str) -> AcddError {
    AcddError::from_anyhow(err).cloned().unwrap_or_else(|| {
        AcddError::new(
            ErrorCode::GateVerificationFailed,
            format!("{context}: {err}"),
        )
    })
}

/// Join non-empty check observation salts or index generations deterministically (`None` if empty).
pub(crate) fn combine_check_observations(items: &[String]) -> Option<String> {
    if items.is_empty() {
        None
    } else {
        Some(items.join("|"))
    }
}
