//! The single registry of built-in rule evaluators.
//!
//! Every [`BuiltinRuleId`] maps to exactly one [`Evaluator`] (the match in [`evaluator`] is exhaustive). Live lint
//! and `acdd lint eval` run built-in rules only through [`run`]: a disabled rule is never evaluated, and each finding
//! takes its rule's resolved `severity` and `invariant`, except a rule-specific escalation, which keeps its severity.

use super::docs::{self as docs_lint, DocIntegrityFinding};
use super::hygiene::baseline_source::BaselineSource;
use super::hygiene::parallel_helpers as duplicates;
use super::types::LintDiffContext;
use super::types::{ArchSourceProvider, LintIndexData, LintViolation};
use super::{arch as arch_rules, design_depth, hygiene, syntax};
use crate::lint_contract::{ArchitectureConfig, BuiltinRuleId};
use crate::store::facade::codemap_handle::IndexError;
use crate::store::lattice::{view::BudgetCheck, LintLattice, OwnedSqliteLattice};
use crate::store::paging::ActiveBudget;
use anyhow::Result;
use std::collections::HashSet;
use std::path::Path;
use std::thread::{Scope, ScopedJoinHandle};

/// Document and rule-loading findings of one run, reported by the `docs.*` rules.
pub(crate) struct DocInputs<'a> {
    pub(crate) findings: &'a [DocIntegrityFinding],
    pub(crate) covered: &'a HashSet<(String, usize, String)>,
    pub(crate) rule_loading: &'a [LintViolation],
}

/// Everything an evaluator may read: indexed facts, sources, and the revision ratchet rules compare against.
pub(crate) struct Cx<'a> {
    pub(crate) conn: &'a dyn LintLattice,
    pub(crate) index: &'a mut LintIndexData,
    pub(crate) arch: &'a ArchitectureConfig,
    pub(crate) sources: ArchSourceProvider<'a>,
    pub(crate) diff: Option<&'a LintDiffContext<'a>>,
    pub(crate) baseline: BaselineSource<'a>,
    pub(crate) docs: DocInputs<'a>,
    /// Diff-scope reuse hints collected by the duplicates evaluator.
    pub(crate) reuse_hints: Vec<String>,
    /// Rules that ran with partial coverage (reported separately from skipped rules).
    pub(crate) partial: Vec<super::SkippedRule>,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum Evaluator {
    Parse,
    FactBudget,
    TypeHomonym,
    FileProdLines,
    TestLines,
    CognitiveComplexity,
    DiffIntegrity,
    ProductionPaths,
    StubAndEquality,
    ErrorHandling,
    TestStrength,
    Tangle,
    ShallowModule,
    WideDirectory,
    FieldLeak,
    PassThrough,
    TestOnlyParam,
    ExtractedStateCarrier,
    UnresolvedImports,
    PerfNoIoInLoop,
    ParallelHelpers,
    SignatureHomonym,
    Duplicates,
    DeadTails,
    Cycles,
    DocFindings,
    RuleLoading,
}

