//! The single registry of built-in rule evaluators.
//!
//! Every [`BuiltinRuleId`] maps to exactly one [`Evaluator`] (the match in [`evaluator`] is exhaustive). Live lint
//! and `acdd lint eval` run built-in rules only through [`run`]: a disabled rule is never evaluated, and each finding
//! takes its rule's resolved `severity` and `invariant`, except a rule-specific escalation, which keeps its severity.

use super::docs_lint::{self, DocIntegrityFinding};
use super::duplicates::LintDiffContext;
use super::hygiene::baseline_source::BaselineSource;
use super::types::{ArchSourceProvider, LintIndexData, LintViolation};
use super::{design_depth, duplicates, heuristics, hygiene, syntax};
use acdd_core::lint::{ArchitectureConfig, BuiltinRuleId};
use anyhow::Result;
use rusqlite::Connection;
use std::collections::HashSet;
use std::path::Path;

/// Document and rule-loading findings of one run, reported by the `docs.*` rules.
pub(super) struct DocInputs<'a> {
    pub(super) findings: &'a [DocIntegrityFinding],
    pub(super) covered: &'a HashSet<(String, usize, String)>,
    pub(super) rule_loading: &'a [LintViolation],
}

/// Everything an evaluator may read: indexed facts, sources, and the revision ratchet rules compare against.
pub(super) struct Cx<'a> {
    pub(super) conn: &'a Connection,
    pub(super) index: &'a mut LintIndexData,
    pub(super) arch: &'a ArchitectureConfig,
    pub(super) sources: ArchSourceProvider<'a>,
    pub(super) diff: Option<&'a LintDiffContext<'a>>,
    pub(super) baseline: BaselineSource<'a>,
    pub(super) docs: DocInputs<'a>,
    /// Diff-scope reuse hints collected by the duplicates evaluator.
    pub(super) reuse_hints: Vec<String>,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Evaluator {
    Parse,
    FactBudget,
    TypeHomonym,
    FileProdLines,
    CognitiveComplexity,
    WeakenedAssertions,
    Tangle,
    ShallowModule,
    WideDirectory,
    FieldLeak,
    PassThrough,
    TestOnlyParam,
    Duplicates,
    TextClassifier,
    ErrorTextMatch,
    ClassifierOverlap,
    LanguageHardcode,
    DeadTails,
    Cycles,
    DocFindings,
    RuleLoading,
}

/// The evaluator of `id`; a rule family sharing one pass maps all its rules to one evaluator.
fn evaluator(id: BuiltinRuleId) -> Evaluator {
    use BuiltinRuleId as R;
    use Evaluator as E;
    match id {
        R::SyntaxParse => E::Parse,
        R::SyntaxFactBudgetExceeded => E::FactBudget,
        R::SyntaxIntraCrateTypeHomonym => E::TypeHomonym,
        R::SyntaxFileProdLinesExceeded => E::FileProdLines,
        R::SyntaxCognitiveComplexityExceeded => E::CognitiveComplexity,
        R::SyntaxWeakenedAssertion => E::WeakenedAssertions,
        R::DesignDepthTangle => E::Tangle,
        R::DesignDepthShallowModule => E::ShallowModule,
        R::DesignDepthWideDirectory => E::WideDirectory,
        R::DesignDepthFieldLeak => E::FieldLeak,
        R::DesignDepthPassThrough => E::PassThrough,
        R::DesignDepthTestOnlyParam => E::TestOnlyParam,
        R::DuplicatesExact | R::DuplicatesBlock | R::DuplicatesSimilar | R::DuplicatesReuseHint => {
            E::Duplicates
        }
        R::SyntaxTextClassifier => E::TextClassifier,
        R::SyntaxErrorTextMatch => E::ErrorTextMatch,
        R::DuplicatesClassifierOverlap => E::ClassifierOverlap,
        R::ArchLanguageHardcode => E::LanguageHardcode,
        R::DeadTailsUnreachable
        | R::DeadTailsPhantomTested
        | R::DeadTailsDanglingCall
        | R::DeadTailsUnusedPublicApi => E::DeadTails,
        R::CyclesScc => E::Cycles,
        R::DocsStoredError
        | R::DocsBrokenSymbolClaim
        | R::DocsStaleSymbolRange
        | R::DocsDuplicateInvariant
        | R::DocsOrphanInvariant => E::DocFindings,
        R::DocsInvalidArchRule | R::DocsDuplicateRuleId | R::DocsUnusedArchZone => E::RuleLoading,
    }
}

/// Whether `id` reports the shared document findings pass.
pub(super) fn shares_document_findings(id: BuiltinRuleId) -> bool {
    evaluator(id) == Evaluator::DocFindings
}

/// Whether `id` reports the rule-loading findings.
pub(super) fn reports_rule_loading(id: BuiltinRuleId) -> bool {
    evaluator(id) == Evaluator::RuleLoading
}

