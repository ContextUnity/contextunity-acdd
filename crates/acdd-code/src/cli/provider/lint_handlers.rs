//! Lint, `edit_pulse`, and `pre_edit_shields` handlers for `acdd-code` RPCs.

use super::codec::{
    decode_typed, open_reader, open_snapshot_if_present, paged_with_gen, rpc_schema_err,
    storage_err,
};
use acdd_code::lint_contract::LintCategory;
use acdd_code::reader::codemap::evaluate_edit_pulse;
use acdd_code::reader::edit_pulse::EditPulseRequest;
use acdd_code::reader::shields;
use acdd_code::spectrum::lint::{allow, rule_catalog, LintDiffContext, LintRequest};
use acdd_core::contracts::ids::RuleId;
use acdd_core::errors::{AcddError, ErrorCode};
use acdd_core::path_policy::WorkspacePathPolicy;
use acdd_core::ports::code_client::{
    CodeLintOp, CodeResponse, EditPulseFindingView, LintAllowEntryView, LintFindingView,
    LintRuleView, LintSummary,
};
use acdd_core::subsystems::SubsystemId;
use serde::Deserialize;
use std::path::Path;

#[derive(Deserialize)]
struct RawLintCounts {
    rules_evaluated: usize,
    errors: usize,
    warnings: usize,
}

#[derive(Deserialize)]
struct RawLintSummaryPage {
    generation: String,
    summary: RawLintCounts,
}

#[derive(Deserialize)]
struct RawLintDetailPage {
    generation: String,
    summary: RawLintCounts,
    items: Vec<RawLintViolation>,
}

#[derive(Deserialize)]
struct RawLintViolation {
    rule_id: RuleId,
    severity: String,
    path: String,
    #[serde(default)]
    line: Option<usize>,
    message: String,
}

pub(super) fn decode_lint_summary(raw: impl serde::Serialize) -> Result<LintSummary, AcddError> {
    let page: RawLintSummaryPage = decode_typed(raw, "lint summary")?;
    Ok(LintSummary {
        generation: page.generation,
        rules_evaluated: page.summary.rules_evaluated,
        errors: page.summary.errors,
        warnings: page.summary.warnings,
    })
}

pub(super) fn decode_lint_detail(
    op: CodeLintOp,
    raw: impl serde::Serialize,
) -> Result<CodeResponse, AcddError> {
    let parsed: RawLintDetailPage = decode_typed(raw, "lint detail")?;
    let findings = parsed
        .items
        .into_iter()
        .map(|v| LintFindingView {
            rule_id: v.rule_id,
            severity: v.severity,
            path: v.path,
            line: v.line.unwrap_or(1),
            message: v.message,
        })
        .collect();
    Ok(CodeResponse::LintDetail {
        lint_op: op,
        generation: parsed.generation.clone(),
        summary: LintSummary {
            generation: parsed.generation,
            rules_evaluated: parsed.summary.rules_evaluated,
            errors: parsed.summary.errors,
            warnings: parsed.summary.warnings,
        },
        findings,
        rules: Vec::new(),
        allow_entries: Vec::new(),
    })
}

fn parse_lint_categories(categories: &[String]) -> Result<Vec<LintCategory>, AcddError> {
    categories
        .iter()
        .map(|c| {
            c.parse::<LintCategory>()
                .map_err(|err| rpc_schema_err(format!("invalid lint category '{c}': {err}")))
        })
        .collect()
}

fn effective_categories(
    parsed: &[LintCategory],
    rule_ids: Option<&[String]>,
    docs_enabled: bool,
) -> Result<Option<Vec<LintCategory>>, AcddError> {
    let requested = if parsed.is_empty() {
        rule_ids.and_then(|ids| LintCategory::with_rule_owners(None, ids))
    } else {
        Some(parsed.to_vec())
    };
    let (gated, _) = LintCategory::gate_docs(requested.as_deref(), docs_enabled);
    if gated.as_ref().is_some_and(Vec::is_empty) {
        return Err(AcddError::new(
            ErrorCode::FeatureDisabled,
            "FEATURE_DISABLED: lint category 'docs' requires enabled 'docs' subsystem",
        ));
    }
    Ok(gated)
}

pub(super) fn handle_lint(
    root: &Path,
    db: &Path,
    categories: &[String],
    path: Option<&str>,
    live_edit: Option<&str>,
) -> Result<CodeResponse, AcddError> {
    if live_edit.is_some() {
        return Err(rpc_schema_err(
            "CodeRequest::Lint does not accept live_edit; use CodeRequest::EditPulse instead",
        ));
    }
    let parsed_cats = parse_lint_categories(categories)?;
    let (adapter, lint_cfg) = acdd_code::scanner::load_workspace(root, None)?;
    let docs_enabled = adapter.modules.is_enabled(SubsystemId::Docs.as_str());
    let cats = effective_categories(&parsed_cats, None, docs_enabled)?;
    let reader = open_reader(db, root)?;
    let page = paged_with_gen(None, None, None)?;
    let raw = reader
        .run_lint_with_diff(
            &LintRequest {
                target: path,
                paths: None,
                categories: cats.as_deref(),
                rule_ids: None,
                minimum_severity: None,
                architecture: Some(&lint_cfg),
                workspace_root: Some(root),
                page: &page,
            },
            None,
        )
        .map_err(storage_err)?;
    Ok(CodeResponse::Lint(decode_lint_summary(raw)?))
}

pub(super) struct LintDetailArgs<'a> {
    pub op: CodeLintOp,
    pub categories: &'a [String],
    pub path: Option<&'a str>,
    pub rule_id: Option<&'a RuleId>,
    pub allow_path: Option<&'a str>,
}

