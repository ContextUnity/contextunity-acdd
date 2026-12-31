//! Typed `CodeRequest` -> `CodeResponse` server handlers for `stdio-oneshot` and `hook-probe`.

use acdd_code::lint_contract::LintCategory;
use acdd_code::pipeline;
use acdd_code::reader::codemap::CodeMapReader;
use acdd_code::spectrum::analyze::AnalyzeRequest;
use acdd_code::spectrum::lint::LintRequest;
use acdd_code::store::reader::OverviewOptions;
use acdd_core::config::resolve_code_db_path;
use acdd_core::errors::{AcddError, ErrorCode};
use acdd_core::ports::code_client::{
    read_ndjson_frame, write_ndjson_frame, AnalyzeSummary, CodeHandshake, CodeProviderClient,
    CodeRequest, CodeResponse, HookPathSummary, LintSummary, OverviewSummary,
    MAX_CODE_RPC_FRAME_BYTES,
};
use acdd_core::response::{QueryOptions, ResponsePolicy};
use anyhow::Result;
use std::io::{self, BufRead, Write};
use std::path::Path;

/// Local in-process [`CodeProviderClient`] backing `[[bin]] acdd-code`.
struct LocalCodeProvider<'a> {
    root: &'a Path,
    db: &'a Path,
}

impl CodeProviderClient for LocalCodeProvider<'_> {
    fn call(&self, request: &CodeRequest) -> Result<CodeResponse, AcddError> {
        handle_request(self.root, self.db, request)
    }
}

/// Serves one NDJSON request over stdio (`hook_only` restricts to `Handshake`/`HookProbe`).
pub(super) fn serve_stdio(root: &Path, db: &Path, hook_only: bool) -> Result<()> {
    let stdin = io::stdin();
    let stdout = io::stdout();
    let provider = LocalCodeProvider { root, db };
    serve_one_frame(&provider, &mut stdin.lock(), &mut stdout.lock(), hook_only)
}

/// Processes a single bounded NDJSON frame over arbitrary `BufRead`/`Write` streams.
fn serve_one_frame<R: BufRead, W: Write>(
    provider: &dyn CodeProviderClient,
    reader: &mut R,
    writer: &mut W,
    hook_only: bool,
) -> Result<()> {
    let req = match read_ndjson_frame::<_, CodeRequest>(reader, MAX_CODE_RPC_FRAME_BYTES) {
        Ok(Some(req)) => req,
        Ok(None) => {
            let err = AcddError::new(ErrorCode::WorkflowSchemaInvalid, "empty code RPC stdin");
            return write_err_frame(writer, &err);
        }
        Err(err) => return write_err_frame(writer, &err),
    };
    let resp = if hook_only
        && !matches!(
            req,
            CodeRequest::Handshake { .. } | CodeRequest::HookProbe { .. }
        ) {
        CodeResponse::from_error(&AcddError::new(
            ErrorCode::WorkflowSchemaInvalid,
            "hook-probe accepts only handshake or hook_probe requests",
        ))
    } else {
        provider
            .call(&req)
            .unwrap_or_else(|err| CodeResponse::from_error(&err))
    };
    if let Err(err) = write_ndjson_frame(writer, &resp, MAX_CODE_RPC_FRAME_BYTES) {
        return write_err_frame(writer, &err);
    }
    Ok(())
}

fn write_err_frame<W: Write>(writer: &mut W, err: &AcddError) -> Result<()> {
    write_ndjson_frame(
        writer,
        &CodeResponse::from_error(err),
        MAX_CODE_RPC_FRAME_BYTES,
    )?;
    Ok(())
}

/// Executes one typed [`CodeRequest`] deterministically without panicking.
#[must_use]
pub(super) fn dispatch_request(root: &Path, db: &Path, req: &CodeRequest) -> CodeResponse {
    let provider = LocalCodeProvider { root, db };
    provider
        .call(req)
        .unwrap_or_else(|err| CodeResponse::from_error(&err))
}

/// Exports the deterministic Spectrum Architecture Map (`json` or `graphml`).
pub(super) fn export_map(
    root: &Path,
    db: &Path,
    format: &str,
    scope: Option<&str>,
    seed: Option<&str>,
    max_depth: usize,
) -> Result<String> {
    use acdd_code::spectrum::map::ExportFormat;
    let fmt = match format.trim().to_ascii_lowercase().as_str() {
        "json" => ExportFormat::Json,
        "graphml" | "xml" => ExportFormat::GraphMl,
        other => anyhow::bail!("unsupported export format '{other}'; expected 'json' or 'graphml'"),
    };
    let reader = CodeMapReader::open(db, root)?;
    let opts = acdd_code::spectrum::map::MapOptions {
        scope,
        seed,
        max_depth,
    };
    use acdd_code::store::reader::SelectorError;
    reader
        .export_architecture_map(fmt, &opts)
        .map_err(|err| match err {
            acdd_code::store::IndexError::Storage(inner) => {
                if let Some(sel) = inner.downcast_ref::<SelectorError>() {
                    let code = match sel {
                        SelectorError::NotFound { .. } => "NODE_NOT_FOUND",
                        SelectorError::Ambiguous { .. } | SelectorError::AmbiguousPaths { .. } => {
                            "AMBIGUOUS_SELECTOR"
                        }
                        SelectorError::InvalidSyntax { .. } => "EMPTY_SCOPE",
                        SelectorError::DocLink { .. } => "INVALID_SELECTOR",
                    };
                    anyhow::Error::msg(format!("{code}: {sel}"))
                } else {
                    anyhow::Error::msg(inner.to_string())
                }
            }
            other => anyhow::Error::msg(other.to_string()),
        })
}

