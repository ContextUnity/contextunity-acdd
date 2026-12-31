use crate::format::OutputFormat;
use acdd_core::config::Adapter;
use acdd_core::errors::ErrorCode;
use anyhow::Result;
use serde::{Deserialize, Serialize};
use std::path::Path;

/// Typed JSON report for `acdd docs check --format json`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct DocsCheckReport {
    pub schema_version: u32,
    pub status: &'static str,
    pub files_checked: usize,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub errors: Vec<String>,
}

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
    format: OutputFormat,
    output: &mut dyn std::io::Write,
) -> Result<Option<i32>> {
    let result = check_links(root, adapter);
    match (format, result) {
        (OutputFormat::Json, Ok(count)) => {
            let report = DocsCheckReport {
                schema_version: 1,
                status: "ok",
                files_checked: count,
                errors: Vec::new(),
            };
            write_line(output, &serde_json::to_string(&report)?)?;
            Ok(None)
        }
        (OutputFormat::Json, Err(errors)) => {
            let report = DocsCheckReport {
                schema_version: 1,
                status: "error",
                files_checked: 0,
                errors,
            };
            write_line(output, &serde_json::to_string(&report)?)?;
            Ok(Some(ErrorCode::WorkflowSchemaInvalid.exit_code()))
        }
        (_, Ok(_)) => {
            write_line(output, "All Markdown links and anchors resolve.")?;
            Ok(None)
        }
        (_, Err(errors)) => anyhow::bail!("{}", errors.join("\n")),
    }
}

fn check_links(root: &Path, adapter: &Adapter) -> std::result::Result<usize, Vec<String>> {
    let (files_checked, mut errors) =
        acdd_core::markdown::collect_link_errors_with_adapter(root, adapter, None)
            .map_err(|err| vec![format!("{err:#}")])?;
    if adapter.modules.is_enabled("lint") {
        use acdd_core::ports::code_client::{
            CodeProviderClient, CodeRequest, CodeResponse, EffectiveAdapterWire,
            ValidateLintScopeWire,
        };
        let provider = crate::state_bridge::code_provider_for(root, root, None);
        let req = CodeRequest::ValidateLintConfig {
            adapter: EffectiveAdapterWire::from_adapter(adapter),
            scope: ValidateLintScopeWire::DocsCheck {},
        };
        match provider.call(&req) {
            Ok(CodeResponse::ValidateLintConfig {
                validation: Some(validation),
            }) => {
                for diag in validation.diagnostics {
                    if !diag.passed {
                        errors.push(format!("{}: {}", diag.path, diag.message));
                    }
                }
            }
            Ok(CodeResponse::Error { code, message }) => {
                errors.push(format!("{code}: {message}"));
            }
            Ok(_) => {}
            Err(err) if err.code == ErrorCode::SiblingBinaryMissing => {}
            Err(err) => errors.push(err.to_string()),
        }
    }
    if !errors.is_empty() {
        return Err(errors);
    }
    Ok(files_checked)
}
