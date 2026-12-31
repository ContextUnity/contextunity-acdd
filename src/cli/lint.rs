//! `acdd lint` argument surface and dispatch delegating to `acdd-code` over `CodeProviderClient`.

use super::ctx::CliCodeCtx;
use acdd_core::contracts::ids::RuleId;
use acdd_core::ports::code_client::{
    CodeLintOp, CodeProviderClient, CodeRequest, CodeResponse, EffectiveAdapterWire,
    LintCategoryWire, LintSeverityWire,
};
use acdd_core::subsystems::ToolId;
use anyhow::{bail, Result};
use clap::{Args, Subcommand};
use serde_json::{json, Value};
use std::path::{Path, PathBuf};
#[cfg(feature = "lint")]
use {
    super::ctx::require_subsystem,
    crate::format::{self, OperationKind, OutputFormat},
    crate::state_bridge::diff_paths::resolve_lint_diff_scope,
    acdd_core::subsystems::SubsystemId,
};

type LintOutput = (Value, Option<String>);

/// Arguments of `acdd lint`.
#[expect(clippy::struct_excessive_bools, reason = "independent CLI lint flags")]
#[derive(Args, Debug)]
pub struct LintArgs {
    /// Optional lint subcommand (`eval`).
    #[command(subcommand)]
    pub subcommand: Option<LintCommand>,
    /// Optional workspace-relative file, directory, or glob target (omit for full workspace).
    pub target: Option<String>,
    /// Lint categories (`arch`, `duplicates`, `dead_tails`, `cycles`, `syntax`, `docs`, or `all`).
    #[arg(long, value_delimiter = ',')]
    pub categories: Option<Vec<String>>,
    /// Filter diagnostics to exact rule IDs (the rule's `invariant:` field is not matched).
    #[arg(long = "rule", alias = "rules", value_delimiter = ',')]
    pub rule: Option<Vec<String>>,
    /// Minimum diagnostic severity (`warn` or `error`).
    #[arg(long)]
    pub severity: Option<String>,
    /// Maximum violations per page (1..=100).
    #[arg(long, default_value_t = 100)]
    pub limit: usize,
    /// Result page offset.
    #[arg(long, default_value_t = 0)]
    pub offset: usize,
    /// Response detail (`compact` or `full`).
    #[arg(long)]
    pub detail: Option<String>,
    /// Continuation generation from the preceding result page.
    #[arg(long)]
    pub generation: Option<String>,
    /// Strictly read-only live post-edit advisory pulse for workspace-relative paths (none: the edit targets of a
    /// harness PostToolUse envelope on stdin).
    #[arg(long = "live-edit", num_args = 0..)]
    pub live_edit: Option<Vec<String>>,
    /// Answer `--live-edit` advisories in this harness's native PostToolUse response format.
    #[arg(long, value_enum, requires = "live_edit")]
    pub harness: Option<super::hooks::HarnessKind>,
    /// Lint only staged changes (`git diff --cached`).
    #[arg(long, conflicts_with_all = ["changed", "base", "live_edit", "write_allow"])]
    pub staged: bool,
    /// Lint only working-tree changes against `HEAD` (including untracked files).
    #[arg(long, conflicts_with_all = ["staged", "base", "live_edit", "write_allow"])]
    pub changed: bool,
    /// Lint only changes against the given Git revision or ref.
    #[arg(long, value_name = "REF", conflicts_with_all = ["staged", "changed", "live_edit", "write_allow"])]
    pub base: Option<String>,
    /// Operator-only: regenerate `.acdd/lint/allow.yaml` (or `--allow-file`) from current lint findings.
    #[arg(long = "write-allow", alias = "regenerate-allow")]
    pub write_allow: bool,
    /// Optional workspace-relative allow-baseline file path (default `.acdd/lint/allow.yaml`).
    #[arg(long = "allow-file")]
    pub allow_file: Option<PathBuf>,
    /// List active repository and embedded lint rules with origin and fix text.
    #[arg(long = "list-rules", conflicts_with_all = ["live_edit", "staged", "changed", "base", "write_allow", "allow_file"])]
    pub list_rules: bool,
    /// List every callable above the complexity limit without Git baseline suppression (full debt listing).
    #[arg(long = "no-baseline", conflicts_with_all = ["staged", "changed", "base", "live_edit", "write_allow", "list_rules"])]
    pub no_baseline: bool,
    /// Re-evaluate instead of reusing the report persisted beside the index for this generation, then refresh it.
    #[arg(long = "no-cache", conflicts_with_all = ["live_edit", "list_rules"])]
    pub no_cache: bool,
}

