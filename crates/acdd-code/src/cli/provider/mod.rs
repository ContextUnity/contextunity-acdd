//! Typed `CodeRequest` -> `CodeResponse` server loops for `stdio-oneshot`, `stdio-serve`, and `hook-probe`.

mod analyze_handlers;
mod codec;
mod domain;
mod graph_handlers;
mod handlers;
mod lint_handlers;
mod nav_handlers;
mod read_handlers;
mod search_handlers;

use acdd_code::reader::codemap::CodeMapReader;
use acdd_core::errors::{AcddError, ErrorCode};
use acdd_core::ports::code_client::{
    read_ndjson_frame, read_ndjson_frame_step, write_ndjson_frame, CodeProviderClient, CodeRequest,
    CodeResponse, FrameStep, MAX_CODE_RPC_FRAME_BYTES,
};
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
        handlers::handle_request(self.root, self.db, request)
    }
}

#[derive(Clone, Copy)]
enum ServeMode {
    Oneshot,
    HookOnly,
    Loop,
}

/// Serves one NDJSON request over stdio (`hook_only` restricts to `Handshake`/`HookProbe`).
pub(super) fn serve_stdio(root: &Path, db: &Path, hook_only: bool) -> Result<()> {
    let stdin = io::stdin();
    let stdout = io::stdout();
    let provider = LocalCodeProvider { root, db };
    let mode = if hook_only {
        ServeMode::HookOnly
    } else {
        ServeMode::Oneshot
    };
    serve_frames(&provider, &mut stdin.lock(), &mut stdout.lock(), mode)
}

/// Serves sequential bounded NDJSON requests over stdio until EOF or broken pipe.
pub(super) fn serve_stdio_loop(root: &Path, db: &Path) -> Result<()> {
    let stdin = io::stdin();
    let stdout = io::stdout();
    let provider = LocalCodeProvider { root, db };
    serve_frames(
        &provider,
        &mut stdin.lock(),
        &mut stdout.lock(),
        ServeMode::Loop,
    )
}

fn read_next_request<R: BufRead, W: Write>(
    reader: &mut R,
    writer: &mut W,
    looping: bool,
) -> Result<Option<CodeRequest>> {
    if !looping {
        return match read_ndjson_frame::<_, CodeRequest>(reader, MAX_CODE_RPC_FRAME_BYTES) {
            Ok(Some(req)) => Ok(Some(req)),
            Ok(None) => {
                let err = AcddError::new(ErrorCode::WorkflowSchemaInvalid, "empty code RPC stdin");
                write_err_frame(writer, &err)?;
                Ok(None)
            }
            Err(err) => {
                write_err_frame(writer, &err)?;
                Ok(None)
            }
        };
    }
    loop {
        match read_ndjson_frame_step::<_, CodeRequest>(reader, MAX_CODE_RPC_FRAME_BYTES) {
            Ok(FrameStep::Frame(req)) => return Ok(Some(req)),
            Ok(FrameStep::Blank) => continue,
            Ok(FrameStep::Eof) => return Ok(None),
            Ok(FrameStep::Rejected(err)) => {
                if write_err_frame(writer, &err).is_err() {
                    return Ok(None);
                }
            }
            Err(err) => {
                if let Err(write_err) = write_err_frame(writer, &err) {
                    eprintln!("code RPC write failed during transport error: {write_err}");
                }
                return Ok(None);
            }
        }
    }
}

