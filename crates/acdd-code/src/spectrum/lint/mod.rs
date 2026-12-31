//! Unified language-agnostic architectural, graph hygiene, syntax, and documentation lint engine.

pub mod allow;
pub(crate) mod arch;
pub(crate) mod ast_pattern;
pub(crate) mod catalog;
pub(crate) mod hygiene;

pub(crate) mod design_depth;
pub(crate) mod docs_catalog;
pub(crate) mod docs_lint;
pub(crate) mod duplicates;

pub(crate) mod registry;
pub(crate) mod syntax;
pub(crate) mod types;

use crate::lint_contract::{
    ArchRuleKind, ArchitectureConfig, BuiltinRuleId, LintCategory, LintSeverity,
};
use crate::store::{
    paging,
    writer::lint_reports::{sidecar, sidecar_superset, store_at},
};
use acdd_core::format::hash::sha256_serde_json_hex;
use acdd_core::response::QueryOptions;
use anyhow::Result;
use rusqlite::Connection;
use serde_json::{json, Map, Value};
use std::collections::{BTreeSet, HashSet};
use std::path::Path;
use std::sync::{Arc, Mutex};

pub use crate::reader::edit_pulse::EditPulseRequest;
pub use crate::reader::eval::{eval_rules, RuleEvalRequest};
pub use catalog::rules::{
    collect_unmatched_rule_selector_warnings, enforced_invariant_ids, rule_catalog,
};
pub(crate) use catalog::rules::{
    load_validated_architecture_and_rules, selector_matches_file, ValidatedArchitectureRules,
};
pub(crate) use design_depth::directory_entry_counts;
pub use docs_catalog::collect_doc_catalog_errors;
pub(crate) use docs_lint::document_diagnostics_paged;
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
#[derive(Clone, serde::Serialize, serde::Deserialize)]
pub struct LintReport {
    categories: Vec<LintCategory>,
    pub(crate) rules_evaluated: usize,
    /// Score axes of the repository rules actively evaluated in this run (excludes disabled rules).
    #[serde(default)]
    pub(crate) evaluated_axes: Vec<crate::lint_contract::ScoreAxisId>,
    pub(crate) violations: Vec<LintViolation>,
    reuse_hints: Vec<String>,
    /// Enabled diff-scoped rules that could not compare against a baseline revision, with why.
    #[serde(default)]
    pub(crate) skipped_rules: Vec<SkippedRule>,
    /// Rules that ran but encountered undetermined sites (partial coverage), with why.
    #[serde(default)]
    pub(crate) partial_rules: Vec<SkippedRule>,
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
    evaluate_lint_uncached(conn, request, diff)?.page(request, diff)
}

/// Evaluates `request`, routing through the active [`LintReportCache`] when invoked from
/// [`crate::reader::codemap::CodeMapReader`] (so score and lint share one in-memory + persisted superset owner),
/// or evaluating directly when called on a standalone connection.
pub(crate) fn evaluate_lint(
    conn: &Connection,
    request: &LintRequest<'_>,
    diff: Option<&LintDiffContext<'_>>,
) -> Result<LintReport> {
    let active = ACTIVE_LINT_CACHE.with(|slot| slot.borrow().clone());
    if let Some(cache) = active {
        let report = cache.report(conn, request, diff, ReportReuse::Persisted)?;
        return Ok(LintReport::clone(report.as_ref()));
    }
    evaluate_lint_uncached(conn, request, diff)
}

thread_local! {
    static ACTIVE_LINT_CACHE: std::cell::RefCell<Option<LintReportCache>> =
        const { std::cell::RefCell::new(None) };
}

/// Runs `f` with `cache` installed as the active [`LintReportCache`] for [`evaluate_lint`].
pub(crate) fn with_active_cache<R>(cache: &LintReportCache, f: impl FnOnce() -> R) -> R {
    struct Restore(Option<LintReportCache>);
    impl Drop for Restore {
        fn drop(&mut self) {
            ACTIVE_LINT_CACHE.with(|slot| *slot.borrow_mut() = self.0.take());
        }
    }
    let prev = ACTIVE_LINT_CACHE.with(|slot| slot.borrow_mut().replace(cache.clone()));
    let _guard = Restore(prev);
    f()
}