#[cfg(feature = "lint")]
fn rendered(ctx: &CliCodeCtx<'_>, val: Value) -> LintOutput {
    let rendered = (ctx.output_format != OutputFormat::Json).then(|| {
        format::render_for_operation(
            &val,
            ctx.output_format,
            ToolId::CodeMapLint.as_str(),
            None,
            OperationKind::Navigation,
        )
    });
    (val, rendered)
}

#[cfg(feature = "lint")]
fn expand_categories(categories: Option<&[String]>) -> Result<Vec<String>> {
    let mut out = Vec::new();
    for item in categories.into_iter().flatten().map(|c| c.trim()) {
        match item {
            "" => {}
            "all" => out.extend(LintCategoryWire::ALL.iter().map(|c| c.as_str().to_owned())),
            other => {
                if LintCategoryWire::ALL.iter().any(|c| c.as_str() == other) {
                    out.push(other.to_owned());
                } else {
                    bail!("unknown lint category '{other}'");
                }
            }
        }
    }
    Ok(out)
}

#[cfg(feature = "lint")]
fn parse_min_severity(raw: Option<&str>) -> Result<Option<LintSeverityWire>> {
    raw.map(str::trim)
        .filter(|s| !s.is_empty())
        .map(|s| match s {
            "warn" => Ok(LintSeverityWire::Warn),
            "error" => Ok(LintSeverityWire::Error),
            other => bail!("invalid --severity '{other}'; expected 'warn' or 'error'"),
        })
        .transpose()
}

#[cfg(feature = "lint")]
fn parse_rule_ids(rules: Option<&[String]>) -> Result<Vec<RuleId>> {
    rules
        .into_iter()
        .flatten()
        .map(|s| s.trim())
        .filter(|s| !s.is_empty())
        .map(RuleId::new)
        .collect::<std::result::Result<_, _>>()
        .map_err(Into::into)
}

#[cfg(feature = "lint")]
fn insert_opt<T: serde::Serialize>(
    map: &mut serde_json::Map<String, Value>,
    key: &str,
    value: Option<T>,
) {
    if let Some(v) = value {
        map.insert(key.to_owned(), json!(v));
    }
}

#[cfg(feature = "lint")]
fn insert_non_empty<T: serde::Serialize>(
    map: &mut serde_json::Map<String, Value>,
    key: &str,
    items: &[T],
) {
    if !items.is_empty() {
        map.insert(key.to_owned(), json!(items));
    }
}

#[cfg(feature = "lint")]
fn build_lint_detail_request(
    ctx: &CliCodeCtx<'_>,
    args: &LintArgs,
) -> Result<(CodeLintOp, CodeRequest)> {
    let minimum_severity = parse_min_severity(args.severity.as_deref())?;
    let categories = expand_categories(args.categories.as_deref())?;
    let rule_ids = parse_rule_ids(args.rule.as_deref())?;
    let rule_id = rule_ids.first().cloned();
    let lint_op = if args.list_rules {
        CodeLintOp::Rules
    } else if args.write_allow {
        CodeLintOp::Allow
    } else {
        CodeLintOp::Report
    };
    let (diff_paths, baseline_ref, staged) = if matches!(lint_op, CodeLintOp::Rules) {
        (None, None, false)
    } else {
        resolve_lint_diff_scope(ctx.root, args.staged, args.changed, args.base.as_deref())?
    };
    let allow_path = args
        .allow_file
        .as_deref()
        .map(|p| p.to_string_lossy().into_owned());
    let req = CodeRequest::LintDetail {
        lint_op,
        categories,
        path: args.target.clone(),
        rule_id,
        allow_path,
        rule_ids,
        minimum_severity,
        diff_paths,
        baseline_ref,
        staged,
        no_baseline: args.no_baseline,
        no_cache: args.no_cache,
        limit: Some(args.limit),
        offset: Some(args.offset),
        generation: args.generation.clone(),
    };
    Ok((lint_op, req))
}

