//! `acdd score` CLI subcommand delegating to `acdd-code` over `CodeProviderClient`.

use super::ctx::CliCodeCtx;
use crate::state_bridge::code_domain::host_score_delta;
use crate::state_bridge::SubprocessCodeProvider;
use acdd_core::git::materialize_git_tree;
use acdd_core::ports::code_client::score::ScoreResultView;
use acdd_core::ports::code_client::{CodeProviderClient, CodeRequest, CodeResponse};
use anyhow::{bail, Context, Result};
use clap::Args;
use serde_json::Value;

/// Arguments of `acdd score`.
#[derive(Args, Debug)]
pub struct ScoreArgs {
    /// Optional workspace-relative directory or file target (omit for full repository).
    pub target: Option<String>,
    /// Optional Git baseline ref or commit for exact before/after score delta comparison.
    #[arg(long, value_name = "REF")]
    pub base: Option<String>,
    /// Maximum number of top remediation hotspots to return (0 omits hotspots).
    #[arg(long, default_value_t = 10)]
    pub top: usize,
    /// Emit deterministic, `acdd validate`-clean draft `.acdd/lint/` rule suggestions.
    #[arg(long = "suggest-rules")]
    pub suggest_rules: bool,
}

fn fetch_score(
    provider: &dyn CodeProviderClient,
    target: &str,
    include_suggestions: bool,
    limit: Option<usize>,
) -> Result<ScoreResultView> {
    match provider.call(&CodeRequest::Score {
        target: target.to_owned(),
        include_suggestions,
        limit,
    })? {
        CodeResponse::Score(result) => Ok(result),
        CodeResponse::Error { code, message } => bail!("{code}: {message}"),
        other => bail!("unexpected score response from acdd-code: {other:?}"),
    }
}

pub(super) fn run_score(ctx: &CliCodeCtx<'_>, args: ScoreArgs) -> Result<(Value, Option<String>)> {
    let target = args.target.as_deref().unwrap_or("");
    let limit = if args.top == 0 {
        Some(0)
    } else {
        Some(args.top.clamp(1, 100))
    };
    let provider = ctx.services.code_provider();
    let after_result = fetch_score(&provider, target, args.suggest_rules, limit)?;
    let mut value = serde_json::to_value(&after_result.scorecard)?;

    if let Some(base_ref) = args.base.as_deref() {
        let base_trimmed = base_ref.trim();
        if base_trimmed.is_empty() {
            bail!("BASELINE_REF_MISSING: score --base requires a non-empty Git ref");
        }
        let (baseline_oid, tmp_dir) =
            materialize_git_tree(ctx.root, base_trimmed, "acdd-score-base", true)?;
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
            other => {
                bail!("unexpected build response for baseline ref '{base_trimmed}': {other:?}")
            }
        }
        let before = fetch_score(&base_provider, target, false, limit)
            .with_context(|| format!("failed to score baseline ref '{base_trimmed}'"))?
            .scorecard;
        let delta = host_score_delta(&before, &after_result.scorecard);
        if let Some(obj) = value.as_object_mut() {
            obj.insert(
                "baseline_ref".to_owned(),
                Value::String(base_trimmed.to_owned()),
            );
            obj.insert("baseline_oid".to_owned(), Value::String(baseline_oid));
            obj.insert("baseline".to_owned(), serde_json::to_value(&before)?);
            obj.insert(
                "regressions".to_owned(),
                serde_json::to_value(&delta.regressed_axes)?,
            );
            obj.insert("delta".to_owned(), serde_json::to_value(&delta)?);
        }
    }

    if args.suggest_rules {
        if let Some(obj) = value.as_object_mut() {
            obj.insert(
                "suggested_rules".to_owned(),
                serde_json::to_value(&after_result.suggestions)?,
            );
        }
    }
    Ok((value, None))
}
