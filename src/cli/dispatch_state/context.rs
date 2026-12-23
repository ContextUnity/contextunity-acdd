use crate::{
    format::{self, OutputFormat},
    state_bridge::WorkspaceServices,
};
use acdd_core::errors::{AcddError, ErrorCode};
use acdd_state::usecases::{StateCommand, StateQuery};
use anyhow::Result;
use serde_json::Value;
use std::path::Path;

#[expect(
    clippy::struct_excessive_bools,
    reason = "independent invocation facts, not a state machine"
)]
pub(in crate::cli) struct CliStateOpts<'a> {
    pub services: &'a WorkspaceServices,
    pub root_from_cli: bool,
    pub run_from_cli: bool,
    pub explicit_config: bool,
    pub stdout_is_tty: bool,
    pub output_format: OutputFormat,
    pub title: &'a str,
}

pub(super) fn resolve_ansi_color(
    cli_color: Option<acdd_core::config::schema::RoadmapColorMode>,
    no_color_active: bool,
    stdout_is_tty: bool,
    config_color: acdd_core::config::schema::RoadmapColorMode,
) -> bool {
    use acdd_core::config::schema::RoadmapColorMode;
    match cli_color {
        Some(RoadmapColorMode::Always) => true,
        Some(RoadmapColorMode::Never) => false,
        Some(RoadmapColorMode::Auto) => !no_color_active && stdout_is_tty,
        None => {
            if no_color_active {
                false
            } else {
                match config_color {
                    RoadmapColorMode::Always => true,
                    RoadmapColorMode::Never => false,
                    RoadmapColorMode::Auto => stdout_is_tty,
                }
            }
        }
    }
}

pub(super) fn effective_run_selector(
    state_ctx: &CliStateOpts<'_>,
    run: Option<String>,
    has_explicit_worktree: bool,
) -> Option<String> {
    if state_ctx.run_from_cli || !(state_ctx.root_from_cli || has_explicit_worktree) {
        run
    } else {
        None
    }
}

