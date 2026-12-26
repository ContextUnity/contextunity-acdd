//! `syntax.cognitive_complexity_exceeded`: callables above the complexity limit, ratcheted against the baseline and
//! crediting moved callables with their origin's score.

use super::super::design_depth::common::push_violation;
use super::super::hygiene::baseline_source::BaselineSource;
use super::super::types::{LintIndexData, LintViolation};
use super::node_scan::for_each_prod_node_with_detail_key;
use crate::models::{
    details::{NodeDetailFlags, NodeDetailKey},
    tags::NodeKind,
};
use acdd_core::contracts::facts::FileRole;
use acdd_lint::{ArchitectureConfig, BuiltinRuleId, RuleOption};
use anyhow::Result;
use rusqlite::Connection;
use serde_json::Value;
use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;

/// Indexed cognitive complexity score of a callable's details.
pub(in crate::db::lint) fn cognitive_score(details: &Value) -> Option<usize> {
    details
        .get(NodeDetailKey::COGNITIVE_COMPLEXITY)
        .and_then(Value::as_u64)
        .map(crate::models::json_usize)
}

/// Baseline cognitive-complexity scores keyed by `(path, qualname)`.
pub(in crate::db::lint) type CognitiveScores = BTreeMap<(String, String), usize>;
/// Production callable above the configured limit: `(qualname, path, line, score)`.
type OverLimitCallable = (String, String, usize, usize);

/// Calls `on_callable` with every declaration (and its cognitive-complexity score, when recorded) extracted from the baseline sources of `paths`; returns `false` when the baseline revision is unavailable.
fn for_each_baseline_callable(
    baseline: &BaselineSource<'_>,
    mut paths: Vec<&str>,
    mut on_callable: impl FnMut(&str, &crate::models::Node, Option<usize>),
) -> bool {
    paths.sort_unstable();
    paths.dedup();
    baseline.read(&paths, |path, src| {
        let Some(lang) = crate::languages::for_path(Path::new(path)) else {
            return;
        };
        let Some(Ok(typed)) = src.map(|source| crate::ast::extract_typed(path, lang.id(), source))
        else {
            return;
        };
        for node in &typed.facts.nodes {
            on_callable(path, node, cognitive_score(&node.details));
        }
    })
}

fn load_baseline_cognitive_scores(
    baseline: &BaselineSource<'_>,
    paths: Vec<&str>,
) -> (CognitiveScores, bool) {
    let mut scores = CognitiveScores::new();
    let available = for_each_baseline_callable(baseline, paths, |path, node, score| {
        if let Some(score) = score {
            scores.insert((path.to_owned(), node.qualname.clone()), score);
        }
    });
    (scores, available)
}

fn over_limit_callables(
    conn: &Connection,
    index: &LintIndexData,
    arch: &ArchitectureConfig,
) -> Result<Vec<OverLimitCallable>> {
    let mut over_limit = Vec::new();
    let rule = arch
        .settings
        .rule(BuiltinRuleId::SyntaxCognitiveComplexityExceeded);
    if !rule.enabled() {
        return Ok(over_limit);
    }
    let limit = rule.limit(RuleOption::MaxCognitiveComplexity);
    for_each_prod_node_with_detail_key(
        conn,
        index,
        NodeDetailKey::COGNITIVE_COMPLEXITY,
        |qualname, path, line, details| {
            if !index.is_lintable_source_path(path) {
                return;
            }
            let score = cognitive_score(details).unwrap_or(0);
            if score > limit {
                over_limit.push((qualname.to_owned(), path.to_owned(), line, score));
            }
        },
    )?;
    Ok(over_limit)
}

pub(in crate::db::lint) fn collect_cognitive_complexity_violations(
    conn: &Connection,
    index: &LintIndexData,
    arch: &ArchitectureConfig,
    baseline_source: &BaselineSource<'_>,
    violations: &mut Vec<LintViolation>,
) -> Result<()> {
    let cognitive = arch
        .settings
        .rule(BuiltinRuleId::SyntaxCognitiveComplexityExceeded);
    let over_limit = over_limit_callables(conn, index, arch)?;
    if over_limit.is_empty() {
        return Ok(());
    }
    let has_baseline = match *baseline_source {
        BaselineSource::None => false,
        BaselineSource::Git(root, _) => acdd_core::git::ensure_git_repo(root).is_ok(),
        BaselineSource::Files(_) => true,
    };
    let baseline = if has_baseline {
        // Only callables inside the growth-only band need baseline sources.
        let ratchet: Vec<_> = over_limit
            .iter()
            .filter(|c| {
                cognitive
                    .count(RuleOption::MaxCognitiveComplexityCeiling)
                    .is_none_or(|ceiling| c.3 <= ceiling)
            })
            .collect();
        Some(ratchet_baseline_scores(
            conn,
            index,
            baseline_source,
            &ratchet,
        )?)
    } else {
        None
    };
    report_cognitive_complexity(arch, over_limit, baseline.as_ref(), violations);
    Ok(())
}

