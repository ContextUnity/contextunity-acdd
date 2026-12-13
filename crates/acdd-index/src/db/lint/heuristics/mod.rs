//! Language-agnostic heuristic lint rules over persisted per-callable string-test facts.

mod examples;
mod language_hardcode;

pub(super) use language_hardcode::collect_language_hardcode;

use super::catalog::fixtures::builtin_rule;
use super::design_depth::common::push_violation;
use super::types::{ArchSourceProvider, LintIndexData, LintViolation, StringTestFact};
use acdd_core::lint::{
    ArchRuleSpec, ArchitectureConfig, BuiltinRuleId, LintCategory, ResolvedRule, RuleOption,
};
use anyhow::Result;
use rusqlite::Connection;
use std::collections::{BTreeMap, BTreeSet, HashMap};

/// Overlapping partners reported per in-scope callable; the last finding counts the unlisted rest.
const MAX_PARTNERS: usize = 8;
/// Prefix-bucket entries scored per in-scope callable, bounding candidate pairs of literals shared widely.
const MAX_CANDIDATES: usize = 256;

/// Embedded rule pack entries of the heuristic rules with their `fail` / `pass` / `skip` examples.
pub(super) fn heuristic_rules(arch: &ArchitectureConfig) -> Vec<ArchRuleSpec> {
    vec![
        builtin_rule(
            arch,
            BuiltinRuleId::SyntaxTextClassifier,
            examples::text_classifier(),
        ),
        builtin_rule(
            arch,
            BuiltinRuleId::SyntaxErrorTextMatch,
            examples::error_text_match(),
        ),
        builtin_rule(
            arch,
            BuiltinRuleId::DuplicatesClassifierOverlap,
            examples::classifier_overlap(),
        ),
        builtin_rule(
            arch,
            BuiltinRuleId::ArchLanguageHardcode,
            examples::language_hardcode(),
        ),
    ]
}

/// Runs the heuristic rules of the requested lint categories, among the explicitly requested `rule_ids` when
/// any, over facts loaded once per run; an unrequested rule reads no source and loads no facts.
pub(super) fn collect_heuristic_violations(
    conn: &Connection,
    index: &mut LintIndexData,
    arch: &ArchitectureConfig,
    categories: &[LintCategory],
    rule_ids: Option<&[String]>,
    sources: ArchSourceProvider<'_>,
    violations: &mut Vec<LintViolation>,
) -> Result<()> {
    let runs = |category: LintCategory, id: BuiltinRuleId| {
        categories.contains(&category)
            && rule_ids.is_none_or(|ids| ids.is_empty() || ids.iter().any(|r| r == id.as_str()))
    };
    if runs(LintCategory::Arch, BuiltinRuleId::ArchLanguageHardcode) {
        collect_language_hardcode(conn, index, arch, sources, violations)?;
    }
    if runs(LintCategory::Syntax, BuiltinRuleId::SyntaxTextClassifier) {
        collect_text_classifiers(conn, index, arch, violations)?;
    }
    if runs(LintCategory::Syntax, BuiltinRuleId::SyntaxErrorTextMatch) {
        collect_error_text_matches(conn, index, arch, violations)?;
    }
    if runs(
        LintCategory::Duplicates,
        BuiltinRuleId::DuplicatesClassifierOverlap,
    ) {
        collect_classifier_overlaps(conn, index, arch, violations)?;
    }
    Ok(())
}

/// The enabled rule `id`, after loading the run's string-test facts.
fn enabled_rule<'a>(
    conn: &Connection,
    index: &mut LintIndexData,
    arch: &'a ArchitectureConfig,
    id: BuiltinRuleId,
) -> Result<Option<ResolvedRule<'a>>> {
    let rule = arch.settings.rule(id);
    if !rule.enabled() {
        return Ok(None);
    }
    index.ensure_string_tests(conn)?;
    Ok(Some(rule))
}

/// Reports each in-scope callable `message` describes (`None` skips it) at the callable's location.
fn report_callables(
    (index, arch, id): (&LintIndexData, &ArchitectureConfig, BuiltinRuleId),
    violations: &mut Vec<LintViolation>,
    message: impl Fn(&StringTestFact) -> Option<String>,
) {
    let fix = arch.settings.rule(id).decl.fix;
    let facts = index.string_tests.iter().flatten();
    for fact in facts.filter(|fact| index.scope.in_scope(&fact.path)) {
        if let Some(message) = message(fact) {
            push_violation(violations, arch, id, fact.loc(), message, fix);
        }
    }
}

