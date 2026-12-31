//! Central schema version registry and skew diagnostics for cross-binary artifacts.

use crate::errors::{AcddError, ErrorCode};

/// Diagnostic subcode attached when a schema or adapter version does not match supported bounds.
const SCHEMA_VERSION_SKEW_DIAG_CODE: &str = "SCHEMA_VERSION_SKEW";

/// Typed version-skew error produced when an artifact or adapter declares an unsupported version.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SchemaVersionSkew {
    /// Artifact name (for example `adapter_version`, `codemap_metrics`, `code_provider_protocol`).
    pub artifact: &'static str,
    /// Version found in the input artifact.
    pub found: String,
    /// Expected or supported version constraint.
    pub expected: &'static str,
}

impl SchemaVersionSkew {
    /// Maps this version skew onto [`ErrorCode::WorkflowSchemaInvalid`] with diagnostic code
    /// [`SCHEMA_VERSION_SKEW_DIAG_CODE`].
    #[must_use]
    pub fn into_acdd_error(self) -> AcddError {
        AcddError::new(
            ErrorCode::WorkflowSchemaInvalid,
            format!(
                "{SCHEMA_VERSION_SKEW_DIAG_CODE}: unsupported {} '{}' (expected {})",
                self.artifact, self.found, self.expected
            ),
        )
    }
}

impl std::fmt::Display for SchemaVersionSkew {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(
            f,
            "{SCHEMA_VERSION_SKEW_DIAG_CODE}: unsupported {} '{}' (expected {})",
            self.artifact, self.found, self.expected
        )
    }
}

impl std::error::Error for SchemaVersionSkew {}

/// Central registry of declared schema versions for cross-binary JSON/YAML/L4 artifacts.
pub struct SchemaVersionRegistry;

impl SchemaVersionRegistry {
    /// Current allow-file schema version (`.acdd/lint/allow.yaml`).
    pub const LINT_ALLOW_SCHEMA_VERSION: u32 = 1;
    /// Current inter-binary `CodeProviderClient` wire protocol version.
    pub(crate) const CODE_PROVIDER_PROTOCOL_VERSION: u32 = 1;
    /// Current `.acdd/codemap-metrics.json` schema version.
    pub const CODEMAP_METRICS_SCHEMA_VERSION: u32 = 1;

    /// Parses an integer `ENGINE_SCHEMA_VERSION` string, failing closed with [`SchemaVersionSkew`].
    pub fn parse_engine_schema_version(raw: &str) -> Result<u32, SchemaVersionSkew> {
        raw.trim().parse::<u32>().map_err(|_| SchemaVersionSkew {
            artifact: "engine_schema_version",
            found: raw.to_owned(),
            expected: "positive integer",
        })
    }

    /// Validates an optional `adapter_version` pin declared in `acdd.yaml` or persisted metadata.
    ///
    /// User-declared `adapter_version` pins are free-form cache-busting labels (for example `"2"`,
    /// `"v3"`, `"changed"`); empty/`None` pins are accepted for backward compatibility, while
    /// pins containing ASCII control characters fail closed with [`SchemaVersionSkew`].
    pub fn validate_adapter_version(version: Option<&str>) -> Result<(), SchemaVersionSkew> {
        let Some(raw) = version.map(str::trim).filter(|s| !s.is_empty()) else {
            return Ok(());
        };
        if raw.chars().any(char::is_control) {
            return Err(SchemaVersionSkew {
                artifact: "adapter_version",
                found: raw.to_owned(),
                expected: "non-control UTF-8 string",
            });
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn adapter_version_matrix() {
        let cases = [
            (None, true),
            (Some(""), true),
            (Some("1"), true),
            (Some("2"), true),
            (Some("v3"), true),
            (Some("changed"), true),
            (Some("bad\nver"), false),
        ];
        for (input, should_pass) in cases {
            let res = SchemaVersionRegistry::validate_adapter_version(input);
            assert_eq!(res.is_ok(), should_pass, "input={input:?}, res={res:?}");
            if let Err(skew) = res {
                let err = skew.into_acdd_error();
                assert_eq!(err.code, ErrorCode::WorkflowSchemaInvalid);
                assert!(err.message.contains(SCHEMA_VERSION_SKEW_DIAG_CODE));
            }
        }
    }
}
