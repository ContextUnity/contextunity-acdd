mod args;
mod ctx;
mod dispatch_code;
mod dispatch_state;
mod docs_check;
mod hooks;
mod lint;
mod paths;
/// Sends a reload signal to running MCP servers.
pub mod reload;
mod score;
mod span_policy;
mod state_input;
/// Fail-fast ACDD profile and spec validation.
mod validate;

use args::Cli;
pub(crate) use args::{Command, DocsCommand, QueryCommand, SwarmCommand};

use crate::{
    engine::{guide, init},
    format::{self, OperationKind, OutputFormat},
    state_bridge::InvocationSettings,
};
use acdd_core::errors::{AcddError, ErrorCode};
use acdd_core::subsystems::{PresentationKey, SubsystemId, ToolId};
use acdd_index::pipeline as writer;
use anyhow::{bail, Result};
use serde_json::Value;
use std::io;
use std::path::{Path, PathBuf};

fn guide_title(mcp: bool) -> &'static str {
    if mcp {
        ToolId::AcddGuide.as_str()
    } else {
        "acdd guide"
    }
}

fn command_presentation(command: &Command) -> (OperationKind, &'static str, Option<bool>) {
    use PresentationKey as P;
    use ToolId as T;
    match command {
        Command::Init { .. } => (OperationKind::General, P::Init.as_str(), None),
        Command::Start { .. }
        | Command::Draft { .. }
        | Command::Status { .. }
        | Command::List { .. }
        | Command::Show { .. }
        | Command::Next { .. }
        | Command::Context { .. }
        | Command::Roadmap { .. }
        | Command::ExtendScope { .. }
        | Command::Reopen { .. }
        | Command::Sync { .. }
        | Command::Subtask { .. }
        | Command::Clear { .. }
        | Command::Snapshot { .. }
        | Command::Run { .. }
        | Command::Tool { .. } => (OperationKind::Task, T::AcddState.as_str(), None),
        Command::Claim { .. } => (OperationKind::Task, T::AcddClaim.as_str(), None),
        Command::Verify { .. } => (OperationKind::Task, T::AcddVerify.as_str(), None),
        Command::Submit { .. } => (OperationKind::Task, T::AcddSubmit.as_str(), None),
        Command::Blackboard { .. } => (OperationKind::Task, T::AcddBlackboard.as_str(), None),
        Command::Swarm { command } => match command {
            SwarmCommand::Claim { .. } => (OperationKind::Task, P::Swarm.as_str(), None),
            SwarmCommand::Pulse { .. } | SwarmCommand::Wait { .. } => {
                (OperationKind::Task, P::Swarm.as_str(), Some(true))
            }
        },
        Command::Read { .. } => (OperationKind::Navigation, T::AcddRead.as_str(), None),
        Command::Guide { mcp, .. } => (OperationKind::Guide, guide_title(*mcp), None),
        Command::Ast { .. } => (OperationKind::Navigation, T::AstGrepSearch.as_str(), None),
        Command::Search(_) => (OperationKind::Navigation, T::AcddSearch.as_str(), None),
        Command::Lint(_) => (OperationKind::Navigation, T::CodeMapLint.as_str(), None),
        Command::Score(_) => (OperationKind::Navigation, T::CodeMapAnalyze.as_str(), None),
        Command::Query {
            command: QueryCommand::Sql { .. },
        } => (OperationKind::Sql, T::CodeMapQuery.as_str(), None),
        Command::Query { command } => match command {
            QueryCommand::Run { .. } => (OperationKind::Navigation, T::CodeMapQuery.as_str(), None),
            QueryCommand::Analyze { .. } => {
                (OperationKind::Navigation, T::CodeMapAnalyze.as_str(), None)
            }
            QueryCommand::Overview { .. } => {
                (OperationKind::Navigation, T::CodeMapOverview.as_str(), None)
            }
            QueryCommand::Inspect { .. } => (
                OperationKind::Navigation,
                T::CodeMapInspect.as_str(),
                Some(false),
            ),
            QueryCommand::Search { .. } => (OperationKind::Navigation, P::Search.as_str(), None),
            QueryCommand::Tests { .. } => (OperationKind::Navigation, P::Tests.as_str(), None),
            QueryCommand::Impact { .. } => {
                (OperationKind::Navigation, T::CodeMapImpact.as_str(), None)
            }
            QueryCommand::Explain { .. } => (
                OperationKind::Navigation,
                T::CodeMapExplain.as_str(),
                Some(true),
            ),
            QueryCommand::Remove { .. } => {
                (OperationKind::Navigation, P::ProveRemoval.as_str(), None)
            }
            QueryCommand::Sql { .. } => unreachable!(),
        },
        Command::Docs { command } => match command {
            DocsCommand::Check => (OperationKind::General, "docs check", None),
            DocsCommand::Search { .. } => (OperationKind::Navigation, P::SearchDocs.as_str(), None),
            DocsCommand::Get { .. } => (OperationKind::Navigation, T::GetDoc.as_str(), None),
        },
        Command::Build { .. } => (OperationKind::General, "build result", None),
        Command::Scan { .. } => (OperationKind::General, "scan result", None),
        Command::Delta { .. } => (OperationKind::General, "delta result", None),
        Command::Validate { .. } => (OperationKind::Task, "validate result", None),
        Command::Reload => (OperationKind::General, "reload result", None),
        Command::Hook(_) => (OperationKind::General, "hook result", None),
        Command::Serve => (OperationKind::General, "server", None),
        Command::Exec { .. } => (OperationKind::Task, P::Exec.as_str(), None),
    }
}