/// Processes one bounded NDJSON frame (or loops until EOF for [`ServeMode::Loop`]).
fn serve_frames<R: BufRead, W: Write>(
    provider: &LocalCodeProvider<'_>,
    reader: &mut R,
    writer: &mut W,
    mode: ServeMode,
) -> Result<()> {
    let looping = matches!(mode, ServeMode::Loop);
    while let Some(req) = read_next_request(reader, writer, looping)? {
        let is_handshake = matches!(req, CodeRequest::Handshake { .. });
        let resp = if matches!(mode, ServeMode::HookOnly)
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
        let handshake_failed = is_handshake && matches!(resp, CodeResponse::Error { .. });
        let sent = match write_ndjson_frame(writer, &resp, MAX_CODE_RPC_FRAME_BYTES) {
            Ok(()) => Ok(()),
            Err(err) if looping && err.code == ErrorCode::StorageError => return Ok(()),
            Err(err) => write_err_frame(writer, &err),
        };
        if !looping || handshake_failed {
            return sent;
        }
        if sent.is_err() {
            return Ok(());
        }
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

/// Runs in-memory rule example evaluation and returns `(json_payload, error_count)`.
pub(super) use lint_handlers::run_lint_eval;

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

#[cfg(test)]
mod tests {
    use super::*;
    use acdd_core::ports::code_client::CodeHandshake;
    use std::io::Cursor;

    #[test]
    fn serve_one_frame_handles_handshake_skew_hook_only_and_eof() {
        let root = Path::new(".");
        let db = Path::new(".acdd/code-map.sqlite");
        let cur = CodeHandshake::current().expect("current");
        let cases = [
            (
                serde_json::to_string(&CodeRequest::Handshake { client: cur }).unwrap(),
                ServeMode::Oneshot,
                true,
            ),
            (
                serde_json::to_string(&CodeRequest::Handshake {
                    client: CodeHandshake {
                        protocol_version: cur.protocol_version + 1,
                        engine_schema_version: cur.engine_schema_version,
                    },
                })
                .unwrap(),
                ServeMode::Oneshot,
                false,
            ),
            (
                serde_json::to_string(&CodeRequest::Overview { path: None }).unwrap(),
                ServeMode::HookOnly,
                false,
            ),
            (String::new(), ServeMode::HookOnly, false),
        ];
        for (input, mode, expect_hs) in cases {
            let mut out = Vec::new();
            let provider = LocalCodeProvider { root, db };
            serve_frames(&provider, &mut Cursor::new(input), &mut out, mode).expect("serve_frames");
            let resp: CodeResponse = serde_json::from_slice(&out).expect("typed response");
            assert_eq!(matches!(resp, CodeResponse::Handshake { .. }), expect_hs);
        }
        // Multi-frame loop skips blank lines, isolates bad frames, and terminates cleanly on EOF
        let multi = format!(
            "   \n{{bad json\n{}\n{{\"op\":\"overview\",\"extra\":1}}\n{}\n",
            serde_json::to_string(&CodeRequest::Handshake { client: cur }).unwrap(),
            serde_json::to_string(&CodeRequest::OverlayMeta {}).unwrap(),
        );
        let mut out = Vec::new();
        let provider = LocalCodeProvider { root, db };
        serve_frames(
            &provider,
            &mut Cursor::new(multi),
            &mut out,
            ServeMode::Loop,
        )
        .expect("loop");
        let lines: Vec<CodeResponse> = std::str::from_utf8(&out)
            .unwrap()
            .lines()
            .map(|l| serde_json::from_str(l).expect("typed line"))
            .collect();
        assert_eq!(lines.len(), 4);
        assert!(matches!(lines[0], CodeResponse::Error { .. }));
        assert!(matches!(lines[1], CodeResponse::Handshake { .. }));
        assert!(matches!(lines[2], CodeResponse::Error { .. }));
        assert!(matches!(lines[3], CodeResponse::OverlayMeta { .. }));

        // Handshake version skew terminates stdio-serve immediately without dispatching subsequent frames.
        let skewed_loop = format!(
            "{}\n{}\n",
            serde_json::to_string(&CodeRequest::Handshake {
                client: CodeHandshake {
                    protocol_version: cur.protocol_version,
                    engine_schema_version: cur.engine_schema_version.saturating_sub(1),
                },
            })
            .unwrap(),
            serde_json::to_string(&CodeRequest::OverlayMeta {}).unwrap(),
        );
        let mut skew_out = Vec::new();
        serve_frames(
            &provider,
            &mut Cursor::new(skewed_loop),
            &mut skew_out,
            ServeMode::Loop,
        )
        .expect("skewed loop terminates cleanly");
        let skew_lines: Vec<CodeResponse> = std::str::from_utf8(&skew_out)
            .unwrap()
            .lines()
            .map(|l| serde_json::from_str(l).expect("typed line"))
            .collect();
        assert_eq!(
            skew_lines.len(),
            1,
            "post-skew request must never execute: {skew_lines:?}"
        );
        assert!(matches!(
            &skew_lines[0],
            CodeResponse::Error { code, .. } if code == "CODE_PROVIDER_VERSION_SKEW"
        ));

        // Closed typed wire DTO discrimination & fail-closed deserialization
        use acdd_core::ports::code_client::{DeltaReport, LintSummary};
        assert!(
            serde_json::from_value::<LintSummary>(serde_json::json!({"generation": "g"})).is_err()
        );
        let ls: LintSummary = serde_json::from_value(serde_json::json!({
            "generation": "g", "rules_evaluated": 192, "errors": 1, "warnings": 2
        }))
        .expect("valid typed lint summary");
        assert_eq!((ls.rules_evaluated, ls.errors, ls.warnings), (192, 1, 2));
        assert_eq!(ls.generation, "g");
        assert!(matches!(
            serde_json::from_value::<DeltaReport>(
                serde_json::json!({"build_mode":"cold","output_root":"r","files":2})
            )
            .unwrap(),
            DeltaReport::Cold { files: 2, .. }
        ));
        assert!(matches!(
            serde_json::from_value::<DeltaReport>(serde_json::json!({"build_mode":"incremental_delta","output_root":"r","changed_files":1,"affected_owners":1})).unwrap(),
            DeltaReport::IncrementalDelta { changed_files: 1, affected_owners: 1, .. }
        ));
        assert!(matches!(
            serde_json::from_value::<DeltaReport>(serde_json::json!({"build_mode":"overlay","base_tree_anchor":"abc","modified_files":1,"affected_files":2,"rewritten_files":1})).unwrap(),
            DeltaReport::Overlay { modified_files: 1, affected_files: 2, rewritten_files: 1, .. }
        ));
        assert!(serde_json::from_value::<DeltaReport>(
            serde_json::json!({"build_mode":"incremental_delta","output_root":"r"})
        )
        .is_err());
        assert!(serde_json::from_value::<DeltaReport>(
            serde_json::json!({"build_mode":"Unknown","output_root":"r","files":0})
        )
        .is_err());
        let ls_val = serde_json::to_value(&ls).expect("serialize lint summary");
        assert_eq!(ls_val["rules_evaluated"], 192);
        assert_eq!(ls_val["errors"], 1);
        assert_eq!(ls_val["warnings"], 2);
        assert!(ls_val.is_object());
    }
}
