//! Confined host-side baseline snapshot materialization and `code.score` domain check.

use super::super::worktree_db::{open_code_db_readonly_result, resolve_worktree_config};
use super::super::worktree_scope::index_generation;
use super::common::CodeDomainProvider;
use acdd_code::{
    pipeline,
    reader::codemap::CodeMapReader,
    spectrum::analyze::{
        score::{compute_score_delta, ScoreDelta, Scorecard},
        AnalyzeMode, AnalyzeRequest,
    },
};
use acdd_core::{
    contracts::ids::GitOid,
    format::hash::sha256_serde_json_hex,
    git::{materialize_git_tree, resolve_git_tree_or_commit},
    ports::{DomainCheckOutcome, DomainCheckReq, FreshnessObservation},
    response::{QueryOptions, ResponsePolicy},
};
use anyhow::{bail, Context, Result};
use serde_json::{json, Value};
use std::path::Path;

const SCORE_EPSILON: f64 = 1e-9;

/// Typed result of running `AnalyzeMode::Score` on both candidate and materialized baseline ref.
pub(crate) struct BaselineScoreReport {
    pub(crate) baseline_ref: String,
    pub(crate) baseline_oid: GitOid,
    pub(crate) before: Scorecard,
    pub(crate) after: Scorecard,
    pub(crate) delta: ScoreDelta,
}

impl BaselineScoreReport {
    pub(crate) fn into_json(self) -> Result<Value> {
        let mut value = serde_json::to_value(&self.after)?;
        if let Some(obj) = value.as_object_mut() {
            obj.insert("baseline_ref".to_owned(), json!(self.baseline_ref));
            obj.insert("baseline_oid".to_owned(), json!(self.baseline_oid.as_str()));
            obj.insert("baseline".to_owned(), serde_json::to_value(&self.before)?);
            obj.insert("regressions".to_owned(), json!(self.delta.regressed_axes));
            obj.insert("delta".to_owned(), json!(self.delta));
        }
        Ok(value)
    }
}

pub(crate) fn run_score_with_baseline_typed(
    reader: &CodeMapReader,
    root: &Path,
    lint: Option<&acdd_code::lint_contract::ArchitectureConfig>,
    target: &str,
    base_ref: &str,
    page: &QueryOptions,
) -> Result<BaselineScoreReport> {
    let base_trimmed = base_ref.trim();
    if base_trimmed.is_empty() {
        bail!("BASELINE_REF_MISSING: score --base requires a non-empty Git ref");
    }
    let after = reader.analyze_score(&AnalyzeRequest {
        mode: AnalyzeMode::Score,
        target,
        to: None,
        include_cycles: None,
        page,
        root: Some(root),
        base: None,
        policy: None,
        lint,
    })?;
    let (baseline_oid, tmp_dir) =
        materialize_git_tree(root, base_trimmed, "acdd-score-base", true)?;
    let base_db = tmp_dir.path().join(".acdd").join("code-map.sqlite");
    pipeline::build(tmp_dir.path(), &base_db, None)
        .with_context(|| format!("failed to index baseline ref '{base_trimmed}'"))?;
    let base_reader = CodeMapReader::open(&base_db, tmp_dir.path())?;
    let before = base_reader.analyze_score(&AnalyzeRequest {
        mode: AnalyzeMode::Score,
        target,
        to: None,
        include_cycles: None,
        page,
        root: Some(tmp_dir.path()),
        base: None,
        policy: None,
        lint,
    })?;
    drop(base_reader);
    drop(tmp_dir);

    let baseline_oid = GitOid::new(baseline_oid)
        .context("materialize_git_tree returned an invalid baseline Git OID")?;
    let delta = compute_score_delta(&before, &after);
    Ok(BaselineScoreReport {
        baseline_ref: base_trimmed.to_owned(),
        baseline_oid,
        before,
        after,
        delta,
    })
}

/// JSON wrapper used by `dispatch_analyze` for CLI `acdd score --base` and MCP `code_map_analyze`.
pub(crate) fn run_score_with_baseline(
    reader: &CodeMapReader,
    root: &Path,
    lint: Option<&acdd_code::lint_contract::ArchitectureConfig>,
    target: &str,
    base_ref: &str,
    page: &QueryOptions,
) -> Result<Value> {
    run_score_with_baseline_typed(reader, root, lint, target, base_ref, page)?.into_json()
}

#[cfg(feature = "lint")]
fn lint_config_digest(
    lint: &acdd_code::lint_contract::ArchitectureConfig,
    min_delta: f64,
) -> Result<String> {
    Ok(sha256_serde_json_hex(
        &json!({ "config": lint, "min_delta": min_delta }),
    )?)
}

#[cfg(not(feature = "lint"))]
fn lint_config_digest(
    _lint: &acdd_code::lint_contract::ArchitectureConfig,
    min_delta: f64,
) -> Result<String> {
    Ok(sha256_serde_json_hex(&json!({ "min_delta": min_delta }))?)
}

fn score_freshness_salt(
    index_gen: &str,
    baseline_oid: &str,
    lint: &acdd_code::lint_contract::ArchitectureConfig,
    min_delta: f64,
) -> Result<String> {
    let lint_digest = lint_config_digest(lint, min_delta)?;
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
        let reader =
            open_code_db_readonly_result(&self.root, &req.worktree, self.code_db.as_deref())?
                .context("CODE_MAP_MISSING: code.score requires an indexed worktree code-map")?;
        let index_gen = index_generation(Some(&reader));
        let wt_cfg = resolve_worktree_config(&self.root, &req.worktree, &self.config, &self.lint)?;
        let baseline_oid = resolve_git_tree_or_commit(&req.worktree, baseline_ref)?;
        let salt = score_freshness_salt(&index_gen, &baseline_oid, &wt_cfg.lint, min_delta)?;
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
        let reader =
            open_code_db_readonly_result(&self.root, &req.worktree, self.code_db.as_deref())?
                .context("CODE_MAP_MISSING: code.score requires an indexed worktree code-map")?;
        let index_gen = index_generation(Some(&reader));
        let wt_cfg = resolve_worktree_config(&self.root, &req.worktree, &self.config, &self.lint)?;
        let page = QueryOptions::resolve(&ResponsePolicy::default(), Some(10), 0, None, None)?;
        let report = run_score_with_baseline_typed(
            &reader,
            &req.worktree,
            super::command::lint_if_enabled(&wt_cfg.adapter, &wt_cfg.lint),
            "",
            baseline_ref,
            &page,
        )?;
        let salt = score_freshness_salt(
            &index_gen,
            report.baseline_oid.as_str(),
            &wt_cfg.lint,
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
