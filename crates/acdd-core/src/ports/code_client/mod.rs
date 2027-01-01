//! Closed typed inter-binary protocol between host `acdd` and `acdd-code`.

pub mod analyze;
pub mod common;
pub mod discovery;
pub mod domain;
pub mod graph;
pub mod nav;
pub mod read_search;
pub mod score;
pub mod wire;

pub use analyze::{AnalyzePayload, AnalyzeResultView};
pub use common::CodeImpactDirection;
pub use discovery::{FreshnessEvidenceView, ManifestComponentsView, OverviewDiscoveryView};
pub use domain::{
    BudgetFactsRoundWire, BudgetFactsWireReq, BudgetFactsWireResp, CanonicalOwnerWire,
    CodeSymbolItemWire, CodeTestItemWire, ConfigDiagnosticWire, ConfigValidationWire,
    ContextLensReqWire, ContextLensRespWire, DomainCheckSpecWire, EffectiveAdapterWire,
    ExternalCallerItemWire, FallbackInvariantSectionWire, IndexedInvariantWire, LintCategoryWire,
    LintCheckParamsWire, LintConfigWarningWire, LintSeverityWire, ReferenceOutlineWire,
    SymbolClaimEntryWire, SymbolClaimWire, SymbolDiscoveryWire, TestDiscoveryWire,
    ValidateLintScopeWire,
};
pub use graph::{CodeGraphOp, GraphQueryPayload};
pub use nav::{
    AmbiguousCandidateView, CodeExplainDirection, CodeExportFormat, ExportMapResultView,
    FullOverviewView, ImpactResultView, SelectorFailureView,
};
pub use read_search::{
    DocResultView, ReadContent, SearchBucketHitView, SearchBucketPageView, SearchHitView,
    SearchResultView,
};
pub use score::{RuleSuggestionView, ScoreResultView, ScorecardView};
pub use wire::{
    AnalyzeSummary, AstGrepResultView, BuildLinkerBreakdownView, BuildModeView,
    BuildPersistenceBreakdownView, BuildPipelineMetricsView, BuildReportView, CodeDocDetail,
    CodeHandshake, CodeLintOp, CodeReadMode, CodeRequest, CodeResponse, CodeSearchScope,
    DeltaReport, DisabledRuleView, EditPulseFindingView, FrameworkRuleDiagnosticView,
    FrameworkRuleIdentityView, HookPathSummary, LintAllowEntryView, LintFindingView, LintPageView,
    LintRuleSettingView, LintRuleSourceView, LintRuleView, LintSettingValueView,
    LintSkippedCategoryView, LintSkippedRuleView, LintSummary, OverlayMetaView, OverviewSummary,
};

use crate::errors::{AcddError, ErrorCode};
use serde::{de::DeserializeOwned, Serialize};
use std::io::{self, BufRead, Read, Write};

/// Hard ceiling for a single NDJSON frame including trailing LF (8 MiB).
pub const MAX_CODE_RPC_FRAME_BYTES: usize = 8 * 1024 * 1024;

/// Port implemented by host adapters talking to `acdd-code`.
pub trait CodeProviderClient: Send + Sync {
    /// Executes one typed request against the code provider.
    fn call(&self, request: &CodeRequest) -> Result<CodeResponse, AcddError>;
}

struct BoundedWriter {
    buf: Vec<u8>,
    limit: usize,
}

impl Write for BoundedWriter {
    fn write(&mut self, data: &[u8]) -> io::Result<usize> {
        if self.buf.len().saturating_add(data.len()) > self.limit {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "frame size exceeded",
            ));
        }
        self.buf.extend_from_slice(data);
        Ok(data.len())
    }
    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

