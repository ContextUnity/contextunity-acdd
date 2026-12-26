//! Axis specs, coverage, denominators, and the per-axis score math.

use super::{
    collect::AxisBucket,
    model::{round_to, AxisCoverage, AxisScore, DenominatorStats},
};
use crate::{
    db::{
        analyze::common::{is_symbol_kind, path_in_scope},
        paging::QueryBudget,
        reader::selectors::path_bounds,
        test_scope::FileRoles,
    },
    models::details::NodeDetailFlags,
};
use acdd_core::contracts::facts::ScoreAxisId;
use anyhow::Result;
use rusqlite::Connection;
use std::collections::BTreeMap;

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

impl DenominatorStats {
    #[cfg(feature = "lint")]
    pub(super) fn record_lint(&mut self, evaluated: usize, skipped: usize) {
        self.lint_rules_evaluated = evaluated;
        self.lint_rules_skipped = skipped;
    }
    #[cfg(feature = "lint")]
    pub(super) fn set_allow_entries(&mut self, count: usize) {
        self.allow_entries = count;
    }
    pub(super) fn load_files(
        &mut self,
        conn: &Connection,
        scope: &str,
        roles: &FileRoles,
        budget: &QueryBudget<'_>,
    ) -> Result<()> {
        let (lower, upper) = path_bounds(scope);
        let mut stmt = conn.prepare(
            "SELECT path, generated FROM files
             WHERE status = 'indexed'
               AND (?1 = '' OR path = ?1 OR (path >= ?2 AND path < ?3))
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
    pub(super) fn load_nodes(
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
    pub(super) fn denominator_for(&self, id: ScoreAxisId) -> usize {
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

pub(super) fn build_axis_scores(d: &DenominatorStats, buckets: &[AxisBucket; 7]) -> Vec<AxisScore> {
    ScoreAxisId::ALL
        .iter()
        .map(|&id| {
            let (spec, b, denom) = (spec_of(id), &buckets[id.index()], d.denominator_for(id));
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

pub(super) fn aggregate_overall(axes: &[AxisScore]) -> (f64, AxisCoverage) {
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

fn spec_of(id: ScoreAxisId) -> &'static AxisSpec {
    &AXIS_SPECS[id.index()]
}
