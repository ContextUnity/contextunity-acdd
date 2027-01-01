//! Confined host-side baseline snapshot materialization and `code.score` domain check
//! delegating to `acdd-code` over [`CodeProviderClient`].

use super::super::common::{code_provider_for, SubprocessCodeProvider};
use super::common::CodeDomainProvider;
use acdd_core::{
    contracts::facts::ScoreAxisId,
    contracts::ids::GitOid,
    format::hash::sha256_serde_json_hex,
    git::{materialize_git_tree, resolve_git_tree_or_commit},
    ports::{
        code_client::{
            score::ScorecardView, CodeLintOp, CodeProviderClient, CodeRequest, CodeResponse,
        },
        DomainCheckOutcome, DomainCheckReq, FreshnessObservation,
    },
};
use anyhow::{bail, Context, Result};
use serde::Serialize;
use serde_json::{json, Value};
use std::collections::BTreeMap;

const SCORE_EPSILON: f64 = 1e-9;

#[derive(Debug, Clone, Serialize)]
pub(crate) struct AxisDelta {
    pub(crate) id: ScoreAxisId,
    pub(crate) before: f64,
    pub(crate) after: f64,
    pub(crate) delta: f64,
    pub(crate) findings_delta: i64,
    pub(crate) regressed: bool,
}

#[derive(Debug, Clone, Serialize)]
pub(crate) struct ScoreDelta {
    pub(crate) overall_before: f64,
    pub(crate) overall_after: f64,
    pub(crate) overall_delta: f64,
    pub(crate) ai_slop_delta: f64,
    pub(crate) axes: Vec<AxisDelta>,
    pub(crate) regressed_axes: Vec<ScoreAxisId>,
}

pub(crate) fn host_score_delta(before: &ScorecardView, after: &ScorecardView) -> ScoreDelta {
    let before_axes: BTreeMap<ScoreAxisId, (f64, i64)> = before
        .axes
        .iter()
        .map(|a| (a.id, (a.score, a.raw_findings.cast_signed())))
        .collect();
    let mut axes = Vec::with_capacity(after.axes.len());
    let mut regressed_axes = Vec::new();
    for axis in &after.axes {
        let (prev_score, prev_findings) = before_axes
            .get(&axis.id)
            .copied()
            .unwrap_or((axis.score, axis.raw_findings.cast_signed()));
        let d = axis.score - prev_score;
        let regressed = d < -SCORE_EPSILON;
        if regressed {
            regressed_axes.push(axis.id);
        }
        axes.push(AxisDelta {
            id: axis.id,
            before: prev_score,
            after: axis.score,
            delta: d,
            findings_delta: axis.raw_findings.cast_signed() - prev_findings,
            regressed,
        });
    }
    ScoreDelta {
        overall_before: before.overall_score,
        overall_after: after.overall_score,
        overall_delta: after.overall_score - before.overall_score,
        ai_slop_delta: after.ai_slop_index - before.ai_slop_index,
        axes,
        regressed_axes,
    }
}

fn fetch_score(provider: &dyn CodeProviderClient, target: &str) -> Result<ScorecardView> {
    match provider.call(&CodeRequest::Score {
        target: target.to_owned(),
        include_suggestions: false,
        limit: Some(10),
    })? {
        CodeResponse::Score(result) => Ok(result.scorecard),
        CodeResponse::Error { code, message } => bail!("{code}: {message}"),
        other => bail!("unexpected score response from acdd-code: {other:?}"),
    }
}

fn read_optional_file_hash(path: &std::path::Path) -> Option<String> {
    // allow-discard: optional config or allow file may not exist on disk
    std::fs::read(path)
        .ok()
        .map(|bytes| acdd_core::format::hash::sha256_hex(&bytes))
}

fn score_freshness_salt(
    provider: &dyn CodeProviderClient,
    worktree: &std::path::Path,
    index_gen: &str,
    baseline_oid: &str,
    min_delta: f64,
) -> Result<String> {
    let acdd_yaml_hash =
        read_optional_file_hash(&worktree.join(acdd_core::config::ACDD_CONFIG_FILE));
    let allow_yaml_hash =
        read_optional_file_hash(&worktree.join(".acdd").join("lint").join("allow.yaml"));
    let rules_catalog = match provider.call(&CodeRequest::LintDetail {
        lint_op: CodeLintOp::Rules,
        categories: vec![],
        path: None,
        rule_id: None,
        allow_path: None,
        rule_ids: vec![],
        minimum_severity: None,
        diff_paths: None,
        baseline_ref: None,
        staged: false,
        no_baseline: false,
        no_cache: false,
        limit: None,
        offset: None,
        generation: None,
    })? {
        CodeResponse::LintDetail {
            rules,
            disabled_rules,
            ..
        } => json!({ "rules": rules, "disabled_rules": disabled_rules }),
        CodeResponse::Error { code, message } => bail!("{code}: {message}"),
        other => bail!("unexpected lint rules response from acdd-code: {other:?}"),
    };
    let lint_digest = sha256_serde_json_hex(&json!({
        "min_delta": min_delta,
        "acdd_yaml": acdd_yaml_hash,
        "allow_yaml": allow_yaml_hash,
        "rules_catalog": rules_catalog,
    }))?;
    Ok(format!(
        "index_generation={index_gen};baseline_oid={baseline_oid};lint_digest={lint_digest}"
    ))
}

