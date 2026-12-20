//! Unified language-agnostic architectural, graph hygiene, syntax, and documentation lint engine.

pub mod allow;
mod arch;
mod ast_pattern;
mod catalog;
mod hygiene;

mod design_depth;
mod docs_catalog;
mod docs_lint;
mod duplicates;
pub mod edit_pulse;

pub mod eval;

mod registry;
mod syntax;
mod types;

use super::paging;
use super::writer::lint_reports::{load_or_store, sidecar};
use acdd_core::format::hash::sha256_serde_json_hex;
use acdd_core::response::QueryOptions;
use acdd_lint::{
    ArchRuleKind, ArchitectureConfig, BuiltinRuleId, LintAllowFile, LintCategory, LintSeverity,
};
use anyhow::Result;
use rusqlite::Connection;
use serde_json::{json, Map, Value};
use std::borrow::Cow;
use std::collections::{BTreeSet, HashSet};
use std::path::Path;
use std::sync::{Arc, Mutex};

pub use catalog::rules::{
    collect_unmatched_rule_selector_warnings, enforced_invariant_ids, rule_catalog,
};
pub(crate) use catalog::rules::{
    load_validated_architecture_and_rules, selector_matches_file, ValidatedArchitectureRules,
};
pub(crate) use design_depth::directory_entry_counts;
pub use docs_catalog::collect_doc_catalog_errors;
pub(crate) use docs_lint::document_diagnostics_paged;
pub use edit_pulse::EditPulseRequest;
pub use eval::{eval_rules, RuleEvalRequest};
use hygiene::baseline_source::BaselineSource;
pub use syntax::syntax_paged;
pub use types::LintDiffContext;
use types::{ArchSourceProvider, LintIndexData, LintScope, LintViolation};

/// Request parameters for [`run_lint_with_diff`].
pub struct LintRequest<'a> {
    pub target: Option<&'a str>,
    pub paths: Option<&'a [String]>,
    pub categories: Option<&'a [LintCategory]>,
    pub rule_ids: Option<&'a [String]>,
    pub minimum_severity: Option<LintSeverity>,
    pub architecture: Option<&'a ArchitectureConfig>,
    pub workspace_root: Option<&'a Path>,
    pub page: &'a QueryOptions,
}

/// Typed, generation-stamped lint result evaluated once and paged by [`LintReport::page`].
///
/// Violations are scoped, filtered, and sorted but not yet allow-filtered, so the allow baseline
/// stays live per page and `--write-allow` can list every finding.
#[derive(serde::Serialize, serde::Deserialize)]
pub struct LintReport {
    categories: Vec<LintCategory>,
    pub(crate) rules_evaluated: usize,
    pub(crate) violations: Vec<LintViolation>,
    reuse_hints: Vec<String>,
    /// Enabled diff-scoped rules that could not compare against a baseline revision, with why.
    #[serde(default)]
    pub(crate) skipped_rules: Vec<SkippedRule>,
    pub(crate) generation: String,
}

/// A diff-scoped rule that did not run, and why.
#[derive(Clone, serde::Serialize, serde::Deserialize)]
pub(crate) struct SkippedRule {
    pub(crate) rule_id: acdd_core::contracts::ids::RuleId,
    pub(crate) reason: String,
}

/// Evaluates the request once without the reader cache and returns one page (direct-connection callers and tests).
pub fn run_lint_with_diff(
    conn: &Connection,
    request: &LintRequest<'_>,
    diff: Option<&LintDiffContext<'_>>,
) -> Result<Value> {
    evaluate_lint(conn, request, diff)?.page(request, diff)
}

