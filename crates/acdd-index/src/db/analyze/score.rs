//! Deterministic 7-axis Architecture Cleanliness / AI-Slop Index scoring over indexed facts.

#[cfg(not(feature = "lint"))]
use super::file_domains::{cognitive_complexity_limit, file_prod_lines_limit};
use super::{
    common::{is_symbol_kind, path_in_scope, resolve_indexed_scope},
    hotspots::{pagerank_centrality, PageRankConfig},
};
use crate::{
    db::{
        paging::{self, QueryBudget},
        reader::selectors::path_bounds,
        test_scope::{prod_max_end_by_path, FileRoles},
    },
    lint_config::LintConfig,
    models::details::NodeDetailFlags,
};
use acdd_core::response::QueryOptions;
use anyhow::Result;
use rusqlite::Connection;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::{
    collections::{BTreeMap, BTreeSet, HashMap},
    path::Path,
};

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

/// Letter grade derived from the 0–100 overall cleanliness score.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "UPPERCASE")]
pub enum ScoreGrade {
    A,
    B,
    C,
    D,
    F,
}

impl ScoreGrade {
    pub const fn from_score(score: f64) -> Self {
        if score >= 90.0 {
            Self::A
        } else if score >= 80.0 {
            Self::B
        } else if score >= 70.0 {
            Self::C
        } else if score >= 60.0 {
            Self::D
        } else {
            Self::F
        }
    }
}

/// Canonical closed set of the 7 cleanliness scoring axes.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ScoreAxisId {
    ModularityCohesion,
    ApiEncapsulation,
    DuplicationDeadWeight,
    AgentIntegrityErrorHygiene,
    TestSignalIsolation,
    BoundaryDocAlignment,
    Performance,
}

struct AxisSpec {
    label: &'static str,
    weight: f64,
    decay_k: f64,
    denom_label: &'static str,
    scale: f64,
}

const AXIS_SPECS: [AxisSpec; 7] = [
    AxisSpec {
        label: "Modularity & Cohesion",
        weight: 0.15,
        decay_k: 0.15,
        denom_label: "prod_files",
        scale: 100.0,
    },
    AxisSpec {
        label: "API & Encapsulation Depth",
        weight: 0.15,
        decay_k: 0.10,
        denom_label: "prod_public_symbols",
        scale: 100.0,
    },
    AxisSpec {
        label: "Duplication & Dead Weight",
        weight: 0.20,
        decay_k: 0.10,
        denom_label: "prod_symbols",
        scale: 100.0,
    },
    AxisSpec {
        label: "Agent Integrity & Error Hygiene",
        weight: 0.20,
        decay_k: 0.15,
        denom_label: "prod_loc",
        scale: 1000.0,
    },
    AxisSpec {
        label: "Test Signal & Isolation",
        weight: 0.10,
        decay_k: 0.10,
        denom_label: "test_callables",
        scale: 100.0,
    },
    AxisSpec {
        label: "Boundary & Doc Alignment",
        weight: 0.10,
        decay_k: 0.15,
        denom_label: "prod_and_doc_files",
        scale: 100.0,
    },
    AxisSpec {
        label: "Performance",
        weight: 0.10,
        decay_k: 0.15,
        denom_label: "prod_loc",
        scale: 1000.0,
    },
];

impl ScoreAxisId {
    pub const ALL: &'static [Self] = &[
        Self::ModularityCohesion,
        Self::ApiEncapsulation,
        Self::DuplicationDeadWeight,
        Self::AgentIntegrityErrorHygiene,
        Self::TestSignalIsolation,
        Self::BoundaryDocAlignment,
        Self::Performance,
    ];
    pub const fn index(self) -> usize {
        self as usize
    }
    fn spec(self) -> &'static AxisSpec {
        &AXIS_SPECS[self.index()]
    }
}

