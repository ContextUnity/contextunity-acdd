//! `acdd score` CLI subcommand delegating to the shared `AnalyzeMode::Score` owner.

use super::ctx::CliCodeCtx;
use acdd_core::response::{QueryOptions, ResponsePolicy};
use acdd_index::db::analyze::{AnalyzeMode, AnalyzeRequest};
use anyhow::Result;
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

pub(super) fn run_score(ctx: &CliCodeCtx<'_>, args: ScoreArgs) -> Result<(Value, Option<String>)> {
    let session = ctx
        .services
        .open_fresh_codemap(ctx.explicit_config, ctx.cache_dir)?;
    let env = ctx.code_env();
    let target = args.target.as_deref().unwrap_or("");
    let lint = crate::state_bridge::lint_if_enabled(env.adapter, env.lint);
    let mut page = QueryOptions::resolve(
        &ResponsePolicy::default(),
        Some(args.top.clamp(1, 100)),
        0,
        None,
        None,
    )?;
    if args.top == 0 {
        page.limit = 0;
    }

    let (scorecard, mut value) = if let Some(base_ref) = args.base.as_deref() {
        let report = crate::state_bridge::run_score_with_baseline_typed(
            session.reader(),
            env.root,
            lint,
            target,
            base_ref,
            &page,
        )?;
        let card = report.after.clone();
        (card, report.into_json()?)
    } else {
        let card = session.reader().analyze_score(&AnalyzeRequest {
            mode: AnalyzeMode::Score,
            target,
            to: None,
            include_cycles: None,
            page: &page,
            root: Some(env.root),
            base: None,
            policy: None,
            lint,
        })?;
        let val = serde_json::to_value(&card)?;
        (card, val)
    };

    if args.suggest_rules {
        #[cfg(feature = "lint")]
        {
            let suggestions = acdd_index::db::analyze::score_suggest::suggest_rules(&scorecard)?;
            if let Some(obj) = value.as_object_mut() {
                obj.insert(
                    "suggested_rules".to_owned(),
                    serde_json::to_value(suggestions)?,
                );
            }
        }
        #[cfg(not(feature = "lint"))]
        return Err(crate::state_bridge::lint_not_compiled().into());
    }
    Ok((value, None))
}
