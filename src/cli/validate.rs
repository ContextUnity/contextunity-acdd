//! Thin CLI adapter delegating workspace and document validation to `WorkspaceServices`.

use crate::state_bridge::WorkspaceServices;
use acdd_core::config::resolve_code_db_path;
use acdd_core::subsystems::SubsystemId;
use acdd_index::db::{lint as db_lint, LockedCodeMapSession};
use anyhow::Result;
use serde_json::Value;
use std::path::Path;

/// Validate one document or workspace with explicit `--config` and `--workflow` overrides.
pub fn run_with_options(
    root: &Path,
    relative: Option<&Path>,
    explicit_config: Option<&Path>,
    explicit_workflow: Option<&str>,
) -> Result<Value> {
    let services = WorkspaceServices::for_validation(root, explicit_config)?;
    let resp = match relative {
        Some(rel) => acdd_state::validate::validate_document(
            root,
            rel,
            explicit_config,
            explicit_workflow,
            services.providers(),
        )?,
        None => acdd_state::validate::validate_workspace(
            root,
            explicit_config,
            explicit_workflow,
            services.providers(),
        )?,
    };
    let mut val = serde_json::to_value(&resp)?;
    if relative.is_none()
        && services
            .adapter()
            .modules
            .is_enabled(SubsystemId::Code.as_str())
    {
        let db_path = resolve_code_db_path(root, None);
        if db_path.is_file() {
            if let Ok(session) =
                LockedCodeMapSession::open_strict_readonly_snapshot(&db_path, root, None)
            {
                let extra = db_lint::collect_unmatched_rule_selector_warnings(
                    session.reader(),
                    &services.adapter().architecture,
                )?;
                if !extra.is_empty() {
                    let count = extra.len();
                    if let Some(arr) = val.get_mut("warnings").and_then(Value::as_array_mut) {
                        arr.extend(extra);
                    }
                    if let Some(cur) = val.pointer("/summary/warnings").and_then(Value::as_u64) {
                        val["summary"]["warnings"] = serde_json::json!(cur + count as u64);
                    }
                }
            }
        }
    }
    Ok(val)
}
