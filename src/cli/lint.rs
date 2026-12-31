//! `acdd lint` argument surface and dispatch (rule eval, live-edit pulse, rule catalog, and full lint runs).

use super::ctx::CliCodeCtx;
use acdd_core::subsystems::ToolId;
use anyhow::Result;
use clap::{Args, Subcommand};
use serde_json::Value;
use std::path::PathBuf;
#[cfg(feature = "lint")]
use {
    super::ctx::{parse_cli_detail, require_subsystem},
    crate::format::{self, OperationKind, OutputFormat},
    crate::state_bridge::CodeCommand,
    crate::state_bridge::{
        trimmed_rule_ids, CodeLint as CodeLintCommand, LintAction, LintDiffSelector,
    },
    acdd_core::response::QueryOptions,
    acdd_core::subsystems::SubsystemId,
    acdd_index::db::lint as db_lint,
    acdd_lint::{LintCategory, LintSeverity},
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
    /// Minimum diagnostic severity (`warn`, alias `warning`, or `error`).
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
pub(super) fn run(ctx: &CliCodeCtx<'_>, args: LintArgs) -> Result<LintOutput> {
    require_subsystem(ctx.adapter, SubsystemId::Lint)?;
    if let Some(LintCommand::Eval { rule }) = &args.subcommand {
        let rule_ids = rule.as_deref().and_then(trimmed_rule_ids);
        let snapshot = ctx.services.open_strict_readonly_codemap()?;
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
    let categories = LintCategory::with_rule_owners(
        parse_categories(args.categories.clone())?.as_deref(),
        args.rule.as_deref().unwrap_or_default(),
    );
    let severity = args
        .severity
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::parse::<LintSeverity>)
        .transpose()?;
    let page = QueryOptions::resolve(
        &ctx.adapter.response,
        Some(args.limit),
        args.offset,
        parse_cli_detail(args.detail.as_deref())?,
        args.generation.clone(),
    )?;
    let command = CodeLintCommand {
        target: args.target.as_deref(),
        categories: categories.as_deref(),
        rule_ids: args.rule.as_deref().unwrap_or_default(),
        severity,
        action: if args.list_rules {
            LintAction::ListRules
        } else if args.write_allow {
            LintAction::WriteAllow
        } else {
            LintAction::Run
        },
        no_baseline: args.no_baseline,
        diff: LintDiffSelector {
            staged: args.staged,
            changed: args.changed,
            base: args.base.as_deref(),
        },
        allow_file: args.allow_file.as_deref(),
        reuse: if args.no_cache {
            db_lint::ReportReuse::Refresh
        } else {
            db_lint::ReportReuse::Persisted
        },
        page: &page,
    };
    let env = ctx.code_env();
    if command.action == LintAction::ListRules {
        let snapshot = ctx.services.open_strict_readonly_codemap()?;
        let catalog = command.catalog(&env, snapshot.as_ref().map(|s| s.reader()))?;
        return Ok(rendered(ctx, catalog));
    }
    let session = ctx
        .services
        .open_fresh_codemap(ctx.explicit_config, ctx.cache_dir)?;
    let (_, report) = CodeCommand::Lint(command).execute(&env, session.reader())?;
    Ok((report, None))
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
    let mut checkout_root = ctx.root.to_path_buf();
    let mut tool_result = None;
    let mut session_id = None;
    let mut scope_key = "primary".to_owned();
    if live_paths.is_empty() {
        let input = super::hooks::live_edit_input(ctx.root, ctx.adapter);
        checkout_root = input.checkout_root;
        live_paths = input.paths;
        tool_result = input.result;
        session_id = input.session_id;
        scope_key = input.scope_key;
    }
    let policy = acdd_core::path_policy::WorkspacePathPolicy::default();
    let snapshot = ctx.services.open_strict_readonly_codemap()?;
    let reader = snapshot.as_ref().map(|s| s.reader());
    let report = acdd_index::db::evaluate_edit_pulse(
        reader,
        &db_lint::EditPulseRequest {
            workspace_root: &checkout_root,
            paths: &live_paths,
            architecture: Some(ctx.services.lint()),
            policy: &policy,
            git_baseline: Some("HEAD"),
            adapter: Some(ctx.adapter),
            link_fn: Some(acdd_index::linker::link_compact_with_typed_registry),
        },
    )?;
    let (val, text) = rendered(ctx, serde_json::to_value(&report)?);
    let text = match (args.harness, text) {
        (Some(kind), Some(advisory)) if !advisory.is_empty() => {
            let key = format!("{scope_key}:{}", live_paths.join(","));
            super::hooks::guard_post_edit(
                ctx.root,
                ctx.adapter,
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
