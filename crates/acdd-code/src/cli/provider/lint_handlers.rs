//! Lint, `edit_pulse`, and `pre_edit_shields` handlers for `acdd-code` RPCs.

use super::codec::{
    open_reader, open_snapshot_if_present, paged_with_gen, rpc_schema_err, storage_err,
};
use acdd_code::linker::link_compact_with_typed_registry;
use acdd_code::lint_contract::{EffectiveSettingValue, LintCategory, LintSeverity};
use acdd_code::reader::codemap::{evaluate_edit_pulse, CodeMapReader};
use acdd_code::reader::edit_pulse::EditPulseRequest;
use acdd_code::reader::eval::{eval_rules_json, RuleEvalRequest};
use acdd_code::reader::shields;
use acdd_code::scanner::load_workspace;
use acdd_code::spectrum::lint::{allow, rule_catalog, LintDiffContext, LintRequest, ReportReuse};
use acdd_core::contracts::ids::RuleId;
use acdd_core::errors::{AcddError, ErrorCode};
use acdd_core::path_policy::WorkspacePathPolicy;
use acdd_core::ports::code_client::{
    CodeLintOp, CodeResponse, DisabledRuleView, EditPulseFindingView, LintAllowEntryView,
    LintPageView, LintRuleSettingView, LintRuleView, LintSettingValueView, LintSeverityWire,
    LintSkippedCategoryView, LintSummary,
};
use acdd_core::subsystems::SubsystemId;
use std::path::Path;

fn lint_page_into_detail(op: CodeLintOp, page: LintPageView) -> CodeResponse {
    CodeResponse::LintDetail {
        lint_op: op,
        generation: page.generation,
        summary: page.summary,
        findings: page.items,
        rules: Vec::new(),
        allow_entries: Vec::new(),
        total: Some(page.total),
        offset: Some(page.offset),
        limit: Some(page.limit),
        has_more: Some(page.has_more),
        next_offset: page.next_offset,
        categories: page.categories,
        disabled_rules: Vec::new(),
        skipped_categories: page.skipped_categories,
        skipped_rules: page.skipped_rules,
        partial_rules: page.partial_rules,
        diff_reuse_hints: page.diff_reuse_hints,
    }
}

fn parse_lint_categories(categories: &[String]) -> Result<Vec<LintCategory>, AcddError> {
    let mut out = Vec::new();
    for raw in categories {
        for item in raw.split(',').map(str::trim).filter(|s| !s.is_empty()) {
            if item == "all" {
                for &cat in LintCategory::ALL {
                    if !out.contains(&cat) {
                        out.push(cat);
                    }
                }
            } else {
                let parsed = item.parse::<LintCategory>().map_err(|err| {
                    rpc_schema_err(format!("invalid lint category '{item}': {err}"))
                })?;
                if !out.contains(&parsed) {
                    out.push(parsed);
                }
            }
        }
    }
    Ok(out)
}

fn effective_categories(
    parsed: &[LintCategory],
    rule_ids: Option<&[String]>,
    docs_enabled: bool,
) -> Result<(Option<Vec<LintCategory>>, Vec<LintSkippedCategoryView>), AcddError> {
    let requested = if parsed.is_empty() {
        rule_ids.and_then(|ids| LintCategory::with_rule_owners(None, ids))
    } else {
        Some(parsed.to_vec())
    };
    let (gated, docs_skipped) = LintCategory::gate_docs(requested.as_deref(), docs_enabled);
    if gated.as_ref().is_some_and(Vec::is_empty) {
        return Err(AcddError::new(
            ErrorCode::FeatureDisabled,
            "FEATURE_DISABLED: lint category 'docs' requires enabled 'docs' subsystem",
        ));
    }
    let skipped = if docs_skipped {
        vec![LintSkippedCategoryView {
            category: "docs".to_owned(),
            reason: "subsystem 'docs' is disabled".to_owned(),
        }]
    } else {
        Vec::new()
    };
    Ok((gated, skipped))
}

