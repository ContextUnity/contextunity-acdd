//! Shared CLI code-command context and argument helpers.

use crate::format::OutputFormat;
use crate::state_bridge::QueryMode;
use acdd_core::config::Adapter;
use acdd_core::errors::{AcddError, ErrorCode};
use acdd_core::response::Detail;
use acdd_core::subsystems::SubsystemId;
use anyhow::Result;
use std::path::Path;

pub(super) struct CliCodeCtx<'a> {
    pub services: &'a crate::state_bridge::WorkspaceServices,
    pub root: &'a Path,
    pub db: &'a Path,
    pub has_explicit_db: bool,
    pub state_db: Option<&'a Path>,
    pub adapter: &'a Adapter,
    pub explicit_config: Option<&'a Path>,
    pub has_explicit_config: bool,
    pub cache_dir: Option<&'a Path>,
    pub output_format: OutputFormat,
    /// Query mode resolved after the code map opens; overrides the pre-dispatch presentation kind.
    pub query_mode: std::cell::Cell<Option<QueryMode>>,
}

pub(super) fn require_subsystem(adapter: &Adapter, id: SubsystemId) -> Result<()> {
    if !adapter.modules.is_subsystem_enabled(id) {
        return Err(AcddError::new(
            ErrorCode::FeatureDisabled,
            format!(
                "FEATURE_DISABLED: '{}' module is disabled in modules:",
                id.as_str()
            ),
        )
        .into());
    }
    Ok(())
}

pub(super) fn parse_cli_detail(detail: Option<&str>) -> Result<Option<Detail>> {
    detail
        .map(|raw| match raw.trim() {
            "compact" => Ok(Detail::Compact),
            "full" => Ok(Detail::Full),
            other => Err(anyhow::anyhow!(
                "invalid --detail '{other}'; expected 'compact' or 'full'"
            )),
        })
        .transpose()
}

impl CliCodeCtx<'_> {
    /// Records the query mode resolved after the code map opens.
    pub(super) fn record_query_mode(&self, mode: QueryMode) {
        self.query_mode.set(Some(mode));
    }

    /// Workspace facts for executing shared code commands.
    pub(super) fn code_env(&self) -> crate::state_bridge::CodeEnv<'_> {
        crate::state_bridge::CodeEnv {
            root: self.root,
            adapter: self.adapter,
            lint: self.services.lint(),
            state_db: self.state_db,
            code_db: self.has_explicit_db.then_some(self.db),
        }
    }
}