fn default_page() -> Result<QueryOptions, AcddError> {
    QueryOptions::resolve(&ResponsePolicy::default(), None, 0, None, None)
}

fn storage_err(err: impl std::fmt::Display) -> AcddError {
    AcddError::new(ErrorCode::StorageError, format!("{err:#}"))
}

fn handle_request(root: &Path, db: &Path, req: &CodeRequest) -> Result<CodeResponse, AcddError> {
    match req {
        CodeRequest::Handshake { client } => {
            let server = CodeHandshake::current()?;
            client.check_compatibility(&server)?;
            Ok(CodeResponse::Handshake { server })
        }
        CodeRequest::Build { output } => {
            let target = output
                .as_deref()
                .map(Path::new)
                .map_or_else(|| db.to_path_buf(), |p| resolve_code_db_path(root, Some(p)));
            let report = pipeline::build(root, &target, None).map_err(storage_err)?;
            Ok(CodeResponse::Build {
                output_root: report["output_root"]
                    .as_str()
                    .unwrap_or_default()
                    .to_owned(),
                files: report["files"].as_u64().unwrap_or(0),
                output: target.display().to_string(),
            })
        }
        CodeRequest::HookProbe { paths, searches } => {
            let reader = CodeMapReader::open(db, root).map_err(storage_err)?;
            let facts = reader.hook_facts(paths, searches).map_err(storage_err)?;
            let mapped = facts
                .paths
                .into_iter()
                .map(|(k, v)| {
                    (
                        k,
                        HookPathSummary {
                            is_file: v.is_file,
                            is_doc: v.is_doc,
                            lines: v.lines,
                            is_dir: v.is_dir,
                        },
                    )
                })
                .collect();
            Ok(CodeResponse::HookProbe {
                paths: mapped,
                symbols: facts.symbols.into_iter().collect(),
            })
        }
        CodeRequest::Overview { path } => {
            let reader = CodeMapReader::open(db, root).map_err(storage_err)?;
            let page = default_page()?;
            let value = match path.as_deref() {
                Some(p) => reader.overview_for_path(p, &page, None),
                None => reader.overview_with_options(&OverviewOptions {
                    aspects: None,
                    lint: None,
                    page: &page,
                }),
            }
            .map_err(storage_err)?;
            let counts = &value["counts"];
            Ok(CodeResponse::Overview(OverviewSummary {
                generation: value["generation"].as_str().unwrap_or_default().to_owned(),
                files: counts["files"].as_u64().unwrap_or(0),
                nodes: counts["nodes"].as_u64().unwrap_or(0),
                edges: counts["edges"].as_u64().unwrap_or(0),
                doc_sections: counts["doc_sections"].as_u64().unwrap_or(0),
            }))
        }
        CodeRequest::Analyze { mode, target, to } => {
            let reader = CodeMapReader::open(db, root).map_err(storage_err)?;
            let page = default_page()?;
            let value = reader
                .analyze_with_mode(&AnalyzeRequest {
                    mode: *mode,
                    target,
                    to: to.as_deref(),
                    include_cycles: None,
                    page: &page,
                    root: Some(root),
                    base: None,
                    policy: None,
                    lint: None,
                })
                .map_err(storage_err)?;
            let items = extract_analyze_items(*mode, &value)?;
            Ok(CodeResponse::Analyze(AnalyzeSummary {
                mode: *mode,
                target: target.clone(),
                generation: value["generation"].as_str().unwrap_or_default().to_owned(),
                items,
            }))
        }
        CodeRequest::Lint {
            categories,
            path,
            live_edit,
        } => {
            let parsed_cats: Vec<LintCategory> = categories
                .iter()
                .map(|c| {
                    c.parse::<LintCategory>().map_err(|err| {
                        AcddError::new(
                            ErrorCode::WorkflowSchemaInvalid,
                            format!("invalid lint category '{c}': {err}"),
                        )
                    })
                })
                .collect::<Result<_, _>>()?;
            let (_, lint_cfg) = acdd_code::scanner::load_workspace(root, None)?;
            let reader = CodeMapReader::open(db, root).map_err(storage_err)?;
            let page = default_page()?;
            let req = LintRequest {
                target: live_edit.as_deref().or(path.as_deref()),
                paths: None,
                categories: (!parsed_cats.is_empty()).then_some(parsed_cats.as_slice()),
                rule_ids: None,
                minimum_severity: None,
                architecture: Some(&lint_cfg),
                workspace_root: Some(root),
                page: &page,
            };
            let val = reader.run_lint_with_diff(&req, None).map_err(storage_err)?;
            Ok(CodeResponse::Lint(lint_summary_from_value(&val)))
        }
    }
}