/// Explicit coverage status so unavailable lint-backed signals never fabricate clean scores.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AxisCoverage {
    Full,
    Partial,
    Unavailable,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct AxisScore {
    pub id: ScoreAxisId,
    pub label: String,
    pub score: f64,
    pub weight: f64,
    pub coverage: AxisCoverage,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub coverage_note: Option<String>,
    pub raw_findings: usize,
    pub denominator_label: String,
    pub denominator: usize,
    pub density: f64,
    pub signals: BTreeMap<String, usize>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct HotspotItem {
    pub path: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub symbol: Option<String>,
    pub centrality: f64,
    pub finding_count: usize,
    pub weighted_impact: f64,
    pub axes: Vec<ScoreAxisId>,
    pub top_signals: Vec<String>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct DenominatorStats {
    pub prod_files: usize,
    pub prod_loc: usize,
    pub prod_symbols: usize,
    pub prod_public_symbols: usize,
    pub prod_callables: usize,
    pub test_callables: usize,
    pub doc_files: usize,
    pub allow_entries: usize,
    pub lint_rules_evaluated: usize,
    pub lint_rules_skipped: usize,
}

impl DenominatorStats {
    #[cfg(feature = "lint")]
    fn record_lint(&mut self, evaluated: usize, skipped: usize) {
        self.lint_rules_evaluated = evaluated;
        self.lint_rules_skipped = skipped;
    }
    #[cfg(feature = "lint")]
    fn set_allow_entries(&mut self, count: usize) {
        self.allow_entries = count;
    }
    fn load_files(
        &mut self,
        conn: &Connection,
        scope: &str,
        roles: &FileRoles,
        budget: &QueryBudget<'_>,
    ) -> Result<()> {
        let (lower, upper) = path_bounds(scope);
        let mut stmt = conn.prepare(
            "SELECT path, generated FROM files
             WHERE (?1 = '' OR path = ?1 OR (path >= ?2 AND path < ?3))
             ORDER BY path",
        )?;
        for row in stmt.query_map(rusqlite::params![scope, lower, upper], |r| {
            Ok((r.get::<_, String>(0)?, r.get::<_, i64>(1)? != 0))
        })? {
            budget.check()?;
            let (path, generated) = row?;
            if !path_in_scope(&path, scope) || generated {
                continue;
            }
            let role = roles.role(&path);
            if role.is_archive() {
                continue;
            }
            if role.is_doc() {
                self.doc_files += 1;
            } else if !role.is_test() {
                self.prod_files += 1;
            }
        }
        Ok(())
    }
    fn load_nodes(
        &mut self,
        conn: &Connection,
        scope: &str,
        roles: &FileRoles,
        prod_ends: &BTreeMap<String, usize>,
        budget: &QueryBudget<'_>,
    ) -> Result<()> {
        self.prod_loc = prod_ends.values().sum();
        let (lower, upper) = path_bounds(scope);
        let mut stmt = conn.prepare(
            "SELECT p.path, n.kind, n.is_test, n.details
             FROM nodes n JOIN path_dictionary p ON p.path_id = n.path_id
             WHERE n.generated = 0
               AND (?1 = '' OR p.path = ?1 OR (p.path >= ?2 AND p.path < ?3))",
        )?;
        for row in stmt.query_map(rusqlite::params![scope, lower, upper], |r| {
            Ok((
                r.get::<_, String>(0)?,
                r.get::<_, String>(1)?,
                r.get::<_, i64>(2)? != 0,
                r.get::<_, String>(3)?,
            ))
        })? {
            budget.check()?;
            let (path, kind, is_test, details_raw) = row?;
            if !path_in_scope(&path, scope) || matches!(kind.as_str(), "document" | "invariant") {
                continue;
            }
            let role = roles.role(&path);
            if role.is_archive() || role.is_doc() {
                continue;
            }
            let is_callable = matches!(kind.as_str(), "function" | "method" | "constructor");
            if is_test || role.is_test() {
                self.test_callables += usize::from(is_callable);
                continue;
            }
            if is_symbol_kind(&kind) {
                self.prod_symbols += 1;
                self.prod_public_symbols +=
                    usize::from(NodeDetailFlags::from_json(&details_raw).is_public);
            }
            self.prod_callables += usize::from(is_callable);
        }
        Ok(())
    }
    fn denominator_for(&self, id: ScoreAxisId) -> usize {
        match id {
            ScoreAxisId::ModularityCohesion => self.prod_files,
            ScoreAxisId::ApiEncapsulation => self.prod_public_symbols,
            ScoreAxisId::DuplicationDeadWeight => self.prod_symbols,
            ScoreAxisId::AgentIntegrityErrorHygiene => self.prod_loc,
            ScoreAxisId::TestSignalIsolation => self.test_callables,
            ScoreAxisId::BoundaryDocAlignment => self.prod_files + self.doc_files,
            ScoreAxisId::Performance => self.prod_loc,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Scorecard {
    pub mode: String,
    pub generation: String,
    pub overall_score: f64,
    pub ai_slop_index: f64,
    pub grade: ScoreGrade,
    pub coverage: AxisCoverage,
    pub partial_reasons: Vec<String>,
    pub denominators: DenominatorStats,
    pub axes: Vec<AxisScore>,
    pub hotspots: Vec<HotspotItem>,
}

#[derive(Default)]
struct AxisBucket {
    raw_findings: usize,
    weighted_penalty: f64,
    callable_penalty: f64,
    signals: BTreeMap<String, usize>,
    coverage: Option<AxisCoverage>,
    coverage_notes: BTreeSet<String>,
}

impl AxisBucket {
    fn record(&mut self, signal: &str, penalty: f64, is_callable_scaled: bool) {
        self.raw_findings += 1;
        if is_callable_scaled {
            self.callable_penalty += penalty;
        } else {
            self.weighted_penalty += penalty;
        }
        *self.signals.entry(signal.to_owned()).or_insert(0) += 1;
    }
    fn set_partial(&mut self, note: impl Into<String>) {
        if self.coverage != Some(AxisCoverage::Unavailable) {
            self.coverage = Some(AxisCoverage::Partial);
            self.coverage_notes.insert(note.into());
        }
    }
    fn set_unavailable(&mut self, note: impl Into<String>) {
        self.coverage = Some(AxisCoverage::Unavailable);
        self.coverage_notes.insert(note.into());
    }
    fn coverage_note(&self) -> Option<String> {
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
struct HotspotAcc {
    finding_count: usize,
    weighted_penalty: f64,
    axes: BTreeSet<ScoreAxisId>,
    signals: BTreeSet<String>,
}

#[derive(Default)]
struct ScoreCollector {
    buckets: [AxisBucket; 7],
    hotspots: BTreeMap<(String, Option<String>), HotspotAcc>,
}

impl ScoreCollector {
    fn record(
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

struct ScoreInputs<'a> {
    conn: &'a Connection,
    scope: &'a str,
    page: &'a QueryOptions,
    root: Option<&'a Path>,
    lint: Option<&'a LintConfig>,
    roles: &'a FileRoles,
    #[cfg(not(feature = "lint"))]
    prod_ends: &'a BTreeMap<String, usize>,
    budget: &'a QueryBudget<'a>,
}

pub(super) fn analyze_score(
    conn: &Connection,
    mode_name: &str,
    target: &str,
    page: &QueryOptions,
    root: Option<&Path>,
    lint: Option<&LintConfig>,
    budget: &QueryBudget<'_>,
) -> Result<Value> {
    Ok(serde_json::to_value(analyze_score_card(
        conn, mode_name, target, page, root, lint, budget,
    )?)?)
}

pub(super) fn analyze_score_card(
    conn: &Connection,
    mode_name: &str,
    target: &str,
    page: &QueryOptions,
    root: Option<&Path>,
    lint: Option<&LintConfig>,
    budget: &QueryBudget<'_>,
) -> Result<Scorecard> {
    let scope = resolve_indexed_scope(conn, target)?;
    let gen_page = if page.limit == 0 {
        QueryOptions {
            limit: 1,
            ..page.clone()
        }
    } else {
        page.clone()
    };
    let generation = paging::generation(conn, &gen_page)?;
    let roles = FileRoles::load(conn)?;
    let prod_ends = prod_max_end_by_path(conn, &[scope.as_str()])?;
    let mut denoms = DenominatorStats::default();
    denoms.load_files(conn, &scope, &roles, budget)?;
    denoms.load_nodes(conn, &scope, &roles, &prod_ends, budget)?;
    let centrality = load_file_centrality(conn, &scope, budget)?;
    let mut collector = ScoreCollector::default();
    let mut partial_reasons = Vec::new();
    let inputs = ScoreInputs {
        conn,
        scope: &scope,
        page: &gen_page,
        root,
        lint,
        roles: &roles,
        #[cfg(not(feature = "lint"))]
        prod_ends: &prod_ends,
        budget,
    };
    collect_signals(&inputs, &mut denoms, &mut collector, &mut partial_reasons)?;
    let axes = build_axis_scores(&denoms, &collector.buckets);
    let (overall_score, coverage) = aggregate_overall(&axes);
    let hotspots = rank_hotspots(collector.hotspots, &centrality, page.limit);
    partial_reasons.sort();
    partial_reasons.dedup();
    Ok(Scorecard {
        mode: mode_name.to_owned(),
        generation,
        overall_score,
        ai_slop_index: round_to(100.0 - overall_score, 100.0),
        grade: ScoreGrade::from_score(overall_score),
        coverage,
        partial_reasons,
        denominators: denoms,
        axes,
        hotspots,
    })
}

#[cfg(feature = "lint")]
fn collect_signals(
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
    for v in &report.violations {
        let is_test_dup =
            v.rule_id.as_str().starts_with("duplicates.") && inputs.roles.role(&v.path).is_test();
        let axis = if is_test_dup {
            ScoreAxisId::TestSignalIsolation
        } else {
            classify_rule(v.rule_id.as_str())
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
        collector.buckets[classify_rule(id).index()].set_partial(note);
    }
    if inputs.lint.is_none() {
        let note = "no architecture lint config provided".to_owned();
        partial_reasons.push(note.clone());
        collector.buckets[ScoreAxisId::BoundaryDocAlignment.index()].set_partial(note);
    }
    let perf_evaluated = report.evaluated_rule_ids.iter().any(|id| {
        id.starts_with("PERF-")
            && !report
                .skipped_rules
                .iter()
                .any(|s| s.rule_id.as_str() == id)
    });
    if !perf_evaluated {
        let note = "no PERF-* rules evaluated".to_owned();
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
        for entry in scoped {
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
fn collect_signals(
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

/// Maps a lint rule identifier onto its canonical [`ScoreAxisId`].
///
/// `PERF-*` routes to `Performance`, `TEST-*` to `TestSignalIsolation`, `ARCH-*`/`docs.*` (plus
/// `lint.allow_override`) to `BoundaryDocAlignment`, and uncategorized rules to the explicit
/// non-doc catch-all `AgentIntegrityErrorHygiene`.
fn classify_rule(rule_id: &str) -> ScoreAxisId {
    match rule_id {
        "syntax.file_prod_lines_exceeded"
        | "syntax.cognitive_complexity_exceeded"
        | "arch.design_depth.wide_directory"
        | "arch.design_depth.tangle"
        | "cycles.scc"
        | "syntax.intra_crate_type_homonym" => ScoreAxisId::ModularityCohesion,
        "arch.design_depth.shallow_module"
        | "arch.design_depth.pass_through"
        | "arch.design_depth.field_leak"
        | "arch.design_depth.over_wide_visibility"
        | "arch.design_depth.test_only_param"
        | "arch.design_depth.extracted_state_carrier" => ScoreAxisId::ApiEncapsulation,
        id if id.starts_with("duplicates.") || id.starts_with("dead_tails.") => {
            ScoreAxisId::DuplicationDeadWeight
        }
        "syntax.swallowed_error"
        | "syntax.reachable_stub"
        | "syntax.always_true_equality"
        | "syntax.suppression_growth"
        | "syntax.special_case"
        | "syntax.parse"
        | "syntax.fact_budget_exceeded" => ScoreAxisId::AgentIntegrityErrorHygiene,
        "syntax.test_file_lines_exceeded"
        | "syntax.test_function_lines_exceeded"
        | "syntax.test_strength"
        | "syntax.weakened_assertion"
        | "syntax.test_without_production_path" => ScoreAxisId::TestSignalIsolation,
        id if id.starts_with("PERF-") => ScoreAxisId::Performance,
        id if id.starts_with("TEST-") => ScoreAxisId::TestSignalIsolation,
        id if id.starts_with("ARCH-") || id.starts_with("docs.") || id == "lint.allow_override" => {
            ScoreAxisId::BoundaryDocAlignment
        }
        _ => ScoreAxisId::AgentIntegrityErrorHygiene,
    }
}

fn load_file_centrality(
    conn: &Connection,
    scope: &str,
    budget: &QueryBudget<'_>,
) -> Result<HashMap<String, f64>> {
    let pr = pagerank_centrality(conn, &PageRankConfig::default())?;
    let mut by_path: HashMap<String, f64> = HashMap::new();
    let (lower, upper) = path_bounds(scope);
    let mut stmt = conn.prepare(
        "SELECT n.node_hash, p.path FROM nodes n JOIN path_dictionary p ON p.path_id = n.path_id
         WHERE (?1 = '' OR p.path = ?1 OR (p.path >= ?2 AND p.path < ?3))",
    )?;
    for row in stmt.query_map(rusqlite::params![scope, lower, upper], |r| {
        Ok((r.get::<_, i64>(0)?, r.get::<_, String>(1)?))
    })? {
        budget.check()?;
        let (hash, path) = row?;
        if path_in_scope(&path, scope) {
            if let Some(&score) = pr.scores.get(&hash) {
                let entry = by_path.entry(path).or_insert(0.0);
                *entry = entry.max(score);
            }
        }
    }
    Ok(by_path)
}

fn build_axis_scores(d: &DenominatorStats, buckets: &[AxisBucket; 7]) -> Vec<AxisScore> {
    ScoreAxisId::ALL
        .iter()
        .map(|&id| {
            let (spec, b, denom) = (id.spec(), &buckets[id.index()], d.denominator_for(id));
            let coverage = b.coverage.unwrap_or(AxisCoverage::Full);
            let (density, score) = if coverage == AxisCoverage::Unavailable {
                (0.0, 0.0)
            } else if denom == 0 && b.raw_findings == 0 {
                (0.0, 100.0)
            } else {
                let base_d = b.weighted_penalty / denom.max(1) as f64 * spec.scale;
                let call_d = if id == ScoreAxisId::ModularityCohesion && b.callable_penalty > 0.0 {
                    b.callable_penalty / d.prod_callables.max(1) as f64 * 1000.0
                } else {
                    0.0
                };
                let density = base_d + call_d;
                (
                    round_to(density, 10_000.0),
                    round_to(
                        (100.0 * (-spec.decay_k * density).exp()).clamp(0.0, 100.0),
                        100.0,
                    ),
                )
            };
            AxisScore {
                id,
                label: spec.label.to_owned(),
                score,
                weight: spec.weight,
                coverage,
                coverage_note: b.coverage_note(),
                raw_findings: b.raw_findings,
                denominator_label: spec.denom_label.to_owned(),
                denominator: denom,
                density,
                signals: b.signals.clone(),
            }
        })
        .collect()
}

fn aggregate_overall(axes: &[AxisScore]) -> (f64, AxisCoverage) {
    let (mut wsum, mut wtot, mut partial, mut unavail) = (0.0, 0.0, false, false);
    for a in axes {
        match a.coverage {
            AxisCoverage::Full => {
                wsum += a.score * a.weight;
                wtot += a.weight;
            }
            AxisCoverage::Partial => {
                partial = true;
                wsum += a.score * a.weight;
                wtot += a.weight;
            }
            AxisCoverage::Unavailable => {
                unavail = true;
            }
        }
    }
    if wtot == 0.0 {
        return (0.0, AxisCoverage::Unavailable);
    }
    (
        round_to((wsum / wtot).clamp(0.0, 100.0), 100.0),
        if partial || unavail {
            AxisCoverage::Partial
        } else {
            AxisCoverage::Full
        },
    )
}

fn rank_hotspots(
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

fn round_to(v: f64, scale: f64) -> f64 {
    (v * scale).round() / scale
}

const SCORE_DELTA_EPSILON: f64 = 1e-9;

/// Per-axis cleanliness score and finding-count delta between a baseline and candidate scorecard.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct AxisDelta {
    pub id: ScoreAxisId,
    pub label: String,
    pub before: f64,
    pub after: f64,
    pub delta: f64,
    pub findings_before: usize,
    pub findings_after: usize,
    pub findings_delta: isize,
    pub regressed: bool,
}

/// Overall and per-axis delta between a baseline (`before`) and candidate (`after`) [`Scorecard`].
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ScoreDelta {
    pub overall_before: f64,
    pub overall_after: f64,
    pub overall_delta: f64,
    pub slop_before: f64,
    pub slop_after: f64,
    pub slop_delta: f64,
    pub grade_before: ScoreGrade,
    pub grade_after: ScoreGrade,
    pub regressed_axes: Vec<ScoreAxisId>,
    pub axes: Vec<AxisDelta>,
}

/// Pure delta calculation comparing two [`Scorecard`] snapshots across all 7 axes.
pub fn compute_score_delta(before: &Scorecard, after: &Scorecard) -> ScoreDelta {
    let mut axes = Vec::with_capacity(ScoreAxisId::ALL.len());
    let mut regressed_axes = Vec::new();
    for &id in ScoreAxisId::ALL {
        let Some(b) = before.axes.iter().find(|a| a.id == id) else {
            continue;
        };
        let Some(a) = after.axes.iter().find(|a| a.id == id) else {
            continue;
        };
        let delta = round_to(a.score - b.score, 100.0);
        let findings_delta = a.raw_findings.cast_signed() - b.raw_findings.cast_signed();
        let regressed = delta < -SCORE_DELTA_EPSILON || findings_delta > 0;
        if regressed {
            regressed_axes.push(id);
        }
        axes.push(AxisDelta {
            id,
            label: a.label.clone(),
            before: b.score,
            after: a.score,
            delta,
            findings_before: b.raw_findings,
            findings_after: a.raw_findings,
            findings_delta,
            regressed,
        });
    }
    ScoreDelta {
        overall_before: before.overall_score,
        overall_after: after.overall_score,
        overall_delta: round_to(after.overall_score - before.overall_score, 100.0),
        slop_before: before.ai_slop_index,
        slop_after: after.ai_slop_index,
        slop_delta: round_to(after.ai_slop_index - before.ai_slop_index, 100.0),
        grade_before: before.grade,
        grade_after: after.grade,
        regressed_axes,
        axes,
    }
}
