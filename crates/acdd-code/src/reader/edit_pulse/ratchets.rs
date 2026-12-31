//! Baseline-vs-live ratchet advisories over the same typed facts, limits, and move credits as the diff-lint ratchets.

use super::types::{EditPulseFinding, LiveCodeFile, PRIORITY_REUSE_HINT, PRIORITY_WARN_RULE};
use crate::lint_contract::{ArchitectureConfig, BuiltinRuleId, RuleOption};
use crate::models::details::NodeDetailFlags;
use crate::models::tags::RatchetKind;
use crate::models::{Facts, Node};
use crate::semantic::typed_facts::TypedFacts;
use crate::spectrum::lint::syntax::{
    cognitive_score, credit_moves, is_callable, moved_key, typed_prod_max_end, CognitiveScores,
    Identity, MovedOrigin,
};
use crate::store::test_scope::{node_test_spans, public_callable_nodes};
use acdd_core::file_roles::is_test_line;
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};

/// Live production callables of `facts` outside inline test spans.
fn prod_callables<'a>(
    facts: &'a Facts,
    spans: &'a [(usize, usize)],
) -> impl Iterator<Item = &'a Node> {
    (facts.nodes.iter()).filter(|n| {
        is_callable(n.kind) && !n.is_test && !n.generated && !is_test_line(spans, false, n.line)
    })
}

/// Baseline complexity scores of the live callables (unscored: 0): exact `(path, qualname)` matches, then the lint
/// ratchet's move credits from baseline callables absent at their own identity, and the destinations of public origins.
fn baseline_scores(
    files: &[(&LiveCodeFile, Option<&TypedFacts>)],
    deleted: Vec<MovedOrigin>,
) -> (CognitiveScores, BTreeSet<Identity>) {
    let live: BTreeSet<Identity> = (files.iter())
        .flat_map(|(l, _)| {
            prod_callables(&l.typed.facts, &l.test_spans)
                .map(|n| (l.path.clone(), n.qualname.clone()))
        })
        .collect();
    let (mut scores, mut at_baseline, mut origins) =
        (CognitiveScores::new(), BTreeSet::new(), Vec::new());
    for (file, base) in files {
        let spans = base.map_or_else(Vec::new, |b| node_test_spans(&b.facts.nodes));
        for node in base.iter().flat_map(|b| prod_callables(&b.facts, &spans)) {
            let identity = (file.path.clone(), node.qualname.clone());
            let score = cognitive_score(&node.details);
            scores.insert(identity.clone(), score.unwrap_or(0));
            at_baseline.insert(identity.clone());
            if !live.contains(&identity) {
                let (name, key) = (node.name.clone(), moved_key(&identity.0, &identity.1));
                origins.push(MovedOrigin {
                    identity,
                    name,
                    key,
                    score: score.or(Some(0)),
                    public: NodeDetailFlags::from_value(&node.details).is_public,
                });
            }
        }
    }
    origins.extend(deleted.into_iter().map(|o| MovedOrigin {
        score: o.score.or(Some(0)),
        ..o
    }));
    let destinations: Vec<_> = (live.into_iter().filter(|id| !at_baseline.contains(id)))
        .map(|id| {
            let key = moved_key(&id.0, &id.1);
            (id, key)
        })
        .collect();
    // The same matching again, crediting only public origins, names the moves that keep their public surface.
    let public = (origins.iter()).map(|o| MovedOrigin {
        score: o.public.then_some(0),
        ..o.clone()
    });
    let public_moves = credit_moves(public.collect(), destinations.clone(), &BTreeMap::new());
    scores.extend(credit_moves(origins, destinations, &BTreeMap::new()));
    (scores, public_moves.into_keys().collect())
}