/// Evaluates every requested rule once; the page window of `request` only selects the generation.
fn evaluate_lint_uncached(
    conn: &Connection,
    request: &LintRequest<'_>,
    diff: Option<&LintDiffContext<'_>>,
) -> Result<LintReport> {
    let budget = paging::QueryBudget::inherit_or(
        conn,
        acdd_core::contracts::limits::QueryBudgetClass::WorkspaceScan,
    );
    evaluate_lint_uncached_inner(conn, request, diff, &budget).map_err(|e| budget.classify_err(e))
}

fn evaluate_lint_uncached_inner(
    conn: &Connection,
    request: &LintRequest<'_>,
    diff: Option<&LintDiffContext<'_>>,
    budget: &paging::QueryBudget<'_>,
) -> Result<LintReport> {
    budget.check()?;
    let generation = paging::generation(conn, request.page)?;
    let scope = LintScope::from_request(conn, request.target, request.paths)?;
    let categories = resolve_categories(request.categories);
    let minimum_severity = request.minimum_severity.unwrap_or(LintSeverity::Warn);
    let arch_cfg = catalog::rules::resolve_architecture(request.architecture);
    let mut index = LintIndexData::load_base(conn, scope)?
        .with_workspace_root(request.workspace_root)
        .with_public_surface_roots(types::collect_public_surface_roots(&arch_cfg));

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
        docs_lint::collect_scoped_doc_findings(conn, &index, &enforced)?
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
    // Worker lanes run their passes while the arch rules run here; the main lane needs the docs those rules cover.
    let (diff_reuse_hints, partial) =
        std::thread::scope(|scope| -> Result<(Vec<String>, Vec<SkippedRule>)> {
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
            let (found, lane_hints, partial) = registry::finish(workers, &mut cx, &passes)?;
            violations.extend(found);
            Ok(([cx.reuse_hints, lane_hints].concat(), partial))
        })?;

    filter_and_sort_violations(&mut violations, &index.scope, request, minimum_severity);
    allow::enrich(conn, &mut index, &loaded_rules, &mut violations)?;
    budget.check()?;
    Ok(LintReport {
        categories,
        rules_evaluated: active_rules.len(),
        evaluated_axes: (active_rules.iter().map(|r| r.spec.metadata().axis))
            .chain(registry::axes(&passes))
            .collect(),
        violations,
        reuse_hints: diff_reuse_hints,
        skipped_rules: registry::skipped_rules(&passes, &inputs.baseline, diff),
        partial_rules: partial,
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
        build_lint_response(self, request, &self.partition(request, diff)?)
    }

    /// The report split by the suppression pipeline; stale allow entries are only reported on a full run.
    pub fn partition(
        &self,
        request: &LintRequest<'_>,
        diff: Option<&LintDiffContext<'_>>,
    ) -> Result<allow::Partitioned> {
        let (allow, path) = allow::load_for(request.workspace_root, diff)?;
        let full = is_full_superset(request, &self.categories, diff);
        let partial_ids: std::collections::HashSet<&str> = self
            .partial_rules
            .iter()
            .map(|r| r.rule_id.as_str())
            .collect();
        Ok(allow::partition(
            &self.violations,
            allow.as_ref(),
            full.then_some(path.as_str()),
            &partial_ids,
        ))
    }

    /// Every violation as its serialized JSON object, before the allow baseline applies.
    pub fn violations_json(&self) -> Result<Vec<Value>> {
        Ok(self
            .violations
            .iter()
            .map(serde_json::to_value)
            .collect::<std::result::Result<_, _>>()?)
    }

    fn categories_cover(&self, requested: &[LintCategory]) -> bool {
        requested.iter().all(|cat| self.categories.contains(cat))
    }
}

/// Dual-slot [`LintReport`] cache owned by one code-map reader.
///
/// The `superset` slot holds the unfiltered full 6-category workspace report keyed by index
/// generation, baseline OID, live `request.architecture`, workspace root, and (when persisted)
/// engine build. Narrower `--rule`, `TARGET` (excluding cross-file `duplicates`), and
/// category-subset queries slice the superset in memory without overwriting it
/// (`INV-LINT-CACHE-SUPERSET-SLICING`). The `exact` slot caches diff-scoped or custom queries.
#[derive(Default, Clone)]
pub struct LintReportCache(Arc<Mutex<CacheSlots>>);

struct CacheLookup<'a> {
    db: Option<&'a Path>,
    key: &'a str,
    superset_k: Option<&'a str>,
    req_categories: &'a [LintCategory],
    full_superset: bool,
}