fn command_discovery(command: &Command) -> Option<format::DiscoveryKind> {
    match command {
        Command::Ast { .. } => Some(format::DiscoveryKind::Ast),
        Command::Search(_) => Some(format::DiscoveryKind::Search),
        Command::Query { command } => match command {
            QueryCommand::Overview { .. } => Some(format::DiscoveryKind::Overview),
            QueryCommand::Inspect { .. } => Some(format::DiscoveryKind::Inspect),
            QueryCommand::Run { operation, .. } if operation.trim() == "inspect" => {
                Some(format::DiscoveryKind::Inspect)
            }
            QueryCommand::Search { .. } => Some(format::DiscoveryKind::Search),
            _ => None,
        },
        _ => None,
    }
}

fn command_root(global: Option<&Path>, positional: Option<&Path>) -> Result<PathBuf> {
    let global = global.map(acdd_core::fs::canonicalize_path).transpose()?;
    let positional = positional
        .map(acdd_core::fs::canonicalize_path)
        .transpose()?;
    if let (Some(global), Some(positional)) = (&global, &positional) {
        if global != positional {
            bail!(
                "conflicting workspace roots: --root {} and positional {}",
                global.display(),
                positional.display()
            );
        }
    }
    Ok(positional
        .or(global)
        .unwrap_or(acdd_core::fs::canonicalize_path(&std::env::current_dir()?)?))
}

fn cli_command_line() -> String {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if args.is_empty() {
        "serve".to_string()
    } else {
        args.join(" ")
    }
}

fn write_output(output: &mut dyn io::Write, text: &str) -> Result<()> {
    if let Err(e) = writeln!(output, "{text}") {
        if e.kind() == io::ErrorKind::BrokenPipe {
            return Ok(());
        }
        return Err(e.into());
    }
    Ok(())
}

#[derive(Default)]
struct CliRunSources {
    root_from_cli: bool,
    run_from_cli: bool,
    stdout_is_tty: bool,
    env_workspace_root: Option<PathBuf>,
    env_worktree: Option<PathBuf>,
}

fn non_empty_env_path(key: &str) -> Option<PathBuf> {
    std::env::var_os(key)
        .filter(|v| !v.is_empty())
        .map(PathBuf::from)
}

fn exit_on_cli_error(error: anyhow::Error) -> Result<()> {
    if let Some(acdd_err) = AcddError::from_anyhow(&error) {
        eprintln!("{error:#}");
        std::process::exit(acdd_err.exit_code());
    }
    match crate::state_bridge::budget_exhaustion_hint(&error) {
        Some(hint) => Err(anyhow::anyhow!("{hint}")),
        None => Err(error),
    }
}

/// Parses CLI arguments from the process environment and executes the selected command.
pub async fn run_from_env() -> Result<()> {
    crate::state_bridge::compiled_subsystems().install_compiled();
    use clap::{parser::ValueSource, CommandFactory, FromArgMatches};
    let matches = Cli::command().get_matches();
    let root_from_cli = matches.value_source("root") == Some(ValueSource::CommandLine);
    let mut run_from_cli = false;
    let mut cur_sub = matches.subcommand();
    while let Some((_, sub)) = cur_sub {
        if sub.ids().any(|id| id == "run")
            && sub.value_source("run") == Some(ValueSource::CommandLine)
        {
            run_from_cli = true;
            break;
        }
        cur_sub = sub.subcommand();
    }
    let cli = Cli::from_arg_matches(&matches)?;
    let sources = CliRunSources {
        root_from_cli,
        run_from_cli,
        stdout_is_tty: std::io::IsTerminal::is_terminal(&io::stdout()),
        env_workspace_root: (!root_from_cli)
            .then(|| non_empty_env_path("ACDD_WORKSPACE_ROOT"))
            .flatten(),
        env_worktree: (!root_from_cli)
            .then(|| non_empty_env_path("ACDD_WORKTREE"))
            .flatten(),
    };
    cli.run(sources).await
}