/// The evaluator of `id`; a rule family sharing one pass maps all its rules to one evaluator.
pub(crate) fn evaluator(id: BuiltinRuleId) -> Evaluator {
    use BuiltinRuleId as R;
    use Evaluator as E;
    match id {
        R::SyntaxParse | R::SyntaxParseGap => E::Parse,
        R::SyntaxFactBudgetExceeded => E::FactBudget,
        R::SyntaxIntraCrateTypeHomonym => E::TypeHomonym,
        R::SyntaxFileProdLinesExceeded => E::FileProdLines,
        R::SyntaxTestFileLinesExceeded | R::SyntaxTestFunctionLinesExceeded => E::TestLines,
        R::SyntaxCognitiveComplexityExceeded => E::CognitiveComplexity,
        R::SyntaxWeakenedAssertion | R::SyntaxSuppressionGrowth => E::DiffIntegrity,
        R::SyntaxSpecialCase | R::SyntaxTestWithoutProductionPath => E::ProductionPaths,
        R::SyntaxReachableStub | R::SyntaxAlwaysTrueEquality => E::StubAndEquality,
        R::SyntaxSwallowedError => E::ErrorHandling,
        R::SyntaxTestStrength => E::TestStrength,
        R::DesignDepthTangle => E::Tangle,
        R::DesignDepthShallowModule => E::ShallowModule,
        R::DesignDepthWideDirectory => E::WideDirectory,
        R::DesignDepthFieldLeak => E::FieldLeak,
        R::DesignDepthPassThrough => E::PassThrough,
        R::DesignDepthOverWideVisibility => E::DeadTails,
        R::DesignDepthTestOnlyParam => E::TestOnlyParam,
        R::DesignDepthExtractedStateCarrier => E::ExtractedStateCarrier,
        R::UnresolvedImport => E::UnresolvedImports,
        R::PerfNoIoInLoop => E::PerfNoIoInLoop,
        R::DuplicatesParallelHelper => E::ParallelHelpers,
        R::DuplicatesSignatureHomonym => E::SignatureHomonym,
        R::DuplicatesExact | R::DuplicatesBlock | R::DuplicatesSimilar | R::DuplicatesReuseHint => {
            E::Duplicates
        }
        R::DeadTailsUnreachable
        | R::DeadTailsPhantomTested
        | R::DeadTailsDanglingCall
        | R::DeadTailsUnusedPublicApi => E::DeadTails,
        R::CyclesScc => E::Cycles,
        R::DocsStoredError
        | R::DocsBrokenSymbolClaim
        | R::DocsStaleSymbolRange
        | R::DocsDuplicateInvariant
        | R::DocsOrphanInvariant
        | R::DocsInvariantWithoutTestReach => E::DocFindings,
        R::DocsInvalidArchRule | R::DocsDuplicateRuleId | R::DocsUnusedArchZone => E::RuleLoading,
    }
}

impl Cx<'_> {
    /// Runs the loop-I/O evaluator, recording its unknown-loop-context call sites as partial coverage.
    fn collect_perf_io(&mut self, out: &mut Vec<LintViolation>) -> Result<()> {
        let unresolved =
            arch_rules::collect_perf_io_violations(self.conn, self.index, self.arch, out)?;
        if !unresolved.is_empty() {
            const MAX_SAMPLES: usize = 5;
            let samples: Vec<String> = unresolved
                .iter()
                .take(MAX_SAMPLES)
                .map(|site| format!("{}:{} ({})", site.path, site.line, site.reason))
                .collect();
            let more = unresolved.len().saturating_sub(MAX_SAMPLES);
            let suffix = if more > 0 {
                format!("; +{more} more")
            } else {
                String::new()
            };
            self.partial.push(super::SkippedRule {
                rule_id: BuiltinRuleId::PerfNoIoInLoop.as_str().parse()?,
                reason: format!(
                    "partial coverage: {} call site(s) reaching an I/O sink have an unknown loop context: {}{}",
                    unresolved.len(),
                    samples.join(", "),
                    suffix
                ),
            });
        }
        Ok(())
    }

    /// Records partial-coverage notes for the given rule IDs.
    fn record_partial(&mut self, rules: &[BuiltinRuleId], reason: &str) {
        for &id in rules {
            self.partial.push(super::SkippedRule {
                rule_id: LintViolation::static_rule_id(id.as_str()),
                reason: reason.to_owned(),
            });
        }
    }

    /// The partial-coverage notes recorded so far, leaving none behind.
    fn take_partial(&mut self) -> Vec<super::SkippedRule> {
        std::mem::take(&mut self.partial)
    }

    fn take_reuse_hints(&mut self) -> Vec<String> {
        std::mem::take(&mut self.reuse_hints)
    }

    /// Runs the duplicates evaluator (only reuse hints when no clone rule runs), keeping the diff-scope reuse hints
    /// it reports when `duplicates.reuse_hint` runs.
    fn collect_duplicates(
        &mut self,
        enabled: &[BuiltinRuleId],
        out: &mut Vec<LintViolation>,
    ) -> Result<()> {
        let hint = BuiltinRuleId::DuplicatesReuseHint;
        let hints_only = enabled.iter().all(|&id| id == hint);
        let scope = &self.index.scope;
        let root = self.sources.root();
        let thresholds = duplicates::duplicate_thresholds(self.arch);
        let registry = self.index.dependency_registry(self.conn);
        let reuse_hints = duplicates::collect_duplicate_violations(
            self.conn,
            scope,
            self.diff,
            root,
            hints_only,
            (thresholds, registry),
            out,
        )?;
        self.reuse_hints
            .extend(reuse_hints.into_iter().filter(|_| enabled.contains(&hint)));
        Ok(())
    }
}