fn combine_rule_ids(rule_id: Option<&RuleId>, rule_ids: &[RuleId]) -> Vec<String> {
    let mut out = Vec::new();
    if let Some(id) = rule_id {
        out.push(id.as_str().to_owned());
    }
    for id in rule_ids {
        let s = id.as_str();
        if !out.iter().any(|existing| existing == s) {
            out.push(s.to_owned());
        }
    }
    out
}

fn map_severity(severity: Option<LintSeverityWire>) -> Option<LintSeverity> {
    severity.map(|s| match s {
        LintSeverityWire::Warn => LintSeverity::Warn,
        LintSeverityWire::Error => LintSeverity::Error,
    })
}

fn merge_skipped_categories(resp: &mut CodeResponse, extra: Vec<LintSkippedCategoryView>) {
    if let CodeResponse::LintDetail {
        skipped_categories, ..
    } = resp
    {
        for cat in extra {
            if !skipped_categories
                .iter()
                .any(|s| s.category == cat.category)
            {
                skipped_categories.push(cat);
            }
        }
    }
}

pub(crate) fn run_lint_eval(
    root: &Path,
    db: &Path,
    explicit_db: bool,
    rules: Option<&[String]>,
) -> Result<(String, u64), AcddError> {
    if explicit_db {
        if let Err(err) = CodeMapReader::ensure_workspace_identity(db, root) {
            if let acdd_code::store::IndexError::Storage(ref inner) = err {
                if let Some(acdd_err) = inner.downcast_ref::<AcddError>() {
                    return Err(acdd_err.clone());
                }
            }
            return Err(storage_err(err));
        }
    }
    let (_adapter, lint_cfg) = load_workspace(root, None)?;
    let snap = open_snapshot_if_present(db, root)?;
    eval_rules_json(&RuleEvalRequest {
        reader: snap.reader.as_ref(),
        architecture: Some(&lint_cfg),
        rule_ids: rules.filter(|r| !r.is_empty()),
        link_fn: link_compact_with_typed_registry,
    })
    .map_err(storage_err)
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
    let (adapter, lint_cfg) = load_workspace(root, None)?;
    let docs_enabled = adapter.modules.is_enabled(SubsystemId::Docs.as_str());
    let (cats, _) = effective_categories(&parsed_cats, None, docs_enabled)?;
    let reader = open_reader(db, root)?;
    let page = paged_with_gen(None, None, None)?;
    let page_view = reader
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
    Ok(CodeResponse::Lint(page_view.summary))
}

pub(super) struct LintDetailArgs<'a> {
    pub op: CodeLintOp,
    pub categories: &'a [String],
    pub path: Option<&'a str>,
    pub rule_id: Option<&'a RuleId>,
    pub allow_path: Option<&'a str>,
    pub rule_ids: &'a [RuleId],
    pub minimum_severity: Option<LintSeverityWire>,
    pub diff_paths: Option<&'a [String]>,
    pub baseline_ref: Option<&'a str>,
    pub staged: bool,
    pub no_baseline: bool,
    pub no_cache: bool,
    pub limit: Option<usize>,
    pub offset: Option<usize>,
    pub generation: Option<&'a str>,
}

fn map_allow_entries(file: acdd_code::lint_contract::LintAllowFile) -> Vec<LintAllowEntryView> {
    file.entries
        .into_iter()
        .map(|e| LintAllowEntryView {
            rule_id: e.rule_id,
            path: e.path,
            symbol: e.symbol,
            target: e.target,
            reason: e.reason,
        })
        .collect()
}

struct LintDetailCtx<'a> {
    root: &'a Path,
    reader: Option<&'a acdd_code::reader::codemap::CodeMapReader>,
    lint_cfg: &'a acdd_code::lint_contract::ArchitectureConfig,
    cats: Option<&'a [LintCategory]>,
    rule_ids: Option<&'a [String]>,
    min_severity: Option<LintSeverity>,
}