/// Evaluates every requested rule once; the page window of `request` only selects the generation.
pub(crate) fn evaluate_lint(
    conn: &Connection,
    request: &LintRequest<'_>,
    diff: Option<&LintDiffContext<'_>>,
) -> Result<LintReport> {
    let generation = paging::generation(conn, request.page)?;
    let scope = LintScope::from_request(conn, request.target, request.paths)?;
    let categories = resolve_categories(request.categories);
    let minimum_severity = request.minimum_severity.unwrap_or(LintSeverity::Warn);
    let arch_cfg = catalog::rules::resolve_architecture(request.architecture);
    let mut index = LintIndexData::load_base(conn, scope)?;

    let mut violations: Vec<LintViolation> = Vec::new();
    let need_rules =
        categories.contains(&LintCategory::Arch) || categories.contains(&LintCategory::Docs);
    let (loaded_rules, rule_loading) = if need_rules {
        let loaded = catalog::rules::load_all_rules(conn, arch_cfg.as_ref())?;
        (loaded.rules, loaded.violations)
    } else {
        (Vec::new(), Vec::new())
    };

    let active_rules: Vec<&catalog::rules::LoadedRule> = loaded_rules
        .iter()
        .filter(|r| {
            request
                .rule_ids
                .is_none_or(|ids| ids.is_empty() || ids.iter().any(|id| id == &r.spec.id))
        })
        .collect();

    let requested = |id: &BuiltinRuleId| {
        categories.contains(&id.decl().category)
            && request
                .rule_ids
                .is_none_or(|ids| ids.is_empty() || ids.iter().any(|r| r == id.as_str()))
    };
    // Document findings feed the document rules and the `docs.*` finding rules; the pass runs when one of them does.
    let integrity_rules = (active_rules.iter()).any(|r| r.spec.kind == ArchRuleKind::DocIntegrity);
    let doc_rule_runs = (BuiltinRuleId::ALL.iter()).any(|&id| {
        requested(&id)
            && registry::evaluator(id) == registry::Evaluator::DocFindings
            && arch_cfg.settings.rule(id).enabled()
    });
    let need_doc_findings =
        doc_rule_runs || (categories.contains(&LintCategory::Arch) && integrity_rules);
    let scoped_doc_findings = if need_doc_findings {
        let enforced = catalog::rules::enforced_set_from_rules(arch_cfg.as_ref(), &loaded_rules);
        let root = request.workspace_root;
        docs_lint::collect_scoped_doc_findings(conn, &index, &enforced, root)?
    } else {
        Vec::new()
    };

    let run_dups = categories.contains(&LintCategory::Duplicates);
    let reuse_hints_only =
        !run_dups && request.categories.is_none() && diff.is_some_and(|d| !d.diff_paths.is_empty());
    let ids = (BuiltinRuleId::ALL.iter().copied().filter(requested))
        .chain(reuse_hints_only.then_some(BuiltinRuleId::DuplicatesReuseHint));
    let passes = registry::plan(arch_cfg.as_ref(), ids);
    let inputs = registry::LaneInputs {
        arch: arch_cfg.as_ref(),
        sources: ArchSourceProvider::Disk(request.workspace_root),
        diff,
        baseline: request.workspace_root.map_or(BaselineSource::None, |root| {
            BaselineSource::Git(root, diff.and_then(|d| d.baseline_ref))
        }),
    };
    let no_docs = registry::DocInputs {
        findings: &[],
        covered: &HashSet::new(),
        rule_loading: &[],
    };
    registry::preload_dependency_registry(&inputs.cx(conn, &mut index, no_docs), &passes);
    // Worker lanes run their passes while the arch rules run here; the main lane needs the docs those rules cover.
    let diff_reuse_hints = std::thread::scope(|scope| -> Result<Vec<String>> {
        let workers = registry::spawn(scope, conn, &index, inputs, &passes, &generation);
        let doc_integrity_covered = if categories.contains(&LintCategory::Arch) {
            arch::evaluate_arch_rules(
                conn,
                &mut index,
                arch_cfg.as_ref(),
                &active_rules,
                &scoped_doc_findings,
                inputs.sources,
                &mut violations,
            )?
        } else {
            HashSet::new()
        };
        let docs = registry::DocInputs {
            findings: &scoped_doc_findings,
            covered: &doc_integrity_covered,
            rule_loading: &rule_loading,
        };
        let mut cx = inputs.cx(conn, &mut index, docs);
        let (found, lane_hints) = registry::finish(workers, &mut cx, &passes)?;
        violations.extend(found);
        Ok([cx.reuse_hints, lane_hints].concat())
    })?;

    filter_and_sort_violations(&mut violations, &index.scope, request, minimum_severity);
    Ok(LintReport {
        categories,
        rules_evaluated: active_rules.len(),
        violations,
        reuse_hints: diff_reuse_hints,
        skipped_rules: registry::skipped_rules(&passes, &inputs.baseline, diff),
        generation,
    })
}

impl LintReport {
    /// One response page; the allow baseline is read live and never mutated.
    pub fn page(
        &self,
        request: &LintRequest<'_>,
        diff: Option<&LintDiffContext<'_>>,
    ) -> Result<Value> {
        let (visible, suppressed) = match load_allow(request, diff)? {
            Some(allow) if !allow.entries.is_empty() => {
                let mut kept = self.violations.clone();
                let suppressed = allow::filter_violations(&mut kept, &allow);
                (Cow::Owned(kept), suppressed)
            }
            _ => (Cow::Borrowed(self.violations.as_slice()), 0),
        };
        build_lint_response(self, request, &visible, suppressed)
    }