fn diff_paths<'a>(
    sources: ArchSourceProvider<'a>,
    diff: Option<&'a LintDiffContext<'a>>,
) -> Vec<&'a str> {
    match sources {
        #[cfg(any(test, feature = "test-support"))]
        ArchSourceProvider::InMemory(files) => files.keys().map(String::as_str).collect(),
        ArchSourceProvider::Disk(_) => diff
            .map_or(&[][..], |d| d.diff_paths)
            .iter()
            .map(String::as_str)
            .collect(),
    }
}

struct DiffSources<'a, 'p> {
    sources: ArchSourceProvider<'a>,
    staged: Option<std::collections::HashMap<&'p str, Result<Option<String>, ()>>>,
}

impl<'a, 'p> DiffSources<'a, 'p> {
    fn new(sources: ArchSourceProvider<'a>, is_staged: bool, paths: &[&'p str]) -> Self {
        let staged = sources
            .root()
            .filter(|_| is_staged)
            .map(|root| super::types::read_staged_blobs(root, paths));
        Self { sources, staged }
    }

    fn read(&self, rel: &str) -> Result<Option<String>, ()> {
        match self.sources {
            #[cfg(any(test, feature = "test-support"))]
            ArchSourceProvider::InMemory(files) => Ok(files.get(rel).cloned()),
            ArchSourceProvider::Disk(_) if self.staged.is_some() => self
                .staged
                .as_ref()
                .and_then(|map| map.get(rel).cloned())
                .unwrap_or(Err(())),
            ArchSourceProvider::Disk(root) => Ok(root.and_then(|r| {
                // allow-discard: deleted/unreadable file yields None
                acdd_core::fs::confined_io::read_confined_utf8(r, Path::new(rel)).ok()
            })),
        }
    }
}