fn lint_summary_from_value(val: &serde_json::Value) -> LintSummary {
    let summary = &val["summary"];
    LintSummary {
        generation: val["generation"].as_str().unwrap_or_default().to_owned(),
        rules_evaluated: usize::try_from(summary["rules_evaluated"].as_u64().unwrap_or(0))
            .unwrap_or(0),
        errors: usize::try_from(summary["errors"].as_u64().unwrap_or(0)).unwrap_or(0),
        warnings: usize::try_from(summary["warnings"].as_u64().unwrap_or(0)).unwrap_or(0),
    }
}

fn extract_analyze_items(
    mode: acdd_core::contracts::facts::AnalyzeMode,
    value: &serde_json::Value,
) -> Result<u64, AcddError> {
    use acdd_core::contracts::facts::AnalyzeMode as M;
    let found = match mode {
        M::Hotspots => value["hotspots"]["total"].as_u64(),
        M::Boundary => value["summary"]["scoped_symbols"].as_u64(),
        M::Entrypoints => value["roots"]["total"].as_u64(),
        M::FileDomains => value["files"]["total"].as_u64(),
        M::Cochange => value["pairs"]["total"].as_u64(),
        M::Summary => value["total_unresolved"].as_u64(),
        M::DiffImpact => value["nodes"]["total"].as_u64(),
        M::WorktreeDiff => value["summary"]["changed_files"].as_u64(),
        M::Score => value["axes"].as_array().map(|a| a.len() as u64),
        M::Path => value["total_paths"].as_u64(),
    };
    found.ok_or_else(|| {
        AcddError::new(
            ErrorCode::WorkflowSchemaInvalid,
            format!("missing canonical count field for analyze mode '{mode}'"),
        )
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use acdd_core::contracts::facts::AnalyzeMode as M;
    use std::io::Cursor;

    #[test]
    fn serve_one_frame_handles_handshake_skew_hook_only_and_eof() {
        let root = Path::new(".");
        let db = Path::new(".acdd/code-map.sqlite");
        let cur = CodeHandshake::current().expect("current");
        let cases = [
            (
                serde_json::to_string(&CodeRequest::Handshake { client: cur }).unwrap(),
                false,
                "handshake",
            ),
            (
                serde_json::to_string(&CodeRequest::Handshake {
                    client: CodeHandshake {
                        protocol_version: cur.protocol_version + 1,
                        engine_schema_version: cur.engine_schema_version,
                    },
                })
                .unwrap(),
                false,
                "error",
            ),
            (
                serde_json::to_string(&CodeRequest::Overview { path: None }).unwrap(),
                true,
                "error",
            ),
            (String::new(), true, "error"),
        ];
        for (input, hook_only, expected_kind) in cases {
            let mut out = Vec::new();
            let provider = LocalCodeProvider { root, db };
            serve_one_frame(&provider, &mut Cursor::new(input), &mut out, hook_only)
                .expect("serve_one_frame");
            assert_eq!(
                serde_json::from_slice::<serde_json::Value>(&out).expect("json")["kind"],
                expected_kind
            );
        }
        // M13: canonical lint summary preserves error count
        let ls = lint_summary_from_value(
            &serde_json::json!({"generation":"g","summary":{"rules_evaluated":192,"errors":1,"warnings":2}}),
        );
        assert_eq!((ls.rules_evaluated, ls.errors, ls.warnings), (192, 1, 2));
        // #4094: all 10 analyze modes + missing required field fails closed
        for (mode, payload, exp) in [
            (M::Hotspots, serde_json::json!({"hotspots":{"total":1}}), 1),
            (
                M::Boundary,
                serde_json::json!({"summary":{"scoped_symbols":2}}),
                2,
            ),
            (M::Entrypoints, serde_json::json!({"roots":{"total":3}}), 3),
            (M::FileDomains, serde_json::json!({"files":{"total":4}}), 4),
            (M::Cochange, serde_json::json!({"pairs":{"total":5}}), 5),
            (M::Summary, serde_json::json!({"total_unresolved":6}), 6),
            (M::DiffImpact, serde_json::json!({"nodes":{"total":7}}), 7),
            (
                M::WorktreeDiff,
                serde_json::json!({"summary":{"changed_files":8}}),
                8,
            ),
            (M::Score, serde_json::json!({"axes":[1,2,3]}), 3),
            (M::Path, serde_json::json!({"total_paths":9}), 9),
        ] {
            assert_eq!(extract_analyze_items(mode, &payload).unwrap(), exp);
        }
        assert!(extract_analyze_items(M::Summary, &serde_json::json!({})).is_err());
    }
}