impl CliStateOpts<'_> {
    pub(super) fn command(&self, mut cmd: StateCommand) -> Result<(Value, Option<String>)> {
        if let Some((slot, has_wt)) = match &mut cmd {
            StateCommand::Claim(r) => Some((&mut r.run, r.worktree.is_some())),
            StateCommand::SwarmClaim(r) => Some((&mut r.claim.run, r.claim.worktree.is_some())),
            StateCommand::Verify(r) => Some((&mut r.run, r.worktree.is_some())),
            StateCommand::Submit(r) => Some((&mut r.run, r.worktree.is_some())),
            StateCommand::CallPluginTool(r) => Some((&mut r.run, r.worktree.is_some())),
            StateCommand::ExtendScope(r) => Some((&mut r.run, false)),
            StateCommand::Reopen(r) => Some((&mut r.run, false)),
            StateCommand::Sync(r) => Some((&mut r.run, false)),
            StateCommand::Subtask(r) => Some((&mut r.run, false)),
            StateCommand::BlackboardPost(r) => Some((&mut r.run, false)),
            StateCommand::Run(r) => Some((&mut r.run, false)),
            StateCommand::Start(_)
            | StateCommand::Draft(_)
            | StateCommand::Snapshot(_)
            | StateCommand::Clear(_) => None,
        } {
            *slot = effective_run_selector(self, slot.take(), has_wt);
        }
        let worktree = match &cmd {
            StateCommand::Start(_) | StateCommand::Sync(_) => Some(self.services.target_root()),
            StateCommand::Claim(req) => req.worktree.as_deref(),
            StateCommand::SwarmClaim(req) => req.claim.worktree.as_deref(),
            StateCommand::Verify(req) => req.worktree.as_deref(),
            StateCommand::Submit(req) => req.worktree.as_deref(),
            StateCommand::CallPluginTool(req) => req.worktree.as_deref(),
            StateCommand::Snapshot(req) => req.worktree.as_deref(),
            _ => None,
        }
        .map(Path::to_path_buf);
        let svc = self.services.with_target_root(
            worktree.unwrap_or_else(|| self.services.workspace_root().to_path_buf()),
        );
        let res = svc.execute_state_command(cmd, self.explicit_config, None)?;
        render_cli_state_output(
            &res,
            self.output_format,
            self.services.adapter().debug,
            || format::render_state_command_markdown(&res, self.title),
        )
    }

    pub(super) fn query(
        &self,
        worktree: &Path,
        mut query: StateQuery,
    ) -> Result<(Value, Option<String>)> {
        if let Some(slot) = match &mut query {
            StateQuery::Status(r) => Some(&mut r.run),
            StateQuery::Show(r) => Some(&mut r.run),
            StateQuery::Context(r) => Some(&mut r.run),
            StateQuery::Next(r) => Some(&mut r.run),
            StateQuery::BlackboardRead(r) => Some(&mut r.run),
            StateQuery::BlackboardWait(r) => Some(&mut r.run),
            StateQuery::SwarmPulse(r) => Some(&mut r.run),
            StateQuery::SwarmWait(r) => Some(&mut r.run),
            StateQuery::List(_)
            | StateQuery::Observability(_)
            | StateQuery::Roadmap(_)
            | StateQuery::Validate(_) => None,
        } {
            *slot = effective_run_selector(self, slot.take(), false);
        }
        let roadmap_detail = matches!(
            &query,
            StateQuery::Roadmap(req) if req.spec_id.is_some()
        );
        let res = self
            .services
            .with_target_root(worktree.to_path_buf())
            .execute_state_query(query)?;
        render_cli_state_output(
            &res,
            self.output_format,
            self.services.adapter().debug,
            || format::render_state_query_markdown(&res, self.title, roadmap_detail),
        )
    }

    pub(super) fn render_roadmap(
        &self,
        resp: &acdd_state::usecases::RoadmapResp,
        detail: bool,
        opts: &format::RoadmapRenderOptions,
    ) -> Result<(Value, Option<String>)> {
        let wrapped = acdd_state::usecases::StateQueryOutput::Roadmap(Box::new(resp.clone()));
        render_cli_state_output(
            &wrapped,
            self.output_format,
            self.services.adapter().debug,
            || format::render_roadmap_markdown_with_options(resp, detail, opts),
        )
    }

    pub(super) fn subsystem_enabled(&self, id: acdd_core::subsystems::SubsystemId) -> bool {
        self.services.adapter().modules.is_subsystem_enabled(id)
    }

    pub(super) fn require_spec_subsystem(&self) -> Result<()> {
        if self.subsystem_enabled(acdd_core::subsystems::SubsystemId::Spec) {
            return Ok(());
        }
        Err(AcddError::new(
            ErrorCode::FeatureDisabled,
            "FEATURE_DISABLED: 'spec' subsystem is disabled in modules:",
        )
        .into())
    }
}

pub(super) fn render_cli_state_output<T: serde::Serialize>(
    res: &T,
    output_format: OutputFormat,
    debug: bool,
    render_md: impl FnOnce() -> String,
) -> Result<(Value, Option<String>)> {
    let md = (output_format == OutputFormat::Markdown).then(render_md);
    let val = if output_format == OutputFormat::Json || debug {
        serde_json::to_value(res)?
    } else {
        Value::Null
    };
    Ok((val, md))
}

#[cfg(test)]
mod tests {
    use super::resolve_ansi_color;
    use acdd_core::config::schema::RoadmapColorMode;

    #[test]
    fn resolve_ansi_color_precedence_matrix() {
        let cases = [
            (
                Some(RoadmapColorMode::Always),
                true,
                false,
                RoadmapColorMode::Never,
                true,
            ),
            (
                Some(RoadmapColorMode::Never),
                false,
                true,
                RoadmapColorMode::Always,
                false,
            ),
            (
                Some(RoadmapColorMode::Auto),
                true,
                true,
                RoadmapColorMode::Always,
                false,
            ),
            (
                Some(RoadmapColorMode::Auto),
                false,
                true,
                RoadmapColorMode::Never,
                true,
            ),
            (
                Some(RoadmapColorMode::Auto),
                false,
                false,
                RoadmapColorMode::Always,
                false,
            ),
            (None, true, true, RoadmapColorMode::Always, false),
            (None, false, false, RoadmapColorMode::Always, true),
            (None, false, true, RoadmapColorMode::Never, false),
            (None, false, true, RoadmapColorMode::Auto, true),
            (None, false, false, RoadmapColorMode::Auto, false),
        ];
        for (cli, no_color, tty, cfg, expected) in cases {
            assert_eq!(
                resolve_ansi_color(cli, no_color, tty, cfg),
                expected,
                "cli={cli:?} no_color={no_color} tty={tty} cfg={cfg:?}"
            );
        }
    }
}