impl Evaluator {
    /// Runs the shared pass of its family once for the `enabled` rules; the caller drops other members' findings.
    fn run(
        self,
        cx: &mut Cx<'_>,
        enabled: &[BuiltinRuleId],
        out: &mut Vec<LintViolation>,
    ) -> Result<()> {
        let (conn, arch) = (cx.conn, cx.arch);
        match self {
            Self::Parse => syntax::collect_parse_violations(conn, &cx.index.scope, out),
            Self::FactBudget => syntax::collect_fact_budget_violations(conn, cx.index, arch, out),
            Self::TypeHomonym => syntax::collect_type_homonym_violations(conn, cx.index, arch, out),
            Self::FileProdLines => {
                syntax::collect_file_prod_lines_violations(conn, cx.index, arch, &cx.baseline, out)
            }
            Self::TestLines => syntax::collect_test_lines_violations(
                conn, cx.index, arch, cx.sources, enabled, out,
            ),
            Self::CognitiveComplexity => {
                let ratchet = if cx.diff.is_some_and(|d| d.no_baseline) {
                    BaselineSource::None
                } else {
                    cx.baseline
                };
                syntax::collect_cognitive_complexity_violations(conn, cx.index, arch, &ratchet, out)
            }
            Self::DiffIntegrity => {
                if cx.baseline.unavailable(cx.diff).is_some() {
                    return Ok(());
                }
                let paths = diff_paths(cx.sources, cx.diff);
                let current =
                    DiffSources::new(cx.sources, cx.diff.is_some_and(|d| d.staged), &paths);
                hygiene::integrity_rules::collect_integrity_violations(
                    conn,
                    cx.index,
                    &paths,
                    ((&cx.baseline, |rel| current.read(rel)), enabled),
                    out,
                )
            }
            Self::ProductionPaths => hygiene::production_paths::collect_production_path_violations(
                conn,
                cx.index,
                arch,
                (&cx.sources, cx.diff.is_some_and(|d| d.staged), enabled),
                out,
            ),
            Self::StubAndEquality => {
                hygiene::stub_and_equality::collect_stub_and_equality_violations(
                    conn, cx.index, enabled, out,
                )
            }
            Self::ErrorHandling => {
                hygiene::error_handling::collect_error_handling_violations(conn, cx.index, out)
            }
            Self::TestStrength => {
                hygiene::test_strength::collect_test_strength_violations(conn, cx.index, out)
            }
            Self::Tangle => design_depth::tangle(conn, cx.index, arch, out),
            Self::ShallowModule => design_depth::shallow_module(conn, cx.index, arch, out),
            Self::WideDirectory => {
                design_depth::wide_directory(conn, cx.index, arch, out)?;
                Ok(())
            }
            Self::FieldLeak => design_depth::field_leak(conn, cx.index, arch, out),
            Self::PassThrough => design_depth::pass_through(conn, cx.index, arch, out),
            Self::TestOnlyParam => design_depth::test_only_param(conn, cx.index, arch, out),
            Self::ExtractedStateCarrier => {
                if cx.baseline.unavailable(cx.diff).is_some() {
                    return Ok(());
                }
                let paths = diff_paths(cx.sources, cx.diff);
                let current =
                    DiffSources::new(cx.sources, cx.diff.is_some_and(|d| d.staged), &paths);
                if let Some(revs) =
                    hygiene::revision_scopes::Revisions::load(&cx.baseline, &paths, |rel| {
                        current.read(rel)
                    })
                {
                    design_depth::extracted_state_carrier(cx.index, &revs, arch, out);
                }
                Ok(())
            }
            Self::PerfNoIoInLoop => cx.collect_perf_io(out),
            Self::UnresolvedImports => {
                hygiene::unresolved_imports::collect_unresolved_import_violations(
                    conn, cx.index, arch, out,
                )
            }
            Self::ParallelHelpers => hygiene::parallel_helpers::collect_parallel_helper_violations(
                conn, cx.index, cx.diff, arch, out,
            ),
            Self::SignatureHomonym => {
                duplicates::collect_signature_homonym_violations(conn, cx.index, arch, out)
            }
            Self::Duplicates => cx.collect_duplicates(enabled, out),
            Self::DeadTails => {
                let deferred = cx.diff.map_or(&[][..], |d| d.deferred_public_seams);
                let on = |id| enabled.contains(&id);
                let rules = hygiene::unused_public_api::SurfaceRules {
                    unused_public_api: on(BuiltinRuleId::DeadTailsUnusedPublicApi),
                    over_wide_visibility: on(BuiltinRuleId::DesignDepthOverWideVisibility),
                };
                let surface =
                    (rules.unused_public_api || rules.over_wide_visibility).then_some(rules);
                hygiene::dead_tails::collect_dead_tails_violations(
                    conn, cx.index, surface, deferred, out,
                )
            }
            Self::Cycles => hygiene::cycles::collect_cycle_violations(conn, &cx.index.scope, out),
            Self::DocFindings => {
                docs_lint::evaluate_docs_lint(cx.docs.findings, cx.docs.covered, out);
                Ok(())
            }
            Self::RuleLoading => {
                let scope = &cx.index.scope;
                let loading = cx.docs.rule_loading.iter();
                out.extend(loading.filter(|v| scope.in_scope(&v.path)).cloned());
                Ok(())
            }
        }
    }
}

/// Independent groups of passes: a worker lane reads only its own connection and index facts, so lanes run in
/// parallel; `Main` passes read the document findings the arch rules mark covered.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum Lane {
    Main,
    Index,
    DeadTails,
    Graph,
}

/// One family pass and the enabled members it reports.
pub(crate) struct Pass {
    evaluator: Evaluator,
    family: Vec<BuiltinRuleId>,
}

impl Pass {
    pub(crate) fn lane(&self) -> Lane {
        use Evaluator as E;
        match self.evaluator {
            E::DocFindings | E::RuleLoading => Lane::Main,
            E::DeadTails => Lane::DeadTails,
            E::Parse | E::Duplicates | E::Cycles => Lane::Graph,
            _ => Lane::Index,
        }
    }

    /// Runs the shared pass once and keeps only its members' findings, with their rule settings.
    pub(crate) fn run(&self, cx: &mut Cx<'_>) -> Result<Vec<LintViolation>> {
        let mut found = Vec::new();
        self.evaluator.run(cx, &self.family, &mut found)?;
        let member = |v: &LintViolation| {
            (v.rule_id.as_str().parse()).map_or(true, |id| self.family.contains(&id))
        };
        let found = found.into_iter().filter(member);
        Ok(found
            .filter_map(|v| v.with_rule_settings(cx.arch))
            .collect())
    }
}

