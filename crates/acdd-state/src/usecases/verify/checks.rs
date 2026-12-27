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
    let (combined_index_gen, combined_salt) =
        collect_check_observations(provider, gate_def, req, &mut results, true)?;
    Ok((results, combined_index_gen, combined_salt))
}

/// Observes post-command freshness for every passed check directly from the provider
/// (never reusing pre-command cached salts for `docs.specs`, `docs.links`, or `spec.deltas_applied`).
pub(super) fn observe_gate_freshness(
    provider: &CompositeDomainProvider,
    gate_def: &GateDef,
    req: &DomainCheckReq,
    results: &[CheckResultRecord],
) -> Result<(Option<String>, Option<String>), AcddError> {
    let mut observed = results.to_vec();
    collect_check_observations(provider, gate_def, req, &mut observed, false)
}

/// Context for re-running domain checks after a succeeding `command:` refreshes the index.
pub(super) struct PostCommandRefreshCtx<'a> {
    pub(super) config: &'a crate::usecases::config::StateEngineConfig,
    pub(super) backend: &'a dyn crate::store::traits::StateBackend,
    pub(super) provider: &'a CompositeDomainProvider,
    pub(super) gate_def: &'a GateDef,
    pub(super) check_req: &'a DomainCheckReq,
    pub(super) cmd_outcome: Option<&'a crate::runner::command::CommandExecOutcome>,
    pub(super) skip_git_tree: bool,
    pub(super) before_tree: &'a acdd_core::contracts::ids::TreeOid,
}

/// When `command:` succeeded on an unchanged working tree and post-command freshness differs
/// from pre-command `(index_generation, live_files_digest)`, re-run checks and memory evidence
/// on the refreshed index (still outside `repo.lock`).
pub(super) fn refresh_checks_if_stale(
    ctx: PostCommandRefreshCtx<'_>,
    check_results: &mut Vec<CheckResultRecord>,
    index_generation: &mut Option<String>,
    live_files_digest: &mut Option<String>,
) -> Result<(), AcddError> {
    let command_succeeded = ctx
        .cmd_outcome
        .is_some_and(|c| !c.timed_out && !c.aborted && c.exit_code == Some(0));
    if !command_succeeded
        || ctx.gate_def.checks.is_empty()
        || !check_results.iter().all(|r| r.passed)
    {
        return Ok(());
    }
    if !ctx.skip_git_tree
        && crate::git_ops::snapshot::current_scope_tree(
            &ctx.check_req.worktree,
            None,
            &ctx.check_req.path_policy,
        )? != *ctx.before_tree
    {
        return Ok(());
    }
    let (post_index_gen, post_live_digest) =
        observe_gate_freshness(ctx.provider, ctx.gate_def, ctx.check_req, check_results)?;
    if post_index_gen == *index_generation && post_live_digest == *live_files_digest {
        return Ok(());
    }
    (*check_results, *index_generation, *live_files_digest) =
        run_gate_checks(ctx.provider, ctx.gate_def, ctx.check_req)?;
    super::memory_evidence::verify_memory_spec_evidence(
        ctx.config,
        ctx.backend,
        ctx.provider,
        ctx.check_req,
        ctx.gate_def,
        check_results,
    )
}

fn collect_check_observations(
    provider: &CompositeDomainProvider,
    gate_def: &GateDef,
    req: &DomainCheckReq,
    results: &mut [CheckResultRecord],
    reuse_cached_salt: bool,
) -> Result<(Option<String>, Option<String>), AcddError> {
    let mut index_generations = Vec::new();
    let mut salts = Vec::new();
    for (chk, result) in gate_def.checks.iter().zip(results.iter_mut()) {
        if !result.passed {
            continue;
        }
        if reuse_cached_salt
            && matches!(
                chk.check.as_str(),
                "docs.specs" | "docs.links" | "spec.deltas_applied"
            )
        {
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

    Ok((
        combine_check_observations(&index_generations),
        combine_check_observations(&salts),
    ))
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

/// Collect non-zero `TreeOid`s of sibling gates/containers in the same shard (`gate_id -> tree`).
/// Prefers `accepted_tree`; falls back to `claim_tree` so rejected review gates expose the reviewed tree.
pub(crate) fn collect_sibling_gate_trees(
    snapshot: &crate::types::RunGraphSnapshot,
    node: &crate::types::GateNodeRecord,
) -> std::collections::BTreeMap<String, acdd_core::contracts::ids::TreeOid> {
    let non_zero = |t: &&acdd_core::contracts::ids::TreeOid| !t.as_str().chars().all(|c| c == '0');
    snapshot
        .nodes
        .iter()
        .filter(|n| n.task_ref == node.task_ref && n.node_id != node.node_id)
        .filter_map(|n| {
            let gate_id = n.gate_id.as_str();
            let tree = n
                .accepted_tree
                .as_ref()
                .filter(non_zero)
                .or_else(|| n.claim_tree.as_ref().filter(non_zero))?;
            Some((gate_id.to_owned(), tree.clone()))
        })
        .collect()
}
