//! Confined CLI path and workflow resolution helpers (`ADR-0002`).

use acdd_core::config::Adapter;
use acdd_state::workflow::resolve_optional_workflow_ref_with_dirs;
use anyhow::{ensure, Context, Result};
use std::path::{Path, PathBuf};

/// Immutable path choices for one in-process CLI invocation.
pub(super) struct ResolvedPaths {
    pub config: Option<PathBuf>,
    pub adapter: Adapter,
    pub workflow_ref: Option<String>,
}

impl ResolvedPaths {
    pub fn resolve(
        root: &Path,
        config: Option<&Path>,
        workflow: Option<&Path>,
        index_only: bool,
    ) -> Result<Self> {
        let config_path = match config {
            Some(path) => Some(confined_file(root, path)?),
            None => root
                .join(acdd_core::config::ACDD_CONFIG_FILE)
                .is_file()
                .then(|| root.join(acdd_core::config::ACDD_CONFIG_FILE)),
        };
        let adapter = if index_only {
            acdd_core::config::load_adapter_index_only(root, config_path.as_deref())?
        } else {
            crate::state_bridge::WorkspaceServices::load_adapter(root, config_path.as_deref())?
        };
        let workflow_ref = match workflow {
            Some(path) => {
                let raw = path.to_string_lossy();
                let (target_str, pin) = match raw.rsplit_once(':') {
                    Some((prefix, suffix))
                        if !prefix.is_empty()
                            && !suffix.is_empty()
                            && !suffix.contains(['/', '\\']) =>
                    {
                        (prefix, Some(suffix))
                    }
                    _ => (raw.as_ref(), None),
                };
                if acdd_state::workflow::embedded_workflow(target_str).is_some()
                    || (!target_str.contains(['/', '\\']) && !root.join(target_str).is_file())
                {
                    Some(raw.into_owned())
                } else {
                    let confined = confined_file(root, Path::new(target_str))?;
                    let canonical_root = acdd_core::fs::canonicalize_path(root)?;
                    let relative = confined
                        .strip_prefix(&canonical_root)
                        .context("CLI_PATH_INVALID: workflow escapes root")?
                        .to_string_lossy()
                        .replace('\\', "/");
                    Some(match pin {
                        Some(pin) => format!("{relative}:{pin}"),
                        None => relative,
                    })
                }
            }
            None => None,
        };
        if workflow_ref.is_some() {
            resolve_optional_workflow_ref_with_dirs(
                workflow_ref.as_deref(),
                Some(root),
                Some(&adapter.modules),
                Some(&adapter.workflows_dirs),
            )?;
        }
        Ok(Self {
            config: config_path,
            adapter,
            workflow_ref,
        })
    }
}

pub(super) fn confined_file(root: &Path, path: &Path) -> Result<PathBuf> {
    let selected = if path.is_absolute() {
        path.to_owned()
    } else {
        root.join(path)
    };
    let selected = acdd_core::fs::canonicalize_path(&selected)
        .with_context(|| format!("CLI_PATH_MISSING: {}", selected.display()))?;
    ensure!(
        selected.starts_with(acdd_core::fs::canonicalize_path(root)?) && selected.is_file(),
        "CLI_PATH_INVALID: expected a file confined to the selected root"
    );
    Ok(selected)
}
