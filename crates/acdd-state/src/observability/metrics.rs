//! Pure Prometheus 0.0.4 text exposition formatter over [`ObservabilitySnapshot`].

use crate::types::ObservabilitySnapshot;
use std::fmt;

/// Escape a Prometheus label value per the 0.0.4 text exposition specification.
fn escape_label_value(raw: &str) -> String {
    let mut out = String::with_capacity(raw.len());
    for ch in raw.chars() {
        match ch {
            '\\' => out.push_str("\\\\"),
            '"' => out.push_str("\\\""),
            '\n' => out.push_str("\\n"),
            other => out.push(other),
        }
    }
    out
}

/// [`ObservabilitySnapshot`] rendered as Prometheus 0.0.4 exposition text via [`fmt::Display`].
pub struct PrometheusText<'a>(pub &'a ObservabilitySnapshot);

impl fmt::Display for PrometheusText<'_> {
    fn fmt(&self, out: &mut fmt::Formatter<'_>) -> fmt::Result {
        let snapshot = self.0;

        writeln!(out, "# HELP acdd_runs_active Number of active ACDD runs")?;
        writeln!(out, "# TYPE acdd_runs_active gauge")?;
        writeln!(out, "acdd_runs_active {}", snapshot.active_runs)?;

        writeln!(
            out,
            "# HELP acdd_runs_completed_total Total completed ACDD runs"
        )?;
        writeln!(out, "# TYPE acdd_runs_completed_total counter")?;
        writeln!(out, "acdd_runs_completed_total {}", snapshot.completed_runs)?;

        writeln!(
            out,
            "# HELP acdd_runs_cleared_total Total cleared ACDD runs"
        )?;
        writeln!(out, "# TYPE acdd_runs_cleared_total counter")?;
        writeln!(out, "acdd_runs_cleared_total {}", snapshot.cleared_runs)?;

        writeln!(out, "# HELP acdd_gate_nodes Current gate nodes by status")?;
        writeln!(out, "# TYPE acdd_gate_nodes gauge")?;
        for (status, count) in &snapshot.nodes_by_status {
            writeln!(
                out,
                "acdd_gate_nodes{{status=\"{}\"}} {}",
                escape_label_value(status),
                count
            )?;
        }

        writeln!(
            out,
            "# HELP acdd_gate_claims_active Number of currently active gate claims"
        )?;
        writeln!(out, "# TYPE acdd_gate_claims_active gauge")?;
        writeln!(out, "acdd_gate_claims_active {}", snapshot.active_claims)?;

        writeln!(
            out,
            "# HELP acdd_gate_traces_total Total gate traces by execution status"
        )?;
        writeln!(out, "# TYPE acdd_gate_traces_total counter")?;
        for (status, count) in &snapshot.traces_by_status {
            writeln!(
                out,
                "acdd_gate_traces_total{{status=\"{}\"}} {}",
                escape_label_value(status),
                count
            )?;
        }

        writeln!(
            out,
            "# HELP acdd_blackboard_open_items Number of open blackboard items"
        )?;
        writeln!(out, "# TYPE acdd_blackboard_open_items gauge")?;
        writeln!(
            out,
            "acdd_blackboard_open_items {}",
            snapshot.open_blackboard_items
        )?;

        Ok(())
    }
}
