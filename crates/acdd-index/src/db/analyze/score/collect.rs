//! Signal collection: lint-backed (or graph-only) findings into per-axis buckets and ranked hotspots.

use super::model::{round_to, AxisCoverage, DenominatorStats, HotspotItem};
#[cfg(not(feature = "lint"))]
use crate::db::analyze::file_domains::{cognitive_complexity_limit, file_prod_lines_limit};
use crate::{
    db::{
        analyze::{
            common::path_in_scope,
            hotspots::{pagerank_centrality, PageRankConfig},
        },
        paging::QueryBudget,
        reader::selectors::path_bounds,
        test_scope::FileRoles,
    },
    lint_config::LintConfig,
};
use acdd_core::contracts::facts::ScoreAxisId;
use acdd_core::response::QueryOptions;
use anyhow::Result;
use rusqlite::Connection;
use std::{
    collections::{BTreeMap, BTreeSet, HashMap},
    path::Path,
};

#[cfg(feature = "lint")]
use acdd_lint::{AllowStatus, BuiltinRuleId, LintCategory};

const CENTRALITY_AMPLIFIER: f64 = 100.0;
const TOP_SIGNALS_PER_HOTSPOT: usize = 5;

#[cfg(feature = "lint")]
const ALL_SCORE_CATEGORIES: &[acdd_lint::LintCategory] = &[
    acdd_lint::LintCategory::Arch,
    acdd_lint::LintCategory::Duplicates,
    acdd_lint::LintCategory::DeadTails,
    acdd_lint::LintCategory::Cycles,
    acdd_lint::LintCategory::Syntax,
    acdd_lint::LintCategory::Docs,
];

#[derive(Default)]
pub(super) struct AxisBucket {
    pub(super) raw_findings: usize,
    pub(super) weighted_penalty: f64,
    pub(super) callable_penalty: f64,
    pub(super) signals: BTreeMap<String, usize>,
    pub(super) coverage: Option<AxisCoverage>,
    pub(super) coverage_notes: BTreeSet<String>,
}

impl AxisBucket {
    pub(super) fn record(&mut self, signal: &str, penalty: f64, is_callable_scaled: bool) {
        self.raw_findings += 1;
        if is_callable_scaled {
            self.callable_penalty += penalty;
        } else {
            self.weighted_penalty += penalty;
        }
        *self.signals.entry(signal.to_owned()).or_insert(0) += 1;
    }
    pub(super) fn set_partial(&mut self, note: impl Into<String>) {
        if self.coverage != Some(AxisCoverage::Unavailable) {
            self.coverage = Some(AxisCoverage::Partial);
            self.coverage_notes.insert(note.into());
        }
    }
    pub(super) fn set_unavailable(&mut self, note: impl Into<String>) {
        self.coverage = Some(AxisCoverage::Unavailable);
        self.coverage_notes.insert(note.into());
    }
    pub(super) fn coverage_note(&self) -> Option<String> {
        (!self.coverage_notes.is_empty()).then(|| {
            self.coverage_notes
                .iter()
                .cloned()
                .collect::<Vec<_>>()
                .join("; ")
        })
    }
}

#[derive(Default)]
pub(super) struct HotspotAcc {
    finding_count: usize,
    weighted_penalty: f64,
    axes: BTreeSet<ScoreAxisId>,
    signals: BTreeSet<String>,
}

#[derive(Default)]
pub(super) struct ScoreCollector {
    pub(super) buckets: [AxisBucket; 7],
    pub(super) hotspots: BTreeMap<(String, Option<String>), HotspotAcc>,
}

impl ScoreCollector {
    pub(super) fn record(
        &mut self,
        axis: ScoreAxisId,
        signal: &str,
        penalty: f64,
        path: &str,
        symbol: Option<&str>,
    ) {
        let callable_scaled = axis == ScoreAxisId::ModularityCohesion
            && signal == "syntax.cognitive_complexity_exceeded";
        self.buckets[axis.index()].record(signal, penalty, callable_scaled);
        if !path.is_empty() {
            let acc = self
                .hotspots
                .entry((path.to_owned(), symbol.map(str::to_owned)))
                .or_default();
            acc.finding_count += 1;
            acc.weighted_penalty += penalty;
            acc.axes.insert(axis);
            acc.signals.insert(signal.to_owned());
        }
    }
}

