//! Lint report cache, superset slicing, and persisted sidecar lookup.

mod response;

pub(crate) use response::{build_lint_response, resolve_categories};
use response::{filter_and_sort_violations, key_basis, report_key, superset_key};

use crate::lint_contract::{
    ArchRuleKind, ArchitectureConfig, BuiltinRuleId, LintCategory, LintSeverity,
};
use crate::spectrum::lint::allow;
use crate::spectrum::lint::arch;
use crate::spectrum::lint::catalog;
use crate::spectrum::lint::docs;
use crate::spectrum::lint::hygiene::baseline_source::BaselineSource;
use crate::spectrum::lint::registry;
use crate::spectrum::lint::types::{
    collect_public_surface_roots, ArchSourceProvider, LintDiffContext, LintIndexData, LintReport,
    LintRequest, LintScope, LintViolation, SkippedRule,
};
use crate::store::lattice::{view::BudgetCheck, LintLattice};
use crate::store::writer::lint_reports::{sidecar, sidecar_superset, store_at};
use acdd_core::response::QueryOptions;
use anyhow::Result;
use std::collections::HashSet;
use std::path::Path;
use std::sync::{Arc, Mutex};

/// Evaluates every requested rule once; the page window of `request` only selects the generation.
pub(super) fn evaluate_lint_uncached(
    conn: &dyn LintLattice,
    request: &LintRequest<'_>,
    diff: Option<&LintDiffContext<'_>>,
) -> Result<LintReport> {
    let mut out = None;
    conn.with_budget(
        acdd_core::contracts::limits::QueryBudgetClass::WorkspaceScan,
        &mut |budget| {
            out = Some(evaluate_lint_uncached_inner(conn, request, diff, budget)?);
            Ok(())
        },
    )?;
    out.ok_or_else(|| anyhow::anyhow!("lint report missing"))
}

fn evaluate_lint_uncached_inner(
    conn: &dyn LintLattice,
    request: &LintRequest<'_>,
    diff: Option<&LintDiffContext<'_>>,
    budget: &BudgetCheck<'_>,
) -> Result<LintReport> {
    budget()?;
    let generation = conn.generation(request.page)?;
    let scope = LintScope::from_request(conn, request.target, request.paths)?;
    let categories = resolve_categories(request.categories);
    let minimum_severity = request.minimum_severity.unwrap_or(LintSeverity::Warn);
    let arch_cfg = catalog::rules::resolve_architecture(request.architecture);
    let mut index = LintIndexData::load_base(conn, scope)?
        .with_workspace_root(request.workspace_root)
        .with_public_surface_roots(collect_public_surface_roots(&arch_cfg));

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
        docs::collect_scoped_doc_findings(conn, &index, &enforced)?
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
    budget()?;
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
        conn: &dyn LintLattice,
        request: &LintRequest<'_>,
        diff: Option<&LintDiffContext<'_>>,
        reuse: ReportReuse,
    ) -> Result<Arc<LintReport>> {
        let db_buf = (reuse != ReportReuse::Memory)
            .then(|| conn.lint_db_path())
            .flatten();
        let db = db_buf.as_deref();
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
        conn: &dyn LintLattice,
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
        conn: &dyn LintLattice,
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
        conn: &dyn LintLattice,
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
        let db_buf = conn.lint_db_path()?;
        let db = db_buf.as_path();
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

pub(crate) fn is_full_superset(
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
    conn: &dyn LintLattice,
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
