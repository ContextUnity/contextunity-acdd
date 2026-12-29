//! Parallel swarm container and closed supervisor wake-trigger validation.

use crate::workflow::schema::{GateDef, ResolvedWorkflow};
use acdd_core::errors::{AcddError, ErrorCode};
use acdd_core::{SwarmDef, WithSource};
use std::collections::BTreeSet;
use std::str::FromStr;

/// Closed enum of valid `swarm.supervisor.wake_on` triggers.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum SupervisorWakeTrigger {
    Stuck,
    Escalated,
    Reject,
    Failed,
    Stalled,
}

impl FromStr for SupervisorWakeTrigger {
    type Err = ();

    fn from_str(raw: &str) -> Result<Self, Self::Err> {
        match raw {
            "stuck" => Ok(Self::Stuck),
            "escalated" => Ok(Self::Escalated),
            "reject" => Ok(Self::Reject),
            "failed" => Ok(Self::Failed),
            "stalled" => Ok(Self::Stalled),
            _ => Err(()),
        }
    }
}

fn validate_swarm_over_expr(
    expr: &str,
    gate_id: &str,
    known_gates: &BTreeSet<String>,
) -> Result<(), AcddError> {
    for (root, _path) in WithSource::parse_coalesce_branches(expr)? {
        match root {
            acdd_core::contracts::swarm::NamespaceRoot::Spec | acdd_core::contracts::swarm::NamespaceRoot::Input => {}
            acdd_core::contracts::swarm::NamespaceRoot::Gate(ref id) if known_gates.contains(id) => {}
            other => return Err(AcddError::new(
                ErrorCode::WorkflowSchemaInvalid,
                format!("gate '{gate_id}': swarm.over references unsupported namespace root '{other:?}'; only spec.*, input.*, and known <gate_id>.* are permitted"),
            )),
        }
    }
    Ok(())
}

pub(super) fn validate_swarm_container(
    profile: &ResolvedWorkflow,
    gate: &GateDef,
    sw: &SwarmDef<GateDef>,
    known_gates: &BTreeSet<String>,
) -> Result<(), AcddError> {
    let err = |msg: &str| {
        AcddError::new(
            ErrorCode::WorkflowSchemaInvalid,
            format!("gate '{}': {msg}", gate.id),
        )
    };
    if !gate.gates.is_empty() {
        return Err(err("cannot declare both 'swarm' and 'gates'"));
    }
    if gate.with.is_some() {
        return Err(err("'with:' is forbidden on swarm containers"));
    }
    match &sw.over {
        WithSource::Expr(expr) => validate_swarm_over_expr(expr, &gate.id, known_gates)?,
        WithSource::List(items) if items.is_empty() => {
            return Err(err("swarm.over list cannot be empty"))
        }
        WithSource::List(items) => {
            for expr in items {
                validate_swarm_over_expr(expr, &gate.id, known_gates)?;
            }
        }
        WithSource::Count { .. } | WithSource::Items { .. } => {}
    }
    if sw.max_concurrency == Some(0) {
        return Err(err("swarm.max_concurrency must be >= 1"));
    }
    if let Some(ref sup) = sw.supervisor {
        if !profile.agents.contains_key(&sup.agent) {
            return Err(err(&format!(
                "swarm.supervisor references unknown agent '{}'",
                sup.agent
            )));
        }
        if sup.wake_on.is_empty() {
            return Err(err("swarm.supervisor.wake_on cannot be empty"));
        }
        if let Some(bad) = sup
            .wake_on
            .iter()
            .find(|t| t.parse::<SupervisorWakeTrigger>().is_err())
        {
            return Err(err(&format!("swarm.supervisor.wake_on contains unsupported trigger '{bad}'; expected stuck|escalated|reject|failed|stalled")));
        }
        if sup.max_interventions == Some(0) {
            return Err(err("swarm.supervisor.max_interventions must be >= 1"));
        }
    }
    if gate.save.archive() || gate.save.prune() {
        return Err(err(
            "archive/prune are only allowed on leaf root_gate nodes",
        ));
    }
    Ok(())
}