impl Cx<'_> {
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
        let thresholds = duplicates::DuplicateThresholds::from_arch(self.arch);
        let reuse_hints = duplicates::collect_duplicate_violations(
            self.conn, scope, self.diff, root, hints_only, thresholds, out,
        )?;
        self.reuse_hints
            .extend(reuse_hints.into_iter().filter(|_| enabled.contains(&hint)));
        Ok(())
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
            Self::TypeHomonym => {
                let root = cx.sources.root();
                syntax::collect_type_homonym_violations(conn, cx.index, arch, root, out)
            }
            Self::FileProdLines => {
                syntax::collect_file_prod_lines_violations(conn, cx.index, arch, &cx.baseline, out)
            }
            Self::CognitiveComplexity => {
                let ratchet = if cx.diff.is_some_and(|d| d.no_baseline) {
                    BaselineSource::None
                } else {
                    cx.baseline
                };
                syntax::collect_cognitive_complexity_violations(conn, cx.index, arch, &ratchet, out)
            }
            Self::WeakenedAssertions => {
                let sources = cx.sources;
                let paths: Vec<&str> = match sources {
                    ArchSourceProvider::InMemory(files) => {
                        files.keys().map(String::as_str).collect()
                    }
                    ArchSourceProvider::Disk(_) => cx
                        .diff
                        .map_or(&[][..], |d| d.diff_paths)
                        .iter()
                        .map(String::as_str)
                        .collect(),
                };
                let current = |rel: &str| match sources {
                    ArchSourceProvider::InMemory(files) => files.get(rel).cloned(),
                    ArchSourceProvider::Disk(root) => {
                        acdd_core::fs::read_confined_utf8(root?, Path::new(rel)).ok()
                    }
                };
                let weakened = hygiene::weakened_assertions::collect_weakened_assertion_violations;
                weakened(cx.index, &paths, &cx.baseline, current, out);
                Ok(())
            }
            Self::Tangle => design_depth::tangle(conn, cx.index, arch, out),
            Self::ShallowModule => design_depth::shallow_module(conn, cx.index, arch, out),
            Self::WideDirectory => {
                design_depth::wide_directory(conn, cx.index, arch, out);
                Ok(())
            }
            Self::FieldLeak => design_depth::field_leak(conn, cx.index, arch, out),
            Self::PassThrough => design_depth::pass_through(conn, cx.index, arch, out),
            Self::TestOnlyParam => {
                design_depth::test_only_param(conn, cx.index, arch, cx.sources, out)
            }
            Self::Duplicates => cx.collect_duplicates(enabled, out),
            Self::TextClassifier => heuristics::collect_text_classifiers(conn, cx.index, arch, out),
            Self::ErrorTextMatch => {
                heuristics::collect_error_text_matches(conn, cx.index, arch, out)
            }
            Self::ClassifierOverlap => {
                heuristics::collect_classifier_overlaps(conn, cx.index, arch, out)
            }
            Self::LanguageHardcode => {
                heuristics::collect_language_hardcode(conn, cx.index, arch, cx.sources, out)
            }
            Self::DeadTails => {
                let deferred = cx.diff.map_or(&[][..], |d| d.deferred_public_seams);
                let (root, scope) = (cx.sources.root(), &cx.index.scope);
                let public_api = enabled.contains(&BuiltinRuleId::DeadTailsUnusedPublicApi);
                hygiene::dead_tails::collect_dead_tails_violations(
                    conn, scope, root, public_api, deferred, out,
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

/// Runs the evaluators of the enabled rules among `ids`, each evaluator once, into `out`: a family pass runs when any
/// of its requested members is enabled and keeps only the findings of those members.
pub(super) fn run(
    cx: &mut Cx<'_>,
    ids: impl IntoIterator<Item = BuiltinRuleId>,
    out: &mut Vec<LintViolation>,
) -> Result<()> {
    let enabled: Vec<BuiltinRuleId> = ids
        .into_iter()
        .filter(|&id| cx.arch.settings.rule(id).enabled())
        .collect();
    let mut ran: Vec<Evaluator> = Vec::new();
    for &id in &enabled {
        let evaluator = evaluator(id);
        if ran.contains(&evaluator) {
            continue;
        }
        ran.push(evaluator);
        let family: Vec<BuiltinRuleId> = (enabled.iter().copied())
            .filter(|&other| self::evaluator(other) == evaluator)
            .collect();
        let start = out.len();
        evaluator.run(cx, &family, out)?;
        let found: Vec<LintViolation> = out.drain(start..).collect();
        let member = |v: &LintViolation| v.rule_id.parse().map_or(true, |id| family.contains(&id));
        out.extend(
            (found.into_iter().filter(member)).filter_map(|v| v.with_rule_settings(cx.arch)),
        );
    }
    Ok(())
}