/// `syntax.text_classifier`: in-scope callables performing at least `min_literal_tests` string-literal tests.
pub(super) fn collect_text_classifiers(
    conn: &Connection,
    index: &mut LintIndexData,
    arch: &ArchitectureConfig,
    violations: &mut Vec<LintViolation>,
) -> Result<()> {
    let Some(rule) = enabled_rule(conn, index, arch, BuiltinRuleId::SyntaxTextClassifier)? else {
        return Ok(());
    };
    let min_tests = rule.limit(RuleOption::MinLiteralTests);
    report_callables(
        (index, arch, BuiltinRuleId::SyntaxTextClassifier),
        violations,
        |fact| {
            (fact.tests.count >= min_tests).then(|| {
                format!(
                    "callable '{}' decides through {} string-literal tests",
                    fact.qualname, fact.tests.count
                )
            })
        },
    );
    Ok(())
}

/// `syntax.error_text_match`: in-scope callables testing an error rendered as text against string literals.
pub(super) fn collect_error_text_matches(
    conn: &Connection,
    index: &mut LintIndexData,
    arch: &ArchitectureConfig,
    violations: &mut Vec<LintViolation>,
) -> Result<()> {
    if enabled_rule(conn, index, arch, BuiltinRuleId::SyntaxErrorTextMatch)?.is_some() {
        report_callables(
            (index, arch, BuiltinRuleId::SyntaxErrorTextMatch),
            violations,
            |fact| {
                (fact.tests.error_texts > 0).then(|| {
                    format!(
                        "callable '{}' branches on error text through {} string-literal tests",
                        fact.qualname, fact.tests.error_texts
                    )
                })
            },
        );
    }
    Ok(())
}

/// One distinct tested literal set, its indexed prefix of rarest literals, and the classifiers testing it.
struct LiteralSet<'a> {
    literals: BTreeSet<&'a str>,
    prefix: Vec<&'a str>,
    /// Ascending in-scope and out-of-scope members; facts are ordered by module, so each module is one run.
    members: [Vec<usize>; 2],
}

/// Distinct literal sets of workspace classifiers, each indexed only by its prefix of rarest literals.
struct LiteralIndex<'a> {
    facts: &'a [StringTestFact],
    /// Distinct set of each classifier with at least `min_tests` distinct literals.
    set_of: Vec<Option<usize>>,
    sets: Vec<LiteralSet<'a>>,
    prefixes: HashMap<&'a str, Vec<usize>>,
    /// Member modules compared while selecting partners.
    #[cfg(test)]
    inspected: std::cell::Cell<usize>,
}

impl<'a> LiteralIndex<'a> {
    /// Groups identical sets, then indexes each set by its `len - t + 1` rarest literals, where `t` is
    /// `min_percent` of `min_tests` rounded up: under this global order a pair sharing `t` literals shares one.
    fn new(
        facts: &'a [StringTestFact],
        min_tests: usize,
        min_percent: usize,
        in_scope: impl Fn(usize) -> bool,
    ) -> Self {
        debug_assert!(facts.is_sorted_by(|a, b| a.module <= b.module));
        let mut groups: BTreeMap<BTreeSet<&str>, Vec<usize>> = BTreeMap::new();
        for (i, fact) in facts.iter().enumerate() {
            let literals: BTreeSet<_> = fact.tests.tests.iter().map(|t| &*t.literal).collect();
            if literals.len() >= min_tests {
                groups.entry(literals).or_default().push(i);
            }
        }
        let mut frequency: HashMap<&str, usize> = HashMap::new();
        for literal in groups.keys().flatten() {
            *frequency.entry(literal).or_default() += 1;
        }
        let least_overlap = (min_percent * min_tests).div_ceil(100).max(1);
        let (mut set_of, mut prefixes) = (vec![None; facts.len()], HashMap::new());
        let mut sets = Vec::with_capacity(groups.len());
        for (id, (literals, group)) in groups.into_iter().enumerate() {
            let mut prefix: Vec<&str> = literals.iter().copied().collect();
            prefix.sort_by_key(|literal| (frequency[literal], *literal));
            prefix.truncate(prefix.len() + 1 - least_overlap);
            for &literal in &prefix {
                prefixes.entry(literal).or_insert_with(Vec::new).push(id);
            }
            let mut members = [Vec::new(), Vec::new()];
            for member in group {
                set_of[member] = Some(id);
                members[usize::from(!in_scope(member))].push(member);
            }
            sets.push(LiteralSet {
                literals,
                prefix,
                members,
            });
        }
        Self {
            facts,
            set_of,
            sets,
            prefixes,
            #[cfg(test)]
            inspected: std::cell::Cell::new(0),
        }
    }

