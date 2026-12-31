//! `lint.lint` domain check and freshness evaluator inside `acdd-code` (zero `serde_json::Value`).

use super::super::codec::{
    decode_typed, observe_snapshot_identity_readonly, open_snapshot_if_present, storage_err,
};
use super::helpers::{
    baseline_or_head as effective_baseline_ref, combine_hashes as combine_file_hashes, format_salt,
    load_arch_for, reader_generation, scoped_worktree_files as collect_scoped_worktree_files,
};
use super::refresh;
use acdd_code::languages;
use acdd_code::lint_contract::{ArchitectureConfig, LintCategory, LintSeverity};
use acdd_code::pipeline::effective_file_role_classifier;
use acdd_code::reader::codemap::{evaluate_edit_pulse, CodeMapReader};
use acdd_code::reader::edit_pulse::RatchetKind;
use acdd_code::scanner::{workspace_files, WalkOptions};
use acdd_code::spectrum::lint::{EditPulseRequest, LintDiffContext, LintRequest};
use acdd_core::config::{Adapter, ACDD_CONFIG_FILE};
use acdd_core::contracts::ids::RuleId;
use acdd_core::errors::{AcddError, ErrorCode};
use acdd_core::format::hash::sha256_hex;
use acdd_core::fs::confined_io::checked_child;
use acdd_core::path_policy::normalize_rel_path;
use acdd_core::ports::code_client::{LintCategoryWire, LintCheckParamsWire, LintSeverityWire};
use acdd_core::ports::{DomainCheckOutcome, DomainCheckReq, FreshnessObservation};
use acdd_core::response::{Detail, QueryOptions, ResponsePolicy};
use acdd_core::subsystems::SubsystemId;
use serde::Deserialize;
use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::Path;

#[derive(Deserialize)]
struct RawLintSummary {
    rules_evaluated: u64,
    errors: u64,
    warnings: u64,
}

#[derive(Deserialize)]
struct RawLintItem {
    rule_id: RuleId,
    severity: String,
    path: String,
    #[serde(default)]
    line: Option<u64>,
    message: String,
}

#[derive(Deserialize)]
struct RawLintReport {
    summary: RawLintSummary,
    items: Vec<RawLintItem>,
    #[serde(default)]
    diff_reuse_hints: Vec<String>,
}

fn map_category(c: LintCategoryWire) -> LintCategory {
    match c {
        LintCategoryWire::Arch => LintCategory::Arch,
        LintCategoryWire::Cycles => LintCategory::Cycles,
        LintCategoryWire::Duplicates => LintCategory::Duplicates,
        LintCategoryWire::DeadTails => LintCategory::DeadTails,
        LintCategoryWire::Syntax => LintCategory::Syntax,
        LintCategoryWire::Docs => LintCategory::Docs,
    }
}

fn map_severity(s: LintSeverityWire) -> LintSeverity {
    match s {
        LintSeverityWire::Error => LintSeverity::Error,
        LintSeverityWire::Warn => LintSeverity::Warn,
    }
}

fn resolve_scope_paths(req: &DomainCheckReq) -> Option<Vec<String>> {
    if req.admitted_scope.is_empty() {
        return None;
    }
    let mut seen = BTreeSet::new();
    let mut paths = Vec::new();
    for entry in req.admitted_scope.iter().chain(&req.changed_paths) {
        let trimmed = entry.trim();
        if !trimmed.is_empty() && seen.insert(trimmed.to_owned()) {
            paths.push(trimmed.to_owned());
        }
    }
    Some(paths)
}

fn hash_rel_if_present(worktree: &Path, rel: &str, out: &mut BTreeMap<String, String>) {
    // allow-discard: unconfined or deleted path hashed as <deleted>
    let hash = checked_child(worktree, Path::new(rel))
        .ok()
        .and_then(|p| fs::read(p).ok())
        .map_or_else(|| "<deleted>".to_owned(), |b| sha256_hex(&b));
    out.insert(rel.to_owned(), hash);
}