#[derive(Default)]
struct CacheSlots {
    superset: Option<(String, Arc<LintReport>)>,
    exact: Option<(String, Arc<LintReport>)>,
}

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
    /// The report for this request from `reuse`, slicing a cached full-workspace superset in memory
    /// when applicable without overwriting the superset slot; a persisted-store write is best effort.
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
        let req_categories = resolve_categories(request.categories);
        let full_superset = is_full_superset(request, &req_categories, diff);
        let basis = key_basis(conn, request, diff)?;
        let key = report_key(&basis, request, diff, db.is_some())?;
        let superset_k =
            is_sliceable_diff(diff).then(|| superset_key(&basis, request, db.is_some()));
        let superset_k = superset_k.transpose()?;
        let lookup = CacheLookup {
            db,
            key: &key,
            superset_k: superset_k.as_deref(),
            req_categories: &req_categories,
            full_superset,
        };
        if reuse != ReportReuse::Refresh {
            if let Some(hit) = self.try_cached(conn, request, &lookup)? {
                return Ok(hit);
            }
        }
        let report = Arc::new(evaluate_lint_uncached(conn, request, diff)?);
        self.store_report(&lookup, &report);
        Ok(report)
    }

    fn try_cached(
        &self,
        conn: &Connection,
        request: &LintRequest<'_>,
        lookup: &CacheLookup<'_>,
    ) -> Result<Option<Arc<LintReport>>> {
        if let Some(hit) = self.lookup_memory(lookup.key, lookup.superset_k, lookup.full_superset) {
            return Ok(Some(hit));
        }
        if let Some(sk) = lookup.superset_k {
            if let Some(sliced) = self.try_slice_superset(conn, sk, request, lookup)? {
                return Ok(Some(sliced));
            }
        }
        let Some(db) = lookup.db else {
            return Ok(None);
        };
        let Some(report) = sidecar::<LintReport>(db, lookup.key, true).1.map(Arc::new) else {
            return Ok(None);
        };
        if let Ok(mut slots) = self.0.lock() {
            slots.exact = Some((lookup.key.to_owned(), Arc::clone(&report)));
        }
        Ok(Some(report))
    }

    fn store_report(&self, lookup: &CacheLookup<'_>, report: &Arc<LintReport>) {
        let slot_key = if lookup.full_superset {
            lookup.superset_k.unwrap_or(lookup.key)
        } else {
            lookup.key
        };
        if let Some(db) = lookup.db {
            let (path, _) = if lookup.full_superset {
                sidecar_superset::<LintReport>(db, slot_key, false)
            } else {
                sidecar::<LintReport>(db, slot_key, false)
            };
            store_at(&path, slot_key, report.as_ref());
        }
        if let Ok(mut slots) = self.0.lock() {
            let entry = Some((slot_key.to_owned(), Arc::clone(report)));
            if lookup.full_superset {
                slots.superset = entry;
            } else {
                slots.exact = entry;
            }
        }
    }

    fn lookup_memory(
        &self,
        exact_key: &str,
        superset_k: Option<&str>,
        full_superset: bool,
    ) -> Option<Arc<LintReport>> {
        let slots = self.0.lock().ok()?;
        if full_superset {
            if let Some(sk) = superset_k {
                if let Some((cached, report)) = slots.superset.as_ref() {
                    if cached == sk {
                        return Some(Arc::clone(report));
                    }
                }
            }
        }
        slots
            .exact
            .as_ref()
            .filter(|(cached, _)| cached == exact_key)
            .map(|(_, report)| Arc::clone(report))
    }

    fn try_slice_superset(
        &self,
        conn: &Connection,
        sk: &str,
        request: &LintRequest<'_>,
        lookup: &CacheLookup<'_>,
    ) -> Result<Option<Arc<LintReport>>> {
        if !lookup.full_superset && !can_slice_superset(request, lookup.req_categories, None) {
            return Ok(None);
        }
        let in_mem = self.0.lock().ok().and_then(|slots| {
            slots
                .superset
                .as_ref()
                .filter(|(cached, _)| cached == sk)
                .map(|(_, report)| Arc::clone(report))
        });
        let superset = in_mem.or_else(|| {
            let report = sidecar_superset::<LintReport>(lookup.db?, sk, true)
                .1
                .map(Arc::new)?;
            if let Ok(mut slots) = self.0.lock() {
                slots.superset = Some((sk.to_owned(), Arc::clone(&report)));
            }
            Some(report)
        });
        let Some(superset) = superset else {
            return Ok(None);
        };
        if lookup.full_superset {
            return Ok(Some(superset));
        }
        if !superset.categories_cover(lookup.req_categories) {
            return Ok(None);
        }
        if has_scope_filter(request)
            && superset
                .partial_rules
                .iter()
                .any(|p| keep_rule_note(p, lookup.req_categories, request.rule_ids))
        {
            return Ok(None);
        }
        Ok(Some(Arc::new(slice_report(
            conn,
            &superset,
            request,
            lookup.req_categories,
        )?)))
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
    ) -> Option<std::collections::BTreeMap<String, crate::reader::governance::LintCounts>> {
        let policy = acdd_core::response::ResponsePolicy::default();
        let page = QueryOptions::resolve(&policy, Some(1), 0, None, None).ok()?; // allow-discard: cache peek returns None on error
        let (categories, _) = LintCategory::gate_docs(None, docs_enabled);
        let req_categories = resolve_categories(categories.as_deref());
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
        let diff = LintDiffContext::default();
        let basis = key_basis(conn, &request, Some(&diff)).ok()?; // allow-discard: cache peek returns None on error
        let key = report_key(&basis, &request, Some(&diff), true).ok()?; // allow-discard: cache peek returns None on error
        let sk = superset_key(&basis, &request, true).ok()?; // allow-discard: cache peek returns None on error
        let memory = self.0.lock().ok().and_then(|slots| {
            slots
                .exact
                .as_ref()
                .filter(|(cached, _)| *cached == key)
                .map(|(_, report)| Arc::clone(report))
                .or_else(|| {
                    slots
                        .superset
                        .as_ref()
                        .filter(|(cached, r)| *cached == sk && r.categories_cover(&req_categories))
                        .map(|(_, report)| Arc::clone(report))
                })
        });
        let report = memory
            .or_else(|| sidecar(db, &key, true).1.map(Arc::new))
            .or_else(|| {
                sidecar_superset::<LintReport>(db, &sk, true)
                    .1
                    .filter(|r| r.categories_cover(&req_categories))
                    .map(Arc::new)
            })?;
        let mut counts: std::collections::BTreeMap<String, crate::reader::governance::LintCounts> =
            paths
                .iter()
                .map(|p| (p.clone(), Default::default()))
                .collect();
        for v in &report.violations {
            if req_categories.contains(&v.category) {
                if let Some(c) = counts.get_mut(&v.path) {
                    c.record(matches!(v.severity, LintSeverity::Error));
                }
            }
        }
        Some(counts)
    }
}