/// Encodes one single-line NDJSON frame where total bytes (including LF) `<= max_frame_bytes`.
pub fn write_ndjson_frame<W: Write, T: Serialize>(
    writer: &mut W,
    value: &T,
    max_frame_bytes: usize,
) -> Result<(), AcddError> {
    let payload_limit = max_frame_bytes.checked_sub(1).ok_or_else(|| {
        AcddError::new(
            ErrorCode::WorkflowSchemaInvalid,
            "max_frame_bytes must be > 0",
        )
    })?;
    let mut bounded = BoundedWriter {
        buf: Vec::new(),
        limit: payload_limit,
    };
    serde_json::to_writer(&mut bounded, value).map_err(|err| {
        let msg = if err.io_error_kind() == Some(io::ErrorKind::InvalidInput) {
            format!("code RPC frame exceeds {max_frame_bytes} bytes")
        } else {
            format!("encode code RPC frame: {err}")
        };
        AcddError::new(ErrorCode::WorkflowSchemaInvalid, msg)
    })?;
    bounded.buf.push(b'\n');
    writer
        .write_all(&bounded.buf)
        .and_then(|()| writer.flush())
        .map_err(|err| AcddError::new(ErrorCode::StorageError, format!("write RPC frame: {err}")))
}

/// Outcome of reading a single bounded NDJSON frame line.
#[derive(Debug, PartialEq, Eq)]
pub enum FrameStep<T> {
    /// Successfully decoded request/response frame.
    Frame(T),
    /// Whitespace-only line (skip in persistent loops).
    Blank,
    /// Clean stream EOF.
    Eof,
    /// Single malformed, invalid-UTF-8, or oversized line already drained to LF/EOF.
    Rejected(AcddError),
}

/// Drains the remainder of an oversized NDJSON line without buffering or reading past its LF.
fn drain_until_newline<R: BufRead>(reader: &mut R) -> io::Result<()> {
    loop {
        let available = reader.fill_buf()?;
        if available.is_empty() {
            return Ok(());
        }
        if let Some(pos) = available.iter().position(|&b| b == b'\n') {
            reader.consume(pos + 1);
            return Ok(());
        }
        let len = available.len();
        reader.consume(len);
    }
}

/// Reads one bounded single-line NDJSON frame, distinguishing EOF, blank lines, rejected lines,
/// and terminal transport I/O errors.
pub fn read_ndjson_frame_step<R: BufRead, T: DeserializeOwned>(
    reader: &mut R,
    max_frame_bytes: usize,
) -> Result<FrameStep<T>, AcddError> {
    let cap = max_frame_bytes.saturating_add(1);
    let mut buf = Vec::new();
    let read = reader
        .take(cap as u64)
        .read_until(b'\n', &mut buf)
        .map_err(|err| AcddError::new(ErrorCode::StorageError, format!("read RPC frame: {err}")))?;
    if read == 0 {
        return Ok(FrameStep::Eof);
    }
    if buf.len() > max_frame_bytes {
        if !buf.ends_with(b"\n") {
            drain_until_newline(reader).map_err(|err| {
                AcddError::new(ErrorCode::StorageError, format!("drain RPC frame: {err}"))
            })?;
        }
        return Ok(FrameStep::Rejected(AcddError::new(
            ErrorCode::WorkflowSchemaInvalid,
            format!("code RPC frame exceeds {max_frame_bytes} bytes"),
        )));
    }
    let line = match std::str::from_utf8(&buf) {
        Ok(s) => s,
        Err(err) => {
            return Ok(FrameStep::Rejected(AcddError::new(
                ErrorCode::WorkflowSchemaInvalid,
                format!("invalid UTF-8 RPC frame: {err}"),
            )));
        }
    };
    let trimmed = line.trim();
    if trimmed.is_empty() {
        return Ok(FrameStep::Blank);
    }
    match serde_json::from_str(trimmed) {
        Ok(value) => Ok(FrameStep::Frame(value)),
        Err(err) => Ok(FrameStep::Rejected(AcddError::new(
            ErrorCode::WorkflowSchemaInvalid,
            format!("invalid code RPC frame: {err}"),
        ))),
    }
}

/// Decodes one bounded single-line NDJSON frame where total bytes (including LF) `<= max_frame_bytes`.
pub fn read_ndjson_frame<R: BufRead, T: DeserializeOwned>(
    reader: &mut R,
    max_frame_bytes: usize,
) -> Result<Option<T>, AcddError> {
    match read_ndjson_frame_step(reader, max_frame_bytes)? {
        FrameStep::Frame(v) => Ok(Some(v)),
        FrameStep::Blank | FrameStep::Eof => Ok(None),
        FrameStep::Rejected(err) => Err(err),
    }
}

