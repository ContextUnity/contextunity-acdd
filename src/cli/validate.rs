//! Thin CLI adapter delegating workspace and document validation to `WorkspaceServices`.

use crate::state_bridge::WorkspaceServices;
use anyhow::Result;
use serde_json::Value;
use std::path::Path;

/// Validate one document or workspace with explicit `--config` and `--workflow` overrides.
pub(crate) fn run_with_options(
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
    Ok(serde_json::to_value(&resp)?)
}