/// Parses `argv` and runs it against `output` for `test-support` output-failure contracts.
#[cfg(any(test, feature = "test-support"))]
pub async fn run_argv_with_writer<W: io::Write>(argv: &[&str], output: &mut W) -> Result<()> {
    use clap::Parser;
    Cli::try_parse_from(argv)?.run_with_writer(output).await
}

impl Cli {
    /// Run the parsed CLI command and terminate with canonical `AcddError` exit codes (`2`/`3`/`4`).
    async fn run(self, sources: CliRunSources) -> Result<()> {
        match self.run_inner(&mut io::stdout(), None, &sources).await {
            Ok(Some(code)) if code != 0 => std::process::exit(code),
            Ok(_) => Ok(()),
            Err(error) => exit_on_cli_error(error),
        }
    }

    /// Runs CLI dispatch and formatting with a caller-provided output writer.
    #[cfg(any(test, feature = "test-support"))]
    async fn run_with_writer<W: io::Write>(self, output: &mut W) -> Result<()> {
        let sources = CliRunSources {
            root_from_cli: self.root.is_some(),
            run_from_cli: std::env::var_os("ACDD_RUN").is_none(),
            env_worktree: self
                .root
                .is_none()
                .then(|| non_empty_env_path("ACDD_WORKTREE"))
                .flatten(),
            ..CliRunSources::default()
        };
        self.run_inner(output, None, &sources).await?;
        Ok(())
    }

    async fn run_inner(
        mut self,
        output: &mut dyn io::Write,
        cache_dir: Option<&Path>,
        sources: &CliRunSources,
    ) -> Result<Option<i32>> {
        let effective_root = self
            .root
            .clone()
            .filter(|p| !p.as_os_str().is_empty())
            .or_else(|| sources.env_worktree.clone())
            .or_else(|| {
                self.root
                    .is_none()
                    .then(|| non_empty_env_path("ACDD_WORKTREE"))
                    .flatten()
            });
        adjust_delta_positional_arg(effective_root.as_deref(), self.command.as_mut());
        if let Some(Command::Exec {
            ref run,
            ref worker,
            ref command,
        }) = self.command
        {
            let cwd = std::env::current_dir()?;
            let explicit_cli_root = sources
                .root_from_cli
                .then_some(self.root.as_deref())
                .flatten();
            let target =
                crate::state_bridge::resolve_exec_target(&crate::state_bridge::ExecResolveInput {
                    explicit_cli_root,
                    env_workspace_root: sources.env_workspace_root.as_deref(),
                    env_worktree: sources.env_worktree.as_deref(),
                    explicit_config: self.config.as_deref(),
                    explicit_state_db: self.state_db.as_deref(),
                    worker: worker.as_deref(),
                    run_selector: run.as_deref(),
                    run_from_cli: sources.run_from_cli,
                    cwd: &cwd,
                })?;
            let Some((program, args)) = command.split_first() else {
                bail!("exec requires a program and optional arguments after '--'");
            };
            let wt_str = target.worktree.to_string_lossy();
            let run_env = target.run_id.as_ref().map(|r| r.as_str());
            let code = acdd_core::platform::sys::run_inherited_in_dir(
                program,
                args,
                &target.worktree,
                &[
                    ("ACDD_WORKSPACE_ROOT", Some(wt_str.as_ref())),
                    ("ACDD_WORKTREE", Some(wt_str.as_ref())),
                    ("ACDD_RUN", run_env),
                ],
            )
            .map_err(|err| anyhow::anyhow!("failed to execute '{program}': {err}"))?;
            return Ok(Some(code));
        }
        if matches!(self.command.as_ref(), Some(Command::Snapshot { .. })) {
            if let Some(root) = effective_root.as_deref() {
                acdd_core::fs::confined_dirs::check_git_entry_no_symlinks(root)
                    .map_err(|e| anyhow::anyhow!(e))?;
            }
        }
        let positional_root = match self.command.as_ref() {
            Some(
                Command::Build { workspace_root, .. }
                | Command::Scan { workspace_root, .. }
                | Command::Delta { workspace_root, .. },
            ) => workspace_root.as_deref(),
            _ => None,
        };
        let root = match command_root(effective_root.as_deref(), positional_root) {
            Ok(root) => root,
            Err(error) => {
                if matches!(
                    self.command.as_ref(),
                    Some(Command::Docs {
                        command: DocsCommand::Check
                    })
                ) {
                    docs_check::check(
                        effective_root.as_deref().unwrap_or_else(|| Path::new(".")),
                        &acdd_core::config::Adapter::default(),
                        &acdd_index::lint_config::LintConfig::default(),
                        OutputFormat::from(self.format),
                        output,
                    )?;
                    return Ok(None);
                }
                return Err(error);
            }
        };

        // `init` and `guide init` must work even before `.acdd/workflows/default.yaml` exists.
        if let Some(Command::Init {
            force,
            hooks,
            mode,
            dry_run,
        }) = self.command.as_ref()
        {
            let (result, failed) = match hooks {
                Some(target) => hooks::install_hooks(&root, *target, *mode, *dry_run),
                None => (init::initialize(&root, *force)?, 0),
            };
            let formatted = match hooks {
                Some(_) if OutputFormat::from(self.format) != OutputFormat::Json => {
                    hooks::render_install(&result)
                }
                _ => format::render_for_operation(
                    &result,
                    OutputFormat::from(self.format),
                    PresentationKey::Init.as_str(),
                    None,
                    OperationKind::General,
                ),
            };
            writeln!(output, "{formatted}")?;
            anyhow::ensure!(failed == 0, "{failed} hook config(s) could not be merged");
            return Ok(None);
        }
        if let Some(Command::Guide { topic, force, mcp }) = self.command.as_ref() {
            if topic.trim() == "init" {
                let result = guide::run(&root, topic, *force)?;
                let formatted = format::render_for_operation(
                    &result,
                    OutputFormat::from(self.format),
                    guide_title(*mcp),
                    None,
                    OperationKind::Guide,
                );
                writeln!(output, "{formatted}")?;
                return Ok(None);
            }
        }

        // `validate` handles potentially broken configs/workflows directly without ResolvedPaths pre-failing,
        // while still failing closed with `FEATURE_DISABLED` when `spec` is disabled on a valid config.
        if let Some(Command::Validate { path }) = &self.command {
            self.run_validate(&root, path.as_deref(), output)?;
            return Ok(None);
        }

        if matches!(self.command.as_ref(), Some(Command::Hook(_))) && !hooks::is_active(&root) {
            return Ok(None);
        }
        let workflow_at_root = match &self.command {
            Some(Command::Start {
                specs,
                worktree_path: Some(_),
                ..
            }) if !specs.is_empty() => None,
            Some(Command::Hook(_)) => None,
            _ => self.workflow.as_deref(),
        };
        let settings =
            paths::ResolvedPaths::resolve(&root, self.config.as_deref(), workflow_at_root)?;
        self.run_selected(
            output,
            cache_dir,
            root,
            effective_root.as_deref(),
            settings,
            sources,
        )
        .await?;
        Ok(None)
    }