#[cfg(test)]
mod tests {
    use super::read_search::*;
    use super::wire::*;
    use super::*;
    use crate::contracts::facts::AnalyzeMode;
    use std::collections::BTreeMap;
    use std::io::Cursor;

    #[test]
    fn handshake_frame_bounds_and_deny_unknown_fields_matrix() {
        let cur = CodeHandshake::current().expect("current handshake");
        assert_eq!(cur.protocol_version, 2);
        assert!(cur.check_compatibility(&cur).is_ok());
        for bad in [
            CodeHandshake {
                protocol_version: cur.protocol_version + 1,
                engine_schema_version: cur.engine_schema_version,
            },
            CodeHandshake {
                protocol_version: cur.protocol_version,
                engine_schema_version: cur.engine_schema_version + 1,
            },
        ] {
            assert_eq!(
                bad.check_compatibility(&cur).unwrap_err().code,
                ErrorCode::CodeProviderVersionSkew
            );
        }

        // Exact-limit and one-over-limit with LF included in limit
        let req = CodeRequest::Overview {
            path: Some("src/".to_owned()),
        };
        let exact = serde_json::to_vec(&req).unwrap().len() + 1;
        let mut wire = Vec::new();
        write_ndjson_frame(&mut wire, &req, exact).expect("exact fits");
        assert_eq!(
            read_ndjson_frame::<_, CodeRequest>(&mut Cursor::new(&wire), exact).unwrap(),
            Some(req.clone())
        );
        assert!(write_ndjson_frame(&mut Vec::new(), &req, exact - 1).is_err());
        assert!(read_ndjson_frame::<_, CodeRequest>(&mut Cursor::new(&wire), exact - 1).is_err());

        // Typed response round-trips + deny_unknown_fields
        for resp in [
            CodeResponse::Overview(OverviewSummary {
                generation: "g1".into(),
                files: 2,
                nodes: 5,
                edges: 3,
                doc_sections: 1,
            }),
            CodeResponse::Analyze(AnalyzeSummary {
                mode: AnalyzeMode::Summary,
                target: "src/".into(),
                generation: "g1".into(),
                items: 4,
            }),
            CodeResponse::Lint(LintSummary {
                generation: "g1".into(),
                rules_evaluated: 10,
                errors: 0,
                warnings: 1,
                ..LintSummary::default()
            }),
            CodeResponse::Read(ReadContent {
                path: "src/lib.rs".into(),
                content: "fn a() {}".into(),
                truncated: Some(false),
                generation: Some("g1".into()),
                ..Default::default()
            }),
            CodeResponse::Search(SearchResultView {
                generation: "g1".into(),
                total: 1,
                matches: vec![SearchHitView {
                    path: "src/lib.rs".into(),
                    line: 1,
                    kind: "fn".into(),
                    name: "a".into(),
                    snippet: "fn a()".into(),
                }],
                nodes: None,
                docs: None,
                sections: None,
                rules: None,
                config: None,
            }),
            CodeResponse::AstGrep(AstGrepResultView {
                language: "rust".into(),
                generation: "g1".into(),
                matches: Some(AstGrepMatchesPageView {
                    total: Some(1),
                    total_status: None,
                    offset: 0,
                    limit: 15,
                    has_more: false,
                    next_offset: None,
                    computation_truncated: Some(false),
                    continuation_hint: None,
                    generation: "g1".into(),
                    items: vec![AstGrepHitView {
                        path: "src/lib.rs".into(),
                        line: 1,
                        end_line: Some(1),
                        text: "fn a()".into(),
                        captures: Default::default(),
                    }],
                }),
                diagnostic: None,
            }),
            CodeResponse::GetDoc(DocResultView {
                path: "README.md".into(),
                title: "Home".into(),
                content: "hi".into(),
                truncated: false,
                ..Default::default()
            }),
            CodeResponse::LintDetail {
                lint_op: CodeLintOp::Rules,
                generation: "g1".into(),
                summary: LintSummary {
                    generation: "g1".into(),
                    rules_evaluated: 1,
                    errors: 0,
                    warnings: 0,
                    ..LintSummary::default()
                },
                findings: vec![],
                rules: vec![LintRuleView {
                    id: "R1".into(),
                    category: "arch".into(),
                    severity: "warn".into(),
                    summary: "s".into(),
                    origin: "embedded".into(),
                    source: None,
                    fix: None,
                    invariant: None,
                    settings: vec![],
                }],
                allow_entries: vec![],
                total: None,
                offset: None,
                limit: None,
                has_more: None,
                next_offset: None,
                categories: vec![],
                disabled_rules: vec![],
                skipped_categories: vec![],
                skipped_rules: vec![],
                partial_rules: vec![LintSkippedRuleView {
                    rule_key: "PERF-NO-IO-IN-LOOP".into(),
                    reason: "partial coverage".into(),
                }],
                diff_reuse_hints: vec!["reuse helper".into()],
            },
            CodeResponse::EditPulse {
                checked_paths: vec!["src/lib.rs".into()],
                skipped_paths: vec![],
                lines: vec!["dup".into()],
                findings: vec![EditPulseFindingView {
                    priority: 1,
                    kind: "clone".into(),
                    path: "src/lib.rs".into(),
                    line: 2,
                    message: "dup".into(),
                    external_callers: vec![],
                    covering_tests: vec![],
                }],
            },
            CodeResponse::PreEditShields {
                shields: BTreeMap::from([("src/lib.rs".into(), "callers=1".into())]),
            },
            CodeResponse::OverlayMeta {
                meta: Some(OverlayMetaView {
                    base_tree_anchor: "abc".into(),
                    overlay_generation: "g1".into(),
                    worktree_path: "/wt".into(),
                    schema_version: "1".into(),
                    manifest_digest: "m1".into(),
                }),
            },
            CodeResponse::Delta {
                report: DeltaReport::IncrementalDelta {
                    output_root: "root1".into(),
                    files: None,
                    changed_files: 2,
                    affected_owners: 1,
                    reparsed_files: Some(2),
                    loaded_fact_files: None,
                    rewritten_files: Some(2),
                },
            },
        ] {
            let mut out = Vec::new();
            write_ndjson_frame(&mut out, &resp, MAX_CODE_RPC_FRAME_BYTES).expect("encode resp");
            assert_eq!(
                read_ndjson_frame::<_, CodeResponse>(
                    &mut Cursor::new(out),
                    MAX_CODE_RPC_FRAME_BYTES
                )
                .unwrap(),
                Some(resp)
            );
        }
        assert!(read_ndjson_frame::<_, CodeRequest>(
            &mut Cursor::new(b"{\"op\":\"overview\",\"path\":null,\"extra\":1}\n"),
            MAX_CODE_RPC_FRAME_BYTES
        )
        .is_err());
        assert!(read_ndjson_frame::<_, CodeResponse>(
            &mut Cursor::new(b"{\"kind\":\"overview\",\"generation\":\"g\",\"files\":1,\"nodes\":1,\"edges\":1,\"doc_sections\":1,\"extra\":1}\n"),
            MAX_CODE_RPC_FRAME_BYTES
        )
        .is_err());
        // Build framework_rule_diagnostics identity: valid Route/DI decode, malformed Route/extra fail closed
        for (id_json, expected) in [
            (
                r#"{"callee":"app.get","method":"GET"}"#,
                Some(FrameworkRuleIdentityView::Route {
                    callee: "app.get".into(),
                    method: "GET".into(),
                }),
            ),
            (
                r#"{"callee":"fixture"}"#,
                Some(FrameworkRuleIdentityView::DependencyInjection {
                    callee: "fixture".into(),
                }),
            ),
            (r#"{"callee":"fixture","method":7}"#, None),
            (r#"{"callee":"fixture","extra":1}"#, None),
        ] {
            let line = format!(
                "{{\"kind\":\"build\",\"output_root\":\"r\",\"files\":1,\"output\":\"db\",\"framework_rule_diagnostics\":[{{\"framework\":\"f\",\"workspace\":\"w\",\"language\":\"py\",\"rule_domain\":\"route\",\"code\":\"W1\",\"removed_eligible_rule_identities\":[{id_json}]}}]}}\n"
            );
            let res = read_ndjson_frame::<_, CodeResponse>(
                &mut Cursor::new(line),
                MAX_CODE_RPC_FRAME_BYTES,
            );
            match expected {
                Some(want) => match res.unwrap().unwrap() {
                    CodeResponse::Build(report) => {
                        assert_eq!(
                            report.framework_rule_diagnostics[0].removed_eligible_rule_identities,
                            vec![want]
                        );
                    }
                    other => panic!("unexpected {other:?}"),
                },
                None => assert!(res.is_err(), "must reject malformed identity: {id_json}"),
            }
        }
        // Build request full default + BuildReportView typed telemetry round-trip & deny_unknown_fields
        assert_eq!(
            read_ndjson_frame::<_, CodeRequest>(
                &mut Cursor::new(b"{\"op\":\"build\",\"output\":null}\n"),
                MAX_CODE_RPC_FRAME_BYTES
            )
            .unwrap(),
            Some(CodeRequest::Build {
                output: None,
                adapter_path: None,
                full: false,
            })
        );
        let build_resp = CodeResponse::Build(Box::new(BuildReportView {
            output_root: "r1".into(),
            files: 4,
            output: "db".into(),
            build_mode: Some(BuildModeView::UpToDate),
            nodes: Some(12),
            edges: Some(7),
            doc_sections: Some(2),
            node_row_count: None,
            node_row_insert_ms: None,
            rows_ms: None,
            link_ms: None,
            link_wait_ms: None,
            scan_ms: None,
            extract_ms: None,
            extract_wall_ms: None,
            extract_cpu_ms: None,
            components_ms: None,
            sqlite_ingest_ms: None,
            persist_ms: None,
            verify_ms: None,
            publish_ms: None,
            elapsed_ms: None,
            staged_disk_bytes: None,
            linking_facts_mode: None,
            preencoded_facts_ms: None,
            memory_budget_bytes: None,
            scanned_files: None,
            scanned_bytes: None,
            verification_cache: Some(true),
            pipeline: None,
            persistence: Some(BuildPersistenceBreakdownView {
                seal_ms: 1.5,
                ..Default::default()
            }),
            linker: Some(BuildLinkerBreakdownView {
                value_flow_ms: 2.5,
                ..Default::default()
            }),
            framework_rule_diagnostics: vec![],
            cleanup_error: None,
        }));
        let mut build_wire = Vec::new();
        write_ndjson_frame(&mut build_wire, &build_resp, MAX_CODE_RPC_FRAME_BYTES)
            .expect("encode build resp");
        let build_json = std::str::from_utf8(&build_wire).unwrap();
        assert!(build_json.contains("\"kind\":\"build\""));
        assert!(build_json.contains("\"build_mode\":\"up_to_date\""));
        assert_eq!(
            read_ndjson_frame::<_, CodeResponse>(
                &mut Cursor::new(&build_wire),
                MAX_CODE_RPC_FRAME_BYTES
            )
            .unwrap(),
            Some(build_resp)
        );
        assert!(read_ndjson_frame::<_, CodeResponse>(
            &mut Cursor::new(b"{\"kind\":\"build\",\"output_root\":\"r\",\"files\":1,\"output\":\"db\",\"extra\":1}\n"),
            MAX_CODE_RPC_FRAME_BYTES
        )
        .is_err());
        assert_eq!(
            read_ndjson_frame::<_, CodeRequest>(&mut Cursor::new(b""), MAX_CODE_RPC_FRAME_BYTES)
                .unwrap(),
            None
        );
        // Oversized line drains completely so the following valid frame decodes cleanly
        let oversized = format!(
            "{}\n{}\n",
            "x".repeat(64),
            serde_json::to_string(&CodeRequest::OverlayMeta {}).unwrap()
        );
        let mut cursor = Cursor::new(oversized);
        assert!(matches!(
            read_ndjson_frame_step::<_, CodeRequest>(&mut cursor, 32).unwrap(),
            FrameStep::Rejected(_)
        ));
        assert!(matches!(
            read_ndjson_frame_step::<_, CodeRequest>(&mut cursor, 64).unwrap(),
            FrameStep::Frame(CodeRequest::OverlayMeta {})
        ));
        assert!(matches!(
            read_ndjson_frame_step::<_, CodeRequest>(&mut Cursor::new(b"   \n"), 64).unwrap(),
            FrameStep::Blank
        ));
    }
}