/// The family passes of the enabled rules among `ids` in evaluation order, each evaluator once: a family pass runs
/// when any of its requested members is enabled.
pub(crate) fn plan(
    arch: &ArchitectureConfig,
    ids: impl IntoIterator<Item = BuiltinRuleId>,
) -> Vec<Pass> {
    let enabled: Vec<BuiltinRuleId> = (ids.into_iter())
        .filter(|&id| arch.settings.rule(id).enabled())
        .collect();
    let mut passes: Vec<Pass> = Vec::new();
    for &id in &enabled {
        let evaluator = evaluator(id);
        if passes.iter().any(|p| p.evaluator == evaluator) {
            continue;
        }
        let family = (enabled.iter().copied())
            .filter(|&other| self::evaluator(other) == evaluator)
            .collect();
        passes.push(Pass { evaluator, family });
    }
    passes
}

/// Runs one pass inside a per-rule budget slice, degrading only that family into `cx.partial`
/// when the slice expires while the outer `WorkspaceScan` budget remains active.
fn run_pass_with_slice(
    pass: &Pass,
    cx: &mut Cx<'_>,
    outer_budget: &BudgetCheck<'_>,
    slice: std::time::Duration,
) -> Result<Vec<LintViolation>> {
    outer_budget()?;
    let mut pass_expired = false;
    let mut run_res = None;
    let res = cx.conn.with_budget_duration(slice, &mut |pass_budget| {
        let r = pass.run(cx);
        if r.is_err() && pass_budget().is_err() {
            pass_expired = true;
        }
        run_res = Some(r);
        Ok(())
    });
    match run_res.unwrap_or(res.map(|()| Vec::new())) {
        Ok(found) => Ok(found),
        Err(err)
            if crate::store::is_interrupted_err(&err) && pass_expired && outer_budget().is_ok() =>
        {
            let reason = format!(
                "per-rule pass budget ({}) exceeded; remaining rules continued",
                acdd_core::contracts::limits::format_budget_duration(slice)
            );
            cx.record_partial(&pass.family, &reason);
            Ok(Vec::new())
        }
        Err(err) => Err(err),
    }
}

/// Runs the passes of the enabled rules among `ids` in sequence into `out`.
#[cfg(any(test, feature = "test-support"))]
pub(crate) fn run(
    cx: &mut Cx<'_>,
    ids: impl IntoIterator<Item = BuiltinRuleId>,
    out: &mut Vec<LintViolation>,
) -> Result<()> {
    let slice = acdd_core::contracts::limits::lint::PER_RULE_PASS_BUDGET;
    let conn = cx.conn;
    let planned = plan(cx.arch, ids);
    conn.with_budget(
        acdd_core::contracts::limits::QueryBudgetClass::WorkspaceScan,
        &mut |outer| {
            for pass in &planned {
                out.extend(run_pass_with_slice(pass, cx, outer, slice)?);
            }
            Ok(())
        },
    )
}

// Parallel rule lanes: independent family passes run on their own read-only connections to the index file, pinned
// to the generation of the caller's snapshot, and their findings merge in sequential pass order.

const WORKER_LANES: [Lane; 3] = [Lane::Index, Lane::DeadTails, Lane::Graph];

/// The findings of a lane's passes by plan position, and its duplicates reuse hints.
type LaneOutput = (
    Vec<(usize, Vec<LintViolation>)>,
    Vec<String>,
    Vec<super::SkippedRule>,
);

/// Every pass's findings in plan order, and the worker lanes' reuse hints.
pub(crate) type LaneOutputs = (Vec<LintViolation>, Vec<String>, Vec<super::SkippedRule>);

/// Worker lanes running on scoped threads; `None` output means the lane did not run.
pub(crate) type Workers<'scope> = Vec<ScopedJoinHandle<'scope, Result<Option<LaneOutput>>>>;

/// The read-only inputs every lane shares.
#[derive(Clone, Copy)]
pub(crate) struct LaneInputs<'a> {
    pub(crate) arch: &'a ArchitectureConfig,
    pub(crate) sources: ArchSourceProvider<'a>,
    pub(crate) diff: Option<&'a LintDiffContext<'a>>,
    pub(crate) baseline: BaselineSource<'a>,
}