fn is_sliceable_diff(diff: Option<&LintDiffContext<'_>>) -> bool {
    diff.is_none_or(|d| {
        d.diff_paths.is_empty()
            && d.baseline_ref.is_none()
            && d.deferred_public_seams.is_empty()
            && !d.no_baseline
            && !d.staged
    })
}

fn has_scope_filter(request: &LintRequest<'_>) -> bool {
    request.target.is_some_and(|t| {
        let t = t.trim().trim_end_matches('/');
        !t.is_empty() && t != "."
    }) || request.paths.is_some()
}

fn is_full_superset(
    request: &LintRequest<'_>,
    req_categories: &[LintCategory],
    diff: Option<&LintDiffContext<'_>>,
) -> bool {
    is_sliceable_diff(diff)
        && !has_scope_filter(request)
        && request.rule_ids.is_none_or(|ids| ids.is_empty())
        && request.minimum_severity.unwrap_or(LintSeverity::Warn) == LintSeverity::Warn
        && LintCategory::ALL
            .iter()
            .all(|cat| req_categories.contains(cat))
}

fn can_slice_superset(
    request: &LintRequest<'_>,
    req_categories: &[LintCategory],
    diff: Option<&LintDiffContext<'_>>,
) -> bool {
    if !is_sliceable_diff(diff) {
        return false;
    }
    // Cross-file duplicate groups choose a single representative path inside the requested scope,
    // so scoped `duplicates` requests must evaluate directly for exact parity.
    if has_scope_filter(request) && req_categories.contains(&LintCategory::Duplicates) {
        return false;
    }
    true
}