pub(super) struct ScoreInputs<'a> {
    pub(super) conn: &'a Connection,
    pub(super) scope: &'a str,
    pub(super) page: &'a QueryOptions,
    pub(super) root: Option<&'a Path>,
    pub(super) lint: Option<&'a LintConfig>,
    pub(super) roles: &'a FileRoles,
    #[cfg(not(feature = "lint"))]
    pub(super) prod_ends: &'a BTreeMap<String, usize>,
    pub(super) budget: &'a QueryBudget<'a>,
}

#[cfg(feature = "lint")]
pub(super) fn collect_signals(
    inputs: &ScoreInputs<'_>,
    denoms: &mut DenominatorStats,
    collector: &mut ScoreCollector,
    partial_reasons: &mut Vec<String>,
) -> Result<()> {
    use crate::db::lint::{evaluate_lint, LintRequest};
    inputs.budget.check()?;
    let req = LintRequest {
        target: (!inputs.scope.is_empty()).then_some(inputs.scope),
        paths: None,
        categories: Some(ALL_SCORE_CATEGORIES),
        rule_ids: None,
        minimum_severity: Some(acdd_lint::LintSeverity::Warn),
        architecture: inputs.lint,
        workspace_root: inputs.root,
        page: inputs.page,
    };
    let report = evaluate_lint(inputs.conn, &req, None)?;
    denoms.record_lint(report.rules_evaluated, report.skipped_rules.len());
    for v in &report.partition(&req, None)?.visible {
        let is_test_dup =
            v.category == LintCategory::Duplicates && inputs.roles.role(&v.path).is_test();
        let axis = match v.axis {
            _ if is_test_dup => ScoreAxisId::TestSignalIsolation,
            axis => axis.unwrap_or(ScoreAxisId::AgentIntegrityErrorHygiene),
        };
        let base = match v.severity {
            acdd_lint::LintSeverity::Error => 2.0,
            acdd_lint::LintSeverity::Warn => 1.0,
        };
        let penalty = match v.duplicated_lines {
            Some(lines) if lines > 0 => {
                base * (f64::from(u32::try_from(lines).unwrap_or(u32::MAX)) / 5.0)
            }
            _ => base,
        };
        collector.record(
            axis,
            v.rule_id.as_str(),
            penalty,
            &v.path,
            v.symbol.as_deref(),
        );
    }
    for skipped in &report.skipped_rules {
        let id = skipped.rule_id.as_str();
        let note = format!("skipped rule {id}");
        partial_reasons.push(note.clone());
        let axis = id
            .parse::<BuiltinRuleId>()
            .map_or(ScoreAxisId::AgentIntegrityErrorHygiene, |rule| {
                rule.metadata().axis
            });
        collector.buckets[axis.index()].set_partial(note);
    }
    for partial in &report.partial_rules {
        let id = partial.rule_id.as_str();
        let note = format!("{id}: {}", partial.reason);
        partial_reasons.push(note.clone());
        let axis = id
            .parse::<BuiltinRuleId>()
            .map_or(ScoreAxisId::AgentIntegrityErrorHygiene, |rule| {
                rule.metadata().axis
            });
        collector.buckets[axis.index()].set_partial(note);
    }
    if inputs.lint.is_none() {
        let note = "no architecture lint config provided".to_owned();
        partial_reasons.push(note.clone());
        collector.buckets[ScoreAxisId::BoundaryDocAlignment.index()].set_partial(note);
    }
    let perf_evaluated = report.evaluated_axes.contains(&ScoreAxisId::Performance);
    if !perf_evaluated {
        let note = "no Performance rules evaluated".to_owned();
        partial_reasons.push(note.clone());
        collector.buckets[ScoreAxisId::Performance.index()].set_unavailable(note);
    }
    record_allow_debt(
        inputs.root,
        inputs.scope,
        denoms,
        collector,
        partial_reasons,
    )
}