/// Baseline scores of the ratchet callables. A callable missing at its own `(path, qualname)` inherits the score of its moved origin (see [`moved_credits`]; moved destinations are never at a baseline `(path, qualname)`, so credits never override exact scores); without one it reports as new.
fn ratchet_baseline_scores(
    conn: &Connection,
    index: &LintIndexData,
    baseline_source: &BaselineSource<'_>,
    ratchet: &[&OverLimitCallable],
) -> Result<CognitiveScores> {
    let paths = ratchet.iter().map(|c| c.1.as_str()).collect();
    let (mut scores, available) = load_baseline_cognitive_scores(baseline_source, paths);
    let missed = ratchet
        .iter()
        .any(|(qualname, path, ..)| !scores.contains_key(&(path.clone(), qualname.clone())));
    if missed && available {
        scores.extend(moved_credits(conn, index, baseline_source)?);
    }
    Ok(scores)
}

/// Language and file-relative qualified name of a moved callable.
pub(in crate::db::lint) type MovedKey = (&'static str, String);
/// Callable `(path, qualname)`.
pub(in crate::db::lint) type Identity = (String, String);
/// Production callable of a changed baseline file (scored or not, `public` per the baseline visibility flags): a moved
/// origin once it is absent from the current index.
#[derive(Clone)]
pub(in crate::db::lint) struct MovedOrigin {
    pub(in crate::db::lint) identity: Identity,
    pub(in crate::db::lint) name: String,
    pub(in crate::db::lint) key: MovedKey,
    pub(in crate::db::lint) score: Option<usize>,
    pub(in crate::db::lint) public: bool,
}

/// Baseline scores credited to moved callables, keyed by their current `(path, qualname)`.
///
/// An origin no longer exists at its baseline `(path, qualname)` anywhere in the index. Destinations are all current production callables (any score, inside or outside the lint target, tracked or not) sharing an origin's key that are not at a baseline `(path, qualname)`. A Git rename edge credits the destination in the renamed file and consumes its origin; otherwise a key credits only when exactly one origin and exactly one destination remain, so any ambiguity reports as new.
fn moved_credits(
    conn: &Connection,
    index: &LintIndexData,
    baseline_source: &BaselineSource<'_>,
) -> Result<CognitiveScores> {
    let changed = baseline_source.changed_origins();
    let (renamed_from, mut origins) =
        changed_baseline_callables(baseline_source, changed, |path| index.file_role(path));
    let names: BTreeSet<&str> = origins.iter().map(|o| o.name.as_str()).collect();
    let mut current = BTreeSet::new();
    let mut destinations = indexed_namesakes(conn, index, &names, &mut current)?;
    origins.retain(|o| !current.contains(&o.identity));
    destinations.retain(|(_, key)| origins.iter().any(|o| o.key == *key));
    let mut at_baseline = BTreeSet::new();
    let paths = destinations.iter().map(|d| d.0 .0.as_str()).collect();
    for_each_baseline_callable(baseline_source, paths, |path, node, _| {
        if is_callable(node.kind) {
            at_baseline.insert((path.to_owned(), node.qualname.clone()));
        }
    });
    destinations.retain(|(identity, _)| !at_baseline.contains(identity));
    Ok(credit_moves(origins, destinations, &renamed_from))
}

/// Credits destinations (callables at no baseline `(path, qualname)`) with the scores of their moved origins: a Git
/// rename edge (`renamed_from`: current path -> baseline path) credits and consumes its origin; otherwise a key
/// credits only when exactly one origin and exactly one destination remain, so any ambiguity reports as new.
pub(in crate::db::lint) fn credit_moves(
    mut origins: Vec<MovedOrigin>,
    mut destinations: Vec<(Identity, MovedKey)>,
    renamed_from: &BTreeMap<String, String>,
) -> CognitiveScores {
    let mut credits = CognitiveScores::new();
    destinations.retain(|(identity, key)| {
        let renamed = renamed_from.get(&identity.0);
        let found = origins
            .iter()
            .position(|o| o.key == *key && Some(&o.identity.0) == renamed);
        let Some(i) = found else {
            return true;
        };
        // An unscored origin is consumed but credits no baseline score.
        if let Some(score) = origins.swap_remove(i).score {
            credits.insert(identity.clone(), score);
        }
        false
    });
    for (identity, key) in &destinations {
        let candidates: Vec<_> = origins.iter().filter(|o| o.key == *key).collect();
        let destination_count = destinations.iter().filter(|d| d.1 == *key).count();
        if let ([origin], 1) = (&candidates[..], destination_count) {
            credits.extend(origin.score.map(|score| (identity.clone(), score)));
        }
    }
    credits
}

/// Production callables (by `role_of`) of the `changed` baseline files (`(path, renamed_to)`), and the Git rename map
/// (current path -> baseline path).
pub(in crate::db::lint) fn changed_baseline_callables(
    baseline_source: &BaselineSource<'_>,
    changed: impl IntoIterator<Item = (String, Option<String>)>,
    role_of: impl Fn(&str) -> FileRole,
) -> (BTreeMap<String, String>, Vec<MovedOrigin>) {
    let mut renamed_from = BTreeMap::new();
    let mut paths = Vec::new();
    for (path, renamed_to) in changed {
        let production = matches!(role_of(&path), FileRole::Production);
        if production && crate::languages::for_path(Path::new(&path)).is_some() {
            if let Some(to) = renamed_to {
                renamed_from.insert(to, path.clone());
            }
            paths.push(path);
        }
    }
    let mut callables = Vec::new();
    let paths = paths.iter().map(String::as_str).collect();
    for_each_baseline_callable(baseline_source, paths, |path, node, score| {
        if is_callable(node.kind) && !node.is_test && !node.generated {
            callables.push(MovedOrigin {
                identity: (path.to_owned(), node.qualname.clone()),
                name: node.name.clone(),
                key: moved_key(path, &node.qualname),
                score,
                public: NodeDetailFlags::from_value(&node.details).is_public,
            });
        }
    });
    (renamed_from, callables)
}

/// Records into `current` every indexed callable `(path, qualname)` named one of `names` (whole index, independent of the lint target and of complexity telemetry) and returns the production ones with their keys.
fn indexed_namesakes(
    conn: &Connection,
    index: &LintIndexData,
    names: &BTreeSet<&str>,
    current: &mut BTreeSet<Identity>,
) -> Result<Vec<(Identity, MovedKey)>> {
    let mut stmt = conn.prepare(
        "SELECT p.path, n.qualname, n.is_test OR n.generated, n.kind FROM nodes n
         JOIN path_dictionary p ON p.path_id = n.path_id
         WHERE n.name IN (SELECT value FROM json_each(?1))",
    )?;
    let mut rows = stmt.query([serde_json::to_string(names)?])?;
    let mut production = Vec::new();
    while let Some(row) = rows.next()? {
        if !NodeKind::parse(&row.get::<_, String>(3)?).is_some_and(is_callable) {
            continue;
        }
        let identity: Identity = (row.get(0)?, row.get(1)?);
        if !row.get::<_, bool>(2)? && matches!(index.file_role(&identity.0), FileRole::Production) {
            production.push((identity.clone(), moved_key(&identity.0, &identity.1)));
        }
        current.insert(identity);
    }
    Ok(production)
}

/// Moves only follow functions and methods; other declarations never count as origins or destinations.
pub(in crate::db::lint) fn is_callable(kind: NodeKind) -> bool {
    matches!(kind, NodeKind::Function | NodeKind::Method)
}

/// Language and file-relative qualified name: identical before and after a file rename, split, or move.
pub(in crate::db::lint) fn moved_key(path: &str, qualname: &str) -> MovedKey {
    let lang = crate::languages::for_path(Path::new(path)).map_or("", |l| l.id());
    let local = qualname
        .strip_prefix(crate::languages::module_name(path).as_str())
        .and_then(|rest| rest.strip_prefix('.'))
        .unwrap_or(qualname);
    (lang, local.to_owned())
}

/// Shared live/eval reporter: callables above the ceiling always report; callables between limit and ceiling ratchet against `baseline` when present.
fn report_cognitive_complexity(
    arch: &ArchitectureConfig,
    over_limit: Vec<OverLimitCallable>,
    baseline: Option<&CognitiveScores>,
    violations: &mut Vec<LintViolation>,
) {
    let rule = arch
        .settings
        .rule(BuiltinRuleId::SyntaxCognitiveComplexityExceeded);
    let limit = rule.limit(RuleOption::MaxCognitiveComplexity);
    let ceiling = rule.count(RuleOption::MaxCognitiveComplexityCeiling);
    for (qualname, path, line, score) in over_limit {
        let message = match baseline {
            _ if ceiling.is_some_and(|ceiling| score > ceiling) => format!(
                "callable '{qualname}' has cognitive complexity {score} (limit {limit}, ceiling {})",
                ceiling.unwrap_or(limit)
            ),
            Some(scores) => match scores.get(&(path.clone(), qualname.clone())).copied() {
                Some(base) if score <= base => continue,
                Some(base) => format!(
                    "callable '{qualname}' has cognitive complexity {score} (limit {limit}, baseline {base})"
                ),
                None => format!(
                    "callable '{qualname}' has cognitive complexity {score} (limit {limit}, new)"
                ),
            },
            None => format!("callable '{qualname}' has cognitive complexity {score} (limit {limit})"),
        };
        let finding = push_violation(
            violations,
            arch,
            BuiltinRuleId::SyntaxCognitiveComplexityExceeded,
            (path, Some(line), Some(qualname), None),
            message,
            "Decompose deeply nested control flow into cohesive domain helpers.",
        );
        finding.fix = None;
    }
}