fn keep_rule_note(
    note: &SkippedRule,
    req_categories: &[LintCategory],
    rule_ids: Option<&[String]>,
) -> bool {
    let cat_ok = BuiltinRuleId::ALL
        .iter()
        .find(|id| id.as_str() == note.rule_id.as_str())
        .is_none_or(|id| req_categories.contains(&id.decl().category));
    let rule_ok = rule_ids.is_none_or(|ids| ids.iter().any(|id| id == note.rule_id.as_str()));
    cat_ok && rule_ok
}

fn slice_report(
    conn: &Connection,
    superset: &LintReport,
    request: &LintRequest<'_>,
    req_categories: &[LintCategory],
) -> Result<LintReport> {
    let scope = LintScope::from_request(conn, request.target, request.paths)?;
    let minimum_severity = request.minimum_severity.unwrap_or(LintSeverity::Warn);
    let rule_ids = request.rule_ids.filter(|ids| !ids.is_empty());
    let scoped = has_scope_filter(request);
    let violations: Vec<LintViolation> = superset
        .violations
        .iter()
        .filter(|v| {
            req_categories.contains(&v.category)
                && v.severity.meets_threshold(minimum_severity)
                && !scope.is_excluded_linked_workspace(&v.path)
                && (!scoped || scope.in_scope(&v.path))
                && rule_ids.is_none_or(|ids| ids.iter().any(|id| id == v.rule_id.as_str()))
        })
        .cloned()
        .collect();
    let skipped_rules: Vec<SkippedRule> = superset
        .skipped_rules
        .iter()
        .filter(|s| keep_rule_note(s, req_categories, rule_ids))
        .cloned()
        .collect();
    let partial_rules: Vec<SkippedRule> = superset
        .partial_rules
        .iter()
        .filter(|s| keep_rule_note(s, req_categories, rule_ids))
        .cloned()
        .collect();
    let reuse_hints = if req_categories.contains(&LintCategory::Duplicates) {
        superset.reuse_hints.clone()
    } else {
        Vec::new()
    };
    let need_rules = req_categories.contains(&LintCategory::Arch)
        || req_categories.contains(&LintCategory::Docs);
    let (rules_evaluated, evaluated_axes) = if !need_rules {
        (0, Vec::new())
    } else if let Some(ids) = rule_ids {
        let arch_cfg = catalog::rules::resolve_architecture(request.architecture);
        let matched: Vec<crate::lint_contract::ScoreAxisId> =
            catalog::rules::load_all_rules(conn, arch_cfg.as_ref())?
                .rules
                .into_iter()
                .filter(|r| ids.iter().any(|id| id == &r.spec.id))
                .map(|r| r.spec.metadata().axis)
                .collect();
        (matched.len(), matched)
    } else {
        (superset.rules_evaluated, superset.evaluated_axes.clone())
    };
    Ok(LintReport {
        categories: req_categories.to_vec(),
        rules_evaluated,
        evaluated_axes,
        violations,
        reuse_hints,
        skipped_rules,
        partial_rules,
        generation: superset.generation.clone(),
    })
}

