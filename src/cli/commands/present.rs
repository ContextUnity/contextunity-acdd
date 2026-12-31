//! CLI presentation metadata, bounded result rendering, and stdout helpers.

use crate::format::{self, OutputFormat};
use acdd_core::errors::{AcddError, ErrorCode};
use acdd_core::subsystems::ToolId;
use anyhow::{bail, Result};
use serde_json::Value;
use std::io;
use std::path::{Path, PathBuf};

#[derive(Default)]
pub(crate) struct CliRunSources {
    pub(crate) root_from_cli: bool,
    pub(crate) run_from_cli: bool,
    pub(crate) stdout_is_tty: bool,
    pub(crate) env_workspace_root: Option<PathBuf>,
    pub(crate) env_worktree: Option<PathBuf>,
}

pub(crate) fn command_root(global: Option<&Path>, positional: Option<&Path>) -> Result<PathBuf> {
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

pub(crate) fn non_empty_env_path(key: &str) -> Option<PathBuf> {
    std::env::var_os(key)
        .filter(|v| !v.is_empty())
        .map(PathBuf::from)
}

/// Renders a terminal CLI error to `stdout`/`stderr` and returns its exit code (`2`/`3`/`4`),
/// or returns `Err` for untyped errors so callers can format them with default status `1`.
pub(crate) fn render_cli_error(
    error: anyhow::Error,
    output_format: OutputFormat,
    stdout: &mut dyn io::Write,
    stderr: &mut dyn io::Write,
) -> Result<i32> {
    if let Some(acdd_err) = error
        .chain()
        .find_map(|cause| cause.downcast_ref::<AcddError>())
    {
        if acdd_err.code == ErrorCode::AmbiguousSelector {
            let (envelope, human) =
                crate::state_bridge::code_domain::read_surface::format_ambiguous_selector_payload(
                    acdd_err,
                );
            if output_format == OutputFormat::Json {
                write_output(stdout, &envelope.to_string())?;
            } else {
                write_output(stderr, &format!("{}: {human}", acdd_err.code))?;
            }
            return Ok(acdd_err.exit_code());
        }
        write_output(stderr, &format!("{error:#}"))?;
        return Ok(acdd_err.exit_code());
    }
    match crate::state_bridge::budget_exhaustion_hint(&error) {
        Some(hint) => Err(anyhow::anyhow!("{hint}")),
        None => Err(error),
    }
}

pub(crate) fn exit_on_cli_error(error: anyhow::Error, output_format: OutputFormat) -> Result<()> {
    let code = render_cli_error(error, output_format, &mut io::stdout(), &mut io::stderr())?;
    std::process::exit(code);
}

pub(crate) fn guide_title(mcp: bool) -> &'static str {
    if mcp {
        ToolId::AcddGuide.as_str()
    } else {
        "acdd guide"
    }
}

pub(crate) fn cli_command_line() -> String {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if args.is_empty() {
        "serve".to_string()
    } else {
        args.join(" ")
    }
}

pub(crate) fn write_output(output: &mut dyn io::Write, text: &str) -> Result<()> {
    if let Err(e) = writeln!(output, "{text}") {
        if e.kind() == io::ErrorKind::BrokenPipe {
            return Ok(());
        }
        return Err(e.into());
    }
    Ok(())
}

pub(crate) fn format_cli_result(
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

pub(crate) fn emit_cli_result(
    root: &Path,
    adapter: &acdd_core::config::Adapter,
    output: &mut dyn io::Write,
    mut result: Value,
    pre_rendered: Option<String>,
    is_live_edit_lint: bool,
    opts: format::PresentationOptions<'_>,
) -> Result<()> {
    if let Some(text) = pre_rendered {
        if text.is_empty() && (opts.title == "server" || is_live_edit_lint) {
            return Ok(());
        }
        if adapter.debug {
            crate::telemetry::log_cli(root, &cli_command_line(), None, &result);
        }
        return write_output(output, &text);
    }

    if opts.output_format == format::OutputFormat::Markdown
        && (adapter.response.file_uris
            || adapter.response.detail == acdd_core::response::Detail::Full)
    {
        format::attach_response_presentation_uris(
            root,
            adapter,
            &mut result,
            opts.title,
            opts.operation,
            opts.discovery,
        );
    }
    let lint_errors = (opts.title == ToolId::CodeMapLint.as_str()
        && result.get("allow_baseline").is_none())
    .then(|| result.pointer("/summary/errors").and_then(Value::as_u64))
    .flatten()
    .filter(|&e| e > 0);
    let formatted = format_cli_result(root, adapter, result, opts)?;
    write_output(output, &formatted)?;
    if let Some(errors) = lint_errors {
        bail!("lint found {errors} error(s)");
    }
    Ok(())
}