pub(super) fn handle_lint_detail(
    root: &Path,
    db: &Path,
    args: LintDetailArgs<'_>,
) -> Result<CodeResponse, AcddError> {
    let LintDetailArgs {
        op,
        categories,
        path,
        rule_id,
        allow_path,
    } = args;
    let parsed_cats = parse_lint_categories(categories)?;
    let (adapter, lint_cfg) = acdd_code::scanner::load_workspace(root, None)?;
    let docs_enabled = adapter.modules.is_enabled(SubsystemId::Docs.as_str());
    let rule_ids = rule_id.map(|r| vec![r.as_str().to_owned()]);
    let cats = effective_categories(&parsed_cats, rule_ids.as_deref(), docs_enabled)?;
    let reader = open_snapshot_if_present(db, root)?.reader;
    match op {
        CodeLintOp::Rules => {
            let catalog = rule_catalog(
                reader.as_ref(),
                Some(&lint_cfg),
                cats.as_deref(),
                rule_ids.as_deref(),
                None,
            )
            .map_err(storage_err)?;
            let rules = catalog
                .rules
                .into_iter()
                .map(|r| LintRuleView {
                    id: r.id,
                    category: r.category.as_str().to_owned(),
                    severity: r.severity.as_str().to_owned(),
                    summary: r.kind,
                })
                .collect();
            Ok(CodeResponse::LintDetail {
                lint_op: op,
                generation: String::new(),
                summary: LintSummary {
                    generation: String::new(),
                    rules_evaluated: catalog.total,
                    errors: 0,
                    warnings: 0,
                },
                findings: Vec::new(),
                rules,
                allow_entries: Vec::new(),
            })
        }
        CodeLintOp::Allow => {
            let file =
                allow::load_allow_file(root, allow_path.map(Path::new)).map_err(storage_err)?;
            let entries = file
                .map(|f| {
                    f.entries
                        .into_iter()
                        .map(|e| LintAllowEntryView {
                            rule_id: e.rule_id,
                            path: e.path,
                            symbol: e.symbol,
                            target: e.target,
                            reason: e.reason,
                        })
                        .collect()
                })
                .unwrap_or_default();
            Ok(CodeResponse::LintDetail {
                lint_op: op,
                generation: String::new(),
                summary: LintSummary {
                    generation: String::new(),
                    rules_evaluated: 0,
                    errors: 0,
                    warnings: 0,
                },
                findings: Vec::new(),
                rules: Vec::new(),
                allow_entries: entries,
            })
        }
        CodeLintOp::Report | CodeLintOp::Ratchets => {
            let reader = reader.ok_or_else(|| storage_err("code-map database not open"))?;
            let page = paged_with_gen(None, None, None)?;
            let diff_paths: Vec<String> = path.into_iter().map(str::to_owned).collect();
            let diff_ctx = matches!(op, CodeLintOp::Ratchets).then_some(LintDiffContext {
                diff_paths: &diff_paths,
                baseline_ref: Some("HEAD"),
                deferred_public_seams: &[],
                custom_allow_path: allow_path.map(Path::new),
                bypass_allow: false,
                no_baseline: false,
                staged: false,
            });
            let raw = reader
                .run_lint_with_diff(
                    &LintRequest {
                        target: path,
                        paths: None,
                        categories: cats.as_deref(),
                        rule_ids: rule_ids.as_deref(),
                        minimum_severity: None,
                        architecture: Some(&lint_cfg),
                        workspace_root: Some(root),
                        page: &page,
                    },
                    diff_ctx.as_ref(),
                )
                .map_err(storage_err)?;
            decode_lint_detail(op, raw)
        }
    }
}

pub(super) fn handle_edit_pulse(
    root: &Path,
    db: &Path,
    paths: &[String],
    git_baseline: Option<&str>,
    adapter_wire: Option<&acdd_core::ports::code_client::EffectiveAdapterWire>,
) -> Result<CodeResponse, AcddError> {
    let (adapter, lint_cfg) = match adapter_wire {
        Some(wire) => {
            let adapter = wire.to_adapter();
            let lint_cfg = acdd_code::lint_contract::load_architecture(root, &adapter.lint_dirs)
                .map_err(storage_err)?;
            (adapter, lint_cfg)
        }
        None => acdd_code::scanner::load_workspace(root, None)?,
    };
    let reader = open_snapshot_if_present(db, root)?.reader;
    let policy = WorkspacePathPolicy::default();
    let report = evaluate_edit_pulse(
        reader.as_ref(),
        &EditPulseRequest {
            workspace_root: root,
            paths,
            architecture: Some(&lint_cfg),
            policy: &policy,
            git_baseline,
            adapter: Some(&adapter),
            link_fn: Some(acdd_code::linker::link_compact_with_typed_registry),
        },
    )
    .map_err(storage_err)?;
    Ok(CodeResponse::EditPulse {
        checked_paths: report.checked_paths,
        skipped_paths: report.skipped_paths,
        lines: report.lines,
        findings: report
            .findings
            .into_iter()
            .map(|f| EditPulseFindingView {
                priority: f.priority,
                kind: f.kind,
                path: f.path,
                line: f.line,
                message: f.message,
                external_callers: f.external_callers,
                covering_tests: f.covering_tests,
            })
            .collect(),
    })
}

pub(super) fn handle_pre_edit_shields(
    root: &Path,
    db: &Path,
    paths: &[String],
    protected: &[String],
) -> Result<CodeResponse, AcddError> {
    let (_, lint_cfg) = acdd_code::scanner::load_workspace(root, None)?;
    let reader = open_reader(db, root)?;
    let map = shields::outline_pre_edit_shields(&reader, &lint_cfg, paths, protected);
    Ok(CodeResponse::PreEditShields { shields: map })
}