    fn run_validate(
        &self,
        root: &Path,
        path: Option<&Path>,
        output: &mut dyn io::Write,
    ) -> Result<()> {
        let explicit_config = self.config.as_deref().map(|p| root.join(p));
        let modules = acdd_core::config::load_adapter_report(root, explicit_config.as_deref()) // allow-discard: validate reports config errors itself
            .ok()
            .map(|report| report.adapter.modules);
        if modules
            .as_ref()
            .is_some_and(|m| !m.is_subsystem_enabled(SubsystemId::Spec))
        {
            return Err(AcddError::new(
                ErrorCode::FeatureDisabled,
                "FEATURE_DISABLED: 'spec' subsystem is disabled in modules:",
            )
            .into());
        }
        let explicit_workflow = self
            .workflow
            .as_deref()
            .map(|p| p.to_string_lossy().into_owned());
        let mut result = validate::run_with_options(
            root,
            path,
            explicit_config.as_deref(),
            explicit_workflow.as_deref(),
        )?;
        if let Some(names) = modules.and_then(|m| m.compiled_out_names()) {
            result["compiled_out"] = serde_json::json!(names);
        }
        let formatted = format::render_for_operation(
            &result,
            OutputFormat::from(self.format),
            "validate result",
            None,
            OperationKind::Task,
        );
        writeln!(output, "{formatted}")?;
        if result.get("valid").and_then(Value::as_bool) != Some(false) {
            return Ok(());
        }
        let has_non_spec_err = result["diagnostics"]
            .as_array()
            .into_iter()
            .flatten()
            .any(|d| {
                d["status"] == "fail"
                    && d["code"]
                        .as_str()
                        .is_some_and(|c| c != ErrorCode::SpecSchemaInvalid.as_str())
            });
        let code = if has_non_spec_err {
            ErrorCode::WorkflowSchemaInvalid
        } else {
            ErrorCode::SpecSchemaInvalid
        };
        Err(AcddError::new(
            code,
            "VALIDATION_FAILED: one or more documents failed validation",
        )
        .into())
    }