/// Live callables over the complexity `limit` whose score grew past their exact or moved baseline score, or that are
/// new, as `(path, line, message)`.
fn complexity_regressions<'a>(
    files: &[(&'a LiveCodeFile, Option<&TypedFacts>)],
    scores: &CognitiveScores,
    limit: usize,
) -> Vec<(&'a str, usize, String)> {
    let mut regressions = Vec::new();
    for (live, _) in files {
        for node in prod_callables(&live.typed.facts, &live.test_spans) {
            let now = cognitive_score(&node.details).unwrap_or(0);
            let name = &node.name;
            if now <= limit {
                continue;
            }
            let message = match scores.get(&(live.path.clone(), node.qualname.clone())) {
                Some(&was) if now <= was => continue,
                Some(was) => {
                    format!("`{name}` cognitive complexity {was} -> {now} (limit {limit})")
                }
                None => format!("`{name}` cognitive complexity {now} (limit {limit}, new)"),
            };
            regressions.push((live.path.as_str(), node.line, message));
        }
    }
    regressions
}

/// Ratchets of live production files against `baselines` (per readable path: source, or `None` when absent at the
/// baseline; `None` overall when the baseline is unavailable, which emits nothing) and `deleted` files' callables:
/// `new_file`, production-line growth past `max_file_prod_lines`, complexity regressions, and public callables neither
/// declared at the baseline nor moved from a public origin.
pub(super) fn push_ratchet_findings(
    arch: &ArchitectureConfig,
    (live_code, base_typed): (&[LiveCodeFile], &[Option<TypedFacts>]),
    baselines: Option<&HashMap<String, Option<String>>>,
    deleted: Vec<MovedOrigin>,
    findings: &mut Vec<EditPulseFinding>,
) {
    let Some(baselines) = baselines else {
        return;
    };
    let rule = |id| arch.settings.rule(id);
    let (lines, cc) = (
        rule(BuiltinRuleId::SyntaxFileProdLinesExceeded),
        rule(BuiltinRuleId::SyntaxCognitiveComplexityExceeded),
    );
    let line_limit = lines
        .enabled()
        .then(|| lines.count(RuleOption::MaxFileProdLines))
        .flatten();
    // An unreadable or unparseable baseline leaves the file out rather than reporting it new.
    let files: Vec<(&LiveCodeFile, Option<&TypedFacts>)> = (live_code.iter().zip(base_typed))
        .filter(|(live, _)| !live.file_is_test)
        .filter_map(|(live, base)| match (baselines.get(&live.path)?, base) {
            (None, _) => Some((live, None)),
            (Some(_), base) => Some((live, Some(base.as_ref()?))),
        })
        .collect();
    let (limit, (scores, public_moves)) = (
        cc.limit(RuleOption::MaxCognitiveComplexity),
        baseline_scores(&files, deleted),
    );
    let complexity = cc
        .enabled()
        .then(|| complexity_regressions(&files, &scores, limit));
    let mut found: Vec<_> = (complexity.into_iter().flatten())
        .map(|(path, line, message)| (RatchetKind::ComplexityRegression, path, line, message))
        .collect();
    for (live, base) in &files {
        let path = live.path.as_str();
        if base.is_none() {
            found.push((
                RatchetKind::NewFile,
                path,
                1,
                "new file absent at the baseline".into(),
            ));
        }
        let was = base.and_then(|b| typed_prod_max_end(&b.facts));
        let now = typed_prod_max_end(&live.typed.facts);
        if let (Some(limit), Some(now)) = (
            line_limit,
            now.filter(|&now| was.is_none_or(|was| now > was)),
        ) {
            let was = was.map_or_else(|| "new file".to_owned(), |was| was.to_string());
            let message = format!("production lines {was} -> {now} (limit {limit})");
            found.extend((now > limit).then_some((RatchetKind::FileGrowth, path, now, message)));
        }
        let base_spans = base.map_or_else(Vec::new, |b| node_test_spans(&b.facts.nodes));
        let moved_here = public_moves.iter().filter(|(p, _)| *p == live.path);
        let known: HashSet<&str> = (base.iter())
            .flat_map(|b| public_callable_nodes(&b.facts, false, &base_spans))
            .map(|n| n.qualname.as_str())
            .chain(moved_here.map(|(_, q)| q.as_str()))
            .collect();
        let authored = public_callable_nodes(&live.typed.facts, false, &live.test_spans);
        for node in authored.filter(|n| !n.generated && !known.contains(n.qualname.as_str())) {
            let message = format!("new public callable `{}`", node.name);
            found.push((RatchetKind::NewPublicSymbol, path, node.line, message));
        }
    }
    findings.extend(found.into_iter().map(|(kind, path, line, message)| {
        let hint = matches!(kind, RatchetKind::NewFile | RatchetKind::NewPublicSymbol);
        let priority = if hint {
            PRIORITY_REUSE_HINT
        } else {
            PRIORITY_WARN_RULE
        };
        EditPulseFinding::new(priority, kind.as_str(), path, line, message)
    }));
}
