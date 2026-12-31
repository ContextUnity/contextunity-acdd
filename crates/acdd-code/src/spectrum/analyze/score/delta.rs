//! Pure per-axis and overall delta between two scorecards.

use super::model::ScoreGrade;
#[cfg(any(test, feature = "test-support"))]
use super::model::{round_to, Scorecard};
use acdd_core::contracts::facts::ScoreAxisId;
use serde::{Deserialize, Serialize};

#[cfg(any(test, feature = "test-support"))]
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
#[cfg(any(test, feature = "test-support"))]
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