fn hash_confined_config_bytes(
    worktree: &Path,
    rel: &str,
    key: String,
    out: &mut BTreeMap<String, String>,
) {
    // allow-discard: optional config file absent or unconfined
    if let Ok(abs) = checked_child(worktree, Path::new(rel)) {
        if let Ok(bytes) = fs::read(abs) {
            out.insert(key, sha256_hex(&bytes));
        }
    }
}

fn hash_config_inputs(
    req: &DomainCheckReq,
    adapter: &Adapter,
    lint: &ArchitectureConfig,
    out: &mut BTreeMap<String, String>,
) {
    hash_confined_config_bytes(
        &req.worktree,
        ACDD_CONFIG_FILE,
        format!("__adapter__:{ACDD_CONFIG_FILE}"),
        out,
    );
    if let Some(ref ap) = adapter.adapter_path {
        if let Ok(rel) = ap.strip_prefix(&req.worktree) {
            let rel_str = rel.to_string_lossy().replace('\\', "/");
            if let Ok(bytes) = fs::read(ap) {
                out.insert(format!("__adapter__:{rel_str}"), sha256_hex(&bytes));
            }
        }
    }
    // allow-discard: optional architecture digest salt
    if let Ok(arch_digest) = acdd_core::format::hash::sha256_serde_json_hex(lint) {
        out.insert("__adapter_architecture__".to_owned(), arch_digest);
    }
    hash_confined_config_bytes(
        &req.worktree,
        ".acdd/lint/allow.yaml",
        "__lint_allow__".to_owned(),
        out,
    );
    if !req.deferred_public_seams.is_empty() {
        // allow-discard: optional deferred seams digest salt
        if let Ok(digest) =
            acdd_core::format::hash::sha256_serde_json_hex(&req.deferred_public_seams)
        {
            out.insert("__deferred_public_seams__".to_owned(), digest);
        }
    }
}

fn collect_worktree_source_paths(
    req: &DomainCheckReq,
    adapter: &Adapter,
    scoped_paths: Option<&[String]>,
) -> BTreeSet<String> {
    let roles = effective_file_role_classifier(&req.worktree, adapter);
    let is_doc_rel = |rel: &str| {
        let role = roles.classify(rel);
        role.is_doc() && !role.is_archive()
    };
    let mut candidates = BTreeSet::new();
    let opts = WalkOptions {
        ignore_requires_git: true,
        ..WalkOptions::default()
    };
    for path in workspace_files(&req.worktree, opts, |n| {
        !matches!(n.to_str(), Some(".git" | ".worktrees"))
    }) {
        let Ok(rel_path) = path.strip_prefix(&req.worktree) else {
            continue;
        };
        let rel = rel_path.to_string_lossy().replace('\\', "/");
        if req.path_policy.is_candidate_included(&rel)
            && (is_doc_rel(&rel)
                || (scoped_paths.is_none() && languages::for_path(Path::new(&rel)).is_some()))
        {
            candidates.insert(rel);
        }
    }
    if let Some(scope) = scoped_paths {
        for rel in collect_scoped_worktree_files(&req.worktree, scope, &req.path_policy) {
            if languages::for_path(Path::new(&rel)).is_some() {
                candidates.insert(rel);
            }
        }
    }
    for rel in &req.changed_paths {
        if let Some(norm) = normalize_rel_path(rel) {
            if languages::for_path(Path::new(&norm)).is_some() || is_doc_rel(&norm) {
                candidates.insert(norm);
            }
        }
    }
    candidates
}

fn compute_live_digest(
    req: &DomainCheckReq,
    adapter: &Adapter,
    lint: &ArchitectureConfig,
    scoped_paths: Option<&[String]>,
) -> String {
    let mut file_hashes = BTreeMap::new();
    hash_config_inputs(req, adapter, lint, &mut file_hashes);
    for rel in collect_worktree_source_paths(req, adapter, scoped_paths) {
        hash_rel_if_present(&req.worktree, &rel, &mut file_hashes);
    }
    combine_file_hashes(&file_hashes)
}