    /// Every violation as its serialized JSON object, before the allow baseline applies.
    pub fn violations_json(&self) -> Result<Vec<Value>> {
        Ok(self
            .violations
            .iter()
            .map(serde_json::to_value)
            .collect::<std::result::Result<_, _>>()?)
    }
}

/// Single-slot [`LintReport`] cache owned by one code-map reader.
///
/// The key holds the index generation plus a digest of every request input except the page window
/// and `bypass_allow`, including the live `request.architecture`: `.acdd/lint` edits do not change
/// the generation, so they must change the key.
#[derive(Default)]
pub struct LintReportCache(Mutex<Option<(String, Arc<LintReport>)>>);

/// Where [`LintReportCache::report`] may reuse a report from.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum ReportReuse {
    /// Only the reader's in-memory report.
    Memory,
    /// Also the report persisted beside a file-backed index database by an earlier process.
    Persisted,
    /// None: evaluate again and refresh the in-memory and persisted reports.
    Refresh,
}

impl LintReportCache {
    /// The report for this request from `reuse`, evaluating it on a miss; a persisted-store write is best effort.
    ///
    /// A persisted key also holds the engine build, so a rebuilt binary never reads an older engine's report.
    pub fn report(
        &self,
        conn: &Connection,
        request: &LintRequest<'_>,
        diff: Option<&LintDiffContext<'_>>,
        reuse: ReportReuse,
    ) -> Result<Arc<LintReport>> {
        let db = (reuse != ReportReuse::Memory)
            .then(|| conn.path().filter(|p| !p.is_empty()).map(Path::new))
            .flatten();
        let key = report_key(conn, request, diff, db.is_some())?;
        let refresh = reuse == ReportReuse::Refresh;
        let hit = self.0.lock().ok().and_then(|slot| {
            slot.as_ref()
                .filter(|(cached, _)| !refresh && *cached == key)
                .map(|(_, report)| Arc::clone(report))
        });
        if let Some(report) = hit {
            return Ok(report);
        }
        let evaluate = || evaluate_lint(conn, request, diff);
        let report = Arc::new(match db {
            Some(db) => load_or_store(db, &key, refresh, evaluate)?,
            None => evaluate()?,
        });
        if let Ok(mut slot) = self.0.lock() {
            *slot = Some((key, Arc::clone(&report)));
        }
        Ok(report)
    }

    /// Per-path error/warning counts of the already persisted default full-workspace report (`acdd lint` with no
    /// filters, docs gated by `docs_enabled` like the CLI default) for `paths`; never evaluates or persists lint, so a
    /// missing or other-key report yields `None`.
    pub(crate) fn peek_default_counts(
        &self,
        conn: &Connection,
        root: &Path,
        (architecture, docs_enabled): (&ArchitectureConfig, bool),
        paths: &[String],
    ) -> Option<std::collections::BTreeMap<String, crate::db::reader::LintCounts>> {
        let policy = acdd_core::response::ResponsePolicy::default();
        let page = QueryOptions::resolve(&policy, Some(1), 0, None, None).ok()?; // allow-discard: cache peek returns None on error
        let (categories, _) = LintCategory::gate_docs(None, docs_enabled);
        let request = LintRequest {
            target: None,
            paths: None,
            categories: categories.as_deref(),
            rule_ids: None,
            minimum_severity: None,
            architecture: Some(architecture),
            workspace_root: Some(root),
            page: &page,
        };
        let db = conn.path().filter(|p| !p.is_empty()).map(Path::new)?;
        let key = report_key(conn, &request, Some(&LintDiffContext::default()), true).ok()?; // allow-discard: cache peek returns None on error
        let memory = self.0.lock().ok().and_then(|slot| {
            slot.as_ref()
                .filter(|(cached, _)| *cached == key)
                .map(|(_, report)| Arc::clone(report))
        });
        let report = memory.or_else(|| sidecar(db, &key, true).1.map(Arc::new))?;
        let mut counts: std::collections::BTreeMap<String, crate::db::reader::LintCounts> = paths
            .iter()
            .map(|p| (p.clone(), Default::default()))
            .collect();
        for v in &report.violations {
            if let Some(c) = counts.get_mut(&v.path) {
                c.record(matches!(v.severity, LintSeverity::Error));
            }
        }
        Some(counts)
    }
}