#[cfg(feature = "lint")]
fn record_allow_debt(
    root: Option<&Path>,
    scope: &str,
    denoms: &mut DenominatorStats,
    collector: &mut ScoreCollector,
    partial_reasons: &mut Vec<String>,
) -> Result<()> {
    let Some(ws_root) = root else {
        let note = "allow.yaml override debt unavailable without workspace root".to_owned();
        partial_reasons.push(note.clone());
        collector.buckets[ScoreAxisId::BoundaryDocAlignment.index()].set_partial(note);
        return Ok(());
    };
    if let Some(allow) = crate::db::lint::allow::load_allow_file(ws_root, None)? {
        let scoped: Vec<_> = allow
            .entries
            .iter()
            .filter(|e| path_in_scope(&e.path, scope))
            .collect();
        denoms.set_allow_entries(scoped.len());
        // Documented (caller + reason) exceptions cost nothing; legacy un-scoped entries cost 0.5 each.
        for entry in scoped
            .into_iter()
            .filter(|e| e.status() == AllowStatus::SuppressedLegacy)
        {
            collector.record(
                ScoreAxisId::BoundaryDocAlignment,
                "lint.allow_override",
                0.5,
                &entry.path,
                None,
            );
        }
    }
    Ok(())
}

#[cfg(not(feature = "lint"))]
pub(super) fn collect_signals(
    inputs: &ScoreInputs<'_>,
    _denoms: &mut DenominatorStats,
    collector: &mut ScoreCollector,
    partial_reasons: &mut Vec<String>,
) -> Result<()> {
    let msg = "compiled without feature 'lint'".to_owned();
    partial_reasons.push(msg.clone());
    for axis in [
        ScoreAxisId::ApiEncapsulation,
        ScoreAxisId::AgentIntegrityErrorHygiene,
        ScoreAxisId::TestSignalIsolation,
        ScoreAxisId::BoundaryDocAlignment,
        ScoreAxisId::Performance,
    ] {
        collector.buckets[axis.index()].set_unavailable(msg.clone());
    }
    collector.buckets[ScoreAxisId::ModularityCohesion.index()]
        .set_partial("compiled without feature 'lint'; graph-only subset evaluated");
    collector.buckets[ScoreAxisId::DuplicationDeadWeight.index()]
        .set_partial("compiled without feature 'lint'; dead_tails and file duplicates evaluated");
    collect_graph_modularity(inputs, collector)?;
    collect_graph_dead_and_dups(inputs, collector)
}

#[cfg(not(feature = "lint"))]
fn collect_graph_modularity(
    inputs: &ScoreInputs<'_>,
    collector: &mut ScoreCollector,
) -> Result<()> {
    let max_lines = file_prod_lines_limit();
    for (path, end_line) in inputs.prod_ends {
        if *end_line > max_lines {
            collector.record(
                ScoreAxisId::ModularityCohesion,
                "syntax.file_prod_lines_exceeded",
                1.0,
                path,
                None,
            );
        }
    }
    let cc_limit = cognitive_complexity_limit(inputs.lint);
    let mut stmt = inputs.conn.prepare(
        "SELECT p.path, n.name, json_extract(n.details, '$.cognitive_complexity')
         FROM nodes n JOIN path_dictionary p ON p.path_id = n.path_id
         WHERE n.is_test = 0 AND n.generated = 0",
    )?;
    for row in stmt.query_map([], |r| {
        Ok((
            r.get::<_, String>(0)?,
            r.get::<_, String>(1)?,
            r.get::<_, Option<usize>>(2)?,
        ))
    })? {
        inputs.budget.check()?;
        let (path, name, cc) = row?;
        if !path_in_scope(&path, inputs.scope) || inputs.roles.role(&path).is_test() {
            continue;
        }
        if cc.is_some_and(|v| v > cc_limit) {
            collector.record(
                ScoreAxisId::ModularityCohesion,
                "syntax.cognitive_complexity_exceeded",
                1.0,
                &path,
                Some(&name),
            );
        }
    }
    let filter = (!inputs.scope.is_empty()).then_some(inputs.scope);
    for scc in crate::db::traversal::cycles::collect_cycle_components(inputs.conn, filter)? {
        if !scc.is_empty() {
            collector.record(ScoreAxisId::ModularityCohesion, "cycles.scc", 1.5, "", None);
        }
    }
    Ok(())
}