fn handle_lint_rules(
    ctx: &LintDetailCtx<'_>,
    skipped_categories: Vec<LintSkippedCategoryView>,
) -> Result<CodeResponse, AcddError> {
    let catalog = rule_catalog(
        ctx.reader,
        Some(ctx.lint_cfg),
        ctx.cats,
        ctx.rule_ids,
        ctx.min_severity,
    )
    .map_err(storage_err)?;
    let mut rules = Vec::with_capacity(catalog.rules.len());
    for r in catalog.rules {
        let mut settings = Vec::with_capacity(r.settings.len());
        for s in r.settings {
            let value = match s.value {
                EffectiveSettingValue::Bool(b) => LintSettingValueView::Bool(b),
                EffectiveSettingValue::Severity(sev) => {
                    LintSettingValueView::Str(sev.as_str().to_owned())
                }
                EffectiveSettingValue::Str(text) => LintSettingValueView::Str(text),
                EffectiveSettingValue::Count(n) => LintSettingValueView::Count(n),
                EffectiveSettingValue::Names(names) => LintSettingValueView::Names(names),
            };
            settings.push(LintRuleSettingView {
                name: s.name,
                value,
                source: s.source,
            });
        }
        rules.push(LintRuleView {
            id: r.id,
            category: r.category.as_str().to_owned(),
            severity: r.severity.as_str().to_owned(),
            summary: r.kind,
            origin: r.origin.to_owned(),
            source: r.source,
            fix: r.fix,
            invariant: r.invariant,
            settings,
        });
    }
    let disabled_rules = catalog
        .disabled_rules
        .into_iter()
        .map(|d| DisabledRuleView {
            id: d.id,
            source: d.source,
        })
        .collect();
    Ok(CodeResponse::LintDetail {
        lint_op: CodeLintOp::Rules,
        generation: String::new(),
        summary: LintSummary {
            generation: String::new(),
            rules_evaluated: catalog.total,
            errors: 0,
            warnings: 0,
            ..LintSummary::default()
        },
        findings: Vec::new(),
        rules,
        allow_entries: Vec::new(),
        total: Some(catalog.total as u64),
        offset: None,
        limit: None,
        has_more: None,
        next_offset: None,
        categories: Vec::new(),
        disabled_rules,
        skipped_categories,
        skipped_rules: Vec::new(),
        partial_rules: Vec::new(),
        diff_reuse_hints: Vec::new(),
    })
}

fn handle_lint_allow(
    ctx: &LintDetailCtx<'_>,
    args: &LintDetailArgs<'_>,
    skipped_categories: Vec<LintSkippedCategoryView>,
) -> Result<CodeResponse, AcddError> {
    let Some(reader) = ctx.reader else {
        let entries = allow::load_allow_file(ctx.root, args.allow_path.map(Path::new))
            .map_err(storage_err)?
            .map(map_allow_entries)
            .unwrap_or_default();
        return Ok(CodeResponse::LintDetail {
            lint_op: CodeLintOp::Allow,
            generation: String::new(),
            summary: LintSummary {
                generation: String::new(),
                rules_evaluated: 0,
                errors: 0,
                warnings: 0,
                ..LintSummary::default()
            },
            findings: Vec::new(),
            rules: Vec::new(),
            allow_entries: entries,
            total: None,
            offset: None,
            limit: None,
            has_more: None,
            next_offset: None,
            categories: Vec::new(),
            disabled_rules: Vec::new(),
            skipped_categories,
            skipped_rules: Vec::new(),
            partial_rules: Vec::new(),
            diff_reuse_hints: Vec::new(),
        });
    };
    let page = paged_with_gen(args.limit, args.offset, args.generation)?;
    let (rel_path, _) = allow::resolve_confined_allow_rel(ctx.root, args.allow_path.map(Path::new))
        .map_err(storage_err)?;
    let lint_req = LintRequest {
        target: args.path,
        paths: None,
        categories: ctx.cats,
        rule_ids: ctx.rule_ids,
        minimum_severity: ctx.min_severity,
        architecture: Some(ctx.lint_cfg),
        workspace_root: Some(ctx.root),
        page: &page,
    };
    let diff_ctx = LintDiffContext {
        diff_paths: &[],
        baseline_ref: args.baseline_ref,
        deferred_public_seams: &[],
        custom_allow_path: args.allow_path.map(Path::new),
        bypass_allow: true,
        no_baseline: args.no_baseline,
        staged: args.staged,
    };
    let report = reader
        .lint_report(&lint_req, Some(&diff_ctx), ReportReuse::Refresh)
        .map_err(storage_err)?;
    let all_violations = report.violations_json().map_err(storage_err)?;
    let previous =
        allow::load_allow_file(ctx.root, args.allow_path.map(Path::new)).map_err(storage_err)?;
    let allow_obj = allow::allow_file_from_violation_values(&all_violations, previous.as_ref());
    let yaml = allow_obj.to_yaml()?;
    acdd_core::fs::atomic::atomic_write(&ctx.root.join(&rel_path), yaml.as_bytes(), false)
        .map_err(storage_err)?;
    let page_view = report
        .page(&lint_req, Some(&diff_ctx))
        .map_err(storage_err)?;
    let mut resp = lint_page_into_detail(CodeLintOp::Allow, page_view);
    if let CodeResponse::LintDetail { allow_entries, .. } = &mut resp {
        *allow_entries = map_allow_entries(allow_obj);
    }
    merge_skipped_categories(&mut resp, skipped_categories);
    Ok(resp)
}

