//! Trace-span persistence policy for CLI commands (`INV-READ-SURFACES-RESPONSE-ONLY`).

use super::commands::{Command, StateCommand, SwarmCommand};
use acdd_core::subsystems::SubsystemId;
use std::path::Path;

pub(super) fn build_cli_span_guard(
    root: &Path,
    command: &Command,
    state_db: Option<&Path>,
    adapter: &acdd_core::config::Adapter,
    title: &str,
) -> crate::telemetry::SpanGuard {
    let span_worktree = match command {
        Command::State(
            StateCommand::Claim { worktree, .. }
            | StateCommand::Swarm {
                command: SwarmCommand::Claim { worktree, .. },
            }
            | StateCommand::Verify { worktree, .. }
            | StateCommand::Submit { worktree, .. }
            | StateCommand::Tool { worktree, .. },
        ) => worktree.as_deref().unwrap_or(root),
        _ => root,
    };
    let span_ctx = (command.persists_run_span()
        && adapter.modules.is_subsystem_enabled(SubsystemId::State))
    .then(|| {
        // allow-discard: tracing span context is optional
        crate::state_bridge::resolve_worktree_span_context(root, span_worktree, state_db, adapter)
            .ok()
            .flatten()
    })
    .flatten();
    let mut span = crate::telemetry::SpanGuard::from_worktree_context(
        root,
        span_ctx.as_ref(),
        title,
        adapter.retain_traces,
    );
    if span_ctx.is_some() {
        // allow-discard: tracing retention db is optional
        if let Ok(db) = acdd_state::usecases::deps::try_resolve_effective_state_db(root, state_db) {
            span = span.with_state_db(db);
        }
    }
    span
}

impl Command {
    /// Whether this invocation may append a span to the worktree's active run `traces.jsonl`.
    ///
    /// Read-only surfaces persist only under an explicit `--run`/`ACDD_RUN`/`TRACEPARENT` selection;
    /// lifecycle commands always do.
    pub(super) fn persists_run_span(&self) -> bool {
        self.persists_run_span_with(
            ["ACDD_RUN", "TRACEPARENT"]
                .iter()
                .any(|key| std::env::var_os(key).is_some()),
        )
    }

    fn persists_run_span_with(&self, ambient_selector: bool) -> bool {
        let (read_only, run) = match self {
            Self::State(state_cmd) => match state_cmd {
                StateCommand::Status { run }
                | StateCommand::Show { run, .. }
                | StateCommand::Context { run, .. }
                | StateCommand::Next { run, .. } => (true, run.as_deref()),
                StateCommand::Blackboard { action, run, .. } => {
                    (matches!(action.as_str(), "read" | "wait"), run.as_deref())
                }
                StateCommand::Swarm {
                    command: SwarmCommand::Pulse { run, .. } | SwarmCommand::Wait { run, .. },
                } => (true, run.as_deref()),
                StateCommand::Snapshot { action, run, .. } => {
                    (action.as_deref() == Some("list"), run.as_deref())
                }
                StateCommand::List { .. } | StateCommand::Roadmap { .. } => (true, None),
                _ => (false, None),
            },
            Self::Read { .. }
            | Self::Build { .. }
            | Self::Scan { .. }
            | Self::Delta { .. }
            | Self::Ast { .. }
            | Self::Search(_)
            | Self::Lint(_)
            | Self::Score(_)
            | Self::Query { .. }
            | Self::Docs { .. }
            | Self::Guide { .. }
            | Self::Validate { .. } => (true, None),
            _ => (false, None),
        };
        !read_only || run.is_some() || ambient_selector
    }
}

#[cfg(test)]
mod tests {
    use crate::cli::commands::Cli;
    use clap::Parser;

    #[test]
    fn read_only_commands_persist_spans_only_with_explicit_selection() {
        let rows: &[(&[&str], bool, bool)] = &[
            (&["acdd", "claim"], true, true),
            (&["acdd", "status"], false, true),
            (&["acdd", "status", "--run", "r1"], true, true),
            (&["acdd", "query", "overview"], false, true),
            (&["acdd", "read", "src/lib.rs"], false, true),
            (&["acdd", "blackboard", "--action", "read"], false, true),
            (
                &["acdd", "blackboard", "--action", "read", "--run", "r1"],
                true,
                true,
            ),
            (&["acdd", "blackboard", "--action", "post"], true, true),
            (&["acdd", "blackboard", "--action", "wait"], false, true),
            (&["acdd", "swarm", "pulse"], false, true),
            (&["acdd", "swarm", "pulse", "--run", "r1"], true, true),
            (&["acdd", "swarm", "wait", "--timeout", "1"], false, true),
            (&["acdd", "swarm", "claim", "--worker", "w"], true, true),
            (&["acdd", "snapshot", "list"], false, true),
            (&["acdd", "snapshot", "list", "--run", "r1"], true, true),
            (&["acdd", "snapshot", "save"], true, true),
        ];
        for (args, bare, ambient) in rows {
            let command = Cli::parse_from(*args).command.expect("subcommand");
            assert_eq!(command.persists_run_span_with(false), *bare, "{args:?}");
            assert!(command.persists_run_span_with(true) == *ambient, "{args:?}");
        }
    }
}
