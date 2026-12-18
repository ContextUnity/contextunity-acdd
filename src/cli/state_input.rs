//! Parsing of CLI state-command inputs: `@file` JSON payloads, blackboard topics, snapshot actions.

use super::paths;
use acdd_core::errors::{AcddError, ErrorCode};
use acdd_state::types::BlackboardTopic;
use acdd_state::usecases::SnapshotAction;
use anyhow::Result;
use serde_json::Value;
use std::path::Path;
use std::str::FromStr;

pub(super) const REJECTION_FINDINGS_HINT: &str = r#"hint: --findings requires {"summary":"...","items":[{"severity":"critical"|"high"|"medium"|"low","message":"...","remediation":"..."}]} (optional "kind":"<rejection_kind>" defaulting to "defect", "blackboard_message_id":<id>, item "path")"#;
pub(super) const BLACKBOARD_TOPICS_HINT: &str =
    "draft, notes, findings, blockers, decisions, deferred";
pub(super) const BLACKBOARD_STATUSES_HINT: &str = "open, acknowledged, resolved, carried_over";

pub(super) fn parse_blackboard_topic(raw: &str) -> Result<BlackboardTopic, AcddError> {
    BlackboardTopic::from_str(raw).map_err(|err| {
        AcddError::new(ErrorCode::WorkflowSchemaInvalid, format!(
            "invalid blackboard --topic '{raw}': {err}\nhint: valid topics are {BLACKBOARD_TOPICS_HINT}"
        ))
    })
}

pub(super) fn resolve_snapshot_action(
    mut action: Option<String>,
    mut target: Option<String>,
    delete: bool,
) -> Result<(SnapshotAction, Option<String>)> {
    if delete {
        if target.is_none() {
            target = action.take();
        } else if !matches!(action.as_deref(), Some("clear" | "delete")) {
            return Err(AcddError::new(
                ErrorCode::WorkflowSchemaInvalid,
                "conflicting action with --delete",
            )
            .into());
        }
        action = Some("clear".into());
    }
    let mapped = match action.as_deref() {
        Some("save") => SnapshotAction::Save,
        Some("restore") => SnapshotAction::Restore,
        Some("clear" | "delete") => SnapshotAction::Clear,
        Some("list") => SnapshotAction::List,
        _ => {
            return Err(AcddError::new(
                ErrorCode::WorkflowSchemaInvalid,
                "snapshot requires save, restore, list, or clear",
            )
            .into())
        }
    };
    Ok((mapped, target))
}

pub(super) fn parse_json_or_at_file(root: &Path, raw: &str, flag: &str) -> Result<Value> {
    let trimmed = raw.trim();
    let payload = if let Some(rel) = trimmed.strip_prefix('@') {
        if rel.trim().is_empty() {
            return Err(AcddError::new(ErrorCode::WorkflowSchemaInvalid, format!(
                "empty @file path for {flag}\nhint: pass inline JSON or a workspace-relative @path (e.g. {flag} @.acdd/tmp/payload.json)"
            )).into());
        }
        let confined = paths::confined_file(root, Path::new(rel)).map_err(|err| {
            AcddError::new(ErrorCode::WorkflowSchemaInvalid, format!(
                "invalid {flag} @file path '{rel}': {err}\nhint: use a workspace-relative path (e.g. {flag} @.acdd/tmp/payload.json)"
            ))
        })?;
        std::fs::read_to_string(&confined).map_err(|err| {
            AcddError::new(ErrorCode::WorkflowSchemaInvalid, format!(
                "failed to read {flag} JSON payload '{}': {err}\nhint: verify the file exists inside the workspace or pass inline JSON",
                confined.display()
            ))
        })?
    } else {
        trimmed.to_owned()
    };
    Ok(serde_json::from_str(&payload).map_err(|err| {
        AcddError::new(ErrorCode::WorkflowSchemaInvalid, format!(
            "invalid JSON payload for {flag}: {err}\nhint: pass valid JSON inline or via a workspace-relative @file (e.g. {flag} @.acdd/tmp/payload.json)"
        ))
    })?)
}