/// Strictly read-only freshness observation (never refreshes, writes, or locks composed caches).
pub(super) fn observe_lint_freshness(
    _root: &Path,
    db: &Path,
    adapter: &Adapter,
    req: &DomainCheckReq,
) -> Result<FreshnessObservation, AcddError> {
    let lint = load_arch_for(&req.worktree, adapter)?;
    let scoped_paths = resolve_scope_paths(req);
    let (index_gen, overlay_salt) = observe_snapshot_identity_readonly(db, &req.worktree)?;
    let live_digest = compute_live_digest(req, adapter, &lint, scoped_paths.as_deref());
    let salt = format_salt(&index_gen, &live_digest, overlay_salt.as_ref());
    Ok(FreshnessObservation::Passed {
        index_generation: Some(index_gen),
        execution_digest_salt: Some(salt),
    })
}

fn append_cochange_hints(
    reader: &CodeMapReader,
    req: &DomainCheckReq,
    diagnostics: &mut Vec<String>,
) {
    if req.changed_paths.is_empty() {
        return;
    }
    // allow-discard: xray cochange hints are best-effort
    if let Ok(siblings) = reader.untouched_cochange_siblings(
        &req.worktree,
        &req.changed_paths,
        Some(&req.path_policy),
        3,
    ) {
        for (changed, sibling, count) in siblings {
            diagnostics.push(format!(
                "[xray.cochange] untouched sibling '{sibling}' relates to '{changed}' ({count} shared commits/callees)"
            ));
        }
    }
}

fn collect_ratchet_diagnostics(
    reader: &CodeMapReader,
    req: &DomainCheckReq,
    adapter: &Adapter,
    lint: &ArchitectureConfig,
) -> Vec<String> {
    if req.changed_paths.is_empty() {
        return Vec::new();
    }
    let pulse = EditPulseRequest {
        workspace_root: &req.worktree,
        paths: &req.changed_paths,
        architecture: Some(lint),
        policy: &req.path_policy,
        git_baseline: Some(effective_baseline_ref(req.baseline_ref.as_deref())),
        adapter: Some(adapter),
        link_fn: Some(acdd_code::linker::link_compact_with_typed_registry),
    };
    // allow-discard: edit_pulse ratchet hints are best-effort
    evaluate_edit_pulse(Some(reader), &pulse)
        .ok()
        .map(|r| r.findings)
        .unwrap_or_default()
        .into_iter()
        .filter(|f| RatchetKind::parse(&f.kind).is_some())
        .take(6)
        .map(|f| {
            format!(
                "[edit_pulse.{}] {}:{} — {}",
                f.kind, f.path, f.line, f.message
            )
        })
        .collect()
}