/// The single cache key of a lint report request; `persisted` keys also bind the engine build.
fn report_key(
    conn: &Connection,
    request: &LintRequest<'_>,
    diff: Option<&LintDiffContext<'_>>,
    persisted: bool,
) -> Result<String> {
    let generation = paging::generation(conn, request.page)?;
    // Ratchet rules read blobs of the baseline ref (`HEAD` when unset), so its commit OID is key content.
    let baseline = request.workspace_root.map(|root| {
        let rev = diff.and_then(|d| d.baseline_ref).unwrap_or("HEAD");
        acdd_core::git::resolve_git_commit(root, rev).map_err(|e| e.to_string())
    });
    sha256_serde_json_hex(&json!({
        "generation": generation,
        "baseline": baseline,
        "target": request.target,
        "paths": request.paths,
        "categories": request.categories.map(|c| c.iter().map(|c| c.as_str()).collect::<Vec<_>>()),
        "rule_ids": request.rule_ids,
        "minimum_severity": request.minimum_severity.map(|s| s.as_str()),
        "architecture": request.architecture,
        "workspace_root": request.workspace_root,
        "diff": diff.map(|d| json!([d.diff_paths, d.baseline_ref, d.deferred_public_seams, d.custom_allow_path, d.no_baseline, d.staged])),
        "engine": persisted.then(engine_build),
    }))
}

/// The package version and running executable's size and modification time.
fn engine_build() -> Value {
    let exe = std::env::current_exe().and_then(std::fs::metadata);
    let stamp = exe.ok().map(|m| (m.len(), m.modified().ok()));
    json!([env!("CARGO_PKG_VERSION"), format!("{stamp:?}")])
}

fn filter_and_sort_violations(
    violations: &mut Vec<LintViolation>,
    scope: &LintScope,
    request: &LintRequest<'_>,
    minimum_severity: LintSeverity,
) {
    violations.retain(|v| !scope.is_excluded_linked_workspace(&v.path));
    if request.paths.is_some() {
        violations.retain(|v| scope.in_scope(&v.path));
    }
    if let Some(rule_ids) = request.rule_ids.filter(|ids| !ids.is_empty()) {
        violations.retain(|v| rule_ids.iter().any(|id| id == v.rule_id.as_str()));
    }
    violations.retain(|v| v.severity.meets_threshold(minimum_severity));
    violations.sort_by(|a, b| {
        b.severity
            .cmp(&a.severity)
            .then_with(|| a.path.cmp(&b.path))
            .then_with(|| a.line.unwrap_or(0).cmp(&b.line.unwrap_or(0)))
            .then_with(|| a.column.cmp(&b.column))
            .then_with(|| a.rule_id.cmp(&b.rule_id))
            .then_with(|| a.message.cmp(&b.message))
            .then_with(|| a.symbol.cmp(&b.symbol))
            .then_with(|| a.category.cmp(&b.category))
    });
    violations.dedup();
}

fn load_allow(
    request: &LintRequest<'_>,
    diff: Option<&LintDiffContext<'_>>,
) -> Result<Option<LintAllowFile>> {
    if diff.is_some_and(|d| d.bypass_allow) {
        return Ok(None);
    }
    let custom_allow_path = diff.and_then(|d| d.custom_allow_path);
    request
        .workspace_root
        .and_then(|r| allow::load_allow_file(r, custom_allow_path).transpose())
        .transpose()
}

fn build_lint_response(
    report: &LintReport,
    request: &LintRequest<'_>,
    violations: &[LintViolation],
    suppressed: usize,
) -> Result<Value> {
    let LintReport {
        categories,
        rules_evaluated,
        reuse_hints: diff_reuse_hints,
        skipped_rules,
        generation,
        ..
    } = report;
    let minimum_severity = request.minimum_severity.unwrap_or(LintSeverity::Warn);
    let mut errors = 0usize;
    let mut warnings = 0usize;
    let mut by_category = Map::new();
    for cat in categories {
        by_category.insert(cat.as_str().to_owned(), json!(0));
    }
    for v in violations {
        match v.severity {
            LintSeverity::Error => errors += 1,
            LintSeverity::Warn => warnings += 1,
        }
        let key = v.category.as_str();
        let next = by_category.get(key).and_then(Value::as_u64).unwrap_or(0) + 1;
        by_category.insert(key.to_owned(), json!(next));
    }

    let total = violations.len();
    let start = request.page.offset.min(total);
    let end = start.saturating_add(request.page.limit).min(total);
    let paged_items: Vec<Value> = violations[start..end]
        .iter()
        .map(serde_json::to_value)
        .collect::<std::result::Result<Vec<_>, _>>()?;
    let page = paging::value(paged_items, total, request.page, generation);

    let mut response = json!({
        "mode": "lint",
        "target": request.target.unwrap_or(""),
        "categories": categories.iter().map(|c| c.as_str()).collect::<Vec<_>>(),
        "minimum_severity": minimum_severity.as_str(),
        "summary": {
            "total": total,
            "errors": errors,
            "warnings": warnings,
            "rules_evaluated": rules_evaluated,
            "by_category": Value::Object(by_category),
        },
        "items": page["items"],
        "total": page["total"],
        "offset": page["offset"],
        "limit": page["limit"],
        "has_more": page["has_more"],
        "next_offset": page["next_offset"],
        "generation": page["generation"],
    });
    if suppressed > 0 {
        response["summary"]["suppressed"] = json!(suppressed);
    }
    if !skipped_rules.is_empty() {
        response["skipped_rules"] = json!(skipped_rules);
    }
    if !diff_reuse_hints.is_empty() {
        response["diff_reuse_hints"] = json!(diff_reuse_hints);
    }
    Ok(response)
}

