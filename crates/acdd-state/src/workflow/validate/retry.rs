//! Fail-closed validation for parallel container `retry: all | failed_only` policies.

use crate::workflow::schema::{GateDef, ParallelRetryPolicy};
use acdd_core::errors::{AcddError, ErrorCode};
use acdd_core::GateMode;

/// Recursively validate `retry:` declarations across `gates` and nested `swarm:` subtrees.
pub(super) fn validate_retry_policies(gates: &[GateDef]) -> Result<(), AcddError> {
    for gate in gates {
        if gate.retry != ParallelRetryPolicy::All {
            let is_container =
                !gate.gates.is_empty() || gate.swarm.as_ref().is_some_and(|s| !s.gates.is_empty());
            if !is_container || gate.mode != GateMode::Parallel {
                return Err(AcddError::new(
                    ErrorCode::WorkflowSchemaInvalid,
                    format!(
                        "gate '{}': 'retry: failed_only' requires a 'mode: parallel' container with child gates or swarm",
                        gate.id
                    ),
                ));
            }
        }
        validate_retry_policies(&gate.gates)?;
        if let Some(sw) = &gate.swarm {
            validate_retry_policies(&sw.gates)?;
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use crate::workflow::resolve_workflow_from_str_with_dirs;
    use crate::workflow::schema::ParallelRetryPolicy;
    use crate::workflow::validate::{validate_workflow, WorkflowValidationOptions};

    #[test]
    fn retry_policy_validation_matrix() {
        let valid_yaml = r#"
version: 2
inherit: none
agents:
  w: { mode: subagent }
gates:
  - id: checks
    mode: parallel
    retry: failed_only
    gates:
      - id: a
        agent: w
      - id: b
        agent: w
"#;
        let resolved =
            resolve_workflow_from_str_with_dirs(valid_yaml, "valid", None, None, None, None)
                .expect("valid parallel retry: failed_only");
        assert_eq!(resolved.gates[0].retry, ParallelRetryPolicy::FailedOnly);
        validate_workflow(&resolved, &WorkflowValidationOptions::default())
            .expect("valid parallel retry: failed_only passes validate_workflow");

        let cases = [
            (
                "leaf gate",
                "version: 2\ninherit: none\nagents: { w: { mode: subagent } }\ngates: [{ id: leaf, agent: w, retry: failed_only }]\n",
            ),
            (
                "linear container",
                "version: 2\ninherit: none\nagents: { w: { mode: subagent } }\ngates: [{ id: seq, mode: linear, retry: failed_only, gates: [{ id: a, agent: w }] }]\n",
            ),
            (
                "swarm without mode parallel",
                "version: 2\ninherit: none\nagents: { w: { mode: subagent } }\ngates: [{ id: sw, retry: failed_only, swarm: { over: spec.tasks, gates: [{ id: a, agent: w }] } }]\n",
            ),
            (
                "nested inside swarm.gates",
                "version: 2\ninherit: none\nagents: { w: { mode: subagent } }\ngates: [{ id: sw, swarm: { over: spec.tasks, gates: [{ id: leaf, agent: w, retry: failed_only }] } }]\n",
            ),
            (
                "unknown retry value",
                "version: 2\ninherit: none\nagents: { w: { mode: subagent } }\ngates: [{ id: par, mode: parallel, retry: bogus, gates: [{ id: a, agent: w }] }]\n",
            ),
        ];
        for (label, yaml) in cases {
            let result = resolve_workflow_from_str_with_dirs(yaml, label, None, None, None, None)
                .and_then(|wf| validate_workflow(&wf, &WorkflowValidationOptions::default()));
            assert!(
                result.is_err(),
                "expected retry validation rejection for: {label}"
            );
        }
    }
}