#[cfg(not(feature = "lint"))]
fn collect_graph_dead_and_dups(
    inputs: &ScoreInputs<'_>,
    collector: &mut ScoreCollector,
) -> Result<()> {
    let dead = crate::db::traversal::dead_tails::collect_dead_tails_with_root(
        inputs.conn,
        inputs.scope,
        inputs.root,
    )?;
    for (sig, list) in [
        ("dead_tails.phantom_tested", &dead.phantom_nodes),
        ("dead_tails.unreachable", &dead.dead_tail_nodes),
    ] {
        for (hash, _) in list {
            if let Some(n) = dead.nodes.get(hash) {
                collector.record(
                    ScoreAxisId::DuplicationDeadWeight,
                    sig,
                    1.0,
                    &n.path,
                    Some(&n.name),
                );
            }
        }
    }
    let (dup_groups, _) =
        crate::db::traversal::duplicates::collect_file_duplicates(inputs.conn, inputs.scope)?;
    for g in &dup_groups {
        for loc in &g.locations {
            let axis = if inputs.roles.role(loc).is_test() {
                ScoreAxisId::TestSignalIsolation
            } else {
                ScoreAxisId::DuplicationDeadWeight
            };
            collector.record(axis, "duplicates.exact", 1.0, loc, None);
        }
    }
    Ok(())
}

fn is_pagerank_degradable(err: &anyhow::Error, budget: &QueryBudget<'_>) -> bool {
    let msg = err.to_string();
    msg.contains("node budget")
        || msg.contains("edge budget")
        || (budget.check().is_ok() && crate::db::lint::is_interrupted_err(err))
}

pub(super) fn load_file_centrality(
    conn: &Connection,
    scope: &str,
    budget: &QueryBudget<'_>,
    partial_reasons: &mut Vec<String>,
) -> Result<HashMap<String, f64>> {
    let pr = match pagerank_centrality(
        conn,
        &PageRankConfig {
            budget: acdd_core::contracts::limits::QueryBudgetClass::WorkspaceScan.duration(),
            ..PageRankConfig::default()
        },
    ) {
        Ok(pr) => Some(pr),
        Err(err) if is_pagerank_degradable(&err, budget) => {
            partial_reasons.push(format!("centrality degraded to uniform weights: {err}"));
            None
        }
        Err(err) => return Err(err),
    };
    let mut by_path: HashMap<String, f64> = HashMap::new();
    let (lower, upper) = path_bounds(scope);
    let mut stmt = conn.prepare(
        "SELECT n.node_hash, p.path FROM nodes n JOIN path_dictionary p ON p.path_id = n.path_id
         WHERE n.is_test = 0 AND n.generated = 0 AND n.kind NOT IN ('document', 'invariant')
           AND (?1 = '' OR p.path = ?1 OR (p.path >= ?2 AND p.path < ?3))",
    )?;
    for row in stmt.query_map(rusqlite::params![scope, lower, upper], |r| {
        Ok((r.get::<_, i64>(0)?, r.get::<_, String>(1)?))
    })? {
        budget.check()?;
        let (hash, path) = row?;
        if path_in_scope(&path, scope) {
            if let Some(pr) = &pr {
                let score = pr.score_for(hash);
                let entry = by_path.entry(path).or_insert(0.0);
                *entry = entry.max(score);
            } else {
                by_path.entry(path).or_insert(0.0);
            }
        }
    }
    budget.check()?;
    if pr.is_none() && !by_path.is_empty() {
        let uniform = 1.0 / by_path.len() as f64;
        for val in by_path.values_mut() {
            *val = uniform;
        }
    }
    Ok(by_path)
}