#[cfg(feature = "lint")]
fn format_lint_detail_response(
    ctx: &CliCodeCtx<'_>,
    resp: CodeResponse,
    list_rules: bool,
    write_allow: bool,
    allow_file: Option<&Path>,
) -> Result<LintOutput> {
    let CodeResponse::LintDetail {
        generation,
        summary,
        findings,
        rules,
        allow_entries,
        total,
        offset,
        limit,
        has_more,
        next_offset,
        categories,
        disabled_rules,
        skipped_categories,
        skipped_rules,
        ..
    } = resp
    else {
        match resp {
            CodeResponse::Error { code, message } => bail!("{code}: {message}"),
            other => bail!("unexpected lint response from acdd-code: {other:?}"),
        }
    };
    if list_rules {
        let repository_count = rules.iter().filter(|r| r.origin == "repository").count();
        let embedded_count = rules.iter().filter(|r| r.origin == "embedded").count();
        let mut val = json!({
            "mode": "rule_catalog",
            "total": summary.rules_evaluated,
            "repository_count": repository_count,
            "embedded_count": embedded_count,
            "rules": rules,
        });
        if let Some(map) = val.as_object_mut() {
            insert_non_empty(map, "disabled_rules", &disabled_rules);
            insert_non_empty(map, "skipped_categories", &skipped_categories);
        }
        return Ok(rendered(ctx, val));
    }
    let mut summary_obj = json!({
        "rules_evaluated": summary.rules_evaluated,
        "total": total.unwrap_or(findings.len() as u64),
        "errors": summary.errors,
        "warnings": summary.warnings,
    });
    if let Some(map) = summary_obj.as_object_mut() {
        insert_opt(map, "suppressed", summary.suppressed);
    }
    let mut val = json!({
        "mode": "lint",
        "generation": generation,
        "summary": summary_obj,
        "items": findings,
        "allow_entries": allow_entries,
    });
    if let Some(map) = val.as_object_mut() {
        insert_non_empty(map, "categories", &categories);
        insert_opt(map, "total", total);
        insert_opt(map, "offset", offset);
        insert_opt(map, "limit", limit);
        insert_opt(map, "has_more", has_more);
        insert_opt(map, "next_offset", next_offset);
        insert_non_empty(map, "skipped_categories", &skipped_categories);
        insert_non_empty(map, "skipped_rules", &skipped_rules);
        if write_allow {
            let rel_allow = allow_file
                .map(|p| p.to_string_lossy().replace('\\', "/"))
                .unwrap_or_else(|| ".acdd/lint/allow.yaml".to_owned());
            map.insert(
                "allow_baseline".to_owned(),
                json!({
                    "path": rel_allow,
                    "entries": allow_entries.len(),
                    "written": true,
                }),
            );
        }
    }
    // Returning `(val, None)` lets `present::emit_cli_result` render both Markdown/JSON
    // and bail with non-zero exit when `summary.errors > 0`.
    Ok((val, None))
}

#[cfg(feature = "lint")]
pub(super) fn run(ctx: &CliCodeCtx<'_>, args: LintArgs) -> Result<LintOutput> {
    require_subsystem(ctx.adapter, SubsystemId::Lint)?;
    if let Some(LintCommand::Eval { rule }) = &args.subcommand {
        let bytes = crate::state_bridge::common::run_code_lint_eval(
            ctx.root,
            ctx.services.code_db(),
            rule.as_deref(),
        )?;
        return Ok((serde_json::from_slice(&bytes)?, None));
    }
    if args.live_edit.is_some() {
        return live_edit(ctx, args);
    }
    let (lint_op, req) = build_lint_detail_request(ctx, &args)?;
    let provider = ctx.services.code_provider();
    if !matches!(lint_op, CodeLintOp::Rules) {
        let refresh = CodeRequest::RefreshWorktreeIndex {
            adapter: EffectiveAdapterWire::from_adapter(ctx.adapter),
            explicit_db: false,
        };
        if let CodeResponse::Error { code, message } = provider.call(&refresh)? {
            bail!("{code}: {message}");
        }
    }
    let resp = provider.call(&req)?;
    format_lint_detail_response(
        ctx,
        resp,
        args.list_rules,
        args.write_allow,
        args.allow_file.as_deref(),
    )
}