    async fn run_selected(
        self,
        output: &mut dyn io::Write,
        cache_dir: Option<&Path>,
        root: PathBuf,
        effective_root: Option<&Path>,
        settings: paths::ResolvedPaths,
        sources: &CliRunSources,
    ) -> Result<()> {
        let db = acdd_core::config::resolve_code_db_path(&root, self.db.as_deref());
        let state_db = self.state_db.as_ref().map(|path| root.join(path));
        let workflow_argument = self.workflow.as_ref().map(|path| root.join(path));
        let output_format = OutputFormat::from(self.format);
        let command = self.command.unwrap_or(Command::Serve);
        if matches!(
            &command,
            Command::Docs {
                command: DocsCommand::Check
            }
        ) {
            if !settings
                .adapter
                .modules
                .is_subsystem_enabled(SubsystemId::Docs)
            {
                return Err(AcddError::new(
                    ErrorCode::FeatureDisabled,
                    "FEATURE_DISABLED: 'docs' module is disabled in modules:",
                )
                .into());
            }
            return docs_check::check(
                &root,
                &settings.adapter,
                &settings.lint,
                output_format,
                output,
            );
        }

        let (operation, title, explain) = command_presentation(&command);
        let discovery = command_discovery(&command);
        let paths::ResolvedPaths {
            adapter,
            lint,
            config: explicit_config,
            workflow_ref: explicit_workflow_ref,
            ..
        } = settings;

        // Hooks are strictly read-only: no telemetry span, trace file, or services are created.
        if let Command::Hook(args) = &command {
            let target_root = effective_root
                .map(std::path::absolute)
                .transpose()?
                .unwrap_or_else(|| root.clone());
            let env = hooks::HookEnv {
                root: &root,
                target_root: &target_root,
                db: &db,
                state_db: state_db.as_deref(),
                adapter: &adapter,
                lint: &lint,
            };
            return hooks::run(&env, args, output);
        }
        let mut span = build_cli_span_guard(&root, &command, state_db.as_deref(), &adapter, title);
        let checkout_root = effective_root.map(std::path::absolute).transpose()?;
        let adapter_arc = std::sync::Arc::new(adapter);
        let adapter = adapter_arc.as_ref();
        let explicit_db = self.db.as_ref().map(|_| db.clone());
        let services = crate::state_bridge::WorkspaceServices::new(
            root.clone(),
            checkout_root.clone().unwrap_or_else(|| root.clone()),
            state_db.clone(),
            explicit_db,
            std::sync::Arc::clone(&adapter_arc),
            std::sync::Arc::new(lint),
        )?;
        let state_ctx = dispatch_state::CliStateOpts {
            services: &services,
            root_from_cli: sources.root_from_cli,
            run_from_cli: sources.run_from_cli,
            explicit_config: self.config.is_some(),
            stdout_is_tty: sources.stdout_is_tty,
            output_format,
            title,
        };
        let code_ctx = ctx::CliCodeCtx {
            services: &services,
            root: &root,
            db: &db,
            has_explicit_db: self.db.is_some(),
            state_db: state_db.as_deref(),
            adapter,
            explicit_config: explicit_config.as_deref(),
            has_explicit_config: self.config.is_some(),
            cache_dir,
            output_format,
            query_mode: Default::default(),
        };

        let is_live_edit_lint = matches!(&command, Command::Lint(args) if args.live_edit.is_some());
        let exec_result: Result<(Value, Option<String>)> = (|| async {
            match command {
                Command::Init { .. }
                | Command::Validate { .. }
                | Command::Exec { .. }
                | Command::Hook(_) => {
                    unreachable!("handled prior to run_selected")
                }
                Command::Serve => {
                    writer::validate_code_map_target(&root, &db, explicit_config.as_deref())?;
                    let invocation = InvocationSettings {
                        root: root.clone(),
                        config: explicit_config.clone(),
                        workflow: workflow_argument,
                        state_db: state_db.clone(),
                        code_db: db.clone(),
                    };
                    crate::mcp::server::serve_with_state_config(
                        root.clone(),
                        db.clone(),
                        cache_dir.map(Path::to_path_buf),
                        Some(invocation),
                    )
                    .await?;
                    Ok((Value::Null, Some(String::new())))
                }
                Command::Reload => Ok((reload::run()?, None)),
                Command::Guide { topic, force, mcp } => {
                    let snapshot = (topic.trim() == "lint")
                        .then(|| services.open_strict_readonly_codemap())
                        .transpose()?
                        .flatten();
                    let reader = snapshot.as_ref().map(|session| session.reader());
                    Ok((
                        guide::run_with_adapter_mode(
                            &root,
                            &topic,
                            force,
                            !mcp,
                            adapter,
                            services.lint(),
                            reader,
                        )?,
                        None,
                    ))
                }
                cmd @ (Command::Read { .. }
                | Command::Build { .. }
                | Command::Scan { .. }
                | Command::Delta { .. }
                | Command::Ast { .. }
                | Command::Search(_)
                | Command::Lint(_)
                | Command::Score(_)
                | Command::Query { .. }
                | Command::Docs { .. }) => dispatch_code::dispatch(&code_ctx, cmd),
                cmd => dispatch_state::dispatch(
                    &state_ctx,
                    explicit_workflow_ref,
                    self.workflow.as_deref(),
                    cmd,
                ),
            }
        })()
        .await;

        let (mut result, pre_rendered) = match exec_result {
            Ok(pair) => {
                span.set_status("ok");
                span.finish_async().await;
                pair
            }
            Err(err) => {
                let code = AcddError::from_anyhow(&err).map(AcddError::effective_diag_code);
                span.set_error(code, &err.to_string());
                span.finish_async().await;
                return Err(err);
            }
        };
        let operation = match code_ctx.query_mode.get() {
            Some(crate::state_bridge::QueryMode::Sql) => OperationKind::Sql,
            _ => operation,
        };

        if let Some(text) = pre_rendered {
            if text.is_empty() && (title == "server" || is_live_edit_lint) {
                return Ok(());
            }
            if adapter.debug {
                crate::telemetry::log_cli(&root, &cli_command_line(), None, &result);
            }
            return write_output(output, &text);
        }

        if output_format == OutputFormat::Markdown
            && (adapter.response.file_uris
                || adapter.response.detail == acdd_core::response::Detail::Full)
        {
            format::attach_response_presentation_uris(
                &root,
                adapter,
                &mut result,
                title,
                operation,
                discovery,
            );
        }
        let lint_errors = (title == ToolId::CodeMapLint.as_str())
            .then(|| result.pointer("/summary/errors").and_then(Value::as_u64))
            .flatten()
            .filter(|&e| e > 0);
        let opts = format::PresentationOptions {
            output_format,
            operation,
            title,
            explain,
            discovery,
        };
        let formatted = format_cli_result(&root, adapter, result, opts)?;
        write_output(output, &formatted)?;
        if let Some(errors) = lint_errors {
            bail!("lint found {errors} error(s)");
        }
        Ok(())
    }
}