fn parse_min_delta(params: &Value) -> Result<f64> {
    match params.get("min_delta") {
        None | Some(Value::Null) => Ok(0.0),
        Some(v) => v
            .as_f64()
            .filter(|x| x.is_finite())
            .context("code.score 'min_delta' must be a finite number"),
    }
}

/// Typed result of running `Score` on both candidate and materialized baseline ref.
pub(crate) struct BaselineScoreReport {
    pub(crate) baseline_ref: String,
    pub(crate) baseline_oid: GitOid,
    pub(crate) before: ScorecardView,
    pub(crate) after: ScorecardView,
    pub(crate) delta: ScoreDelta,
}

pub(crate) fn run_score_with_baseline_typed(
    provider: &dyn CodeProviderClient,
    root: &std::path::Path,
    target: &str,
    base_ref: &str,
) -> Result<BaselineScoreReport> {
    let base_trimmed = base_ref.trim();
    if base_trimmed.is_empty() {
        bail!("BASELINE_REF_MISSING: score --base requires a non-empty Git ref");
    }
    let after = fetch_score(provider, target)?;
    let (baseline_oid, tmp_dir) =
        materialize_git_tree(root, base_trimmed, "acdd-score-base", true)?;
    let base_db = tmp_dir.path().join(".acdd").join("code-map.sqlite");
    let base_provider = SubprocessCodeProvider::new(tmp_dir.path().to_path_buf(), base_db);
    match base_provider.call(&CodeRequest::Build {
        output: None,
        adapter_path: None,
        full: false,
    })? {
        CodeResponse::Build(_) => {}
        CodeResponse::Error { code, message } => {
            bail!("failed to index baseline ref '{base_trimmed}': {code}: {message}");
        }
        other => bail!("unexpected build response for baseline ref '{base_trimmed}': {other:?}"),
    }
    let before = fetch_score(&base_provider, target)
        .with_context(|| format!("failed to score baseline ref '{base_trimmed}'"))?;
    let baseline_oid = GitOid::new(baseline_oid)
        .context("materialize_git_tree returned an invalid baseline Git OID")?;
    let delta = host_score_delta(&before, &after);
    Ok(BaselineScoreReport {
        baseline_ref: base_trimmed.to_owned(),
        baseline_oid,
        before,
        after,
        delta,
    })
}

impl CodeDomainProvider {
    pub(super) fn observe_score_freshness(
        &self,
        params: &Value,
        req: &DomainCheckReq,
    ) -> Result<FreshnessObservation> {
        let baseline_ref = req
            .baseline_ref
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .context("BASELINE_REF_MISSING: code.score requires DomainCheckReq.baseline_ref")?;
        let min_delta = parse_min_delta(params)?;
        let provider = code_provider_for(&self.root, &req.worktree, self.code_db.as_deref());
        let after = fetch_score(&provider, "")?;
        let index_gen = after.generation;
        let baseline_oid = resolve_git_tree_or_commit(&req.worktree, baseline_ref)?;
        let salt = score_freshness_salt(
            &provider,
            &req.worktree,
            &index_gen,
            &baseline_oid,
            min_delta,
        )?;
        Ok(FreshnessObservation::Passed {
            index_generation: Some(index_gen),
            execution_digest_salt: Some(salt),
        })
    }

    pub(super) fn run_score_check(
        &self,
        params: &Value,
        req: &DomainCheckReq,
    ) -> Result<DomainCheckOutcome> {
        let Some(baseline_ref) = req
            .baseline_ref
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
        else {
            return Ok(DomainCheckOutcome::Failed {
                summary: "code.score failed: DomainCheckReq.baseline_ref is required".to_owned(),
                diagnostics: vec!["error_code: BASELINE_REF_MISSING".to_owned()],
            });
        };
        let min_delta = parse_min_delta(params)?;
        let provider = code_provider_for(&self.root, &req.worktree, self.code_db.as_deref());
        let report = run_score_with_baseline_typed(&provider, &req.worktree, "", baseline_ref)?;
        let salt = score_freshness_salt(
            &provider,
            &req.worktree,
            &report.after.generation,
            report.baseline_oid.as_str(),
            min_delta,
        )?;
        let receipt = serde_json::to_string(&json!({
            "baseline_ref": report.baseline_ref,
            "baseline_oid": report.baseline_oid,
            "min_delta": min_delta,
            "before": report.before,
            "after": report.after,
            "delta": report.delta,
        }))?;
        let required = report.delta.overall_before + min_delta;
        if report.delta.overall_after + SCORE_EPSILON >= required {
            Ok(DomainCheckOutcome::Passed {
                summary: format!(
                    "code.score passed: {:.2} -> {:.2} (delta {:+.2}, min_delta {:+.2})",
                    report.delta.overall_before,
                    report.delta.overall_after,
                    report.delta.overall_delta,
                    min_delta
                ),
                diagnostics: vec![receipt],
                execution_digest_salt: Some(salt),
            })
        } else {
            Ok(DomainCheckOutcome::Failed {
                summary: format!(
                    "code.score regressed: {:.2} -> {:.2} (delta {:+.2} < required {:+.2})",
                    report.delta.overall_before,
                    report.delta.overall_after,
                    report.delta.overall_delta,
                    min_delta
                ),
                diagnostics: vec![receipt],
            })
        }
    }
}