pub(super) fn rank_hotspots(
    acc: BTreeMap<(String, Option<String>), HotspotAcc>,
    centrality: &HashMap<String, f64>,
    limit: usize,
) -> Vec<HotspotItem> {
    if limit == 0 {
        return Vec::new();
    }
    let mut items: Vec<HotspotItem> = acc
        .into_iter()
        .map(|((path, symbol), a)| {
            let c = centrality.get(&path).copied().unwrap_or(0.0);
            HotspotItem {
                path,
                symbol,
                centrality: round_to(c, 1_000_000.0),
                finding_count: a.finding_count,
                weighted_impact: round_to(
                    a.weighted_penalty * (1.0 + c * CENTRALITY_AMPLIFIER),
                    10_000.0,
                ),
                axes: a.axes.into_iter().collect(),
                top_signals: a
                    .signals
                    .into_iter()
                    .take(TOP_SIGNALS_PER_HOTSPOT)
                    .collect(),
            }
        })
        .collect();
    items.sort_by(|a, b| {
        b.weighted_impact
            .total_cmp(&a.weighted_impact)
            .then_with(|| a.path.cmp(&b.path))
            .then_with(|| a.symbol.cmp(&b.symbol))
    });
    items.truncate(limit);
    items
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::db::facade::codemap_handle::IndexError;
    use acdd_core::contracts::limits::QueryBudgetClass;
    use std::time::Duration;

    #[test]
    fn pagerank_degradable_matrix_respects_outer_budget() {
        let conn = Connection::open_in_memory().unwrap();
        let active = QueryBudget::inherit_or(&conn, QueryBudgetClass::WorkspaceScan);
        let expired = QueryBudget::with_duration(&conn, Duration::ZERO);
        let sqlite_intr = anyhow::Error::new(rusqlite::Error::SqliteFailure(
            rusqlite::ffi::Error::new(rusqlite::ffi::SQLITE_INTERRUPT),
            None,
        ));
        let index_intr = anyhow::Error::from(IndexError::from_anyhow(anyhow::anyhow!(
            rusqlite::Error::SqliteFailure(
                rusqlite::ffi::Error::new(rusqlite::ffi::SQLITE_INTERRUPT),
                None,
            )
        )));
        assert!(is_pagerank_degradable(
            &anyhow::anyhow!("node budget exceeded"),
            &active
        ));
        assert!(is_pagerank_degradable(
            &anyhow::anyhow!("edge budget exceeded"),
            &active
        ));
        assert!(is_pagerank_degradable(&sqlite_intr, &active));
        assert!(is_pagerank_degradable(&index_intr, &active));
        assert!(!is_pagerank_degradable(&sqlite_intr, &expired));
        assert!(!is_pagerank_degradable(&index_intr, &expired));
        assert!(!is_pagerank_degradable(
            &anyhow::anyhow!("unrelated io error"),
            &active
        ));
    }

    #[test]
    fn load_file_centrality_fails_closed_on_expired_outer_budget_with_empty_scope() {
        let conn = Connection::open_in_memory().unwrap();
        crate::db::schema::initialize_code_map_schema(&conn).unwrap();
        let expired = QueryBudget::with_duration(&conn, Duration::ZERO);
        let mut partial = Vec::new();
        let res = load_file_centrality(&conn, "nonexistent/scope", &expired, &mut partial);
        let err = res.expect_err("empty scope must not swallow expired outer budget");
        assert!(
            crate::db::lint::is_interrupted_err(&err),
            "expired outer budget must return OperationInterrupted, got: {err:#}"
        );
        assert!(
            partial.is_empty(),
            "must not degrade outer expiry: {partial:?}"
        );
    }
}