fn handle_lint_report(
    ctx: &LintDetailCtx<'_>,
    args: &LintDetailArgs<'_>,
    skipped_categories: Vec<LintSkippedCategoryView>,
) -> Result<CodeResponse, AcddError> {
    let reader = ctx
        .reader
        .ok_or_else(|| storage_err("code-map database not open"))?;
    let page = paged_with_gen(args.limit, args.offset, args.generation)?;
    if matches!(args.op, CodeLintOp::Report) && args.diff_paths.is_some_and(<[String]>::is_empty) {
        return Ok(CodeResponse::LintDetail {
            lint_op: args.op,
            generation: String::new(),
            summary: LintSummary {
                generation: String::new(),
                rules_evaluated: 0,
                errors: 0,
                warnings: 0,
                ..LintSummary::default()
            },
            findings: Vec::new(),
            rules: Vec::new(),
            allow_entries: Vec::new(),
            total: Some(0),
            offset: Some(page.offset),
            limit: Some(page.limit),
            has_more: Some(false),
            next_offset: None,
            categories: Vec::new(),
            disabled_rules: Vec::new(),
            skipped_categories,
            skipped_rules: Vec::new(),
            partial_rules: Vec::new(),
            diff_reuse_hints: Vec::new(),
        });
    }
    let fallback_ratchet_paths: Vec<String> =
        if matches!(args.op, CodeLintOp::Ratchets) && args.diff_paths.is_none() {
            args.path.into_iter().map(str::to_owned).collect()
        } else {
            Vec::new()
        };
    let eff_diff_paths: &[String] = args.diff_paths.unwrap_or(&fallback_ratchet_paths);
    let eff_baseline_ref = args
        .baseline_ref
        .or_else(|| matches!(args.op, CodeLintOp::Ratchets).then_some("HEAD"));
    let need_diff_ctx = matches!(args.op, CodeLintOp::Ratchets)
        || args.diff_paths.is_some()
        || args.baseline_ref.is_some()
        || args.allow_path.is_some()
        || args.no_baseline
        || args.staged;
    let diff_ctx = need_diff_ctx.then_some(LintDiffContext {
        diff_paths: eff_diff_paths,
        baseline_ref: eff_baseline_ref,
        deferred_public_seams: &[],
        custom_allow_path: args.allow_path.map(Path::new),
        bypass_allow: false,
        no_baseline: args.no_baseline,
        staged: args.staged,
    });
    let lint_req = LintRequest {
        target: args.path,
        paths: args.diff_paths.filter(|p| !p.is_empty()),
        categories: ctx.cats,
        rule_ids: ctx.rule_ids,
        minimum_severity: ctx.min_severity,
        architecture: Some(ctx.lint_cfg),
        workspace_root: Some(ctx.root),
        page: &page,
    };
    let reuse = if args.no_cache || args.allow_path.is_some() {
        ReportReuse::Refresh
    } else {
        ReportReuse::Persisted
    };
    let page_view = reader
        .lint_report(&lint_req, diff_ctx.as_ref(), reuse)
        .map_err(storage_err)?
        .page(&lint_req, diff_ctx.as_ref())
        .map_err(storage_err)?;
    let mut resp = lint_page_into_detail(args.op, page_view);
    merge_skipped_categories(&mut resp, skipped_categories);
    Ok(resp)
}