fn resolve_categories(requested: Option<&[LintCategory]>) -> Vec<LintCategory> {
    let source = requested
        .filter(|cats| !cats.is_empty())
        .unwrap_or(&LintCategory::DEFAULT_VERIFY);
    let mut seen = BTreeSet::new();
    let mut out = Vec::with_capacity(source.len());
    for &cat in source {
        if seen.insert(cat) {
            out.push(cat);
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::db::commitments::{write_metadata, MetadataKey};
    use acdd_core::config::LinkedWorkspace;
    use std::collections::BTreeSet;
    use std::path::PathBuf;

    fn test_conn_with_linked_workspaces(workspaces: &[LinkedWorkspace]) -> Connection {
        let conn = Connection::open_in_memory().unwrap();
        conn.execute_batch(
            "CREATE TABLE metadata (key TEXT PRIMARY KEY, value TEXT NOT NULL);
             CREATE TABLE files (path TEXT PRIMARY KEY);",
        )
        .unwrap();
        write_metadata(
            &conn,
            MetadataKey::AdapterLinkedWorkspaces,
            &serde_json::to_string(workspaces).unwrap(),
        )
        .unwrap();
        conn
    }

    #[test]
    fn lint_scope_excludes_linked_workspaces_unless_lint_true() {
        let workspaces = vec![
            LinkedWorkspace {
                name: "readonly_dep".to_owned(),
                path: PathBuf::from("/tmp/readonly_dep"),
                roots: vec![],
                ignored_names: BTreeSet::new(),
                lint: false,
            },
            LinkedWorkspace {
                name: "linted_dep".to_owned(),
                path: PathBuf::from("/tmp/linted_dep"),
                roots: vec![],
                ignored_names: BTreeSet::new(),
                lint: true,
            },
        ];
        let conn = test_conn_with_linked_workspaces(&workspaces);
        let scope = LintScope::from_request(&conn, None, None).unwrap();

        assert!(scope.in_scope("docs/README.md"));
        assert!(!scope.in_scope("[readonly_dep]/docs/README.md"));
        assert!(scope.is_excluded_linked_workspace("[readonly_dep]/docs/README.md"));
        assert!(scope.in_scope("[linted_dep]/docs/README.md"));
        assert!(!scope.is_excluded_linked_workspace("[linted_dep]/docs/README.md"));
    }

    #[test]
    fn dependency_registry_is_collected_once_and_shared_across_rule_families() {
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("src/languages/manifests/rust");
        let conn = test_conn_with_linked_workspaces(&[]);
        conn.execute_batch(
            "DROP TABLE files;
             CREATE TABLE files (path TEXT PRIMARY KEY, language TEXT, file_role TEXT, digest TEXT);
             CREATE TABLE path_dictionary (path_id INTEGER PRIMARY KEY, path TEXT);
             CREATE TABLE nodes (path_id INTEGER, line INTEGER, end_line INTEGER, is_test INTEGER, details TEXT);",
        )
        .unwrap();
        let scope = LintScope::from_request(&conn, None, None).unwrap();
        let index = LintIndexData::load_base(&conn, scope).unwrap();
        // The first requester (syntax family) fixes the root; the arch family gets the same value.
        let syntax = index.dependency_registry(&conn, Some(&root)).unwrap();
        let arch = index.dependency_registry(&conn, None).unwrap();
        assert!(std::ptr::eq(syntax, arch));
    }
}
