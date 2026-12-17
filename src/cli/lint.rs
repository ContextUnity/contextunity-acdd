//! `acdd lint` argument surface and dispatch (rule eval, live-edit pulse, rule catalog, and full lint runs).

use super::ctx::CliCodeCtx;
use anyhow::Result;
use clap::{Args, Subcommand};
use serde_json::Value;
use std::path::PathBuf;
#[cfg(feature = "lint")]
use {
    super::ctx::{parse_cli_detail, require_subsystem},
    crate::format::{self, OperationKind, OutputFormat},
    crate::state_bridge::lint_domain::GatedCategories,
    acdd_core::response::{QueryOptions, ResponsePolicy},
    acdd_core::subsystems::SubsystemId,
    acdd_index::db::lint as db_lint,
    acdd_lint::{LintCategory, LintSeverity},
    serde_json::{json, Map},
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
    /// Strictly read-only live post-edit advisory pulse for 1+ workspace-relative paths.
    #[arg(long = "live-edit", num_args = 1..)]
    pub live_edit: Option<Vec<String>>,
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
}

#[cfg(feature = "lint")]
fn rendered(ctx: &CliCodeCtx<'_>, val: Value) -> LintOutput {
    let rendered = (ctx.output_format != OutputFormat::Json).then(|| {
        format::render_for_operation(
            &val,
            ctx.output_format,
            "code_map_lint",
            None,
            OperationKind::Navigation,
        )
    });
    (val, rendered)
}

#[cfg(feature = "lint")]
fn parse_categories(categories: Option<Vec<String>>) -> Result<Option<Vec<LintCategory>>> {
    let mut out = Vec::new();
    for item in categories.iter().flatten().map(|c| c.trim()) {
        match item {
            "" => {}
            "all" => out.extend_from_slice(LintCategory::ALL),
            other => out.push(other.parse::<LintCategory>()?),
        }
    }
    Ok((!out.is_empty()).then_some(out))
}

#[cfg(feature = "lint")]
fn trimmed_rule_ids(rule: Option<Vec<String>>) -> Option<Vec<String>> {
    let ids: Vec<String> = rule
        .into_iter()
        .flatten()
        .map(|r| r.trim().to_owned())
        .filter(|r| !r.is_empty())
        .collect();
    (!ids.is_empty()).then_some(ids)
}