pub(super) fn handle_lint_detail(
    root: &Path,
    db: &Path,
    args: LintDetailArgs<'_>,
) -> Result<CodeResponse, AcddError> {
    let parsed_cats = parse_lint_categories(args.categories)?;
    let (adapter, lint_cfg) = load_workspace(root, None)?;
    let docs_enabled = adapter.modules.is_enabled(SubsystemId::Docs.as_str());
    let effective_rule_ids = combine_rule_ids(args.rule_id, args.rule_ids);
    let rule_ids_opt = (!effective_rule_ids.is_empty()).then_some(effective_rule_ids.as_slice());
    let (cats, skipped_categories) =
        effective_categories(&parsed_cats, rule_ids_opt, docs_enabled)?;
    let reader = open_snapshot_if_present(db, root)?.reader;
    let ctx = LintDetailCtx {
        root,
        reader: reader.as_ref(),
        lint_cfg: &lint_cfg,
        cats: cats.as_deref(),
        rule_ids: rule_ids_opt,
        min_severity: map_severity(args.minimum_severity),
    };
    match args.op {
        CodeLintOp::Rules => handle_lint_rules(&ctx, skipped_categories),
        CodeLintOp::Allow => handle_lint_allow(&ctx, &args, skipped_categories),
        CodeLintOp::Report | CodeLintOp::Ratchets => {
            handle_lint_report(&ctx, &args, skipped_categories)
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
        None => load_workspace(root, None)?,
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
    let (_, lint_cfg) = load_workspace(root, None)?;
    let reader = open_reader(db, root)?;
    let map = shields::outline_pre_edit_shields(&reader, &lint_cfg, paths, protected);
    Ok(CodeResponse::PreEditShields { shields: map })
}

#[cfg(test)]
mod tests {
    use super::*;
    use acdd_core::ports::code_client::LintSkippedRuleView;

    #[test]
    fn lint_page_into_detail_forwards_partial_rules_and_diff_reuse_hints() {
        let page = LintPageView {
            generation: "gen-2".to_owned(),
            summary: LintSummary {
                generation: "gen-2".to_owned(),
                rules_evaluated: 2,
                ..LintSummary::default()
            },
            items: Vec::new(),
            total: 0,
            offset: 0,
            limit: 20,
            has_more: false,
            next_offset: None,
            categories: vec!["perf".to_owned()],
            skipped_categories: Vec::new(),
            skipped_rules: Vec::new(),
            partial_rules: vec![LintSkippedRuleView {
                rule_key: "PERF-NO-IO-IN-LOOP".to_owned(),
                reason: "partial coverage: 1 site".to_owned(),
            }],
            diff_reuse_hints: vec!["reuse existing_helper".to_owned()],
        };
        let resp = lint_page_into_detail(CodeLintOp::Report, page);
        let CodeResponse::LintDetail {
            partial_rules,
            diff_reuse_hints,
            ..
        } = &resp
        else {
            panic!("expected CodeResponse::LintDetail");
        };
        assert_eq!(partial_rules.len(), 1);
        assert_eq!(partial_rules[0].rule_key, "PERF-NO-IO-IN-LOOP");
        assert_eq!(diff_reuse_hints, &["reuse existing_helper"]);
        let wire = serde_json::to_value(&resp).unwrap();
        assert_eq!(wire["partial_rules"].as_array().unwrap().len(), 1);
        assert_eq!(wire["diff_reuse_hints"][0], "reuse existing_helper");
        let roundtrip: CodeResponse = serde_json::from_value(wire).unwrap();
        assert_eq!(roundtrip, resp);
    }
}
