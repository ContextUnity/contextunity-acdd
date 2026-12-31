//! Closed typed inter-binary protocol between host `acdd` and `acdd-code`.

use crate::config::versions::SchemaVersionRegistry;
use crate::config::ENGINE_SCHEMA_VERSION;
use crate::contracts::facts::AnalyzeMode;
use crate::errors::{AcddError, ErrorCode};
use schemars::JsonSchema;
use serde::{de::DeserializeOwned, Deserialize, Serialize};
use std::collections::BTreeMap;
use std::io::{self, BufRead, Read, Write};

/// Hard ceiling for a single NDJSON frame including trailing LF (8 MiB).
pub const MAX_CODE_RPC_FRAME_BYTES: usize = 8 * 1024 * 1024;

/// Version handshake exchanged over `acdd-code stdio-oneshot` / `hook-probe`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct CodeHandshake {
    pub protocol_version: u32,
    pub engine_schema_version: u32,
}

impl CodeHandshake {
    /// Returns the handshake descriptor for the current build.
    pub fn current() -> Result<Self, AcddError> {
        let engine_schema_version =
            SchemaVersionRegistry::parse_engine_schema_version(ENGINE_SCHEMA_VERSION)
                .map_err(|skew| skew.into_acdd_error())?;
        Ok(Self {
            protocol_version: SchemaVersionRegistry::CODE_PROVIDER_PROTOCOL_VERSION,
            engine_schema_version,
        })
    }

    /// Fails closed with [`ErrorCode::CodeProviderVersionSkew`] on version mismatch.
    pub fn check_compatibility(&self, expected: &Self) -> Result<(), AcddError> {
        if self != expected {
            return Err(AcddError::new(
                ErrorCode::CodeProviderVersionSkew,
                format!(
                    "code provider version skew: expected protocol={} engine_schema={}, got protocol={} engine_schema={}",
                    expected.protocol_version,
                    expected.engine_schema_version,
                    self.protocol_version,
                    self.engine_schema_version
                ),
            ));
        }
        Ok(())
    }
}

/// Compact hook fact per workspace-relative path.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct HookPathSummary {
    pub is_file: bool,
    pub is_doc: bool,
    pub lines: u32,
    pub is_dir: bool,
}

/// Typed summary payload for `overview` responses.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct OverviewSummary {
    pub generation: String,
    pub files: u64,
    pub nodes: u64,
    pub edges: u64,
    pub doc_sections: u64,
}

/// Typed summary payload for `analyze` responses.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct AnalyzeSummary {
    pub mode: AnalyzeMode,
    pub target: String,
    pub generation: String,
    pub items: u64,
}

/// Typed summary payload for `lint` responses.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct LintSummary {
    pub generation: String,
    pub rules_evaluated: usize,
    pub errors: usize,
    pub warnings: usize,
}

/// Closed request enum sent to `acdd-code`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "op", rename_all = "snake_case", deny_unknown_fields)]
pub enum CodeRequest {
    Handshake {
        client: CodeHandshake,
    },
    HookProbe {
        paths: Vec<String>,
        searches: Vec<(String, String)>,
    },
    Build {
        output: Option<String>,
    },
    Overview {
        path: Option<String>,
    },
    Analyze {
        mode: AnalyzeMode,
        target: String,
        to: Option<String>,
    },
    Lint {
        categories: Vec<String>,
        path: Option<String>,
        live_edit: Option<String>,
    },
}

/// Closed response enum returned by `acdd-code`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum CodeResponse {
    Handshake {
        server: CodeHandshake,
    },
    HookProbe {
        paths: BTreeMap<String, HookPathSummary>,
        symbols: Vec<(String, String)>,
    },
    Build {
        output_root: String,
        files: u64,
        output: String,
    },
    Overview(OverviewSummary),
    Analyze(AnalyzeSummary),
    Lint(LintSummary),
    Error {
        code: String,
        message: String,
    },
}

impl CodeResponse {
    /// Converts a typed [`AcddError`] into the closed error response variant.
    #[must_use]
    pub fn from_error(err: &AcddError) -> Self {
        Self::Error {
            code: err.code.as_str().to_owned(),
            message: err.message.clone(),
        }
    }
}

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

/// Decodes one bounded single-line NDJSON frame where total bytes (including LF) `<= max_frame_bytes`.
pub fn read_ndjson_frame<R: BufRead, T: DeserializeOwned>(
    reader: &mut R,
    max_frame_bytes: usize,
) -> Result<Option<T>, AcddError> {
    let cap = max_frame_bytes.saturating_add(1);
    let mut buf = Vec::new();
    let read = reader
        .take(cap as u64)
        .read_until(b'\n', &mut buf)
        .map_err(|err| AcddError::new(ErrorCode::StorageError, format!("read RPC frame: {err}")))?;
    if read == 0 {
        return Ok(None);
    }
    if buf.len() > max_frame_bytes {
        return Err(AcddError::new(
            ErrorCode::WorkflowSchemaInvalid,
            format!("code RPC frame exceeds {max_frame_bytes} bytes"),
        ));
    }
    let line = std::str::from_utf8(&buf).map_err(|err| {
        AcddError::new(
            ErrorCode::WorkflowSchemaInvalid,
            format!("invalid UTF-8 RPC frame: {err}"),
        )
    })?;
    let trimmed = line.trim();
    if trimmed.is_empty() {
        return Ok(None);
    }
    serde_json::from_str(trimmed).map(Some).map_err(|err| {
        AcddError::new(
            ErrorCode::WorkflowSchemaInvalid,
            format!("invalid code RPC frame: {err}"),
        )
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Cursor;

    #[test]
    fn handshake_frame_bounds_and_deny_unknown_fields_matrix() {
        let cur = CodeHandshake::current().expect("current handshake");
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
            }),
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
        assert!(read_ndjson_frame::<_, CodeResponse>(&mut Cursor::new(b"{\"kind\":\"overview\",\"generation\":\"g\",\"files\":1,\"nodes\":1,\"edges\":1,\"doc_sections\":1,\"extra\":1}\n"), MAX_CODE_RPC_FRAME_BYTES).is_err());
        assert_eq!(
            read_ndjson_frame::<_, CodeRequest>(&mut Cursor::new(b""), MAX_CODE_RPC_FRAME_BYTES)
                .unwrap(),
            None
        );
    }
}
