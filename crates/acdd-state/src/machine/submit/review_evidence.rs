//! Review evidence validation shared by pass and reject submissions (decision match, summary, 1:1 contours).

use crate::machine::inputs::MachineGateDef;
use crate::types::{ReviewEvidence, SubmitAction};
use acdd_core::errors::{AcddError, ErrorCode};
use std::collections::BTreeSet;

pub(super) fn validate_review_evidence(
    gate: &MachineGateDef,
    rev: &ReviewEvidence,
    expected_action: SubmitAction,
) -> Result<(), AcddError> {
    if rev.decision != expected_action {
        return Err(AcddError::new(
            ErrorCode::WorkflowSchemaInvalid,
            format!(
                "review evidence decision '{}' does not match submit action '{}'",
                rev.decision, expected_action
            ),
        ));
    }
    if rev.summary.trim().is_empty() {
        return Err(AcddError::new(
            ErrorCode::WorkflowSchemaInvalid,
            "review evidence requires a non-empty summary",
        ));
    }

    let declared: BTreeSet<&str> = gate.contours.iter().map(String::as_str).collect();
    let provided: BTreeSet<&str> = rev.contours.keys().map(String::as_str).collect();
    if declared != provided {
        return Err(AcddError::new(
            ErrorCode::WorkflowSchemaInvalid,
            format!(
                "review evidence contours {:?} must match declared gate contours {:?} 1:1",
                provided, declared
            ),
        ));
    }

    if expected_action == SubmitAction::Pass {
        for (contour, res) in &rev.contours {
            if res.evidence.trim().is_empty() {
                return Err(AcddError::new(
                    ErrorCode::WorkflowSchemaInvalid,
                    format!(
                        "review evidence contour '{contour}' must provide non-empty evidence on pass"
                    ),
                ));
            }
        }
    }

    Ok(())
}