fn build_cli_span_guard(
    root: &Path,
    command: &Command,
    state_db: Option<&Path>,
    adapter: &acdd_core::config::Adapter,
    title: &str,
) -> crate::telemetry::SpanGuard {
    let span_worktree = match command {
        Command::Claim { worktree, .. }
        | Command::Swarm {
            command: SwarmCommand::Claim { worktree, .. },
        }
        | Command::Verify { worktree, .. }
        | Command::Submit { worktree, .. }
        | Command::Tool { worktree, .. } => worktree.as_deref().unwrap_or(root),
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

fn adjust_delta_positional_arg(effective_root: Option<&Path>, command: Option<&mut Command>) {
    let Some(Command::Delta {
        workspace_root,
        modified_files,
        ..
    }) = command
    else {
        return;
    };
    let (Some(root_arg), Some(first)) = (effective_root, workspace_root.as_ref()) else {
        return;
    };
    let is_explicit_dir = first == Path::new(".")
        || first == Path::new("..")
        || first.is_dir()
        || root_arg.join(first).is_dir();
    if first.is_relative() && !is_explicit_dir {
        if let Some(file) = workspace_root.take() {
            modified_files.insert(0, file);
        }
    }
}

fn format_cli_result(
    root: &Path,
    adapter: &acdd_core::config::Adapter,
    mut result: Value,
    opts: format::PresentationOptions<'_>,
) -> Result<String> {
    if opts.title == ToolId::AcddRead.as_str() {
        let debug_snapshot = adapter.debug.then(|| result.clone());
        let budget = adapter
            .response
            .max_output_bytes
            .clamp(1024, acdd_core::response::MAX_OUTPUT_BYTES)
            .saturating_sub(256);
        let text = match format::present_value_bounded(result, budget, opts, &str::len) {
            format::BoundedPresentation::Ok(text) => text,
            format::BoundedPresentation::AstDiagnostic(err)
            | format::BoundedPresentation::Oversized(err) => bail!("{err}"),
        };
        if let Some(debug_result) = debug_snapshot {
            crate::telemetry::log_cli(root, &cli_command_line(), None, &debug_result);
        }
        Ok(text)
    } else {
        format::compact(&mut result, opts.operation, opts.explain);
        let formatted = format::render_for_operation(
            &result,
            opts.output_format,
            opts.title,
            opts.discovery,
            opts.operation,
        );
        if adapter.debug {
            crate::telemetry::log_cli(root, &cli_command_line(), None, &result);
        }
        Ok(formatted)
    }
}

#[cfg(test)]
mod tests {
    use super::Cli;
    use acdd_core::errors::{AcddError, ErrorCode};
    use acdd_core::subsystems::ToolId;
    use clap::Parser;

    #[test]
    fn cli_exit_codes_flat_dispatch_and_state_engine_config() {
        // 1. Exact ErrorCode -> exit code mapping (v7 §4.3: 2/3/4)
        let exit_cases = [
            (ErrorCode::ConfigMigrationRequired, 2),
            (ErrorCode::WorkflowSchemaInvalid, 2),
            (ErrorCode::SpecSchemaInvalid, 2),
            (ErrorCode::TaskAlreadyClaimed, 3),
            (ErrorCode::OutOfScopeChanges, 3),
            (ErrorCode::GateVerificationFailed, 4),
            (ErrorCode::BackendConflict, 4),
        ];
        for (code, expected) in exit_cases {
            assert_eq!(
                AcddError::new(code, "test").exit_code(),
                expected,
                "{code:?}"
            );
        }

        // 2. Flat CLI subcommand parsing preserves Cli/Command AST & removes legacy trees
        for args in [
            vec!["acdd", "init"],
            vec!["acdd", "start", "AUD-001", "AC-006"],
            vec!["acdd", "start", "--goal", "ship feature", "--name", "m1"],
            vec![
                "acdd",
                "start",
                "--goal",
                "ship feature",
                "--name",
                "m1",
                "--workflow",
                "code",
            ],
            vec!["acdd", "draft", "milestones", "my-slug"],
            vec![
                "acdd",
                "draft",
                "milestones",
                "my-slug",
                "--workflow",
                "code",
            ],
            vec!["acdd", "status", "--run", "m1"],
            vec!["acdd", "list"],
            vec!["acdd", "show", "--run", "m1"],
            vec!["acdd", "next", "--run", "m1"],
            vec!["acdd", "roadmap"],
            vec![
                "acdd",
                "roadmap",
                "--spec",
                "milestones",
                "--format",
                "json",
            ],
            vec!["acdd", "claim", "t1.build", "--run", "m1", "--worker", "w1"],
            vec!["acdd", "verify", "t1.build", "--run", "m1"],
            vec![
                "acdd", "submit", "t1.build", "--run", "m1", "--action", "pass",
            ],
            vec![
                "acdd",
                "extend-scope",
                "t1.build",
                "--run",
                "m1",
                "--path",
                "src/a.rs",
                "--reason",
                "need helper",
            ],
            vec!["acdd", "reopen", "t1.build", "--run", "m1"],
            vec!["acdd", "sync", "--run", "m1"],
            vec!["acdd", "sync", "--run", "m1", "--rebind-workflow"],
            vec![
                "acdd",
                "subtask",
                "t1",
                "s1",
                "--run",
                "m1",
                "--status",
                "completed",
                "--evidence",
                "ok",
            ],
            vec!["acdd", "blackboard", "--run", "m1", "--action", "read"],
            vec!["acdd", "snapshot", "list"],
            vec!["acdd", "clear", "--run", "m1"],
            vec!["acdd", "run", "--run", "m1"],
            vec!["acdd", "tool", "code_extra"],
            vec!["acdd", "validate"],
        ] {
            assert!(
                Cli::try_parse_from(&args).is_ok(),
                "failed to parse {args:?}"
            );
        }
        for legacy in [
            vec!["acdd", "milestone", "list"],
            vec!["acdd", "plan", "list"],
            vec!["acdd", "workflow", "list"],
            vec!["acdd", "task", "list"],
            vec!["acdd", "checkpoint", "save"],
            vec!["acdd", "migrate"],
        ] {
            assert!(
                Cli::try_parse_from(&legacy).is_err(),
                "legacy cmd should be removed: {legacy:?}"
            );
        }
        let snap_legacy =
            Cli::try_parse_from(["acdd", "snapshot", "snap1", "--run", "m1"]).unwrap();
        let mut sink = Vec::new();
        assert!(tokio::runtime::Runtime::new()
            .unwrap()
            .block_on(snap_legacy.run_with_writer(&mut sink))
            .is_err());

        // 3. Default `.acdd/state.sqlite` keeps `state_db_override == None` (enabling `state.bak.sqlite`) even from linked worktrees,
        // and `code_db_path` is populated iff `code || docs` is enabled (#25).
        let vroot = std::path::Path::new("/nonexistent/acdd-ut-cli-root");
        let cfg_default = acdd_core::config::Adapter::default();
        let eng_default =
            crate::state_bridge::state_engine_config(vroot, vroot, None, None, &cfg_default)
                .unwrap();
        assert!(eng_default.state_db_override.is_none());
        assert_eq!(
            eng_default.code_db_path,
            Some(acdd_core::config::resolve_code_db_path(vroot, None))
        );
        let cfg_minimal = acdd_core::config::Adapter {
            modules: acdd_core::subsystems::SubsystemRegistry {
                preset: acdd_core::subsystems::SubsystemPreset::Minimal,
                ..Default::default()
            },
            ..Default::default()
        };
        let eng_minimal =
            crate::state_bridge::state_engine_config(vroot, vroot, None, None, &cfg_minimal)
                .unwrap();
        assert_eq!(eng_minimal.code_db_path, None);
        let custom_db = std::path::Path::new(".acdd/custom.sqlite");
        let eng_custom = crate::state_bridge::state_engine_config(
            vroot,
            vroot,
            Some(custom_db),
            None,
            &cfg_default,
        )
        .unwrap();
        assert_eq!(eng_custom.state_db_override, Some(vroot.join(custom_db)));
    }

    #[test]
    fn cli_guide_examples_and_core_subcommands_parse_via_clap() {
        // Verify guide CLI examples and core subcommands parse cleanly via Clap.
        for args in [
            vec!["start", "--goal", "Test ephemeral run", "--in-place"],
            vec!["run", "--jobs", "2"],
            vec!["verify", "t1.build", "--test", "tests/seam.rs::case"],
            vec![
                "subtask",
                "t1",
                "slice",
                "--status",
                "completed",
                "--evidence",
                "observed-command",
            ],
            vec!["read", "--selector", "ExampleSym"],
            vec!["read", "--selector", "ExampleSym", "--path", "src/lib.rs"],
            vec![
                "read", "--mode", "search", "--query", "needle", "--path", "src",
            ],
            vec!["query", "search", "parse*", "--path", "src/"],
            vec![
                "query",
                "run",
                "duplicates",
                "--level",
                "symbol",
                "--path",
                "src",
            ],
            vec!["docs", "get", "README.md", "--detail", "compact"],
        ] {
            assert!(Cli::try_parse_from(std::iter::once("acdd").chain(args)).is_ok());
        }
        let dup_cli =
            Cli::try_parse_from(["acdd", "query", "run", "duplicates", "--path", "src"]).unwrap();
        match dup_cli.command {
            Some(super::Command::Query {
                command: super::QueryCommand::Run { min_lines, .. },
            }) => assert_eq!(min_lines, None),
            other => panic!("expected QueryCommand::Run, got {other:?}"),
        }
    }

    #[test]
    fn cli_lint_eval_and_fix_formatting_contract() {
        let eval_cli = Cli::try_parse_from(["acdd", "lint", "eval", "--rule", "R1,R2"]).unwrap();
        match eval_cli.command {
            Some(super::Command::Lint(super::lint::LintArgs {
                subcommand: Some(crate::cli::lint::LintCommand::Eval { rule }),
                target,
                ..
            })) => {
                assert_eq!(target, None);
                assert_eq!(rule, Some(vec!["R1".to_owned(), "R2".to_owned()]));
            }
            other => panic!("expected LintCommand::Eval, got {other:?}"),
        }
        let target_cli = Cli::try_parse_from(["acdd", "lint", "src/cli"]).unwrap();
        match target_cli.command {
            Some(super::Command::Lint(super::lint::LintArgs {
                subcommand: None,
                target,
                ..
            })) => assert_eq!(target.as_deref(), Some("src/cli")),
            other => panic!("expected lint target, got {other:?}"),
        }
        assert!(Cli::try_parse_from(["acdd", "lint", "--no-baseline"]).is_ok());
        for conflict in ["--staged", "--changed", "--list-rules", "--write-allow"] {
            assert!(Cli::try_parse_from(["acdd", "lint", "--no-baseline", conflict]).is_err());
        }

        let lint_val = serde_json::json!({
            "mode": "lint",
            "target": "",
            "categories": ["arch"],
            "minimum_severity": "warn",
            "summary": { "total": 2, "errors": 1, "warnings": 1, "rules_evaluated": 2 },
            "items": [
                {
                    "severity": "error",
                    "category": "arch",
                    "rule_id": "R1",
                    "path": "src/a.rs",
                    "line": 1,
                    "message": "bad",
                    "fix": "Use canonical helper."
                },
                {
                    "severity": "warn",
                    "category": "arch",
                    "rule_id": "R2",
                    "path": "src/b.rs",
                    "line": 2,
                    "message": "warn only"
                }
            ]
        });
        let md = crate::format::render_for_operation(
            &lint_val,
            crate::format::OutputFormat::Markdown,
            ToolId::CodeMapLint.as_str(),
            None,
            crate::format::OperationKind::Navigation,
        );
        assert!(md.contains("  - **Fix:** Use canonical helper."));
        assert_eq!(md.matches("**Fix:**").count(), 1);
    }
}