#[cfg(feature = "lint")]
pub(super) fn run_live_edit_fast(
    root: &std::path::Path,
    db: &std::path::Path,
    adapter: &acdd_core::config::Adapter,
    output_format: OutputFormat,
    args: LintArgs,
) -> Result<LintOutput> {
    require_subsystem(adapter, SubsystemId::Lint)?;
    anyhow::ensure!(
        !args.write_allow && args.allow_file.is_none(),
        "--write-allow and --allow-file cannot be combined with --live-edit"
    );
    let mut live_paths = args.live_edit.unwrap_or_default();
    if let Some(t) = args
        .target
        .as_deref()
        .map(|s| s.trim())
        .filter(|s| !s.is_empty())
    {
        live_paths.insert(0, t.to_owned());
    }
    let mut checkout_root = ctx.root.to_path_buf();
    let mut tool_result = None;
    let mut session_id = None;
    let mut scope_key = "primary".to_owned();
    if live_paths.is_empty() {
        let input = super::hooks::live_edit_input(root, adapter);
        checkout_root = input.checkout_root;
        live_paths = input.paths;
        tool_result = input.result;
        session_id = input.session_id;
        scope_key = input.scope_key;
    }
    let provider =
        crate::state_bridge::SubprocessCodeProvider::new(checkout_root, db.to_path_buf());
    let resp = provider.call(&CodeRequest::EditPulse {
        paths: live_paths.clone(),
        git_baseline: Some("HEAD".to_owned()),
        adapter: Some(EffectiveAdapterWire::from_adapter(adapter)),
    })?;
    let val = match resp {
        CodeResponse::EditPulse {
            checked_paths,
            skipped_paths,
            lines,
            findings,
        } => json!({
            "checked_paths": checked_paths,
            "skipped_paths": skipped_paths,
            "lines": lines,
            "findings": findings,
        }),
        CodeResponse::Error { code, message } => bail!("{code}: {message}"),
        other => bail!("unexpected edit_pulse response from acdd-code: {other:?}"),
    };
    let text = (output_format != OutputFormat::Json).then(|| {
        format::render_for_operation(
            &val,
            output_format,
            ToolId::CodeMapLint.as_str(),
            None,
            OperationKind::Navigation,
        )
    });
    let text = match (args.harness, text) {
        (Some(kind), Some(advisory)) if !advisory.is_empty() => {
            let key = format!("{scope_key}:{}", live_paths.join(","));
            super::hooks::guard_post_edit(
                root,
                adapter,
                session_id.as_deref(),
                &key,
                advisory,
            )
            .map(|msg| super::hooks::encode_post(kind, &msg, tool_result.as_deref()))
        }
        (_, text) => text,
    };
    Ok((val, text))
}

#[cfg(feature = "lint")]
fn live_edit(ctx: &CliCodeCtx<'_>, args: LintArgs) -> Result<LintOutput> {
    let db = acdd_core::config::resolve_code_db_path(ctx.root, None);
    run_live_edit_fast(ctx.root, &db, ctx.adapter, ctx.output_format, args)
}

/// Subcommands under `acdd lint`.
#[derive(Subcommand, Debug)]
pub enum LintCommand {
    /// Evaluate per-rule fail/pass/skip example fixtures strictly in memory.
    Eval {
        /// Filter evaluation to exact rule IDs (the rule's `invariant:` field is not matched).
        #[arg(long = "rule", alias = "rules", value_delimiter = ',')]
        rule: Option<Vec<String>>,
    },
}