impl<'a> LaneInputs<'a> {
    pub(crate) fn cx<'c>(
        self,
        conn: &'c dyn LintLattice,
        index: &'c mut LintIndexData,
        docs: DocInputs<'c>,
    ) -> Cx<'c>
    where
        'a: 'c,
    {
        Cx {
            conn,
            index,
            arch: self.arch,
            sources: self.sources,
            diff: self.diff,
            baseline: self.baseline,
            docs,
            reuse_hints: Vec::new(),
            partial: Vec::new(),
        }
    }
}

/// Spawns every worker lane that has passes, each on a fork of `index`; none for an in-memory database.
pub(crate) fn spawn<'scope, 'env>(
    scope: &'scope Scope<'scope, 'env>,
    conn: &dyn LintLattice,
    index: &LintIndexData,
    inputs: LaneInputs<'env>,
    passes: &'env [Pass],
    generation: &'env str,
) -> Workers<'scope> {
    let Some(db) = conn.lint_db_path() else {
        return Vec::new();
    };
    let parent_budget = conn.active_budget_snapshot();
    let lanes = WORKER_LANES.iter().filter_map(|&lane| {
        let mine: Vec<(usize, &Pass)> = (passes.iter().enumerate())
            .filter(|(_, p)| p.lane() == lane)
            .collect();
        if mine.is_empty() {
            return None;
        }
        let (db, index) = (db.to_path_buf(), index.fork());
        Some(scope.spawn(move || run_lane(&db, generation, index, inputs, &mine, parent_budget)))
    });
    lanes.collect()
}

/// Joins the worker lanes and runs every pass no lane ran on `cx`, returning all findings in plan order and the
/// worker lanes' reuse hints (a pass run on `cx` reports its hints there).
pub(crate) fn finish(
    workers: Workers<'_>,
    cx: &mut Cx<'_>,
    passes: &[Pass],
) -> Result<LaneOutputs> {
    let mut by_pass: Vec<Option<Vec<LintViolation>>> = passes.iter().map(|_| None).collect();
    let mut reuse_hints = Vec::new();
    let mut partial = Vec::new();
    for worker in workers {
        let joined = worker
            .join()
            .unwrap_or_else(|panic| std::panic::resume_unwind(panic));
        if let Some((found, hints, skipped)) = joined? {
            for (at, violations) in found {
                by_pass[at] = Some(violations);
            }
            reuse_hints.extend(hints);
            partial.extend(skipped);
        }
    }
    let slice = acdd_core::contracts::limits::lint::PER_RULE_PASS_BUDGET;
    let conn = cx.conn;
    conn.with_budget(
        acdd_core::contracts::limits::QueryBudgetClass::WorkspaceScan,
        &mut |outer| {
            for (slot, pass) in by_pass.iter_mut().zip(passes) {
                if slot.is_none() {
                    *slot = Some(run_pass_with_slice(pass, cx, outer, slice)?);
                }
            }
            Ok(())
        },
    )?;
    partial.extend(cx.take_partial());
    Ok((
        by_pass.into_iter().flatten().flatten().collect(),
        reuse_hints,
        partial,
    ))
}

/// Runs `passes` on a connection pinned to `generation`; `None` when it cannot open or reads another generation.
fn run_lane(
    db: &Path,
    generation: &str,
    mut index: LintIndexData,
    inputs: LaneInputs<'_>,
    passes: &[(usize, &Pass)],
    parent_budget: Option<ActiveBudget>,
) -> Result<Option<LaneOutput>> {
    let Some(lattice) = OwnedSqliteLattice::open_pinned(db, generation) else {
        return Ok(None);
    };
    let conn: &dyn LintLattice = &lattice;
    let covered = HashSet::new();
    let docs = DocInputs {
        findings: &[],
        covered: &covered,
        rule_loading: &[],
    };
    let mut lane_out = None;
    let mut cx_opt = Some(inputs.cx(conn, &mut index, docs));
    let result = conn
        .with_budget_snapshot(
            parent_budget,
            acdd_core::contracts::limits::QueryBudgetClass::WorkspaceScan,
            &mut |outer| {
                outer()?;
                let slice = acdd_core::contracts::limits::lint::PER_RULE_PASS_BUDGET;
                let cx = cx_opt.as_mut().expect("cx");
                let mut found = Vec::with_capacity(passes.len());
                for &(at, pass) in passes {
                    found.push((at, run_pass_with_slice(pass, cx, outer, slice)?));
                    outer()?;
                }
                let partial = cx.take_partial();
                lane_out = Some((found, cx.take_reuse_hints(), partial));
                Ok(())
            },
        )
        .map(|()| lane_out.unwrap_or_default());
    result
        .map(Some)
        .map_err(|err| anyhow::Error::from(IndexError::from_anyhow(err)))
}

