//! Resource ceilings enforced during repository scanning and metadata serialization.

use super::constants::{
    DEFAULT_MAX_FILES, DEFAULT_MAX_FILE_BYTES, DEFAULT_MAX_METADATA_BYTES, DEFAULT_MAX_TOTAL_BYTES,
    MAX_METADATA_BYTES,
};
use crate::errors::{AcddError, ErrorCode};
use serde::{Deserialize, Serialize};
use std::collections::BTreeSet;

fn default_max_files() -> usize {
    DEFAULT_MAX_FILES
}

fn default_max_file_bytes() -> u64 {
    DEFAULT_MAX_FILE_BYTES
}

fn default_max_total_bytes() -> u64 {
    DEFAULT_MAX_TOTAL_BYTES
}

fn default_max_metadata_bytes() -> usize {
    DEFAULT_MAX_METADATA_BYTES
}

#[derive(Debug, Clone, Deserialize, Serialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
/// Resource ceilings enforced during repository scanning and metadata serialization.
pub struct ScannerLimits {
    #[serde(default = "default_max_files")]
    /// Maximum number of source/doc files admitted per scan.
    pub max_files: usize,
    #[serde(default = "default_max_file_bytes")]
    /// Maximum byte size of a single indexed file.
    pub max_file_bytes: u64,
    #[serde(default = "default_max_total_bytes")]
    /// Maximum cumulative source bytes admitted across a scan.
    pub max_total_bytes: u64,
    #[serde(default = "default_max_metadata_bytes")]
    /// Authoritative maximum size in bytes for metadata and notes.
    pub max_metadata_bytes: usize,
    #[serde(default)]
    /// Whether broad root paths (e.g. `.`) are permitted without error.
    pub allow_broad_root: bool,
    #[serde(default, skip_serializing)]
    /// Transient memory budget in MiB (`-1` = unlimited); YAML overrides the environment.
    pub memory_budget_mb: Option<i64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    /// Optional maximum snapshot/commit blob size in bytes (`None` disables the ceiling).
    pub max_snapshot_file_bytes: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    /// Optional allowlist of binary extensions exempt from NUL-byte rejection (`None` disables NUL check).
    pub allowed_binary_extensions: Option<Vec<String>>,
}

impl ScannerLimits {
    /// Validates scanner and metadata limits against authoritative ceilings.
    pub fn validate(&self) -> Result<(), AcddError> {
        if !(1..=MAX_METADATA_BYTES).contains(&self.max_metadata_bytes) {
            return Err(AcddError::new(
                ErrorCode::WorkflowSchemaInvalid,
                format!("limits.max_metadata_bytes must be 1..={MAX_METADATA_BYTES}"),
            ));
        }
        if self.max_snapshot_file_bytes == Some(0) {
            return Err(AcddError::new(
                ErrorCode::WorkflowSchemaInvalid,
                "limits.max_snapshot_file_bytes must be >= 1",
            ));
        }
        if let Some(ref exts) = self.allowed_binary_extensions {
            crate::path_policy::normalize_binary_extensions(exts)?;
        }
        Ok(())
    }

    /// Validate and normalize `allowed_binary_extensions` into a lowercase set, preserving `None`.
    pub fn normalized_allowed_binary_extensions(
        &self,
    ) -> std::result::Result<Option<BTreeSet<String>>, AcddError> {
        self.allowed_binary_extensions
            .as_ref()
            .map(crate::path_policy::normalize_binary_extensions)
            .transpose()
    }
}

impl Default for ScannerLimits {
    fn default() -> Self {
        Self {
            max_files: DEFAULT_MAX_FILES,
            max_file_bytes: DEFAULT_MAX_FILE_BYTES,
            max_total_bytes: DEFAULT_MAX_TOTAL_BYTES,
            max_metadata_bytes: DEFAULT_MAX_METADATA_BYTES,
            allow_broad_root: false,
            memory_budget_mb: None,
            max_snapshot_file_bytes: None,
            allowed_binary_extensions: None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn scanner_limits_validate_authoritative_metadata_bounds() {
        let mut limits = ScannerLimits::default();
        assert_eq!(limits.max_metadata_bytes, 2048);
        assert_eq!(limits.max_snapshot_file_bytes, None);
        assert_eq!(limits.allowed_binary_extensions, None);
        assert!(limits.validate().is_ok());

        limits.max_metadata_bytes = 256;
        limits.max_snapshot_file_bytes = Some(1024);
        limits.allowed_binary_extensions =
            Some(vec![".PNG".to_owned(), "mo".to_owned(), "c++".to_owned()]);
        assert!(limits.validate().is_ok());

        limits.max_snapshot_file_bytes = Some(0);
        assert!(limits
            .validate()
            .unwrap_err()
            .to_string()
            .contains("max_snapshot_file_bytes"));
        limits.max_snapshot_file_bytes = Some(1024);

        for bad_ext in [
            "", ".", "..png", "png jpg", "*.png", "a/png", "a\\png", "png?",
        ] {
            limits.allowed_binary_extensions = Some(vec![bad_ext.to_owned()]);
            assert!(
                limits.validate().is_err(),
                "expected invalid extension '{bad_ext}' to fail"
            );
        }
        limits.allowed_binary_extensions = None;

        limits.max_metadata_bytes = 0;
        let err_zero = limits.validate().unwrap_err();
        assert!(err_zero.to_string().contains("must be 1..=2048"));

        limits.max_metadata_bytes = 2049;
        let err_large = limits.validate().unwrap_err();
        assert!(err_large.to_string().contains("must be 1..=2048"));
    }
}