struct KeyBasis {
    generation: String,
    /// Ratchet rules read blobs of the baseline ref (`HEAD` when unset), so its commit OID is key content.
    baseline: Option<Result<String, String>>,
}

fn key_basis(
    conn: &Connection,
    request: &LintRequest<'_>,
    diff: Option<&LintDiffContext<'_>>,
) -> Result<KeyBasis> {
    let generation = paging::generation(conn, request.page)?;
    let baseline = request.workspace_root.map(|root| {
        let rev = diff.and_then(|d| d.baseline_ref).unwrap_or("HEAD");
        acdd_core::git::resolve_git_commit(root, rev).map_err(|e| e.to_string())
    });
    Ok(KeyBasis {
        generation,
        baseline,
    })
}

/// The cache key of the unfiltered full 6-category workspace superset report.
fn superset_key(basis: &KeyBasis, request: &LintRequest<'_>, persisted: bool) -> Result<String> {
    Ok(sha256_serde_json_hex(&json!({
        "kind": "superset",
        "generation": basis.generation,
        "baseline": basis.baseline,
        "categories": LintCategory::ALL.iter().map(|c| c.as_str()).collect::<Vec<_>>(),
        "architecture": request.architecture,
        "workspace_root": request.workspace_root,
        "engine": persisted.then(engine_build),
    }))?)
}