pub(super) fn run_lint_check(
    _root: &Path,
    db: &Path,
    adapter: &Adapter,
    parsed: &LintCheckParamsWire,
    req: &DomainCheckReq,
) -> Result<DomainCheckOutcome, AcddError> {
    let lint = load_arch_for(&req.worktree, adapter)?;
    let requested: Option<Vec<LintCategory>> = parsed
        .categories
        .as_ref()
        .map(|cs| cs.iter().copied().map(map_category).collect());
    let docs_enabled = adapter.modules.is_subsystem_enabled(SubsystemId::Docs);
    let (categories, docs_skipped) = LintCategory::gate_docs(requested.as_deref(), docs_enabled);
    if categories.as_ref().is_some_and(Vec::is_empty) {
        return Err(AcddError::new(
            ErrorCode::FeatureDisabled,
            "FEATURE_DISABLED: lint category 'docs' requires enabled 'docs' subsystem",
        ));
    }
    let scoped_paths = resolve_scope_paths(req);
    let has_index = refresh::ensure_fresh_index(&req.worktree, db, adapter, false)?;
    let live_digest = compute_live_digest(req, adapter, &lint, scoped_paths.as_deref());
    if !has_index {
        return Ok(DomainCheckOutcome::Passed {
            summary: "lint.lint: no indexable files in worktree".to_owned(),
            diagnostics: Vec::new(),
            execution_digest_salt: Some(format_salt("no-index", &live_digest, None)),
        });
    }
    let snap = open_snapshot_if_present(db, &req.worktree)?;
    let Some(reader) = snap.reader else {
        return Ok(DomainCheckOutcome::Passed {
            summary: "lint.lint: no indexable files in worktree".to_owned(),
            diagnostics: Vec::new(),
            execution_digest_salt: Some(format_salt("no-index", &live_digest, None)),
        });
    };
    let index_gen = reader_generation(Some(&reader));
    let page = QueryOptions::resolve(
        &ResponsePolicy::default(),
        Some(100),
        0,
        Some(Detail::Full),
        None,
    )?;
    let lint_req = LintRequest {
        target: parsed
            .target
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty()),
        paths: scoped_paths.as_deref(),
        categories: categories.as_deref(),
        rule_ids: parsed.rules.as_deref().filter(|r| !r.is_empty()),
        minimum_severity: parsed.severity.map(map_severity),
        architecture: Some(&lint),
        workspace_root: Some(&req.worktree),
        page: &page,
    };
    let has_diff = !req.changed_paths.is_empty()
        || req.baseline_ref.is_some()
        || !req.deferred_public_seams.is_empty();
    let diff_ctx = has_diff.then_some(LintDiffContext {
        diff_paths: req.changed_paths.as_slice(),
        baseline_ref: req.baseline_ref.as_deref(),
        deferred_public_seams: req.deferred_public_seams.as_slice(),
        ..Default::default()
    });
    let report: RawLintReport = decode_typed(
        reader
            .run_lint_with_diff(&lint_req, diff_ctx.as_ref())
            .map_err(storage_err)?,
        "lint.lint report",
    )?;
    let ratchets = collect_ratchet_diagnostics(&reader, req, adapter, &lint);
    if report.summary.errors == 0 {
        let mut diagnostics = ratchets;
        diagnostics.extend(report.diff_reuse_hints);
        append_cochange_hints(&reader, req, &mut diagnostics);
        if docs_skipped {
            diagnostics.push(
                "[lint.skipped] category 'docs' skipped: subsystem 'docs' is disabled".to_owned(),
            );
        }
        return Ok(DomainCheckOutcome::Passed {
            summary: format!(
                "lint.lint passed ({} warning(s), {} rule(s) evaluated)",
                report.summary.warnings, report.summary.rules_evaluated
            ),
            diagnostics,
            execution_digest_salt: Some(format_salt(
                &index_gen,
                &live_digest,
                snap.overlay_salt.as_ref(),
            )),
        });
    }
    let mut diagnostics: Vec<String> = report
        .items
        .into_iter()
        .filter(|item| item.severity == "error")
        .map(|item| {
            let line = item.line.map(|l| format!(":{l}")).unwrap_or_default();
            format!("[{}] {}{}: {}", item.rule_id, item.path, line, item.message)
        })
        .collect();
    let detail = diagnostics
        .iter()
        .take(3)
        .cloned()
        .collect::<Vec<_>>()
        .join("; ");
    diagnostics.extend(ratchets);
    diagnostics.extend(report.diff_reuse_hints);
    let summary = if detail.is_empty() {
        format!(
            "lint.lint failed with {} error(s) and {} warning(s)",
            report.summary.errors, report.summary.warnings
        )
    } else {
        format!(
            "lint.lint failed with {} error(s) and {} warning(s): {detail}",
            report.summary.errors, report.summary.warnings
        )
    };
    Ok(DomainCheckOutcome::Failed {
        summary,
        diagnostics,
    })
}