/// The enabled diff-scoped rules of `passes` and why each cannot compare, so a run without a baseline lists them
/// instead of reporting nothing.
pub(crate) fn skipped_rules(
    passes: &[Pass],
    baseline: &BaselineSource<'_>,
    diff: Option<&LintDiffContext<'_>>,
) -> Vec<super::SkippedRule> {
    let Some(reason) = baseline.unavailable(diff) else {
        return Vec::new();
    };
    let diff_scoped = passes.iter().filter(|p| {
        matches!(
            p.evaluator,
            Evaluator::DiffIntegrity | Evaluator::ExtractedStateCarrier
        )
    });
    let ids = diff_scoped.flat_map(|p| &p.family);
    ids.filter_map(|id| {
        Some(super::SkippedRule {
            rule_id: id.to_string().parse().ok()?,
            reason: reason.clone(),
        })
    })
    .collect()
}

/// Score axes of the enabled built-in rules of `passes`.
pub(crate) fn axes(
    passes: &[Pass],
) -> impl Iterator<Item = crate::lint_contract::ScoreAxisId> + '_ {
    passes
        .iter()
        .flat_map(|p| &p.family)
        .map(|id| id.metadata().axis)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::spectrum::lint::types::LintScope;
    use crate::store::paging::QueryBudget;
    use rusqlite::Connection;
    use std::collections::BTreeMap;
    use std::time::Duration;

    #[test]
    fn run_pass_with_slice_degrades_only_expired_slice_and_fails_closed_on_outer_budget() {
        let conn = Connection::open_in_memory().unwrap();
        crate::store::schema::initialize_code_map_schema(&conn).unwrap();
        let mut index =
            LintIndexData::load_base(&conn, LintScope::from_request(&conn, None, None).unwrap())
                .unwrap();
        let arch = ArchitectureConfig::default();
        let mem = BTreeMap::new();
        let covered = HashSet::new();
        let mut cx = Cx {
            conn: &conn,
            index: &mut index,
            arch: &arch,
            sources: ArchSourceProvider::InMemory(&mem),
            diff: None,
            baseline: BaselineSource::None,
            docs: DocInputs {
                findings: &[],
                covered: &covered,
                rule_loading: &[],
            },
            reuse_hints: Vec::new(),
            partial: Vec::new(),
        };
        let active_outer_b = QueryBudget::inherit_or(
            &conn,
            acdd_core::contracts::limits::QueryBudgetClass::WorkspaceScan,
        );
        let expired_outer_b = QueryBudget::with_duration(&conn, Duration::ZERO);
        let active_outer: &BudgetCheck<'_> = &|| active_outer_b.check();
        let expired_outer: &BudgetCheck<'_> = &|| expired_outer_b.check();
        let pass = Pass {
            evaluator: Evaluator::RuleLoading,
            family: vec![BuiltinRuleId::DocsInvalidArchRule],
        };
        assert!(
            run_pass_with_slice(&pass, &mut cx, expired_outer, Duration::from_secs(1)).is_err(),
            "expired outer budget must fail closed"
        );
        // A pass whose shared loader interrupts under an expired slice degrades into `partial`
        // without poisoning subsequent passes.
        let prod_pass = Pass {
            evaluator: Evaluator::ProductionPaths,
            family: vec![BuiltinRuleId::SyntaxTestWithoutProductionPath],
        };
        let out = run_pass_with_slice(&prod_pass, &mut cx, active_outer, Duration::ZERO);
        assert!(out.is_ok(), "slice expiry must degrade, not abort: {out:?}");
        assert!(
            cx.partial
                .iter()
                .any(|p| p.rule_id.as_str() == "syntax.test_without_production_path"),
            "degraded pass must record partial coverage (got {})",
            cx.partial.len()
        );
        // Subsequent pass with active slice still succeeds cleanly.
        let ok = run_pass_with_slice(&pass, &mut cx, active_outer, Duration::from_secs(1));
        assert!(ok.is_ok(), "subsequent pass must not be poisoned: {ok:?}");
    }
}