/// The single cache key of a lint report request; `persisted` keys also bind the engine build.
fn report_key(
    basis: &KeyBasis,
    request: &LintRequest<'_>,
    diff: Option<&LintDiffContext<'_>>,
    persisted: bool,
) -> Result<String> {
    Ok(sha256_serde_json_hex(&json!({
        "generation": basis.generation,
        "baseline": basis.baseline,
        "target": request.target,
        "paths": request.paths,
        "categories": request.categories.map(|c| c.iter().map(|c| c.as_str()).collect::<Vec<_>>()),
        "rule_ids": request.rule_ids,
        "minimum_severity": request.minimum_severity.map(|s| s.as_str()),
        "architecture": request.architecture,
        "workspace_root": request.workspace_root,
        "diff": diff.map(|d| json!([d.diff_paths, d.baseline_ref, d.deferred_public_seams, d.custom_allow_path, d.no_baseline, d.staged])),
        "engine": persisted.then(engine_build),
    }))?)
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

fn build_lint_response(
    report: &LintReport,
    request: &LintRequest<'_>,
    partitioned: &allow::Partitioned,
) -> Result<Value> {
    let violations = partitioned.visible.as_slice();
    let LintReport {
        categories,
        rules_evaluated,
        reuse_hints: diff_reuse_hints,
        skipped_rules,
        partial_rules,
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
    for (key, count) in [
        ("suppressed", partitioned.suppressed.len()),
        ("suppressed_by_dominance", partitioned.dominated),
    ] {
        if count > 0 {
            response["summary"][key] = json!(count);
        }
    }
    if !skipped_rules.is_empty() {
        response["skipped_rules"] = json!(skipped_rules);
    }
    if !partial_rules.is_empty() {
        response["partial_rules"] = json!(partial_rules);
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
    use crate::store::commitments::{write_metadata, MetadataKey};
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
        conn.execute_batch("DROP TABLE files;").unwrap();
        crate::store::schema::initialize_code_map_schema(&conn).unwrap();
        let scope = LintScope::from_request(&conn, None, None).unwrap();
        let index = LintIndexData::load_base(&conn, scope)
            .unwrap()
            .with_workspace_root(Some(&root));
        let forked = index.fork();
        // The first requester (syntax family) fixes the registry; the arch family and forked lanes share it.
        let syntax = index.dependency_registry(&conn).unwrap();
        let arch = forked.dependency_registry(&conn).unwrap();
        assert!(std::ptr::eq(syntax, arch));

        // Liveness is loaded once and shared across forked lint lanes.
        let live_conn = Connection::open_in_memory().unwrap();
        live_conn
            .execute_batch(crate::store::schema::SCHEMA_DDL)
            .unwrap();
        let main_live = index.liveness(&live_conn).unwrap();
        let lane_live = forked.liveness(&live_conn).unwrap();
        assert!(std::sync::Arc::ptr_eq(main_live, lane_live));

        // Missing workspace root falls back cleanly to bundled framework rules without error.
        let missing = root.join("does-not-exist");
        let missing_index =
            LintIndexData::load_base(&conn, LintScope::from_request(&conn, None, None).unwrap())
                .unwrap()
                .with_workspace_root(Some(&missing));
        assert!(missing_index.dependency_registry(&conn).is_none());
        assert!(missing_index.liveness(&live_conn).is_ok());
    }

    #[test]
    fn lint_report_cache_superset_slicing_and_isolation_matrix() {
        let conn = Connection::open_in_memory().unwrap();
        conn.execute_batch(crate::store::schema::SCHEMA_DDL)
            .unwrap();
        conn.execute_batch(
            "INSERT OR IGNORE INTO files(path,status,digest,size,language,is_test,generated,path_hash) VALUES ('src/a.rs','indexed','d1',1,'rust',0,0,1), ('src/b.rs','indexed','d2',1,'rust',0,0,2);",
        )
        .unwrap();
        write_metadata(&conn, MetadataKey::AdapterLinkedWorkspaces, "[]").unwrap();
        write_metadata(&conn, MetadataKey::OutputRoot, "gen-superset-1").unwrap();
        let policy = acdd_core::response::ResponsePolicy::default();
        let page = QueryOptions::resolve(&policy, Some(10), 0, None, None).unwrap();

        let mk = |category, rule: &'static str, severity, path: &str| LintViolation {
            category,
            rule_id: LintViolation::static_rule_id(rule),
            severity,
            path: path.to_owned(),
            line: Some(1),
            column: None,
            message: rule.to_owned(),
            invariant: None,
            rule_source: None,
            symbol: None,
            target: None,
            suggestion: None,
            fix: None,
            escalated: false,
            ..Default::default()
        };
        let doc_rule = BuiltinRuleId::ALL
            .iter()
            .find(|id| id.decl().category == LintCategory::Docs)
            .unwrap()
            .as_str();
        let superset = Arc::new(LintReport {
            categories: LintCategory::ALL.to_vec(),
            rules_evaluated: 12,
            evaluated_axes: Vec::new(),
            violations: vec![
                mk(
                    LintCategory::Syntax,
                    "syntax.fn_len",
                    LintSeverity::Error,
                    "src/a.rs",
                ),
                mk(
                    LintCategory::Arch,
                    "ARCH-TEST-1",
                    LintSeverity::Warn,
                    "src/a.rs",
                ),
                mk(LintCategory::Docs, doc_rule, LintSeverity::Warn, "src/b.rs"),
                mk(
                    LintCategory::Duplicates,
                    "duplicates.exact",
                    LintSeverity::Warn,
                    "src/a.rs",
                ),
            ],
            reuse_hints: vec!["hint".to_owned()],
            skipped_rules: vec![SkippedRule {
                rule_id: LintViolation::static_rule_id(doc_rule),
                reason: "baseline".to_owned(),
            }],
            partial_rules: Vec::new(),
            generation: "gen-superset-1".to_owned(),
        });
        let req = |target, categories, rule_ids, minimum_severity| LintRequest {
            target,
            paths: None,
            categories,
            rule_ids,
            minimum_severity,
            architecture: None,
            workspace_root: None,
            page: &page,
        };
        let full = req(
            None,
            Some(LintCategory::ALL),
            None,
            Some(LintSeverity::Warn),
        );
        let sk = superset_key(&key_basis(&conn, &full, None).unwrap(), &full, false).unwrap();
        let cache = LintReportCache::default();
        cache.0.lock().unwrap().superset = Some((sk.clone(), Arc::clone(&superset)));
        let rule_ids = vec!["ARCH-TEST-1".to_owned()];
        let (arch, syntax, dup) = (
            [LintCategory::Arch],
            [LintCategory::Syntax],
            [LintCategory::Duplicates],
        );
        let diff_paths = vec!["src/a.rs".to_owned()];
        let diff_ctx = LintDiffContext {
            diff_paths: &diff_paths,
            ..LintDiffContext::default()
        };
        type SliceCase<'a> = (
            &'a str,
            LintRequest<'a>,
            Option<&'a LintDiffContext<'a>>,
            bool,
            usize,
            usize,
        );
        let cases: &[SliceCase<'_>] = &[
            ("full", full, None, true, 4, 1),
            (
                "rule",
                req(None, Some(LintCategory::ALL), Some(&rule_ids), None),
                None,
                true,
                1,
                0,
            ),
            (
                "cat",
                req(None, Some(&syntax), None, None),
                None,
                true,
                1,
                0,
            ),
            (
                "err",
                req(
                    None,
                    Some(LintCategory::ALL),
                    None,
                    Some(LintSeverity::Error),
                ),
                None,
                true,
                1,
                1,
            ),
            (
                "tgt",
                req(Some("src/a.rs"), Some(&arch), None, None),
                None,
                true,
                1,
                0,
            ),
            (
                "dup",
                req(Some("src/a.rs"), Some(&dup), None, None),
                None,
                false,
                0,
                0,
            ),
            (
                "diff",
                req(None, Some(&syntax), None, None),
                Some(&diff_ctx),
                false,
                0,
                0,
            ),
        ];
        for (name, r, diff, sliceable, want_v, want_s) in cases {
            assert_eq!(
                can_slice_superset(r, &resolve_categories(r.categories), *diff),
                *sliceable,
                "{name}"
            );
            if *sliceable {
                let got = cache.report(&conn, r, *diff, ReportReuse::Memory).unwrap();
                assert_eq!(
                    (got.violations.len(), got.skipped_rules.len()),
                    (*want_v, *want_s),
                    "{name}"
                );
                if *name == "full" {
                    assert!(Arc::ptr_eq(&got, &superset));
                }
            }
        }
        let held = cache.0.lock().unwrap().superset.clone().unwrap();
        assert_eq!(held.0, sk);
        assert!(Arc::ptr_eq(&held.1, &superset));

        // Scoped requests must decline superset slicing when a matching partial_rules note is cached
        // (so out-of-scope partial sites cannot leak), while unrelated categories still slice.
        let mut partial_superset = LintReport::clone(&superset);
        partial_superset.partial_rules.push(SkippedRule {
            rule_id: LintViolation::static_rule_id(BuiltinRuleId::PerfNoIoInLoop.as_str()),
            reason: "partial coverage: 1 call site(s): src/other.rs:9 (unrecorded call occurrence)"
                .to_owned(),
        });
        let partial_cache = LintReportCache::default();
        partial_cache.0.lock().unwrap().superset = Some((sk.clone(), Arc::new(partial_superset)));
        let scoped_arch = req(Some("src/a.rs"), Some(&arch), None, None);
        let scoped_arch_lookup = CacheLookup {
            db: None,
            key: "",
            superset_k: Some(&sk),
            req_categories: &arch,
            full_superset: false,
        };
        assert!(
            partial_cache
                .try_slice_superset(&conn, &sk, &scoped_arch, &scoped_arch_lookup)
                .unwrap()
                .is_none(),
            "scoped arch request must not slice a superset carrying a matching arch partial_rules note"
        );
        let scoped_syntax = req(Some("src/a.rs"), Some(&syntax), None, None);
        let scoped_syntax_lookup = CacheLookup {
            db: None,
            key: "",
            superset_k: Some(&sk),
            req_categories: &syntax,
            full_superset: false,
        };
        let sliced_syntax = partial_cache
            .try_slice_superset(&conn, &sk, &scoped_syntax, &scoped_syntax_lookup)
            .unwrap()
            .expect("unrelated syntax category may still slice");
        assert!(sliced_syntax.partial_rules.is_empty());
    }
}
