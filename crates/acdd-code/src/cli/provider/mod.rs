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
        let sent = match write_ndjson_frame(writer, &resp, MAX_CODE_RPC_FRAME_BYTES) {
            Ok(()) => Ok(()),
            Err(err) if looping && err.code == ErrorCode::StorageError => return Ok(()),
            Err(err) => write_err_frame(writer, &err),
        };
        if !looping {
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
    use acdd_core::contracts::facts::AnalyzeMode as M;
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

        // Fail-closed canonical lint decoders reject missing summary or items fields
        assert!(lint_handlers::decode_lint_summary(serde_json::json!({"generation":"g"})).is_err());
        assert!(lint_handlers::decode_lint_detail(
            acdd_core::ports::code_client::CodeLintOp::Report,
            serde_json::json!({"generation":"g","summary":{"rules_evaluated":1,"errors":0,"warnings":0}}),
        )
        .is_err());
        // Strict discriminated DeltaReport decoder matrix
        assert!(matches!(
            handlers::decode_delta(
                serde_json::json!({"build_mode":"Cold","output_root":"r","files":2})
            )
            .unwrap(),
            acdd_core::ports::code_client::DeltaReport::Cold { files: 2, .. }
        ));
        assert!(matches!(
            handlers::decode_delta(serde_json::json!({"build_mode":"IncrementalDelta","output_root":"r","files":2,"changed_files":1,"affected_owners":1})).unwrap(),
            acdd_core::ports::code_client::DeltaReport::IncrementalDelta { changed_files: 1, affected_owners: 1, .. }
        ));
        assert!(matches!(
            handlers::decode_delta(serde_json::json!({"mode":"overlay","base_tree_oid":"abc","modified_files":1,"affected_files":2,"rewritten_files":1})).unwrap(),
            acdd_core::ports::code_client::DeltaReport::Overlay { modified_files: 1, affected_files: 2, rewritten_files: 1, .. }
        ));
        assert!(handlers::decode_delta(
            serde_json::json!({"build_mode":"IncrementalDelta","output_root":"r","files":2})
        )
        .is_err());
        assert!(handlers::decode_delta(
            serde_json::json!({"build_mode":"Unknown","output_root":"r","files":0})
        )
        .is_err());
        let ls = lint_handlers::decode_lint_summary(
            serde_json::json!({"generation":"g","summary":{"rules_evaluated":192,"errors":1,"warnings":2}}),
        )
        .expect("valid lint summary");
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
            assert_eq!(handlers::extract_analyze_items(mode, payload).unwrap(), exp);
        }
        assert!(handlers::extract_analyze_items(M::Summary, serde_json::json!({})).is_err());
    }
}