#[cfg(feature = "lint")]
pub(super) fn run(ctx: &CliCodeCtx<'_>, args: LintArgs) -> Result<LintOutput> {
    require_subsystem(ctx.adapter, SubsystemId::Lint)?;
    if let Some(LintCommand::Eval { rule }) = &args.subcommand {
        let rule_ids = trimmed_rule_ids(rule.clone());
        let snapshot = ctx.services.open_strict_readonly_codemap();
        let val = db_lint::eval_rules(&db_lint::RuleEvalRequest {
            reader: snapshot.as_ref().map(|s| s.reader()),
            architecture: Some(ctx.services.lint()),
            rule_ids: rule_ids.as_deref(),
            link_fn: acdd_index::linker::link_compact_with_typed_registry,
        })?;
        return Ok((val, None));
    }
    if args.live_edit.is_some() {
        return live_edit(ctx, args);
    }
    let gated = GatedCategories::resolve(
        &ctx.adapter.modules,
        parse_categories(args.categories.clone())?.as_deref(),
    )?;
    let categories = gated.categories.clone();
    let minimum_severity = args
        .severity
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::parse::<LintSeverity>)
        .transpose()?;
    let rule_ids = trimmed_rule_ids(args.rule.clone());
    if args.list_rules {
        let snapshot = ctx.services.open_strict_readonly_codemap();
        let catalog = db_lint::rule_catalog(
            snapshot.as_ref().map(|s| s.reader()),
            Some(ctx.services.lint()),
            categories.as_deref(),
            rule_ids.as_deref(),
            minimum_severity,
        )?;
        let mut catalog = serde_json::to_value(&catalog)?;
        gated.annotate(&mut catalog);
        return Ok(rendered(ctx, catalog));
    }
    let page = QueryOptions::resolve(
        &ctx.adapter.response,
        Some(args.limit),
        args.offset,
        parse_cli_detail(args.detail.as_deref())?,
        args.generation.clone(),
    )?;
    let resolved_diff = crate::state_bridge::lint_domain::resolve_cli_lint_diff(
        ctx.root,
        args.staged,
        args.changed,
        args.base.as_deref(),
    )?;
    if resolved_diff.as_ref().is_some_and(|(p, _)| p.is_empty()) {
        let cats = categories
            .as_deref()
            .unwrap_or(&LintCategory::DEFAULT_VERIFY);
        let min_sev = minimum_severity.unwrap_or(LintSeverity::Warn);
        let by_category: Map<String, Value> = cats
            .iter()
            .map(|c| (c.as_str().to_owned(), json!(0)))
            .collect();
        let mut empty = json!({
            "mode": "lint",
            "target": args.target.as_deref().map(str::trim).unwrap_or(""),
            "categories": cats.iter().map(|c| c.as_str()).collect::<Vec<_>>(),
            "minimum_severity": min_sev.as_str(),
            "summary": { "total": 0, "errors": 0, "warnings": 0, "rules_evaluated": 0, "by_category": Value::Object(by_category) },
            "items": [], "total": 0, "offset": 0, "limit": page.limit, "has_more": false, "next_offset": null, "generation": "",
        });
        gated.annotate(&mut empty);
        return Ok((empty, None));
    }
    crate::state_bridge::lint_domain::ensure_fresh_worktree_index(
        ctx.root,
        ctx.db,
        ctx.adapter,
        ctx.explicit_config,
        ctx.cache_dir,
        None,
    )?;
    let session = ctx.services.open_locked_codemap()?;
    let reader = session.reader();
    let lint_req = db_lint::LintRequest {
        target: args
            .target
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty()),
        paths: resolved_diff.as_ref().map(|(p, _)| p.as_slice()),
        categories: categories.as_deref(),
        rule_ids: rule_ids.as_deref(),
        minimum_severity,
        architecture: Some(ctx.services.lint()),
        workspace_root: Some(ctx.root),
        page: &page,
    };
    let diff = db_lint::LintDiffContext {
        diff_paths: resolved_diff
            .as_ref()
            .map_or(&[][..], |(p, _)| p.as_slice()),
        baseline_ref: resolved_diff.as_ref().and_then(|(_, b)| b.as_deref()),
        custom_allow_path: args.allow_file.as_deref(),
        no_baseline: args.no_baseline,
        ..Default::default()
    };
    if !args.write_allow {
        let mut report = reader.run_lint_with_diff(&lint_req, Some(&diff))?;
        gated.annotate(&mut report);
        return Ok((report, None));
    }
    let (rel_path, norm) =
        db_lint::allow::resolve_confined_allow_rel(ctx.root, diff.custom_allow_path)?;
    let mut all_violations = Vec::new();
    let mut next_offset = Some(0usize);
    let mut scan_gen = args.generation;
    while let Some(off) = next_offset {
        let p = QueryOptions::resolve(
            &ResponsePolicy::default(),
            Some(100),
            off,
            None,
            scan_gen.take(),
        )?;
        let scan_diff = db_lint::LintDiffContext {
            bypass_allow: true,
            ..diff
        };
        let resp = reader.run_lint_with_diff(
            &db_lint::LintRequest {
                page: &p,
                ..lint_req
            },
            Some(&scan_diff),
        )?;
        scan_gen = resp
            .get("generation")
            .and_then(Value::as_str)
            .map(str::to_owned);
        if let Some(items) = resp.get("items").and_then(Value::as_array) {
            all_violations.extend(items.iter().cloned());
        }
        next_offset = resp
            .get("next_offset")
            .and_then(Value::as_u64)
            .map(usize::try_from)
            .transpose()?;
    }
    let previous = db_lint::allow::load_allow_file(ctx.root, diff.custom_allow_path)?;
    let allow_obj =
        db_lint::allow::allow_file_from_violation_values(&all_violations, previous.as_ref());
    crate::state_bridge::lint_domain::write_lint_allow_file(ctx.root, &rel_path, &allow_obj)?;
    let mut resp = reader.run_lint_with_diff(&lint_req, Some(&diff))?;
    gated.annotate(&mut resp);
    resp["allow_baseline"] =
        json!({ "path": norm, "entries": allow_obj.entries.len(), "written": true });
    Ok((resp, None))
}

#[cfg(feature = "lint")]
fn live_edit(ctx: &CliCodeCtx<'_>, args: LintArgs) -> Result<LintOutput> {
    anyhow::ensure!(
        !args.write_allow && args.allow_file.is_none(),
        "--write-allow and --allow-file cannot be combined with --live-edit"
    );
    let mut live_paths = args.live_edit.unwrap_or_default();
    if let Some(t) = args
        .target
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        live_paths.insert(0, t.to_owned());
    }
    let policy = acdd_core::path_policy::WorkspacePathPolicy::default();
    let snapshot = ctx.services.open_strict_readonly_codemap();
    let reader = snapshot.as_ref().map(|s| s.reader());
    let report = acdd_index::db::evaluate_edit_pulse(
        reader,
        &db_lint::EditPulseRequest {
            workspace_root: ctx.root,
            paths: &live_paths,
            architecture: Some(ctx.services.lint()),
            policy: &policy,
            git_baseline: Some("HEAD"),
            adapter: Some(ctx.adapter),
            link_fn: Some(acdd_index::linker::link_compact_with_typed_registry),
        },
    )?;
    Ok(rendered(ctx, serde_json::to_value(&report)?))
}

/// `acdd lint` stays visible in `--help` but fails at dispatch when the `lint` feature is not compiled.
#[cfg(not(feature = "lint"))]
pub(super) fn run(_: &CliCodeCtx<'_>, _: LintArgs) -> Result<LintOutput> {
    Err(crate::state_bridge::lint_not_compiled().into())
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
