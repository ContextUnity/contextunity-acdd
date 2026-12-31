use crate::format::OutputFormat;
use acdd_core::config::Adapter;
use anyhow::{bail, Result};
use std::path::Path;

fn write_line(output: &mut dyn std::io::Write, line: &str) -> Result<()> {
    match writeln!(output, "{line}") {
        Ok(()) => Ok(()),
        Err(error) if error.kind() == std::io::ErrorKind::BrokenPipe => Ok(()),
        Err(error) => Err(error.into()),
    }
}

pub(super) fn check(
    root: &Path,
    adapter: &Adapter,
    lint: &acdd_code::lint_contract::ArchitectureConfig,
    format: OutputFormat,
    output: &mut dyn std::io::Write,
) -> Result<()> {
    let result = check_links(root, adapter, lint);
    match (format, result) {
        (OutputFormat::Json, Ok(count)) => {
            write_line(
                output,
                &serde_json::json!({"status": "ok", "files_checked": count}).to_string(),
            )?;
            Ok(())
        }
        (OutputFormat::Json, Err(error)) => {
            write_line(
                output,
                &serde_json::json!({"status": "error", "errors": format!("{error:#}").lines().collect::<Vec<_>>()}).to_string(),
            )?;
            bail!("documentation check failed")
        }
        (_, Ok(_)) => {
            write_line(output, "All Markdown links and anchors resolve.")?;
            Ok(())
        }
        (_, Err(error)) => Err(error),
    }
}

fn check_links(
    root: &Path,
    adapter: &Adapter,
    lint: &acdd_code::lint_contract::ArchitectureConfig,
) -> Result<usize> {
    let (files_checked, mut errors) =
        acdd_core::markdown::collect_link_errors_with_adapter(root, adapter, None)?;
    errors.extend(doc_catalog_errors(root, adapter, lint)?);
    if !errors.is_empty() {
        bail!("{}", errors.join("\n"));
    }
    Ok(files_checked)
}

/// Lint rule-catalog documentation errors; the catalog exists only when the `lint` feature is compiled.
#[cfg(feature = "lint")]
fn doc_catalog_errors(
    root: &Path,
    adapter: &Adapter,
    lint: &acdd_code::lint_contract::ArchitectureConfig,
) -> Result<Vec<String>> {
    acdd_code::spectrum::lint::collect_doc_catalog_errors(root, adapter, lint)
}

#[cfg(not(feature = "lint"))]
fn doc_catalog_errors(
    _: &Path,
    _: &Adapter,
    _: &acdd_code::lint_contract::ArchitectureConfig,
) -> Result<Vec<String>> {
    Ok(Vec::new())
}
