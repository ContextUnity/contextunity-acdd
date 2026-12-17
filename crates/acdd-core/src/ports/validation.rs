//! Optional configuration-validation capability of the `DomainProvider` SPI.

use serde_json::Value;

/// What a provider is asked to validate.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ConfigScope<'a> {
    /// Workspace-level validation (advisory findings spanning the provider's configuration).
    Workspace,
    /// One workspace-relative YAML file; providers report only files they own.
    File {
        /// Workspace-relative path with `/` separators.
        rel_path: &'a str,
        /// UTF-8 file content.
        content: &'a str,
    },
}

/// One provider-owned validation finding (rendered by the host as a `ValidateDiagnostic`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ConfigDiagnostic {
    /// Workspace-relative path of the validated file.
    pub path: String,
    /// Stable diagnostic code.
    pub code: String,
    /// Human-readable message.
    pub message: String,
    /// `true` for a passing check, `false` for a failure.
    pub passed: bool,
}

/// Findings returned by provider configuration validation.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct ConfigValidation {
    /// Pass/fail diagnostics.
    pub diagnostics: Vec<ConfigDiagnostic>,
    /// Structured advisory warnings.
    pub warnings: Vec<Value>,
}

/// Whether normalized workspace-relative `rel` equals or lies under any configured directory.
pub fn is_rel_under_dirs(rel: &str, dirs: &[String]) -> bool {
    dirs.iter()
        .filter_map(|dir| crate::path_policy::normalize_rel_path(dir))
        .any(|norm| rel == norm || rel.starts_with(&format!("{norm}/")))
}