    /// The first [`MAX_PARTNERS`] `(partner, shared, smaller set size)` of `probe` in another module meeting
    /// `min_percent`, highest overlap ratio first, with the count of all such partners; a pair of two in-scope
    /// callables is evaluated once, from its lower index. Only the probe's own set and the first
    /// [`MAX_CANDIDATES`] prefix-bucket entries are scored, and each set's partners are module runs found by
    /// binary search, so no set is scanned member by member.
    fn partners(&self, probe: usize, min_percent: usize) -> (Vec<(usize, usize, usize)>, usize) {
        let Some(id) = self.set_of[probe] else {
            return (Vec::new(), 0);
        };
        let set = &self.sets[id];
        let candidates: BTreeSet<usize> = set
            .prefix
            .iter()
            .flat_map(|literal| &self.prefixes[literal])
            .copied()
            .take(MAX_CANDIDATES)
            .chain([id])
            .collect();
        let module = &*self.facts[probe].module;
        let module_of = |member: &usize| {
            #[cfg(test)]
            self.inspected.set(self.inspected.get() + 1);
            &*self.facts[*member].module
        };
        let (mut partners, mut eligible) = (Vec::new(), 0);
        for other in candidates.into_iter().map(|other| &self.sets[other]) {
            let common = set.literals.intersection(&other.literals).count();
            let smaller = set.literals.len().min(other.literals.len());
            if common * 100 < min_percent * smaller {
                continue;
            }
            // In-scope members at or below the probe pair with it from their own side.
            for (members, first) in other.members.iter().zip([probe + 1, 0]) {
                let start = members.partition_point(|&member| member < first);
                let below = members.partition_point(|m| module_of(m) < module);
                let above = members.partition_point(|m| module_of(m) <= module);
                let runs = [
                    &members[start..below.max(start)],
                    &members[above.max(start)..],
                ];
                eligible += runs[0].len() + runs[1].len();
                let listed = runs.into_iter().flatten().take(MAX_PARTNERS);
                partners.extend(listed.map(|&member| (member, common, smaller)));
            }
        }
        partners.sort_by(|a, b| {
            (b.1 * a.2)
                .cmp(&(a.1 * b.2))
                .then(b.1.cmp(&a.1))
                .then(a.0.cmp(&b.0))
        });
        partners.truncate(MAX_PARTNERS);
        (partners, eligible)
    }
}

/// `duplicates.classifier_overlap`: callables in different modules with at least `min_literal_tests` distinct
/// literals whose sets share at least `min_overlap_percent` of the smaller set. Each in-scope callable is paired
/// against every workspace classifier through shared-literal buckets, so scoped lint still sees unchanged modules.
pub(super) fn collect_classifier_overlaps(
    conn: &Connection,
    index: &mut LintIndexData,
    arch: &ArchitectureConfig,
    violations: &mut Vec<LintViolation>,
) -> Result<()> {
    let Some(rule) = enabled_rule(
        conn,
        index,
        arch,
        BuiltinRuleId::DuplicatesClassifierOverlap,
    )?
    else {
        return Ok(());
    };
    let fix = rule.decl.fix;
    let facts = index.string_tests.as_deref().unwrap_or_default();
    let min_tests = rule.limit(RuleOption::MinLiteralTests);
    let min_percent = rule.limit(RuleOption::MinOverlapPercent);
    let in_scope = |i: usize| index.scope.in_scope(&facts[i].path);
    let literals = LiteralIndex::new(facts, min_tests, min_percent, in_scope);
    for probe in (0..facts.len()).filter(|&i| literals.set_of[i].is_some() && in_scope(i)) {
        let (partners, eligible) = literals.partners(probe, min_percent);
        let (first, unlisted) = (&facts[probe], eligible - partners.len());
        for (k, &(other, common, smaller)) in partners.iter().enumerate() {
            let second = &facts[other];
            let mut message = format!(
                "callables '{}' ({}:{}) and '{}' ({}:{}) test overlapping literal sets ({common} of {smaller} literals shared)",
                first.qualname, first.path, first.line, second.qualname, second.path, second.line
            );
            if unlisted > 0 && k + 1 == partners.len() {
                message.push_str(&format!(
                    "; {unlisted} more overlapping callables not listed"
                ));
            }
            push_violation(
                violations,
                arch,
                BuiltinRuleId::DuplicatesClassifierOverlap,
                first.loc(),
                message,
                fix,
            );
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests;
