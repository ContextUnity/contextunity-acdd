mod context;
mod gates;
mod lifecycle;

pub(in crate::cli) use context::CliStateOpts;

use super::commands::state::args::StateCommand as Command;
use anyhow::Result;
use serde_json::Value;
use std::path::Path;

pub(in crate::cli) fn dispatch(
    state_ctx: &CliStateOpts<'_>,
    explicit_workflow_ref: Option<String>,
    cli_workflow: Option<&Path>,
    command: Command,
) -> Result<(Value, Option<String>)> {
    let root = state_ctx.services.workspace_root();
    match command {
        cmd @ (Command::Claim { .. }
        | Command::Verify { .. }
        | Command::Submit { .. }
        | Command::ExtendScope { .. }
        | Command::Reopen { .. }
        | Command::Subtask { .. }
        | Command::Blackboard { .. }) => gates::dispatch(state_ctx, root, cmd),
        cmd => lifecycle::dispatch(state_ctx, root, explicit_workflow_ref, cli_workflow, cmd),
    }
}
